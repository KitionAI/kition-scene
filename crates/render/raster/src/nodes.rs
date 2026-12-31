//! A material's shader nodes in camera renders: the group is compiled once and evaluated at each
//! point the camera sees, as the tracer does at each hit. The material viewport shows the
//! material's own fields.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::node_tree::{NodeGroup, Tree};
use kition_scene_model::{Id, Object, Scene};
use kition_scene_shader::{Closure, Flat, Pictures, Point, Program, Reading, Scratch, Space};

use crate::draw::NONE;
use crate::{Around, Fragment, Prepared, Room};

/// The frame and the frames a second a group was compiled for, when it reads the scene's time.
pub(crate) type Moment = Option<(f32, f32)>;

pub(crate) fn moment(scene: &Scene, group: &NodeGroup) -> Moment {
    group.nodes.iter().any(|node| node.kind == "sceneTime").then(|| (scene.nodes_frame(), scene.animation.timeline.fps))
}

/// How much of a surface is there.
#[derive(Debug)]
pub(crate) enum Cover {
    /// All of it.
    Whole,
    /// So much on its front and on its back.
    Sides([f32; 2]),
    /// As these nodes say, point by point.
    Nodes(Program),
}

/// A compiled shader group.
#[derive(Debug)]
pub(crate) struct Look {
    pub(crate) program: Program,
    pub(crate) cover: Cover,
    /// Tells its nodes from any others.
    pub(crate) key: u64,
}

impl Look {
    fn new(scene: &Scene, group: &NodeGroup, moment: Moment, pictures: &mut Pictures) -> Self {
        let program = Program::new(scene, group, pictures);
        let cover = if program.passes_light() {
            let sheet = program.sheet();
            match sheet.sides() {
                Some(sides) if sides.iter().all(|side| *side >= 1.0) => Cover::Whole,
                Some(sides) => Cover::Sides(sides),
                None => Cover::Nodes(sheet),
            }
        } else {
            Cover::Whole
        };
        let mut key = crate::cache::Fnv::new();
        key.bytes(format!("{group:?}").as_bytes());
        if let Some((frame, fps)) = moment {
            key.word(frame.to_bits());
            key.word(fps.to_bits());
        }
        Self { program, cover, key: key.finish() }
    }
}

/// The compiled shader groups of a scene, each with the group and the time it was made from.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    entries: HashMap<Id, (NodeGroup, Moment, Arc<Look>)>,
    pictures: Pictures,
}

impl Programs {
    /// Forgets the groups that are no longer in the scene.
    pub(crate) fn retain(&mut self, scene: &Scene) {
        self.entries.retain(|id, _| scene.node_group(*id).is_some());
    }

    /// Decodes the pictures that the groups of `materials` read, side by side.
    pub(crate) fn gather(&mut self, scene: &Scene, materials: impl Iterator<Item = Id>) {
        let groups = materials.filter_map(|id| scene.node_group(scene.material(id).ok()?.shader?)).filter(|group| group.tree == Tree::Shader);
        self.pictures.gather(scene, groups);
    }

    /// The program that gives `material` its surface. `None` without a group, for a group of a
    /// volume alone, and for one that sets nothing but the direction of a brushed finish: the
    /// material keeps its own fields then.
    pub(crate) fn of(&mut self, scene: &Scene, material: Option<Id>) -> Option<Arc<Look>> {
        let group = scene.node_group(scene.material(material?).ok()?.shader?)?;
        if group.tree != Tree::Shader || only_brushes(group) {
            return None;
        }
        let moment = moment(scene, group);
        if let Some((_, _, look)) = self.entries.get(&group.id).filter(|(stored, at, _)| *at == moment && stored == group) {
            return drawn(look);
        }
        let look = Arc::new(Look::new(scene, group, moment, &mut self.pictures));
        self.entries.insert(group.id, (group.clone(), moment, Arc::clone(&look)));
        drawn(&look)
    }
}

fn drawn(look: &Arc<Look>) -> Option<Arc<Look>> {
    (look.program.has_surface() || !look.program.has_volume()).then(|| Arc::clone(look))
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
    pub(crate) look: Arc<Look>,
    space: Space,
    world: Mat4,
    /// The mesh's attributes, when the program reads any.
    reads: Option<Arc<Reads>>,
    /// What the program reads of the object as a whole.
    own: Arc<[Vec4]>,
}

/// The attributes a program reads of a mesh.
#[derive(Debug, Clone)]
struct Reads {
    prepared: Arc<Prepared>,
    /// The corners' values, a triangle's together.
    corners: Vec<[Vec4; 3]>,
}

impl Reads {
    fn of(program: &Program, prepared: &Arc<Prepared>) -> Option<Self> {
        (!program.attributes().is_empty()).then(|| Self {
            prepared: Arc::clone(prepared),
            corners: kition_scene_shader::corner_attributes(program, &prepared.mesh, &prepared.triangles),
        })
    }

