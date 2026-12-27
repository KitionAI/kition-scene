//! Keyframes through commands: keying, scrubbing, interpolation, renders of frames, saving.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn doc() -> SceneDocument {
    SceneDocument::create("Untitled cube.kscene", 1280, 720).unwrap().reopen("t.kscene").unwrap()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn cube_x(doc: &SceneDocument) -> f64 {
    doc.inspect().unwrap()["objects"][0]["location"][0].as_f64().unwrap()
}

#[test]
fn keys_move_the_cube_between_frames() {
    let mut doc = doc();
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "animation.insertKey", json!({}));
    run(&mut doc, "frame.set", json!({ "frame": 21 }));
    run(&mut doc, "object.transform", json!({ "location": [4, 0, 0] }));
    let keyed = run(&mut doc, "animation.insertKey", json!({ "properties": ["location"] }));
    assert_eq!(keyed["keys"], 3);
    let inspected = doc.inspect().unwrap();
    assert_eq!(inspected["animation"]["selectedKeyFrames"], json!([1.0, 21.0]));
    assert_eq!(inspected["objects"][0]["animated"], json!(["location", "rotation", "scale"]));
    // Halfway the eased curve is at the middle.
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    assert!((cube_x(&doc) - 2.0).abs() < 1e-3);
    // Frame changes are not undo steps and leave the file clean.
    assert_eq!(doc.inspect().unwrap()["undo"], "Insert Keyframe");
    run(&mut doc, "animation.setInterpolation", json!({ "interpolation": "constant", "frame": 1 }));
    run(&mut doc, "frame.set", json!({ "frame": 15 }));
    assert_eq!(cube_x(&doc), 0.0);
    // An edit without a key lasts until the frame changes.
    run(&mut doc, "object.transform", json!({ "location": [9, 0, 0] }));
    assert_eq!(cube_x(&doc), 9.0);
    run(&mut doc, "frame.next", json!({}));
    assert_eq!(cube_x(&doc), 0.0);
    run(&mut doc, "animation.nextKey", json!({}));
    assert_eq!(doc.inspect().unwrap()["animation"]["frame"], 21);
    run(&mut doc, "animation.previousKey", json!({}));
    assert_eq!(doc.inspect().unwrap()["animation"]["frame"], 1);
    assert!(doc.execute("animation.previousKey", json!({})).is_err());
}

