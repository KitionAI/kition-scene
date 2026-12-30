//! Data a mesh keeps per vertex beside its positions: vertex groups (named weights, which the
//! Armature modifier deforms by), shape keys (named offsets from the basis shape, mixed in by
//! their values) and attributes (named values shader nodes read). All stay parallel to the positions. Extrusion and inset copy the source vertex's
//! data directly. Edits without an explicit mapping carry the data by position ([`carry`]).

mod shape_edit;

pub use shape_edit::{ShapeEdit, ShapeSmoothing};

use std::collections::HashMap;

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SceneError};
use crate::mesh::Mesh;

/// A named weight per vertex, 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VertexGroup {
    pub name: String,
    /// One weight per vertex; 0 means not in the group.
    pub weights: Vec<f32>,
}

/// A named shape: an offset per vertex from the basis (the mesh's own positions), mixed in by
/// `value` (relative shape keys, the default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKey {
    pub name: String,
    /// One offset per vertex.
    pub offsets: Vec<Vec3>,
    /// How much of the shape is mixed in, usually 0 to 1.
    #[serde(default)]
    pub value: f32,
}

/// A named value per vertex, which a material's Attribute node reads: a colour with its alpha, a
/// vector with 1 after it, or a number in the first three places with 1 after them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VertexAttribute {
    pub name: String,
    /// One value per vertex.
    pub values: Vec<Vec4>,
}

/// The range a shape key value may take.
pub const SHAPE_KEY_RANGE: (f32, f32) = (-10.0, 10.0);

/// Whether the mesh has vertex groups, shape keys, attributes or a mask.
pub fn has_vertex_data(mesh: &Mesh) -> bool {
    !mesh.groups.is_empty() || !mesh.shape_keys.is_empty() || !mesh.attributes.is_empty() || !mesh.mask.is_empty()
}

/// Whether every group, key and attribute has exactly one entry per vertex.
pub fn aligned(mesh: &Mesh) -> bool {
    let count = mesh.positions.len();
    mesh.groups.iter().all(|group| group.weights.len() == count)
        && mesh.shape_keys.iter().all(|key| key.offsets.len() == count)
        && mesh.attributes.iter().all(|attribute| attribute.values.len() == count)
        && (mesh.mask.is_empty() || mesh.mask.len() == count)
}

/// Drops everything kept per vertex.
pub fn clear(mesh: &mut Mesh) {
    mesh.groups.clear();
    mesh.shape_keys.clear();
    mesh.attributes.clear();
    mesh.mask.clear();
}

/// Checks the groups, keys and attributes of a mesh read from a file.
pub fn check(mesh: &Mesh) -> Result<()> {
    if !aligned(mesh) {
        return Err(SceneError::InvalidFile("the vertex groups, shape keys or attributes do not match the vertices".into()));
    }
    let mut names = std::collections::BTreeSet::new();
    for group in &mesh.groups {
        if group.name.is_empty() || !names.insert(("group", group.name.as_str())) {
            return Err(SceneError::InvalidFile(format!("vertex group name `{}` is empty or repeated", group.name)));
        }
        if group.weights.iter().any(|weight| !(weight.is_finite() && (0.0..=1.0).contains(weight))) {
            return Err(SceneError::InvalidFile(format!("vertex group `{}` has a weight outside 0 to 1", group.name)));
        }
    }
    if mesh.mask.iter().any(|value| !(value.is_finite() && (0.0..=1.0).contains(value))) {
        return Err(SceneError::InvalidFile("the sculpt mask has a value outside 0 to 1".into()));
    }
    for key in &mesh.shape_keys {
        if key.name.is_empty() || !names.insert(("key", key.name.as_str())) {
            return Err(SceneError::InvalidFile(format!("shape key name `{}` is empty or repeated", key.name)));
        }
        if !key.value.is_finite() || key.offsets.iter().any(|offset| !offset.is_finite()) {
            return Err(SceneError::InvalidFile(format!("shape key `{}` is not finite", key.name)));
        }
    }
    for attribute in &mesh.attributes {
        if attribute.name.is_empty() || !names.insert(("attribute", attribute.name.as_str())) {
            return Err(SceneError::InvalidFile(format!("attribute name `{}` is empty or repeated", attribute.name)));
        }
        if attribute.values.iter().any(|value| !value.is_finite()) {
            return Err(SceneError::InvalidFile(format!("attribute `{}` is not finite", attribute.name)));
        }
    }
    Ok(())
}

