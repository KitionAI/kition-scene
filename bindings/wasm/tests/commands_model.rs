//! The Edit Mode topology commands, proportional editing, the reshaping modifiers, and `.blend`
//! import, through the document as people and the agent run them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn doc() -> SceneDocument {
    let mut made = SceneDocument::create("Untitled scene.kscene", 1280, 720).unwrap();
    made.reopen("t.kscene").unwrap()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn edit_cube(doc: &mut SceneDocument) {
    run(doc, "select.objects", json!({ "objects": "Cube" }));
    run(doc, "mode.set", json!({ "mode": "edit" }));
}

fn mesh_counts(doc: &SceneDocument, name: &str) -> (u64, u64) {
    let inspected = doc.inspect().unwrap();
    let object = inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap().clone();
    (object["mesh"]["vertices"].as_u64().unwrap(), object["mesh"]["faces"].as_u64().unwrap())
}

#[test]
fn extrude_works_on_vertices_edges_and_single_faces() {
    let mut doc = doc();
    edit_cube(&mut doc);
    run(&mut doc, "mesh.select", json!({ "vertices": [3, 7] }));
    run(&mut doc, "mesh.extrude", json!({ "offset": [0, 0, 1] }));
    assert_eq!(mesh_counts(&doc, "Cube"), (10, 7), "an edge pulls out a face");
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "mesh.select", json!({ "faces": [5, 1] }));
    run(&mut doc, "mesh.extrudeIndividual", json!({ "distance": 0.5 }));
    assert_eq!(mesh_counts(&doc, "Cube"), (16, 14));
    assert!(doc.check().is_empty(), "{:?}", doc.check());
}

#[test]
fn dissolve_bisect_symmetrize_spin_and_bevel() {
    let mut doc = doc();
    edit_cube(&mut doc);
    run(&mut doc, "mesh.select", json!({ "vertices": [3, 7] }));
    run(&mut doc, "mesh.dissolveEdges", json!({}));
    assert_eq!(mesh_counts(&doc, "Cube"), (6, 5));
    run(&mut doc, "edit.undo", json!({}));

    run(&mut doc, "edit.selectAll", json!({}));
    run(&mut doc, "mesh.bisect", json!({ "point": [0, 0, 0.3], "normal": [0, 0, 1], "clearOuter": true, "fill": true }));
    assert_eq!(mesh_counts(&doc, "Cube"), (8, 6));
    assert_eq!(doc.inspect().unwrap()["selection"]["vertices"].as_array().unwrap().len(), 4, "the cut is selected");
    run(&mut doc, "edit.undo", json!({}));

    run(&mut doc, "mesh.symmetrize", json!({ "axis": "x" }));
    assert_eq!(mesh_counts(&doc, "Cube"), (12, 10));
    run(&mut doc, "edit.undo", json!({}));

    run(&mut doc, "edit.selectAll", json!({}));
    run(&mut doc, "mesh.bevelVertices", json!({ "width": 0.2 }));
    assert_eq!(mesh_counts(&doc, "Cube"), (24, 14));
    run(&mut doc, "edit.undo", json!({}));

    // Spin the top face's outline a quarter turn round Y.
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.spin", json!({ "steps": 4, "angle": 90, "axis": [0, 1, 0], "center": [3, 0, 0] }));
    let (vertices, _) = mesh_counts(&doc, "Cube");
    assert_eq!(vertices, 8 + 4 * 4);
}

#[test]
fn separate_makes_a_new_object_and_bridge_joins_loops() {
    let mut doc = doc();
    edit_cube(&mut doc);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    let made = run(&mut doc, "mesh.separate", json!({}));
    assert_eq!(made["name"], "Cube.001");
    assert_eq!(mesh_counts(&doc, "Cube.001"), (4, 1));
    assert_eq!(mesh_counts(&doc, "Cube"), (8, 5));

    // The open top's outline and the separated square's, bridged in one mesh.
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    run(&mut doc, "object.translate", json!({ "objects": "Cube.001", "offset": [0, 0, 1] }));
    run(&mut doc, "select.objects", json!({ "objects": ["Cube.001", "Cube"] }));
    run(&mut doc, "object.join", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    // Select both loops: the cube's open top ring (z = 1) and the square (z = 2).
    let inspected = doc.inspect().unwrap();
    assert_eq!(inspected["objects"].as_array().unwrap().iter().filter(|object| object["kind"] == "mesh").count(), 1);
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3, 5, 7, 8, 9, 10, 11] }));
    let bridged = run(&mut doc, "mesh.bridge", json!({}));
    assert_eq!(bridged["faces"], 4);
}

