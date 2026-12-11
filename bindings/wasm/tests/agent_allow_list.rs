//! The kit's own check of an agent's command is an allow-list (agent-interface standard, section
//! 4): in the process that serves agents, a command of the catalogue that is neither offered to
//! agents nor one of the commands Kition's tools run on an agent's connection is refused by the kit
//! itself, before it runs, whatever Kition's tools let through; a command new to the kit is a
//! person's until it is offered. A person runs every command. (Its own test binary: the agent's
//! reads are a switch of the process.)
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

#[test]
fn an_agents_command_that_is_not_offered_is_refused_by_the_kit_before_it_runs() {
    kition_scene_kit::agent_reads(true);
    let mut doc = SceneDocument::create("Scene.kscene", 320, 180).unwrap();
    let allowed: BTreeSet<&str> = kition_scene_kit::kept_commands().chain(kition_scene_kit::shared_commands()).collect();
    let agent = Origin::agent("agent:allow-list");
    let before = doc.inspect().unwrap();
    let mut refused = 0;
    for command in doc.commands() {
        if allowed.contains(command.id.as_str()) {
            continue;
        }
        let error = doc.execute_as(&command.id, json!({}), &agent).expect_err(&command.id);
        assert!(error.contains("is not offered to agents"), "{}: {error}", command.id);
        refused += 1;
    }
    assert!(refused > 100, "the editor's commands: {refused}");
    assert_eq!(doc.inspect().unwrap(), before, "nothing ran");
    // A person runs them.
    doc.execute_as("object.addCube", json!({ "name": "Box" }), &Origin::person("person:test")).unwrap();
    // An agent runs what it is offered.
    doc.execute_as("mesh.add", json!({ "shape": "cube", "name": "Offered" }), &agent).unwrap();
}
