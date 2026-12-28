//! glTF skins and morph targets: armatures, vertex weights, shape keys, and their animation.
//!
//! Bones go out as joint nodes: a joint's frame is the bone's own frame turned to Y-up as a
//! whole (`C · W · P`, `C` the Z-up to Y-up change, `W` the armature's world matrix, `P` the bone's pose in the armature), so a
//! joint's +Y runs along its bone. Root joints are children of the armature's node. A mesh
//! deformed only by exported armatures goes out at rest with joint and weight sets
//! (four bones per set, weights summing to 1 across all sets) and a skin per mesh whose inverse bind matrices
//! take the mesh's bind space to each joint's rest frame. Shape keys go out as morph targets
//! (position offsets) with their values as the mesh's weights and their names in
//! `extras.targetNames`. Pose and shape key animation is sampled every frame, as object
//! animation is.
//!
//! In, a skin's joints become the bones of one armature: the node the root joints hang from (or
//! a new armature at the origin), each bone's rest frame from the inverse bind matrices, its
//! length to its child joint along its +Y (else its parent's), and its pose from the joints'
//! node transforms. Weights become vertex groups named after the bones, morph targets shape keys.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use kition_scene_model::armature::{Armature, Bone, armature_of, roll_towards};
use kition_scene_model::constraints::Constraint;
use kition_scene_model::glam::{Mat3, Mat4, Quat, Vec3};
use kition_scene_model::scene::{matrix_euler, nearest_euler};
use kition_scene_model::vertex_data::{ShapeKey, VertexGroup};
use kition_scene_model::{Id, Interpolation, Mesh, ModifierKind, Object, Property, Scene, SceneError};
use serde_json::{Map, Value, json};

use super::anim::{Layout, Mode, Plan as Sampling, Tracks, spend, write_transform};
use super::{Document, FLOAT, UNSIGNED_BYTE, UNSIGNED_SHORT, View, Writer, read_u32, to_gltf_world, usize_of, y_up};
use crate::{ImportedChannel, invalid, to_y_up};

/// Four joints and their weights per vertex.
type Influences = (Vec<[u16; 4]>, Vec<[f32; 4]>);

/// What a mesh adds to its primitives: joints and weights per vertex, and shape keys.
#[derive(Debug, Clone, Default)]
pub(super) struct Attributes {
    /// Joint and weight sets in order, strongest first.
    joints: Vec<Influences>,
    /// Shape keys: name and an offset per mesh vertex, in Y-up.
    morphs: Vec<(String, Vec<Vec3>)>,
    /// The shape keys' values.
    weights: Vec<f32>,
}

/// How a mesh object goes out at rest.
#[derive(Debug, Clone)]
pub(super) struct Plan {
    /// The mesh at rest (its own shape, shape keys not mixed in).
    pub mesh: Mesh,
    pub attributes: Attributes,
    /// The armature that deforms it, when one does.
    rig: Option<Id>,
}

/// The plan for a mesh object deformed only by armatures that are exported, or carrying shape
/// keys (as its other modifiers leave them); `None` when it should go out baked.
pub(super) fn plan(scene: &Scene, object: &Object, exported: &HashMap<Id, usize>) -> Option<Plan> {
    let mesh = object.mesh()?;
    let enabled: Vec<&ModifierKind> = object.modifiers.iter().filter(|modifier| modifier.enabled).map(|modifier| &modifier.kind).collect();
    let mut rig = None;
    for kind in &enabled {
        match kind {
            ModifierKind::Armature { object: Some(id), .. } if rig.is_none() && exported.contains_key(id) && armature_of(scene, *id).is_some() => {
                rig = Some(*id)
            }
            _ => return object.evaluated_mesh_with_keys(scene).map(|mesh| shaped(&mesh, Attributes::default(), None)),
        }
    }
    if rig.is_none() && mesh.shape_keys.is_empty() {
        return None;
    }
    let mut attributes = Attributes::default();
    if let Some(armature) = rig.and_then(|id| armature_of(scene, id)) {
        let bone_index: HashMap<&str, u16> = armature
            .bones
            .iter()
            .enumerate()
            .filter(|(_, bone)| bone.deform)
            .filter_map(|(index, bone)| Some((bone.name.as_str(), u16::try_from(index).ok()?)))
            .collect();
        let groups: Vec<(u16, &VertexGroup)> = mesh
            .groups
            .iter()
            .filter(|group| group.weights.len() == mesh.positions.len())
            .filter_map(|group| Some((*bone_index.get(group.name.as_str())?, group)))
            .collect();
        let empty_set = || (vec![[0; 4]; mesh.positions.len()], vec![[0.0; 4]; mesh.positions.len()]);
        attributes.joints.push(empty_set());
        for vertex in 0..mesh.positions.len() {
            let mut influences: Vec<(u16, f32)> = groups
                .iter()
                .filter_map(|(joint, group)| group.weights.get(vertex).filter(|weight| **weight > 0.0).map(|weight| (*joint, *weight)))
                .collect();
            influences.sort_by(|a, b| b.1.total_cmp(&a.1));
            let total: f32 = influences.iter().map(|(_, weight)| weight).sum();
            for (set, chunk) in influences.chunks(4).enumerate() {
                if set == attributes.joints.len() {
                    attributes.joints.push(empty_set());
                }
                let (joints, weights) = attributes.joints.get_mut(set)?;
                let slots = joints.get_mut(vertex)?.iter_mut().zip(weights.get_mut(vertex)?);
                for ((joint, weight), (bone, value)) in slots.zip(chunk) {
                    *joint = *bone;
                    *weight = value / total;
                }
            }
        }
    }
    Some(shaped(mesh, attributes, rig))
}

/// The plan of `mesh` with its shape keys beside `attributes`.
fn shaped(mesh: &Mesh, mut attributes: Attributes, rig: Option<Id>) -> Plan {
    for key in &mesh.shape_keys {
        attributes.morphs.push((key.name.clone(), key.offsets.iter().map(|offset| to_y_up(*offset)).collect()));
        attributes.weights.push(key.value);
    }
    Plan { mesh: Mesh { groups: Vec::new(), shape_keys: Vec::new(), ..mesh.clone() }, attributes, rig }
}

