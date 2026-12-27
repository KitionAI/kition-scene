//! The NLA and F-curve modifiers through commands, as the agent and the editor drive them: push
//! down, strips and their settings, tweak mode, modifiers on a channel; each command one undo
//! step, everything surviving a save.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn object<'a>(inspected: &'a Value, name: &str) -> &'a Value {
    inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}"))
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("not a number: {value}"))
}

fn reopen(doc: &mut SceneDocument) -> SceneDocument {
    SceneDocument::open("A.kscene", &doc.save_file(None).unwrap()).unwrap()
}

/// The cube's location at `frame`.
fn at(doc: &mut SceneDocument, frame: f64) -> [f64; 3] {
    run(doc, "frame.set", json!({ "frame": frame }));
    let inspected = doc.inspect().unwrap();
    let location = &object(&inspected, "Cube")["location"];
    [number(&location[0]), number(&location[1]), number(&location[2])]
}

/// A cube rising from z 0 to 2 over frames 1 to 11 (linear), pushed down into the action Rise.
fn rising() -> SceneDocument {
    let mut doc = SceneDocument::create("A.kscene", 1280, 720).unwrap();
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    let pushed = run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Rise" }));
    assert_eq!(pushed["action"], "Rise");
    doc
}

#[test]
fn strips_play_actions_and_survive_saving() {
    let mut doc = rising();
    let inspected = doc.inspect().unwrap();
    let cube = object(&inspected, "Cube");
    assert_eq!(cube["nla"]["tracks"][0]["strips"][0]["action"], "Rise");
    assert_eq!(cube["nla"]["tracks"][0]["strips"][0]["end"], 11.0);
    assert!(inspected["animation"]["channels"].as_array().unwrap().is_empty(), "push down takes the cube's own keys");
    assert!((at(&mut doc, 6.0)[2] - 1.0).abs() < 1e-4);

    // Twice as slow, twice over, from frame 21.
    run(&mut doc, "nla.setStrip", json!({ "object": "Cube", "track": 0, "strip": 0, "start": 21, "scale": 2, "repeat": 2 }));
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["nla"]["tracks"][0]["strips"][0]["end"], 61.0);
    assert!((at(&mut doc, 31.0)[2] - 1.0).abs() < 1e-4);
    assert!((at(&mut doc, 41.0)[2]).abs() < 1e-4, "the second repeat starts over");
    assert!((at(&mut doc, 61.0)[2] - 2.0).abs() < 1e-4);

    // A second strip adding a lift on a new track, at half influence.
    run(&mut doc, "object.addEmpty", json!({ "name": "Other" }));
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [3, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Shift" }));
    run(&mut doc, "nla.setStrip", json!({ "object": "Cube", "track": 1, "strip": 0, "blend": "add", "influence": 0.5 }));
    let shifted = at(&mut doc, 31.0);
    assert!((shifted[0] - 1.5).abs() < 1e-4 && (shifted[2] - 1.0).abs() < 1e-4, "{shifted:?}");
    run(&mut doc, "nla.setTrack", json!({ "object": "Cube", "track": 1, "muted": true }));
    assert!((at(&mut doc, 31.0)[0]).abs() < 1e-4);
    run(&mut doc, "edit.undo", json!({}));
    assert!((at(&mut doc, 31.0)[0] - 1.5).abs() < 1e-4, "muting is one undo step");

    let mut back = reopen(&mut doc);
    assert_eq!(object(&back.inspect().unwrap(), "Cube")["nla"], object(&doc.inspect().unwrap(), "Cube")["nla"]);
    assert!((at(&mut back, 31.0)[0] - 1.5).abs() < 1e-4);
}

#[test]
fn bad_strip_settings_change_nothing() {
    let mut doc = rising();
    let before = doc.inspect().unwrap();
    for params in [
        json!({ "object": "Cube", "track": 0, "strip": 0, "scale": 0 }),
        json!({ "object": "Cube", "track": 0, "strip": 0, "repeat": -1 }),
        json!({ "object": "Cube", "track": 0, "strip": 0, "actionEnd": 0 }),
        json!({ "object": "Cube", "track": 0, "strip": 0, "influence": 2 }),
        json!({ "object": "Cube", "track": 0, "strip": 0, "start": 1e30 }),
        json!({ "object": "Cube", "track": 0, "strip": 0, "extrapolation": "sideways" }),
        json!({ "object": "Cube", "track": 4, "strip": 0 }),
    ] {
        let error = doc.execute("nla.setStrip", params.clone()).unwrap_err();
        assert!(error.starts_with("invalid-params") || error.starts_with("not-found"), "{params}: {error}");
    }
    let error = doc.execute("nla.addStrip", json!({ "object": "Cube", "action": "Rise", "track": 0, "start": 5 })).unwrap_err();
    assert!(error.starts_with("invalid-params"), "an overlapping strip: {error}");
    assert_eq!(doc.inspect().unwrap()["objects"], before["objects"]);
    // Without a track it goes on a new one.
    let placed = run(&mut doc, "nla.addStrip", json!({ "object": "Cube", "action": "Rise", "start": 5 }));
    assert_eq!(placed["track"], 1);
}

