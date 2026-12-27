//! Rigging through commands, as the agent and the editor's menus drive it: an armature built in
//! edit mode, a column parented with automatic weights, a keyed pose, shape keys, and the file
//! keeping all of it.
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

fn rigged() -> SceneDocument {
    let mut doc = SceneDocument::create("Rig.kscene", 1280, 720).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addCylinder", json!({ "name": "Column", "vertices": 8, "radius": 0.2, "depth": 2, "location": [0, 0, 1] }));
    run(&mut doc, "object.addArmature", json!({}));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    run(&mut doc, "bone.extrude", json!({}));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "select.objects", json!({ "objects": ["Column", "Armature"] }));
    run(&mut doc, "object.parentArmature", json!({ "weights": "automatic" }));
    doc
}

#[test]
fn an_armature_is_built_bound_and_posed() {
    let mut doc = rigged();
    let inspected = doc.inspect().unwrap();
    let bones = object(&inspected, "Armature")["armature"]["bones"].as_array().unwrap().clone();
    assert_eq!(bones.len(), 2);
    assert_eq!(bones[1]["name"], "Bone.001");
    assert_eq!(bones[1]["parent"], "Bone");
    assert_eq!(bones[1]["connected"], true);
    assert_eq!(bones[1]["tail"], json!([0.0, 0.0, 2.0]));
    let column = object(&inspected, "Column");
    assert_eq!(column["parent"], object(&inspected, "Armature")["id"]);
    assert_eq!(column["modifiers"][0]["kind"], "armature");
    assert_eq!(column["vertexGroups"].as_array().unwrap().len(), 2);

    // Pose the upper bone and key it on two frames.
    run(&mut doc, "mode.pose", json!({ "object": "Armature" }));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "pose");
    run(&mut doc, "bone.select", json!({ "bones": "Bone.001" }));
    run(&mut doc, "pose.insertKey", json!({ "frame": 1 }));
    run(&mut doc, "pose.set", json!({ "rotation": [90, 0, 0] }));
    run(&mut doc, "pose.insertKey", json!({ "frame": 21 }));
    let channels = doc.inspect().unwrap()["animation"]["channels"].as_array().unwrap().clone();
    assert_eq!(channels.iter().filter(|channel| channel["path"] == "Bone.001").count(), 9);
    let posed_top = |doc: &mut SceneDocument, frame: i32| {
        run(doc, "frame.set", json!({ "frame": frame }));
        let dimensions = object(&doc.inspect().unwrap(), "Column")["dimensions"].clone();
        dimensions[1].as_f64().unwrap()
    };
    let rest = posed_top(&mut doc, 1);
    let bent = posed_top(&mut doc, 21);
    assert!(rest < 0.5 && bent > 0.8, "the column bends along Y: {rest} then {bent}");
    // Keying in pose mode does not reach the object-level keys; object commands wait.
    assert!(doc.execute("animation.insertKey", json!({})).is_err());
    assert!(doc.execute("object.addCube", json!({})).is_err());
    run(&mut doc, "mode.pose", json!({ "on": false }));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "object");

    // The file keeps the bones, pose keys, groups, and modifier.
    let bytes = doc.save_file(None).unwrap();
    let mut back = SceneDocument::open("Rig.kscene", &bytes).unwrap();
    assert_eq!(back.save_file(None).unwrap(), bytes);
    run(&mut back, "frame.set", json!({ "frame": 21 }));
    assert!(object(&back.inspect().unwrap(), "Column")["dimensions"][1].as_f64().unwrap() > 0.8);
}

#[test]
fn duplicated_rig_bends_its_own_mesh_after_reopening() {
    let mut doc = rigged();
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Column", "Armature"], "offset": [3, 0, 0] }));
    run(&mut doc, "edit.undo", json!({}));
    assert!(doc.scene().object_named("Armature.001").is_none());
    run(&mut doc, "edit.redo", json!({}));
    let mut back = doc.reopen("Copies.kscene").unwrap();
    run(&mut back, "mode.pose", json!({ "object": "Armature.001" }));
    run(&mut back, "pose.set", json!({ "bones": "Bone.001", "rotation": [90, 0, 0] }));
    let inspected = back.inspect().unwrap();
    let width = |name| object(&inspected, name)["dimensions"][1].as_f64().unwrap();
    assert!(width("Column.001") > 0.8, "posing the copied rig left its column straight");
    assert!(width("Column") < 0.5);
}

