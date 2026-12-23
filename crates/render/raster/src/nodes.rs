//! A material's shader nodes in camera renders: the group is compiled once and evaluated at each
//! point the camera sees, as the tracer does at each hit. The material viewport shows the
//! material's own fields.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use kition_scene_model::node_tree::{NodeGroup, Tree};
use kition_scene_model::{Id, Scene};
use kition_scene_shader::{Flat, Pictures, Point, Program, Space};

use crate::{Fragment, Prepared};

/// The frame and the frames a second a group was compiled for, when it reads the scene's time.
type Moment = Option<(f32, f32)>;

/// The compiled shader groups of a scene, each with the group and the time it was made from.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    entries: HashMap<Id, (NodeGroup, Moment, Arc<Program>)>,
    pictures: Pictures,
}

impl Programs {
    /// Forgets the groups that are no longer in the scene.
    pub(crate) fn retain(&mut self, scene: &Scene) {
        self.entries.retain(|id, _| scene.node_group(*id).is_some());
    }

    /// The program that gives `material` its surface. `None` without a group, for a group of a
    /// volume alone, and for one that sets nothing but the direction of a brushed finish: the
    /// material keeps its own fields then.
    pub(crate) fn of(&mut self, scene: &Scene, material: Option<Id>) -> Option<Arc<Program>> {
        let group = scene.node_group(scene.material(material?).ok()?.shader?)?;
        if group.tree != Tree::Shader || only_brushes(group) {
            return None;
        }
        let moment = group.nodes.iter().any(|node| node.kind == "sceneTime").then(|| (scene.nodes_frame(), scene.animation.timeline.fps));
        if let Some((_, _, program)) = self.entries.get(&group.id).filter(|(stored, at, _)| *at == moment && stored == group) {
            return drawn(program);
        }
        let program = Arc::new(Program::new(scene, group, &mut self.pictures));
        self.entries.insert(group.id, (group.clone(), moment, Arc::clone(&program)));
        drawn(&program)
    }
}

fn drawn(program: &Arc<Program>) -> Option<Arc<Program>> {
    (program.has_surface() || !program.has_volume()).then(|| Arc::clone(program))
}

/// Whether the surface is a Principled BSDF with nothing linked or set but its brushing.
fn only_brushes(group: &NodeGroup) -> bool {
    let Some(output) = group.nodes.iter().rev().find(|node| node.kind == "materialOutput") else { return false };
    let Some(link) = group.links.iter().rev().find(|link| link.to == output.id && link.to_socket == "Surface") else { return false };
    group.node(link.from).is_some_and(|node| {
        node.kind == "principledBsdf"
            && !group.links.iter().any(|link| link.to == node.id)
            && node.values.keys().all(|name| ["Anisotropic", "Anisotropic Rotation", "Tangent"].contains(&name.as_str()))
    })
}

/// A shader group on one object.
#[derive(Debug, Clone)]
pub(crate) struct Graph {
    pub(crate) program: Arc<Program>,
    space: Space,
}

impl Graph {
    pub(crate) fn new(program: Arc<Program>, prepared: &Prepared, world: Mat4) -> Self {
        let bounds = prepared.mesh.bounds(Mat4::IDENTITY);
        Self { program, space: Space::new(world, bounds.min, bounds.max) }
    }

    /// The surface where every point is alike.
    pub(crate) fn constant(&self) -> Option<Flat> {
        (!self.program.varying()).then(|| self.program.eval(&Point::at(Vec3::ZERO, Vec3::Z), &self.space).flatten())
    }

    /// The surface at a fragment seen from `eye`.
    pub(crate) fn at(&self, fragment: &Fragment, eye: Vec3) -> Flat {
        let incoming = (eye - fragment.position).normalize_or_zero();
        // The face's normal on the side of the interpolated one: seen from behind when it turns
        // away from the eye.
        let face = if fragment.face.dot(fragment.normal) < 0.0 { -fragment.face } else { fragment.face };
        let backfacing = face.dot(incoming) < 0.0;
        let side = if backfacing { -1.0 } else { 1.0 };
        let mut point = Point::at(fragment.position, fragment.normal * side);
        point.true_normal = face * side;
        point.incoming = incoming;
        point.uv = fragment.uv;
        point.tangent = fragment.tangent;
        point.backfacing = backfacing;
        let mut flat = self.program.eval(&point, &self.space).flatten();
        // Back on the fragment's side.
        flat.normal *= side;
        flat
    }
}
