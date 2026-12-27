//! Geometry nodes through commands, as the agent and the node editor drive them: a group made
//! on an object, nodes added, linked, set, moved, and removed, inputs exposed as the modifier's
//! settings, undo, diagnostics, and the file keeping it all.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn cube(doc: &SceneDocument) -> Value {
    let inspected = doc.inspect().unwrap();
    inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").cloned().unwrap()
}

fn evaluated(doc: &SceneDocument) -> (u64, u64) {
    let mesh = &cube(doc)["mesh"]["evaluated"];
    (mesh["vertices"].as_u64().unwrap(), mesh["faces"].as_u64().unwrap())
}

fn add(doc: &mut SceneDocument, kind: &str, values: Value) -> u64 {
    run(doc, "node.addNode", json!({ "kind": kind, "values": values }))["node"].as_u64().unwrap()
}

fn link(doc: &mut SceneDocument, from: u64, from_socket: &str, to: u64, to_socket: &str) {
    run(doc, "node.link", json!({ "from": from, "fromSocket": from_socket, "to": to, "toSocket": to_socket }));
}

#[test]
fn a_scatter_tree_is_built_saved_and_undone() {
    let mut doc = SceneDocument::create("Nodes.kscene", 1280, 720).unwrap();
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube" }));
    let (input, output) = (made["input"].as_u64().unwrap(), made["output"].as_u64().unwrap());
    assert_eq!(cube(&doc)["modifiers"][0]["kind"], "geometryNodes");
    assert_eq!(evaluated(&doc), (8, 6), "a new group passes the mesh through");
    // Grid → Distribute Points → Instance on Points (a small cube) → Realize, joined with the input.
    let grid = add(&mut doc, "meshGrid", json!({ "Size X": 4.0, "Size Y": 4.0 }));
    let scatter = add(&mut doc, "distributePointsOnFaces", json!({ "Density": 10.0 }));
    let small = add(&mut doc, "meshCube", json!({ "Size": [0.1, 0.1, 0.1] }));
    let instance = add(&mut doc, "instanceOnPoints", json!({}));
    let realize = add(&mut doc, "realizeInstances", json!({}));
    let join = add(&mut doc, "joinGeometry", json!({}));
    link(&mut doc, grid, "Mesh", scatter, "Mesh");
    link(&mut doc, scatter, "Points", instance, "Points");
    link(&mut doc, small, "Mesh", instance, "Instance");
    link(&mut doc, instance, "Instances", realize, "Geometry");
    link(&mut doc, realize, "Geometry", join, "Geometry");
    link(&mut doc, input, "Geometry", join, "Geometry");
    link(&mut doc, join, "Geometry", output, "Geometry");
    let (vertices, faces) = evaluated(&doc);
    assert_eq!((vertices - 8) % 8, 0);
    assert_eq!(faces - 6, (vertices - 8) / 8 * 6);
    assert!(vertices > 8 * 100);
    // Inspect shows the group with each node's shown sockets.
    let inspected = doc.inspect().unwrap();
    let group = &inspected["nodeGroups"][0];
    assert_eq!(group["nodes"].as_array().unwrap().len(), 8);
    assert_eq!(group["links"].as_array().unwrap().len(), 7);
    // A cycle and a mismatched link are refused.
    assert!(doc.execute("node.link", json!({ "from": join, "fromSocket": "Geometry", "to": instance, "toSocket": "Points" })).is_err());
    assert!(doc.execute("node.link", json!({ "from": scatter, "fromSocket": "Normal", "to": realize, "toSocket": "Geometry" })).is_err());
    // The file keeps the group, and the modifier still uses it.
    let bytes = doc.save_file(None).unwrap();
    let back = SceneDocument::open("Nodes.kscene", &bytes).unwrap();
    assert_eq!(evaluated(&back), (vertices, faces));
    // Removing the realize node unlinks it; undo puts both back.
    run(&mut doc, "node.removeNodes", json!({ "nodes": [realize] }));
    assert_eq!(evaluated(&doc), (8, 6));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(evaluated(&doc), (vertices, faces));
}

fn mesh_with_guide() -> (SceneDocument, Value) {
    let mut doc = SceneDocument::create("Nodes.kscene", 640, 360).unwrap();
    run(&mut doc, "object.addPlane", json!({ "name": "Guide" }));
    let id = doc.scene().object_named("Guide").unwrap().id;
    let group = run(&mut doc, "node.newGroup", json!({ "object": "Cube", "name": "Copy" }));
    run(&mut doc, "node.addInput", json!({ "group": "Copy", "name": "Source", "kind": "object", "default": id }));
    run(&mut doc, "node.addInput", json!({ "group": "Copy", "name": "Object", "kind": "float", "default": 0.5 }));
    let info = add(&mut doc, "objectInfo", json!({}));
    link(&mut doc, group["input"].as_u64().unwrap(), "Source", info, "Object");
    link(&mut doc, info, "Geometry", group["output"].as_u64().unwrap(), "Geometry");
    run(&mut doc, "modifier.set", json!({ "object": "Cube", "index": 0, "inputs": { "Source": id, "Object": id } }));
    assert_eq!(evaluated(&doc), (4, 1));
    (doc, group["group"].clone())
}