impl Writer {
    /// Joint indices as bytes when every one fits, else 16-bit numbers.
    fn joints(&mut self, values: &[[u16; 4]]) -> usize {
        let small = values.iter().flatten().all(|value| *value <= u16::from(u8::MAX));
        let mut bytes = Vec::with_capacity(values.len() * if small { 4 } else { 8 });
        for value in values {
            for component in value {
                match u8::try_from(*component) {
                    Ok(byte) if small => bytes.push(byte),
                    _ => bytes.extend(component.to_le_bytes()),
                }
            }
        }
        let view = self.view(&bytes, Some(34962));
        let component = if small { UNSIGNED_BYTE } else { UNSIGNED_SHORT };
        self.accessors.push(json!({ "bufferView": view, "componentType": component, "count": values.len(), "type": "VEC4" }));
        self.accessors.len() - 1
    }

    fn vec4s(&mut self, values: &[[f32; 4]]) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 16);
        for value in values {
            for component in value {
                bytes.extend(component.to_le_bytes());
            }
        }
        let view = self.view(&bytes, Some(34962));
        self.accessors.push(json!({ "bufferView": view, "componentType": FLOAT, "count": values.len(), "type": "VEC4" }));
        self.accessors.len() - 1
    }

    fn matrices(&mut self, values: &[Mat4]) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 64);
        for value in values {
            for component in value.to_cols_array() {
                bytes.extend(component.to_le_bytes());
            }
        }
        let view = self.view(&bytes, None);
        self.accessors.push(json!({ "bufferView": view, "componentType": FLOAT, "count": values.len(), "type": "MAT4" }));
        self.accessors.len() - 1
    }
}

/// Adds the joints, weights, and morph targets of the vertices the primitive wrote (`sources`
/// names the mesh vertex of each).
pub(super) fn attach(writer: &mut Writer, primitive: &mut Value, sources: &[u32], extra: &Attributes) {
    let pick = |index: &u32| *index as usize;
    for (set, (joints, weights)) in extra.joints.iter().enumerate() {
        let joints: Vec<[u16; 4]> = sources.iter().map(|index| joints.get(pick(index)).copied().unwrap_or_default()).collect();
        let weights: Vec<[f32; 4]> = sources.iter().map(|index| weights.get(pick(index)).copied().unwrap_or_default()).collect();
        let (joint, weight) = (writer.joints(&joints), writer.vec4s(&weights));
        if let Some(attributes) = primitive.get_mut("attributes").and_then(Value::as_object_mut) {
            attributes.insert(format!("JOINTS_{set}"), json!(joint));
            attributes.insert(format!("WEIGHTS_{set}"), json!(weight));
        }
    }
    if !extra.morphs.is_empty() {
        let targets: Vec<Value> = extra
            .morphs
            .iter()
            .map(|(_, offsets)| {
                let values: Vec<Vec3> = sources.iter().map(|index| offsets.get(pick(index)).copied().unwrap_or(Vec3::ZERO)).collect();
                json!({ "POSITION": writer.vec3s(&values, true) })
            })
            .collect();
        if let Some(map) = primitive.as_object_mut() {
            map.insert("targets".into(), Value::Array(targets));
        }
    }
}

/// The mesh's shape key values and names.
pub(super) fn mesh_extras(mesh: &mut Value, extra: &Attributes) {
    if extra.morphs.is_empty() {
        return;
    }
    let Some(map) = mesh.as_object_mut() else { return };
    map.insert("weights".into(), json!(extra.weights));
    let names: Vec<&str> = extra.morphs.iter().map(|(name, _)| name.as_str()).collect();
    if let Some(extras) = map.get_mut("extras").and_then(Value::as_object_mut) {
        extras.insert("targetNames".into(), json!(names));
    }
}

/// One armature's joint nodes.
#[derive(Debug, Clone)]
pub(super) struct Joints {
    armature: Id,
    /// Node index of each bone, in the armature's bone order.
    nodes: Vec<usize>,
}

/// What the joints and skins of an export are.
#[derive(Debug, Clone, Default)]
pub(super) struct Rigs {
    pub skins: Vec<Value>,
    joints: Vec<Joints>,
    /// Morphed meshes: node index and object.
    morphed: Vec<(usize, Id)>,
}

/// A joint's world matrix in glTF space: the bone's frame turned to Y-up as a whole.
fn joint_world(armature_world: Mat4, pose: Mat4) -> Mat4 {
    y_up() * armature_world * pose
}

/// A joint's local matrix: under its parent joint, or (a root) under the armature's node.
fn joint_local(armature: &Armature, poses: &BTreeMap<String, Mat4>, bone: &Bone) -> Mat4 {
    let pose = poses.get(&bone.name).copied().unwrap_or(Mat4::IDENTITY);
    match bone
        .parent
        .as_deref()
        .and_then(|parent| poses.get(parent))
        .filter(|_| bone.parent.as_deref().is_some_and(|parent| armature.bone(parent).is_some()))
    {
        Some(parent) => parent.inverse() * pose,
        None => y_up() * pose,
    }
}