#[test]
fn duplicated_rig_keeps_external_armature_modifiers() {
    let mut doc = rigged();
    run(&mut doc, "object.addArmature", json!({ "name": "External" }));
    run(&mut doc, "modifier.add", json!({ "object": "Column", "kind": "armature", "operand": "External" }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Armature", "Column"] }));
    let id = |name| doc.scene().object_named(name).unwrap().id;
    let original = doc.scene().object_named("Column").unwrap();
    let copy = doc.scene().object_named("Column.001").unwrap();
    assert_eq!(copy.parent, Some(id("Armature.001")));
    assert_eq!(copy.modifiers[0].kind.object(), copy.parent, "copied mesh still deforms with the original rig");
    assert_eq!(original.modifiers[0].kind.object(), Some(id("Armature")));
    assert_eq!(copy.modifiers[1].kind.object(), Some(id("External")));
    assert_eq!(original.modifiers[1].kind.object(), Some(id("External")));
}

#[test]
fn bones_are_edited_deleted_and_undone() {
    let mut doc = rigged();
    run(&mut doc, "select.objects", json!({ "objects": "Armature" }));
    run(&mut doc, "mode.armature", json!({}));
    run(&mut doc, "bone.set", json!({ "bone": "Bone.001", "name": "Upper", "roll": 30 }));
    let inspected = doc.inspect().unwrap();
    assert_eq!(object(&inspected, "Armature")["armature"]["bones"][1]["roll"], 30.0);
    // The column's group follows the bone's new name.
    let groups: Vec<String> =
        object(&inspected, "Column")["vertexGroups"].as_array().unwrap().iter().map(|group| group["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(groups, ["Bone", "Upper"]);
    run(&mut doc, "bone.select", json!({ "bones": "Upper" }));
    run(&mut doc, "edit.duplicate", json!({}));
    assert_eq!(object(&doc.inspect().unwrap(), "Armature")["armature"]["bones"].as_array().unwrap().len(), 3);
    run(&mut doc, "edit.delete", json!({}));
    assert_eq!(object(&doc.inspect().unwrap(), "Armature")["armature"]["bones"].as_array().unwrap().len(), 2);
    // Undo brings the copy back; the armature object itself was never touched.
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc.inspect().unwrap(), "Armature")["armature"]["bones"].as_array().unwrap().len(), 3);
    assert!(doc.execute("bone.set", json!({ "bone": "Upper", "parent": "Nope" })).is_err());
    assert!(doc.execute("bone.add", json!({ "head": [0, 0, 0], "tail": [0, 0, 0] })).is_err(), "a bone without length is refused");
}

#[test]
fn shared_joint_moves_once_when_two_connected_children_move() {
    let mut doc = SceneDocument::create("Fork.kscene", 800, 600).unwrap();
    run(&mut doc, "object.addArmature", json!({}));
    run(&mut doc, "mode.armature", json!({}));
    for (name, x) in [("Left", -1), ("Right", 1), ("Middle", 0)] {
        run(&mut doc, "bone.add", json!({ "name": name, "tail": [x, 0, 2], "parent": "Bone", "connected": true }));
    }
    run(&mut doc, "bone.select", json!({ "bones": ["Left", "Right"] }));
    let bones = |doc: &SceneDocument| object(&doc.inspect().unwrap(), "Armature")["armature"]["bones"].clone();
    let before = bones(&doc);
    run(&mut doc, "modal.begin", json!({ "kind": "move" }));
    for key in ["x", "2"] {
        run(&mut doc, "modal.key", json!({ "key": key }));
    }
    run(&mut doc, "modal.confirm", json!({}));

    let moved = bones(&doc);
    assert_eq!(moved[0]["head"], before[0]["head"]);
    assert_eq!(moved[0]["tail"], json!([2.0, 0.0, 1.0]), "the shared joint moves two metres");
    for child in 1..=3 {
        assert_eq!(moved[child]["head"], moved[0]["tail"]);
    }
    assert_eq!(moved[1]["tail"], json!([1.0, 0.0, 2.0]));
    assert_eq!(moved[2]["tail"], json!([3.0, 0.0, 2.0]));
    assert_eq!(moved[3]["tail"], before[3]["tail"]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(bones(&doc), before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(bones(&doc), moved);
}

#[test]
fn the_pose_tool_rotates_a_bone_in_one_step() {
    let mut doc = rigged();
    run(&mut doc, "view.resize", json!({ "width": 640, "height": 480 }));
    run(&mut doc, "view.front", json!({}));
    run(&mut doc, "view.frameAll", json!({}));
    run(&mut doc, "mode.pose", json!({ "object": "Armature" }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone.001" }));
    doc.select_tool("rotate", 1.0).unwrap();
    let undo_before = doc.inspect().unwrap()["undo"].clone();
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
    doc.pointer(&event(PointerAction::Down, 420.0, 240.0)).unwrap();
    doc.pointer(&event(PointerAction::Drag, 400.0, 160.0)).unwrap();
    doc.pointer(&event(PointerAction::Up, 400.0, 160.0)).unwrap();
    let inspected = doc.inspect().unwrap();
    let rotation = object(&inspected, "Armature")["armature"]["bones"][1]["pose"]["rotation"].clone();
    assert!(rotation.as_array().unwrap().iter().any(|angle| angle.as_f64().unwrap().abs() > 5.0), "{rotation}");
    assert_ne!(inspected["undo"], undo_before);
    run(&mut doc, "edit.undo", json!({}));
    let rotation = object(&doc.inspect().unwrap(), "Armature")["armature"]["bones"][1]["pose"]["rotation"].clone();
    assert_eq!(rotation, json!([0.0, 0.0, 0.0]));
}

#[test]
fn shape_keys_and_vertex_groups() {
    let mut doc = SceneDocument::create("Shapes.kscene", 1280, 720).unwrap();
    run(&mut doc, "shapeKey.add", json!({ "object": "Cube", "name": "Tall" }));
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "shapeKey.offset", json!({ "name": "Tall", "offset": [0, 0, 1] }));
    run(&mut doc, "vertexGroup.assign", json!({ "name": "Top", "weight": 0.5 }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    run(&mut doc, "shapeKey.set", json!({ "object": "Cube", "name": "Tall", "value": 1 }));
    let cube = object(&doc.inspect().unwrap(), "Cube").clone();
    assert_eq!(cube["dimensions"][2], 3.0);
    assert_eq!(cube["vertexGroups"][0], json!({ "name": "Top", "vertices": 4 }));
    run(&mut doc, "shapeKey.insertKey", json!({ "object": "Cube", "name": "Tall", "frame": 10 }));
    run(&mut doc, "shapeKey.set", json!({ "object": "Cube", "name": "Tall", "value": 0 }));
    run(&mut doc, "shapeKey.insertKey", json!({ "object": "Cube", "name": "Tall", "frame": 1 }));
    run(&mut doc, "frame.set", json!({ "frame": 10 }));
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["dimensions"][2], 3.0);
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["dimensions"][2], 2.0);
    // Shape keys and groups survive an edit that adds vertices.
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.extrude", json!({ "distance": 1 }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let cube = object(&doc.inspect().unwrap(), "Cube").clone();
    assert_eq!(cube["mesh"]["vertices"], 12);
    assert_eq!(cube["vertexGroups"][0]["vertices"], 8);
    run(&mut doc, "shapeKey.remove", json!({ "object": "Cube", "name": "Tall" }));
    assert!(doc.inspect().unwrap()["animation"]["channels"].as_array().unwrap().is_empty(), "the key's channel went with it");
    assert!(doc.execute("shapeKey.add", json!({ "object": "Cube", "offsets": [[0, 0, 1]] })).is_err());
}

#[test]
fn the_graph_editor_moves_retimes_and_deletes_keys() {
    let mut doc = SceneDocument::create("Graph.kscene", 1280, 720).unwrap();
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 21 }));
    let cube = object(&doc.inspect().unwrap(), "Cube")["id"].clone();
    run(&mut doc, "graph.moveKey", json!({ "id": cube, "property": "location", "index": 0, "frame": 21, "toFrame": 11, "value": 2 }));
    run(&mut doc, "graph.setInterpolation", json!({ "id": cube, "property": "location", "index": 0, "frame": 1, "interpolation": "linear" }));
    run(&mut doc, "frame.set", json!({ "frame": 6 }));
    assert_eq!(object(&doc.inspect().unwrap(), "Cube")["location"][0], 1.0);
    assert!(doc.execute("graph.moveKey", json!({ "id": cube, "property": "location", "frame": 11, "toFrame": 1 })).is_err(), "frames stay distinct");
    run(&mut doc, "graph.deleteKey", json!({ "id": cube, "property": "location", "index": 0, "frame": 11 }));
    let channels = doc.inspect().unwrap()["animation"]["channels"].clone();
    assert_eq!(channels[0]["keys"].as_array().unwrap().len(), 1);
}

fn close_shape_keys() -> (SceneDocument, Value) {
    let mut doc = SceneDocument::create("Graph.kscene", 320, 180).unwrap();
    run(&mut doc, "shapeKey.add", json!({ "object": "Cube", "name": "Tall" }));
    for (frame, value) in [(10.0, 0.25), (10.0005, 0.75)] {
        run(&mut doc, "shapeKey.set", json!({ "object": "Cube", "name": "Tall", "value": value }));
        run(&mut doc, "shapeKey.insertKey", json!({ "object": "Cube", "name": "Tall", "frame": frame }));
    }
    let info = doc.inspect().unwrap();
    let channel = &info["animation"]["channels"][0];
    assert_eq!(channel["keys"].as_array().unwrap().len(), 2);
    let frame = &channel["keys"][1]["frame"];
    let picked = json!({ "id": channel["object"], "property": channel["property"], "path": channel["path"], "frame": frame });
    (doc, picked)
}

#[test]
fn graph_subframe_interpolation_and_delete_pick_the_second_shape_key() {
    let (mut doc, picked) = close_shape_keys();
    let mut edit = picked.clone();
    edit["interpolation"] = json!("constant");
    run(&mut doc, "graph.setInterpolation", edit);
    let keys = &doc.scene().animation.channels[0].keys;
    assert_eq!(keys[1].interpolation, kition_scene_model::Interpolation::Constant, "edited the neighbouring shape key");
    assert_eq!(keys[0].interpolation, kition_scene_model::Interpolation::Bezier);
    run(&mut doc, "graph.deleteKey", picked);
    assert_eq!(doc.scene().animation.channels[0].keys[0].value, 0.25);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(doc.scene().animation.channels[0].keys[1].value, 0.75);
    run(&mut doc, "edit.redo", json!({}));
    let reopened = SceneDocument::open("Graph.kscene", &doc.save_file(None).unwrap()).unwrap();
    let keys = &reopened.scene().animation.channels[0].keys;
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].frame, keys[0].value), (10.0, 0.25));
}

