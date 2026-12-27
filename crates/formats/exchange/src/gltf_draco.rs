//! Compressed geometry (`KHR_draco_mesh_compression`): before anything reads the meshes, each
//! compressed primitive gets plain accessors that hold what its stream unpacks to, and from then on
//! it is a primitive like any other.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use draco_core::{DataType, DecodeLimits, DracoError, ErrorKind, MeshDecoder};
use kition_scene_model::SceneError;
use serde_json::{Value, json};

use super::{Document, FLOAT, UNSIGNED_BYTE, UNSIGNED_INT, UNSIGNED_SHORT, usize_of};
use crate::{MAX_ITEMS, invalid};

pub(super) const EXTENSION: &str = "KHR_draco_mesh_compression";

/// The most bytes the compressed meshes of one file unpack to: a kilobyte can stand for millions of
/// points.
const MAX_BYTES: u64 = 1 << 30;

/// The accessors of one unpacked stream: its triangles' corners, and its attributes by their ids in it.
struct Stream {
    corners: usize,
    attributes: HashMap<u32, usize>,
}

/// A primitive to be read from plain accessors: where it is in the file, and the accessors.
struct Plain {
    mesh: usize,
    primitive: usize,
    corners: usize,
    attributes: Vec<(String, usize)>,
}

/// What is unpacked so far, each accessor with a view and a buffer of its own after the file's, and
/// how much more the file may unpack to.
struct Unpacked {
    first_accessor: usize,
    first_view: usize,
    first_buffer: usize,
    accessors: Vec<Value>,
    views: Vec<Value>,
    buffers: Vec<Vec<u8>>,
    points_left: u64,
    faces_left: u64,
    bytes_left: u64,
}

/// Whether `primitive` is compressed: once its file is unpacked, a list of triangles ([`unpack`]).
pub(super) fn is_compressed(primitive: &Value) -> bool {
    primitive.get("extensions").is_some_and(|extensions| extensions.get(EXTENSION).is_some())
}

fn too_large() -> SceneError {
    invalid("the file's meshes are too large together")
}

fn damaged(error: &DracoError) -> SceneError {
    if error.kind() == ErrorKind::LimitExceeded {
        return too_large();
    }
    invalid(format!("compressed geometry ({EXTENSION}) cannot be read: {error}"))
}

fn less(left: &mut u64, taken: usize) -> Result<(), SceneError> {
    *left = u64::try_from(taken).ok().and_then(|taken| left.checked_sub(taken)).ok_or_else(too_large)?;
    Ok(())
}