/// Writes every exported armature's bones as joint nodes, and a skin for every skinned mesh.
pub(super) fn export_joints(
    scene: &Scene,
    ids: &[Id],
    nodes: &mut Vec<Value>,
    skinned: &[(usize, Id, Plan)],
    writer: &mut Writer,
) -> Result<Rigs, SceneError> {
    let mut rigs = Rigs::default();
    for (armature_node, id) in ids.iter().enumerate() {
        let Some(armature) = armature_of(scene, *id) else { continue };
        if scene.object(*id)?.hidden {
            continue;
        }
        // Constraints are baked in.
        let poses = kition_scene_model::constraints::bone_matrices(scene, *id, 0);
        let first = nodes.len();
        let node_of: HashMap<&str, usize> = armature.bones.iter().enumerate().map(|(index, bone)| (bone.name.as_str(), first + index)).collect();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); armature.bones.len()];
        let mut roots = Vec::new();
        for bone in &armature.bones {
            let mut node = Map::new();
            node.insert("name".into(), json!(bone.name));
            super::node_transform(&mut node, joint_local(armature, &poses, bone));
            nodes.push(Value::Object(node));
            let me = node_of.get(bone.name.as_str()).copied().unwrap_or(first);
            match bone.parent.as_deref().and_then(|parent| node_of.get(parent)) {
                Some(parent) => {
                    if let Some(list) = children.get_mut(parent - first) {
                        list.push(me);
                    }
                }
                None => roots.push(me),
            }
        }
        for (slot, list) in children.into_iter().enumerate() {
            if let (Some(Value::Object(map)), false) = (nodes.get_mut(first + slot), list.is_empty()) {
                map.insert("children".into(), json!(list));
            }
        }
        if let Some(Value::Object(map)) = nodes.get_mut(armature_node) {
            let mut list: Vec<Value> = map.get("children").and_then(Value::as_array).cloned().unwrap_or_default();
            list.extend(roots.iter().map(|root| json!(root)));
            map.insert("children".into(), Value::Array(list));
        }
        rigs.joints.push(Joints { armature: *id, nodes: (first..first + armature.bones.len()).collect() });
    }
    for (node, mesh_id, plan) in skinned {
        if !plan.attributes.morphs.is_empty() {
            rigs.morphed.push((*node, *mesh_id));
        }
        let Some(rig) = plan.rig else { continue };
        let (Some(armature), Some(joints)) = (armature_of(scene, rig), rigs.joints.iter().find(|joints| joints.armature == rig)) else { continue };
        let armature_world = scene.world_matrix(rig)?;
        let mesh_world = to_gltf_world(scene.world_matrix(*mesh_id)?, false);
        let inverse_binds: Vec<Mat4> =
            armature.bones.iter().map(|bone| joint_world(armature_world, bone.rest_matrix()).inverse() * mesh_world).collect();
        let matrices = writer.matrices(&inverse_binds);
        let armature_node = ids.iter().position(|id| *id == rig);
        let mut skin = json!({ "name": scene.object(rig)?.name, "joints": joints.nodes, "inverseBindMatrices": matrices });
        if let (Some(armature_node), Some(map)) = (armature_node, skin.as_object_mut()) {
            map.insert("skeleton".into(), json!(armature_node));
        }
        rigs.skins.push(skin);
        if let Some(Value::Object(map)) = nodes.get_mut(*node) {
            map.insert("skin".into(), json!(rigs.skins.len() - 1));
        }
    }
    Ok(rigs)
}

/// The frame range keys of `channels` (target, named properties) cover.
fn key_range<'a>(channels: impl Iterator<Item = &'a kition_scene_model::Channel>) -> Option<(f32, f32)> {
    channels.filter_map(|channel| Some((channel.keys.first()?.frame, channel.keys.last()?.frame))).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Pose and shape key animation as glTF channels and samplers (sampler indices from 0), each
/// joint and morphed mesh sampled as an object's node is (see `gltf_anim`); `ids` are the objects
/// written.
pub(super) fn export_animation(scene: &Scene, ids: &[Id], rigs: &Rigs, writer: &mut Writer) -> Result<Option<Tracks>, SceneError> {
    let fps = scene.animation.timeline.fps;
    let mut tracks = Tracks::default();
    let mut stepper = scene.clone();
    let written = scene.with_followed(ids);
    for joints in &rigs.joints {
        let Some(armature) = armature_of(scene, joints.armature) else { continue };
        let bone_channels = || {
            scene.animation.channels.iter().filter(|channel| {
                channel.target == joints.armature && matches!(channel.property, Property::BoneLocation | Property::BoneRotation | Property::BoneScale)
            })
        };
        // Constrained and driven bones move with what they follow: every bone is sampled over
        // every key in the scene, at every frame.
        let constrained =
            armature.bones.iter().flat_map(|bone| &bone.constraints).any(Constraint::acts) || bone_channels().any(|channel| channel.driver.is_some());
        let mut plans: BTreeMap<usize, Sampling> = BTreeMap::new();
        if constrained {
            let Some((start, end)) = super::anim::key_range(scene, joints.armature, &written) else { continue };
            for index in 0..armature.bones.len() {
                let mut plan = Sampling::new(start, end);
                plan.dense();
                plans.insert(index, plan);
            }
        } else {
            for channel in bone_channels() {
                let (Some(index), Some(start), Some(end)) =
                    (armature.bones.iter().position(|bone| bone.name == channel.path), channel.keys.first(), channel.keys.last())
                else {
                    continue;
                };
                let plan = plans.entry(index).or_insert_with(|| Sampling::new(start.frame, end.frame));
                plan.add(&channel.keys, !channel.modifiers.is_empty(), channel.property == Property::BoneRotation);
            }
        }
        if plans.is_empty() {
            continue;
        }
        // Every joint's local transform at a frame, worked out once per frame.
        let mut cache: HashMap<u32, Vec<Vec<f32>>> = HashMap::new();
        let mut locals = |frame: f32| -> Vec<Vec<f32>> {
            cache
                .entry(frame.to_bits())
                .or_insert_with(|| {
                    stepper.go_to_frame(frame);
                    let Some(armature) = armature_of(&stepper, joints.armature) else { return Vec::new() };
                    let poses = kition_scene_model::constraints::bone_matrices(&stepper, joints.armature, 0);
                    armature.bones.iter().map(|bone| super::anim::trs(joint_local(armature, &poses, bone))).collect()
                })
                .clone()
        };
        let poses = kition_scene_model::constraints::bone_matrices(scene, joints.armature, 0);
        for (index, plan) in plans {
            let (Some(bone), Some(node)) = (armature.bones.get(index), joints.nodes.get(index)) else { continue };
            let rest = super::anim::trs(joint_local(armature, &poses, bone));
            let samples = super::anim::sample(&plan, Layout::Transform, &mut |frame| {
                locals(frame).get(index).cloned().ok_or_else(|| invalid("a bone went missing while its animation was sampled"))
            })?;
            write_transform(&mut tracks, writer, *node, &samples, &rest, plan.mode == Mode::Step, fps);
        }
    }
    for (node, mesh_id) in &rigs.morphed {
        let key_channels = || scene.animation.channels.iter().filter(|channel| channel.target == *mesh_id && channel.property == Property::ShapeKey);
        let Some((start, end)) = key_range(key_channels()) else { continue };
        let mut plan = Sampling::new(start, end);
        for channel in key_channels() {
            plan.add(&channel.keys, !channel.modifiers.is_empty() || channel.driver.is_some(), false);
        }
        let rest: Vec<f32> = scene.object(*mesh_id)?.mesh().map(|mesh| mesh.shape_keys.iter().map(|key| key.value).collect()).unwrap_or_default();
        let samples = super::anim::sample(&plan, Layout::Weights, &mut |frame| {
            stepper.go_to_frame(frame);
            Ok(stepper
                .object(*mesh_id)
                .ok()
                .and_then(|object| object.mesh())
                .map(|mesh| mesh.shape_keys.iter().map(|key| key.value).collect())
                .unwrap_or_default())
        })?;
        let frames: Vec<f32> = samples.iter().map(|(frame, _)| *frame).collect();
        let values: Vec<&[f32]> = samples.iter().map(|(_, value)| value.as_slice()).collect();
        if values.iter().any(|value| value.len() != rest.len()) || rest.is_empty() {
            continue;
        }
        tracks.write(writer, *node, "weights", &frames, &values, &rest, false, plan.mode == Mode::Step, fps);
    }
    Ok((!tracks.channels.is_empty()).then_some(tracks))
}

// ---------------------------------------------------------------------------------------------
// Import

/// What a primitive's vertices carry beside positions: joint indices and weights, and the
/// morph targets' position offsets (Y-up).
#[derive(Debug, Clone, Default)]
pub(super) struct Extras {
    pub joints: Vec<Vec<(u32, f32)>>,
    pub targets: Vec<Vec<Vec3>>,
}

fn element(view: &View<'_>, element: usize, slot: usize) -> Option<f32> {
    let at = element * view.stride;
    match view.component {
        FLOAT => read_u32(view.data, at + slot * 4).map(f32::from_bits).filter(|value| value.is_finite()),
        UNSIGNED_BYTE => view.data.get(at + slot).map(|byte| f32::from(*byte)),
        UNSIGNED_SHORT => {
            view.data.get(at + slot * 2..at + slot * 2 + 2).and_then(|bytes| Some(f32::from(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]))))
        }
        _ => None,
    }
}

