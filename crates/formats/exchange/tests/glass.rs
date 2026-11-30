//! Glass and alpha through glTF (`alphaMode`, `alphaCutoff`, `KHR_materials_transmission`,
//! `KHR_materials_ior`): our round trip.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::{AlphaMode, ObjectData, Primitive, Scene};

/// A glass cube, a half-transparent blended sphere, and a clipped plane.
fn sample() -> Scene {
    let mut scene = Scene::empty();
    for (name, primitive) in [
        ("Glass", Primitive::Cube { size: 2.0 }),
        ("Veil", Primitive::UvSphere { segments: 16, rings: 8, radius: 1.0 }),
        ("Leaf", Primitive::Plane { size: 2.0 }),
    ] {
        let object = scene.add_object(name, ObjectData::Mesh(primitive.build().unwrap()));
        let material = scene.add_material(name);
        let found = scene.material_mut(material).unwrap();
        match name {
            "Glass" => {
                found.transmission = 1.0;
                found.ior = 1.45;
                found.roughness = 0.05;
            }
            "Veil" => {
                found.base_color[3] = 0.4;
                found.alpha_mode = AlphaMode::Blend;
            }
            _ => {
                found.base_color[3] = 0.3;
                found.alpha_mode = AlphaMode::Clip;
                found.alpha_cutoff = 0.25;
            }
        }
        scene.object_mut(object).unwrap().material = Some(material);
    }
    scene
}

fn material<'a>(scene: &'a Scene, name: &str) -> &'a kition_scene_model::Material {
    scene.materials.iter().find(|material| material.name == name).unwrap()
}

#[test]
fn glass_and_alpha_round_trip_through_gltf() {
    for format in [Format::Glb, Format::Gltf] {
        let bytes = export(&sample(), format, None).unwrap();
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        let glass = material(&back, "Glass");
        assert_eq!((glass.transmission, glass.ior, glass.alpha_mode), (1.0, 1.45, AlphaMode::Opaque));
        let veil = material(&back, "Veil");
        assert_eq!(veil.alpha_mode, AlphaMode::Blend);
        assert!((veil.base_color[3] - 0.4).abs() < 1e-6);
        let leaf = material(&back, "Leaf");
        assert_eq!((leaf.alpha_mode, leaf.alpha_cutoff), (AlphaMode::Clip, 0.25));
    }
}

#[test]
fn hostile_values_are_kept_in_range() {
    let gltf = br#"{"asset":{"version":"2.0"},"materials":[{"name":"M","alphaMode":"MASK","alphaCutoff":7,
        "extensions":{"KHR_materials_transmission":{"transmissionFactor":-3},"KHR_materials_ior":{"ior":0}}}],
        "meshes":[],"nodes":[],"scenes":[{"nodes":[]}]}"#;
    let imported = import(gltf, Format::Gltf).unwrap();
    let material = &imported.materials[0];
    assert_eq!((material.alpha_cutoff, material.transmission, material.ior), (1.0, 0.0, 1.5));
}
