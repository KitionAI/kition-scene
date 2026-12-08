//! Object animation through glTF: our own round trip, compared frame by frame in world space.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::fmodifier::{FModifier, FModifierKind};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::nla::BlendType;
use kition_scene_model::{Property, Scene};
use serde_json::Value;

/// The starter scene with the cube moving and turning over frames 1 to 21, and the camera
/// dollying in.
fn animated() -> Scene {
    let mut scene = Scene::starter();
    let cube = scene.object_named("Cube").unwrap().id;
    let camera = scene.object_named("Camera").unwrap().id;
    for property in [Property::Location, Property::Rotation] {
        scene.insert_key(cube, property, 1.0).unwrap();
    }
    scene.insert_key(camera, Property::Location, 1.0).unwrap();
    {
        let object = scene.object_mut(cube).unwrap();
        object.location = Vec3::new(4.0, 2.0, 1.0);
        object.rotation = Vec3::new(0.0, 0.0, 85.94367);
    }
    scene.object_mut(camera).unwrap().location *= 0.6;
    for property in [Property::Location, Property::Rotation] {
        scene.insert_key(cube, property, 21.0).unwrap();
    }
    scene.insert_key(camera, Property::Location, 21.0).unwrap();
    scene.go_to_frame(1.0);
    scene
}

fn world(scene: &Scene, name: &str, frame: f32) -> Mat4 {
    let at = scene.at_frame(frame);
    at.world_matrix(at.object_named(name).unwrap().id).unwrap()
}

#[test]
fn animation_round_trips_through_gltf() {
    let scene = animated();
    let bytes = export(&scene, Format::Glb, None).unwrap();
    let imported = import(&bytes, Format::Glb).unwrap();
    assert!(!imported.animation.is_empty());
    let mut back = Scene::empty();
    place(&mut back, imported).unwrap();
    back.validate().unwrap();
    for name in ["Cube", "Camera"] {
        for frame in [1.0, 5.0, 11.0, 17.0, 21.0, 30.0] {
            let (a, b) = (world(&scene, name, frame), world(&back, name, frame));
            assert!(a.abs_diff_eq(b, 1e-3), "{name} at frame {frame}:\n{a}\n{b}");
        }
    }
    // The light does not move, so it has no keys.
    let light = back.object_named("Light").unwrap().id;
    assert!(back.animation.channels.iter().all(|channel| channel.target != light));
    // Keys land on every frame of the moving range.
    let cube = back.object_named("Cube").unwrap().id;
    let channel = back.channel(cube, Property::Location, 0).unwrap();
    assert_eq!(channel.keys.len(), 21);
    assert_eq!(channel.keys.first().unwrap().frame, 1.0);
}

#[test]
fn hostile_animation_data_is_refused() {
    let scene = animated();
    let bytes = export(&scene, Format::Gltf, None).unwrap();
    let mut json: Value = serde_json::from_slice(&bytes).unwrap();
    let pristine = json.clone();
    json["animations"][0]["channels"][0]["sampler"] = 99.into();
    assert!(import(&serde_json::to_vec(&json).unwrap(), Format::Gltf).is_err());
    let mut json = pristine.clone();
    let output = json["animations"][0]["samplers"][0]["output"].as_u64().unwrap() as usize;
    json["accessors"][output]["count"] = 1_000_000_000u64.into();
    assert!(import(&serde_json::to_vec(&json).unwrap(), Format::Gltf).is_err());
    let mut json = pristine;
    let input = json["animations"][0]["samplers"][0]["input"].as_u64().unwrap() as usize;
    json["accessors"][input]["type"] = "VEC2".into();
    assert!(import(&serde_json::to_vec(&json).unwrap(), Format::Gltf).is_err());
}

/// The starter scene with layered animation: the cube's keys pushed down into a strip played
/// twice as slow from frame 5, a lift added on a track above at half influence, a turn of its
/// own repeating under a Cycles modifier; the light stepping along under a Stepped modifier.
fn layered() -> Scene {
    let mut scene = Scene::starter();
    let cube = scene.object_named("Cube").unwrap().id;
    let light = scene.object_named("Light").unwrap().id;
    scene.insert_key(cube, Property::Location, 1.0).unwrap();
    scene.object_mut(cube).unwrap().location.x = 4.0;
    scene.insert_key(cube, Property::Location, 11.0).unwrap();
    scene.nla_push_down(cube, Some("Slide")).unwrap();
    scene.object_mut(cube).unwrap().nla.tracks[0].strips[0].scale = 2.0;
    scene.object_mut(cube).unwrap().nla.tracks[0].strips[0].start = 5.0;
    scene.object_mut(cube).unwrap().location.z = 1.0;
    scene.insert_key(cube, Property::Location, 1.0).unwrap();
    scene.nla_push_down(cube, Some("Lift")).unwrap();
    scene.object_mut(cube).unwrap().nla.tracks[1].strips[0].blend = BlendType::Add;
    scene.object_mut(cube).unwrap().nla.tracks[1].strips[0].influence = Some(0.5);
    scene.insert_key(cube, Property::Rotation, 1.0).unwrap();
    scene.object_mut(cube).unwrap().rotation.z = 57.29578;
    scene.insert_key(cube, Property::Rotation, 9.0).unwrap();
    for channel in scene.animation.channels.iter_mut().filter(|channel| channel.target == cube) {
        channel.modifiers.push(FModifier::new(FModifierKind::new("cycles").unwrap()));
    }
    scene.insert_key(light, Property::Location, 1.0).unwrap();
    scene.object_mut(light).unwrap().location.y += 3.0;
    scene.insert_key(light, Property::Location, 25.0).unwrap();
    for channel in scene.animation.channels.iter_mut().filter(|channel| channel.target == light) {
        channel.modifiers.push(FModifier::new(FModifierKind::Stepped { step: 4.0, offset: 0.0, start: None, end: None }));
    }
    scene.animation.timeline.end = 40;
    scene.validate().unwrap();
    scene.go_to_frame(1.0);
    scene
}

/// Every frame of the timeline matches between the layered scene and what a file brought back.
fn same_motion(scene: &Scene, back: &Scene) {
    for name in ["Cube", "Light"] {
        for frame in 1..=40 {
            let (a, b) = (scene.at_frame(frame as f32), back.at_frame(frame as f32));
            let (a, b) = (a.world_matrix(a.object_named(name).unwrap().id).unwrap(), b.world_matrix(b.object_named(name).unwrap().id).unwrap());
            assert!(a.abs_diff_eq(b, 1e-4), "{name} at frame {frame}:\n{a}\n{b}");
        }
    }
}

#[test]
fn nla_and_modifiers_go_out_baked_in_gltf() {
    let scene = layered();
    let imported = import(&export(&scene, Format::Glb, None).unwrap(), Format::Glb).unwrap();
    let mut back = Scene::empty();
    place(&mut back, imported).unwrap();
    back.validate().unwrap();
    same_motion(&scene, &back);
}
