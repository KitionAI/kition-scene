//! Constraints and weight paint through commands, as the agent and the editor drive them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::tools::{KitTools, PointerAction, PointerButton, ToolMods, ToolPointer};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn object<'a>(inspected: &'a Value, name: &str) -> &'a Value {
    inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}"))
}

fn world(doc: &SceneDocument, name: &str) -> [f64; 3] {
    let inspected = doc.inspect().unwrap();
    let at = &object(&inspected, name)["worldLocation"];
    [at[0].as_f64().unwrap(), at[1].as_f64().unwrap(), at[2].as_f64().unwrap()]
}

#[test]
fn constraints_on_objects() {
    let mut doc = SceneDocument::create("C.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [3, 4, 0] }));
    // The camera tracks the goal.
    let added = run(&mut doc, "constraint.add", json!({ "object": "Camera", "kind": "trackTo", "target": "Goal" }));
    assert_eq!(added["name"], "Track To");
    let camera = object(&doc.inspect().unwrap(), "Camera").clone();
    let reopened = SceneDocument::open("C.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(object(&reopened.inspect().unwrap(), "Camera")["constraints"], camera["constraints"], "constraints survive saving");
    assert_eq!(camera["constraints"][0]["target"], json!({ "object": object(&doc.inspect().unwrap(), "Goal")["id"] }));
    assert_eq!(camera["constraints"][0]["trackAxis"], "-z");
    // A cycle is refused, and leaves the scene as it was.
    let before = doc.save_file(None).unwrap();
    assert!(doc.execute("constraint.add", json!({ "object": "Goal", "kind": "dampedTrack", "target": "Camera" })).is_err());
    assert!(doc.execute("constraint.add", json!({ "object": "Goal", "kind": "trackTo", "target": "Goal" })).is_err());
    assert!(doc.execute("constraint.add", json!({ "object": "Goal", "kind": "ik", "target": "Camera" })).is_err());
    assert_eq!(doc.save_file(None).unwrap(), before);

    // Child Of keeps the cube where it is, then carries it.
    let start = world(&doc, "Cube");
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "childOf", "target": "Goal" }));
    let kept = world(&doc, "Cube");
    assert!(start.iter().zip(kept).all(|(a, b)| (a - b).abs() < 1e-4), "{start:?} {kept:?}");
    run(&mut doc, "object.transform", json!({ "objects": "Goal", "location": [3, 4, 2] }));
    assert!((world(&doc, "Cube")[2] - (start[2] + 2.0)).abs() < 1e-4);
    // Influence, then apply: the cube keeps the place the constraint gave it.
    run(&mut doc, "constraint.set", json!({ "object": "Cube", "index": 0, "influence": 0.5 }));
    assert!((world(&doc, "Cube")[2] - (start[2] + 1.0)).abs() < 1e-3);
    let carried = world(&doc, "Cube");
    run(&mut doc, "constraint.apply", json!({ "object": "Cube", "index": 0 }));
    assert!(object(&doc.inspect().unwrap(), "Cube").get("constraints").is_none());
    assert!(world(&doc, "Cube").iter().zip(carried).all(|(a, b)| (a - b).abs() < 1e-3));
    // Undo brings the constraint back; the file keeps the camera's.
    run(&mut doc, "edit.undo", json!({}));
    assert!(object(&doc.inspect().unwrap(), "Cube")["constraints"].is_array());
    let bytes = doc.save_file(None).unwrap();
    let back = SceneDocument::open("C.kscene", &bytes).unwrap();
    assert_eq!(object(&back.inspect().unwrap(), "Camera")["constraints"][0]["kind"], "trackTo");
}

