//! Parenting an existing object to a newer one puts the child first in the scene.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Property, Scene};

fn cube() -> ObjectData {
    ObjectData::mesh(Primitive::Cube { size: 2.0 }.build().unwrap())
}

fn round_trip(scene: &Scene, only: Option<&[Id]>) -> Scene {
    scene.validate().unwrap();
    let mut back = Scene::empty();
    let bytes = kition_scene_fbx::write(scene, only).unwrap();
    kition_scene_exchange::place(&mut back, kition_scene_fbx::read(&bytes).unwrap()).unwrap();
    back.validate().unwrap();
    back
}

fn same_placement(scene: &Scene, back: &Scene, name: &str) {
    let world = |s: &Scene| s.world_matrix(s.object_named(name).unwrap().id).unwrap();
    for frame in 1..=11 {
        let want = world(&scene.at_frame(frame as f32));
        let got = world(&back.at_frame(frame as f32));
        assert!(got.abs_diff_eq(want, 1e-3), "{name} at {frame}: {got} instead of {want}");
    }
}

#[test]
fn a_later_parent_carries_both_its_older_and_its_newer_child() {
    let mut scene = Scene::empty();
    let first = scene.add_object("First", cube());
    let parent = scene.add_object("Holder", cube());
    let last = scene.add_object("Last", cube());
    scene.object_mut(parent).unwrap().location.x = 3.0;
    for child in [first, last] {
        scene.set_parent(child, Some(parent)).unwrap();
    }
    scene.object_mut(parent).unwrap().rotation.z = 30.0;
    scene.object_mut(parent).unwrap().scale = Vec3::new(-1.0, 2.0, 1.0);
    let back = round_trip(&scene, None);
    for name in ["First", "Last"] {
        let object = back.object_named(name).unwrap();
        assert_eq!(object.parent, Some(back.object_named("Holder").unwrap().id), "{name}");
        same_placement(&scene, &back, name);
    }
}

#[test]
fn an_unkeyed_child_moves_with_its_ancestors_even_when_only_the_child_is_requested() {
    let mut scene = Scene::empty();
    let child = scene.add_object("Child", cube());
    let parent = scene.add_object("Parent", cube());
    let root = scene.add_object("Root", cube());
    scene.set_parent(child, Some(parent)).unwrap();
    scene.set_parent(parent, Some(root)).unwrap();
    scene.object_mut(child).unwrap().location.y = 2.0;
    scene.object_mut(parent).unwrap().hidden = true;
    scene.object_mut(parent).unwrap().location.x = 4.0;
    scene.insert_key(root, Property::Rotation, 1.0).unwrap();
    scene.object_mut(root).unwrap().rotation.z = 90.0;
    scene.insert_key(root, Property::Rotation, 11.0).unwrap();
    scene.go_to_frame(1.0);
    let back = round_trip(&scene, Some(&[child]));
    same_placement(&scene, &back, "Child");
    for (name, parent) in [("Child", "Parent"), ("Parent", "Root")] {
        let ancestor = back.object_named(parent).unwrap();
        assert!(ancestor.mesh().is_none());
        assert_eq!(back.object_named(name).unwrap().parent, Some(ancestor.id));
    }
}

#[test]
fn keyed_children_use_the_same_parent_frame_as_the_still_pose() {
    for data in [cube(), ObjectData::Camera(Camera::default()), ObjectData::Light(Light::new(LightKind::Spot))] {
        let mut scene = Scene::empty();
        let child = scene.add_object("Child", cube());
        let parent = scene.add_object("Parent", data);
        scene.set_parent(child, Some(parent)).unwrap();
        scene.object_mut(parent).unwrap().rotation = Vec3::new(15.0, 0.0, 30.0);
        for (id, a, b) in [(child, 1.0, 3.0), (parent, 4.0, 9.0)] {
            scene.object_mut(id).unwrap().location.x = a;
            scene.insert_key(id, Property::Location, 1.0).unwrap();
            scene.object_mut(id).unwrap().location.x = b;
            scene.insert_key(id, Property::Location, 11.0).unwrap();
        }
        scene.go_to_frame(6.0);
        for only in [None, Some([child].as_slice())] {
            let back = round_trip(&scene, only);
            same_placement(&scene, &back, "Parent");
            same_placement(&scene, &back, "Child");
        }
    }
}