/// The numbers of a primitive's joint sets that have their joints and their weights, in order.
pub(super) fn joint_sets(primitive: &Value) -> Vec<usize> {
    let Some(attributes) = primitive.get("attributes").and_then(Value::as_object) else { return Vec::new() };
    let numbers = attributes.keys().filter_map(|name| name.strip_prefix("JOINTS_")?.parse::<usize>().ok());
    let mut sets: Vec<usize> = numbers.filter(|set| attributes.contains_key(&format!("WEIGHTS_{set}"))).collect();
    sets.sort_unstable();
    sets.dedup();
    sets
}

/// Reads the joint and weight sets and the targets' POSITION of a primitive with `count` vertices.
pub(super) fn read_extras(document: &Document<'_>, primitive: &Value, count: usize) -> Result<Extras, SceneError> {
    let mut extras = Extras::default();
    let sets = joint_sets(primitive);
    if sets.len() > kition_scene_model::armature::MAX_BONES.div_ceil(4) {
        return Err(invalid("a primitive has too many joint sets"));
    }
    let mut views = Vec::with_capacity(sets.len());
    for set in &sets {
        let attribute = |name: &str| {
            primitive
                .get("attributes")
                .and_then(|values| usize_of(values, &format!("{name}_{set}")))
                .ok_or_else(|| invalid("a primitive has incomplete joint and weight sets"))
        };
        let joints = document.accessor(attribute("JOINTS")?)?;
        let weights = document.accessor(attribute("WEIGHTS")?)?;
        if joints.count != count || weights.count != count || joints.components != 4 || weights.components != 4 || joints.component == FLOAT {
            return Err(invalid("a primitive's joints or weights do not match its vertices"));
        }
        let scale = match weights.component {
            UNSIGNED_BYTE => 255.0,
            UNSIGNED_SHORT => 65535.0,
            _ => 1.0,
        };
        views.push((joints, weights, scale));
    }
    if !views.is_empty() {
        extras.joints.reserve(count);
        for vertex in 0..count {
            let mut influences = Vec::with_capacity(sets.len() * 4);
            for (joints, weights, scale) in &views {
                for slot in 0..4 {
                    let (Some(j), Some(w)) = (element(joints, vertex, slot), element(weights, vertex, slot)) else {
                        return Err(invalid("a primitive's joints or weights cannot be read"));
                    };
                    if w > 0.0 {
                        influences.push((j as u32, (w / scale).min(1.0)));
                    }
                }
            }
            // A joint can occupy any slot in any set. Weld by influence, ignoring padding.
            influences.sort_unstable_by_key(|(joint, weight)| (*joint, weight.to_bits()));
            extras.joints.push(influences);
        }
    }
    for target in primitive.get("targets").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        match usize_of(target, "POSITION") {
            Some(position) => {
                let offsets = document.vec3s(position)?;
                if offsets.len() != count {
                    return Err(invalid("a morph target does not match its primitive's vertices"));
                }
                extras.targets.push(offsets);
            }
            None => extras.targets.push(vec![Vec3::ZERO; count]),
        }
    }
    Ok(extras)
}

/// The data that can make coincident vertices move apart. Borrow the columns so
/// the weld table does not need another copy of every morph target.
struct Deformation<'a> {
    extras: &'a Extras,
    vertex: usize,
    skinned: bool,
}

