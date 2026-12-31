//! Collections: which objects the file's scene shows (others are kept in the file for something
//! else to use), and the empties that stand for a whole collection, whose objects are put there.

use std::collections::{HashMap, HashSet};

use kition_scene_exchange::ImportedObject;
use kition_scene_model::ObjectData;
use kition_scene_model::glam::{Mat4, Quat, Vec3};
use kition_scene_model::scene::euler_matrix;

use crate::file::{File, View};
use crate::{list, vector};

/// How deep collections stand in each other's.
const MAX_DEPTH: usize = 8;

/// The blocks of the objects in the scene's view layers; `None` when the file has no view layers
/// that list any.
pub fn shown(scene: View<'_>) -> Option<HashSet<usize>> {
    let bases = list(scene, "view_layers", 1000).flat_map(|layer| list(layer, "object_bases", crate::MAX_OBJECTS));
    let blocks: HashSet<usize> = bases.filter_map(|base| Some(base.target("object")?.index)).collect();
    (!blocks.is_empty()).then_some(blocks)
}

/// An object put where an empty has its collection.
pub struct Copy {
    /// The object it is one more of.
    pub of: usize,
    /// The empty.
    pub at: usize,
    /// Where it stands from there.
    pub offset: Mat4,
}

/// What the objects' links to collections say.
pub struct Collections<'a> {
    file: &'a File,
    index_of: &'a HashMap<usize, usize>,
    /// Each object's world matrix.
    worlds: Vec<Mat4>,
}

impl<'a> Collections<'a> {
    pub fn new(file: &'a File, index_of: &'a HashMap<usize, usize>, objects: &[ImportedObject]) -> Self {
        Self { file, index_of, worlds: worlds(objects) }
    }

    /// Each object's world matrix.
    pub fn worlds(&self) -> &[Mat4] {
        &self.worlds
    }

    /// The copies that the empty `object` (number `at`) stands for, at most `room`.
    pub fn copies(&self, object: View<'a>, at: usize, room: usize) -> Vec<Copy> {
        let mut out = Vec::new();
        self.gather(object, Mat4::IDENTITY, at, 0, room, &mut out);
        out
    }

    fn gather(&self, object: View<'a>, from: Mat4, at: usize, depth: usize, room: usize, out: &mut Vec<Copy>) {
        // The empty shows its collection.
        if object.int("transflag").unwrap_or(0) & 256 == 0 || depth >= MAX_DEPTH {
            return;
        }
        let Some(collection) = object.follow("dup_group").or_else(|| object.follow("instance_collection")) else { return };
        let from = from
            * Mat4::from_translation(-vector(&collection, if has(collection, "dupli_ofs") { "dupli_ofs" } else { "instance_offset" }, Vec3::ZERO));
        let mut objects = Vec::new();
        members(collection, 0, &mut HashSet::new(), &mut objects);
        for block in objects {
            let Some(index) = self.index_of.get(&block).copied() else { continue };
            let Some(member) = self.file.blocks.get(block).and_then(|block| self.file.view_in("Object", block, 0)) else { continue };
            if out.len() >= room {
                return;
            }
            // Kept out of renders, or of this and the viewport.
            if member.int("restrictflag").unwrap_or(0) & 5 != 0 {
                continue;
            }
            let offset = from * self.worlds.get(index).copied().unwrap_or(Mat4::IDENTITY);
            out.push(Copy { of: index, at, offset });
            self.gather(member, offset, at, depth + 1, room, out);
        }
    }
}

fn has(view: View<'_>, field: &str) -> bool {
    view.info.fields.contains_key(field)
}

/// The blocks of the objects in a collection and those in it, each once.
pub fn members(collection: View<'_>, depth: usize, seen: &mut HashSet<usize>, out: &mut Vec<usize>) {
    if depth > 64 || !seen.insert(collection.block) {
        return;
    }
    let own = list(collection, "gobject", crate::MAX_OBJECTS).filter_map(|item| Some(item.target("ob")?.index));
    for block in own {
        if !out.contains(&block) {
            out.push(block);
        }
    }
    for child in list(collection, "children", 10_000).filter_map(|child| child.follow("collection")) {
        members(child, depth + 1, seen, out);
    }
}

/// Each object's world matrix, from its parents'.
fn worlds(objects: &[ImportedObject]) -> Vec<Mat4> {
    let own = |object: &ImportedObject| {
        let turn = Quat::from_mat3(&euler_matrix(object.rotation));
        object.parent_inverse * Mat4::from_scale_rotation_translation(object.scale, turn, object.location)
    };
    objects
        .iter()
        .map(|object| {
            let (mut world, mut parent) = (own(object), object.parent);
            for _ in 0..1024 {
                let Some(above) = parent.and_then(|index| objects.get(index)) else { break };
                (world, parent) = (own(above) * world, above.parent);
            }
            world
        })
        .collect()
}

/// Whether an object copied for a collection's empty draws or lights anything.
pub fn shows(data: &ObjectData) -> bool {
    !matches!(data, ObjectData::Empty { .. } | ObjectData::Camera(_) | ObjectData::Armature(_) | ObjectData::Lattice(_))
}
