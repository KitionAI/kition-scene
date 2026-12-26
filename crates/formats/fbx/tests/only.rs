//! An export of named objects holds those objects: an ancestor that is only there to keep their
//! place goes out as a node, whether it was not asked for or is hidden.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, ObjectData, Primitive, Property, Scene, ShapeKey};

fn back(scene: &Scene, only: Option<&[u32]>) -> Scene {
    let bytes = kition_scene_fbx::write(scene, only).unwrap();
    let mut back = Scene::empty();
    kition_scene_exchange::place(&mut back, kition_scene_fbx::read(&bytes).unwrap()).unwrap();
    back
}

fn meshes(scene: &Scene) -> Vec<&str> {
    scene.objects.iter().filter(|object| object.mesh().is_some()).map(|object| object.name.as_str()).collect()
}

/// A child under two meshes, moved, turned and scaled on the way down.
fn family() -> (Scene, u32) {
    let mut scene = Scene::empty();
    let cube = || ObjectData::mesh(Primitive::Cube { size: 2.0 }.build().unwrap());
    let grandparent = scene.add_object("Grandparent", cube());
    let parent = scene.add_object("Parent", cube());
    let child = scene.add_object("Child", cube());
    scene.object_mut(grandparent).unwrap().location = Vec3::new(3.0, 0.0, 1.0);
    scene.object_mut(grandparent).unwrap().scale = Vec3::splat(0.5);
    scene.object_mut(parent).unwrap().parent = Some(grandparent);
    scene.object_mut(parent).unwrap().rotation = Vec3::new(0.0, 0.0, 90.0);
    scene.object_mut(child).unwrap().parent = Some(parent);
    scene.object_mut(child).unwrap().location = Vec3::new(0.0, 4.0, 0.0);
    (scene, child)
}

#[test]
fn unselected_parents_go_out_as_nodes() {
    let (scene, child) = family();
    let read = back(&scene, Some(&[child]));
    assert_eq!(meshes(&read), ["Child"]);
    for name in ["Grandparent", "Parent"] {
        assert!(matches!(read.object_named(name).unwrap().data, ObjectData::Empty { .. }), "{name}");
    }
    let world = |scene: &Scene| scene.world_matrix(scene.object_named("Child").unwrap().id).unwrap();
    assert!(world(&read).abs_diff_eq(world(&scene), 1e-5));
}

#[test]
fn hidden_parents_go_out_as_nodes() {
    let (mut scene, _) = family();
    let parent = scene.object_named("Parent").unwrap().id;
    scene.object_mut(parent).unwrap().hidden = true;
    assert_eq!(meshes(&back(&scene, None)), ["Grandparent", "Child"]);
}

/// A camera or a light looks along another axis in the file than in the scene; the node that stands
/// for one, still or moving, does not.
#[test]
fn a_camera_or_light_that_goes_out_as_a_node_keeps_its_own_frame() {
    let light = kition_scene_model::Light::new(kition_scene_model::LightKind::Spot);
    for data in [ObjectData::Camera(kition_scene_model::Camera::default()), ObjectData::Light(light)] {
        for moving in [false, true] {
            let mut scene = Scene::empty();
            let parent = scene.add_object("Parent", data.clone());
            let child = scene.add_object("Child", ObjectData::mesh(Primitive::Cube { size: 2.0 }.build().unwrap()));
            scene.object_mut(parent).unwrap().location = Vec3::new(3.0, 0.0, 1.0);
            scene.object_mut(parent).unwrap().rotation = Vec3::new(20.0, 0.0, 30.0);
            scene.object_mut(child).unwrap().parent = Some(parent);
            scene.object_mut(child).unwrap().location = Vec3::new(0.0, 4.0, 0.0);
            if moving {
                scene.insert_key(parent, Property::Location, 1.0).unwrap();
                scene.insert_key(child, Property::Location, 1.0).unwrap();
                scene.object_mut(parent).unwrap().location.x = 6.0;
                scene.object_mut(child).unwrap().location.y = 5.0;
                scene.insert_key(parent, Property::Location, 11.0).unwrap();
                scene.insert_key(child, Property::Location, 11.0).unwrap();
            }
            for frame in [1.0, 11.0] {
                let (was, read) = (scene.at_frame(frame), back(&scene, Some(&[child])).at_frame(frame));
                assert!(matches!(read.object_named("Parent").unwrap().data, ObjectData::Empty { .. }));
                for name in ["Parent", "Child"] {
                    let local = |scene: &Scene| scene.object_named(name).unwrap().local_matrix();
                    let (was, read) = (local(&was), local(&read));
                    assert!(read.abs_diff_eq(was, 1e-3), "{name} at frame {frame}, moving: {moving}\n{was}\n{read}");
                }
            }
        }
    }
}

#[test]
fn a_parents_shape_key_animation_stays_out_too() {
    let mut scene = Scene::empty();
    let face = |name: &str| {
        ObjectData::mesh(Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            faces: vec![vec![0, 1, 2]],
            shape_keys: vec![ShapeKey { name: name.into(), offsets: vec![Vec3::Z * 0.1; 3], value: 0.0 }],
            ..Mesh::default()
        })
    };
    let parent = scene.add_object("Parent", face("Smile"));
    let child = scene.add_object("Child", face("Smile"));
    scene.object_mut(child).unwrap().parent = Some(parent);
    scene.insert_key_at(parent, Property::ShapeKey, "Smile", 1.0).unwrap();
    scene.object_mut(parent).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
    scene.insert_key_at(parent, Property::ShapeKey, "Smile", 11.0).unwrap();
    scene.go_to_frame(1.0);
    let read = back(&scene, Some(&[child]));
    assert_eq!(meshes(&read), ["Child"]);
    assert!(read.animation.channels.iter().all(|channel| channel.property != Property::ShapeKey), "{:?}", read.animation.channels);
}