#[test]
fn tweak_mode_edits_the_action_through_the_strip() {
    let mut doc = rising();
    run(&mut doc, "nla.setStrip", json!({ "object": "Cube", "track": 0, "strip": 0, "start": 21, "scale": 2 }));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    let inspected = doc.inspect().unwrap();
    assert_eq!(object(&inspected, "Cube")["nla"]["tweak"]["track"], 0);
    assert_eq!(inspected["animation"]["channels"].as_array().unwrap().len(), 3, "the action's keys are the cube's own");
    // A key at scene frame 31 lands on action frame 6.
    run(&mut doc, "frame.set", json!({ "frame": 31 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 5] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    let frames: Vec<f64> =
        doc.inspect().unwrap()["animation"]["channels"][2]["keys"].as_array().unwrap().iter().map(|key| number(&key["frame"])).collect();
    assert_eq!(frames, vec![1.0, 6.0, 11.0]);
    assert!(doc.inspect().unwrap()["animation"]["selectedKeyFrames"].as_array().is_some());
    assert!((at(&mut doc, 31.0)[2] - 5.0).abs() < 1e-4);
    assert!(doc.execute("nla.setStrip", json!({ "object": "Cube", "track": 0, "strip": 0, "scale": 1 })).unwrap_err().starts_with("not-allowed"));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    let inspected = doc.inspect().unwrap();
    assert!(inspected["animation"]["channels"].as_array().unwrap().is_empty());
    assert_eq!(inspected["animation"]["actions"][0]["name"], "Rise");
    assert!((at(&mut doc, 31.0)[2] - 5.0).abs() < 1e-4, "the action keeps the key");
    // Removing the action takes its strip.
    run(&mut doc, "action.remove", json!({ "name": "Rise" }));
    assert!(object(&doc.inspect().unwrap(), "Cube")["nla"]["tracks"][0]["strips"].as_array().unwrap().is_empty());
}

// The rig plays the same strip as the cube, with its own pose keys on top.
fn tweaking_a_rig() -> SceneDocument {
    let mut doc = rising();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "mode.pose", json!({ "object": "Rig" }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    run(&mut doc, "pose.insertKey", json!({ "properties": ["location"], "frame": 1 }));
    run(&mut doc, "pose.set", json!({ "location": [0, 0, 4] }));
    run(&mut doc, "pose.insertKey", json!({ "properties": ["location"], "frame": 11 }));
    run(&mut doc, "mode.pose", json!({ "on": false }));
    run(&mut doc, "nla.addStrip", json!({ "object": "Rig", "action": "Rise", "start": 1 }));
    run(&mut doc, "nla.tweak", json!({ "object": "Rig", "track": 0, "strip": 0 }));
    doc
}

#[test]
fn bone_rename_in_tweak_mode_restores_the_pose_keys() {
    let mut doc = tweaking_a_rig();
    run(&mut doc, "bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" }));
    run(&mut doc, "edit.undo", json!({}));
    let rig = doc.scene().object_named("Rig").unwrap();
    assert_eq!(rig.nla.tweak.as_ref().unwrap().stash[0].path, "Bone");
    run(&mut doc, "edit.redo", json!({}));

    let mut back = reopen(&mut doc);
    let exit = back.execute("nla.tweakExit", json!({ "object": "Rig" }));
    let keys = &back.scene().animation.channels;
    assert!(
        exit.is_ok() && keys.len() == 3 && keys.iter().all(|channel| channel.path == "Root"),
        "leaving tweak mode must restore the keys on the renamed bone: {exit:?}"
    );
    let z = keys.iter().find(|channel| channel.index == 2).unwrap();
    assert_eq!(z.keys.iter().map(|key| (key.frame, key.value)).collect::<Vec<_>>(), [(1.0, 0.0), (11.0, 4.0)]);
    assert!((at(&mut back, 11.0)[2] - 2.0).abs() < 1e-4, "the cube still plays the original action");
}

#[test]
fn bone_rename_in_tweak_mode_holds_the_keys_put_aside() {
    let doc = tweaking_a_rig();
    let id = json!(format!("object:{}", doc.scene().object_named("Rig").unwrap().id));
    let holds_tweak = |params: Value| {
        let under = doc.under("bone.set", &params).unwrap().unwrap();
        under.premises.iter().any(|p| p.id == id && p.fields.as_ref().is_some_and(|fields| fields.iter().any(|field| field == "tweak")))
    };
    assert!(holds_tweak(json!({ "object": "Rig", "bone": "Bone", "name": "Root" })), "the rename must hold the stashed pose keys");
    assert!(!holds_tweak(json!({ "object": "Rig", "bone": "Bone", "roll": 10 })));
    assert!(!holds_tweak(json!({ "object": "Rig", "bone": "Bone", "name": " Bone " })));
}

#[test]
fn bone_delete_in_tweak_mode_releases_only_the_deleted_bones_keys() {
    let mut doc = rising();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "mode.armature", json!({ "object": "Rig" }));
    run(&mut doc, "bone.add", json!({ "name": "Other", "head": [2, 0, 0] }));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "mode.pose", json!({ "object": "Rig" }));
    run(&mut doc, "bone.select", json!({ "bones": ["Bone", "Other"] }));
    run(&mut doc, "pose.insertKey", json!({ "properties": ["location"], "frame": 1 }));
    run(&mut doc, "mode.pose", json!({ "on": false }));
    run(&mut doc, "nla.addStrip", json!({ "object": "Rig", "action": "Rise", "start": 1 }));
    run(&mut doc, "nla.tweak", json!({ "object": "Rig", "track": 0, "strip": 0 }));
    run(&mut doc, "mode.armature", json!({ "object": "Rig" }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    let stashed = |doc: &SceneDocument| doc.scene().object_named("Rig").unwrap().nla.tweak.as_ref().unwrap().stash.len();
    assert_eq!(stashed(&doc), 6);
    run(&mut doc, "edit.delete", json!({}));
    assert_eq!(stashed(&doc), 3, "the deleted bone still has stashed pose keys");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(stashed(&doc), 6);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(stashed(&doc), 3);

    let mut back = reopen(&mut doc);
    run(&mut back, "nla.tweakExit", json!({ "object": "Rig" }));
    let keys = &back.scene().animation.channels;
    assert!(keys.len() == 3 && keys.iter().all(|channel| channel.path == "Other"));
    assert!((at(&mut back, 11.0)[2] - 2.0).abs() < 1e-4, "the cube still plays the shared action");
}

#[test]
fn bone_delete_in_tweak_mode_holds_only_an_affected_stash() {
    let mut doc = tweaking_a_rig();
    let id = json!(format!("object:{}", doc.scene().object_named("Rig").unwrap().id));
    let holds_tweak = |doc: &SceneDocument| {
        let under = doc.under("edit.delete", &json!({})).unwrap().unwrap();
        under.premises.iter().any(|p| p.id == id && p.fields.as_ref().is_some_and(|fields| fields.iter().any(|field| field == "tweak")))
    };
    run(&mut doc, "mode.armature", json!({ "object": "Rig" }));
    run(&mut doc, "bone.add", json!({ "name": "Other", "head": [2, 0, 0] }));
    assert!(!holds_tweak(&doc));
    // The active bone has no keys, but another selected bone does.
    run(&mut doc, "bone.select", json!({ "bones": ["Bone", "Other"] }));
    assert!(holds_tweak(&doc), "deletion must hold the affected stashed pose keys");
}

#[test]
fn stashed_keys_keep_their_channels_when_adding_a_driver() {
    let mut doc = rising();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [2, 3, 4] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"] }));
    let own = doc.scene().animation.channels.clone();
    assert_eq!(own.len(), 3);
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    let mut doc = reopen(&mut doc);
    let before = doc.inspect().unwrap();
    let add = doc.execute("driver.add", json!({ "object": "Cube", "property": "scale", "index": 1, "expression": "2" }));
    if add.is_ok() {
        let exit = doc.execute("nla.tweakExit", json!({ "object": "Cube" }));
        panic!("a driver took a stashed scale channel, leaving tweak mode returned {exit:?}");
    }
    assert!(add.unwrap_err().contains("keyframes"));
    assert_eq!(doc.inspect().unwrap(), before, "a refused driver leaves the strip alone");
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "rotation", "index": 1, "expression": "0.25" }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = reopen(&mut doc);
    assert_eq!(doc.scene().animation.channels.len(), 4);
    for channel in own {
        assert!(doc.scene().animation.channels.contains(&channel));
    }
    assert!((at(&mut doc, 6.0)[2] - 1.0).abs() < 1e-4);
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["scale"], json!([2.0, 3.0, 4.0]));
}

