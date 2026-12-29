//! Meshes: positions, faces (face offsets into corner vertices), loose edges, and flat or
//! smooth shading. Newer files keep them as named attributes in the mesh's attribute storage;
//! older ones as named custom-data layers. Both are read by name.

use std::collections::{BTreeMap, BTreeSet};

use kition_scene_model::Mesh;
use kition_scene_model::SceneError;
use kition_scene_model::glam::{Vec2, Vec3};

use crate::file::{File, View, invalid};

/// The largest mesh read.
const MAX_ELEMENTS: usize = 20_000_000;

/// A named attribute's bytes and element count (`single` when one value stands for all).
struct Attribute<'a> {
    bytes: &'a [u8],
    single: bool,
    uv: bool,
}

/// Every attribute of the mesh, by name.
fn attributes<'a>(file: &'a File, mesh: &View<'a>) -> Vec<(String, Attribute<'a>)> {
    let mut out = Vec::new();
    if let Some(storage) = mesh.nested("attribute_storage") {
        let count = storage.int("dna_attributes_num").unwrap_or(0).clamp(0, 10_000) as usize;
        if let Some(block) = storage.target("dna_attributes") {
            for index in 0..count.min(block.count) {
                let Some(attribute) = file.view_in("Attribute", block, index) else { continue };
                let Some(name) = attribute.target("name").map(|block| {
                    let bytes = file.bytes(block);
                    String::from_utf8_lossy(bytes.get(..bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len())).unwrap_or_default())
                        .into_owned()
                }) else {
                    continue;
                };
                let Some(data) = attribute.follow("data") else { continue };
                let single = attribute.int("storage_type") == Some(1) || data.info.name == "AttributeSingle";
                let Some(values) = data.target("data") else { continue };
                let uv = attribute.int("domain") == Some(3) && attribute.int("data_type") == Some(6);
                out.push((name, Attribute { bytes: file.bytes(values), single, uv }));
            }
        }
    }
    // Older files: custom-data layers on each domain.
    for domain in ["vdata", "edata", "pdata", "ldata"] {
        let Some(data) = mesh.nested(domain) else { continue };
        let count = data.int("totlayer").unwrap_or(0).clamp(0, 10_000) as usize;
        let Some(block) = data.target("layers") else { continue };
        for index in 0..count.min(block.count) {
            let Some(layer) = file.view_in("CustomDataLayer", block, index) else { continue };
            let (Some(name), Some(values)) = (layer.text("name"), layer.target("data")) else { continue };
            if !out.iter().any(|(known, _)| *known == name) {
                let uv = domain == "ldata" && layer.int("type") == Some(16);
                out.push((name, Attribute { bytes: file.bytes(values), single: false, uv }));
            }
        }
    }
    out
}

fn words(bytes: &[u8], count: usize, stride: usize) -> Result<Vec<u32>, SceneError> {
    let needed = count.checked_mul(stride).ok_or_else(|| invalid("a mesh is too large"))?;
    let bytes = bytes.get(..needed).ok_or_else(|| invalid("a mesh attribute is cut short"))?;
    Ok(bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect())
}

/// The most shape keys read from one mesh.
const MAX_SHAPE_KEYS: usize = 1024;

