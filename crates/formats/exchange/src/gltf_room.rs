//! How much memory the meshes of a glTF file take, reckoned before it is taken: a small file can
//! name one accessor from any number of primitives, morph targets and nodes. Only what reading it
//! really allocates is counted, so a file is refused for what it holds, never for what it might.

use std::collections::{BTreeSet, HashMap};

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::vertex_data::{ShapeKey, VertexGroup};
use kition_scene_model::{Mesh, SceneError, SharedMesh};
use serde_json::Value;

use super::{Document, LINES, LeftOut, POINTS, TRIANGLE_FAN, TRIANGLE_STRIP, TRIANGLES, import_mesh, mode_read, usize_of};
use crate::{MAX_ITEMS, invalid};

/// The most memory a file's meshes may take together. A page's engine has 4 GB in all.
const MOST: u64 = if cfg!(target_pointer_width = "64") { 16_000_000_000 } else { 3_500_000_000 };
/// How many times over a file may take the bytes it brings, when that is more: what a large file
/// holds itself is some dozens of times as large once read.
const TIMES: u64 = 64;

fn size<T>(count: usize) -> u64 {
    (count as u64).saturating_mul(size_of::<T>() as u64)
}

/// The memory the meshes of one file may take, and what is taken of it: by what its compressed meshes
/// unpacked to, which stays until the file is read, and by the meshes read so far.
pub(super) struct Room {
    most: u64,
    held: u64,
}

impl Room {
    /// The room for `document`: `most`, or more for a large file.
    fn of(document: &Document<'_>, most: u64) -> Self {
        // The buffers the file lists: what its compressed meshes unpacked to comes after them.
        let own = document.list("buffers").len();
        let bytes = |buffers: &[Vec<u8>]| buffers.iter().map(|buffer| buffer.len() as u64).sum::<u64>();
        let brought = bytes(document.buffers.get(..own).unwrap_or_default());
        let unpacked = bytes(document.buffers.get(own..).unwrap_or_default());
        // An address of 32 bits reaches no further, however large the file.
        Self { most: if cfg!(target_pointer_width = "64") { most.max(brought.saturating_mul(TIMES)) } else { most }, held: unpacked }
    }

    /// Refuses `more` bytes beside those held when they do not fit.
    pub(super) fn check(&self, more: u64) -> Result<(), SceneError> {
        let all = self.held.saturating_add(more);
        if all <= self.most {
            return Ok(());
        }
        let gigabytes = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
        Err(invalid(format!(
            "the file's meshes are too large together: they take {} of memory, and an import may take {}",
            gigabytes(all),
            gigabytes(self.most)
        )))
    }

    fn hold(&mut self, bytes: u64) -> Result<(), SceneError> {
        self.check(bytes)?;
        self.held = self.held.saturating_add(bytes);
        Ok(())
    }
}

/// What reading `mesh` takes, from the counts of its accessors: its vertices with all they carry,
/// its faces and its edges. (A count past [`MAX_ITEMS`] is refused where the accessor is read.)
pub(super) fn reading(document: &Document<'_>, mesh: &Value) -> u64 {
    let count = |accessor: usize| {
        document.list("accessors").get(accessor).and_then(|accessor| usize_of(accessor, "count")).filter(|count| *count <= MAX_ITEMS).unwrap_or(0)
    };
    // A position, a normal, a texture coordinate, joints with weights, and the vertex it is welded to.
    let vertex = size::<(Vec3, u32)>(1) + size::<Option<Vec3>>(1) + size::<Option<Vec2>>(1) + size::<Vec<(u32, f32)>>(1);
    let (mut vertices, mut targets, mut taken) = (0usize, 0usize, 0u64);
    for primitive in mesh.get("primitives").and_then(Value::as_array).into_iter().flatten() {
        let mode = mode_read(primitive);
        let attribute = |name: &str| primitive.get("attributes").and_then(|attributes| usize_of(attributes, name));
        let Some(position) = attribute("POSITION").filter(|_| mode != POINTS) else { continue };
        let points = count(position);
        let joints = size::<[(u32, f32); 4]>(super::skin::joint_sets(primitive));
        taken = taken.saturating_add((points as u64).saturating_mul(joints));
        let ends = usize_of(primitive, "indices").map_or(points, count);
        vertices = vertices.saturating_add(points);
        targets = targets.max(primitive.get("targets").and_then(Value::as_array).map_or(0, Vec::len));
        // A triangle as the file has it, welded, and as a face; with a coordinate at each corner.
        let coordinates = if attribute("TEXCOORD_0").is_some() { size::<Vec<Vec2>>(1) + size::<Vec2>(3) } else { 0 };
        let face = size::<[u32; 3]>(3) + size::<Vec<u32>>(1) + coordinates;
        let edge = size::<[u32; 2]>(2);
        taken = taken.saturating_add(match mode {
            TRIANGLES => (ends as u64 / 3).saturating_mul(face),
            TRIANGLE_STRIP | TRIANGLE_FAN => (ends as u64).saturating_sub(2).saturating_mul(face),
            LINES => (ends as u64 / 2).saturating_mul(edge),
            _ => (ends as u64).saturating_mul(edge),
        });
    }
    taken.saturating_add((vertices as u64).saturating_mul(vertex.saturating_add(size::<Vec3>(targets))))
}