#[test]
fn tweak_driver_removal_cannot_erase_a_shared_curve() {
    let mut doc = rising();
    let enter = json!({ "object": "Cube", "track": 0, "strip": 0 });
    run(&mut doc, "nla.tweak", enter.clone());
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    run(&mut doc, "graph.addModifier", json!({ "id": cube, "property": "location", "index": 2, "kind": "cycles" }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Other" }));
    run(&mut doc, "nla.addStrip", json!({ "object": "Other", "action": "Rise", "start": 1 }));
    let original = doc.scene().animation.action("Rise").unwrap().clone();
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "location", "index": 2, "expression": "8" }));
    run(&mut doc, "nla.tweak", enter);
    let mut doc = reopen(&mut doc);
    let before = doc.inspect().unwrap();
    let remove = json!({ "object": "Cube", "property": "location" });
    if doc.execute("driver.remove", remove.clone()).is_ok() {
        run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
        panic!("removing a driver left {} shared channels out of three", doc.scene().animation.action("Rise").unwrap().channels.len());
    }
    assert_eq!(doc.inspect().unwrap(), before);
    // Updating an existing driver leaves the same curve hidden. Unrelated drivers can come and go.
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "location", "index": 2, "expression": "9" }));
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "scale", "index": 1, "expression": "2" }));
    run(&mut doc, "driver.remove", json!({ "object": "Cube", "property": "scale" }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "driver.remove", remove);
    let mut doc = reopen(&mut doc);
    assert_eq!(doc.scene().animation.action("Rise").unwrap(), &original);
    assert!((at(&mut doc, 6.0)[2] - 1.0).abs() < 1e-4);
    assert!((number(&object(&doc.inspect().unwrap(), "Other")["location"][2]) - 1.0).abs() < 1e-4);
}

