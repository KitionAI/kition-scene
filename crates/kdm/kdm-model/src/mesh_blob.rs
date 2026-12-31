//! A mesh's bytes (`docs/architecture.md` section 7.1; kept as assets in parts, [`crate::geometry`]): the binary geometry buffer (positions,
//! faces, loose edges, UVs, seams, pins; magic `KSMB`, little-endian) followed by a JSON tail
//! with the shading, vertex groups, shape keys, attributes, the sculpt mask, face sets, hidden
//! faces, and multiresolution offsets (attributes and offsets as base64 little-endian floats, one
//! string per attribute and per level). Decoding checks
//! every count and index.

use std::collections::HashMap;

use kition_kit::session::BlobSource;
use kition_scene_model::corner_normals::CornerNormals;
use kition_scene_model::glam::{Vec2, Vec3, Vec4};
use kition_scene_model::parallel;
use kition_scene_model::uv_sets::{MAX_UV_SETS, UvSet};
use kition_scene_model::{Mesh, SceneError, SharedMesh};
use serde::{Deserialize, Serialize};

use crate::geometry::Manifest;

/// A mesh blob's media type.
pub const MIME: &str = "application/vnd.kition.scene.mesh";

const MAGIC: &[u8; 4] = b"KSMB";

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::InvalidFile(message.into())
}