#[test]
fn graph_subframe_move_keeps_the_requested_time_and_protects_the_neighbour() {
    let (mut doc, mut picked) = close_shape_keys();
    picked["toFrame"] = json!(10.00075);
    picked["value"] = json!(0.5);
    doc.execute("graph.moveKey", picked.clone()).expect("a distinct subframe should be allowed");
    let keys = &doc.scene().animation.channels[0].keys;
    assert_eq!((keys[0].frame, keys[0].value), (10.0, 0.25));
    assert_eq!((keys[1].frame, keys[1].value), (10.00075, 0.5));
    picked["frame"] = json!(10.00075);
    for to in [10.0, 10.00005] {
        picked["toFrame"] = json!(to);
        assert!(doc.execute("graph.moveKey", picked.clone()).is_err());
    }
    assert_eq!(doc.scene().animation.channels[0].keys.len(), 2);
}

#[test]
fn pose_shape_capture_is_editable_and_survives_reopening() {
    let mut doc = rigged();
    run(&mut doc, "object.addCylinder", json!({"name":"Sculpt","vertices":8,"radius":0.3,"depth":2}));
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[45,0,0]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    let original = object(&doc.inspect().unwrap(), "Column").clone();
    for bad in [
        json!({"object":"Column","space":"pose"}),
        json!({"object":"Column","space":"pose","from":"Sculpt","offsets":[]}),
        json!({"object":"Column","space":"other","from":"Sculpt"}),
        json!({"object":"Sculpt","space":"pose","from":"Column"}),
    ] {
        assert!(doc.execute("shapeKey.add", bad).is_err());
        assert_eq!(object(&doc.inspect().unwrap(), "Column"), &original);
    }
    let result = run(&mut doc, "shapeKey.add", json!({"object":"Column","space":"pose","from":"Sculpt","name":"Flex"}));
    assert_eq!(result["shapeKey"], "Flex");
    assert_eq!(object(&doc.inspect().unwrap(), "Column")["shapeKeys"][0]["value"], 0.0);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc.inspect().unwrap(), "Column"), &original);
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "shapeKey.set", json!({"object":"Column","name":"Flex","value":1}));
    let reopened = doc.reopen("Pose.kscene").unwrap();
    let target = reopened.scene().object_named("Sculpt").unwrap().mesh().unwrap();
    let actual = reopened.scene().object_named("Column").unwrap().evaluated_mesh(reopened.scene()).unwrap();
    assert_eq!(actual.positions.len(), target.positions.len());
    for (got, want) in actual.positions.iter().zip(&target.positions) {
        assert!(got.distance(*want) < 1e-5);
    }
}

