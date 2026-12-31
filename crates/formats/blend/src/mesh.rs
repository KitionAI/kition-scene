//! Meshes: positions, faces (face offsets into corner vertices), loose edges, and flat or
//! smooth shading. Newer files keep them as named attributes in the mesh's attribute storage;
//! older ones as named custom-data layers. Both are read by name.

use std::collections::{BTreeMap, BTreeSet};

use kition_scene_model::SceneError;
use kition_scene_model::glam::{Vec2, Vec3, Vec4};
use kition_scene_model::uv_sets::{MAX_UV_SETS, UvSet};
use kition_scene_model::{Mesh, VertexAttribute};

use crate::file::{File, View, invalid};
use crate::normals::{Corners, Marks, Set};

/// The largest mesh read.
const MAX_ELEMENTS: usize = 20_000_000;

/// A named attribute's bytes and element count (`single` when one value stands for all).
pub(crate) struct Attribute<'a> {
    pub bytes: &'a [u8],
    pub single: bool,
    uv: bool,
    pub domain: Domain,
    /// What a shader can read of it.
    pub kind: Option<Kind>,
}

/// What an attribute has a value for each of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Domain {
    Point,
    Edge,
    Face,
    Corner,
    Curve,
}

/// The value types a shader reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Bool,
    Int,
    Float,
    Float2,
    Float3,
    /// Four sRGB bytes.
    Bytes,
    Color,
}

impl Kind {
    /// The kind of an attribute's stored `data_type`.
    fn stored(number: Option<i64>) -> Option<Self> {
        Some(match number? {
            0 => Self::Bool,
            3 => Self::Int,
            5 => Self::Float,
            6 => Self::Float2,
            7 => Self::Float3,
            9 => Self::Bytes,
            10 => Self::Color,
            _ => return None,
        })
    }

    /// The kind of a custom-data layer's `type`.
    fn layer(number: Option<i64>) -> Option<Self> {
        Some(match number? {
            10 => Self::Float,
            11 => Self::Int,
            17 => Self::Bytes,
            47 => Self::Color,
            48 => Self::Float3,
            49 => Self::Float2,
            50 => Self::Bool,
            _ => return None,
        })
    }

    pub fn size(self) -> usize {
        match self {
            Self::Bool => 1,
            Self::Int | Self::Float | Self::Bytes => 4,
            Self::Float2 => 8,
            Self::Float3 => 12,
            Self::Color => 16,
        }
    }

    /// The value of these bytes, as [`VertexAttribute`] keeps it.
    pub fn value(self, bytes: &[u8]) -> Vec4 {
        let word = |at: usize| bytes.as_chunks::<4>().0.get(at).copied().unwrap_or_default();
        let float = |at: usize| Some(f32::from_le_bytes(word(at))).filter(|value| value.is_finite()).unwrap_or(0.0);
        let number = |value: f32| Vec3::splat(value).extend(1.0);
        match self {
            Self::Bool => number(f32::from(u8::from(bytes.first().is_some_and(|byte| *byte != 0)))),
            Self::Int => number(i32::from_le_bytes(word(0)) as f32),
            Self::Float => number(float(0)),
            Self::Float2 => Vec4::new(float(0), float(1), 0.0, 1.0),
            Self::Float3 => Vec4::new(float(0), float(1), float(2), 1.0),
            Self::Color => Vec4::new(float(0), float(1), float(2), float(3)),
            Self::Bytes => {
                let [r, g, b, a] = word(0).map(|byte| f32::from(byte) / 255.0);
                let linear = |value: f32| if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
                Vec4::new(linear(r), linear(g), linear(b), a)
            }
        }
    }
}

