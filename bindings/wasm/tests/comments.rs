//! Comment threads on a scene (KitCommon CM-C): on objects (their records' ids) or on the whole
//! scene; each write is one transaction and one undo step of its caller, written as them; only a
//! comment's author changes it; threads are saved with the content and leave the scene alone; a
//! thread is leased by its own id, a new one by none.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const FILE: &str = "Notes.kscene";

fn cube_record(doc: &SceneDocument) -> String {
    let all = doc.lease_scopes("edit.delete", &json!({ "objects": ["Cube"] })).unwrap();
    all.as_array().unwrap().iter().find(|s| s["page"] == "scene.objects").unwrap()["id"].as_str().unwrap().to_owned()
}

#[test]
fn threads_on_objects_and_on_the_scene() {
    let mut doc = SceneDocument::create(FILE, 320, 240).unwrap();
    let cube = cube_record(&doc);
    let before = doc.execute("view.state", json!({})).unwrap();
    let added = doc.execute("comment.add", json!({ "anchor": { "ids": [cube], "label": "On Cube" }, "body": "Bevel these edges" })).unwrap();
    let thread = added["thread"].as_str().unwrap().to_owned();
    doc.execute("comment.add", json!({ "anchor": { "page": "scene" }, "body": "Warmer light overall" })).unwrap();
    assert!(doc.execute("comment.add", json!({ "anchor": { "ids": ["no-such-object"] }, "body": "x" })).unwrap_err().starts_with("not-found"));
    assert!(doc.execute("comment.add", json!({ "anchor": { "page": "elsewhere" }, "body": "x" })).is_err());
    doc.execute("comment.reply", json!({ "id": thread, "body": "Done" })).unwrap();
    let list = doc.execute("comment.list", json!({})).unwrap();
    let threads = list["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0]["anchor"], json!({ "ids": [cube], "label": "On Cube" }));
    assert_eq!(threads[0]["comments"].as_array().unwrap().len(), 2);
    assert_eq!(threads[0]["comments"][0]["author"], "person:local");
    assert_eq!(threads[1]["anchor"], json!({ "page": "scene" }));
    assert_eq!(threads[1]["orphaned"], false);
    assert_eq!(doc.execute("view.state", json!({})).unwrap(), before, "comments leave the scene and the view alone");

    // Leases: a thread by its own id, with nothing of the scene; a new thread takes none.
    assert_eq!(
        doc.lease_scopes("comment.reply", &json!({ "id": thread, "body": "x" })).unwrap(),
        json!([{ "type": "object", "page": "comments", "id": thread }])
    );
    assert_eq!(doc.lease_scopes("comment.add", &json!({ "anchor": { "page": "scene" }, "body": "x" })).unwrap(), json!([]));

    // Only the author edits a comment; another caller writes as themselves.
    let first = threads[0]["comments"][0]["id"].as_str().unwrap().to_owned();
    let agent = Origin::agent("agent:helper");
    assert!(doc.execute_as("comment.edit", json!({ "id": thread, "comment": first, "body": "Mine now" }), &agent).is_err());
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "Checked" }), &agent).unwrap();
    let list = doc.execute("comment.list", json!({})).unwrap();
    assert_eq!(list["threads"][0]["comments"][2]["author"], "agent:helper");

    // One undo step each: the person's undo takes back their reply, not the agent's.
    doc.execute("edit.undo", json!({})).unwrap();
    let list = doc.execute("comment.list", json!({})).unwrap();
    let bodies: Vec<&str> = list["threads"][0]["comments"].as_array().unwrap().iter().map(|c| c["body"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["Bevel these edges", "Checked"]);

    // Resolve, and saved with the content: a reopened file has the threads.
    doc.execute("comment.resolve", json!({ "id": thread })).unwrap();
    assert_eq!(doc.execute("comment.list", json!({ "resolved": true })).unwrap()["threads"].as_array().unwrap().len(), 1);
    let bytes = doc.save(Some(FILE)).unwrap();
    let mut reopened = SceneDocument::open(FILE, &bytes).unwrap();
    let again: Value = reopened.execute("comment.list", json!({})).unwrap();
    assert_eq!(again["threads"].as_array().unwrap().len(), 2);

    // A thread whose objects are gone is orphaned; deleting it removes it.
    reopened.execute("edit.delete", json!({ "objects": ["Cube"] })).unwrap();
    let after = reopened.execute("comment.list", json!({})).unwrap();
    assert_eq!(after["threads"][0]["orphaned"], true);
    reopened.execute("comment.delete", json!({ "id": thread })).unwrap();
    assert_eq!(reopened.execute("comment.list", json!({})).unwrap()["threads"].as_array().unwrap().len(), 1);
}