#[test]
fn bend_angle_drives_one_shape_survives_save_and_undo() {
    let mut doc = rigged();
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Elbow"}));
    let mut driver = json!({
        "object":"Column", "property":"shapeKey", "shapeKey":"Elbow",
        "expression":"smoothstep(30,90,degrees(bend))",
        "variables":[{"name":"bend","kind":"bendAngle","target":{"object":"Armature","bone":"Bone.001"}}]
    });
    for target in [
        json!({"object":"Column"}),
        json!({"object":"Armature"}),
        json!({"object":"Armature","bone":"Bone"}),
        json!({"object":"Armature","bone":"Missing"}),
    ] {
        let mut bad = driver.clone();
        bad["variables"][0]["target"] = target;
        assert!(doc.execute("driver.add", bad).is_err());
    }
    run(&mut doc, "driver.add", driver.clone());
    let value = |doc: &SceneDocument| object(&doc.inspect().unwrap(), "Column")["shapeKeys"][0]["value"].as_f64().unwrap();
    assert_eq!(value(&doc), 0.0);
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[60,0,0]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    assert!((value(&doc) - 0.5).abs() < 1e-4);
    let mut reopened = doc.reopen("Bend.kscene").unwrap();
    let variables = reopened.inspect().unwrap()["animation"]["drivers"][0]["variables"].clone();
    assert_eq!(variables[0]["kind"], "bendAngle");
    assert_eq!(variables[0]["target"]["bone"], "Bone.001");
    assert!((value(&reopened) - 0.5).abs() < 1e-4);
    driver["variables"] = variables;
    driver["expression"] = json!("smoothstep(90,60,degrees(bend))");
    run(&mut reopened, "driver.set", driver);
    assert!((value(&reopened) - 1.0).abs() < 1e-4);
    run(&mut reopened, "edit.undo", json!({}));
    assert!((value(&reopened) - 0.5).abs() < 1e-4);
}

