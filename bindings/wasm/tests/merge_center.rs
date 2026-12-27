//! Merge at Center must return a vertex the next edit can move.
#![allow(clippy::unwrap_used, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, ops};
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn mesh(doc: &SceneDocument) -> &Mesh {
    doc.scene().object_named("Cube").unwrap().mesh().unwrap()
}

fn edit() -> SceneDocument {
    let mut doc = SceneDocument::create("Merge.kscene", 320, 180).unwrap();
    run(&mut doc, "select.objects", json!({ "objects": ["Cube"] }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    doc
}

#[test]
fn merging_all_keeps_one_editable_point() {
    let mut doc = edit();
    let before = mesh(&doc).positions.clone();
    let centre = before.iter().copied().sum::<Vec3>() / before.len() as f32;
    run(&mut doc, "mesh.select", json!({ "vertices": (0..before.len()).collect::<Vec<_>>() }));
    let result = run(&mut doc, "mesh.merge", json!({}));
    assert_eq!(mesh(&doc).positions, [centre], "merging the cube erased the result");
    assert_eq!(result["vertex"], 0);
    assert!(mesh(&doc).faces.is_empty());
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc).positions, before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&doc).positions, [centre]);
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let reopened = SceneDocument::open("Merge.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(mesh(&reopened).positions, [centre]);
}

#[test]
fn merging_an_edge_moves_the_result_and_keeps_an_earlier_loose_point() {
    let mut doc = edit();
    let points = [[9, 0, 0], [0, 0, 0], [2, 0, 0], [2, 2, 0], [0, 2, 0]];
    run(&mut doc, "mesh.setGeometry", json!({ "positions": points, "faces": [[1, 2, 3, 4]] }));
    run(&mut doc, "mesh.select", json!({ "vertices": [2, 1] }));
    let result = run(&mut doc, "mesh.merge", json!({}));
    assert_eq!(mesh(&doc).positions.get(1), Some(&Vec3::X), "the returned index points at another corner");
    assert_eq!(result["vertex"], 1);
    run(&mut doc, "mesh.translate", json!({ "offset": [0, 0, 1] }));
    let mesh = mesh(&doc);
    assert_eq!(mesh.positions, [Vec3::X * 9.0, Vec3::X + Vec3::Z, Vec3::new(2.0, 2.0, 0.0), Vec3::Y * 2.0]);
    assert_eq!(mesh.faces, [vec![1, 2, 3]]);
    mesh.validate().unwrap();
}

#[test]
fn merging_the_only_wire_edge_keeps_its_midpoint_and_other_points() {
    let mut mesh = Mesh { positions: vec![Vec3::Z, Vec3::ZERO, Vec3::X, Vec3::Y], loose_edges: vec![[1, 3]], ..Mesh::default() };
    let index = ops::merge_at_center(&mut mesh, &[3, 1, 3]).unwrap();
    assert_eq!(mesh.positions, [Vec3::Z, Vec3::Y * 0.5, Vec3::X], "collapsing the wire erased its vertices");
    assert_eq!(index, 1);
    assert!(mesh.loose_edges.is_empty());
    mesh.validate().unwrap();
}
