//! Duplicate with an offset puts every copy that far from its original and it stays there: at
//! every frame, whatever writes the location (keys, modifiers, strips, a tweaked strip, drivers)
//! and whatever ties the object to another copied one (a parent, Child Of, Copy Location).
//!
//! Case `regressions/issue-duplicate-offset-once`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::{Mat4, Vec3};
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn new_doc() -> SceneDocument {
    SceneDocument::create("Copies.kscene", 320, 180).unwrap()
}

fn id_of(doc: &SceneDocument, name: &str) -> u32 {
    doc.scene().object_named(name).unwrap_or_else(|| panic!("no {name}")).id
}

fn world(doc: &SceneDocument, name: &str, frame: f32) -> Mat4 {
    let scene = doc.scene().at_frame(frame);
    scene.world_matrix(scene.object_named(name).unwrap_or_else(|| panic!("no {name}")).id).unwrap()
}

fn place(doc: &SceneDocument, name: &str, frame: f32) -> Vec3 {
    world(doc, name, frame).w_axis.truncate()
}

/// Every copy stands `offset` from its original at every one of `frames`, turned and scaled alike.
#[track_caller]
fn stand_off(doc: &SceneDocument, names: &[&str], offset: [f32; 3], frames: &[f32]) {
    for frame in frames {
        for name in names {
            let wanted = Mat4::from_translation(Vec3::from_array(offset)) * world(doc, name, *frame);
            let copy = world(doc, &format!("{name}.001"), *frame);
            assert!(copy.abs_diff_eq(wanted, 1e-3), "{name}.001 at frame {frame}: {copy} is not {wanted}");
        }
    }
}

/// Duplicates, then takes the step back and again and reads the scene from its file.
fn duplicated(mut doc: SceneDocument, names: &[&str], offset: [f32; 3]) -> SceneDocument {
    run(&mut doc, "edit.duplicate", json!({ "objects": names, "offset": offset }));
    run(&mut doc, "edit.undo", json!({}));
    assert!(doc.scene().object_named(&format!("{}.001", names[0])).is_none());
    run(&mut doc, "edit.redo", json!({}));
    doc.reopen("Copies.kscene").unwrap()
}

/// Linear location keys, `(frame, location)`.
fn keyed(doc: &mut SceneDocument, name: &str, keys: &[(i32, [f32; 3])]) {
    for (frame, location) in keys {
        run(doc, "frame.set", json!({ "frame": frame }));
        run(doc, "object.transform", json!({ "objects": name, "location": location }));
        run(doc, "animation.insertKey", json!({ "objects": name, "properties": ["location"] }));
    }
    run(doc, "animation.setInterpolation", json!({ "objects": name, "interpolation": "linear" }));
}

#[test]
fn a_child_of_a_copied_target_moves_once() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [2, 0, 0] }));
    run(&mut doc, "object.transform", json!({ "objects": "Goal", "rotation": [0, 0, 30], "scale": [2, 1, 1] }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [1, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "childOf", "target": "Goal" }));
    run(&mut doc, "object.translate", json!({ "objects": "Goal", "offset": [0, 0, 2] }));
    let mut doc = duplicated(doc, &["Cube", "Goal"], [3.0, 0.0, 0.0]);
    let (cube, copy) = (place(&doc, "Cube", 1.0), place(&doc, "Cube.001", 1.0));
    assert!((copy.x - cube.x - 3.0).abs() < 1e-4, "the owner moved with itself and with its target: {copy} from {cube}");
    stand_off(&doc, &["Cube", "Goal"], [3.0, 0.0, 0.0], &[1.0]);
    // It is the copied target's child: both targets turned alike, the copy stays as far off.
    run(&mut doc, "object.transform", json!({ "objects": ["Goal", "Goal.001"], "rotation": [20, 0, 90] }));
    stand_off(&doc, &["Cube", "Goal"], [3.0, 0.0, 0.0], &[1.0]);
    run(&mut doc, "object.translate", json!({ "objects": "Goal.001", "offset": [0, 1, 0] }));
    stand_off(&doc, &["Cube", "Goal"], [3.0, 1.0, 0.0], &[1.0]);
}