#[test]
fn axis_distance_drives_a_shape_and_round_trips_two_bones() {
    let mut doc = rigged();
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Stretch"}));
    let mut driver = json!({
        "object":"Column","property":"shapeKey","shapeKey":"Stretch",
        "expression":"smoothstep(0,2,offset)",
        "variables":[{"name":"offset","kind":"axisDistance","a":{"object":"Armature","bone":"Bone"},"b":{"object":"Armature","bone":"Bone.001"},"axis":2}]
    });
    for axis in [json!(-1), json!(3), json!(0.25), json!("x"), Value::Null] {
        let mut bad = driver.clone();
        bad["variables"][0]["axis"] = axis;
        assert!(doc.execute("driver.add", bad).is_err());
    }
    for end in ["a", "b"] {
        let mut bad = driver.clone();
        bad["variables"][0][end]["bone"] = json!("Absent");
        assert!(doc.execute("driver.add", bad).is_err());
    }
    run(&mut doc, "driver.add", driver.clone());
    let value = |doc: &SceneDocument| object(&doc.inspect().unwrap(), "Column")["shapeKeys"][0]["value"].as_f64().unwrap();
    assert!((value(&doc) - 0.5).abs() < 1e-5);
    let mut reopened = doc.reopen("Offset.kscene").unwrap();
    let vars = reopened.inspect().unwrap()["animation"]["drivers"][0]["variables"].clone();
    assert_eq!(vars[0]["kind"], "axisDistance");
    assert_eq!(vars[0]["a"]["bone"], "Bone");
    assert_eq!(vars[0]["b"]["bone"], "Bone.001");
    assert_eq!(vars[0]["axis"], 2);
    driver["variables"] = vars;
    driver["expression"] = json!("smoothstep(1,0,offset)");
    run(&mut reopened, "driver.set", driver);
    assert!(value(&reopened).abs() < 1e-5);
    run(&mut reopened, "edit.undo", json!({}));
    assert!((value(&reopened) - 0.5).abs() < 1e-5);
    run(&mut reopened, "driver.remove", json!({"object":"Column","property":"shapeKey","shapeKey":"Stretch"}));
    assert!(reopened.inspect().unwrap()["animation"]["drivers"].as_array().unwrap().is_empty());
}