/// What the name `name` gives at a vertex: the attribute of that name, or the weights of the
/// vertex group of that name as a number.
pub fn named(mesh: &Mesh, name: &str) -> Option<Vec<Vec4>> {
    let count = mesh.positions.len();
    let attribute = mesh.attributes.iter().find(|attribute| attribute.name == name && attribute.values.len() == count);
    let number = |weight: &f32| Vec3::splat(*weight).extend(1.0);
    attribute.map(|attribute| attribute.values.clone()).or_else(|| {
        let group = group(mesh, name).filter(|group| group.weights.len() == count)?;
        Some(group.weights.iter().map(number).collect())
    })
}

/// The vertex group named `name`.
pub fn group<'a>(mesh: &'a Mesh, name: &str) -> Option<&'a VertexGroup> {
    mesh.groups.iter().find(|group| group.name == name)
}

/// The vertex group named `name`, made (empty) when missing.
pub fn group_mut<'a>(mesh: &'a mut Mesh, name: &str) -> Option<&'a mut VertexGroup> {
    if !mesh.groups.iter().any(|group| group.name == name) {
        let weights = vec![0.0; mesh.positions.len()];
        mesh.groups.push(VertexGroup { name: name.to_string(), weights });
    }
    mesh.groups.iter_mut().find(|group| group.name == name)
}

/// Appends a copy of a vertex at an offset. The destination can be closer to a different vertex, or
/// the original can share its position with a vertex with different weights.
pub(crate) fn copy_vertex(mesh: &mut Mesh, vertex: u32, offset: Vec3) -> Result<u32> {
    let point = mesh.position(vertex)?;
    let copy = mesh.vertex_count();
    mesh.positions.push(point + offset);
    copy_attributes(mesh, vertex);
    Ok(copy)
}

/// Appends the attributes of an existing vertex to go with a new point.
pub(crate) fn copy_attributes(mesh: &mut Mesh, vertex: u32) {
    let source = vertex as usize;
    for group in &mut mesh.groups {
        group.weights.push(group.weights.get(source).copied().unwrap_or(0.0));
    }
    for key in &mut mesh.shape_keys {
        key.offsets.push(key.offsets.get(source).copied().unwrap_or(Vec3::ZERO));
    }
    for attribute in &mut mesh.attributes {
        attribute.values.push(attribute.values.get(source).copied().unwrap_or(Vec4::ZERO));
    }
    if !mesh.mask.is_empty() {
        mesh.mask.push(mesh.mask.get(source).copied().unwrap_or(0.0));
    }
}

/// Mixes the shape keys into the positions (and drops them: the result is a plain shape).
pub fn apply_shape_keys(mesh: &mut Mesh) {
    mix_shape_keys(&mut mesh.positions, &mesh.shape_keys);
    mesh.shape_keys.clear();
}

/// Mix into a position buffer without making a copy of every inactive key.
pub(crate) fn mix_shape_keys(positions: &mut [Vec3], keys: &[ShapeKey]) {
    let count = positions.len();
    for key in keys.iter().filter(|key| key.value != 0.0 && key.offsets.len() == count) {
        for (point, offset) in positions.iter_mut().zip(&key.offsets) {
            *point += *offset * key.value;
        }
    }
}

/// The groups and keys of `mesh` and where its vertices were, to carry them through an edit.
#[derive(Debug, Clone)]
pub struct Snapshot {
    positions: Vec<Vec3>,
    groups: Vec<VertexGroup>,
    shape_keys: Vec<ShapeKey>,
    attributes: Vec<VertexAttribute>,
    mask: Vec<f32>,
}

