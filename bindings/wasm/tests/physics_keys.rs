//! `physics.bakeToKeys`: the simulated motion of rigid bodies as keys on their objects. The keys
//! move each body as the bake does at every frame, in one undo step, and stay when the scene is
//! saved, opened again and exported.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::{Interpolation, Property, glam::Mat4};
use serde_json::{Value, json};

const LAST: i32 = 72;

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn refused(doc: &mut SceneDocument, params: Value) -> String {
    let before = doc.scene().clone();
    let error = doc.execute("physics.bakeToKeys", params.clone()).expect_err(&format!("{params} ran"));
    assert_eq!(doc.scene(), &before, "a refusal changes nothing");
    error.to_string()
}

fn world(doc: &SceneDocument, name: &str) -> Mat4 {
    let scene = doc.scene();
    scene.world_matrix(scene.objects.iter().find(|object| object.name == name).unwrap().id).unwrap()
}

/// Three blocks above a slope of 1,152 triangles, turned and scaled, one of them the child of a
/// turned, scaled and moving Empty.
fn blocks_on_a_slope() -> SceneDocument {
    let mut doc = SceneDocument::create("Blocks.kscene", 640, 360).unwrap();
    run(&mut doc, "edit.selectAll", json!({}));
    run(&mut doc, "edit.delete", json!({}));
    run(&mut doc, "object.addGrid", json!({ "size": 16, "xSubdivisions": 24, "ySubdivisions": 24, "name": "Slope" }));
    run(&mut doc, "object.transform", json!({ "objects": "Slope", "rotation": [0, 18, 0] }));
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": "Slope", "kind": "passive", "shape": "mesh", "friction": 0.3 }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Holder" }));
    run(&mut doc, "object.transform", json!({ "objects": "Holder", "location": [1, 2, 0], "rotation": [10, 20, 30], "scale": [2, 2, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Holder", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Holder", "location": [3, 2, 1] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Holder", "properties": ["location"], "frame": LAST }));
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    for (name, place, turn, scale) in [
        ("Block A", [-3.0, 0.0, 2.6], [15, 40, 0], [1.0, 0.4, 0.3]),
        ("Block B", [-3.1, 0.2, 3.9], [0, 10, 70], [0.6, 0.6, 0.6]),
        ("Block C", [-0.5, -1.5, 1.0], [80, 0, 25], [0.5, 0.3, 0.2]),
    ] {
        run(&mut doc, "object.addCube", json!({ "size": 1, "name": name }));
        run(&mut doc, "object.transform", json!({ "objects": name, "location": place, "rotation": turn, "scale": scale }));
        run(&mut doc, "physics.rigidBody.add", json!({ "objects": name, "friction": 0.3 }));
    }
    run(&mut doc, "object.parent", json!({ "objects": "Block C", "parent": "Holder" }));
    run(&mut doc, "physics.world.set", json!({ "frameEnd": LAST }));
    doc
}

const BLOCKS: [&str; 3] = ["Block A", "Block B", "Block C"];

/// Where every block is at each frame of the simulation.
fn poses(doc: &mut SceneDocument) -> Vec<Vec<Mat4>> {
    (1..=LAST)
        .map(|frame| {
            run(doc, "frame.set", json!({ "frame": frame }));
            BLOCKS.iter().map(|name| world(doc, name)).collect()
        })
        .collect()
}

fn assert_same(got: &[Vec<Mat4>], wanted: &[Vec<Mat4>], what: &str) {
    for (frame, (got, wanted)) in got.iter().zip(wanted).enumerate() {
        for (name, (got, wanted)) in BLOCKS.iter().zip(got.iter().zip(wanted)) {
            assert!(got.abs_diff_eq(*wanted, 1.5e-3), "{what}: {name} at frame {}: {got} for {wanted}", frame + 1);
        }
    }
}

#[test]
fn the_keys_move_the_bodies_as_the_bake_does() {
    let mut baked = blocks_on_a_slope();
    run(&mut baked, "physics.bake", json!({}));
    let wanted = poses(&mut baked);
    for block in 0..BLOCKS.len() {
        let moved = (wanted[0][block].w_axis - wanted[LAST as usize - 1][block].w_axis).truncate().length();
        assert!(moved > 1.0, "{} moved {moved} m", BLOCKS[block]);
    }

    let mut keyed = blocks_on_a_slope();
    let before = keyed.scene().clone();
    let answer = run(&mut keyed, "physics.bakeToKeys", json!({}));
    assert_eq!((answer["frameStart"].as_i64(), answer["frameEnd"].as_i64()), (Some(1), Some(i64::from(LAST))));
    assert_eq!(answer["objects"].as_array().unwrap().len(), BLOCKS.len());
    assert_same(&poses(&mut keyed), &wanted, "keyed");
    let count = answer["keys"].as_u64().unwrap();
    assert!(count < 2 * 3 * LAST as u64, "a frame a straight line gives has no key: {count}");
    for name in BLOCKS {
        let scene = keyed.scene();
        let object = scene.objects.iter().find(|object| object.name == name).unwrap();
        let channels: Vec<_> = scene.animation.channels.iter().filter(|channel| channel.target == object.id).collect();
        assert_eq!(channels.len(), 6, "{name}: a location and a rotation");
        for channel in channels {
            assert!(matches!(channel.property, Property::Location | Property::Rotation));
            assert!(channel.keys.iter().all(|key| key.interpolation == Interpolation::Linear));
        }
    }

    // Saved and opened again, nothing is simulated and the motion is the same.
    let bytes = keyed.save_package().unwrap();
    let mut reopened = SceneDocument::open("Blocks.kscene", &bytes).unwrap();
    assert_same(&poses(&mut reopened), &wanted, "reopened");

    // The model formats carry it.
    let still = run(&mut blocks_on_a_slope(), "file.export", json!({ "format": "gltf" }));
    let moving = run(&mut reopened, "file.export", json!({ "format": "gltf" }));
    let length = |answer: &Value| answer["base64"].as_str().unwrap().len();
    assert!(length(&moving) > length(&still) + 1_000, "{} for {}", length(&moving), length(&still));

    // One step.
    run(&mut keyed, "frame.set", json!({ "frame": 1 }));
    run(&mut keyed, "edit.undo", json!({}));
    assert_eq!(keyed.scene().animation.channels, before.animation.channels);
    assert_eq!(keyed.scene().objects, before.objects);
}

#[test]
fn a_body_baked_again_starts_from_its_first_key() {
    let mut doc = blocks_on_a_slope();
    run(&mut doc, "physics.bakeToKeys", json!({}));
    let first = poses(&mut doc);
    // From a frame in the middle of the motion.
    run(&mut doc, "frame.set", json!({ "frame": 40 }));
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": BLOCKS, "kind": "active", "friction": 0.3 }));
    run(&mut doc, "physics.bakeToKeys", json!({}));
    assert_eq!(doc.scene().animation.timeline.frame, 40, "the frame shown stays");
    assert_same(&poses(&mut doc), &first, "baked again");
}

#[test]
fn a_named_body_is_keyed_and_the_others_stay_simulated() {
    let mut doc = blocks_on_a_slope();
    let answer = run(&mut doc, "physics.bakeToKeys", json!({ "objects": ["Block B"] }));
    assert_eq!(answer["objects"].as_array().unwrap().len(), 1);
    let kinds: Vec<Value> =
        doc.inspect().unwrap()["physics"]["objects"].as_array().unwrap().iter().map(|body| body["rigidBody"]["kind"].clone()).collect();
    assert_eq!(kinds, ["passive", "active", "passive", "active"], "the slope, A, B, C");
}

#[test]
fn what_cannot_be_keyed_is_refused_with_the_reason() {
    let mut doc = blocks_on_a_slope();
    let said = refused(&mut doc, json!({ "objects": ["Slope"] }));
    assert!(said.contains("Slope is not moved by the simulation"), "{said}");
    let said = refused(&mut doc, json!({ "objects": [] }));
    assert!(said.contains("at least one rigid body"), "{said}");
    run(&mut doc, "constraint.add", json!({ "object": "Block A", "kind": "copyLocation", "target": "Holder" }));
    let said = refused(&mut doc, json!({ "objects": ["Block A"] }));
    assert!(said.contains("Block A has constraints"), "{said}");
    run(&mut doc, "physics.rigidBody.remove", json!({ "objects": BLOCKS }));
    let said = refused(&mut doc, json!({}));
    assert!(said.contains("physics.rigidBody.add"), "says how to make one: {said}");
}

/// What moves the bodies can be played from an action that others use too, or hang from a bone.
#[test]
fn baking_to_keys_rests_on_the_actions_and_rigs_that_move_the_bodies() {
    let mut doc = blocks_on_a_slope();
    let held = |doc: &SceneDocument, id: &Value, field: &str| {
        let under = doc.under("physics.bakeToKeys", &json!({})).unwrap().unwrap();
        under
            .premises
            .iter()
            .any(|premise| premise.id == *id && premise.fields.as_ref().is_some_and(|fields| fields.iter().any(|held| held == field)))
    };
    let scene = json!("scene");
    assert!(!held(&doc, &scene, "actions"), "no strip plays an action");
    run(&mut doc, "nla.pushDown", json!({ "object": "Holder", "name": "Lift" }));
    assert!(held(&doc, &scene, "actions"), "the holder's action moves Block C");
    run(&mut doc, "object.clearParent", json!({ "objects": "Block C" }));
    assert!(!held(&doc, &scene, "actions"), "the action of an object that moves no body");
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    let rig = json!(format!("object:{}", doc.scene().object_named("Rig").unwrap().id));
    assert!(!held(&doc, &rig, "bones"));
    run(&mut doc, "constraint.add", json!({ "object": "Slope", "kind": "copyLocation", "target": "Rig" }));
    assert!(held(&doc, &rig, "bones"), "the slope follows the rig");
}