#[test]
fn bone_rename_keeps_constraint_targets() {
    let mut doc = SceneDocument::create("Rename.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig", "location": [3, 0, 0] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Other" }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Rig", "targetBone": "Bone" }));
    // Both rigs have a bone called Bone. Only the first target should change.
    run(
        &mut doc,
        "constraint.add",
        json!({
            "object": "Cube", "kind": "armature",
            "targets": [{ "object": "Rig", "bone": "Bone", "weight": 0.25 }, { "object": "Other", "bone": "Bone", "weight": 0.75 }]
        }),
    );
    run(&mut doc, "constraint.set", json!({ "object": "Cube", "index": 1, "enabled": false }));
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Other", "bone": "Bone", "kind": "ik", "chain": 1, "target": "Camera", "pole": "Rig", "poleBone": "Bone" }),
    );
    let before = world(&doc, "Cube");
    assert!((before[0] - 3.0).abs() < 1e-4, "Copy Location starts at the target bone");
    run(&mut doc, "bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" }));
    assert_eq!(world(&doc, "Cube"), before, "renaming the target bone must keep Copy Location active");
    let back = SceneDocument::open("Rename.kscene", &doc.save_file(None).unwrap()).unwrap();
    let inspected = back.inspect().unwrap();
    let stack = &object(&inspected, "Cube")["constraints"];
    assert_eq!(stack[0]["target"]["bone"], "Root");
    assert_eq!(stack[1]["targets"][0]["bone"], "Root");
    assert_eq!(stack[1]["targets"][1]["bone"], "Bone");
    assert_eq!(object(&inspected, "Other")["boneConstraints"]["Bone"][0]["pole"]["bone"], "Root");
}

#[test]
fn bone_rename_keeps_driver_sources() {
    let mut doc = SceneDocument::create("Driven.kscene", 320, 180).unwrap();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig", "location": [3, 0, 0] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Other" }));
    run(
        &mut doc,
        "driver.add",
        json!({
            "object": "Cube", "property": "location", "index": 0, "expression": "x + gap + offset",
            "variables": [
                { "name": "x", "kind": "transform", "target": { "object": "Rig", "bone": "Bone" }, "channel": "location", "axis": 0 },
                { "name": "gap", "kind": "distance", "a": { "object": "Other", "bone": "Bone" }, "b": { "object": "Rig", "bone": "Bone" } },
                { "name": "offset", "kind": "singleProperty", "target": "Rig", "property": "boneLocation", "index": 0, "path": "Bone" }
            ]
        }),
    );
    assert!((world(&doc, "Cube")[0] - 6.0).abs() < 1e-4);
    run(&mut doc, "bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" }));
    let inspected = doc.inspect().unwrap();
    let vars = &inspected["animation"]["drivers"][0]["variables"];
    assert_eq!(vars[0]["target"]["bone"], "Root", "the driver must follow the renamed bone");
    assert_eq!(vars[1]["a"]["bone"], "Bone");
    assert_eq!(vars[1]["b"]["bone"], "Root");
    assert_eq!(vars[2]["path"], "Root");
    let mut back = SceneDocument::open("Driven.kscene", &doc.save_file(None).unwrap()).unwrap();
    run(&mut back, "object.transform", json!({ "objects": "Rig", "location": [5, 0, 0] }));
    assert!((world(&back, "Cube")[0] - 10.0).abs() < 1e-4);
}

#[test]
fn bone_rename_keeps_keying_set_paths() {
    let mut doc = SceneDocument::create("Keys.kscene", 320, 180).unwrap();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "keyingSet.new", json!({ "name": "Pose" }));
    run(&mut doc, "keyingSet.addPaths", json!({ "objects": "Rig", "bones": ["Bone"], "properties": ["boneRotation"] }));
    let result = doc.execute("bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" }));
    assert!(result.is_ok(), "a keying set must not block the rename: {result:?}");
    let back = SceneDocument::open("Keys.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(back.inspect().unwrap()["animation"]["keyingSets"]["sets"][0]["paths"][0]["path"], "Root", "stale keying path");
}