/// The attributes named in `wanted`, a value for each vertex: one kept per face or per corner
/// gives a vertex the mean of those around it.
fn read_by_nodes(attributes: &[(String, Attribute<'_>)], wanted: &BTreeSet<String>, offsets: &[u32], corners: &[u32], out: &mut Mesh) {
    let vertices = out.positions.len();
    for (name, attribute) in attributes.iter().filter(|(name, attribute)| !attribute.uv && wanted.contains(name)) {
        let Some(kind) = attribute.kind else { continue };
        if out.attributes.len().saturating_add(1).saturating_mul(vertices) > crate::rig::MAX_WEIGHTS
            || out.attributes.iter().any(|known| known.name == *name)
        {
            continue;
        }
        let at = |index: usize| {
            let start = if attribute.single { 0 } else { index * kind.size() };
            attribute.bytes.get(start..start + kind.size()).map(|bytes| kind.value(bytes))
        };
        let mut sums = vec![(Vec4::ZERO, 0.0f32); vertices];
        let mut add = |vertex: u32, value: Option<Vec4>| {
            if let (Some((sum, count)), Some(value)) = (sums.get_mut(vertex as usize), value) {
                *sum += value;
                *count += 1.0;
            }
        };
        match attribute.domain {
            Domain::Point => (0u32..).take(vertices).for_each(|vertex| add(vertex, at(vertex as usize))),
            Domain::Corner => corners.iter().enumerate().for_each(|(corner, vertex)| add(*vertex, at(corner))),
            Domain::Face => {
                for (face, window) in offsets.windows(2).enumerate() {
                    let [start, end] = window else { continue };
                    let value = at(face);
                    corners.get(*start as usize..*end as usize).unwrap_or_default().iter().for_each(|vertex| add(*vertex, value));
                }
            }
            Domain::Edge | Domain::Curve => continue,
        }
        let values = sums.into_iter().map(|(sum, count)| if count > 0.0 { sum / count } else { Vec4::ZERO }).collect();
        out.attributes.push(VertexAttribute { name: name.clone(), values });
    }
}

/// The names the file's nodes read attributes by, those of texture coordinates that are
/// not a mesh's own among them.
pub fn names_in_nodes(file: &File) -> BTreeSet<String> {
    let general = file.all("NodeShaderAttribute").filter_map(|node| node.text("name"));
    let colors = file.all("NodeShaderVertexColor").filter_map(|node| node.text("layer_name"));
    let in_shaders = general.chain(colors).filter(|name| !name.is_empty());
    in_shaders.chain(crate::scatter::names_in_nodes(file)).chain(further_uvs(file)).collect()
}

/// The names of texture coordinates which a UV Map node reads and which some mesh has beside its
/// own.
pub fn further_uvs(file: &File) -> BTreeSet<String> {
    let named: BTreeSet<String> = file.all("NodeShaderUVMap").filter_map(|node| node.text("uv_map")).filter(|name| !name.is_empty()).collect();
    let mut found = BTreeSet::new();
    for mesh in file.all("Mesh").filter(|_| !named.is_empty()) {
        let attributes = attributes(file, &mesh);
        let own = own_uvs(file, &mesh, &attributes);
        let others = attributes.iter().filter(|(name, layer)| layer.uv && own != Some(name) && named.contains(name));
        found.extend(others.map(|(name, _)| name.clone()));
    }
    found
}

/// The name of the texture coordinates a mesh is drawn with.
fn own_uvs<'a>(file: &File, mesh: &View<'_>, attributes: &'a [(String, Attribute<'_>)]) -> Option<&'a String> {
    let uv_name = |field| {
        let bytes = file.bytes(mesh.target(field)?);
        std::str::from_utf8(bytes.split(|b| *b == 0).next()?).ok()
    };
    let layers = || attributes.iter().filter(|(_, layer)| layer.uv);
    ["default_uv_map_attribute", "active_uv_map_attribute"]
        .into_iter()
        .filter_map(uv_name)
        .find_map(|chosen| layers().find(|(name, _)| name == chosen))
        .or_else(|| layers().next())
        .map(|(name, _)| name)
}

/// The coordinates of a face's corners, `start` to `end`, in a layer.
fn uvs_of(layer: &Attribute<'_>, corners: std::ops::Range<usize>) -> Result<Vec<Vec2>, SceneError> {
    let read = |corner: usize| {
        let index = if layer.single { 0 } else { corner * 8 };
        let bytes = layer.bytes.get(index..index + 8).ok_or_else(|| invalid("the mesh UV layer is cut short"))?;
        let word = |at: usize| f32::from_le_bytes(bytes.as_chunks::<4>().0.get(at).copied().unwrap_or_default());
        let uv = Vec2::new(word(0), word(1));
        if uv.is_finite() { Ok(uv) } else { Err(invalid("a mesh UV is not finite")) }
    };
    corners.map(read).collect()
}

/// Every attribute of the mesh, by name.
fn attributes<'a>(file: &'a File, mesh: &View<'a>) -> Vec<(String, Attribute<'a>)> {
    // Older files: custom-data layers on each domain.
    named(file, mesh, &[("vdata", Domain::Point), ("edata", Domain::Edge), ("pdata", Domain::Face), ("ldata", Domain::Corner)])
}

