//! glTF files other programs compress: geometry with `KHR_draco_mesh_compression`, pictures with
//! `EXT_texture_webp`, and the extensions a file may require that this kit does not read.
//!
//! `fixtures/compressed.glb` was made for these tests with the encoders of the two formats' own
//! projects (draco3d 1.5.9, cwebp 1.6): a 2 × 4 × 6 box of 24 vertices with normals and texture
//! coordinates (EdgeBreaker), a skinned band of six vertices (sequential), and a 16 × 16 lossy
//! picture of four colours. `fixtures/compressed-smooth.glb` is a roof of six vertices whose slopes
//! share the normals of the ridge (EdgeBreaker). Their accessors have no buffer view: the geometry is
//! in the streams alone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, Imported, import, place};
use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{ImageFormat, Mesh, ObjectData, Scene};
use serde_json::{Value, json};

const FILE: &[u8] = include_bytes!("fixtures/compressed.glb");
const SMOOTH: &[u8] = include_bytes!("fixtures/compressed-smooth.glb");

/// The JSON and the binary chunk of a `.glb`.
fn parts(bytes: &[u8]) -> (Value, Vec<u8>) {
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    (serde_json::from_slice(&bytes[20..20 + length]).unwrap(), bytes[28 + length..].to_vec())
}

fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).unwrap();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// The file with its JSON changed.
fn changed(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    changed_from(FILE, change)
}

fn changed_from(file: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let (mut json, bin) = parts(file);
    change(&mut json);
    glb(&json, &bin)
}

fn mesh<'a>(imported: &'a Imported, name: &str) -> &'a Mesh {
    let object = imported.objects.iter().find(|object| object.name == name).unwrap_or_else(|| panic!("no {name}"));
    let ObjectData::Mesh(mesh) = &object.data else { panic!("{name} is not a mesh") };
    mesh
}

/// The sides of the box in the file's axes: the way each faces, and the ways its picture's right and
/// top edges lie.
const SIDES: [[Vec3; 3]; 6] = [
    [Vec3::X, Vec3::NEG_Z, Vec3::Y],
    [Vec3::NEG_X, Vec3::Z, Vec3::Y],
    [Vec3::Y, Vec3::X, Vec3::NEG_Z],
    [Vec3::NEG_Y, Vec3::X, Vec3::Z],
    [Vec3::Z, Vec3::X, Vec3::Y],
    [Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y],
];

/// The box: its eight corners and twelve triangles, each facing out with its side's corners of the
/// picture.
fn is_the_box(mesh: &Mesh) {
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (8, 12));
    assert!(!mesh.smooth, "each side has its own normal");
    for point in &mesh.positions {
        // Y up in the file, Z up in the scene.
        assert!(point.abs().distance(Vec3::new(1.0, 3.0, 2.0)) < 1e-3, "{point}");
    }
    assert_eq!(mesh.uvs.len(), 12, "every triangle has its texture coordinates");
    let in_file = |point: Vec3| Vec3::new(point.x, point.z, -point.y);
    for (index, face) in mesh.faces.iter().enumerate() {
        assert_eq!((face.len(), mesh.uvs[index].len()), (3, 3));
        let centre = face.iter().map(|vertex| mesh.positions[*vertex as usize]).sum::<Vec3>() / 3.0;
        let normal = mesh.face_normal(face);
        assert!(normal.dot(centre) > 0.5, "face {index} faces out");
        let [_, right, up] = SIDES.into_iter().find(|[out, ..]| in_file(normal).dot(*out) > 0.9).unwrap();
        for (corner, vertex) in face.iter().enumerate() {
            let point = in_file(mesh.positions[*vertex as usize]) / Vec3::new(1.0, 2.0, 3.0);
            let expected = Vec2::new((point.dot(right) + 1.0) / 2.0, (point.dot(up) + 1.0) / 2.0);
            let uv = mesh.uvs[index][corner];
            assert!(uv.distance(expected) < 2e-3, "corner {corner} of face {index}: {uv}, not {expected}");
        }
    }
}