#[test]
fn tweak_driver_add_cannot_bring_back_a_cleared_curve() {
    let mut doc = rising();
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    run(&mut doc, "animation.clear", json!({ "objects": "Cube", "properties": ["location"] }));
    let add = json!({ "object": "Cube", "property": "location", "index": 2, "expression": "8" });
    if doc.execute("driver.add", add.clone()).is_ok() {
        run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
        panic!("a driver restored {} cleared channels", doc.scene().animation.action("Rise").unwrap().channels.len());
    }
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    run(&mut doc, "driver.add", add);
    let doc = reopen(&mut doc);
    assert!(doc.scene().animation.action("Rise").unwrap().channels.is_empty());
}

#[test]
fn tweak_driver_add_checks_all_axes_before_replacing_a_driver() {
    let mut doc = rising();
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "location", "index": 0, "expression": "2" }));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    run(&mut doc, "animation.clear", json!({ "objects": "Cube", "properties": ["location"] }));
    let before = doc.scene().animation.channels.clone();
    let add = doc.execute("driver.add", json!({ "object": "Cube", "property": "location", "expression": "7" }));
    assert!(add.is_err(), "the whole property took a driver over the cleared axes");
    assert_eq!(doc.scene().animation.channels, before);
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    let kept = &doc.scene().animation.action("Rise").unwrap().channels;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].index, 0);
}

