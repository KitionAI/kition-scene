//! Normal maps through glTF: our round trip.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::{Image, ObjectData, Primitive, Scene};

/// A 2 × 2 PNG tilted towards +U.
fn normal_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&[200, 128, 230].repeat(4)).unwrap();
    out
}

fn bumpy_cube(strength: f32) -> Scene {
    let mut scene = Scene::empty();
    let cube = scene.add_object("Cube", ObjectData::Mesh(Primitive::Cube { size: 2.0 }.build().unwrap()));
    let material = scene.add_material("Bumpy");
    let hash = scene.add_image(Image::new("bumps.png", normal_png()).unwrap());
    let found = scene.material_mut(material).unwrap();
    found.normal_texture = Some(hash);
    found.normal_strength = strength;
    scene.object_mut(cube).unwrap().material = Some(material);
    scene
}

#[test]
fn normal_maps_round_trip_through_gltf() {
    for (format, strength) in [(Format::Glb, 0.7), (Format::Gltf, 1.0)] {
        let scene = bumpy_cube(strength);
        let bytes = export(&scene, format, None).unwrap();
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        let material = &back.materials[0];
        let hash = material.normal_texture.as_deref().expect("the map comes back");
        assert_eq!(back.image(hash).unwrap().bytes.as_slice(), normal_png().as_slice());
        assert!((material.normal_strength - strength).abs() < 1e-6);
        assert!(material.base_color_texture.is_none());
    }
}