#[test]
fn duplicate_node_object_override_follows_the_copied_guide() {
    let (mut doc, _) = mesh_with_guide();
    let original = doc.scene().object_named("Guide").unwrap().id;
    let groups = doc.inspect().unwrap()["nodeGroups"].clone();
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Cube", "Guide"] }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = doc.reopen("Copied.kscene").unwrap();
    let guide = doc.scene().object_named("Guide.001").unwrap().id;
    let find =
        |doc: &SceneDocument, name: &str| doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|o| o["name"] == name).unwrap().clone();
    let copy = find(&doc, "Cube.001");
    assert_eq!(copy["modifiers"][0]["inputs"]["Source"], guide, "the copied modifier still reads the original guide");
    assert_eq!(copy["modifiers"][0]["inputs"]["Object"], original, "a number is not a reference");
    assert_eq!(cube(&doc)["modifiers"][0]["inputs"]["Source"], original);
    assert_eq!(doc.inspect().unwrap()["nodeGroups"], groups, "the shared group did not change");
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Cube"] }));
    assert_eq!(find(&doc, "Cube.002")["modifiers"][0]["inputs"]["Source"], original);
    run(&mut doc, "edit.delete", json!({ "objects": ["Guide"] }));
    assert_eq!(find(&doc, "Cube.001")["mesh"]["evaluated"]["vertices"], 4);
}

#[test]
fn duplicate_node_object_reads_its_socket_types() {
    let (doc, group) = mesh_with_guide();
    let group = json!(format!("nodeGroup:{group}"));
    let under = doc.under("edit.duplicate", &json!({ "objects": ["Cube", "Guide"] })).unwrap().unwrap();
    assert!(
        under.premises.iter().any(|p| p.id == group && p.fields.as_ref().is_some_and(|fields| fields.iter().any(|f| f == "inputs"))),
        "the copy must depend on the group input types"
    );
}

#[test]
fn group_inputs_are_the_modifiers_settings() {
    let mut doc = SceneDocument::create("Nodes.kscene", 1280, 720).unwrap();
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube", "name": "Lift" }));
    let (input, output) = (made["input"].as_u64().unwrap(), made["output"].as_u64().unwrap());
    run(&mut doc, "node.addInput", json!({ "group": "Lift", "name": "Height", "kind": "float", "default": 1.0 }));
    let combine = add(&mut doc, "combineXyz", json!({}));
    let transform = add(&mut doc, "transform", json!({}));
    link(&mut doc, input, "Height", combine, "Z");
    link(&mut doc, input, "Geometry", transform, "Geometry");
    link(&mut doc, combine, "Vector", transform, "Translation");
    link(&mut doc, transform, "Geometry", output, "Geometry");
    let top = |doc: &SceneDocument| cube(doc)["dimensions"][2].as_f64().unwrap();
    assert!((top(&doc) - 2.0).abs() < 1e-4, "translation keeps the size");
    run(&mut doc, "modifier.set", json!({ "object": "Cube", "index": 0, "inputs": { "Height": 3.0 } }));
    assert_eq!(cube(&doc)["modifiers"][0]["inputs"]["Height"], 3.0);
    // Setting values: a setting's choice, a socket's value; bad ones are refused.
    let math = add(&mut doc, "math", json!({ "operation": "sqrt" }));
    run(&mut doc, "node.setValue", json!({ "node": math, "id": "Value", "value": 9.0 }));
    assert!(doc.execute("node.setValue", json!({ "node": math, "id": "operation", "value": "cube_root" })).is_err());
    assert!(doc.execute("node.setValue", json!({ "node": math, "id": "Value", "value": "nine" })).is_err());
    run(&mut doc, "node.moveNodes", json!({ "nodes": [math], "offset": [10, 20] }));
    let inspected = doc.inspect().unwrap();
    let node = inspected["nodeGroups"][0]["nodes"].as_array().unwrap().iter().find(|node| node["id"] == math).cloned().unwrap();
    assert_eq!(node["location"], json!([10.0, 20.0]));
    assert_eq!(node["inputs"].as_array().unwrap().len(), 1, "sqrt shows one input");
    // Removing the input unlinks it; removing the group lets the modifier go of it.
    run(&mut doc, "node.removeInput", json!({ "name": "Height" }));
    run(&mut doc, "node.removeGroup", json!({}));
    assert!(cube(&doc)["modifiers"][0].get("group").is_none());
    assert_eq!(evaluated(&doc), (8, 6));
}

#[test]
fn a_broken_group_is_a_diagnostic_and_describe_lists_kinds() {
    let mut doc = SceneDocument::create("Nodes.kscene", 1280, 720).unwrap();
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube" }));
    run(&mut doc, "node.removeNodes", json!({ "nodes": [made["output"]] }));
    let codes: Vec<String> = doc.check().into_iter().map(|diagnostic| diagnostic.code).collect();
    assert!(codes.contains(&"scene.nodesError".to_owned()), "{codes:?}");
    let described = run(&mut doc, "node.describe", json!({}));
    let kinds = described["kinds"].as_array().unwrap();
    assert!(kinds.len() >= 38);
    let math = run(&mut doc, "node.describe", json!({ "kind": "math" }));
    assert_eq!(math["settings"][0]["id"], "operation");
    let catalogue = doc.commands();
    assert!(catalogue.iter().any(|command| command.id == "node.link" && command.schema.is_some()));
}
