//! Meshes that stand in many places (blossom on a tree, grass on a hill). A Geometry Nodes modifier
//! that instances meshes makes them into one mesh for everything that reads the object. A picture
//! needs no such mesh: [`realize`] gives it a copy of the scene in which every instanced mesh is an
//! object of its own that says where it stands ([`Placements`]), so that a renderer keeps its faces
//! once. Those objects are never saved.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};

use crate::mesh::{Bounds, Mesh, SharedMesh};
use crate::modifiers::{Modifier, ModifierKind, NodesCall};
use crate::parallel;
use crate::scene::{Id, Object, ObjectData, Scene};

/// The places of a mesh, in the space of its object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placements {
    pub places: Vec<Mat4>,
    /// Named values, one for each place: what an Attribute node of the instances reads.
    pub values: Vec<(String, Vec<Vec4>)>,
}

impl Placements {
    /// The value named `name` at place `index`.
    pub fn value(&self, name: &str, index: usize) -> Option<Vec4> {
        self.values.iter().find(|(known, _)| known == name)?.1.get(index).copied()
    }
}

/// A part of what a node group gives: a mesh with one material, and where it stands (once, as it
/// is, without places).
#[derive(Debug, Clone)]
pub struct Part {
    pub mesh: SharedMesh,
    /// Its own material; `None` for the material of the object with the modifier.
    pub material: Option<Id>,
    pub placed: Option<Arc<Placements>>,
}

/// Runs a node group and gives its result in parts: the `kition-scene-nodes` crate's, installed
/// once by whoever runs documents ([`install_nodes_scatterer`]).
pub type NodesScatterer = fn(&NodesCall<'_>) -> std::result::Result<Vec<Part>, String>;

static NODES_SCATTERER: std::sync::OnceLock<NodesScatterer> = std::sync::OnceLock::new();

/// Installs what takes a node group's result apart (the first one installed stays).
pub fn install_nodes_scatterer(scatter: NodesScatterer) {
    let _ = NODES_SCATTERER.set(scatter);
}

/// How much there is of an object after its modifiers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub vertices: usize,
    pub faces: usize,
    /// The box it fills in its own space.
    pub bounds: Bounds,
}

impl Extent {
    /// The size along each axis after `scale`.
    pub fn size_at(&self, scale: Vec3) -> Vec3 {
        if self.bounds.is_empty() { Vec3::ZERO } else { (self.bounds.max * scale - self.bounds.min * scale).abs() }
    }
}