/// The mesh's relative shape keys: each keeps its own positions, and gives an offset from the
/// shape it is relative to.
fn shape_keys(file: &File, mesh: &View<'_>, out: &mut Mesh) -> Result<(), SceneError> {
    let Some(key) = mesh.follow("key").filter(|key| key.int("type").unwrap_or(1) == 1) else { return Ok(()) };
    let mut shapes = Vec::new();
    for block in crate::list(key, "block", MAX_SHAPE_KEYS) {
        let positions: Vec<Vec3> = match block.target("data") {
            Some(data) if data.len / 12 >= out.positions.len() => words(file.bytes(data), out.positions.len(), 12)?
                .as_chunks::<3>()
                .0
                .iter()
                .map(|[x, y, z]| Vec3::new(f32::from_bits(*x), f32::from_bits(*y), f32::from_bits(*z)))
                .collect(),
            // A shape kept for another topology says nothing about these vertices.
            _ => return Ok(()),
        };
        if positions.iter().any(|at| !at.is_finite()) {
            return Err(invalid("a shape key is not finite"));
        }
        let muted = block.int("flag").unwrap_or(0) & 1 != 0;
        let value = if muted { 0.0 } else { block.f32("curval").filter(|value| value.is_finite()).unwrap_or(0.0) };
        shapes.push((block.text("name").unwrap_or_default(), positions, block.int("relative").unwrap_or(0), value));
    }
    let Some(basis) = shapes.first().map(|(_, positions, _, _)| positions.clone()) else { return Ok(()) };
    let (low, high) = kition_scene_model::vertex_data::SHAPE_KEY_RANGE;
    for (name, positions, relative, value) in shapes.iter().skip(1) {
        let from = usize::try_from(*relative).ok().and_then(|index| shapes.get(index)).map_or(&basis, |(_, positions, _, _)| positions);
        let offsets = positions.iter().zip(from).map(|(at, from)| *at - *from).collect();
        let base = if name.is_empty() { "Key" } else { name.as_str() };
        let name = kition_scene_model::scene::unique_name(base, |name| out.shape_keys.iter().any(|key| key.name == name));
        out.shape_keys.push(kition_scene_model::vertex_data::ShapeKey { name, offsets, value: value.clamp(low, high) });
    }
    out.positions = basis;
    Ok(())
}