    /// The attributes at a point of triangle `triangle` of the mesh where `world` puts it.
    fn at(&self, triangle: u32, position: Vec3, count: usize, world: &Mat4) -> Reading<'_> {
        let (number, first) = (triangle as usize, (triangle as usize).saturating_mul(count));
        let Some(([a, b, c], _)) = self.prepared.triangles.get(number) else { return Reading::default() };
        let point = |vertex: &u32| self.prepared.mesh.positions.get(*vertex as usize).map_or(Vec3::ZERO, |point| world.transform_point3(*point));
        let corner = point(a);
        let across = Reading::slopes(point(b) - corner, point(c) - corner);
        let from = position - corner;
        let weights = Vec2::new(across[0].dot(from), across[1].dot(from));
        Reading { corners: self.corners.get(first..first.saturating_add(count)).unwrap_or_default(), weights, across, own: &[] }
    }
}

/// The face's normal on the side of the interpolated one, and whether it turns away from
/// `incoming`: the surface is seen from behind.
fn facing(fragment: &Fragment, incoming: Vec3) -> (Vec3, bool) {
    let face = if fragment.face.dot(fragment.normal) < 0.0 { -fragment.face } else { fragment.face };
    (face, face.dot(incoming) < 0.0)
}

impl Graph {
    pub(crate) fn new(look: Arc<Look>, object: Option<&Object>, prepared: &Arc<Prepared>, world: Mat4, camera: Mat4) -> Self {
        let bounds = prepared.bounds;
        let reads = Reads::of(&look.program, prepared).map(Arc::new);
        let own = object.map(|object| kition_scene_shader::own_values(&look.program, object, 0).collect::<Vec<_>>()).unwrap_or_default();
        Self { look, space: Space::new(world, bounds.min, bounds.max).seen_from(camera), world, reads, own: own.into() }
    }

    /// The same nodes on the instance of `object` that stands in its place `place`, at `world`.
    pub(crate) fn placed(&self, object: &Object, place: usize, prepared: &Prepared, world: Mat4, camera: Mat4) -> Self {
        let own: Vec<Vec4> = kition_scene_shader::own_values(&self.look.program, object, place).collect();
        let space = Space::new(world, prepared.bounds.min, prepared.bounds.max).seen_from(camera);
        Self { look: Arc::clone(&self.look), space, world, reads: self.reads.clone(), own: own.into() }
    }

    /// What the nodes read of the object as a whole.
    pub(crate) fn own(&self) -> &[Vec4] {
        &self.own
    }

    /// The corners' values of the attributes the nodes read, each triangle's together.
    pub(crate) fn attributes(&self) -> &[[Vec4; 3]] {
        self.reads.as_ref().map_or(&[], |reads| &reads.corners)
    }

    /// The surface where every point is alike.
    pub(crate) fn constant(&self) -> Option<Flat> {
        let program = &self.look.program;
        (!program.varying()).then(|| program.eval(&Point::at(Vec3::ZERO, Vec3::Z), &self.space).flatten())
    }

    /// The point of the surface at a fragment seen along `incoming` (towards the viewer), on the
    /// side it is seen from, and that side: 1 the front, −1 the back.
    fn point(&self, fragment: &Fragment, incoming: Vec3) -> (Point<'_>, f32) {
        let (face, backfacing) = facing(fragment, incoming);
        let side = if backfacing { -1.0 } else { 1.0 };
        let mut point = Point::at(fragment.position, fragment.normal * side);
        point.true_normal = face * side;
        point.incoming = incoming;
        point.uv = fragment.uv;
        point.tangent = fragment.tangent;
        point.backfacing = backfacing;
        if let Some(reads) = &self.reads {
            point.reading = reads.at(fragment.triangle, fragment.position, self.look.program.attributes().len(), &self.world);
        }
        point.reading.own = &self.own;
        (point, side)
    }

    /// The surface at a fragment seen from `eye`, in the light `around` it.
    pub(crate) fn at(&self, fragment: &Fragment, eye: Vec3, around: &mut Around) -> Flat {
        let (point, side) = self.point(fragment, (eye - fragment.position).normalize_or_zero());
        // Back on the fragment's side.
        let flatten = |closure: &Closure| {
            let flat = closure.flatten();
            Flat { normal: flat.normal * side, ..flat }
        };
        let Room { terms, scratch } = &mut *around.room;
        let lights = &around.lit_by;
        let mut lit = |closure: &Closure| match lights {
            Some(lights) => lights.sent(&flatten(closure), fragment, eye, terms),
            None => closure.emission,
        };
        flatten(&self.look.program.eval_lit(&point, &self.space, scratch, &mut lit))
    }

    /// How much of the surface is there at a fragment seen along `incoming`, where that follows from
    /// the side alone.
    pub(crate) fn side_is_there(&self, fragment: &Fragment, incoming: Vec3) -> Option<f32> {
        match &self.look.cover {
            Cover::Sides([front, back]) => Some(if facing(fragment, incoming).1 { *back } else { *front }),
            _ => None,
        }
    }