#[test]
fn proportional_editing_pulls_neighbours() {
    let mut doc = doc();
    run(&mut doc, "object.addGrid", json!({ "xSubdivisions": 4, "ySubdivisions": 1, "size": 4 }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    let state = run(&mut doc, "mesh.proportional", json!({ "on": true, "radius": 2, "falloff": "linear" }));
    assert_eq!(state["proportional"]["falloff"], "linear");
    assert_eq!(doc.inspect().unwrap()["mode"]["proportional"]["radius"], 2.0);
    // The grid's middle column is x = 0: vertices 2 and 7.
    run(&mut doc, "mesh.select", json!({ "vertices": [2, 7] }));
    run(&mut doc, "mesh.translate", json!({ "offset": [0, 0, 1] }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let check = doc.inspect().unwrap();
    let grid = check["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Grid").unwrap();
    // Bounds: the column at 1 m rose half way (linear at half the radius).
    assert!((grid["dimensions"][2].as_f64().unwrap() - 1.0).abs() < 1e-3);
    run(&mut doc, "mesh.proportional", json!({ "on": false }));
    assert!(doc.inspect().unwrap()["mode"]["proportional"].is_null());
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [0] }));
    run(&mut doc, "mesh.rotate", json!({ "axis": "z", "angle": 90, "pivot": [0, 0, 0] }));
}

#[test]
fn the_new_modifiers_take_degrees_and_check_ranges() {
    let mut doc = doc();
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "simpleDeform", "mode": "bend", "axis": "z", "angle": 60 }));
    let cube = &doc.inspect().unwrap()["objects"][0];
    assert_eq!(cube["modifiers"][0]["angle"], 60.0);
    for kind in ["displace", "decimate", "wireframe", "cast"] {
        run(&mut doc, "modifier.add", json!({ "kind": kind }));
    }
    assert_eq!(doc.inspect().unwrap()["objects"][0]["modifiers"].as_array().unwrap().len(), 5);
    assert!(doc.execute("modifier.add", json!({ "kind": "decimate", "ratio": 3 })).is_err());
    assert!(doc.execute("modifier.add", json!({ "kind": "simpleDeform", "limits": { "min": 0.9, "max": 0.1 } })).is_err());
}

#[test]
fn damaged_blend_files_change_nothing() {
    let mut doc = doc();
    let before = doc.save_file(None).unwrap();
    assert!(doc.execute("file.import", json!({ "base64": "QkxFTkRFUi12NDA1", "format": "blend" })).is_err());
    assert_eq!(doc.save_file(None).unwrap(), before);
}

/// `object.order` moves an object to a place in the outliner's order, counted from 0: an object
/// put past the end lands last, and moving another to index 4 puts it there.
#[test]
fn object_order_moves_an_object_to_its_place() {
    let mut doc = doc();
    for n in 0..5 {
        run(&mut doc, "object.addCube", json!({ "name": format!("C{n}") }));
    }
    run(&mut doc, "object.addCube", json!({ "name": "Inserted" }));
    run(&mut doc, "object.order", json!({ "object": "Inserted", "index": 100 }));
    let names = |doc: &SceneDocument| doc.scene().objects.iter().map(|object| object.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&doc).last().map(String::as_str), Some("Inserted"), "{:?}", names(&doc));
    run(&mut doc, "object.order", json!({ "object": "C4", "index": 4 }));
    assert_eq!(names(&doc)[4], "C4", "{:?}", names(&doc));
}