/// Reads one mesh per occupied material slot.
pub fn read(file: &File, mesh: &View<'_>) -> Result<Vec<(usize, Mesh)>, SceneError> {
    let count = |field: &str| -> Result<usize, SceneError> {
        let value = mesh.int(field).unwrap_or(0);
        usize::try_from(value).ok().filter(|value| *value <= MAX_ELEMENTS).ok_or_else(|| invalid(format!("the mesh's {field} is out of range")))
    };
    let (vertices, faces, corners) = (count("totvert")?, count("totpoly")?, count("totloop")?);
    let attributes = attributes(file, mesh);
    let find = |name: &str| attributes.iter().find(|(known, _)| known == name).map(|(_, attribute)| attribute);

    let mut out = Mesh::default();
    if vertices > 0 {
        let position = find("position").ok_or_else(|| invalid("a mesh has no positions"))?;
        let values = words(position.bytes, vertices, 12)?;
        out.positions =
            values.as_chunks::<3>().0.iter().map(|[x, y, z]| Vec3::new(f32::from_bits(*x), f32::from_bits(*y), f32::from_bits(*z))).collect();
    }
    if faces > 0 {
        let offsets = mesh.target("poly_offset_indices").ok_or_else(|| invalid("a mesh has faces but no face offsets"))?;
        let offsets = words(file.bytes(offsets), faces + 1, 4)?;
        let corner = find(".corner_vert").ok_or_else(|| invalid("a mesh has faces but no corners"))?;
        let corner_vertices = words(corner.bytes, corners, 4)?;
        let uv_name = |field| {
            let bytes = file.bytes(mesh.target(field)?);
            std::str::from_utf8(bytes.split(|b| *b == 0).next()?).ok()
        };
        let layer = ["default_uv_map_attribute", "active_uv_map_attribute"]
            .into_iter()
            .filter_map(uv_name)
            .filter_map(find)
            .find(|layer| layer.uv)
            .or_else(|| attributes.iter().find(|(_, layer)| layer.uv).map(|(_, layer)| layer));
        let mut total = 0usize;
        for window in offsets.windows(2) {
            let [start, end] = window else { continue };
            let (start, end) = (*start as usize, *end as usize);
            let face = corner_vertices.get(start..end).ok_or_else(|| invalid("a face's corners are out of range"))?;
            total = total.saturating_add(face.len());
            if total > corners {
                return Err(invalid("the mesh has overlapping face offsets"));
            }
            if let Some(layer) = layer {
                let mut coords = Vec::with_capacity(face.len());
                for corner in start..end {
                    let index = if layer.single { 0 } else { corner * 8 };
                    let Some([a, b, c, d, e, f, g, h]) = layer.bytes.get(index..index + 8) else {
                        return Err(invalid("the mesh UV layer is cut short"));
                    };
                    let uv = Vec2::new(f32::from_le_bytes([*a, *b, *c, *d]), f32::from_le_bytes([*e, *f, *g, *h]));
                    if !uv.is_finite() {
                        return Err(invalid("a mesh UV is not finite"));
                    }
                    coords.push(uv);
                }
                out.uvs.push(coords);
            }
            out.faces.push(face.to_vec());
        }
    }
    // Edges in no face are loose edges (a circle without a fill, a wire).
    if let Some(edges) = find(".edge_verts") {
        let total = count("totedge")?;
        let pairs = words(edges.bytes, total, 8)?;
        let mut in_faces = BTreeSet::new();
        for face in &out.faces {
            for (a, b) in kition_scene_model::mesh::face_edges(face) {
                in_faces.insert((a.min(b), a.max(b)));
            }
        }
        for [a, b] in pairs.as_chunks::<2>().0 {
            let (a, b) = (*a, *b);
            if a != b && !in_faces.contains(&(a.min(b), a.max(b))) {
                out.loose_edges.push([a, b]);
            }
        }
    }
    // Shading: smooth unless most faces are marked sharp.
    out.smooth = match find("sharp_face") {
        None => !out.faces.is_empty(),
        Some(sharp) if sharp.single => sharp.bytes.first().copied().unwrap_or(1) == 0,
        Some(sharp) => {
            let marked = sharp.bytes.iter().take(faces).filter(|byte| **byte != 0).count();
            marked * 2 < faces
        }
    };
    crate::rig::weights(*mesh, &mut out)?;
    shape_keys(file, mesh, &mut out)?;
    out.validate()?;
    let slots = mesh.int("totcol").unwrap_or(0).clamp(0, 32767) as usize;
    let Some(indices) = find("material_index").filter(|_| slots > 1 && faces > 0) else {
        return Ok(vec![(0, out)]);
    };
    let values = words(indices.bytes, if indices.single { 1 } else { faces }, 4)?;
    let mut by_slot = BTreeMap::<usize, Vec<u32>>::new();
    for i in 0..faces {
        let slot = values.get(if indices.single { 0 } else { i }).copied().unwrap_or(0) as usize;
        by_slot.entry(if slot < slots { slot } else { 0 }).or_default().push(i as u32);
    }
    if by_slot.len() == 1 {
        return Ok(vec![(by_slot.keys().next().copied().unwrap_or(0), out)]);
    }
    // Scene materials are per object. Keep isolated vertices and wires on the first part.
    let used: BTreeSet<u32> = out.faces.iter().flatten().copied().collect();
    let mut parts = Vec::new();
    let mut weights = 0usize;
    for (slot, faces) in by_slot {
        let mut vertices: BTreeSet<u32> = faces.iter().filter_map(|i| out.faces.get(*i as usize)).flatten().copied().collect();
        if parts.is_empty() {
            vertices.extend((0..out.positions.len() as u32).filter(|i| !used.contains(i)));
            vertices.extend(out.loose_edges.iter().flatten().copied());
        }
        weights = weights.saturating_add(out.groups.len().saturating_mul(vertices.len()));
        if weights > crate::rig::MAX_WEIGHTS {
            return Err(invalid("the mesh parts have too many vertex weights"));
        }
        let mut part = out.part(&vertices, &faces)?;
        if parts.is_empty() && !out.loose_edges.is_empty() {
            let map: BTreeMap<u32, u32> = vertices.into_iter().enumerate().map(|(new, old)| (old, new as u32)).collect();
            part.loose_edges = out.loose_edges.iter().filter_map(|[a, b]| Some([*map.get(a)?, *map.get(b)?])).collect();
        }
        parts.push((slot, part));
    }
    Ok(parts)
}