    /// How much of the surface is there at a fragment seen along `incoming` (towards the viewer).
    pub(crate) fn there(&self, fragment: &Fragment, incoming: Vec3, scratch: &mut Scratch) -> f32 {
        match &self.look.cover {
            Cover::Whole | Cover::Sides(_) => self.side_is_there(fragment, incoming).unwrap_or(1.0),
            Cover::Nodes(sheet) => {
                let (point, _) = self.point(fragment, incoming);
                sheet.eval_lit(&point, &self.space, scratch, &mut |closure| closure.emission).coverage()
            }
        }
    }
}

/// A shader group that lets light through on the object it covers: what its shadow looks up.
#[derive(Debug, Clone)]
pub(crate) struct Gauze {
    pub(crate) graph: Graph,
    prepared: Arc<Prepared>,
    world: Mat4,
    normals: Mat3,
    /// Clipped: no shadow where alpha is below this. Otherwise blended.
    cutoff: Option<f32>,
}

impl Gauze {
    pub(crate) fn new(graph: Graph, prepared: Arc<Prepared>, world: Mat4, cutoff: Option<f32>) -> Self {
        Self { graph, prepared, world, normals: Mat3::from_mat4(world).inverse().transpose(), cutoff }
    }

    /// Puts what makes its holes into a key.
    pub(crate) fn name(&self, key: &mut crate::cache::Fnv) {
        key.long(self.graph.look.key);
        key.word(self.cutoff.map_or(u32::MAX, f32::to_bits));
        for value in self.graph.own.iter().flat_map(|own| own.to_array()) {
            key.word(value.to_bits());
        }
        if matches!(&self.graph.look.cover, Cover::Nodes(sheet) if sheet.follows_camera()) {
            for place in [Vec3::ZERO, Vec3::X, Vec3::Y] {
                self.graph.space.view(place).to_array().into_iter().for_each(|value| key.word(value.to_bits()));
            }
        }
    }

    /// Whether it lets part of the light through somewhere: it does not at each point either stop
    /// it all or none.
    pub(crate) fn blends(&self) -> bool {
        self.cutoff.is_none() && !matches!(&self.graph.look.cover, Cover::Sides(sides) if sides.iter().all(|side| *side <= 0.0 || *side >= 1.0))
    }

    /// Whether that is worked out point by point.
    pub(crate) fn varies(&self) -> bool {
        matches!(self.graph.look.cover, Cover::Nodes(_))
    }

    /// One of its triangles, by its number in the mesh.
    pub(crate) fn patch(&self, triangle: usize) -> Option<Patch<'_>> {
        let mesh = &self.prepared.mesh;
        let &(vertices, face) = self.prepared.triangles.get(triangle)?;
        let turn = |normal: Vec3| (self.normals * normal).normalize_or_zero();
        let flat = turn(*self.prepared.face_normals.get(face as usize)?);
        let normals = match self.prepared.split_normals.get(triangle) {
            Some(normals) => normals.map(turn),
            None if mesh.smooth => vertices.map(|vertex| self.prepared.vertex_normals.get(vertex as usize).map_or(flat, |normal| turn(*normal))),
            None => [flat; 3],
        };
        let place = |vertex: u32| mesh.positions.get(vertex as usize).map_or(Vec3::ZERO, |point| self.world.transform_point3(*point));
        Some(Patch {
            gauze: self,
            positions: vertices.map(place),
            normals,
            uvs: self.prepared.triangle_uvs.get(triangle).copied().unwrap_or_default(),
            face: flat,
            triangle: u32::try_from(triangle).unwrap_or(NONE),
        })
    }
}

/// A triangle of a [`Gauze`], in the world.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patch<'a> {
    gauze: &'a Gauze,
    positions: [Vec3; 3],
    normals: [Vec3; 3],
    uvs: [Vec2; 3],
    face: Vec3,
    triangle: u32,
}

impl Patch<'_> {
    /// How much light it stops where its second and third corner have these shares, with the light
    /// coming from `towards(place)`.
    pub(crate) fn stops(&self, shares: Vec2, towards: impl Fn(Vec3) -> Vec3, scratch: &mut Scratch) -> f32 {
        let first = 1.0 - shares.x - shares.y;
        let mix = |[a, b, c]: [Vec3; 3]| a * first + b * shares.x + c * shares.y;
        let [a, b, c] = self.uvs;
        let position = mix(self.positions);
        let fragment = Fragment {
            position,
            normal: mix(self.normals).normalize_or(self.face),
            x: 0,
            y: 0,
            uv: a * first + b * shares.x + c * shares.y,
            uv_per_pixel: 0.0,
            tangent: Vec4::ZERO,
            face: self.face,
            triangle: self.triangle,
        };
        let alpha = self.gauze.graph.there(&fragment, towards(position), scratch);
        match self.gauze.cutoff {
            Some(cutoff) => f32::from(u8::from(alpha > 0.0 && alpha >= cutoff)),
            None => alpha.clamp(0.0, 1.0),
        }
    }

    /// The same, where that is all alike on each side of it.
    pub(crate) fn even(&self, towards: impl Fn(Vec3) -> Vec3) -> Option<f32> {
        matches!(self.gauze.graph.look.cover, Cover::Sides(_)).then(|| self.stops(Vec2::splat(1.0 / 3.0), towards, &mut Scratch::default()))
    }
}