#[test]
fn pose_stack_commands_displace_in_posed_axes_and_undo_a_selection_edit() {
    use kition_scene_model::glam::Vec3;
    let mut doc = rigged();
    run(&mut doc, "modifier.add", json!({"object":"Column","kind":"armature","operand":"Armature","preserveVolume":true}));
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[45,0,0]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    let points = |doc: &SceneDocument| doc.scene().object_named("Column").unwrap().evaluated_mesh(doc.scene()).unwrap().positions;
    let original = points(&doc);
    let tip = original.len() - 1;
    let mut offsets = vec![[0.0, 0.0, 0.0]; original.len()];
    offsets[tip] = [0.0, 0.0, 0.02];
    assert!(doc.execute("shapeKey.add", json!({"object":"Column","name":"Fix","space":"pose","offsets":[[0,0,0]]})).is_err());
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Fix","space":"pose","offsets":offsets}));
    assert_eq!(original, points(&doc));
    run(&mut doc, "shapeKey.set", json!({"object":"Column","name":"Fix","value":0.5}));
    let mut expected = original;
    expected[tip].z += 0.01;
    let check = |doc: &SceneDocument, target: &[Vec3]| {
        let actual = points(doc);
        assert_eq!(actual.len(), target.len());
        for (got, want) in actual.iter().zip(target) {
            assert!(got.distance(*want) < 1e-5);
        }
    };
    check(&doc, &expected);
    assert!(doc.execute("shapeKey.offset", json!({"object":"Column","name":"Fix","space":"other","offset":[0,1,0],"vertices":[tip]})).is_err());
    check(&doc, &expected);
    run(&mut doc, "shapeKey.offset", json!({"object":"Column","name":"Fix","space":"pose","offset":[0,0.04,0],"vertices":[tip]}));
    let mut adjusted = expected.clone();
    adjusted[tip].y += 0.02;
    check(&doc, &adjusted);
    run(&mut doc, "edit.undo", json!({}));
    check(&doc, &expected);
    run(&mut doc, "edit.redo", json!({}));
    check(&doc.reopen("Stack.kscene").unwrap(), &adjusted);
    let result = run(&mut doc, "shapeKey.offset", json!({"object":"Column","name":"Fix","space":"pose","offset":[0,-0.04,0],"vertices":[tip,tip]}));
    assert_eq!(result["vertices"], 1);
    check(&doc, &expected);
}