impl Unpacked {
    fn accessor(&mut self, bytes: Vec<u8>, component: u64, kind: &str, count: usize) -> usize {
        self.views.push(json!({ "buffer": self.first_buffer + self.buffers.len(), "byteLength": bytes.len() }));
        self.buffers.push(bytes);
        self.accessors.push(json!({
            "bufferView": self.first_view + self.views.len() - 1,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.first_accessor + self.accessors.len() - 1
    }

    fn stream(&mut self, bytes: &[u8]) -> Result<Stream, SceneError> {
        let limits =
            DecodeLimits::default().with_max_points(self.points_left).with_max_faces(self.faces_left).with_max_decoded_bytes(self.bytes_left);
        let mesh = MeshDecoder::new().decode_bytes(bytes, limits).map_err(|error| damaged(&error))?;
        let points = mesh.num_points();
        less(&mut self.points_left, points)?;
        less(&mut self.faces_left, mesh.num_faces())?;
        let count = mesh.num_faces().saturating_mul(3);
        less(&mut self.bytes_left, count.saturating_mul(4))?;
        let corners = mesh.faces().iter().flatten().flat_map(|corner| corner.0.to_le_bytes()).collect();
        let corners = self.accessor(corners, UNSIGNED_INT, "SCALAR", count);
        let mut attributes = HashMap::new();
        for index in 0..mesh.num_attributes() {
            let attribute = mesh.try_attribute(index).map_err(|error| damaged(&error))?;
            // What a glTF accessor can hold; the others belong to nothing a scene reads.
            let component = match attribute.data_type() {
                DataType::Int8 => 5120,
                DataType::Uint8 => UNSIGNED_BYTE,
                DataType::Int16 => 5122,
                DataType::Uint16 => UNSIGNED_SHORT,
                DataType::Uint32 => UNSIGNED_INT,
                DataType::Float32 => FLOAT,
                _ => continue,
            };
            let kind = match attribute.num_components() {
                1 => "SCALAR",
                2 => "VEC2",
                3 => "VEC3",
                4 => "VEC4",
                _ => continue,
            };
            // A stream keeps equal values once, so this can be far more than it unpacked.
            let element = attribute.data_type().byte_length() * usize::from(attribute.num_components());
            less(&mut self.bytes_left, points.saturating_mul(element))?;
            let values = attribute.read_packed_bytes(points).map_err(|error| damaged(&error))?;
            attributes.insert(attribute.unique_id(), self.accessor(values, component, kind, points));
        }
        Ok(Stream { corners, attributes })
    }
}

fn append(json: &mut Value, key: &str, values: Vec<Value>) {
    if let Some(list) = json.as_object_mut().map(|file| file.entry(key).or_insert_with(|| json!([]))).and_then(Value::as_array_mut) {
        list.extend(values);
    }
}

/// Gives every compressed primitive of a glTF file's `json` plain accessors, over buffers added to
/// the file's own. Primitives that name one stream share what it unpacks to. Each keeps its `mode`,
/// though a stream holds a list of triangles also for what was a strip.
pub(super) fn unpack(json: &mut Value, buffers: &mut Vec<Vec<u8>>) -> Result<(), SceneError> {
    let document = Document { json, buffers: std::mem::take(buffers), resolve: &|_| None, pictures: Default::default() };
    let mut unpacked = Unpacked {
        first_accessor: document.list("accessors").len(),
        first_view: document.list("bufferViews").len(),
        first_buffer: document.buffers.len(),
        accessors: Vec::new(),
        views: Vec::new(),
        buffers: Vec::new(),
        points_left: MAX_ITEMS as u64,
        faces_left: MAX_ITEMS as u64,
        bytes_left: MAX_BYTES,
    };
    let mut streams: HashMap<usize, Stream> = HashMap::new();
    let mut plain: Vec<Plain> = Vec::new();
    for (mesh, value) in document.list("meshes").iter().enumerate() {
        for (primitive, value) in value.get("primitives").and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().enumerate() {
            let Some(packed) = value.get("extensions").and_then(|extensions| extensions.get(EXTENSION)) else { continue };
            let view = usize_of(packed, "bufferView").ok_or_else(|| invalid(format!("the compressed geometry of mesh {mesh} has no buffer view")))?;
            let stream = match streams.entry(view) {
                Entry::Occupied(found) => found.into_mut(),
                Entry::Vacant(slot) => slot.insert(unpacked.stream(document.view_bytes(view)?)?),
            };
            let mut attributes = Vec::new();
            for (name, id) in packed.get("attributes").and_then(Value::as_object).into_iter().flatten() {
                let accessor = id
                    .as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .and_then(|id| stream.attributes.get(&id))
                    .ok_or_else(|| invalid(format!("the compressed geometry of mesh {mesh} has no {name}")))?;
                attributes.push((name.clone(), *accessor));
            }
            plain.push(Plain { mesh, primitive, corners: stream.corners, attributes });
        }
    }
    *buffers = document.buffers;
    buffers.append(&mut unpacked.buffers);
    append(json, "bufferViews", unpacked.views);
    append(json, "accessors", unpacked.accessors);
    for Plain { mesh, primitive, corners, attributes } in plain {
        // The polygons a file of this crate's names go by the order its triangles were written in,
        // which compression does not keep.
        if let Some(own) = json.pointer_mut(&format!("/meshes/{mesh}/extras/kition")).and_then(Value::as_object_mut) {
            own.remove("faceTriangles");
        }
        let Some(primitive) = json.pointer_mut(&format!("/meshes/{mesh}/primitives/{primitive}")).and_then(Value::as_object_mut) else { continue };
        primitive.insert("indices".into(), json!(corners));
        if let Some(named) = primitive.entry("attributes").or_insert_with(|| json!({})).as_object_mut() {
            named.extend(attributes.into_iter().map(|(name, accessor)| (name, json!(accessor))));
        }
    }
    Ok(())
}