/// Tells how much a node group gives without making one mesh of it: the `kition-scene-nodes`
/// crate's, installed once by whoever runs documents ([`install_nodes_measurer`]).
pub type NodesMeasurer = fn(&NodesCall<'_>) -> std::result::Result<Extent, String>;

static NODES_MEASURER: std::sync::OnceLock<NodesMeasurer> = std::sync::OnceLock::new();

/// Installs what measures a node group's result (the first one installed stays).
pub fn install_nodes_measurer(measure: NodesMeasurer) {
    let _ = NODES_MEASURER.set(measure);
}

/// How many faces the instances of an object have to add up to before they are kept as places: below
/// that one mesh is as good.
const WORTH: usize = 200_000;

/// A scene with its instances as objects that stand in many places, and which object each of them
/// belongs to.
#[derive(Debug, Clone)]
pub struct Realized {
    pub scene: Scene,
    pub owners: BTreeMap<Id, Id>,
}

/// The nodes that make instances.
fn makes_instances(scene: &Scene, group: Id) -> bool {
    let reads = crate::node_reads::modifier_reads(&scene.node_groups, group, &BTreeMap::new());
    let makes = |kind: &str| matches!(kind, "instanceOnPoints" | "geometryToInstance" | "objectInfo");
    let groups = scene.node_groups.iter().filter(|known| reads.groups.contains(&known.id));
    groups.flat_map(|group| &group.nodes).any(|node| makes(&node.kind))
}

/// What `object` is made of, when it is worth keeping apart: its last modifier's node group gives
/// many faces by instancing, or meshes with materials of their own.
fn parts(scene: &Scene, object: &Object) -> Option<Vec<Part>> {
    let parts = from_instancer(scene, object, *NODES_SCATTERER.get()?)?;
    let faces = |part: &Part| part.placed.as_ref().map_or(0, |placed| part.mesh.faces.len().saturating_mul(placed.places.len()));
    let many = parts.iter().map(faces).fold(0, usize::saturating_add) >= WORTH;
    let dressed = parts.iter().any(|part| part.material.is_some_and(|material| object.material != Some(material)));
    let own_values = || {
        parts.iter().any(|part| {
            part.placed.as_ref().is_some_and(|placed| !placed.values.is_empty()) && reads_instances(scene, part.material.or(object.material))
        })
    };
    (many || dressed || own_values()).then_some(parts)
}

/// Whether the shader group of `material` reads values that each instance has of its own.
fn reads_instances(scene: &Scene, material: Option<Id>) -> bool {
    let Some(group) = material.and_then(|id| scene.material(id).ok()?.shader) else { return false };
    let mut left = vec![group];
    let mut met = BTreeSet::new();
    while let Some(id) = left.pop() {
        let Some(group) = scene.node_group(id).filter(|_| met.insert(id)) else { continue };
        for node in &group.nodes {
            if node.kind == "attribute" && node.values.get("attributeType").and_then(serde_json::Value::as_str) == Some("instancer") {
                return true;
            }
            left.extend(crate::node_tree::used_group(node));
        }
    }
    false
}

/// How much there is of an object whose last modifier instances meshes. `None` for any other: its
/// mesh tells.
pub fn extent(scene: &Scene, object: &Object) -> Option<Extent> {
    from_instancer(scene, object, *NODES_MEASURER.get()?)
}

/// How much there is of what `call` gives, or why it fails, when its node group instances meshes.
/// `None` for any other group: running it is as good.
pub(crate) fn measured(call: &NodesCall<'_>) -> Option<std::result::Result<Extent, String>> {
    let measure = NODES_MEASURER.get()?;
    makes_instances(call.scene, call.group).then(|| measure(call))
}

/// What `run` makes of the node group that is an object's last modifier, when that instances meshes.
fn from_instancer<R>(scene: &Scene, object: &Object, run: fn(&NodesCall<'_>) -> std::result::Result<R, String>) -> Option<R> {
    let enabled: Vec<&Modifier> = object.modifiers.iter().filter(|modifier| modifier.enabled).collect();
    let (last, before) = enabled.split_last()?;
    let ModifierKind::GeometryNodes { group: Some(group), inputs } = &last.kind else { return None };
    if !makes_instances(scene, *group) {
        return None;
    }
    let mesh = object.evaluated_through(scene, 0, before)?;
    run(&NodesCall { mesh: &mesh, object, scene, group: *group, inputs, depth: 0 }).ok()
}

/// How many meshes are joined at a time.
const RUN: usize = 16;

/// One mesh of `part` with at most `most` faces (a face with many corners counts as the triangles it
/// takes): every so many of its places are left out when all of them would have more.
fn laid_out(part: &Part, most: usize) -> Mesh {
    let Some(placed) = &part.placed else { return Mesh::clone(&part.mesh) };
    let corners: usize = part.mesh.faces.iter().map(Vec::len).sum();
    let each = part.mesh.faces.len().max(corners / 3).max(part.mesh.positions.len() / 3).max(1);
    let step = each.saturating_mul(placed.places.len()).div_ceil(most.max(1)).max(1);
    let places: Vec<Mat4> = placed.places.iter().step_by(step).copied().collect();
    let mut copies = parallel::map(&places, RUN, |place| {
        let mut copy = Mesh::clone(&part.mesh);
        copy.transform(*place);
        copy
    });
    // What a mesh is added to is gone over each time, so many are joined a few at a time, and then
    // what comes of that.
    while copies.len() > 1 {
        copies = parallel::runs(&copies, RUN, |_, some| {
            let Some((first, others)) = some.split_first() else { return Mesh::default() };
            let mut out = first.clone();
            for copy in others {
                out.append(copy);
            }
            out
        });
    }
    copies.pop().unwrap_or_default()
}

/// `scene` for a picture: every visible object whose last modifier instances many faces, or meshes
/// with materials of their own, becomes objects that share its transform, one for each mesh and
/// material. With `most`, for a renderer that has no places, each is laid out as one mesh of at most
/// so many faces. The object `except` stays as it is: someone works on its own mesh. `None` when
/// there is nothing of the kind.
pub fn realize(scene: &Scene, most: Option<usize>, except: Option<Id>) -> Option<Realized> {
    let visible = scene.objects.iter().filter(|object| !object.hidden && object.placed.is_none() && except != Some(object.id));
    let found: Vec<(&Object, Vec<Part>)> = visible.filter_map(|object| Some((object, parts(scene, object)?))).collect();
    if found.is_empty() {
        return None;
    }
    let mut out = scene.clone();
    let mut owners = BTreeMap::new();
    let count = found.iter().map(|(_, parts)| parts.len()).sum::<usize>().max(1);
    for (object, parts) in found {
        // Others may read the whole of it (an operand, an Object Info), so it stays, unseen.
        if let Ok(own) = out.object_mut(object.id) {
            own.hidden = true;
        }
        for part in parts {
            let id = out.next_id;
            out.next_id = out.next_id.saturating_add(1);
            let (mesh, placed) = match most {
                Some(most) => (laid_out(&part, most / count).into(), None),
                None => (part.mesh, part.placed),
            };
            let mut made = Object::new(id, object.name.clone(), ObjectData::Mesh(mesh));
            // It goes where the object goes.
            made.parent = Some(object.id);
            made.material = part.material.or(object.material);
            (made.casts_shadow, made.unseen, made.line_art) = (object.casts_shadow, object.unseen, object.line_art);
            (made.placed, made.color) = (placed, object.color);
            out.objects.push(made);
            owners.insert(id, object.id);
        }
    }
    Some(Realized { scene: out, owners })
}