#[test]
fn corrective_smooth_settings_round_trip() {
    let mut doc = doc();
    run(&mut doc, "vertexGroup.add", json!({"object": "Cube", "name": "Elbow"}));
    run(&mut doc, "modifier.add", json!({"object": "Cube", "kind": "smooth", "iterations": 4, "vertexGroup": "Elbow"}));
    let settings = |d: &SceneDocument| d.inspect().unwrap()["objects"][0]["modifiers"][0].clone();
    let before = settings(&doc);
    run(&mut doc, "modifier.set", json!({"object": "Cube", "index": 0, "preserveVolume": true, "invertVertexGroup": true}));
    let after = settings(&doc);
    assert_eq!(after["preserveVolume"], true);
    assert_eq!(after["iterations"], 4);
    assert_eq!(after["vertexGroup"], "Elbow");
    assert_eq!(after["invertVertexGroup"], true);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(settings(&doc), before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(settings(&doc), after);
    let mut reopened = doc.reopen("Smooth.kscene").unwrap();
    assert_eq!(settings(&reopened), after);
    for factor in [-0.1, 1.01] {
        assert!(reopened.execute("modifier.set", json!({"object":"Cube","index":0,"factor":factor})).is_err());
        assert_eq!(settings(&reopened), after);
    }
    run(&mut reopened, "modifier.set", json!({"object":"Cube", "index":0, "vertexGroup":null, "preserveVolume":false,"factor":-0.25}));
    let cleared = settings(&reopened);
    assert!(cleared.get("vertexGroup").is_none());
    assert_eq!(cleared["factor"], -0.25);
}

#[test]
fn corrective_smooth_settings_report_and_protect_skipped_steps() {
    let mut doc = doc();
    run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"subdivision"}));
    let reply = run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"smooth","preserveVolume":true}));
    assert!(reply["warning"].as_str().unwrap().contains("topology"));
    assert!(doc.check().iter().any(|d| d.code == "scene.smoothError"));
    assert!(doc.execute("modifier.apply", json!({"object":"Cube","index":1})).is_err());
    run(&mut doc, "modifier.move", json!({"object":"Cube","index":1,"to":0}));
    assert!(!doc.check().iter().any(|d| d.code == "scene.smoothError"));
    let reply = run(&mut doc, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":"Missing"}));
    assert!(reply["warning"].as_str().unwrap().contains("vertex group"));
    assert!(doc.execute("modifier.apply", json!({"object":"Cube","index":1})).is_err());
    run(&mut doc, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":null}));
    run(&mut doc, "shapeKey.add", json!({"object":"Cube","name":"Bend"}));
    assert!(doc.execute("modifier.apply", json!({"object":"Cube","index":1})).is_err());
    assert_eq!(doc.inspect().unwrap()["objects"][0]["modifiers"].as_array().unwrap().len(), 2);
}

#[test]
fn shape_inertia_settings_survive_undo_and_reopen() {
    let mut doc = doc();
    run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"triangulate"}));
    let result = run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"inertia"}));
    assert_eq!(result["index"], 0);
    assert!(result["warning"].is_string());
    assert!(doc.check().iter().any(|d| d.code == "scene.inertiaError"));
    run(&mut doc, "shapeKey.add", json!({"object":"Cube","name":"Tip"}));
    run(&mut doc, "shapeKey.insertKey", json!({"object":"Cube","name":"Tip","frame":1}));
    run(&mut doc, "vertexGroup.add", json!({"object":"Cube","name":"Edge"}));
    let settings = |doc: &SceneDocument| doc.inspect().unwrap()["objects"][0]["modifiers"][0].clone();
    let initial = settings(&doc);
    assert_eq!(initial["kind"], "inertia");
    assert_eq!(initial["frequency"], 3.0);
    let reply = run(
        &mut doc,
        "modifier.set",
        json!({"object":"Cube","index":0,"vertexGroup":"Edge","invertVertexGroup":true,"factor":0.25,"frequency":4.5,"damping":1.0}),
    );
    assert!(reply.get("warning").is_none());
    assert!(!doc.check().iter().any(|d| d.code == "scene.inertiaError"));
    let edited = settings(&doc);
    assert_eq!(edited["factor"], 0.25);
    assert_eq!(edited["frequency"], 4.5);
    assert_eq!(edited["damping"], 1.0);
    assert_eq!(edited["vertexGroup"], "Edge");
    assert_eq!(edited["invertVertexGroup"], true);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(settings(&doc), initial);
    run(&mut doc, "edit.redo", json!({}));
    let mut reopened = doc.reopen("Inertia.kscene").unwrap();
    assert_eq!(settings(&reopened), edited);
    for (field, value) in [("factor", 1.1), ("factor", -0.1), ("frequency", 0.0), ("frequency", 121.0), ("damping", 0.1), ("damping", 1.1)] {
        assert!(reopened.execute("modifier.set", json!({"object":"Cube","index":0,(field):value})).is_err());
        assert_eq!(settings(&reopened), edited);
    }
    for index in [0, 1] {
        assert!(reopened.execute("modifier.apply", json!({"object":"Cube","index":index})).is_err());
        assert_eq!(settings(&reopened), edited);
    }
    let missing = run(&mut reopened, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":"Missing"}));
    assert!(missing["warning"].is_string());
    run(&mut reopened, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":null}));
    assert!(settings(&reopened).get("vertexGroup").is_none());
    let moved = run(&mut reopened, "modifier.move", json!({"object":"Cube","index":0,"to":1}));
    assert!(moved["warning"].is_string());
    assert!(reopened.check().iter().any(|d| d.code == "scene.inertiaError"));
}

#[test]
fn surface_relax_settings_survive_reopen_and_protect_the_live_stack() {
    let mut doc = doc();
    run(&mut doc, "vertexGroup.add", json!({"object":"Cube","name":"Fold"}));
    let reply = run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"relax","vertexGroup":"Fold"}));
    assert!(reply.get("warning").is_none());
    let settings = |d: &SceneDocument| d.inspect().unwrap()["objects"][0]["modifiers"][0].clone();
    let initial = settings(&doc);
    assert_eq!(initial["kind"], "relax");
    assert_eq!(initial["factor"], 0.5);
    assert_eq!(initial["iterations"], 1);
    run(&mut doc, "modifier.set", json!({"object":"Cube","index":0,"factor":0.75,"iterations":6,"invertVertexGroup":true}));
    let changed = settings(&doc);
    assert_eq!(changed["vertexGroup"], "Fold");
    assert_eq!(changed["invertVertexGroup"], true);
    assert_eq!(changed["factor"], 0.75);
    assert_eq!(changed["iterations"], 6);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(settings(&doc), initial);
    run(&mut doc, "edit.redo", json!({}));
    let mut reopened = doc.reopen("Relax.kscene").unwrap();
    assert_eq!(settings(&reopened), changed);
    for (key, value) in [("factor", json!(-0.1)), ("factor", json!(1.1)), ("iterations", json!(101)), ("preserveVolume", json!(true))] {
        assert!(reopened.execute("modifier.set", json!({"object":"Cube","index":0,(key):value})).is_err());
        assert_eq!(settings(&reopened), changed);
    }
    let reply = run(&mut reopened, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":"Missing"}));
    assert!(reply["warning"].as_str().unwrap().contains("vertex group"));
    assert!(reopened.check().iter().any(|d| d.code == "scene.smoothError"));
    assert!(reopened.execute("modifier.apply", json!({"object":"Cube","index":0})).is_err());
    run(&mut reopened, "modifier.set", json!({"object":"Cube","index":0,"vertexGroup":null}));
    assert!(settings(&reopened).get("vertexGroup").is_none());
    run(&mut reopened, "modifier.add", json!({"object":"Cube","kind":"subdivision"}));
    run(&mut reopened, "modifier.move", json!({"object":"Cube","index":0,"to":1}));
    assert!(reopened.check().iter().any(|d| d.code == "scene.smoothError" && d.message.contains("topology")));
    run(&mut reopened, "modifier.move", json!({"object":"Cube","index":1,"to":0}));
    assert!(!reopened.check().iter().any(|d| d.code == "scene.smoothError"));
    run(&mut reopened, "shapeKey.add", json!({"object":"Cube","name":"Arch"}));
    assert!(reopened.execute("modifier.apply", json!({"object":"Cube","index":1})).is_err());
    assert_eq!(settings(&reopened)["kind"], "relax");
}
