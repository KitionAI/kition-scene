//! What a glTF file joins its vertices to (triangle lists, strips and fans, line lists, strips and
//! loops), the meshes several nodes show, read once and shared, and how much memory a file may take.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, Imported, import};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, ObjectData};
use serde_json::{Value, json};

/// A `.glb` of `points`, each of `primitives` a mode and its indices, `nodes` nodes showing the mesh.
fn file(points: &[[f32; 3]], primitives: &[(Option<u64>, &[u16])], nodes: usize) -> Vec<u8> {
    let (json, bin) = parts(points, primitives, nodes);
    glb(json, bin)
}

/// The JSON and the binary chunk of [`file`].
fn parts(points: &[[f32; 3]], primitives: &[(Option<u64>, &[u16])], nodes: usize) -> (Value, Vec<u8>) {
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
    let json = json!({
        "asset": { "version": "2.0" },
        "nodes": (0..nodes).map(|index| json!({ "name": format!("Node {index}"), "mesh": 0, "translation": [index, 0, 0] })).collect::<Vec<_>>(),
        "meshes": [{ "primitives": shown }],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    (json, bin)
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
fn skinned_corners_weld_by_joint_influence_instead_of_slot_order() {
    // The two triangles of a square share B and C. C has different padding,
    // and B lists the same two joints in the opposite order.
    let [a, b, c, d, ..] = BAND;
    for swapped in [true, false] {
        let (mut json, mut bin) = parts(&[a, b, c, c, b, d], &[(None, &[])], 1);
        json["nodes"] = json!([{"mesh":0,"skin":0},{"name":"Root","children":[2]},{"name":"Tip","translation":[0,1,0]}]);
        json["skins"] = json!([{"joints":[1,2]}]);
        json["meshes"][0]["primitives"][0]["attributes"] = json!({"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2});
        let mut joints = [[0u8, 1, 0, 0]; 6];
        joints[3] = [0, 1, 1, 0];
        joints[4] = [1, 0, 0, 0];
        let mut weights = [[153u8, 102, 0, 0]; 6];
        if swapped {
            weights[4] = [102, 153, 0, 0];
        }
        for (view, values) in [(1, joints), (2, weights)] {
            let buffer = json!({"buffer":0,"byteOffset":bin.len(),"byteLength":24});
            json["bufferViews"].as_array_mut().unwrap().push(buffer);
            let accessor = json!({"bufferView":view,"componentType":5121,"count":6,"type":"VEC4","normalized":view == 2});
            json["accessors"].as_array_mut().unwrap().push(accessor);
            bin.extend(values.into_iter().flatten());
        }
        json["buffers"][0]["byteLength"] = json!(bin.len());

        let imported = import(&glb(json, bin), Format::Glb).unwrap();
        let mesh = mesh(&imported, 0);
        mesh.validate().unwrap();
        assert_eq!(mesh.vertex_count(), if swapped { 4 } else { 5 }, "skin slot order split a shared edge");
        let (first, second) = (&mesh.faces[0], &mesh.faces[1]);
        assert_eq!(first[2], second[0], "zero-weight slots do not move C");
        assert_eq!(first[1] == second[1], swapped, "only split B when its weights changed");
        let root = mesh.groups.iter().find(|group| group.name == "Root").unwrap();
        let expected = if swapped { 0.6 } else { 0.4 };
        assert!((root.weights[second[1] as usize] - expected).abs() < 1e-6);
    }
}

#[test]
fn removing_an_unused_vertex_keeps_the_morph_on_the_right_tip() {
    // Vertices 0 and 4 meet at rest. Only 4 moves, and unused vertex 1 precedes it.
    let points = [Vec3::ZERO, Vec3::Z, Vec3::X, Vec3::Y, Vec3::ZERO, -Vec3::X, -Vec3::Y].map(|p| p.to_array());
    for mode in [4, 1] {
        let (mut json, mut bin) = parts(&points, &[(Some(mode), &[0, 2, 3, 4, 5, 6])], 2);
        let start = bin.len();
        let mut offsets = [[0.0f32; 3]; 7];
        offsets[4][1] = 1.0;
        bin.extend(offsets.into_iter().flatten().flat_map(f32::to_le_bytes));
        json["buffers"][0]["byteLength"] = json!(bin.len());
        let view = json!({ "buffer": 0, "byteOffset": start, "byteLength": bin.len() - start });
        let accessor = json!({ "bufferView": 2, "componentType": 5126, "count": points.len(), "type": "VEC3" });
        json["bufferViews"].as_array_mut().unwrap().push(view);
        json["accessors"].as_array_mut().unwrap().push(accessor);
        json["meshes"][0]["primitives"][0]["targets"] = json!([{ "POSITION": 2 }]);
        json["nodes"][1]["weights"] = json!([1.0]);

        let imported = import(&glb(json, bin), Format::Glb).unwrap();
        for (node, weight) in [0.0, 1.0].into_iter().enumerate() {
            let mesh = mesh(&imported, node);
            mesh.validate().unwrap();
            assert_eq!(mesh.positions.len(), 6);
            assert_eq!(mesh.positions[0], mesh.positions[3]);
            let key = &mesh.shape_keys[0];
            assert_eq!(key.value, weight);
            assert_eq!(key.offsets[0], Vec3::ZERO);
            assert_eq!(key.offsets[3], Vec3::Z, "compaction lost the second tip offset");
        }
    }
}

/// A mesh has one material: that of the triangle lists, which a strip or a fan before them (once
/// left out) does not take away; without a list, the strip's or fan's.
#[test]
fn a_strip_does_not_take_the_material_of_the_triangle_list() {
    let list: &[u16] = &[0, 1, 2];
    let strip: &[u16] = &[2, 3, 4, 5];
    // The primitives' modes and materials, in the file's order, and the material the mesh gets.
    type Case<'a> = (&'a [(u64, &'a [u16], Option<u64>)], Option<usize>);
    let cases: [Case<'_>; 6] = [
        (&[(5, strip, Some(0)), (4, list, Some(1))], Some(1)),
        (&[(4, list, Some(1)), (6, strip, Some(0))], Some(1)),
        (&[(4, list, None), (5, strip, Some(0))], None),
        (&[(5, strip, Some(0)), (4, list, None), (4, list, Some(1))], Some(1)),
        (&[(6, strip, None), (5, strip, Some(1))], Some(1)),
        (&[(1, list, Some(0)), (4, list, Some(1))], Some(1)),
    ];
    for (primitives, material) in cases {
        let points: Vec<[f32; 3]> = BAND.to_vec();
        let shown: Vec<(Option<u64>, &[u16])> = primitives.iter().map(|(mode, indices, _)| (Some(*mode), *indices)).collect();
        let (mut json, bin) = parts(&points, &shown, 1);
        json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }]);
        for (index, (_, _, material)) in primitives.iter().enumerate() {
            if let Some(material) = material {
                json["meshes"][0]["primitives"][index]["material"] = json!(material);
            }
        }
        // Compressed, a strip is unpacked as a list of triangles, and is a strip still.
        let (stream, attributes) = stream();
        let mut packed = (json.clone(), bin.clone());
        let views = packed.0["bufferViews"].as_array_mut().unwrap();
        views.push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": stream.len() }));
        let extensions = json!({ "KHR_draco_mesh_compression": { "bufferView": views.len() - 1, "attributes": attributes } });
        packed.1.extend(stream);
        packed.0["buffers"][0]["byteLength"] = json!(packed.1.len());
        for primitive in packed.0["meshes"][0]["primitives"].as_array_mut().unwrap() {
            if primitive["mode"] == 5 {
                primitive["extensions"] = extensions.clone();
            }
        }
        assert_eq!(import(&glb(json, bin), Format::Glb).unwrap().objects[0].material, material, "{primitives:?}");
        let packed = import(&glb(packed.0, packed.1), Format::Glb).unwrap();
        assert_eq!(packed.objects[0].material, material, "{primitives:?}, the strips compressed");
        let strips = primitives.iter().filter(|(mode, ..)| *mode == 5).count();
        assert!(strips == 0 || mesh(&packed, 0).faces.len() >= 12, "the box of the stream");
    }
}

#[test]
fn gltf_materials_follow_the_edges_and_faces_that_survive_welding() {
    let mut points = BAND;
    points[5] = points[0];
    for mode in [1, 2, 3] {
        let (mut json, bin) = parts(&points, &[(Some(mode), &[0, 5]), (Some(1), &[1, 2])], 1);
        json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        json["meshes"][0]["primitives"][1]["material"] = json!(1);
        let imported = import(&glb(json, bin), Format::Glb).unwrap();
        assert_eq!(mesh(&imported, 0).loose_edges.len(), 1);
        assert_eq!(imported.objects[0].material, Some(1), "a collapsed wire took the material of a surviving edge");
        assert_eq!(imported.left_out.said(), None);
    }
}

#[test]
fn gltf_materials_ignore_collapsed_faces_in_the_choice_and_the_warning() {
    for mode in [4, 5, 6] {
        let (mut json, bin) = parts(&BAND, &[(Some(mode), &[0, 1, 0]), (Some(5), &[1, 1, 2, 3]), (Some(1), &[4, 5])], 2);
        json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }]);
        for (index, material) in [(0, 0), (1, 1), (2, 0)] {
            json["meshes"][0]["primitives"][index]["material"] = json!(material);
        }
        let imported = import(&glb(json, bin), Format::Glb).unwrap();
        for index in 0..2 {
            assert_eq!(mesh(&imported, index).faces.len(), 1);
            assert_eq!(imported.objects[index].material, Some(1), "a collapsed face took the material of a surviving strip");
        }
        // Red is lost on the edge alone: no face that comes in has it.
        assert_eq!(imported.left_out.said(), Some(beside_faces("Node 0 shows Blue, not Red")));
    }
}

/// What is said of an object whose edges take the material of its faces.
fn beside_faces(shown: &str) -> String {
    format!(
        "An object here has one material, so its edges without a face show that of its faces: {shown}. To keep them, give the edges of each \
         material an object of their own in the file."
    )
}

/// Edges beside faces show the material of the faces. The import says which one they had: once for an
/// object, and only for edges that come in with another material than the faces show.
#[test]
fn gltf_materials_of_the_wires_beside_faces_are_said() {
    // The primitives' modes, indices and materials, in the file's order, the material the object gets
    // and what is said.
    type Case<'a> = (&'a [(u64, &'a [u16], Option<u64>)], Option<usize>, Option<String>);
    let face: &[u16] = &[0, 1, 2];
    let both = |shown: &str| {
        Some(format!(
            "An object here has one material, so all its faces and edges show the same: {shown}. To keep them, give the faces and edges of each \
             material an object of their own in the file."
        ))
    };
    let cases: [Case<'_>; 10] = [
        (&[(4, face, Some(0)), (1, &[2, 3], Some(1))], Some(0), Some(beside_faces("Node 0 shows Red, not Blue"))),
        // The lines come first in the file, and two of them have one material.
        (
            &[(3, &[2, 3, 4], Some(2)), (1, &[4, 5], Some(1)), (2, &[3, 4, 5], Some(2)), (5, &[0, 1, 2, 3], Some(0))],
            Some(0),
            Some(beside_faces("Node 0 shows Red, not Blue, Green")),
        ),
        (&[(4, face, None), (1, &[2, 3], Some(1))], None, Some(beside_faces("Node 0 shows the default material, not Blue"))),
        (&[(4, face, Some(0)), (1, &[2, 3], None)], Some(0), Some(beside_faces("Node 0 shows Red, not the default material"))),
        // A face loses its material as well: still one sentence for the object.
        (&[(4, face, Some(0)), (4, &[1, 3, 2], Some(1)), (1, &[4, 5], Some(2))], Some(0), both("Node 0 shows Red, not Blue, Green")),
        (&[(4, face, Some(0)), (4, &[1, 3, 2], Some(1)), (1, &[4, 5], Some(1))], Some(0), both("Node 0 shows Red, not Blue")),
        // Nothing is lost: one material for both, or an edge without a length.
        (&[(4, face, Some(0)), (1, &[2, 3], Some(0))], Some(0), None),
        (&[(4, face, None), (1, &[2, 3], None)], None, None),
        (&[(4, face, Some(0)), (1, &[3, 3], Some(1))], Some(0), None),
        (&[(4, face, Some(0)), (1, &[2, 3], Some(0)), (3, &[4, 4, 4], Some(1))], Some(0), None),
    ];
    for (primitives, material, said) in cases {
        let shown: Vec<(Option<u64>, &[u16])> = primitives.iter().map(|(mode, indices, _)| (Some(*mode), *indices)).collect();
        let (mut json, bin) = parts(&BAND, &shown, 2);
        json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }, { "name": "Green" }]);
        for (index, (_, _, material)) in primitives.iter().enumerate() {
            if let Some(material) = material {
                json["meshes"][0]["primitives"][index]["material"] = json!(material);
            }
        }
        let imported = import(&glb(json, bin), Format::Glb).unwrap();
        assert_eq!(imported.objects.iter().map(|object| object.material).collect::<Vec<_>>(), [material; 2], "{primitives:?}");
        assert_eq!(imported.left_out.said(), said, "{primitives:?}");
    }
}

