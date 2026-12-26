//! Comment threads on a scene (KitCommon CM-C, through the SDK's `kition_kit::comments`): on
//! objects or on the whole scene; threads `thread:…` and comments `comment:…`, a new one answering
//! its `id`; each write is one transaction and one undo step of its caller, written as them; only a
//! comment's author changes it; threads are saved with the content and leave the scene alone; a
//! thread is leased by its own record, a new one by none. An agent names an anchor's objects by
//! their typed ids and reads them so; the editor names them by their records' ids.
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
    let thread = added["id"].as_str().unwrap().to_owned();
    assert!(thread.starts_with("thread:"), "{added}");
    let record = thread.trim_start_matches("thread:").to_owned();
    doc.execute("comment.add", json!({ "anchor": { "page": "scene" }, "body": "Warmer light overall" })).unwrap();
    assert!(doc.execute("comment.add", json!({ "anchor": { "ids": ["no-such-object"] }, "body": "x" })).unwrap_err().starts_with("not-found"));
    assert!(doc.execute("comment.add", json!({ "anchor": { "page": "elsewhere" }, "body": "x" })).is_err());
    let reply = doc.execute("comment.reply", json!({ "id": thread, "body": "Done" })).unwrap();
    assert!(reply["id"].as_str().unwrap().starts_with("comment:"), "{reply}");
    let list = doc.execute("comment.list", json!({})).unwrap();
    let threads = list["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0]["anchor"], json!({ "ids": [cube], "label": "On Cube" }));
    assert_eq!(threads[0]["comments"].as_array().unwrap().len(), 2);
    assert_eq!(threads[0]["comments"][0]["author"], "person:local");
    // A thread on the whole scene given no label reads back named so (plan 5.2 D9).
    assert_eq!(threads[1]["anchor"], json!({ "page": "scene", "label": "The whole scene" }));
    assert_eq!(threads[1]["orphaned"], false);
    assert_eq!(doc.execute("view.state", json!({})).unwrap(), before, "comments leave the scene and the view alone");

    // Leases: a thread by its own record, with nothing of the scene; a new thread takes none.
    assert_eq!(
        doc.lease_scopes("comment.reply", &json!({ "id": thread, "body": "x" })).unwrap(),
        json!([{ "type": "object", "page": "comments", "id": record }])
    );
    assert_eq!(doc.lease_scopes("comment.add", &json!({ "anchor": { "page": "scene" }, "body": "x" })).unwrap(), json!([]));

    // Only the author edits a comment; another caller writes as themselves. An agent names the
    // anchor's objects by their typed ids and reads them so.
    let first = threads[0]["comments"][0]["id"].as_str().unwrap().to_owned();
    let agent = Origin::agent("agent:helper");
    assert!(doc.execute_as("comment.edit", json!({ "id": first, "body": "Mine now" }), &agent).is_err());
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "Checked" }), &agent).unwrap();
    let list = doc.execute("comment.list", json!({})).unwrap();
    assert_eq!(list["threads"][0]["comments"][2]["author"], "agent:helper");
    let typed = format!("object:{}", doc.scene().object_named("Cube").unwrap().id);
    let read = doc.execute_as("comment.list", json!({}), &agent).unwrap();
    assert_eq!(read["threads"][0]["anchor"]["ids"], json!([typed]), "{read}");
    assert!(doc.execute_as("comment.add", json!({ "anchor": { "ids": [cube] }, "body": "x" }), &agent).is_err(), "an agent's anchor is typed");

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

#[test]
fn comment_navigation_uses_the_listed_anchors_without_writing() -> Result<(), String> {
    let mut doc = SceneDocument::create(FILE, 320, 240)?;
    let cube = cube_record(&doc);
    for x in [1, 2] {
        doc.execute("comment.add", json!({"body":format!("Review {x}"), "anchor":{"ids":[cube],"label":format!("Corner {x}")}}))?;
    }
    let commands = doc.commands();
    for id in ["comment.goto", "comment.next", "comment.previous"] {
        assert!(commands.iter().any(|c| c.id == id && !c.mutates && c.enabled), "{id}");
        assert!(!doc.agent_commands().iter().any(|c| c.id == id), "{id} is for the editor");
    }
    let before = doc.execute("comment.list", json!({}))?;
    let first = &before["threads"][0];
    let second = &before["threads"][1];
    assert_ne!(first["id"], second["id"]);
    let visit = doc.execute("comment.goto", json!({"id":first["id"]}))?;
    assert_eq!(visit, json!({"id":first["id"],"anchor":first["anchor"]}));
    assert_eq!(doc.execute("comment.previous", json!({"id":first["id"]}))?["anchor"], second["anchor"]);
    assert_eq!(doc.execute("comment.next", json!({"id":second["id"]}))?["id"], first["id"]);
    assert!(doc.execute("comment.goto", json!({"id":"missing"})).is_err());
    assert_eq!(doc.execute("comment.list", json!({}))?, before);
    Ok(())
}

/// A commenter's thread lives in the stored KDM state alone (a read-only document's file is never
/// written, Kit UI protocol UI-R7): opened again with the file unchanged since (`fileUnchanged`),
/// the KDM state's threads stay; with a file changed since, the file wins, its comments with it.
#[test]
fn a_commenters_thread_in_the_stored_kdm_state_stays_while_the_file_is_unchanged() {
    let bodies = |doc: &mut SceneDocument| -> Vec<String> {
        let list = doc.execute("comment.list", json!({})).unwrap();
        list["threads"].as_array().unwrap().iter().map(|thread| thread["comments"][0]["body"].as_str().unwrap().to_owned()).collect()
    };
    let mut doc = SceneDocument::create(FILE, 320, 240).unwrap();
    let cube = cube_record(&doc);
    doc.execute("comment.add", json!({ "anchor": { "ids": [cube] }, "body": "In the file" })).unwrap();
    let bytes = doc.save(Some(FILE)).unwrap();
    let mut commenter = SceneDocument::open(FILE, &bytes).unwrap();
    commenter.execute("comment.add", json!({ "anchor": { "page": "scene" }, "body": "Can it wait?" })).unwrap();
    let snapshot = kition_kit::session::__snapshot(&commenter).unwrap();

    let mut kept = SceneDocument::open_with_kdm_state_keeping(FILE, &bytes, &snapshot, &commenter.blobs_bundle(), true).unwrap();
    assert_eq!(bodies(&mut kept), ["In the file", "Can it wait?"]);

    let mut file_wins = SceneDocument::open_with_kdm_state_keeping(FILE, &bytes, &snapshot, &commenter.blobs_bundle(), false).unwrap();
    assert_eq!(bodies(&mut file_wins), ["In the file"]);
}
