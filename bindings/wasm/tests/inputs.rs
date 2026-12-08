//! The scenes the repository keeps besides the conformance fixtures are the ones
//! `examples/inputs.rs` makes with the kit's own commands, saved as packages that carry their
//! meshes: the editor's sample and the city replay's blank scene are the starter scene, and the
//! `three-objects-one-run` case's input is the starter scene with `Left` and `Right` beside the cube.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn open(path: &str) -> (SceneDocument, Value) {
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)).unwrap();
    let doc = SceneDocument::open("Input.kscene", &bytes).unwrap_or_else(|error| panic!("{path}: {error}"));
    assert!(doc.wanted_assets().is_empty(), "{path} carries the bytes of every asset it names");
    let inspected = doc.inspect().unwrap();
    (doc, inspected)
}

/// Each object's name, location and face count (none for an object without a mesh).
fn objects(inspected: &Value) -> Vec<Value> {
    inspected["objects"].as_array().unwrap().iter().map(|object| json!([object["name"], object["location"], object["mesh"]["faces"]])).collect()
}

#[test]
fn committed_inputs_are_the_scenes_their_generator_makes() {
    let starter = objects(&SceneDocument::create("Starter.kscene", 1280, 720).unwrap().inspect().unwrap());
    let (_, sample) = open("web/public/sample/Sample.kscene");
    assert_eq!(objects(&sample), starter, "the sample is the starter scene");
    let (_, blank) = open("examples/city-build/blank.kscene");
    assert_eq!(objects(&blank), starter, "the city replay starts from the starter scene");

    let (_, three) = open("cases/scene.agent.context/three-objects-one-run/input/scene.kscene");
    let mut expected = starter.clone();
    expected.push(json!(["Left", [-3.0, 0.0, 0.0], 6]));
    expected.push(json!(["Right", [3.0, 0.0, 0.0], 6]));
    assert_eq!(objects(&three), expected);
    assert_eq!(three["materials"].as_array().unwrap().len(), 1);
    assert_eq!(three["animation"]["channels"].as_array().map(Vec::len), Some(0));
}