#[test]
fn shape_falloff_follows_edges_in_edit_mode_and_rejects_bad_settings() {
    let mut doc = SceneDocument::create("Shape.kscene", 1280, 720).unwrap();
    run(&mut doc, "shapeKey.add", json!({"object":"Cube","name":"Pull"}));
    run(&mut doc, "select.objects", json!({"objects":"Cube"}));
    run(&mut doc, "mode.set", json!({"mode":"edit"}));
    run(&mut doc, "mesh.select", json!({"vertices":[0]}));
    let params = json!({"name":"Pull","offset":[0,0,0.4],"radius":4,"falloff":"linear"});
    let result = run(&mut doc, "shapeKey.offset", params.clone());
    // Cube edges are two metres long. Only the three edge neighbours follow.
    assert_eq!(result["vertices"], 4);
    let mesh = doc.scene().object_named("Cube").unwrap().mesh().unwrap().clone();
    let offsets = &mesh.shape_keys[0].offsets;
    assert_eq!(offsets[0].z, 0.4);
    assert_eq!(offsets.iter().filter(|v| v.z == 0.2).count(), 3);
    assert_eq!(offsets.iter().filter(|v| v.z == 0.).count(), 4);
    for (field, bad) in [("radius", json!(-1)), ("radius", json!(0)), ("radius", Value::Null), ("falloff", json!("bad")), ("connected", json!(5))] {
        let mut invalid = params.clone();
        invalid[field] = bad;
        assert!(doc.execute("shapeKey.offset", invalid).is_err());
        assert_eq!(doc.scene().object_named("Cube").unwrap().mesh().unwrap(), &mesh);
    }
    let result = run(&mut doc, "shapeKey.offset", json!({"name":"Pull","offset":[0,0,-0.1],"radius":4,"connected":false}));
    assert_eq!(result["vertices"], 8);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(doc.scene().object_named("Cube").unwrap().mesh().unwrap(), &mesh);
}