/// Numbers by name: an attribute has four for each vertex.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attribute {
    name: String,
    values: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Tail {
    #[serde(default)]
    smooth: bool,
    /// Smooth by angle, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    smooth_angle: Option<f32>,
    /// The normals corners have of their own (absent for none): three numbers each, in face order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own_normals: Option<String>,
    /// More texture coordinates, by name (absent for none): two numbers for each corner, in face
    /// order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uv_sets: Vec<Attribute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<kition_scene_model::vertex_data::VertexGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shape_keys: Vec<kition_scene_model::vertex_data::ShapeKey>,
    /// Attributes, by name (absent in older blobs, read as none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attributes: Vec<Attribute>,
    /// The sculpt mask (absent in older blobs, read as none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mask: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    face_sets: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    multires: Vec<String>,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Numbers as base64 of little-endian floats.
fn encode_floats(values: impl Iterator<Item = f32>) -> String {
    let bytes: Vec<u8> = values.flat_map(f32::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0u32, |word, (index, byte)| word | u32::from(*byte) << (16 - 8 * index));
        for index in 0..4 {
            if index <= chunk.len() {
                let six = (word >> (18 - 6 * index)) & 63;
                out.push(char::from(BASE64.get(six as usize).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The numbers of [`encode_floats`]' text, which come `each` at a time.
fn decode_floats(text: &str, each: usize) -> Result<Vec<f32>, SceneError> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let digits = text.trim_end_matches('=').as_bytes();
    for chunk in digits.chunks(4) {
        let mut word = 0u32;
        for (index, digit) in chunk.iter().enumerate() {
            let value = match digit {
                b'A'..=b'Z' => digit - b'A',
                b'a'..=b'z' => digit - b'a' + 26,
                b'0'..=b'9' => digit - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err(invalid("a mesh blob's numbers are damaged")),
            };
            word |= u32::from(value) << (18 - 6 * index);
        }
        for index in 0..chunk.len().saturating_sub(1) {
            bytes.push((word >> (16 - 8 * index)) as u8);
        }
    }
    if bytes.len() % (4 * each) != 0 {
        return Err(invalid("a mesh blob's numbers are cut short"));
    }
    Ok(bytes.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect())
}

/// Multiresolution offsets of [`encode_floats`]' text.
fn decode_offsets(text: &str) -> Result<Vec<Vec3>, SceneError> {
    Ok(decode_floats(text, 3)?.as_chunks::<3>().0.iter().map(|offset| Vec3::from_array(*offset)).collect())
}

/// The blob of `mesh`.
pub fn encode(mesh: &Mesh) -> Vec<u8> {
    let mut out = Vec::with_capacity(24 + mesh.positions.len() * 12 + mesh.faces.iter().map(|face| 4 + face.len() * 4).sum::<usize>());
    let u32s = |out: &mut Vec<u8>, value: usize| out.extend(u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes());
    out.extend(MAGIC);
    u32s(&mut out, mesh.positions.len());
    for point in &mesh.positions {
        for value in point.to_array() {
            out.extend(value.to_le_bytes());
        }
    }
    u32s(&mut out, mesh.faces.len());
    for face in &mesh.faces {
        u32s(&mut out, face.len());
        for index in face {
            out.extend(index.to_le_bytes());
        }
    }
    u32s(&mut out, mesh.loose_edges.len());
    for [a, b] in &mesh.loose_edges {
        out.extend(a.to_le_bytes());
        out.extend(b.to_le_bytes());
    }
    // Texture coordinates: a corner count (0 for none), then u, v per corner in face order.
    let uvs = mesh.has_uvs() && mesh.uvs_aligned();
    u32s(&mut out, if uvs { mesh.faces.iter().map(Vec::len).sum() } else { 0 });
    if uvs {
        for uv in mesh.uvs.iter().flatten() {
            out.extend(uv.x.to_le_bytes());
            out.extend(uv.y.to_le_bytes());
        }
    }
    u32s(&mut out, mesh.seams.len());
    for [a, b] in &mesh.seams {
        out.extend(a.to_le_bytes());
        out.extend(b.to_le_bytes());
    }
    u32s(&mut out, mesh.pinned.len());
    for vertex in &mesh.pinned {
        out.extend(vertex.to_le_bytes());
    }
    let faces = mesh.faces.len();
    let multires = if kition_scene_model::multires::levels(mesh) > 0 {
        mesh.multires.iter().map(|level| encode_floats(level.iter().flat_map(|offset| offset.to_array()))).collect()
    } else {
        Vec::new()
    };
    let tail = serde_json::to_vec(&Tail {
        smooth: mesh.smooth,
        smooth_angle: mesh.smooth_angle,
        own_normals: mesh
            .own_normals
            .as_ref()
            .filter(|_| mesh.has_own_normals())
            .map(|own| encode_floats(own.turned().iter().flat_map(|normal| normal.to_array()))),
        uv_sets: mesh
            .fitting_uv_sets()
            .into_iter()
            .map(|set| Attribute { name: set.name.clone(), values: encode_floats(set.corners().iter().flat_map(|uv| uv.to_array())) })
            .collect(),
        groups: mesh.groups.clone(),
        shape_keys: mesh.shape_keys.clone(),
        attributes: mesh
            .attributes
            .iter()
            .map(|attribute| Attribute {
                name: attribute.name.clone(),
                values: encode_floats(attribute.values.iter().flat_map(|value| value.to_array())),
            })
            .collect(),
        mask: mesh.mask.clone(),
        face_sets: if mesh.face_sets.len() == faces { mesh.face_sets.clone() } else { Vec::new() },
        hidden: if mesh.hidden.len() == faces { mesh.hidden.clone() } else { Vec::new() },
        multires,
    })
    .unwrap_or_default();
    u32s(&mut out, tail.len());
    out.extend(tail);
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], SceneError> {
        let end = self.at.checked_add(count).ok_or_else(|| invalid("a mesh blob is damaged"))?;
        let slice = self.bytes.get(self.at..end).ok_or_else(|| invalid("a mesh blob is cut short"))?;
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, SceneError> {
        let bytes = self.take(4)?;
        let mut le = [0u8; 4];
        le.copy_from_slice(bytes);
        Ok(u32::from_le_bytes(le))
    }

    fn f32(&mut self) -> Result<f32, SceneError> {
        self.u32().map(f32::from_bits)
    }

    /// A count of items each at least `size` bytes, checked against what is left.
    fn count(&mut self, size: usize) -> Result<usize, SceneError> {
        let count = self.u32()? as usize;
        if count.saturating_mul(size) > self.bytes.len().saturating_sub(self.at) {
            return Err(invalid("a mesh blob claims more data than it has"));
        }
        Ok(count)
    }
}

/// The mesh of a blob.
pub fn decode(bytes: &[u8]) -> Result<Mesh, SceneError> {
    let mut reader = Reader { bytes, at: 0 };
    if reader.take(4)? != MAGIC {
        return Err(invalid("a mesh blob has the wrong magic"));
    }
    let mut mesh = Mesh::default();
    let vertices = reader.count(12)?;
    mesh.positions.reserve(vertices);
    for _ in 0..vertices {
        mesh.positions.push(Vec3::new(reader.f32()?, reader.f32()?, reader.f32()?));
    }
    let faces = reader.count(4)?;
    mesh.faces.reserve(faces);
    for _ in 0..faces {
        let corners = reader.count(4)?;
        let mut face = Vec::with_capacity(corners);
        for _ in 0..corners {
            face.push(reader.u32()?);
        }
        mesh.faces.push(face);
    }
    let loose = reader.count(8)?;
    for _ in 0..loose {
        mesh.loose_edges.push([reader.u32()?, reader.u32()?]);
    }
    let corners = reader.count(8)?;
    if corners > 0 {
        if corners != mesh.faces.iter().map(Vec::len).sum::<usize>() {
            return Err(invalid("a mesh blob's texture coordinates do not match its faces"));
        }
        for face in &mesh.faces {
            let mut uvs = Vec::with_capacity(face.len());
            for _ in face {
                uvs.push(Vec2::new(reader.f32()?, reader.f32()?));
            }
            mesh.uvs.push(uvs);
        }
    }
    let seams = reader.count(8)?;
    for _ in 0..seams {
        mesh.seams.push([reader.u32()?, reader.u32()?]);
    }
    let pins = reader.count(4)?;
    for _ in 0..pins {
        mesh.pinned.push(reader.u32()?);
    }
    if !mesh.seams.windows(2).all(|pair| matches!(pair, [a, b] if a < b)) || !mesh.pinned.windows(2).all(|pair| matches!(pair, [a, b] if a < b)) {
        return Err(invalid("a mesh blob's seams or pins are out of order"));
    }
    let length = reader.count(1)?;
    let tail: Tail = serde_json::from_slice(reader.take(length)?).map_err(|error| invalid(format!("a mesh blob's tail: {error}")))?;
    mesh.smooth = tail.smooth;
    if tail.smooth_angle.is_some_and(|angle| !(angle.is_finite() && (0.0..=180.0).contains(&angle))) {
        return Err(invalid("a mesh blob's smoothing angle is out of range"));
    }
    mesh.smooth_angle = tail.smooth_angle;
    mesh.own_normals = tail.own_normals.map(|own| CornerNormals::kept(&mesh.faces, decode_offsets(&own)?)).transpose()?;
    for set in tail.uv_sets.iter().take(MAX_UV_SETS) {
        let corners = decode_floats(&set.values, 2)?.as_chunks::<2>().0.iter().map(|uv| Vec2::from_array(*uv)).collect();
        mesh.uv_sets.push(UvSet::new(set.name.clone(), &mesh.faces, corners)?);
    }
    mesh.groups = tail.groups;
    mesh.shape_keys = tail.shape_keys;
    mesh.attributes = tail
        .attributes
        .into_iter()
        .map(|attribute| {
            let values = decode_floats(&attribute.values, 4)?.as_chunks::<4>().0.iter().map(|value| Vec4::from_array(*value)).collect();
            Ok(kition_scene_model::VertexAttribute { name: attribute.name, values })
        })
        .collect::<Result<_, SceneError>>()?;
    mesh.mask = tail.mask;
    mesh.face_sets = tail.face_sets;
    mesh.hidden = tail.hidden;
    mesh.multires = tail.multires.iter().map(|level| decode_offsets(level)).collect::<Result<_, _>>()?;
    if mesh.multires.iter().flatten().any(|offset| !offset.is_finite()) {
        return Err(invalid("a mesh blob's multiresolution offsets are not finite"));
    }
    // Face data or levels that do not fit the faces (written by a peer that changed them) are
    // dropped, as when they are read in the editor.
    kition_scene_model::sculpt::face_sets::tidy(&mut mesh);
    if kition_scene_model::multires::levels(&mesh) == 0 {
        mesh.multires.clear();
    }
    if reader.at != bytes.len() {
        return Err(invalid("a mesh blob has trailing data"));
    }
    mesh.validate()?;
    Ok(mesh)
}

/// Decoded meshes by blob hash, so reading a KDM state again decodes only meshes that changed, and
/// objects with the same mesh share it.
#[derive(Debug, Clone, Default)]
pub struct MeshCache(HashMap<String, SharedMesh>);

impl MeshCache {
    /// The mesh whose bytes hash to `hash`, decoded once: `bytes` are asked for only when it is not
    /// decoded yet, and `None` when they are not all here.
    pub fn get(&mut self, hash: &str, bytes: impl FnOnce() -> Option<Vec<u8>>) -> Option<Result<SharedMesh, SceneError>> {
        if let Some(mesh) = self.0.get(hash) {
            return Some(Ok(mesh.clone()));
        }
        let mesh = match decode(&bytes()?) {
            Ok(mesh) => SharedMesh::from(mesh),
            Err(error) => return Some(Err(error)),
        };
        self.0.insert(hash.to_owned(), mesh.clone());
        Some(Ok(mesh))
    }

    /// Decodes the meshes `wanted` names that are not decoded yet and whose bytes are all in `blobs`,
    /// side by side. One that is damaged is left for [`Self::get`] to report.
    pub fn decode_ahead<'a>(&mut self, wanted: impl IntoIterator<Item = &'a Manifest>, blobs: &dyn BlobSource) {
        let mut named = std::collections::HashSet::new();
        let missing: Vec<_> = wanted
            .into_iter()
            .filter(|manifest| !self.0.contains_key(&manifest.key) && named.insert(&manifest.key))
            .filter_map(|manifest| Some((manifest, manifest.held(blobs)?)))
            .collect();
        let decoded = parallel::map(&missing, 1, |(manifest, parts)| decode(&manifest.join(parts)?).ok().map(SharedMesh::from));
        for ((manifest, _), mesh) in missing.iter().zip(decoded) {
            if let Some(mesh) = mesh {
                self.0.insert(manifest.key.clone(), mesh);
            }
        }
    }

    /// Forgets meshes no longer named.
    pub fn retain(&mut self, keep: &std::collections::BTreeSet<String>) {
        self.0.retain(|hash, _| keep.contains(hash));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_kit::session::BlobSink;
    use kition_scene_model::Primitive;

    #[test]
    fn a_mesh_round_trips_and_damage_is_refused() {
        let mut ball = Primitive::UvSphere { segments: 8, rings: 4, radius: 1.0 }.build().unwrap();
        let [a, b] = ball.edges()[0];
        kition_scene_model::seams::mark(&mut ball, &[(a, b)], true).unwrap();
        ball.pinned = vec![2, 5];
        ball.smooth = true;
        ball.face_sets = (0..ball.faces.len() as u32).map(|face| face % 3).collect();
        ball.hidden = (0..ball.faces.len()).map(|face| face == 2).collect();
        kition_scene_model::multires::subdivide(&mut ball).unwrap();
        for (index, offset) in ball.multires[0].iter_mut().enumerate() {
            *offset = Vec3::new(index as f32 * 0.001, -0.5, 1.0 / 3.0);
        }
        let values = ball.positions.iter().map(|point| point.extend(1.0 / 3.0)).collect();
        ball.attributes = vec![kition_scene_model::VertexAttribute { name: "place".into(), values }];
        let bytes = encode(&ball);
        assert_eq!(decode(&bytes).unwrap(), ball);
        assert!(decode(b"KSMB\xff\xff\xff\xff").is_err());
        for cut in [3, bytes.len() / 2, bytes.len() - 1] {
            assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode(&longer).is_err());
    }

    #[test]
    fn sets_of_texture_coordinates_come_back() {
        let mut cube = Primitive::Cube { size: 1.0 }.build().unwrap();
        let corners: Vec<Vec2> = (0..24).map(|corner| Vec2::new(corner as f32 / 3.0, -1.5)).collect();
        for name in ["flat", "sleeve"] {
            cube.uv_sets.push(UvSet::new(name, &cube.faces, corners.clone()).unwrap());
        }
        let back = decode(&encode(&cube)).unwrap();
        assert_eq!(back, cube);
        assert_eq!(back.uv_set("sleeve").unwrap().concat(), corners);
        // One left from before an edit of the faces does not go into the file.
        cube.faces.pop();
        assert!(decode(&encode(&cube)).unwrap().uv_sets.is_empty());
    }

    #[test]
    fn numbers_come_back_from_their_text_or_are_refused() {
        let numbers = [0.0, -1.5, f32::MAX, 1.0 / 3.0, f32::MIN_POSITIVE, 7.0, -0.0, 2.5];
        let text = encode_floats(numbers.into_iter());
        assert_eq!(decode_floats(&text, 4).unwrap(), numbers);
        assert!(decode_floats(&text, 3).is_err(), "eight numbers are not threes");
        assert!(decode_floats(&text[..text.len() - 6], 4).is_err());
        assert!(decode_floats("AAA?", 1).is_err());
    }

    #[test]
    fn meshes_are_decoded_ahead_once_and_damaged_or_missing_ones_are_left() {
        let mut blobs = crate::blobs::SharedBlobs::default();
        let mut keep = |bytes: &[u8]| {
            let hash = blobs.put(bytes, MIME).hash().unwrap().to_owned();
            Manifest { key: hash.clone(), mime: MIME.into(), size: bytes.len() as u64, parts: vec![hash] }
        };
        let balls: Vec<Mesh> = (3..40).map(|segments| Primitive::UvSphere { segments, rings: 4, radius: 1.0 }.build().unwrap()).collect();
        let mut wanted: Vec<Manifest> = balls.iter().map(|ball| keep(&encode(ball))).collect();
        wanted.push(wanted[0].clone());
        let damaged = keep(b"KSMB damaged");
        let absent = Manifest { key: "0".repeat(64), mime: MIME.into(), size: 4, parts: vec!["0".repeat(64)] };
        let mut meshes = MeshCache::default();
        meshes.decode_ahead(wanted.iter().chain([&damaged, &absent]), &blobs);
        for (manifest, ball) in wanted.iter().zip(&balls) {
            let mesh = meshes.get(&manifest.key, || panic!("decoded already")).unwrap().unwrap();
            assert_eq!(mesh.as_ref(), ball);
        }
        assert!(meshes.get(&damaged.key, || damaged.assemble(&blobs)).unwrap().is_err());
        assert!(meshes.get(&absent.key, || absent.assemble(&blobs)).is_none());
    }

    #[test]
    fn the_normals_corners_have_of_their_own_round_trip() {
        let mut can = Primitive::Cylinder { vertices: 12, radius: 1.0, depth: 2.0, fill: Default::default() }.build().unwrap();
        can.smooth = true;
        let given: Vec<Vec<Vec3>> =
            can.faces.iter().map(|face| (0..face.len()).map(|corner| Vec3::new(0.1 * corner as f32, 0.5, 1.0).normalize()).collect()).collect();
        can.set_own_normals(&given);
        let read = decode(&encode(&can)).unwrap();
        assert!(read.has_own_normals());
        assert_eq!(read, can);
        // Normals of faces that are no longer there are not kept.
        can.faces.pop();
        assert!(!decode(&encode(&can)).unwrap().has_own_normals());
    }

    #[test]
    fn a_smoothing_angle_round_trips_and_a_wild_one_is_refused() {
        let mut can = Primitive::Cylinder { vertices: 12, radius: 1.0, depth: 2.0, fill: Default::default() }.build().unwrap();
        can.smooth = true;
        can.smooth_angle = Some(30.0);
        assert_eq!(decode(&encode(&can)).unwrap(), can);
        can.smooth_angle = None;
        assert_eq!(decode(&encode(&can)).unwrap().smooth_angle, None);
        can.smooth_angle = Some(515.662_04);
        assert!(decode(&encode(&can)).is_err());
    }
}
