//! What a glTF file joins its vertices to (triangle lists, strips and fans, line lists, strips and
//! loops), and the meshes several nodes show, read once and shared.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, Imported, import};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, ObjectData};
use serde_json::{Value, json};

/// A `.glb` of `points`, each of `primitives` a mode and its indices, `nodes` nodes showing the mesh.
fn file(points: &[[f32; 3]], primitives: &[(Option<u64>, &[u16])], nodes: usize) -> Vec<u8> {
    let mut bin: Vec<u8> = points.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
    let mut accessors = vec![json!({ "bufferView": 0, "componentType": 5126, "count": points.len(), "type": "VEC3" })];
    let mut views = vec![json!({ "buffer": 0, "byteOffset": 0, "byteLength": bin.len() })];
    let mut shown = Vec::new();
    for (mode, indices) in primitives {
        let mut primitive = json!({ "attributes": { "POSITION": 0 } });
        if !indices.is_empty() {
            views.push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": indices.len() * 2 }));
            primitive["indices"] = json!(accessors.len());
            accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5123, "count": indices.len(), "type": "SCALAR" }));
            bin.extend(indices.iter().flat_map(|index| index.to_le_bytes()));
        }
        if let Some(mode) = mode {
            primitive["mode"] = json!(mode);
        }
        shown.push(primitive);
    }
    glb(
        json!({
            "asset": { "version": "2.0" },
            "nodes": (0..nodes).map(|index| json!({ "name": format!("Node {index}"), "mesh": 0, "translation": [index, 0, 0] })).collect::<Vec<_>>(),
            "meshes": [{ "primitives": shown }],
            "accessors": accessors,
            "bufferViews": views,
            "buffers": [{ "byteLength": bin.len() }],
        }),
        bin,
    )
}

fn glb(json: Value, mut bin: Vec<u8>) -> Vec<u8> {
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    for (kind, chunk) in [(0x4E4F_534Au32, text), (0x004E_4942, bin)] {
        out.extend((chunk.len() as u32).to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(chunk);
    }
    out
}

fn mesh(imported: &Imported, object: usize) -> &Mesh {
    let ObjectData::Mesh(mesh) = &imported.objects[object].data else { panic!("no mesh") };
    mesh
}

/// The faces' normals and areas, in the file's order.
fn faces(imported: &Imported) -> Vec<(Vec3, f32)> {
    let mesh = mesh(imported, 0);
    mesh.faces
        .iter()
        .map(|face| {
            let [a, b, c] = [0, 1, 2].map(|corner| mesh.positions[face[corner] as usize]);
            let normal = (b - a).cross(c - a);
            (normal.normalize(), normal.length() / 2.0)
        })
        .collect()
}

/// A band of two squares lying in the file's X-Y plane, as a strip's zigzag.
const BAND: [[f32; 3]; 6] = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0], [2.0, 1.0, 0.0]];

#[test]
fn a_triangle_strip_reads_as_its_triangles_all_facing_one_way() {
    let list = import(&file(&BAND, &[(None, &[0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4])], 1), Format::Glb).unwrap();
    for indices in [&[0u16, 1, 2, 3, 4, 5][..], &[]] {
        let strip = import(&file(&BAND, &[(Some(5), indices)], 1), Format::Glb).unwrap();
        assert_eq!(faces(&strip).len(), 4);
        assert_eq!(faces(&strip), faces(&list));
    }
}

#[test]
fn a_triangle_fan_reads_as_its_triangles_all_facing_one_way() {
    let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let list = import(&file(&points, &[(Some(4), &[0, 1, 2, 0, 2, 3, 0, 3, 4])], 1), Format::Glb).unwrap();
    let fan = import(&file(&points, &[(Some(6), &[0, 1, 2, 3, 4])], 1), Format::Glb).unwrap();
    assert_eq!(faces(&fan).len(), 3);
    assert_eq!(faces(&fan), faces(&list));
}

#[test]
fn line_strips_and_loops_read_as_edges_beside_the_faces() {
    let imported = import(&file(&BAND, &[(Some(5), &[0, 1, 2]), (Some(3), &[2, 3, 4]), (Some(2), &[3, 4, 5])], 1), Format::Glb).unwrap();
    let mesh = mesh(&imported, 0);
    assert_eq!((mesh.faces.len(), mesh.loose_edges.len()), (1, 2 + 3));
    // Too short for one: nothing, and no refusal.
    let short = import(&file(&BAND, &[(Some(5), &[0, 1]), (Some(6), &[0]), (Some(4), &[0, 1, 2])], 1), Format::Glb).unwrap();
    assert_eq!(faces(&short).len(), 1);
}

#[test]
fn a_mode_gltf_does_not_have_is_refused() {
    let error = import(&file(&BAND, &[(Some(7), &[0, 1, 2])], 1), Format::Glb).unwrap_err().to_string();
    assert!(error.contains("mode 7"), "{error}");
}

#[test]
fn nodes_that_show_one_mesh_share_it() {
    let imported = import(&file(&BAND, &[(None, &[0, 1, 2, 1, 3, 2])], 500), Format::Glb).unwrap();
    assert_eq!(imported.objects.len(), 500);
    let ObjectData::Mesh(first) = &imported.objects[0].data else { panic!() };
    for object in &imported.objects {
        let ObjectData::Mesh(mesh) = &object.data else { panic!() };
        assert!(mesh.shares(first), "{} has a copy of its own", object.name);
    }
}

#[test]
fn meshes_that_name_the_same_vertices_over_and_over_are_refused_before_they_are_read() {
    const POINTS: usize = 50_000;
    let bin = vec![0; POINTS * 12];
    let meshes: Vec<Value> = (0..500).map(|_| json!({ "primitives": [{ "attributes": { "POSITION": 0 } }] })).collect();
    let bytes = glb(
        json!({
            "asset": { "version": "2.0" },
            "nodes": (0..meshes.len()).map(|mesh| json!({ "mesh": mesh })).collect::<Vec<_>>(),
            "meshes": meshes,
            "accessors": [{ "bufferView": 0, "componentType": 5126, "count": POINTS, "type": "VEC3" }],
            "bufferViews": [{ "buffer": 0, "byteLength": bin.len() }],
            "buffers": [{ "byteLength": bin.len() }],
        }),
        bin,
    );
    let error = import(&bytes, Format::Glb).unwrap_err().to_string();
    assert!(error.contains("too large together"), "{error}");
}
