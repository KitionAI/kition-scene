//! A shape key of an object with modifiers goes on playing in the file: the file holds no
//! modifiers, so the mesh goes out as they leave it and the key moves what they made of it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Id, Mesh, Modifier, ModifierKind, ObjectData, Property, Scene, ShapeKey};

/// A flat sheet of four faces whose middle a key lifts, under `modifiers`; the key plays from 0 at
/// frame 1 to 1 at frame 11.
fn sheet(modifiers: Vec<ModifierKind>, lifted: Vec3) -> (Scene, Id) {
    let mut scene = Scene::empty();
    let positions: Vec<Vec3> = (0..9).map(|at| Vec3::new((at % 3) as f32 - 1.0, (at / 3) as f32 - 1.0, 0.0)).collect();
    let mut offsets = vec![Vec3::ZERO; 9];
    offsets[4] = lifted;
    let mesh = Mesh {
        positions,
        faces: [0, 1, 3, 4].iter().map(|at| vec![*at, at + 1, at + 4, at + 3]).collect(),
        shape_keys: vec![ShapeKey { name: "Bulge".into(), offsets, value: 0.0 }],
        ..Mesh::default()
    };
    let id = scene.add_object("Sheet", ObjectData::mesh(mesh));
    scene.object_mut(id).unwrap().modifiers = modifiers.into_iter().map(Modifier::new).collect();
    scene.insert_key_at(id, Property::ShapeKey, "Bulge", 1.0).unwrap();
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
    scene.insert_key_at(id, Property::ShapeKey, "Bulge", 11.0).unwrap();
    scene.go_to_frame(1.0);
    scene.validate().unwrap();
    (scene, id)
}

fn fbx(scene: &Scene) -> Scene {
    placed(kition_scene_fbx::read(&kition_scene_fbx::write(scene, None).unwrap()).unwrap())
}

fn glb(scene: &Scene) -> Scene {
    use kition_scene_exchange::{Format, export, import};
    placed(import(&export(scene, Format::Glb, None).unwrap(), Format::Glb).unwrap())
}

fn placed(imported: kition_scene_exchange::Imported) -> Scene {
    let mut back = Scene::empty();
    kition_scene_exchange::place(&mut back, imported).unwrap();
    back.validate().unwrap();
    back
}

/// The sheet's shown vertices in the world at `frame`, sorted (a file may number them otherwise).
fn shown(scene: &Scene, frame: f32) -> Vec<Vec3> {
    let at = scene.at_frame(frame);
    let object = at.object_named("Sheet").unwrap();
    let world = at.world_matrix(object.id).unwrap();
    let mut points: Vec<Vec3> = object.evaluated_mesh(&at).unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect();
    let place = |point: &Vec3| point.to_array().map(|value| (value * 1e3).round() as i64);
    points.sort_by_key(place);
    points.dedup_by_key(|point| place(point));
    points
}

fn assert_plays_alike(scene: &Scene, back: &Scene, format: &str) {
    for frame in [1.0, 11.0] {
        let (want, got) = (shown(scene, frame), shown(back, frame));
        assert_eq!(want.len(), got.len(), "{format} at frame {frame}");
        for (want, got) in want.iter().zip(&got) {
            assert!(want.abs_diff_eq(*got, 2e-3), "{format} at frame {frame}: {got} is not at {want}");
        }
    }
}

#[test]
fn a_key_plays_on_under_a_modifier() {
    let mirror = ModifierKind::Mirror { axes: [false, true, false], merge: false, merge_threshold: 0.001 };
    for modifiers in [vec![ModifierKind::Subdivision { levels: 2 }], vec![ModifierKind::Subdivision { levels: 1 }, mirror]] {
        let (scene, _) = sheet(modifiers, Vec3::new(0.0, 0.0, 1.5));
        assert_ne!(shown(&scene, 1.0), shown(&scene, 11.0), "the key does something");
        for (format, back) in [("FBX", fbx(&scene)), ("glTF", glb(&scene))] {
            let object = back.object_named("Sheet").unwrap();
            let keys: Vec<&str> = object.mesh().unwrap().shape_keys.iter().map(|key| key.name.as_str()).collect();
            assert_eq!(keys, ["Bulge"], "{format}");
            assert_plays_alike(&scene, &back, format);
        }
    }
}

/// The key opens a weld: one vertex more or less is no offset per vertex, so the mesh goes out as
/// it stands, as it did.
#[test]
fn a_key_that_changes_what_a_modifier_builds_is_left_out() {
    let (mut scene, id) = sheet(vec![ModifierKind::Weld { distance: 0.5 }], Vec3::new(0.9, 0.0, 0.0));
    scene.go_to_frame(11.0);
    let (object, at) = (scene.object(id).unwrap(), &scene);
    assert_eq!(object.evaluated_mesh(at).unwrap().positions.len(), 8);
    assert!(object.evaluated_mesh_with_keys(at).is_none());
    for (format, back) in [("FBX", fbx(at)), ("glTF", glb(at))] {
        let mesh = back.object_named("Sheet").unwrap().mesh().unwrap().clone();
        assert!(mesh.shape_keys.is_empty(), "{format}");
        assert_eq!(mesh.positions.len(), 8, "{format}");
    }
}