/// A snapshot to carry the mesh's groups and keys from, when it has any (aligned).
pub fn snapshot(mesh: &Mesh) -> Option<Snapshot> {
    (has_vertex_data(mesh) && aligned(mesh)).then(|| Snapshot {
        positions: mesh.positions.clone(),
        groups: mesh.groups.clone(),
        shape_keys: mesh.shape_keys.clone(),
        attributes: mesh.attributes.clone(),
        mask: mesh.mask.clone(),
    })
}

/// Which old vertices each new one is the mean of, in the order of the new ones.
#[derive(Debug, Default)]
pub(crate) struct Sources {
    old: Vec<u32>,
    ends: Vec<usize>,
}

impl Sources {
    pub(crate) fn push(&mut self, old: &[u32]) {
        self.old.extend_from_slice(old);
        self.ends.push(self.old.len());
    }

    /// The new vertices' values of what `values` holds for the old.
    fn mean<T: Copy + Default + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>>(&self, values: &[T]) -> Vec<T> {
        let mut start = 0;
        let mut one = |end: &usize| {
            let old = self.old.get(start..*end).unwrap_or_default();
            start = *end;
            let share = 1.0 / old.len().max(1) as f32;
            old.iter().filter_map(|index| values.get(*index as usize)).fold(T::default(), |sum, value| sum + *value * share)
        };
        self.ends.iter().map(&mut one).collect()
    }

    /// Gives `after`, whose vertices these are, the vertex groups, attributes and mask of `before`.
    pub(crate) fn carry(&self, before: &Mesh, after: &mut Mesh) {
        if !aligned(before) {
            return;
        }
        let groups = before.groups.iter();
        after.groups = groups.map(|group| VertexGroup { name: group.name.clone(), weights: self.mean(&group.weights) }).collect();
        let attributes = before.attributes.iter();
        after.attributes = attributes.map(|one| VertexAttribute { name: one.name.clone(), values: self.mean(&one.values) }).collect();
        after.mask = if before.mask.is_empty() { Vec::new() } else { self.mean(&before.mask) };
    }
}

fn cell_of(point: Vec3, size: f32) -> (i64, i64, i64) {
    ((point.x / size).floor() as i64, (point.y / size).floor() as i64, (point.z / size).floor() as i64)
}

/// The old vertex each vertex of `after` takes its data from: one at the same position, else
/// the nearest.
pub(crate) fn sources(before: &[Vec3], after: &[Vec3]) -> Vec<Option<usize>> {
    if before.is_empty() {
        return vec![None; after.len()];
    }
    let bounds = before.iter().fold(crate::mesh::Bounds::EMPTY, |bounds, point| bounds.with(*point));
    let size = (bounds.size().max_element() / (before.len() as f32).cbrt().max(1.0)).max(1e-4);
    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (index, point) in before.iter().enumerate() {
        grid.entry(cell_of(*point, size)).or_default().push(index);
    }
    let exact: HashMap<[u32; 3], usize> =
        before.iter().enumerate().rev().map(|(index, point)| (point.to_array().map(|value| (value + 0.0).to_bits()), index)).collect();
    after
        .iter()
        .map(|point| {
            if let Some(index) = exact.get(&point.to_array().map(|value| (value + 0.0).to_bits())) {
                return Some(*index);
            }
            let centre = cell_of(*point, size);
            // Rings of cells outwards until something is found, then one ring more (a nearer
            // vertex can sit just across a cell boundary).
            let mut best: Option<(f32, usize)> = None;
            let mut found_at = None;
            for ring in 0..64i64 {
                if found_at.is_some_and(|at: i64| ring > at + 1) {
                    break;
                }
                for dx in -ring..=ring {
                    for dy in -ring..=ring {
                        for dz in -ring..=ring {
                            if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                                continue;
                            }
                            for &index in grid.get(&(centre.0 + dx, centre.1 + dy, centre.2 + dz)).into_iter().flatten() {
                                let Some(other) = before.get(index) else { continue };
                                let distance = other.distance_squared(*point);
                                if best.is_none_or(|(nearest, _)| distance < nearest) {
                                    best = Some((distance, index));
                                }
                            }
                        }
                    }
                }
                if best.is_some() && found_at.is_none() {
                    found_at = Some(ring);
                }
            }
            best.map(|(_, index)| index).or(Some(0))
        })
        .collect()
}