#[test]
fn compressed_geometry_and_webp_pictures_come_in() {
    let imported = import(FILE, Format::Glb).unwrap();
    is_the_box(mesh(&imported, "Box"));

    let band = mesh(&imported, "Band");
    assert_eq!((band.positions.len(), band.faces.len()), (6, 4));
    let weight = |name: &str, height: f32| -> f32 {
        let group = band.groups.iter().find(|group| group.name == name).unwrap_or_else(|| panic!("no {name}"));
        let at = |vertex: &usize| (band.positions[*vertex].z - height).abs() < 1e-3;
        let found: Vec<f32> = (0..band.positions.len()).filter(at).map(|vertex| group.weights[vertex]).collect();
        assert!(found.len() == 2 && found[0] == found[1], "{name} at {height}: {found:?}");
        found[0]
    };
    let heights = [0.0, 1.0, 2.0];
    assert_eq!(heights.map(|height| weight("Lower", height)), [1.0, 0.5, 0.0]);
    assert_eq!(heights.map(|height| weight("Upper", height)), [0.0, 0.5, 1.0]);

    let material = imported.materials.iter().find(|material| material.name == "Painted").unwrap();
    let image = imported.images.iter().find(|image| Some(&image.hash) == material.base_color_texture.as_ref()).unwrap();
    assert_eq!(image.format, ImageFormat::Png, "a scene keeps the picture as a PNG");
    let (width, height, pixels) = kition_scene_model::pixels::decode_rgba8(image).unwrap();
    assert_eq!((width, height), (16, 16));
    for (x, y, colour) in [(3, 3, [200, 40, 40]), (12, 3, [40, 200, 40]), (3, 12, [40, 40, 200]), (12, 12, [220, 220, 40])] {
        let pixel = &pixels[(y * 16 + x) * 4..][..4];
        assert!(pixel.iter().zip([colour[0], colour[1], colour[2], 255]).all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 4), "{x}, {y}: {pixel:?}");
    }

    let mut scene = Scene::empty();
    place(&mut scene, imported).unwrap();
    scene.validate().unwrap();
}

/// A surface is smooth when the file's normals are those of its vertices. Without them it is flat, so
/// this says that they came, and [`is_the_box`] that each went to its own corner.
#[test]
fn compressed_normals_make_a_surface_smooth() {
    let roof = |file: &[u8]| {
        let imported = import(file, Format::Glb).unwrap();
        let roof = mesh(&imported, "Roof");
        assert_eq!((roof.positions.len(), roof.faces.len()), (6, 4));
        roof.smooth
    };
    assert!(roof(SMOOTH));
    let without = changed_from(SMOOTH, |json| {
        let primitive = &mut json["meshes"][0]["primitives"][0];
        primitive["attributes"].as_object_mut().unwrap().remove("NORMAL");
        primitive["extensions"]["KHR_draco_mesh_compression"]["attributes"].as_object_mut().unwrap().remove("NORMAL");
    });
    assert!(!roof(&without));
}

#[test]
fn meshes_that_share_a_stream_both_come_in() {
    let bytes = changed(|json| {
        let mut again = json["meshes"][0].clone();
        again["name"] = json!("Again");
        json["meshes"].as_array_mut().unwrap().push(again);
        json["nodes"].as_array_mut().unwrap().push(json!({ "name": "Again", "mesh": 2 }));
        json["scenes"][0]["nodes"] = json!([0, 1, 2, 5]);
    });
    let imported = import(&bytes, Format::Glb).unwrap();
    is_the_box(mesh(&imported, "Box"));
    is_the_box(mesh(&imported, "Again"));
}

/// A file this kit wrote names its polygons by the order of their triangles. Compressing it in
/// another program changes that order, so its triangles come in as they are.
#[test]
fn polygons_named_before_compression_are_not_taken_from_other_triangles() {
    let bytes = changed(|json| json["meshes"][0]["extras"] = json!({ "kition": { "faceTriangles": [2, 2, 2, 2, 2, 2] } }));
    is_the_box(mesh(&import(&bytes, Format::Glb).unwrap(), "Box"));
}