impl Deformation<'_> {
    fn joints(&self) -> &[(u32, f32)] {
        self.extras.joints.get(self.vertex).filter(|_| self.skinned).map_or(&[], Vec::as_slice)
    }

    fn offsets(&self) -> impl Iterator<Item = [u32; 3]> {
        self.extras.targets.iter().map(|target| target.get(self.vertex).copied().unwrap_or_default().to_array().map(crate::float_key))
    }
}

impl PartialEq for Deformation<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.joints() == other.joints() && self.offsets().eq(other.offsets())
    }
}

impl Eq for Deformation<'_> {}

impl Hash for Deformation<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for (joint, weight) in self.joints() {
            (joint, weight.to_bits()).hash(state);
        }
        for offset in self.offsets() {
            offset.hash(state);
        }
    }
}

/// The vertices of a mesh, those at one place joined unless something moves them apart: a shape key,
/// or for a `skinned` mesh the joints. Without a skin the joints move nothing.
pub(super) fn weld(positions: &[Vec3], extras: &Extras, skinned: bool) -> (Vec<Vec3>, Vec<u32>) {
    let skinned = skinned && extras.joints.iter().any(|joints| !joints.is_empty());
    if extras.targets.is_empty() && !skinned {
        return crate::weld_exact(positions);
    }
    crate::weld_by(positions, |vertex| Deformation { extras, vertex, skinned })
}

/// The groups (named `joint <k>` until the skin is known) and shape keys of a mesh welded from
/// raw vertices: each welded vertex takes the first raw vertex's values (`remap` raw → welded).
/// `fits` refuses the bytes they take, before they are taken: a group has a weight for every vertex.
pub(super) fn welded_extras(
    raw: &Extras,
    remap: &[u32],
    welded: usize,
    names: &[String],
    weights: &[f32],
    fits: &dyn Fn(u64) -> Result<(), SceneError>,
) -> Result<(Vec<VertexGroup>, Vec<ShapeKey>), SceneError> {
    let mut taken = vec![false; welded];
    let mut joints: BTreeSet<u32> = BTreeSet::new();
    for (target, extras) in remap.iter().zip(&raw.joints) {
        let Some(taken) = taken.get_mut(*target as usize).filter(|taken| !**taken) else { continue };
        *taken = true;
        joints.extend(extras.iter().map(|(joint, _)| *joint));
    }
    let bytes = joints.len() * size_of::<f32>() + raw.targets.len() * size_of::<Vec3>();
    fits((bytes as u64).saturating_mul(welded as u64))?;
    taken.fill(false);
    let mut groups: BTreeMap<u32, Vec<f32>> = BTreeMap::new();
    let mut keys: Vec<Vec<Vec3>> = vec![vec![Vec3::ZERO; welded]; raw.targets.len()];
    for (raw_index, target) in remap.iter().enumerate() {
        let target = *target as usize;
        if taken.get(target).copied().unwrap_or(true) {
            continue;
        }
        if let Some(flag) = taken.get_mut(target) {
            *flag = true;
        }
        for (joint, weight) in raw.joints.get(raw_index).into_iter().flatten() {
            let list = groups.entry(*joint).or_insert_with(|| vec![0.0; welded]);
            if let Some(slot) = list.get_mut(target) {
                *slot += *weight;
            }
        }
        for (key, offsets) in keys.iter_mut().zip(&raw.targets) {
            if let (Some(slot), Some(offset)) = (key.get_mut(target), offsets.get(raw_index)) {
                *slot = crate::from_y_up(*offset);
            }
        }
    }
    let groups = groups
        .into_iter()
        .map(|(joint, weights)| VertexGroup {
            name: format!("joint {joint}"),
            weights: weights.into_iter().map(|weight| weight.clamp(0.0, 1.0)).collect(),
        })
        .collect();
    let mut used = BTreeSet::new();
    let shape_keys = keys
        .into_iter()
        .enumerate()
        .map(|(index, offsets)| {
            let base = names.get(index).cloned().filter(|name| !name.is_empty()).unwrap_or_else(|| format!("Key {}", index + 1));
            let name = kition_scene_model::scene::unique_name(&base, |candidate| used.contains(candidate));
            used.insert(name.clone());
            ShapeKey { name, offsets, value: weights.get(index).copied().filter(|value| value.is_finite()).unwrap_or(0.0) }
        })
        .collect();
    Ok((groups, shape_keys))
}

/// The skins of a file: for each, its joints, inverse bind matrices, and the node its root
/// joints hang from.
#[derive(Debug, Clone)]
pub(super) struct Skin {
    pub joints: Vec<usize>,
    pub inverse_binds: Option<Vec<Mat4>>,
}

pub(super) fn read_skins(document: &Document<'_>) -> Result<Vec<Skin>, SceneError> {
    let mut out = Vec::new();
    for skin in document.list("skins") {
        let joints: Vec<usize> = skin
            .get("joints")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("a skin has no joints"))?
            .iter()
            .map(|value| value.as_u64().and_then(|value| usize::try_from(value).ok()).ok_or_else(|| invalid("a skin's joint is not a node index")))
            .collect::<Result<_, _>>()?;
        if joints.len() > kition_scene_model::armature::MAX_BONES || joints.iter().any(|joint| *joint >= document.list("nodes").len()) {
            return Err(invalid("a skin names joints that are not there, or too many"));
        }
        let inverse_binds = match usize_of(skin, "inverseBindMatrices") {
            Some(accessor) => {
                let view = document.accessor(accessor)?;
                if view.component != FLOAT || view.components != 16 || view.count != joints.len() {
                    return Err(invalid("a skin's inverse bind matrices do not match its joints"));
                }
                let mut matrices = Vec::with_capacity(view.count);
                for index in 0..view.count {
                    let mut values = [0f32; 16];
                    for (slot, value) in values.iter_mut().enumerate() {
                        *value = element(&view, index, slot).ok_or_else(|| invalid("an inverse bind matrix is not finite"))?;
                    }
                    matrices.push(Mat4::from_cols_array(&values));
                }
                Some(matrices)
            }
            None => None,
        };
        out.push(Skin { joints, inverse_binds });
    }
    Ok(out)
}

