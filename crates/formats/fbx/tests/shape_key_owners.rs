//! FBX blend shape animation belongs to the mesh as well as the shape key name.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Id, Mesh, ObjectData, Property, Scene, ShapeKey};

fn face(scene: &mut Scene, name: &str, value: f32) -> Id {
    let mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        faces: vec![vec![0, 1, 2]],
        shape_keys: vec![ShapeKey { name: "Smile".into(), offsets: vec![Vec3::ZERO, Vec3::Z, Vec3::ZERO], value }],
        ..Mesh::default()
    };
    scene.add_object(name, ObjectData::mesh(mesh))
}

fn animate(scene: &mut Scene, id: Id, end: f32) {
    scene.insert_key_at(id, Property::ShapeKey, "Smile", 1.0).unwrap();
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = end;
    scene.insert_key_at(id, Property::ShapeKey, "Smile", 11.0).unwrap();
}

fn round_trip(scene: &mut Scene, only: Option<&[Id]>) -> Scene {
    scene.go_to_frame(1.0);
    scene.validate().unwrap();
    let bytes = kition_scene_fbx::write(scene, only).unwrap();
    let mut back = Scene::empty();
    kition_scene_exchange::place(&mut back, kition_scene_fbx::read(&bytes).unwrap()).unwrap();
    back.validate().unwrap();
    back
}

fn smile(scene: &Scene, name: &str) -> f32 {
    scene.object_named(name).unwrap().mesh().unwrap().shape_keys[0].value
}

#[test]
fn same_named_shapes_keep_independent_curves() {
    let mut scene = Scene::empty();
    let left = face(&mut scene, "Left", 0.0);
    let right = face(&mut scene, "Right", 1.0);
    animate(&mut scene, left, 1.0);
    animate(&mut scene, right, 0.0);

    let back = round_trip(&mut scene, None);
    let curves = back.animation.channels.iter().filter(|channel| channel.property == Property::ShapeKey && channel.path == "Smile");
    assert_eq!(curves.count(), 2, "the FBX round trip merged two Smile curves");
    for frame in 1..=11 {
        let (before, after) = (scene.at_frame(frame as f32), back.at_frame(frame as f32));
        for name in ["Left", "Right"] {
            assert!((smile(&after, name) - smile(&before, name)).abs() < 1e-5, "{name} at frame {frame}");
        }
    }
}

#[test]
fn same_named_shapes_leave_the_unkeyed_mesh_still() {
    let mut scene = Scene::empty();
    let still = face(&mut scene, "Still", 0.25);
    let moving = face(&mut scene, "Moving", 0.0);
    animate(&mut scene, moving, 1.0);
    let back = round_trip(&mut scene, Some(&[still, moving]));
    let id = back.object_named("Still").unwrap().id;
    assert!(back.channel_at(id, Property::ShapeKey, 0, "Smile").is_none(), "FBX gave the static mesh a Smile curve");
    let last = back.at_frame(11.0);
    assert_eq!(smile(&last, "Still"), 0.25);
    assert_eq!(smile(&last, "Moving"), 1.0);
}
