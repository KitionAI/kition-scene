//! One FBX file read twice is one scene: what it holds comes in in one order.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, ObjectData, Property, Scene, ShapeKey};

/// What a file holds comes in in the same order every time: its shape key curves and its materials.
#[test]
fn a_file_reads_in_the_same_order_every_time() {
    let mut scene = Scene::empty();
    for at in 0..12 {
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            faces: vec![vec![0, 1, 2]],
            shape_keys: vec![ShapeKey { name: "Smile".into(), offsets: vec![Vec3::Z; 3], value: 0.0 }],
            ..Mesh::default()
        };
        let id = scene.add_object(&format!("Face {at}"), ObjectData::mesh(mesh));
        let material = scene.add_material(&format!("Paint {at}"));
        scene.object_mut(id).unwrap().material = Some(material);
        scene.insert_key_at(id, Property::ShapeKey, "Smile", 1.0).unwrap();
        scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
        scene.insert_key_at(id, Property::ShapeKey, "Smile", 11.0).unwrap();
    }
    scene.go_to_frame(1.0);
    let bytes = kition_scene_fbx::write(&scene, None).unwrap();
    let order = || {
        let read = kition_scene_fbx::read(&bytes).unwrap();
        let played: Vec<String> = read.animation.iter().map(|channel| read.objects[channel.object].name.clone()).collect();
        (played, read.materials.iter().map(|material| material.name.clone()).collect::<Vec<_>>())
    };
    let first = order();
    assert_eq!((first.0.len(), first.1.len()), (12, 12));
    for _ in 0..8 {
        assert_eq!(order(), first);
    }
}