#[test]
fn modifiers_reshape_a_channel_and_survive_saving() {
    let mut doc = SceneDocument::create("A.kscene", 1280, 720).unwrap();
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [2, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    let channel = json!({ "id": cube, "property": "location", "index": 0 });
    let with = |extra: Value| {
        let mut params = channel.clone();
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        params
    };
    run(&mut doc, "graph.addModifier", with(json!({ "kind": "cycles", "after": "repeatOffset" })));
    assert!((at(&mut doc, 16.0)[0] - 3.0).abs() < 1e-4, "the next cycle starts at 2");
    run(
        &mut doc,
        "graph.addModifier",
        with(json!({ "kind": "generator", "coefficients": [1.0], "additive": true, "range": { "start": 0, "end": 5 } })),
    );
    assert!((at(&mut doc, 3.0)[0] - 1.4).abs() < 1e-4);
    assert!((at(&mut doc, 6.0)[0] - 1.0).abs() < 1e-4, "outside its range");
    run(&mut doc, "graph.setModifier", with(json!({ "modifier": 1, "influence": 0.5 })));
    assert!((at(&mut doc, 3.0)[0] - 0.9).abs() < 1e-4);
    let inspected = doc.inspect().unwrap();
    let listed = &inspected["animation"]["channels"][0];
    assert_eq!(listed["modifiers"][0]["kind"], "cycles");
    assert_eq!(listed["modifiers"][1]["influence"], 0.5);
    assert!(listed["samples"].as_array().unwrap().len() > 100);
    let error = doc.execute("graph.setModifier", with(json!({ "modifier": 1, "coefficients": [] }))).unwrap_err();
    assert!(error.starts_with("invalid-params"), "{error}");
    let mut back = reopen(&mut doc);
    assert_eq!(back.inspect().unwrap()["animation"]["channels"][0]["modifiers"], listed["modifiers"]);
    assert!((at(&mut back, 16.0)[0] - 3.0).abs() < 1e-4);
    run(&mut doc, "graph.removeModifier", with(json!({ "modifier": 0 })));
    assert!((at(&mut doc, 16.0)[0] - 2.0).abs() < 1e-4, "without cycles the curve holds");
    run(&mut doc, "edit.undo", json!({}));
    assert!((at(&mut doc, 16.0)[0] - 3.0).abs() < 1e-4);
}

fn modified_motion() -> SceneDocument {
    let mut doc = SceneDocument::create("A.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addEmpty", json!({ "name": "Twin" }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [2, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 11 }));
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    let id = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    run(&mut doc, "graph.addModifier", json!({ "id": id, "property": "location", "index": 0, "kind": "cycles", "after": "repeatOffset" }));
    run(
        &mut doc,
        "graph.addModifier",
        json!({
            "id": id, "property": "location", "index": 0, "kind": "generator",
            "coefficients": [1.0], "additive": true, "range": { "start": 0, "end": 5 }
        }),
    );
    assert!((at(&mut doc, 3.0)[0] - 1.4).abs() < 1e-4);
    assert!((at(&mut doc, 16.0)[0] - 3.0).abs() < 1e-4);
    doc
}

fn twin_x(doc: &mut SceneDocument, frame: i32) -> f64 {
    run(doc, "frame.set", json!({ "frame": frame }));
    number(&object(&doc.inspect().unwrap(), "Twin")["location"][0])
}

#[test]
fn action_modifiers_play_in_a_strip_after_new_action() {
    let mut doc = modified_motion();
    run(&mut doc, "action.new", json!({ "name": "Move", "object": "Cube" }));
    let mut back = reopen(&mut doc);
    run(&mut back, "nla.addStrip", json!({ "object": "Twin", "action": "Move", "start": 21 }));
    assert!((twin_x(&mut back, 23) - 1.4).abs() < 1e-4, "New Action dropped the generator");
    assert!((twin_x(&mut back, 26) - 1.0).abs() < 1e-4, "past the generator range");
}

#[test]
fn action_modifiers_play_after_assigning_a_pushed_down_action() {
    let mut doc = modified_motion();
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Move" }));
    run(&mut doc, "action.assign", json!({ "objects": "Twin", "action": "Move" }));
    assert!((twin_x(&mut doc, 16) - 3.0).abs() < 1e-4, "Assign Action dropped the cycle offset");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(twin_x(&mut doc, 16), 0.0);
    run(&mut doc, "edit.redo", json!({}));
    let mut back = reopen(&mut doc);
    assert!((twin_x(&mut back, 3) - 1.4).abs() < 1e-4);
    assert!((twin_x(&mut back, 16) - 3.0).abs() < 1e-4);
}

#[test]
fn duplicate_tweaked_strip_plays_the_edited_action_without_writing_stale_keys() {
    let mut doc = rising();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [2, 3, 4] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"] }));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    run(&mut doc, "edit.duplicate", json!({ "objects": "Cube" }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = reopen(&mut doc);
    run(&mut doc, "frame.set", json!({ "frame": 6 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 5] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    // If the copy was put into tweak mode too, leaving it writes the old Rise over the new one.
    if doc.scene().object_named("Cube.001").unwrap().nla.tweak.is_some() {
        run(&mut doc, "nla.tweakExit", json!({ "object": "Cube.001" }));
    }
    let mut doc = reopen(&mut doc);
    assert!((at(&mut doc, 6.0)[2] - 5.0).abs() < 1e-4, "the duplicate overwrote the edited action");
    let inspected = doc.inspect().unwrap();
    let copy = object(&inspected, "Cube.001");
    assert!((number(&copy["location"][2]) - 5.0).abs() < 1e-4);
    assert_eq!(copy["scale"], json!([2.0, 3.0, 4.0]));
    assert_eq!(copy["nla"]["tracks"][0]["strips"][0]["action"], "Rise");
    assert!(doc.execute("nla.tweakExit", json!({ "object": "Cube.001" })).is_err());
}

#[test]
fn writing_back_a_key_does_not_apply_its_modifier_twice() {
    use kition_kit::kdm::Origin;
    use kition_kit::session::KitSessionDocument;

    let mut doc = SceneDocument::create("Key.kscene", 640, 360).unwrap();
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    run(
        &mut doc,
        "graph.addModifier",
        json!({ "id": cube, "property": "location", "index": 0, "kind": "generator", "coefficients": [1.0], "additive": true }),
    );
    let mut doc = reopen(&mut doc);
    let position = at(&mut doc, 1.0);
    assert_eq!(position, [1.0, 0.0, 0.0]);

    let read = doc.agent_inspect().unwrap();
    let channel = &read["animation"]["channels"][0];
    let mut key = channel["keys"][0].clone();
    key["id"] = channel["id"].clone();
    key["property"] = channel["property"].clone();
    doc.execute_as("animation.setKey", key, &Origin::agent("edit")).unwrap();
    let mut saved = reopen(&mut doc);
    assert_eq!(at(&mut saved, 1.0), position, "the generator was applied twice");
    assert_eq!(channel["keys"][0]["value"][0].as_f64(), Some(0.0));
    assert_eq!(saved.agent_inspect().unwrap()["animation"]["channels"], read["animation"]["channels"]);
}

/// A document of `scene` as a file has it: for what the commands refused to make only later.
fn opened(scene: &kition_scene_model::Scene) -> SceneDocument {
    use kition_kit::kdm::{ActorId, DocId, KdmState, Origin};
    let (kdm_state, _) =
        KdmState::create_with(kition_scene_kdm::schema(), DocId::new(), ActorId::from_u64(1).unwrap(), &Origin::system("create"), |tx| {
            kition_scene_kdm::write::write_scene(tx, scene)
        })
        .unwrap();
    let file = kition_scene_kscene::Container {
        meta: kition_scene_kscene::Meta {
            kdm: kition_kit::kdm::KDM_VERSION,
            schema_version: 1,
            doc_id: kdm_state.doc_id().to_string(),
            ..Default::default()
        },
        content: kdm_state.content_snapshot().unwrap(),
        ..Default::default()
    };
    SceneDocument::open("Old.kscene", &kition_scene_kscene::write(&file).unwrap()).unwrap()
}

/// The keys the stored action `name` has for `path`.
fn keys_of(doc: &SceneDocument, name: &str, path: &str) -> usize {
    doc.scene().animation.action(name).unwrap().channels.iter().filter(|channel| channel.path == path).count()
}

#[test]
fn a_bone_cannot_take_the_name_of_another_rigs_curve_while_the_action_is_tweaked() {
    use kition_scene_model::animation::{ActionChannel, Keyframe};
    use kition_scene_model::{Interpolation, Property};

    // Rise plays on two armatures: Rig has the bone Bone, Other the bone Root.
    let mut doc = rising();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addArmature", json!({ "name": "Other" }));
    run(&mut doc, "bone.set", json!({ "object": "Other", "bone": "Bone", "name": "Root" }));
    let mut scene = doc.scene().clone();
    let key = |frame, value| Keyframe { frame, value, interpolation: Interpolation::Linear };
    for bone in ["Bone", "Root"] {
        scene.animation.actions[0].channels.push(ActionChannel {
            property: Property::BoneLocation,
            index: 1,
            path: bone.into(),
            keys: vec![key(1.0, 0.0), key(11.0, 3.0)],
            modifiers: Vec::new(),
        });
    }
    let mut doc = opened(&scene);
    for rig in ["Rig", "Other"] {
        run(&mut doc, "nla.addStrip", json!({ "object": rig, "action": "Rise", "start": 1 }));
    }
    let rise = doc.scene().animation.action("Rise").unwrap().clone();
    run(&mut doc, "nla.tweak", json!({ "object": "Rig", "track": 0, "strip": 0 }));
    // Naming an armature makes it the active object, also when the change is refused: choose it first.
    run(&mut doc, "select.objects", json!({ "objects": "Rig" }));
    let before = doc.inspect().unwrap();
    let renamed = doc.execute("bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" }));
    if renamed.is_ok() {
        run(&mut doc, "nla.tweakExit", json!({ "object": "Rig" }));
        panic!("the rename left {} of Other's curves in the action", keys_of(&doc, "Rise", "Root"));
    }
    assert!(renamed.unwrap_err().contains("Rise already has keys for a bone named Root"));
    assert_eq!(doc.inspect().unwrap(), before, "a refused rename changes nothing");
    // A name the action does not know is free, and the bone's own curve goes with it.
    run(&mut doc, "bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Tip" }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Rig" }));
    let mut doc = reopen(&mut doc);
    assert_eq!((keys_of(&doc, "Rise", "Tip"), keys_of(&doc, "Rise", "Root")), (1, 1));
    assert_eq!(
        doc.scene().animation.action("Rise").unwrap().channels.iter().find(|channel| channel.path == "Root"),
        rise.channels.iter().find(|channel| channel.path == "Root")
    );
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    let other = kition_scene_model::armature::armature_of(doc.scene(), doc.scene().object_named("Other").unwrap().id).unwrap();
    assert!((other.bone("Root").unwrap().pose.location.y - 3.0).abs() < 1e-4, "Other lost its motion");
}

/// The cube in tweak mode on Rise, its own scale keys put aside, and a driver laid over the
/// scale's Y: files from before `driver.add` refused that have it.
fn driven_over_keys_put_aside() -> SceneDocument {
    let mut doc = rising();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": [2, 3, 4] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["scale"] }));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    let mut scene = doc.scene().clone();
    scene.animation.channels.push(kition_scene_model::Channel {
        target: scene.object_named("Cube").unwrap().id,
        property: kition_scene_model::Property::Scale,
        index: 1,
        path: String::new(),
        driver: Some(kition_scene_model::drivers::Driver { expression: "5".into(), ..Default::default() }),
        keys: Vec::new(),
        modifiers: Vec::new(),
    });
    opened(&scene)
}

#[test]
fn a_driver_over_keys_put_aside_comes_off_so_tweak_mode_can_end() {
    let mut doc = driven_over_keys_put_aside();
    let before = doc.inspect().unwrap();
    let refused = doc.execute("nla.tweakExit", json!({ "object": "Cube" })).unwrap_err();
    assert!(refused.contains("remove the driver on scale first"), "{refused}");
    assert_eq!(doc.inspect().unwrap(), before);
    run(&mut doc, "driver.remove", json!({ "object": "Cube", "property": "scale", "index": 1 }));
    run(&mut doc, "nla.tweakExit", json!({ "object": "Cube" }));
    let mut doc = reopen(&mut doc);
    assert!((at(&mut doc, 6.0)[2] - 1.0).abs() < 1e-4, "the strip still plays");
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["scale"], json!([2.0, 3.0, 4.0]), "the keys put aside are back");
    let own = &doc.scene().animation.channels;
    assert!(own.len() == 3 && own.iter().all(|channel| channel.driver.is_none() && channel.keys.len() == 1), "{own:?}");
}