/// Gives `after` (an edit of the snapshot's mesh) groups and keys: each vertex takes the weights
/// and shape offsets of the old vertex at its position, or of the nearest one.
pub fn carry(before: Option<&Snapshot>, after: &mut Mesh) {
    let Some(before) = before else {
        if !aligned(after) {
            clear(after);
        }
        return;
    };
    if aligned(after)
        && after.positions == before.positions
        && after.groups.len() == before.groups.len()
        && after.shape_keys.len() == before.shape_keys.len()
        && after.attributes.len() == before.attributes.len()
        && after.mask.len() == before.mask.len()
    {
        return;
    }
    let from = sources(&before.positions, &after.positions);
    after.groups = before
        .groups
        .iter()
        .map(|group| VertexGroup {
            name: group.name.clone(),
            weights: from.iter().map(|source| source.and_then(|index| group.weights.get(index)).copied().unwrap_or(0.0)).collect(),
        })
        .collect();
    after.shape_keys = before
        .shape_keys
        .iter()
        .map(|key| ShapeKey {
            name: key.name.clone(),
            offsets: from.iter().map(|source| source.and_then(|index| key.offsets.get(index)).copied().unwrap_or(Vec3::ZERO)).collect(),
            value: key.value,
        })
        .collect();
    after.attributes = before
        .attributes
        .iter()
        .map(|attribute| VertexAttribute {
            name: attribute.name.clone(),
            values: from.iter().map(|source| source.and_then(|index| attribute.values.get(index)).copied().unwrap_or(Vec4::ZERO)).collect(),
        })
        .collect();
    after.mask = if before.mask.is_empty() {
        Vec::new()
    } else {
        from.iter().map(|source| source.and_then(|index| before.mask.get(index)).copied().unwrap_or(0.0)).collect()
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::Primitive;

    #[test]
    fn groups_and_keys_follow_an_extrude() {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        let top: Vec<u32> = (0..mesh.vertex_count()).filter(|vertex| mesh.positions[*vertex as usize].z > 0.0).collect();
        let top_group = group_mut(&mut mesh, "Top").unwrap();
        for vertex in &top {
            top_group.weights[*vertex as usize] = 1.0;
        }
        mesh.shape_keys.push(ShapeKey {
            name: "Lift".into(),
            offsets: mesh.positions.iter().map(|point| Vec3::new(0.0, 0.0, point.z.max(0.0))).collect(),
            value: 0.5,
        });
        let face = mesh.faces.iter().position(|face| mesh.face_normal(face).z > 0.9).unwrap() as u32;
        crate::ops::extrude_region(&mut mesh, &[face], 1.0, Vec3::ZERO).unwrap();
        assert!(aligned(&mesh));
        check(&mesh).unwrap();
        let weights = &group(&mesh, "Top").unwrap().weights;
        for (point, weight) in mesh.positions.iter().zip(weights) {
            assert_eq!(*weight, if point.z > 0.0 { 1.0 } else { 0.0 }, "{point}");
        }
        let mut shaped = mesh.clone();
        apply_shape_keys(&mut shaped);
        assert!(shaped.shape_keys.is_empty());
        let highest = shaped.positions.iter().map(|point| point.z).fold(f32::MIN, f32::max);
        assert!((highest - 2.5).abs() < 1e-5, "{highest}");
    }

    #[test]
    fn misaligned_data_is_refused() {
        let mut mesh = Primitive::Plane { size: 2.0 }.build().unwrap();
        mesh.groups.push(VertexGroup { name: "A".into(), weights: vec![1.0] });
        assert!(check(&mesh).is_err());
        mesh.groups[0].weights = vec![2.0; 4];
        assert!(check(&mesh).is_err());
    }
}