#[test]
fn ik_on_a_bone_through_commands() {
    let mut doc = SceneDocument::create("Ik.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addArmature", json!({}));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    run(&mut doc, "bone.extrude", json!({ "tail": [0, 0.2, 2] }));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [0, 0.6, 1.4] }));
    run(&mut doc, "mode.pose", json!({ "object": "Armature" }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone.001" }));
    let added = run(&mut doc, "constraint.add", json!({ "kind": "ik", "target": "Goal", "chain": 2 }));
    assert_eq!(added["bone"], "Bone.001");
    let inspected = doc.inspect().unwrap();
    assert_eq!(object(&inspected, "Armature")["boneConstraints"]["Bone.001"][0]["kind"], "ik");
    // An IK target inside its own chain is refused.
    assert!(
        doc.execute("constraint.add", json!({ "object": "Armature", "bone": "Bone", "kind": "ik", "target": "Armature", "targetBone": "Bone.001" }))
            .is_err()
    );
    run(&mut doc, "mode.pose", json!({ "on": false }));
}

#[test]
fn weight_paint_paints_strokes_one_step_each() {
    let mut doc = SceneDocument::create("W.kscene", 1280, 720).unwrap();
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "mode.weightPaint", json!({}));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "weightPaint");
    run(&mut doc, "paint.group", json!({ "name": "Glow" }));
    run(&mut doc, "paint.brush", json!({ "radius": 400, "falloff": "constant", "weight": 0.75 }));
    // A stroke over the middle of the view, where the cube is.
    let (w, h) = (doc.width() as f64, doc.height() as f64);
    let event = |action, x: f64, y: f64| ToolPointer {
        action,
        x,
        y,
        mods: ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: PointerButton::default(),
        clicks: 1,
    };
    doc.pointer(&event(PointerAction::Down, w / 2.0, h / 2.0)).unwrap();
    doc.pointer(&event(PointerAction::Drag, w / 2.0 + 10.0, h / 2.0)).unwrap();
    doc.pointer(&event(PointerAction::Up, w / 2.0 + 10.0, h / 2.0)).unwrap();
    let inspected = doc.inspect().unwrap();
    let groups = object(&inspected, "Cube")["vertexGroups"].as_array().unwrap().clone();
    assert_eq!(groups[0]["name"], "Glow");
    assert_eq!(inspected["undo"], "Paint Weights");
    // The weights survive saving and reopening.
    let reopened = SceneDocument::open("W.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(object(&reopened.inspect().unwrap(), "Cube")["vertexGroups"], Value::Array(groups.clone()));
    // Agents set weights exactly, and normalise.
    run(&mut doc, "paint.vertices", json!({ "group": "Other", "vertices": [0, 1], "weight": 0.75 }));
    run(&mut doc, "paint.normalizeAll", json!({ "lockActive": false }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.undo", json!({}));
    assert!(object(&doc.inspect().unwrap(), "Cube").get("vertexGroups").is_none_or(|groups| groups.as_array().unwrap().is_empty()));
    // Leaving the mode by another mode switch.
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "edit");
}

fn keying_set_with_two_rigs() -> SceneDocument {
    let mut doc = SceneDocument::create("Pose.kscene", 320, 180).unwrap();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addArmature", json!({ "name": "Other" }));
    run(&mut doc, "keyingSet.new", json!({ "name": "Pose" }));
    run(&mut doc, "keyingSet.addPaths", json!({ "objects": ["Rig", "Other"], "bones": ["Bone"], "properties": ["boneRotation"] }));
    run(&mut doc, "keyingSet.addPaths", json!({ "objects": "Rig", "properties": ["location"] }));
    run(&mut doc, "mode.armature", json!({ "object": "Rig" }));
    run(&mut doc, "bone.add", json!({ "name": "Tip", "head": [2, 0, 0] }));
    doc
}

#[test]
fn bone_keying_paths_release_only_the_deleted_bone() {
    let mut doc = keying_set_with_two_rigs();
    let paths = |d: &SceneDocument| d.scene().animation.keying_sets.sets[0].paths.clone();
    let original = paths(&doc);
    assert_eq!(original.len(), 3);
    let rig = doc.scene().object_named("Rig").unwrap().id;
    let mut remaining = original.clone();
    remaining.retain(|path| path.target != rig || path.path != "Bone");
    assert_eq!(remaining.len(), 2);
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    let result = doc.execute("edit.delete", json!({}));
    assert!(result.is_ok(), "a keying set blocked bone deletion: {result:?}");
    assert_eq!(paths(&doc), remaining, "a keying set kept a deleted bone");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(paths(&doc), original);
    run(&mut doc, "edit.redo", json!({}));
    let back = SceneDocument::open("Pose.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(paths(&back), remaining);
}

#[test]
fn bone_keying_paths_guard_only_the_affected_selection() {
    let mut doc = keying_set_with_two_rigs();
    let holds = |doc: &SceneDocument, command, params: Value| {
        let under = doc.under(command, &params).unwrap().unwrap();
        under.premises.iter().any(|p| p.id == "scene" && p.fields.as_ref().is_some_and(|fields| fields.iter().any(|field| field == "keyingSets")))
    };
    run(&mut doc, "bone.select", json!({ "bones": "Tip" }));
    assert!(!holds(&doc, "edit.delete", json!({})));
    assert!(!holds(&doc, "bone.set", json!({ "name": "End" })));
    run(&mut doc, "bone.select", json!({ "bones": ["Bone", "Tip"] }));
    assert!(holds(&doc, "edit.delete", json!({})), "the delete guard did not include the affected keying set");
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    assert!(!holds(&doc, "bone.set", json!({ "name": " Bone " })));
    assert!(holds(&doc, "bone.set", json!({ "name": "Root" })), "the rename guard missed the keying set");
}

#[test]
fn a_bone_rename_holds_what_it_rewrites_elsewhere() {
    let mut doc = SceneDocument::create("Users.kscene", 320, 180).unwrap();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addArmature", json!({ "name": "Other" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Free" }));
    let tracked = json!({ "object": "Rig", "bone": "Bone" });
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": tracked }));
    run(&mut doc, "constraint.add", json!({ "object": "Free", "kind": "copyLocation", "target": { "object": "Other", "bone": "Bone" } }));
    run(&mut doc, "constraint.add", json!({ "object": "Other", "bone": "Bone", "kind": "copyRotation", "target": tracked }));
    let turned = json!([{ "name": "x", "kind": "transform", "target": tracked, "channel": "location", "axis": 0 }]);
    run(&mut doc, "driver.add", json!({ "object": "Light", "property": "power", "expression": "x + 10", "variables": turned }));
    let id = |name: &str| json!(format!("object:{}", doc.scene().object_named(name).unwrap().id));
    let held = |params: Value, name: &str| {
        let under = doc.under("bone.set", &params).unwrap().unwrap();
        under.premises.into_iter().find(|p| p.id == id(name)).map(|p| p.fields.unwrap_or_default()).unwrap_or_default()
    };
    let rename = json!({ "object": "Rig", "bone": "Bone", "name": "Root" });
    let has = |fields: Vec<String>, field: &str| fields.iter().any(|held| held == field);
    assert!(has(held(rename.clone(), "Cube"), "constraints"), "the rename rewrites the cube's target");
    assert!(!held(rename.clone(), "Other").is_empty(), "the rename rewrites a bone constraint of Other");
    assert!(has(held(rename.clone(), "Light"), "animation"), "the rename rewrites the light's driver");
    assert!(held(rename, "Free").is_empty(), "Free follows another armature's bone");
    // Nothing of theirs is rewritten when the bone keeps its name.
    let roll = json!({ "object": "Rig", "bone": "Bone", "roll": 10 });
    for name in ["Cube", "Other", "Light", "Free"] {
        assert!(held(roll.clone(), name).is_empty(), "{name}");
    }
}

