//! A scene undone back to what its file holds has no unsaved changes (engine contract E4), so a failed
//! agent call that is taken back leaves the agent's earlier, saved call to undo (KHP A53). What a host
//! changes is no undo step (KitModel M12a).
#![allow(clippy::unwrap_used)]

use kition_kit::KitDocument;
use kition_kit::kdm::{Origin, UndoScope};
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn cylinder(doc: &mut SceneDocument, x: i32, by: &Origin) {
    doc.execute_as("mesh.add", json!({ "shape": "cylinder", "location": [x, 0, 0] }), by).unwrap();
}

// regressions/issue-failed-run-undo
#[test]
fn an_undo_back_to_the_save_leaves_nothing_unsaved() {
    let agent = Origin::agent("agent-1");
    let mut doc = SceneDocument::create("Shelf.kscene", 320, 180).unwrap();
    assert!(!doc.dirty());
    cylinder(&mut doc, 1, &agent);
    assert!(doc.dirty());
    // A save whose write failed is none.
    doc.save(None).unwrap();
    doc.save_dropped();
    assert!(doc.dirty());
    doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());

    // A second step that is taken back, as a failed run is: the first is still the agent's to undo.
    let step = |doc: &mut SceneDocument, command: &str| doc.execute_as(command, json!({}), &Origin::agent("agent-1")).map(|_: Value| ());
    cylinder(&mut doc, 2, &agent);
    assert!(doc.dirty());
    step(&mut doc, "edit.undo").unwrap();
    assert!(!doc.dirty(), "the scene is what its file holds");
    step(&mut doc, "edit.redo").unwrap();
    assert!(doc.dirty());
    step(&mut doc, "edit.undo").unwrap();
    assert!(!doc.dirty());
    step(&mut doc, "edit.undo").unwrap();
    assert!(doc.dirty(), "the file holds the cylinder that is undone");
    assert_eq!(doc.scene().objects.len(), 3);
    step(&mut doc, "edit.redo").unwrap();
    assert!(!doc.dirty());

    // A host's change is unsaved, and no step of the person or the agent.
    let steps = |doc: &SceneDocument| [UndoScope::Person, UndoScope::Agent].map(|scope| KitSessionDocument::session(doc).undo_depth(scope));
    let before = steps(&doc);
    cylinder(&mut doc, 3, &Origin::system("host"));
    assert!(doc.dirty());
    assert_eq!(steps(&doc), before);
}