#[test]
fn a_copy_takes_the_driver_over_keys_put_aside_once() {
    let mut doc = driven_over_keys_put_aside();
    run(&mut doc, "edit.duplicate", json!({ "objects": "Cube", "offset": [0, 3, 0] }));
    let mut doc = reopen(&mut doc);
    let copy = doc.scene().object_named("Cube.001").unwrap().id;
    let mut axes: Vec<(u8, bool)> = doc
        .scene()
        .animation
        .channels
        .iter()
        .filter(|channel| channel.target == copy)
        .map(|channel| (channel.index, channel.driver.is_some()))
        .collect();
    axes.sort_unstable();
    assert_eq!(axes, [(0, false), (1, true), (2, false)], "one channel an axis, the driven one the driver's");
    at(&mut doc, 6.0);
    let location = doc.scene().object_named("Cube.001").unwrap().location;
    assert!((location.y - 3.0).abs() < 1e-4 && (location.z - 1.0).abs() < 1e-4, "{location}");
}

#[test]
fn deleting_a_drivers_last_mapping_key_keeps_the_driver() {
    use kition_scene_model::animation::Keyframe;

    let mut doc = rising();
    let cube = doc.scene().object_named("Cube").unwrap().id;
    run(&mut doc, "driver.add", json!({ "object": "Cube", "property": "scale", "index": 1, "expression": "5" }));
    let mut scene = doc.scene().clone();
    scene.animation.channels[0].keys.push(Keyframe { frame: 5.0, value: 2.0, interpolation: kition_scene_model::Interpolation::Linear });
    let mut doc = opened(&scene);
    run(&mut doc, "graph.deleteKey", json!({ "id": cube, "property": "scale", "index": 1, "frame": 5 }));
    let channels = &doc.scene().animation.channels;
    assert!(channels.len() == 1 && channels[0].driver.is_some(), "the driver went with its mapping key");
    assert!((number(&object(&doc.inspect().unwrap(), "Cube")["scale"][1]) - 5.0).abs() < 1e-4);
}