/// A node that shows a mesh, by what makes its object's mesh one of its own.
struct Use {
    /// It gives the shape keys weights of its own, or an animation does.
    weights: bool,
    /// Its skin names the vertex groups; without one they go.
    skinned: bool,
}

/// What `mesh` takes for the nodes that show it: one they share, and one for each that changes it.
fn held(mesh: &Mesh, uses: &[Use]) -> u64 {
    let lists = |lists: usize, items: usize| size::<Vec<u32>>(lists) + size::<u32>(items);
    let corners = mesh.faces.iter().map(Vec::len).sum();
    let coordinates = size::<Vec<Vec2>>(mesh.uvs.len()) + size::<Vec2>(mesh.uvs.iter().map(Vec::len).sum());
    let keys = size::<ShapeKey>(mesh.shape_keys.len()) + size::<Vec3>(mesh.shape_keys.iter().map(|key| key.offsets.len()).sum());
    let own = size::<Vec3>(mesh.positions.len()) + lists(mesh.faces.len(), corners) + size::<[u32; 2]>(mesh.loose_edges.len()) + coordinates + keys;
    let whole = own + size::<VertexGroup>(mesh.groups.len()) + size::<f32>(mesh.groups.iter().map(|group| group.weights.len()).sum());
    let (mut shared, mut changed) = (0, 0u64);
    for node in uses {
        if !mesh.groups.is_empty() {
            changed = changed.saturating_add(if node.skinned { whole } else { own });
        } else if node.weights && !mesh.shape_keys.is_empty() {
            changed = changed.saturating_add(own);
        } else {
            shared = whole;
        }
    }
    changed.saturating_add(shared)
}

/// A mesh kept for the nodes still to show it: its material, and how many they are.
type Kept = (SharedMesh, Option<usize>, usize);

/// A mesh of the file as it is read: its index, and whether its joints move it. Vertices at one place
/// with other joints stay apart for the nodes with a skin only.
type Read = (usize, bool);

/// Whether a primitive of `mesh` names joints.
fn jointed(mesh: &Value) -> bool {
    let primitives = mesh.get("primitives").and_then(Value::as_array).into_iter().flatten();
    primitives.filter_map(|primitive| primitive.get("attributes")).any(|attributes| attributes.get("JOINTS_0").is_some())
}

/// The meshes of a file as its nodes take them: each is read once, for the first node that shows it
/// (one with joints once more for the nodes without a skin), and all of them share it until one
/// changes it.
pub(super) struct Meshes<'a> {
    document: &'a Document<'a>,
    uses: HashMap<Read, Vec<Use>>,
    kept: HashMap<Read, Kept>,
    /// The meshes with joints.
    jointed: BTreeSet<usize>,
    /// The meshes read before, in one way or the other: what they leave out is said.
    said: BTreeSet<usize>,
    room: Room,
}

