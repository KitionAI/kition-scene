//! An export of named objects holds those objects: an ancestor that is only there to keep their
//! place goes out as a transform, whether it was not asked for or is hidden.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{ObjectData, Primitive, Scene};

/// What the text, the binary and the packaged file bring back.
fn back(scene: &Scene, only: Option<&[u32]>) -> [Scene; 3] {
    [kition_scene_usd::write, kition_scene_usd::write_binary, kition_scene_usd::write_package].map(|write| {
        let mut back = Scene::empty();
        kition_scene_exchange::place(&mut back, kition_scene_usd::read(&write(scene, only).unwrap()).unwrap()).unwrap();
        back
    })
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
    let world = |scene: &Scene| scene.world_matrix(scene.object_named("Child").unwrap().id).unwrap();
    for read in back(&scene, Some(&[child])) {
        assert_eq!(meshes(&read), ["Child"]);
        for name in ["Grandparent", "Parent"] {
            assert!(matches!(read.object_named(name).unwrap().data, ObjectData::Empty { .. }), "{name}");
        }
        assert!(world(&read).abs_diff_eq(world(&scene), 1e-5));
    }
}

#[test]
fn hidden_parents_go_out_as_nodes() {
    let (mut scene, _) = family();
    let parent = scene.object_named("Parent").unwrap().id;
    scene.object_mut(parent).unwrap().hidden = true;
    for read in back(&scene, None) {
        assert_eq!(meshes(&read), ["Grandparent", "Child"]);
    }
}