/// Every node's world matrix (glTF space) and parent.
pub(super) fn node_worlds(document: &Document<'_>) -> Result<(Vec<Mat4>, Vec<Option<usize>>), SceneError> {
    let nodes = document.list("nodes");
    let mut parent = vec![None; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        for child in node.get("children").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            if let Some(slot) = child.as_u64().and_then(|value| usize::try_from(value).ok()).and_then(|child| parent.get_mut(child)) {
                *slot = Some(index);
            }
        }
    }
    let mut worlds = vec![None; nodes.len()];
    for start in 0..nodes.len() {
        let mut chain = vec![start];
        while let Some(&last) = chain.last() {
            match parent.get(last).copied().flatten() {
                Some(up) if worlds.get(up).copied().flatten().is_none() => {
                    if chain.contains(&up) || chain.len() > nodes.len() {
                        return Err(invalid("the node hierarchy has a cycle"));
                    }
                    chain.push(up);
                }
                _ => break,
            }
        }
        for node in chain.into_iter().rev() {
            if worlds.get(node).copied().flatten().is_some() {
                continue;
            }
            let above = parent.get(node).copied().flatten().and_then(|up| worlds.get(up).copied().flatten()).unwrap_or(Mat4::IDENTITY);
            let world = above * super::node_matrix(nodes.get(node).ok_or_else(|| invalid("a node is not there"))?)?;
            if let Some(slot) = worlds.get_mut(node) {
                *slot = Some(world);
            }
        }
    }
    Ok((worlds.into_iter().map(|world| world.unwrap_or(Mat4::IDENTITY)).collect(), parent))
}

fn orthonormal(matrix: Mat3) -> Mat3 {
    let y = matrix.y_axis.normalize_or(Vec3::Y);
    let z = (matrix.z_axis - y * y.dot(matrix.z_axis)).normalize_or(y.any_orthonormal_vector());
    Mat3::from_cols(y.cross(z), y, z)
}

/// The armature a skin makes, in the space of armature world matrix `armature_world` (scene,
/// Z-up): bones in the skin's joint order, rest frames from the bind matrices (or the joints as
/// they stand), poses from the joints' node transforms. `mesh_world` is the glTF world matrix of
/// a mesh the skin deforms (for the bind matrices).
pub(super) fn build_armature(
    document: &Document<'_>,
    skin: &Skin,
    worlds: &[Mat4],
    parents: &[Option<usize>],
    armature_world: Mat4,
    mesh_world: Option<Mat4>,
) -> Armature {
    let nodes = document.list("nodes");
    let joint_set: BTreeSet<usize> = skin.joints.iter().copied().collect();
    let to_armature = armature_world.inverse() * y_up().inverse();
    // Names, unique.
    let mut names: Vec<String> = Vec::with_capacity(skin.joints.len());
    for (index, joint) in skin.joints.iter().enumerate() {
        let base =
            nodes.get(*joint).and_then(|node| node.get("name")).and_then(Value::as_str).map_or_else(|| format!("Bone {index}"), str::to_string);
        let name = kition_scene_model::scene::unique_name(&base, |candidate| names.iter().any(|other| other == candidate));
        names.push(name);
    }
    let rest: Vec<Mat4> = skin
        .joints
        .iter()
        .enumerate()
        .map(|(index, joint)| {
            let bind = match (&skin.inverse_binds, mesh_world) {
                (Some(binds), Some(mesh)) => binds.get(index).map(|inverse| mesh * inverse.inverse()),
                _ => None,
            };
            to_armature * bind.unwrap_or_else(|| worlds.get(*joint).copied().unwrap_or(Mat4::IDENTITY))
        })
        .collect();
    let parent_of = |index: usize| -> Option<usize> {
        let mut current = skin.joints.get(index).and_then(|joint| parents.get(*joint).copied().flatten());
        while let Some(node) = current {
            if joint_set.contains(&node) {
                return skin.joints.iter().position(|joint| *joint == node);
            }
            current = parents.get(node).copied().flatten();
        }
        None
    };
    let mut bones = Vec::with_capacity(skin.joints.len());
    let mut lengths = vec![0f32; skin.joints.len()];
    for index in 0..skin.joints.len() {
        let frame = rest.get(index).copied().unwrap_or(Mat4::IDENTITY);
        let head = frame.w_axis.truncate();
        let axis = orthonormal(Mat3::from_mat4(frame));
        // The nearest child head ahead along +Y gives the length.
        let ahead: Option<f32> = (0..skin.joints.len())
            .filter(|child| parent_of(*child) == Some(index))
            .filter_map(|child| {
                let offset = rest.get(child)?.w_axis.truncate() - head;
                let along = offset.dot(axis.y_axis);
                (along > 1e-4 && (offset - axis.y_axis * along).length() < along * 0.2).then_some(along)
            })
            .reduce(f32::min);
        let length =
            ahead.or_else(|| parent_of(index).and_then(|parent| lengths.get(parent).copied()).filter(|length| *length > 1e-4)).unwrap_or(1.0);
        if let Some(slot) = lengths.get_mut(index) {
            *slot = length;
        }
        let tail = head + axis.y_axis * length;
        let mut bone = Bone::new(names.get(index).cloned().unwrap_or_default(), head, tail);
        bone.roll = roll_towards(axis.y_axis, axis.z_axis);
        bone.parent = parent_of(index).and_then(|parent| names.get(parent).cloned());
        bones.push(bone);
    }
    let mut armature = Armature { bones };
    pose_from(&mut armature, &skin.joints, worlds, to_armature);
    armature
}