#[test]
fn a_bone_edit_reserves_the_keying_sets_it_changes_and_no_others() {
    let mut doc = keying_set_with_two_rigs();
    run(&mut doc, "keyingSet.new", json!({ "name": "Root" }));
    run(&mut doc, "keyingSet.addPaths", json!({ "objects": "Other", "bones": ["Bone"], "properties": ["boneRotation"] }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    let sets = |command: &str, params: Value| {
        let scopes = doc.lease_scopes(command, &params).unwrap();
        scopes.as_array().unwrap().iter().filter(|scope| scope["page"] == "scene.keyingSets").cloned().collect::<Vec<_>>()
    };
    let named = |name: &str| sets("keyingSet.remove", json!({ "name": name }));
    let (pose, root) = (named("Pose"), named("Root"));
    assert!(pose.len() == 1 && pose[0]["type"] == "object" && root.len() == 1 && pose != root, "{pose:?} {root:?}");
    // `name` is the bone's new name here, not the set called Root.
    assert_eq!(sets("bone.set", json!({ "object": "Rig", "bone": "Bone", "name": "Root" })), pose);
    assert_eq!(sets("edit.delete", json!({})), pose);
    let both = sets("bone.set", json!({ "object": "Other", "bone": "Bone", "name": "End" }));
    assert!(both.len() == 2 && both.contains(&pose[0]) && both.contains(&root[0]), "{both:?}");
    assert!(sets("bone.set", json!({ "object": "Rig", "bone": "Bone", "roll": 10 })).is_empty());
}
