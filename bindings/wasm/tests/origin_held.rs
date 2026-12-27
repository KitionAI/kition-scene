//! Origin to Geometry and Apply Transform work out where a mesh stands from the object's own fields.
//! One that stands elsewhere (its constraints or a physics bake put it there) would jump: refused,
//! with nothing changed and with what to do first.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::Vec3;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params.clone()).unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

/// The starter scene with the cube's mesh two metres beside its origin, and an empty called Goal.
fn off_centre_cube() -> SceneDocument {
    let mut doc = SceneDocument::create("Untitled cube.kscene", 1280, 720).unwrap().reopen("t.kscene").unwrap();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [2, 0, 6] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "location": true }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [0, 0, 0] }));
    doc
}

fn corners(doc: &SceneDocument, frame: Option<f32>) -> Vec<Vec3> {
    let scene = frame.map_or_else(|| doc.scene().clone(), |frame| doc.scene().at_frame(frame));
    let cube = scene.object_named("Cube").unwrap();
    let world = scene.world_matrix(cube.id).unwrap();
    cube.mesh().unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect()
}

fn assert_same(before: &[Vec3], after: &[Vec3], what: &str) {
    assert!(before.len() == after.len() && before.iter().zip(after).all(|(a, b)| a.abs_diff_eq(*b, 1e-3)), "{what}: {before:?} became {after:?}");
}

fn refused(doc: &mut SceneDocument, command: &str, params: Value) -> String {
    let before = doc.save_file(None).unwrap();
    let error = doc.execute(command, params.clone()).expect_err(&format!("{command} {params} ran")).to_string();
    assert_eq!(doc.save_file(None).unwrap(), before, "a refusal changes nothing");
    error
}

#[test]
fn an_origin_its_constraints_hold_stays() {
    for (command, params) in [
        ("object.originToGeometry", json!({ "objects": "Cube" })),
        ("object.applyTransform", json!({ "objects": "Cube", "location": true })),
    ] {
        let mut doc = off_centre_cube();
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [1, 0, 0] }));
        run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Goal" }));
        let before = corners(&doc, None);
        let error = refused(&mut doc, command, params.clone());
        assert!(error.starts_with("not-allowed: Cube's constraints decide where it stands"), "{error}");
        // What the refusal says to do works, and the cube stays where it stands.
        run(&mut doc, "constraint.apply", json!({ "object": "Cube", "index": 0 }));
        run(&mut doc, command, params);
        assert_same(&before, &corners(&doc, None), command);
    }
}

/// A constraint that does nothing now and moves the cube at the last frame counts, one that lets the
/// move be does not.
#[test]
fn only_a_constraint_that_would_move_it_counts() {
    let mut doc = off_centre_cube();
    run(&mut doc, "object.transform", json!({ "objects": "Goal", "rotation": [0, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Goal", "properties": ["rotation"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Goal", "rotation": [0, 0, 90] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Goal", "properties": ["rotation"], "frame": 250 }));
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyRotation", "target": "Goal" }));
    let error = refused(&mut doc, "object.originToGeometry", json!({ "objects": "Cube" }));
    assert!(error.contains("constraints decide where it stands"), "{error}");
    run(&mut doc, "constraint.remove", json!({ "object": "Cube", "index": 0 }));
    // Its scale stays within the limit whatever its origin.
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "limitScale" }));
    let before = corners(&doc, None);
    run(&mut doc, "object.originToGeometry", json!({ "objects": "Cube" }));
    assert_same(&before, &corners(&doc, None), "a limit that is not reached");
    assert_eq!(doc.scene().object_named("Cube").unwrap().location, Vec3::new(2.0, 0.0, 6.0));
}

#[test]
fn an_origin_a_bake_holds_stays() {
    let mut doc = off_centre_cube();
    run(&mut doc, "physics.world.set", json!({ "frameStart": 1, "frameEnd": 24 }));
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": "Cube", "kind": "active" }));
    run(&mut doc, "physics.bake", json!({}));
    run(&mut doc, "frame.set", json!({ "frame": 20 }));
    let fallen = corners(&doc, None);
    assert!(fallen[0].z < corners(&doc, Some(1.0))[0].z - 1.0, "the cube falls");
    let error = refused(&mut doc, "object.originToGeometry", json!({ "objects": "Cube" }));
    assert!(error.starts_with("not-allowed: Cube stands where its physics bake puts it"), "{error}");
    assert_same(&fallen, &corners(&doc, None), "the bake is still shown");
    // Freed, the cube stands at its own place, and the origin moves without it.
    run(&mut doc, "physics.free", json!({}));
    let before = corners(&doc, None);
    run(&mut doc, "object.originToGeometry", json!({ "objects": "Cube" }));
    assert_same(&before, &corners(&doc, None), "the freed cube");
}