#[test]
fn key_navigation_moves_past_subframes_that_round_to_the_playhead() {
    let mut doc = doc();
    for frame in [1.25, 4.5, 5.25, 9.75] {
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    let mut doc = doc.reopen("subframes.kscene").unwrap();
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    // Both middle keys take the playhead to frame 5. Visit it once in each direction.
    assert_eq!(run(&mut doc, "animation.nextKey", json!({}))["frame"], 5, "next key stalled on a fractional frame");
    assert_eq!(run(&mut doc, "animation.nextKey", json!({}))["frame"], 10);
    assert!(doc.execute("animation.nextKey", json!({})).is_err());
    assert_eq!(run(&mut doc, "animation.previousKey", json!({}))["frame"], 5);
    assert_eq!(run(&mut doc, "animation.previousKey", json!({}))["frame"], 1);
    assert!(doc.execute("animation.previousKey", json!({})).is_err());
    let animation = doc.inspect().unwrap()["animation"].clone();
    assert_eq!(animation["frame"], 1);
    assert_eq!(animation["keyFrames"], json!([1.25, 4.5, 5.25, 9.75]));
}

#[test]
fn animation_saves_and_reopens_at_its_frame() {
    let mut doc = doc();
    run(&mut doc, "animation.insertKey", json!({ "objects": "Light", "properties": ["power", "color"], "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["baseColor", "hidden"], "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": "lens", "frame": 1 }));
    run(&mut doc, "frame.range", json!({ "start": 1, "end": 48, "fps": 30 }));
    run(&mut doc, "frame.set", json!({ "frame": 12 }));
    // The range and the rate are the scene's, in the file; the current frame is the person's view
    // state, which the host keeps beside it: the file alone opens at the first frame, and with the
    // view state at the frame it was saved at.
    let alone = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    let animation = alone.inspect().unwrap()["animation"].clone();
    assert_eq!((animation["frame"].as_i64(), animation["end"].as_i64(), animation["fps"].as_f64()), (Some(1), Some(48), Some(30.0)));
    let reopened = doc.reopen("t.kscene").unwrap();
    let animation = reopened.inspect().unwrap()["animation"].clone();
    assert_eq!((animation["frame"].as_i64(), animation["end"].as_i64(), animation["fps"].as_f64()), (Some(12), Some(48), Some(30.0)));
    assert_eq!(animation["channels"].as_array().unwrap().len(), 1 + 3 + 4 + 1 + 1);
    assert!(doc.execute("animation.insertKey", json!({ "objects": "Light", "properties": ["lens"] })).is_err());
    assert!(doc.execute("frame.range", json!({ "start": 10, "end": 2 })).is_err());
    // Deleting the cube takes its channels; its material keeps its own.
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    let channels = doc.inspect().unwrap()["animation"]["channels"].as_array().unwrap().len();
    assert_eq!(channels, 1 + 3 + 4 + 1);
}

#[test]
fn renders_follow_the_frame() {
    let mut doc = doc();
    run(&mut doc, "render.set", json!({ "width": 64, "height": 36 }));
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "animation.insertKey", json!({ "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "location": [0, 0, 30] }));
    run(&mut doc, "animation.insertKey", json!({ "frame": 10 }));
    let first = run(&mut doc, "render.image", json!({ "frame": 1, "samples": 1 }));
    let last = run(&mut doc, "render.image", json!({ "frame": 10, "samples": 1 }));
    assert_ne!(first["base64"], last["base64"], "the cube left the shot");
    let zip = run(&mut doc, "render.animation", json!({ "start": 1, "end": 10, "step": 3 }));
    assert_eq!(zip["frames"], 4);
    run(&mut doc, "edit.duplicate", json!({}));
    let channels = doc.inspect().unwrap()["animation"]["channels"].as_array().unwrap().len();
    assert_eq!(channels, 18, "the duplicate has its own keys");
}

#[test]
fn duplicate_keeps_its_offset_between_location_keys() {
    use kition_kit::kdm::Origin;
    use kition_kit::session::KitSessionDocument;
    use kition_scene_model::glam::Vec3;

    let mut doc = doc();
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "animation.insertKey", json!({ "properties": ["location", "scale"] }));
    run(&mut doc, "frame.set", json!({ "frame": 25 }));
    run(&mut doc, "object.transform", json!({ "location": [4, 0, 0], "scale": [2, 2, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "properties": ["location", "scale"] }));
    run(&mut doc, "animation.setInterpolation", json!({ "interpolation": "linear", "frame": 1 }));

    let id = format!("object:{}", doc.scene().object_named("Cube").unwrap().id);
    let delta = Vec3::new(-2.0, 1.0, 0.5);
    doc.execute_as("edit.duplicate", json!({ "ids": [id], "delta": delta.to_array() }), &Origin::agent("agent:test")).unwrap();

    let mut reopened = doc.reopen("Offset.kscene").unwrap();
    for (frame, x) in [(1, 0.0), (13, 2.0), (25, 4.0)] {
        run(&mut reopened, "frame.set", json!({ "frame": frame }));
        let source = reopened.scene().object_named("Cube").unwrap();
        let copy = reopened.scene().object_named("Cube.001").unwrap();
        assert_eq!(source.location, Vec3::new(x, 0.0, 0.0));
        assert_eq!(copy.location, source.location + delta, "copy at frame {frame}");
        assert_eq!(copy.scale, source.scale);
    }
}

// Apply Transform puts a transform into the mesh for good: a part the animation sets would play
// over a mesh that has it already, twice the size at the next frame.

fn world_corners(doc: &SceneDocument, frame: i64) -> Vec<kition_scene_model::glam::Vec3> {
    let scene = doc.scene().at_frame(frame as f32);
    let cube = scene.object_named("Cube").unwrap();
    let world = scene.world_matrix(cube.id).unwrap();
    cube.mesh().unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect()
}

fn same_corners(before: &[kition_scene_model::glam::Vec3], after: &[kition_scene_model::glam::Vec3]) -> bool {
    before.len() == after.len() && before.iter().zip(after).all(|(a, b)| a.abs_diff_eq(*b, 1e-4))
}

#[test]
fn apply_transform_leaves_an_animated_part_to_its_keys() {
    let mut doc = doc();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [2, 2, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [3, 3, 3] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"], "frame": 21 }));
    let (first, last) = (world_corners(&doc, 1), world_corners(&doc, 21));
    let error = doc.execute("object.applyTransform", json!({ "objects": "Cube" })).unwrap_err();
    assert!(error.starts_with("not-allowed: Cube's scale is animated"), "{error}");
    assert!(same_corners(&first, &world_corners(&doc, 1)) && same_corners(&last, &world_corners(&doc, 21)));
    // Nor does a rotation go into the mesh under the animated scale, which would stretch it turned.
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "rotation": [0, 0, 30] }));
    let error = doc.execute("object.applyTransform", json!({ "objects": "Cube", "scale": false })).unwrap_err();
    assert!(error.contains("scale is animated"), "{error}");
    // Without the keys it applies, and the cube stays as it is at every frame.
    run(&mut doc, "animation.deleteKey", json!({ "objects": "Cube", "properties": ["scale"], "frame": 1 }));
    run(&mut doc, "animation.deleteKey", json!({ "objects": "Cube", "properties": ["scale"], "frame": 21 }));
    let still = world_corners(&doc, 1);
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube" }));
    assert!(same_corners(&still, &world_corners(&doc, 1)) && same_corners(&still, &world_corners(&doc, 21)));
}

#[test]
fn apply_transform_goes_by_what_the_animation_meets() {
    // The cube's height alone changes over time; a move sideways goes into the mesh.
    let mut doc = doc();
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "scale", "index": 2, "expression": "1 + frame / 10" }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 5, 0] }));
    let frames = [1, 11, 21];
    let before = frames.map(|frame| world_corners(&doc, frame));
    let stays = |doc: &SceneDocument| frames.iter().zip(&before).all(|(frame, before)| same_corners(before, &world_corners(doc, *frame)));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "location": true, "rotation": true, "scale": false }));
    assert_eq!(doc.scene().object_named("Cube").unwrap().location, kition_scene_model::glam::Vec3::ZERO);
    assert!(stays(&doc));
    // A move upwards would be scaled with it, and so would a turn that lays the height over.
    for moved in [json!({ "location": [0, 0, 1] }), json!({ "location": [0, 0, 0], "rotation": [90, 0, 0] })] {
        let mut params = moved;
        params["objects"] = json!("Cube");
        run(&mut doc, "object.transform", params.clone());
        let error = doc.execute("object.applyTransform", json!({ "objects": "Cube", "location": true, "scale": false })).unwrap_err();
        assert!(error.contains("Cube's scale is animated"), "{params}: {error}");
    }
    // A turn about the height leaves it the height.
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "rotation": [0, 0, 30] }));
    let before = frames.map(|frame| world_corners(&doc, frame));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "scale": false }));
    assert!(frames.iter().zip(&before).all(|(frame, before)| same_corners(before, &world_corners(&doc, *frame))));
}