#[test]
fn shape_falloff_matches_the_skinned_surface_at_half_weight() {
    use kition_scene_model::glam::Vec3;
    let mut doc = rigged();
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[45,0,0],"scale":[1.5,1.5,1.5]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Pull"}));
    run(&mut doc, "shapeKey.set", json!({"object":"Column","name":"Pull","value":0.5}));
    let points = |doc: &SceneDocument| doc.scene().object_named("Column").unwrap().evaluated_mesh(doc.scene()).unwrap().positions;
    let before = points(&doc);
    let rest = &doc.scene().object_named("Column").unwrap().mesh().unwrap().positions;
    let tip = rest.iter().position(|p| p.z > 0.).unwrap();
    assert!(before.iter().zip(rest).any(|(p, r)| (p.distance(before[tip]) - r.distance(rest[tip])).abs() > 0.01));
    run(
        &mut doc,
        "shapeKey.offset",
        json!({"object":"Column","name":"Pull","space":"pose","vertices":[tip,tip],"offset":[0.04,0,0],"connected":false,"radius":1,"falloff":"linear"}),
    );
    let reopened = doc.reopen("Posed.kscene").unwrap();
    let after = points(&reopened);
    for (a, b) in before.iter().zip(&after) {
        let factor = (1. - a.distance(before[tip])).max(0.);
        assert!((*a + Vec3::X * (0.02 * factor)).distance(*b) < 1e-5);
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(points(&doc), before);
}

#[test]
fn shape_rotation_commands_compose_at_zero_weight_and_survive_undo_and_reopen() {
    use kition_scene_model::glam::Vec3;
    let mut doc = rigged();
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[25,0,0]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Curl"}));
    let points = |d: &SceneDocument| d.scene().object_named("Column").unwrap().evaluated_mesh(d.scene()).unwrap().positions;
    let before = points(&doc);
    let turn = json!({"object":"Column","name":"Curl","space":"pose","rotation":[90,0,0],"origin":[0,0.1,0],"vertices":[0,0]});
    for bad in [
        json!({"object":"Column","name":"Curl","origin":[0,0,0],"offset":[0,0,1],"vertices":[0]}),
        json!({"object":"Column","name":"Curl","rotation":[0,1],"vertices":[0]}),
        json!({"object":"Column","name":"Curl","vertices":[0]}),
    ] {
        assert!(doc.execute("shapeKey.offset", bad).is_err());
    }
    let reply = run(&mut doc, "shapeKey.offset", turn.clone());
    assert_eq!(reply["vertices"], 1);
    run(&mut doc, "shapeKey.offset", turn);
    assert_eq!(points(&doc), before);
    run(&mut doc, "shapeKey.set", json!({"object":"Column","name":"Curl","value":1}));
    let mut target = before.clone();
    target[0] = Vec3::new(before[0].x, 0.2 - before[0].y, -before[0].z);
    let actual = points(&doc.reopen("Turn.kscene").unwrap());
    for (got, expected) in actual.iter().zip(target) {
        assert!(got.distance(expected) < 1e-5);
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(points(&doc), before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(points(&doc), actual);
}

#[test]
fn shape_smoothing_commands_use_skinned_neighbours_and_persist_only_the_key() {
    use kition_scene_model::glam::Vec3;
    let mut doc = rigged();
    run(&mut doc, "mode.pose", json!({"object":"Armature"}));
    run(&mut doc, "pose.set", json!({"bones":"Bone.001","rotation":[40,0,0]}));
    run(&mut doc, "mode.pose", json!({"on":false}));
    run(&mut doc, "shapeKey.add", json!({"object":"Column","name":"Soft"}));
    let points = |d: &SceneDocument| d.scene().object_named("Column").unwrap().evaluated_mesh(d.scene()).unwrap().positions;
    let before = points(&doc);
    let mesh = doc.scene().object_named("Column").unwrap().mesh().unwrap().clone();
    for mut bad in [
        json!({"smoothing":-0.01}),
        json!({"smoothing":1.01}),
        json!({"iterations":2,"scale":[1,1,1]}),
        json!({"smoothing":0.5,"iterations":0}),
        json!({"smoothing":0.5,"iterations":33}),
        json!({"smoothing":0.5,"iterations":1.5}),
        json!({"scale":[1,2]}),
        json!({"smoothing":0.5,"origin":[0,0,0]}),
    ] {
        bad["object"] = json!("Column");
        bad["name"] = json!("Soft");
        bad["vertices"] = json!([0]);
        assert!(doc.execute("shapeKey.offset", bad).is_err());
        assert_eq!(doc.scene().object_named("Column").unwrap().mesh().unwrap(), &mesh);
    }
    let edges = mesh.edges();
    let i = before.iter().enumerate().max_by(|(_, a), (_, b)| a.z.total_cmp(&b.z)).unwrap().0;
    let neighbours: Vec<_> = edges
        .into_iter()
        .filter_map(|[a, b]| {
            if a as usize == i {
                Some(before[b as usize])
            } else if b as usize == i {
                Some(before[a as usize])
            } else {
                None
            }
        })
        .collect();
    assert!(neighbours.len() >= 2);
    let mean = neighbours.iter().copied().sum::<Vec3>() / neighbours.len() as f32;
    let reply = run(&mut doc, "shapeKey.offset", json!({"object":"Column","name":"Soft","vertices":[i,i],"smoothing":0.5,"space":"pose"}));
    assert_eq!(reply["vertices"], 1);
    run(&mut doc, "shapeKey.offset", json!({"object":"Column","name":"Soft","vertices":[i],"space":"pose","scale":[1.2,0.8,1],"origin":[0,0,0]}));
    assert_eq!(points(&doc), before);
    run(&mut doc, "shapeKey.set", json!({"object":"Column","name":"Soft","value":1}));
    let mut target = before.clone();
    target[i] = before[i].lerp(mean, 0.5) * Vec3::new(1.2, 0.8, 1.);
    let reopened = doc.reopen("Soft.kscene").unwrap();
    assert_eq!(reopened.scene().object_named("Column").unwrap().mesh().unwrap().positions, mesh.positions);
    for (got, want) in points(&reopened).iter().zip(&target) {
        assert!(got.distance(*want) < 1e-5);
    }
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(points(&doc), before);
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(points(&doc), points(&reopened));
}

#[test]
fn a_key_moved_right_beside_another_late_in_the_timeline_goes_after_it() {
    let mut doc = SceneDocument::create("Late.kscene", 320, 180).unwrap();
    for (frame, x) in [(1500, 1), (1501, 2)] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [x, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    let id = doc.scene().object_named("Cube").unwrap().id;
    // The next frame there is after 1500.
    let beside = f64::from(1500.0_f32.next_up());
    run(&mut doc, "graph.moveKey", json!({ "id": id, "property": "location", "index": 0, "frame": 1501, "toFrame": beside, "value": 2 }));
    let keys: Vec<(f32, f32)> = doc.scene().animation.channels[0].keys.iter().map(|key| (key.frame, key.value)).collect();
    assert_eq!(keys, [(1500.0, 1.0), (1500.0_f32.next_up(), 2.0)], "the keys are out of order");
}