#[test]
fn a_webp_picture_that_cannot_be_read_gives_way_to_the_files_png() {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[1, 2, 3, 255]).unwrap();
    let (mut json, mut bin) = parts(FILE);
    let view = json["images"][0]["bufferView"].as_u64().unwrap() as usize;
    let start = json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    json["bufferViews"].as_array_mut().unwrap().push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": png.len() }));
    let added = json["bufferViews"].as_array().unwrap().len() - 1;
    json["images"].as_array_mut().unwrap().push(json!({ "bufferView": added, "mimeType": "image/png" }));
    json["textures"][0]["source"] = json!(1);
    bin.extend(&png);
    bin.resize(bin.len().next_multiple_of(4), 0);
    json["buffers"][0]["byteLength"] = json!(bin.len());
    let shown = |bin: &[u8]| {
        let imported = import(&glb(&json, bin), Format::Glb).unwrap();
        let hash = imported.materials[0].base_color_texture.clone().expect("the material has its picture");
        let image = imported.images.iter().find(|image| image.hash == hash).unwrap();
        kition_scene_model::pixels::decode_rgba8(image).unwrap()
    };
    assert_eq!(shown(&bin).0, 16, "the WebP picture, which can be read");
    bin[start + 12..start + 32].fill(0xFF);
    assert_eq!(shown(&bin), (1, 1, vec![1, 2, 3, 255]), "the PNG beside the damaged one");
}

/// One that packs or adds geometry, or that nobody here knows.
#[test]
fn a_required_extension_the_model_needs_is_refused_by_its_name() {
    for name in ["EXT_meshopt_compression", "KHR_mesh_quantization", "EXT_mesh_gpu_instancing", "ACME_own_format"] {
        let requires = changed(|json| json["extensionsRequired"].as_array_mut().unwrap().push(json!(name)));
        let error = import(&requires, Format::Glb).unwrap_err().to_string();
        assert!(error.starts_with("unsupported:") && error.contains(&format!("needs {name}, which Scene does not read")), "{error}");
        // One a file only uses can be left out, and is told of.
        let uses = changed(|json| json["extensionsUsed"].as_array_mut().unwrap().push(json!(name)));
        let (mut used, plain) = (import(&uses, Format::Glb).unwrap(), import(FILE, Format::Glb).unwrap());
        assert!(used.left_out.said().unwrap().contains(name), "{:?}", used.left_out.said());
        used.left_out = plain.left_out.clone();
        assert_eq!(used, plain, "{name}");
    }
}

/// One that says how surfaces look, where their pictures lie or how the scene is lit: the model comes
/// in without it, and says so unless the extension is read.
#[test]
fn a_required_extension_that_only_changes_the_look_keeps_nothing_out() {
    let looks = [
        "KHR_texture_transform",
        "KHR_texture_basisu",
        "KHR_materials_unlit",
        "KHR_materials_pbrSpecularGlossiness",
        "KHR_materials_variants",
        "KHR_lights_punctual",
    ];
    for name in looks {
        let requires = changed(|json| {
            json["extensionsRequired"].as_array_mut().unwrap().push(json!(name));
            json["materials"][0]["extensions"][name] = json!({});
        });
        let mut imported = import(&requires, Format::Glb).unwrap();
        let said = std::mem::take(&mut imported.left_out).said();
        assert_eq!(imported, import(FILE, Format::Glb).unwrap(), "{name}");
        let left_out = format!("Left out, since Scene does not read it: what the file says with {name}.");
        assert_eq!(said, (name != "KHR_lights_punctual").then_some(left_out));
    }
}

#[test]
fn damaged_streams_are_refused_or_read() {
    let (json, bin) = parts(FILE);
    let length = json["bufferViews"][0]["byteLength"].as_u64().unwrap() as usize;
    for cut in 0..length {
        let mut short = json.clone();
        short["bufferViews"][0]["byteLength"] = json!(cut);
        let error = import(&glb(&short, &bin), Format::Glb).expect_err("a stream cut short").to_string();
        assert!(error.contains("KHR_draco_mesh_compression"), "{cut}: {error}");
    }
    for at in 0..length {
        let mut damaged = bin.clone();
        damaged[at] ^= 0x55;
        let _ = import(&glb(&json, &damaged), Format::Glb);
    }
    let missing = changed(|json| json["meshes"][0]["primitives"][0]["extensions"]["KHR_draco_mesh_compression"]["attributes"]["NORMAL"] = json!(9));
    let error = import(&missing, Format::Glb).unwrap_err().to_string();
    assert!(error.contains("has no NORMAL"), "{error}");
}