#[test]
fn a_copied_location_target_moves_its_owner_once() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [2, 0, 0] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Root", "location": [0, 1, 0] }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [1, 0, 0] }));
    // One hangs on the next: the cube on the goal, the goal on the root.
    for (owner, target) in [("Cube", "Goal"), ("Goal", "Root")] {
        run(&mut doc, "constraint.add", json!({ "object": owner, "kind": "copyLocation", "target": target, "offset": true }));
    }
    let doc = duplicated(doc, &["Cube", "Goal", "Root"], [0.0, 3.0, 0.0]);
    let moved = place(&doc, "Cube.001", 1.0) - place(&doc, "Cube", 1.0);
    assert!(moved.abs_diff_eq(Vec3::new(0.0, 3.0, 0.0), 1e-4), "Copy Location added its target's move: {moved}");
    stand_off(&doc, &["Cube", "Goal", "Root"], [0.0, 3.0, 0.0], &[1.0]);
}

#[test]
fn a_keyed_family_keeps_the_offset_at_every_frame() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Pivot" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Still", "location": [0, 0, 1] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Tip", "location": [0, 0, 2] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Still", "Tip"], "parent": "Pivot" }));
    keyed(&mut doc, "Tip", &[(1, [0.0, 0.0, 2.0]), (21, [0.0, 0.0, 6.0])]);
    run(&mut doc, "object.transform", json!({ "objects": "Pivot", "rotation": [0, 0, 90], "scale": [2, 2, 2] }));
    keyed(&mut doc, "Pivot", &[(1, [0.0, 0.0, 0.0]), (21, [4.0, 0.0, 0.0])]);
    for names in [["Pivot", "Still", "Tip"], ["Tip", "Still", "Pivot"]] {
        let doc = duplicated(doc.reopen("Copies.kscene").unwrap(), &names, [0.0, 3.0, 0.0]);
        stand_off(&doc, &names, [0.0, 3.0, 0.0], &[1.0, 8.5, 21.0, 40.0]);
        // The children's own places did not take the move.
        assert_eq!(doc.scene().object_named("Still.001").unwrap().location, doc.scene().object_named("Still").unwrap().location);
    }
}

#[test]
fn keys_under_a_turned_and_scaled_parent_outside_the_copies_take_the_move_in_its_axes() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Pivot" }));
    run(&mut doc, "object.parent", json!({ "objects": "Cube", "parent": "Pivot" }));
    run(&mut doc, "object.transform", json!({ "objects": "Pivot", "rotation": [0, 0, 90], "scale": [2, 4, 1] }));
    keyed(&mut doc, "Cube", &[(1, [0.0, 0.0, 0.0]), (11, [1.0, 0.0, 0.0])]);
    let doc = duplicated(doc, &["Cube"], [3.0, 0.0, 0.0]);
    assert_eq!(doc.scene().object_named("Cube.001").unwrap().parent, Some(id_of(&doc, "Pivot")));
    stand_off(&doc, &["Cube"], [3.0, 0.0, 0.0], &[1.0, 6.0, 11.0]);
}

#[test]
fn a_modifier_in_the_curves_place_does_not_swallow_the_offset() {
    for modifier in [
        json!({ "kind": "generator", "coefficients": [7.0], "additive": false }),
        json!({ "kind": "limits", "maxY": 1.5 }),
        json!({ "kind": "cycles", "after": "repeatOffset" }),
        json!({ "kind": "generator", "coefficients": [5.0], "additive": false, "influence": 0.5 }),
    ] {
        let mut doc = new_doc();
        keyed(&mut doc, "Cube", &[(1, [1.0, 0.0, 0.0]), (11, [2.0, 0.0, 0.0])]);
        let mut params = modifier.clone();
        params["id"] = json!(id_of(&doc, "Cube"));
        params["property"] = json!("location");
        params["index"] = json!(0);
        run(&mut doc, "graph.addModifier", params);
        let doc = duplicated(doc, &["Cube"], [3.0, 0.0, 0.0]);
        let moved = place(&doc, "Cube.001", 6.0).x - place(&doc, "Cube", 6.0).x;
        assert!((moved - 3.0).abs() < 1e-4, "{modifier}: the copy moved by {moved}");
        stand_off(&doc, &["Cube"], [3.0, 0.0, 0.0], &[1.0, 6.0, 11.0, 16.0]);
    }
}

/// A cube rising from z 0 to 2 over frames 1 to 11 in the action Rise, one strip.
fn rising() -> SceneDocument {
    let mut doc = new_doc();
    keyed(&mut doc, "Cube", &[(1, [0.0, 0.0, 0.0]), (11, [0.0, 0.0, 2.0])]);
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Rise" }));
    doc
}