/// The edges of a mesh without faces show one material too, and the others are said.
#[test]
fn gltf_materials_of_the_other_wires_are_said() {
    let (mut json, bin) = parts(&BAND, &[(Some(1), &[0, 1]), (Some(3), &[2, 3, 4]), (Some(1), &[5, 5])], 1);
    json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }, { "name": "Green" }]);
    for primitive in 0..3 {
        json["meshes"][0]["primitives"][primitive]["material"] = json!(primitive);
    }
    let imported = import(&glb(json, bin), Format::Glb).unwrap();
    assert_eq!((mesh(&imported, 0).loose_edges.len(), imported.objects[0].material), (3, Some(0)));
    // Green is on an edge without a length, which shows nowhere.
    assert_eq!(
        imported.left_out.said().unwrap(),
        "An object here has one material, so all its edges show the same: Node 0 shows Red, not Blue. To keep them, give the edges of each \
         material an object of their own in the file."
    );
}

/// Joints move a mesh for the nodes with a skin only: a node without one shows the same mesh with its
/// corners joined as in a file without joints.
#[test]
fn a_node_without_a_skin_does_not_split_corners_by_joint() {
    let [a, b, c, d, ..] = BAND;
    let (mut json, mut bin) = parts(&[a, b, c, c, b, d], &[(None, &[])], 1);
    json["nodes"] = json!([{"mesh":0,"skin":0},{"name":"Root","children":[2]},{"name":"Tip","translation":[0,1,0]},{"mesh":0},{"mesh":0}]);
    json["skins"] = json!([{"joints":[1,2]}]);
    json["meshes"][0]["primitives"][0]["attributes"] = json!({"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2});
    let joints = [[0u8, 1, 0, 0]; 6];
    let mut weights = [[153u8, 102, 0, 0]; 6];
    weights[4] = [102, 153, 0, 0];
    for (view, values) in [(1, joints), (2, weights)] {
        let buffer = json!({"buffer":0,"byteOffset":bin.len(),"byteLength":24});
        json["bufferViews"].as_array_mut().unwrap().push(buffer);
        let accessor = json!({"bufferView":view,"componentType":5121,"count":6,"type":"VEC4","normalized":view == 2});
        json["accessors"].as_array_mut().unwrap().push(accessor);
        bin.extend(values.into_iter().flatten());
    }
    json["buffers"][0]["byteLength"] = json!(bin.len());
    let imported = import(&glb(json, bin), Format::Glb).unwrap();
    let meshes: Vec<&Mesh> =
        imported.objects.iter().filter_map(|object| if let ObjectData::Mesh(mesh) = &object.data { Some(&**mesh) } else { None }).collect();
    assert_eq!(meshes.len(), 3);
    let (skinned, still): (Vec<&Mesh>, Vec<&Mesh>) = meshes.into_iter().partition(|mesh| !mesh.groups.is_empty());
    assert_eq!((skinned.len(), still.len()), (1, 2));
    assert_eq!(skinned[0].vertex_count(), 5, "the corner two weights pull at stays apart");
    for mesh in still {
        assert_eq!((mesh.vertex_count(), mesh.faces.len()), (4, 2), "nothing moves these corners apart");
    }
}

/// A mesh that shows three vertices of a large buffer keeps no room for the others.
#[test]
fn shape_keys_of_unused_vertices_take_no_memory() {
    let points: Vec<[f32; 3]> = (0..20_000u16).map(|at| [f32::from(at), f32::from(at % 7), f32::from(at % 3)]).collect();
    let (mut json, bin) = parts(&points, &[(None, &[0, 1, 2])], 1);
    json["meshes"][0]["primitives"][0]["targets"] = json!([{ "POSITION": 0 }, { "POSITION": 0 }]);
    let imported = import(&glb(json, bin), Format::Glb).unwrap();
    let mesh = mesh(&imported, 0);
    assert_eq!((mesh.positions.len(), mesh.shape_keys.len()), (3, 2));
    for key in &mesh.shape_keys {
        assert_eq!(key.offsets.len(), 3);
        assert!(key.offsets.capacity() < 100, "room for {} offsets is held", key.offsets.capacity());
    }
}

/// What a mesh cannot show is said of the first object with it: its points, and the materials of its
/// faces other than the one it has.
#[test]
fn points_and_other_materials_left_out_are_said() {
    let list: &[u16] = &[0, 1, 2];
    let faces: [(Option<u64>, &[u16]); 2] = [(Some(4), list), (Some(5), &[2, 3, 4, 5])];
    assert_eq!(import(&file(&BAND, &faces, 1), Format::Glb).unwrap().left_out.said(), None);
    // Two lists of points: four that indices name, and the band's six as they are.
    let shown: [(Option<u64>, &[u16]); 5] = [faces[0], faces[1], (Some(4), &[1, 3, 2]), (Some(0), &[0, 1, 2, 3]), (Some(0), &[])];
    let (mut json, bin) = parts(&BAND, &shown, 2);
    json["materials"] = json!([{ "name": "Red" }, { "name": "Blue" }]);
    for (primitive, material) in [(0, 0), (1, 1), (3, 1)] {
        json["meshes"][0]["primitives"][primitive]["material"] = json!(material);
    }
    let imported = import(&glb(json, bin), Format::Glb).unwrap();
    assert_eq!(imported.objects[0].material, Some(0));
    assert_eq!(
        imported.left_out.said().unwrap(),
        "An object here has one material, so all its faces show the same: Node 0 shows Red, not the default material, Blue. To keep them, give the \
         faces of each material an object of their own in the file. Points left out, since a mesh here is faces and edges: 10 of Node 0."
    );
}

/// A compressed box, and the ids of its attributes (`tests/compressed.rs` says where it is from).
fn stream() -> (Vec<u8>, Value) {
    let file = include_bytes!("fixtures/compressed.glb");
    let length = u32::from_le_bytes(file[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&file[20..20 + length]).unwrap();
    let view = &json["bufferViews"][0];
    let at = 28 + length + view["byteOffset"].as_u64().unwrap() as usize;
    let attributes = json["meshes"][0]["primitives"][0]["extensions"]["KHR_draco_mesh_compression"]["attributes"].clone();
    (file[at..at + view["byteLength"].as_u64().unwrap() as usize].to_vec(), attributes)
}

/// A `.glb` of `points` zero vertices that every one of `meshes` names.
fn heavy(points: usize, meshes: &[Value], nodes: &[Value]) -> Vec<u8> {
    let bin = vec![0; points * 12];
    glb(
        json!({
            "asset": { "version": "2.0" },
            "nodes": nodes,
            "meshes": meshes,
            "accessors": [{ "bufferView": 0, "componentType": 5126, "count": points, "type": "VEC3" }],
            "bufferViews": [{ "buffer": 0, "byteLength": bin.len() }],
            "buffers": [{ "byteLength": bin.len() }],
        }),
        bin,
    )
}

fn too_large(bytes: &[u8]) -> String {
    let error = import(bytes, Format::Glb).unwrap_err().to_string();
    assert!(error.contains("too large together") && error.contains("GB of memory"), "{error}");
    error
}

/// Many meshes cut from one vertex buffer (each names all of it, and shows its own part) are read:
/// what they name together is not what they hold.
#[test]
fn meshes_that_share_one_vertex_buffer_are_read() {
    let meshes: Vec<Value> = (0..500).map(|_| json!({ "primitives": [{ "attributes": { "POSITION": 0 } }] })).collect();
    let nodes: Vec<Value> = (0..meshes.len()).map(|mesh| json!({ "mesh": mesh })).collect();
    assert_eq!(import(&heavy(50_000, &meshes, &nodes), Format::Glb).unwrap().objects.len(), 500);
}

/// Shape keys that name one accessor over and over are refused before any is read, with the size.
#[test]
fn shape_keys_that_name_one_accessor_over_and_over_are_refused() {
    let targets = vec![json!({ "POSITION": 0 }); 10_000];
    let mesh = json!({ "primitives": [{ "attributes": { "POSITION": 0 }, "targets": targets }] });
    let error = too_large(&heavy(200_000, std::slice::from_ref(&mesh), &[json!({ "mesh": 0 })]));
    assert!(error.contains("take 24.0 GB") && error.contains("may take 16.0 GB"), "{error}");
    // A mesh no node shows is not read, and takes nothing.
    assert!(import(&heavy(200_000, std::slice::from_ref(&mesh), &[json!({ "name": "Empty" })]), Format::Glb).is_ok());
}

/// Every node that sets the shape keys itself has a mesh of its own; they are reckoned before the
/// first is copied.
#[test]
fn copies_for_nodes_with_their_own_weights_are_reckoned() {
    const POINTS: u16 = 6_000;
    const KEYS: usize = 100;
    let indices: Vec<u16> = (0..POINTS).collect();
    let points: Vec<[f32; 3]> = (0..POINTS).map(|at| [f32::from(at), f32::from(at % 7), f32::from(at % 3)]).collect();
    let file = |nodes: usize, weights: bool| {
        let (mut json, bin) = parts(&points, &[(None, &indices[..])], nodes);
        json["meshes"][0]["primitives"][0]["targets"] = json!(vec![json!({ "POSITION": 0 }); KEYS]);
        if weights {
            for node in json["nodes"].as_array_mut().unwrap() {
                node["weights"] = json!([1.0]);
            }
        }
        glb(json, bin)
    };
    // Some 7.4 MB each.
    too_large(&file(4_000, true));
    // Without weights of their own they share the one.
    assert_eq!(import(&file(4_000, false), Format::Glb).unwrap().objects.len(), 4_000);
    let few = import(&file(3, true), Format::Glb).unwrap();
    assert!((0..3).all(|object| mesh(&few, object).shape_keys.len() == KEYS && mesh(&few, object).shape_keys[0].value == 1.0));
}

/// A vertex group has a weight for every vertex: joints enough make a small file large.
#[test]
fn groups_for_more_joints_than_fit_are_refused() {
    const POINTS: u32 = 70_000;
    let mut bin: Vec<u8> = (0..POINTS).flat_map(|at| [at as f32, (at % 7) as f32, 0.0]).flat_map(f32::to_le_bytes).collect();
    let joints = bin.len();
    bin.extend((0..POINTS).flat_map(|at| [at as u16, 0, 0, 0]).flat_map(u16::to_le_bytes));
    let weights = bin.len();
    bin.extend((0..POINTS).flat_map(|_| [255u8, 0, 0, 0]));
    let accessor = |view: usize, component: u32, kind: &str| json!({ "bufferView": view, "componentType": component, "count": POINTS, "type": kind });
    let view = |from: usize, to: usize| json!({ "buffer": 0, "byteOffset": from, "byteLength": to - from });
    let json = json!({
        "asset": { "version": "2.0" },
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 } }] }],
        "accessors": [accessor(0, 5126, "VEC3"), accessor(1, 5123, "VEC4"), accessor(2, 5121, "VEC4")],
        "bufferViews": [view(0, joints), view(joints, weights), view(weights, bin.len())],
        "buffers": [{ "byteLength": bin.len() }],
    });
    too_large(&glb(json, bin));
}
