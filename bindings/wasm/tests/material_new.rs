//! Regression: material.new says what it does: it gives the new
//! material to the selected objects unless `assign: false`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

#[test]
fn material_new_says_it_assigns_by_default() {
    let mut doc = SceneDocument::create("Materials.kscene", 320, 240).unwrap();
    let spec = doc.commands().into_iter().find(|c| c.id == "material.new").unwrap();
    // The catalogue is an agent's: a new material goes on objects through object.set, and the
    // selection (`assign`) is not an agent's parameter.
    assert!(spec.description.contains("object.set {ids, material}"), "{}", spec.description);
    assert!(spec.schema.as_ref().unwrap().get("assign").is_none(), "{:?}", spec.schema);
    // The editor's: the starter cube is selected, and a new material goes on it unless asked not to.
    let kept = run(&mut doc, "material.new", json!({ "name": "Spare", "assign": false }));
    let made = run(&mut doc, "material.new", json!({ "name": "Clay" }));
    let cube = doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|o| o["name"] == "Cube").cloned().unwrap();
    assert_eq!(cube["material"], made["material"], "{cube} {made} {kept}");
}
