//! An agent working through the person's open editor meets the headless kit's face (agent-interface
//! standard; kition-sdk `KitDocument::agent_inspect`): its read has typed ids while the editor's
//! own read keeps the editor's. (Its own test binary: the agent's reads switch of the headless kit
//! stays off here, as in the editor's page.)
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

#[test]
fn an_agent_through_the_editor_reads_typed_ids_and_the_editor_keeps_its_own_read() {
    let doc = SceneDocument::create("Scene.kscene", 320, 180).unwrap();
    let person = doc.inspect().unwrap();
    let agent = doc.agent_inspect().unwrap();
    let cube = |read: &serde_json::Value| read["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap().clone();
    let number = cube(&person)["id"].as_u64().expect("the editor reads numbers");
    assert_eq!(cube(&agent)["id"], json!(format!("object:{number}")), "{agent}");
    for key in ["canUndo", "canRedo", "undo", "redo"] {
        assert!(agent.get(key).is_none(), "the person's {key} is the person's: {agent}");
    }
}
