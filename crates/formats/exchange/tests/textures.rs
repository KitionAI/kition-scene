//! Texture coordinates and images through glTF and OBJ.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Image, Mesh, ObjectData, Primitive, Scene};
use serde_json::Value;

/// Each corner's coordinate, keyed by its face's position set and its own position.
type Corners = BTreeMap<(Vec<[i64; 3]>, [i64; 3]), [i64; 2]>;

/// A 4 × 2 PNG.
fn png_bytes() -> Vec<u8> {
    let pixels: [[u8; 4]; 8] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
        [0, 0, 0, 255],
        [128, 128, 128, 255],
        [255, 255, 0, 255],
        [0, 255, 255, 255],
    ];
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&pixels.concat()).unwrap();
    out
}

fn textured_cube() -> Scene {
    let mut scene = Scene::empty();
    let cube = scene.add_object("Cube", ObjectData::Mesh(Primitive::Cube { size: 2.0 }.build().unwrap()));
    let material = scene.add_material("Painted");
    let hash = scene.add_image(Image::new("paint.png", png_bytes()).unwrap());
    scene.material_mut(material).unwrap().base_color_texture = Some(hash);
    scene.object_mut(cube).unwrap().material = Some(material);
    scene
}

/// Each corner's coordinate by (rounded position, face's rounded position set).
fn corners(mesh: &Mesh, offset: Vec3) -> Corners {
    let key = |point: Vec3| [point.x, point.y, point.z].map(|value| ((value - 0.0) * 1000.0).round() as i64);
    let mut out = BTreeMap::new();
    for (face, vertices) in mesh.faces.iter().enumerate() {
        let mut outline: Vec<[i64; 3]> = vertices.iter().map(|vertex| key(mesh.positions[*vertex as usize] + offset)).collect();
        outline.sort_unstable();
        for (corner, vertex) in vertices.iter().enumerate() {
            let uv = mesh.corner_uv(face, corner);
            out.insert((outline.clone(), key(mesh.positions[*vertex as usize] + offset)), [uv.x, uv.y].map(|value| (value * 1000.0).round() as i64));
        }
    }
    out
}

fn first_mesh(scene: &Scene) -> &Mesh {
    scene.objects.iter().find_map(|object| object.mesh()).unwrap()
}

#[test]
fn coordinates_and_images_round_trip() {
    let scene = textured_cube();
    let original = corners(first_mesh(&scene), Vec3::ZERO);
    for format in [Format::Glb, Format::Gltf, Format::Obj] {
        let bytes = export(&scene, format, None).unwrap();
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        let mesh = first_mesh(&back);
        mesh.validate().unwrap();
        assert_eq!(corners(mesh, Vec3::ZERO), original, "{format:?}: coordinates");
        if format != Format::Obj {
            let material = back.materials.first().unwrap();
            let image = back.image(material.base_color_texture.as_deref().unwrap()).unwrap();
            assert_eq!(*image.bytes, png_bytes(), "{format:?}: the image");
        }
    }
}

#[test]
fn hostile_textures_are_refused_or_skipped() {
    let scene = textured_cube();
    let gltf = String::from_utf8(export(&scene, Format::Gltf, None).unwrap()).unwrap();
    let mut json: Value = serde_json::from_str(&gltf).unwrap();
    // An image in a separate file is refused, naming it.
    json["images"][0] = serde_json::json!({ "uri": "paint.png" });
    let error = import(json.to_string().as_bytes(), Format::Gltf).unwrap_err();
    assert!(error.to_string().contains("paint.png"), "{error}");
    // An image that is not PNG or JPEG is left out.
    json["images"][0] = serde_json::json!({ "uri": "data:image/gif;base64,R0lGODlhAQABAAAAACw=" });
    let imported = import(json.to_string().as_bytes(), Format::Gltf).unwrap();
    assert!(imported.images.is_empty() && imported.materials[0].base_color_texture.is_none());
    // A texture naming an image that is not there is refused.
    json["textures"][0]["source"] = serde_json::json!(7);
    assert!(import(json.to_string().as_bytes(), Format::Gltf).is_err());
    // Coordinates that cannot be read are refused.
    let mut broken: Value = serde_json::from_str(&gltf).unwrap();
    let texcoord = broken["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize;
    broken["accessors"][texcoord]["count"] = serde_json::json!(100_000);
    assert!(import(broken.to_string().as_bytes(), Format::Gltf).is_err());
}
