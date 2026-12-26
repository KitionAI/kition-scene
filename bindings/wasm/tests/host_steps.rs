//! A host's steps through the tools (`origin: "system"`) are in the form `scene_commands` lists, as
//! an agent's are, on a closed scene and on an open one (agent-interface R16), and the scene is
//! summed up by what is in it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_kit::testing::check_host_steps;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn scene() -> SceneDocument {
    SceneDocument::create("Shelf.kscene", 320, 180).unwrap()
}

fn step(doc: &mut SceneDocument, step: &Value, origin: &Origin) -> Result<Value, String> {
    doc.execute_as(step["command"].as_str().unwrap(), step["params"].clone(), origin)
}

/// The steps of the guide's first `scene_run`.
fn guide() -> Value {
    let guide = include_str!("../../../agent/guide.md").split("\nscene_run ").nth(1).unwrap();
    serde_json::Deserializer::from_str(guide).into_iter::<Value>().next().unwrap().unwrap()["steps"].clone()
}

// regressions/issue-host-steps-refused
#[test]
fn a_hosts_steps_run_as_an_agents_do() {
    let doc = check_host_steps(&guide(), scene, step).unwrap();
    // The cube, camera and light of a new scene, with a cylinder, a sphere, a sun and Oak.
    assert_eq!(doc.summary(), "6 objects, 2 materials");
}

// regressions/issue-host-steps-refused
#[test]
fn a_hosts_comment_names_objects_as_an_agents_does() {
    let steps = json!([
        { "command": "mesh.add", "as": "top", "params": { "shape": "cylinder", "radius": 1, "depth": 0.2 } },
        { "command": "comment.add", "as": "asked", "params": { "anchor": { "ids": ["$top"] }, "body": "Thicker?" } },
        { "command": "comment.reply", "params": { "id": "$asked", "body": "Yes." } },
        { "command": "comment.list", "params": {} },
    ]);
    check_host_steps(&steps, scene, step).unwrap();
}

// regressions/issue-summary-is-a-size
#[test]
fn a_scene_is_summed_up_by_what_is_in_it() {
    let mut doc = scene();
    assert_eq!(doc.summary(), "3 objects, 1 material");
    doc.execute_as("mesh.add", json!({ "shape": "cylinder" }), &Origin::agent("a1")).unwrap();
    assert_eq!(doc.summary(), "4 objects, 1 material");
}