#[test]
fn a_strip_plays_where_the_copy_stands() {
    let doc = duplicated(rising(), &["Cube"], [0.0, 0.0, 3.0]);
    stand_off(&doc, &["Cube"], [0.0, 0.0, 3.0], &[1.0, 6.0, 11.0, 30.0]);
    // Both play the one action, which the move did not touch.
    let rise = doc.scene().animation.action("Rise").unwrap();
    assert_eq!(rise.channels.iter().flat_map(|channel| &channel.keys).map(|key| key.value).fold(0.0, f32::max), 2.0);
}

#[test]
fn keys_that_count_half_over_a_strip_move_whole() {
    let mut doc = rising();
    keyed(&mut doc, "Cube", &[(1, [2.0, 0.0, 0.0]), (11, [4.0, 0.0, 0.0])]);
    run(&mut doc, "nla.setAction", json!({ "object": "Cube", "influence": 0.5 }));
    let doc = duplicated(doc, &["Cube"], [4.0, 0.0, 3.0]);
    let moved = place(&doc, "Cube.001", 6.0) - place(&doc, "Cube", 6.0);
    assert!((moved.x - 4.0).abs() < 1e-4, "at half influence half the move was lost: {moved}");
    stand_off(&doc, &["Cube"], [4.0, 0.0, 3.0], &[1.0, 6.0, 11.0, 30.0]);
}

#[test]
fn a_copy_made_while_its_strip_is_tweaked_carries_the_keys_put_aside() {
    let mut doc = rising();
    keyed(&mut doc, "Cube", &[(1, [2.0, 0.0, 0.0]), (11, [4.0, 0.0, 0.0])]);
    let rise = doc.scene().animation.action("Rise").unwrap().clone();
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    let mut doc = duplicated(doc, &["Cube"], [0.0, 3.0, 0.0]);
    assert_eq!(doc.scene().animation.action("Rise").unwrap(), &rise, "the shared action took the copy's move");
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    assert_eq!(doc.scene().animation.action("Rise").unwrap(), &rise);
    let doc = doc.reopen("Copies.kscene").unwrap();
    let moved = place(&doc, "Cube.001", 6.0) - place(&doc, "Cube", 6.0);
    assert!((moved.y - 3.0).abs() < 1e-4, "the keys put aside did not take the move: {moved}");
    stand_off(&doc, &["Cube"], [0.0, 3.0, 0.0], &[1.0, 6.0, 11.0]);
}

#[test]
fn a_driven_location_keeps_the_offset() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Handle", "location": [1, 0, 0] }));
    run(
        &mut doc,
        "driver.add",
        json!({ "object": "Cube", "property": "location", "index": 0, "expression": "h * 2 + frame",
            "variables": [{ "name": "h", "kind": "transform", "target": { "object": "Handle" }, "channel": "location", "axis": 0 }] }),
    );
    for names in [&["Cube"][..], &["Cube", "Handle"][..]] {
        let doc = duplicated(doc.reopen("Copies.kscene").unwrap(), names, [3.0, 0.0, 0.0]);
        let moved = place(&doc, "Cube.001", 5.0).x - place(&doc, "Cube", 5.0).x;
        assert!((moved - 3.0).abs() < 1e-4, "{names:?}: the driver put the copy {moved} away");
        stand_off(&doc, names, [3.0, 0.0, 0.0], &[1.0, 5.0, 20.0]);
    }
}

#[test]
fn an_object_named_twice_is_refused() {
    let mut doc = new_doc();
    let before = doc.scene().objects.len();
    let cube = id_of(&doc, "Cube");
    for objects in [json!(["Cube", "Cube"]), json!([cube, "Light", "Cube"])] {
        let error = doc.execute("edit.duplicate", json!({ "objects": objects })).unwrap_err();
        assert!(error.contains("names Cube twice"), "{error}");
        assert_eq!(doc.scene().objects.len(), before);
    }
}

#[test]
fn a_copy_with_no_offset_adds_nothing() {
    let doc = duplicated(rising(), &["Cube"], [0.0, 0.0, 0.0]);
    let copy = doc.scene().object_named("Cube.001").unwrap();
    assert_eq!(copy.nla.tracks.len(), 1);
    assert_eq!(doc.scene().animation.actions.len(), 1);
    stand_off(&doc, &["Cube"], [0.0, 0.0, 0.0], &[1.0, 6.0, 11.0]);
}