#[test]
fn apply_transform_measures_a_move_where_it_is_and_not_by_the_longest_side() {
    // A cube flat along x and a kilometre along y: its metre along x is two kilometres in the mesh.
    let mut doc = doc();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [0.0005, 1000, 1] }));
    for (frame, x) in [(21, 2), (1, 1)] {
        run(&mut doc, "frame.set", json!({ "frame": frame }));
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [x, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    let before = [1, 21].map(|frame| world_corners(&doc, frame));
    let error = doc.execute("object.applyTransform", json!({ "objects": "Cube", "location": true, "rotation": false, "scale": false })).unwrap_err();
    assert!(error.starts_with("not-allowed: Cube's location is animated"), "{error}");
    assert_eq!([1, 21].map(|frame| world_corners(&doc, frame)), before);
}

#[test]
fn apply_transform_keeps_playing_the_parts_it_leaves() {
    let mut doc = doc();
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location", "rotation"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0], "rotation": [0, 0, 90] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location", "rotation"], "frame": 21 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [2, 1, 1] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    let turned = [1, 11, 21].map(|frame| world_corners(&doc, frame));
    let error = doc.execute("object.applyTransform", json!({ "objects": "Cube" })).unwrap_err();
    assert!(error.contains("rotation is animated"), "{error}");
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "rotation": false }));
    for (frame, before) in [1, 11, 21].into_iter().zip(turned) {
        assert!(same_corners(&before, &world_corners(&doc, frame)), "frame {frame}");
    }
}

/// Offset the cube's geometry two metres from its origin and attach a child.
fn off_centre_cube() -> SceneDocument {
    let mut doc = doc();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [2, 0, 0] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "location": true }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Tag", "location": [0, 0, 2] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Tag"], "parent": "Cube" }));
    doc
}