/// Sets each bone's pose so its posed frame is its joint's world frame now.
fn pose_from(armature: &mut Armature, joints: &[usize], worlds: &[Mat4], to_armature: Mat4) {
    let posed: Vec<Mat4> = joints.iter().map(|joint| to_armature * worlds.get(*joint).copied().unwrap_or(Mat4::IDENTITY)).collect();
    let rests: Vec<Mat4> = armature.bones.iter().map(Bone::rest_matrix).collect();
    let parents: Vec<Option<usize>> = armature
        .bones
        .iter()
        .map(|bone| bone.parent.as_deref().and_then(|parent| armature.bones.iter().position(|other| other.name == parent)))
        .collect();
    for (index, bone) in armature.bones.iter_mut().enumerate() {
        let (Some(rest), Some(now)) = (rests.get(index), posed.get(index)) else { continue };
        let parent = match parents.get(index).copied().flatten() {
            Some(parent) => {
                let (Some(parent_rest), Some(parent_now)) = (rests.get(parent), posed.get(parent)) else { continue };
                Some((*parent_rest, *parent_now))
            }
            None => None,
        };
        if let Some((location, rotation, scale)) = pose_of(*rest, parent, *now) {
            bone.pose.location = location;
            bone.pose.rotation = rotation;
            bone.pose.scale = scale;
        }
    }
}

/// The pose (location, Euler rotation, scale) that puts a bone resting at `rest` (under a
/// parent resting at, and posed to, `parent`) at the posed frame `now`.
fn pose_of(rest: Mat4, parent: Option<(Mat4, Mat4)>, now: Mat4) -> Option<(Vec3, Vec3, Vec3)> {
    let local = match parent {
        Some((parent_rest, parent_now)) => rest.inverse() * parent_rest * parent_now.inverse() * now,
        None => rest.inverse() * now,
    };
    let (scale, rotation, location) = local.to_scale_rotation_translation();
    if !(scale.is_finite() && rotation.is_finite() && location.is_finite()) {
        return None;
    }
    let location = if location.length() < 1e-6 { Vec3::ZERO } else { location };
    let mut euler = matrix_euler(Mat3::from_quat(rotation));
    if euler.abs_diff_eq(Vec3::ZERO, 1e-6) {
        euler = Vec3::ZERO;
    }
    let scale = if scale.abs_diff_eq(Vec3::ONE, 1e-6) { Vec3::ONE } else { scale };
    Some((location, euler, scale))
}