/// Every attribute `owner` stores, by name, and then those of its older custom-data `layers`.
pub(crate) fn named<'a>(file: &'a File, owner: &View<'a>, layers: &[(&str, Domain)]) -> Vec<(String, Attribute<'a>)> {
    let mut out = Vec::new();
    if let Some(storage) = owner.nested("attribute_storage") {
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
                let domain = match attribute.int("domain") {
                    Some(1) => Domain::Edge,
                    Some(2) => Domain::Face,
                    Some(3) => Domain::Corner,
                    Some(4) => Domain::Curve,
                    _ => Domain::Point,
                };
                out.push((name, Attribute { bytes: file.bytes(values), single, uv, domain, kind: Kind::stored(attribute.int("data_type")) }));
            }
        }
    }
    for (field, domain) in layers {
        let Some(data) = owner.nested(field) else { continue };
        let count = data.int("totlayer").unwrap_or(0).clamp(0, 10_000) as usize;
        let Some(block) = data.target("layers") else { continue };
        for index in 0..count.min(block.count) {
            let Some(layer) = file.view_in("CustomDataLayer", block, index) else { continue };
            let (Some(name), Some(values)) = (layer.text("name"), layer.target("data")) else { continue };
            if !out.iter().any(|(known, _)| *known == name) {
                let uv = *domain == Domain::Corner && layer.int("type") == Some(16);
                out.push((name, Attribute { bytes: file.bytes(values), single: false, uv, domain: *domain, kind: Kind::layer(layer.int("type")) }));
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

/// Gives the mesh the normals its corners have of their own, when flat faces, sharp edges or
/// normals set by hand make them differ from those of plain smooth shading.
fn own_normals(attributes: &[(String, Attribute<'_>)], mesh: &View<'_>, faces: usize, out: &mut Mesh) -> Result<(), SceneError> {
    let find = |name: &str| attributes.iter().find(|(known, _)| known == name).map(|(_, attribute)| attribute);
    let flags = |name: &str, count: usize| match find(name).filter(|flags| flags.kind == Some(Kind::Bool)) {
        Some(flags) => (0..count).map(|index| flags.bytes.get(if flags.single { 0 } else { index }).is_some_and(|flag| *flag != 0)).collect(),
        None => Vec::new(),
    };
    let edges = usize::try_from(mesh.int("totedge").unwrap_or(0)).ok().filter(|edges| *edges <= MAX_ELEMENTS).unwrap_or(0);
    let count: usize = out.faces.iter().map(Vec::len).sum();
    let set = match find("custom_normal").filter(|set| set.domain == Domain::Corner && !set.single) {
        Some(set) if set.kind == Some(Kind::Float3) => {
            let read = |bytes: &[u8]| Kind::Float3.value(bytes).truncate();
            Set::Free(set.bytes.as_chunks::<12>().0.iter().map(|bytes| read(bytes)).collect())
        }
        Some(set) => Set::Leaning(
            set.bytes.as_chunks::<4>().0.iter().map(|[a, b, c, d]| [i16::from_le_bytes([*a, *b]), i16::from_le_bytes([*c, *d])]).collect(),
        ),
        None => Set::None,
    };
    let marks = Marks { flat_faces: flags("sharp_face", faces), sharp_edges: flags("sharp_edge", edges), set };
    let mixed = marks.flat_faces.iter().any(|flat| *flat) && marks.flat_faces.iter().any(|flat| !*flat);
    let is_set = match &marks.set {
        Set::None => false,
        Set::Leaning(set) => set.iter().any(|set| *set != [0, 0]),
        Set::Free(_) => true,
    };
    let some_smooth = marks.flat_faces.is_empty() || marks.flat_faces.iter().any(|flat| !*flat);
    let sharp = some_smooth && marks.sharp_edges.iter().any(|sharp| *sharp);
    if count == 0 || !(mixed || sharp || is_set) {
        return Ok(());
    }
    let Some(corner_edges) = find(".corner_edge").filter(|edges| !edges.single) else { return Ok(()) };
    let corner_edges = words(corner_edges.bytes, count, 4)?;
    let vertices: Vec<u32> = out.faces.iter().flatten().copied().collect();
    let mut starts = Vec::with_capacity(faces + 1);
    starts.push(0u32);
    for face in &out.faces {
        starts.push(starts.last().copied().unwrap_or(0).saturating_add(u32::try_from(face.len()).unwrap_or(u32::MAX)));
    }
    let corners = Corners { positions: &out.positions, faces: &starts, vertices: &vertices, edges: &corner_edges };
    let mut normals = crate::normals::corner_normals(&corners, edges, &marks).into_iter();
    let normals: Vec<Vec<Vec3>> = out.faces.iter().map(|face| normals.by_ref().take(face.len()).collect()).collect();
    out.set_own_normals(&normals);
    Ok(())
}

/// Reads one mesh per occupied material slot, with the attributes named in `wanted`.
pub fn read(file: &File, mesh: &View<'_>, wanted: &BTreeSet<String>) -> Result<Vec<(usize, Mesh)>, SceneError> {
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
        let layer = own_uvs(file, mesh, &attributes).and_then(|name| find(name));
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
                out.uvs.push(uvs_of(layer, start..end)?);
            }
            out.faces.push(face.to_vec());
        }
        for (name, layer) in attributes.iter().filter(|(name, layer)| layer.uv && wanted.contains(name)).take(MAX_UV_SETS) {
            out.uv_sets.push(UvSet::new(name.clone(), &out.faces, uvs_of(layer, 0..corners)?)?);
        }
        read_by_nodes(&attributes, wanted, &offsets, &corner_vertices, &mut out);
    } else {
        read_by_nodes(&attributes, wanted, &[], &[], &mut out);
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
    own_normals(&attributes, mesh, faces, &mut out)?;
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