#[test]
fn animated_origin_keeps_keyed_location_and_children_in_place() {
    let mut doc = off_centre_cube();
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 21 }));
    run(&mut doc, "object.addCube", json!({ "name": "Other", "location": [0, 2, 0] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Other", "location": true }));
    let child = |doc: &SceneDocument| {
        let scene = doc.scene().at_frame(11.0);
        scene.world_matrix(scene.object_named("Tag").unwrap().id).unwrap()
    };
    let before = doc.save_file(None).unwrap();
    let (points, tag) = (world_corners(&doc, 11), child(&doc));
    let answer = doc.execute("object.originToGeometry", json!({ "objects": ["Other", "Cube"] }));
    assert!(same_corners(&points, &world_corners(&doc, 11)), "the keyed cube moved on playback");
    assert_eq!(tag, child(&doc));
    assert!(answer.unwrap_err().contains("Cube's location is animated"));
    assert_eq!(doc.save_file(None).unwrap(), before, "the other origin must stay put too");
}

#[test]
fn animated_origin_checks_only_the_axes_the_shift_meets() {
    for axis in [2, 0] {
        let mut doc = off_centre_cube();
        run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "scale", "index": axis, "expression": "1 + frame / 10" }));
        run(&mut doc, "frame.set", json!({ "frame": 1 }));
        let before = world_corners(&doc, 21);
        let answer = doc.execute("object.originToGeometry", json!({ "objects": "Cube" }));
        assert!(same_corners(&before, &world_corners(&doc, 21)), "the driven cube moved on playback along axis {axis}");
        if axis == 0 {
            assert!(answer.unwrap_err().contains("Cube's scale is animated"));
        } else {
            answer.unwrap();
            assert_eq!(doc.scene().object_named("Cube").unwrap().location.x, 2.0);
        }
    }
}

#[test]
fn animated_origin_respects_keys_put_aside_to_tweak_a_strip() {
    for command in ["object.originToGeometry", "object.applyTransform"] {
        let mut doc = off_centre_cube();
        for frame in [1, 21] {
            run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["hidden"], "frame": frame }));
        }
        run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Visibility" }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 21 }));
        let before = world_corners(&doc, 11);
        run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
        let answer = if command == "object.applyTransform" {
            run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0] }));
            doc.execute(command, json!({ "objects": "Cube", "location": true }))
        } else {
            doc.execute(command, json!({ "objects": "Cube" }))
        };
        run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
        assert!(same_corners(&before, &world_corners(&doc, 11)), "{command} moved the cube when tweak mode ended");
        assert!(answer.unwrap_err().contains("Cube's location is animated"));
    }
}

/// Ten kilometres up, a shift of four thousandths of a metre sideways still counts: at the size the keys
/// come to it is 39 centimetres.
#[test]
fn animated_origin_measures_each_axis_by_itself() {
    use kition_scene_model::glam::Vec3;
    let mut doc = doc();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0.00390625, 0, 0] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "location": true }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 10000] }));
    for frame in [1, 21] {
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["hidden"], "frame": frame }));
    }
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Visibility" }));
    for (frame, x) in [(21, 100), (1, 1)] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [x, 1, 1] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"], "frame": frame }));
    }
    let centre = |doc: &SceneDocument| {
        let corners = world_corners(doc, 21);
        corners.iter().copied().sum::<Vec3>() / corners.len() as f32
    };
    assert!((centre(&doc).x - 0.390625).abs() < 1e-3, "{}", centre(&doc));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    let answer = doc.execute("object.originToGeometry", json!({ "objects": "Cube" }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    assert!((centre(&doc).x - 0.390625).abs() < 1e-3, "the cube moved when tweak mode ended: {}", centre(&doc));
    assert!(answer.unwrap_err().contains("Cube's scale is animated"));
}

/// The mesh takes the move and the child's own place makes up for it, so the call rests on that place.
#[test]
fn animated_origin_rests_on_the_places_of_the_children() {
    let doc = off_centre_cube();
    let id = |name: &str| json!(format!("object:{}", doc.scene().object_named(name).unwrap().id));
    for command in ["object.originToGeometry", "object.applyTransform"] {
        let held = |name: &str| {
            let under = doc.under(command, &json!({ "objects": [id("Cube")] })).unwrap().unwrap();
            under.premises.into_iter().find(|premise| premise.id == id(name))
        };
        assert_eq!(held("Tag").unwrap().positions, held("Cube").unwrap().positions, "{command}");
    }
}