impl<'a> Meshes<'a> {
    /// The meshes the nodes under `roots` show, `joints` aside (they are bones); `skins`: how many
    /// skins the file has.
    pub(super) fn of(document: &'a Document<'a>, roots: &[usize], joints: &BTreeSet<usize>, skins: usize) -> Self {
        let index = |value: &Value| value.as_u64().and_then(|value| usize::try_from(value).ok());
        let channels = document.list("animations").iter().filter_map(|clip| clip.get("channels").and_then(Value::as_array)).flatten();
        let weighted: BTreeSet<usize> = channels
            .filter_map(|channel| channel.get("target"))
            .filter(|target| target.get("path").and_then(Value::as_str) == Some("weights"))
            .filter_map(|target| usize_of(target, "node"))
            .collect();
        let nodes = document.list("nodes");
        let jointed: BTreeSet<usize> = document.list("meshes").iter().enumerate().filter(|(_, mesh)| jointed(mesh)).map(|(at, _)| at).collect();
        let mut uses: HashMap<Read, Vec<Use>> = HashMap::new();
        let mut visited = vec![false; nodes.len()];
        let mut stack = roots.to_vec();
        while let Some(at) = stack.pop() {
            // The walk that reads the nodes refuses one that is not there, or there twice.
            let (Some(node), Some(seen)) = (nodes.get(at), visited.get_mut(at)) else { continue };
            if std::mem::replace(seen, true) {
                continue;
            }
            stack.extend(node.get("children").and_then(Value::as_array).into_iter().flatten().filter_map(index));
            if let Some(mesh) = usize_of(node, "mesh").filter(|_| !joints.contains(&at)) {
                let skinned = usize_of(node, "skin").is_some_and(|skin| skin < skins);
                let weights = node.get("weights").is_some_and(Value::is_array) || weighted.contains(&at);
                uses.entry((mesh, skinned && jointed.contains(&mesh))).or_default().push(Use { weights, skinned });
            }
        }
        Self { document, uses, kept: HashMap::new(), jointed, said: BTreeSet::new(), room: Room::of(document, MOST) }
    }

    /// Mesh `index` for the next node that shows it, with its material; `skinned`: the node has a skin.
    pub(super) fn take(
        &mut self,
        index: usize,
        skinned: bool,
        object: &str,
        left_out: &mut LeftOut,
    ) -> Result<(SharedMesh, Option<usize>), SceneError> {
        let read = (index, skinned && self.jointed.contains(&index));
        let (mesh, material, left) = match self.kept.remove(&read) {
            Some(kept) => kept,
            None => {
                let uses = self.uses.get(&read).map_or(&[][..], Vec::as_slice);
                let mut again = LeftOut::default();
                let left_out = if self.said.insert(index) { left_out } else { &mut again };
                let (mesh, material) = import_mesh(self.document, read, &self.room, object, left_out)?;
                self.room.hold(held(&mesh, uses))?;
                (mesh.into(), material, uses.len())
            }
        };
        // The last node takes it as it is, so changing it copies nothing.
        if left > 1 {
            self.kept.insert(read, (mesh.clone(), material, left - 1));
        }
        Ok((mesh, material))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_compressed_meshes_unpacked_to_takes_room_and_makes_none() {
        let json = json!({ "buffers": [{ "byteLength": 10 }] });
        let room = |own: usize, unpacked: &[usize], most: u64| {
            let buffers = std::iter::once(&own).chain(unpacked).map(|length| vec![0; *length]).collect();
            Room::of(&Document { json: &json, buffers, resolve: &|_| None, pictures: Default::default() }, most)
        };
        let takes = |room: &Room, bytes: u64| room.check(bytes).is_ok() && room.check(bytes + 1).is_err();
        assert!(takes(&room(10, &[], 4_000), 4_000));
        assert!(takes(&room(10, &[1_000, 500], 4_000), 2_500), "the unpacked meshes are there while the others are read");
        assert!(room(10, &[4_001], 4_000).check(0).is_err());
        // A large file may take more, by the bytes it brings itself.
        if cfg!(target_pointer_width = "64") {
            assert!(takes(&room(100, &[], 4_000), 6_400));
            assert!(takes(&room(100, &[1_000], 4_000), 5_400));
        }
    }
}
