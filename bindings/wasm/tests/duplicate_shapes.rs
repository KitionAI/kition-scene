//! Curve profiles and text paths follow the objects duplicated with them.
#![allow(clippy::unwrap_used, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::Id;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
}

fn id(doc: &SceneDocument, name: &str) -> Id {
    doc.scene().object_named(name).unwrap().id
}

#[test]
fn duplicate_shape_keeps_the_copied_profile_and_taper_after_deleting_the_originals() {
    let mut doc = SceneDocument::create("Shapes.kscene", 640, 360).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Taper" }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile", "taperObject": "Taper" }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Path", "Taper", "Profile"] }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = doc.reopen("Shapes.kscene").unwrap();
    let sources = |doc: &SceneDocument, name: &str| doc.scene().object_named(name).unwrap().shape_sources();
    assert_eq!(sources(&doc, "Path"), [id(&doc, "Profile"), id(&doc, "Taper")]);
    run(&mut doc, "edit.delete", json!({ "objects": ["Profile", "Taper"] }));
    let expected = [id(&doc, "Profile.001"), id(&doc, "Taper.001")];
    assert_eq!(sources(&doc, "Path.001"), expected, "the copied path lost its bevel and taper");
    let mesh = doc.scene().object_named("Path.001").unwrap().evaluated_mesh(doc.scene()).unwrap();
    assert!(!mesh.faces.is_empty());
}

#[test]
fn duplicate_shape_keeps_text_on_its_copied_path_and_an_external_profile() {
    let mut doc = SceneDocument::create("Label.kscene", 640, 360).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile" }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile" }));
    run(&mut doc, "object.addText", json!({ "name": "Label", "text": "A" }));
    run(&mut doc, "text.set", json!({ "object": "Label", "followCurve": "Path" }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Label", "Path"] }));
    run(&mut doc, "edit.delete", json!({ "objects": "Path" }));
    let doc = doc.reopen("Label.kscene").unwrap();
    let path = doc.scene().object_named("Path.001").unwrap();
    assert_eq!(path.shape_sources(), [id(&doc, "Profile")]);
    let label = doc.scene().object_named("Label.001").unwrap();
    assert_eq!(label.shape_sources(), [path.id], "the copied text lost its path");
    assert!(label.follow_path(doc.scene()).is_some());
    assert!(doc.scene().object_named("Label").unwrap().shape_sources().is_empty());
}
