//! What the viewport shows of things in many places and of strands, which it draws as meshes laid
//! out for it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use base64::Engine;
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_kit::gl::mesh_header;
use serde_json::{Value, json};

const FILE: &[u8] = include_bytes!("../../../crates/formats/blend/tests/fixtures/many-places.blend");

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

/// The starter scene, with the file's things in it.
fn doc() -> SceneDocument {
    let mut doc = SceneDocument::create("Places.kscene", 640, 360).unwrap();
    let bytes = base64::engine::general_purpose::STANDARD.encode(FILE);
    run(&mut doc, "file.import", json!({ "base64": bytes, "format": "blend" }));
    doc
}

fn id_of(doc: &SceneDocument, name: &str) -> u32 {
    doc.scene().object_named(name).unwrap_or_else(|| panic!("no {name}")).id
}

fn shown(doc: &SceneDocument) -> Vec<u32> {
    doc.gl_scene()["objects"].as_array().unwrap().iter().map(|object| object["id"].as_u64().unwrap() as u32).collect()
}

#[test]
fn a_viewport_gets_a_mesh_for_all_it_is_told_to_draw() {
    let doc = doc();
    let ids = shown(&doc);
    assert!(ids.contains(&id_of(&doc, "Lock")));
    for id in ids {
        let bytes = doc.gl_mesh(id, false).unwrap();
        assert!(mesh_header(&bytes).unwrap().0 > 0, "object {id} has no triangles");
    }
}

#[test]
fn an_object_that_instances_others_shows_its_own_mesh_while_it_is_edited() {
    let mut doc = doc();
    let (cube, flag) = (id_of(&doc, "Cube"), id_of(&doc, "Flag"));
    // A flag of two materials on every corner of the cube.
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube" }));
    let mut add =
        |kind: &str, values: Value| run(&mut doc, "node.addNode", json!({ "group": made["group"], "kind": kind, "values": values }))["node"].clone();
    let (info, on_points) = (add("objectInfo", json!({ "Object": flag })), add("instanceOnPoints", json!({})));
    let links = [
        (&made["input"], "Geometry", &on_points, "Points"),
        (&info, "Geometry", &on_points, "Instance"),
        (&on_points, "Instances", &made["output"], "Geometry"),
    ];
    for (from, out, to, into) in links {
        run(&mut doc, "node.link", json!({ "group": made["group"], "from": from, "fromSocket": out, "to": to, "toSocket": into }));
    }
    let as_object = shown(&doc);
    assert!(!as_object.contains(&cube), "what it instances stands for it");
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Cube" }));
    let edited = doc.gl_scene();
    assert_eq!(edited["edit"]["vertices"].as_array().unwrap().len(), 8);
    assert!(shown(&doc).contains(&cube));
    // Its six faces, and not the flags.
    assert_eq!(mesh_header(&doc.gl_mesh(cube, false).unwrap()).unwrap().0, 36);
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    assert_eq!(shown(&doc).len(), as_object.len());
}