/// A key of the cube's location at `frame` as the agent's inspect reads it, to give back.
fn read_key(doc: &SceneDocument, frame: f64) -> Value {
    let read = doc.agent_inspect().unwrap();
    let channel = read["animation"]["channels"].as_array().unwrap().iter().find(|channel| channel["property"] == "location").unwrap().clone();
    let mut key = channel["keys"].as_array().unwrap().iter().find(|key| key["frame"].as_f64() == Some(frame)).unwrap().clone();
    key["id"] = channel["id"].clone();
    key["property"] = channel["property"].clone();
    key
}

fn set_key(doc: &mut SceneDocument, key: Value) -> Value {
    use kition_kit::kdm::Origin;
    use kition_kit::session::KitSessionDocument;
    doc.execute_as("animation.setKey", key, &Origin::agent("agent:test")).unwrap()
}

#[test]
fn writing_back_a_key_adds_none_to_the_other_axes() {
    // X repeats frames 1 to 5; only Y has a key at 11.
    let mut doc = SceneDocument::create("Key.kscene", 640, 360).unwrap();
    for (frame, location) in [(1, [0, 0, 0]), (5, [4, 0, 0]), (11, [0, 1, 0])] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": location }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    for (index, frame) in [(0, 11), (1, 5), (2, 5), (2, 11)] {
        run(&mut doc, "graph.deleteKey", json!({ "id": cube, "property": "location", "index": index, "frame": frame }));
    }
    run(&mut doc, "graph.addModifier", json!({ "id": cube, "property": "location", "index": 0, "kind": "cycles" }));
    assert!((at(&mut doc, 16.0)[0] - 3.0).abs() < 1e-4);
    let before = doc.scene().animation.channels.clone();
    let key = read_key(&doc, 11.0);
    set_key(&mut doc, key.clone());
    assert_eq!(doc.scene().animation.channels, before, "a key given back as it was read changes nothing");
    assert!((at(&mut doc, 16.0)[0] - 3.0).abs() < 1e-4, "a key on X at 11 made its cycle longer");
    // What was changed is written, on the axis it was changed on.
    let mut moved = key;
    moved["value"][1] = json!(5);
    set_key(&mut doc, moved.clone());
    let keys = |doc: &SceneDocument| doc.scene().animation.channels.iter().map(|channel| channel.keys.len()).collect::<Vec<_>>();
    assert_eq!(keys(&doc), [2, 2, 1]);
    assert!((at(&mut doc, 11.0)[1] - 5.0).abs() < 1e-4);
    moved["value"][0] = json!(9);
    set_key(&mut doc, moved);
    assert_eq!(keys(&doc), [3, 2, 1], "an axis given a new value gets its key");
    assert!((at(&mut doc, 11.0)[0] - 9.0).abs() < 1e-4);
}

#[test]
fn writing_back_a_key_keeps_each_axis_its_interpolation() {
    use kition_scene_model::Interpolation::{Constant, Linear};

    let mut doc = SceneDocument::create("Key.kscene", 640, 360).unwrap();
    for (frame, z) in [(1, 0), (11, 2)] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, z] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].as_u64().unwrap();
    run(&mut doc, "graph.setInterpolation", json!({ "id": cube, "property": "location", "index": 1, "frame": 1, "interpolation": "constant" }));
    let first = |doc: &SceneDocument| doc.scene().animation.channels.iter().map(|channel| channel.keys[0].interpolation).collect::<Vec<_>>();
    assert_eq!(first(&doc), [Linear, Constant, Linear]);
    let mut key = read_key(&doc, 1.0);
    key["value"][2] = json!(1);
    set_key(&mut doc, key.clone());
    assert_eq!(first(&doc), [Linear, Constant, Linear], "the shown interpolation spread to an axis with its own");
    assert!((at(&mut doc, 6.0)[2] - 1.5).abs() < 1e-4);
    key["interpolation"] = json!("constant");
    set_key(&mut doc, key);
    assert_eq!(first(&doc), [Constant, Constant, Constant], "another one is for the whole key");
}