/// The pose and shape key keys of each of the file's clips: joints of skin `armatures[k].0`
/// belong to the imported armature object `armatures[k].1` (with world matrix `armatures[k].2`,
/// made from node `armatures[k].4` when there is one), and morphed meshes `meshes` map node →
/// (object, key names, key values at rest).
///
/// A bone's pose follows its joint and the nodes between it and its parent joint (or, for a
/// root joint, the armature's node, whose own motion is the armature object's); a clip moves a
/// bone when it animates one of them, at their keys' times.
pub(super) fn import_animation(
    document: &Document<'_>,
    clips: &[super::anim::ClipData],
    participants: &super::anim::Participants,
    armatures: &[(Skin, usize, Mat4, Armature, Option<usize>)],
    meshes: &[(usize, usize, Vec<String>, Vec<f32>)],
    budget: &mut usize,
) -> Result<Vec<Vec<ImportedChannel>>, SceneError> {
    let mut out: Vec<Vec<ImportedChannel>> = vec![Vec::new(); clips.len()];
    if clips.is_empty() {
        return Ok(out);
    }
    let nodes = document.list("nodes");
    let (worlds, parents) = node_worlds(document)?;
    for (skin, object, armature_world, armature, armature_node) in armatures {
        let to_armature = armature_world.inverse() * y_up().inverse();
        // Each joint's chain: the nodes from below the armature's node down to it, top first.
        let mut chains: Vec<Vec<usize>> = Vec::with_capacity(skin.joints.len());
        // Each chain's frame above it: the armature node's world at rest (or none, for a chain
        // that does not hang from it).
        let mut bases: Vec<Mat4> = Vec::with_capacity(skin.joints.len());
        for joint in &skin.joints {
            let mut chain = vec![*joint];
            let mut base = Mat4::IDENTITY;
            while let Some(up) = chain.last().and_then(|last| parents.get(*last).copied().flatten()) {
                if Some(up) == *armature_node {
                    base = worlds.get(up).copied().unwrap_or(Mat4::IDENTITY);
                    break;
                }
                if chain.len() > nodes.len() {
                    return Err(invalid("the node hierarchy has a cycle"));
                }
                chain.push(up);
            }
            chain.reverse();
            chains.push(chain);
            bases.push(base);
        }
        let rests: Vec<Mat4> = armature.bones.iter().map(Bone::rest_matrix).collect();
        let parent_of: Vec<Option<usize>> = armature
            .bones
            .iter()
            .map(|bone| bone.parent.as_deref().and_then(|parent| armature.bones.iter().position(|other| other.name == parent)))
            .collect();
        for (index, bone) in armature.bones.iter().enumerate() {
            let Some(chain) = chains.get(index) else { continue };
            let parent = parent_of.get(index).copied().flatten();
            let above: BTreeSet<usize> =
                parent.and_then(|parent| chains.get(parent)).map(|chain| chain.iter().copied().collect()).unwrap_or_default();
            // The nodes whose motion is this bone's own.
            let own: Vec<usize> = chain.iter().copied().filter(|node| !above.contains(node)).collect();
            if !clips.iter().any(|clip| own.iter().any(|node| clip.transforms(*node).is_some())) {
                continue;
            }
            let rest_pose = [
                bone.pose.location.x,
                bone.pose.location.y,
                bone.pose.location.z,
                bone.pose.rotation.x,
                bone.pose.rotation.y,
                bone.pose.rotation.z,
                bone.pose.scale.x,
                bone.pose.scale.y,
                bone.pose.scale.z,
            ];
            let mut moves: super::anim::Moves = Vec::with_capacity(clips.len());
            for clip in clips {
                let tracks: Vec<&BTreeMap<String, super::anim::Sampler>> = own.iter().filter_map(|node| clip.transforms(*node)).collect();
                if tracks.is_empty() {
                    moves.push(None);
                    continue;
                }
                let mut times: Vec<f32> = tracks.iter().flat_map(|paths| paths.values().flat_map(|sampler| sampler.times.iter().copied())).collect();
                times.sort_by(f32::total_cmp);
                times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                spend(budget, times.len().saturating_mul(chain.len().max(1)))?;
                let step = tracks.iter().all(|paths| paths.values().all(|sampler| sampler.step));
                // A node's local matrix at `time` in this clip (at rest where it does not move).
                let local_at = |node: usize, time: f32| -> Result<Mat4, SceneError> {
                    let rest = super::node_matrix(nodes.get(node).ok_or_else(|| invalid("a node is not there"))?)?;
                    let Some(paths) = clip.transforms(node) else { return Ok(rest) };
                    let (rest_scale, rest_rotation, rest_translation) = rest.to_scale_rotation_translation();
                    let vec3 =
                        |path: &str, rest: Vec3| paths.get(path).and_then(|sampler| sampler.at(time)).map_or(rest, |value| Vec3::from_slice(&value));
                    let rotation = paths
                        .get("rotation")
                        .and_then(|sampler| sampler.at(time))
                        .map_or(rest_rotation, |value| Quat::from_slice(&value).normalize());
                    Ok(Mat4::from_scale_rotation_translation(vec3("scale", rest_scale), rotation, vec3("translation", rest_translation)))
                };
                let posed = |bone: usize, time: f32| -> Result<Mat4, SceneError> {
                    let (Some(chain), Some(base)) = (chains.get(bone), bases.get(bone)) else { return Ok(to_armature) };
                    let mut world = *base;
                    for node in chain {
                        world *= local_at(*node, time)?;
                    }
                    Ok(to_armature * world)
                };
                let mut keys: Vec<[f32; 9]> = Vec::with_capacity(times.len());
                let mut previous: Option<Vec3> = None;
                for time in &times {
                    let now = posed(index, *time)?;
                    let parent_frames = match parent.and_then(|parent| Some((parent, rests.get(parent)?))) {
                        Some((parent, parent_rest)) => Some((*parent_rest, posed(parent, *time)?)),
                        None => None,
                    };
                    let rest = rests.get(index).copied().unwrap_or(Mat4::IDENTITY);
                    let (location, mut euler, scale) =
                        pose_of(rest, parent_frames, now).unwrap_or((bone.pose.location, bone.pose.rotation, bone.pose.scale));
                    // The angles nearest the ones before, so that playing does not jump between two keys.
                    if let Some(last) = previous {
                        euler = nearest_euler(euler, last);
                    }
                    previous = Some(euler);
                    keys.push([location.x, location.y, location.z, euler.x, euler.y, euler.z, scale.x, scale.y, scale.z]);
                }
                moves.push(Some((times, keys, step)));
            }
            super::anim::emit(
                clips,
                participants,
                &moves,
                rest_pose,
                [Property::BoneLocation, Property::BoneRotation, Property::BoneScale],
                *object,
                &bone.name,
                &mut out,
                budget,
            )?;
        }
    }
    for (node, object, names, rests) in meshes {
        let animated: Vec<Option<&super::anim::Sampler>> =
            clips.iter().map(|clip| clip.nodes.get(node).and_then(|paths| paths.get("weights"))).collect();
        if animated.iter().all(Option::is_none) {
            continue;
        }
        for (slot, name) in names.iter().enumerate() {
            let rest = rests.get(slot).copied().unwrap_or(0.0);
            let per_clip: Vec<Option<Vec<(f32, f32)>>> = animated
                .iter()
                .map(|found| {
                    found.map(|sampler| {
                        sampler.times.iter().zip(&sampler.values).filter_map(|(time, value)| Some((*time, *value.get(slot)?))).collect()
                    })
                })
                .collect();
            let away = per_clip.iter().flatten().any(|keys| keys.iter().any(|(_, value)| (value - rest).abs() > 1e-5));
            if !away {
                continue;
            }
            for (((clip, (found, keys)), list), animates) in clips.iter().zip(animated.iter().zip(per_clip)).zip(out.iter_mut()).zip(participants) {
                let (mut keys, step) = match (keys, found) {
                    (Some(keys), Some(sampler)) => (keys, sampler.step),
                    _ => match clip.span {
                        Some((first, last)) if animates.contains(object) => (vec![(first, rest), (last, rest)], false),
                        _ => continue,
                    },
                };
                if let (Some(&(start, value)), Some(&(end, _))) = (keys.first(), keys.last())
                    && keys.len() > 2
                    && keys.iter().all(|(_, other)| (other - value).abs() <= 1e-6)
                {
                    keys = vec![(start, value), (end, value)];
                }
                keys.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-7);
                if keys.is_empty() {
                    continue;
                }
                spend(budget, keys.len())?;
                list.push(ImportedChannel {
                    object: *object,
                    property: Property::ShapeKey,
                    index: 0,
                    path: name.clone(),
                    keys,
                    interpolation: if step { Interpolation::Constant } else { Interpolation::Linear },
                });
            }
        }
    }
    Ok(out)
}

/// Gives the groups of a skinned mesh their bones' names (`joint <k>` → the skin's k-th joint).
pub(super) fn name_groups(mesh: &mut Mesh, bones: &[String]) {
    mesh.groups
        .retain(|group| group.name.strip_prefix("joint ").and_then(|index| index.parse::<usize>().ok()).is_some_and(|index| index < bones.len()));
    for group in &mut mesh.groups {
        if let Some(name) = group.name.strip_prefix("joint ").and_then(|index| index.parse::<usize>().ok()).and_then(|index| bones.get(index)) {
            group.name = name.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_joint_frame_runs_along_its_bone() {
        let bone = Bone::new("B", Vec3::ZERO, Vec3::Z);
        let world = joint_world(Mat4::IDENTITY, bone.rest_matrix());
        // A bone standing up in a Z-up scene is a joint with no rotation in Y-up glTF.
        assert!(world.abs_diff_eq(Mat4::IDENTITY, 1e-6), "{world}");
    }
}
