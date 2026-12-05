//! Presence: what a person shares (KDM ids, a scene point under the pointer, edited vertices) and
//! how another view places and draws it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn starter() -> Vec<u8> {
    SceneDocument::create("Room.kscene", 640, 400).unwrap().save_file(None).unwrap()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

#[test]
fn a_selection_travels_as_kdm_ids_and_comes_back_outlined_in_the_peers_colour() {
    let bytes = starter();
    let mut alice = SceneDocument::open("Room.kscene", &bytes).unwrap();
    let mut bob = SceneDocument::open("Room.kscene", &bytes).unwrap();
    for doc in [&mut alice, &mut bob] {
        run(doc, "view.resize", json!({ "width": 640, "height": 400 }));
        run(doc, "edit.deselectAll", json!({}));
    }
    run(&mut alice, "select.objects", json!({ "objects": "Cube" }));
    let shared = run(&mut alice, "presence.local", json!({ "pointer": [320, 200] }));
    let ids = shared["selection"].as_array().unwrap();
    assert_eq!(ids.len(), 1);
    assert!(ids[0].as_str().unwrap().len() > 8, "a KDM object id, not a key: {shared}");
    let pointer = shared["viewport"]["pointer"].as_array().unwrap();
    let point: Vec<f64> = pointer.iter().map(|value| value.as_f64().unwrap()).collect();
    assert!(point.iter().all(|value| value.abs() <= 1.01), "the pointer lands on the cube: {point:?}");

    // Bob's view: Alice outlined in her colour, her pointer and label placed.
    let before = bob.render(0.0, 0.0, 1.0, 640, 400).unwrap();
    let placed = run(
        &mut bob,
        "presence.peers",
        json!({ "peers": [{ "principal": "u:alice", "name": "Alice", "color": "#00a0ff", "selection": ids, "viewport": shared["viewport"] }] }),
    );
    let peer = &placed["peers"][0];
    assert_eq!(peer["name"], "Alice");
    assert_eq!(peer["objects"].as_array().unwrap().len(), 1);
    assert!(peer["label"].is_array() && peer["pointer"].is_array(), "{placed}");
    let after = bob.render(0.0, 0.0, 1.0, 640, 400).unwrap();
    assert_ne!(before, after, "the outline is drawn");
    let blue = after.chunks(4).filter(|pixel| pixel[2] > 200 && pixel[0] < 40).count();
    assert!(blue > 100, "the outline is in Alice's colour ({blue} pixels)");
    assert!(!bob.dirty(), "presence never dirties the scene");

    // The agent is a peer like anyone; unknown ids are ignored; a bad pointer is refused.
    let placed = run(
        &mut bob,
        "presence.peers",
        json!({ "peers": [{ "principal": "agent", "name": "Agent", "color": "#7c5cff", "selection": ["nope"], "agent": { "origin": "agent" } }] }),
    );
    assert_eq!(placed["peers"][0]["agent"], true);
    assert_eq!(placed["peers"][0]["objects"].as_array().unwrap().len(), 0);
    assert!(bob.execute("presence.local", json!({ "pointer": [1, "x"] })).is_err());
}

#[test]
fn edit_mode_shares_the_mesh_and_its_vertices() {
    let mut doc = SceneDocument::open("Room.kscene", &starter()).unwrap();
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [0, 1] }));
    let shared = run(&mut doc, "presence.local", json!({}));
    assert!(shared["viewport"]["editing"].is_string());
    assert_eq!(shared["viewport"]["vertices"], json!([0, 1]));
    assert!(shared["viewport"].get("pointer").is_none());
    let placed = run(
        &mut doc,
        "presence.peers",
        json!({ "peers": [{ "principal": "u:bob", "name": "Bob", "color": "#e33", "selection": [], "viewport": shared["viewport"] }] }),
    );
    assert_eq!(placed["peers"][0]["vertices"].as_array().unwrap().len(), 2, "{placed}");
}

/// KitAgent A20: while the agent edits the scene, the person sees it as a peer of its own, its
/// cursor at what its last change wrote, even from a host that serves no presence. A person's
/// change takes it away, and a host that shows the agent itself gets no second one.
#[test]
fn the_agent_is_a_peer_at_what_it_last_built() {
    let mut doc = SceneDocument::open("Room.kscene", &starter()).unwrap();
    run(&mut doc, "view.resize", json!({ "width": 640, "height": 400 }));
    let agent_peer = |doc: &mut SceneDocument| {
        let placed = run(doc, "presence.place", json!({}));
        placed["peers"].as_array().unwrap().iter().find(|peer| peer["agent"] == true).cloned()
    };
    assert_eq!(agent_peer(&mut doc), None, "no agent before it edits");
    let agent = kition_kit::kdm::Origin::agent("agent");
    doc.execute_as("object.addUvSphere", json!({ "name": "Ball", "location": [0, 0, 1] }), &agent).unwrap();
    let ball = doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Ball").unwrap()["id"].clone();
    let peer = agent_peer(&mut doc).expect("the agent shows once it builds");
    assert_eq!(peer["name"], "Agent");
    assert_eq!(peer["objects"], json!([ball]));
    let [x, y] = [peer["pointer"][0].as_f64().unwrap(), peer["pointer"][1].as_f64().unwrap()];
    assert!((0.0..=640.0).contains(&x) && (0.0..=400.0).contains(&y), "its cursor is in the view: {peer}");
    // Its next change moves it there.
    doc.execute_as("object.addCube", json!({ "name": "Box", "location": [3, 0, 0], "size": 1 }), &agent).unwrap();
    let moved = agent_peer(&mut doc).unwrap();
    assert_ne!(moved["objects"], peer["objects"]);
    assert!(moved["pointer"][0].as_f64().unwrap() != x, "{moved}");
    // A host that shows the agent itself: no second agent.
    run(
        &mut doc,
        "presence.peers",
        json!({ "peers": [{ "principal": "agent", "name": "Claude", "color": "#7c5cff", "selection": [], "agent": { "origin": "agent" } }] }),
    );
    let placed = run(&mut doc, "presence.place", json!({}));
    assert_eq!(placed["peers"].as_array().unwrap().iter().filter(|peer| peer["agent"] == true).count(), 1);
    run(&mut doc, "presence.peers", json!({ "peers": [] }));
    // The person's change takes it away.
    run(&mut doc, "object.translate", json!({ "objects": ["Box"], "offset": [0, 1, 0] }));
    assert_eq!(agent_peer(&mut doc), None);
}

/// Several agents on one scene name themselves (`presence.agent`): each gets a cursor of its own,
/// at what it last built, in its colour; the newest is placed last.
#[test]
fn named_agents_each_get_a_cursor() {
    let mut doc = SceneDocument::open("Room.kscene", &starter()).unwrap();
    run(&mut doc, "view.resize", json!({ "width": 640, "height": 400 }));
    let agent = kition_kit::kdm::Origin::agent("agent");
    let step = |doc: &mut SceneDocument, command: &str, params: Value| doc.execute_as(command, params, &agent).unwrap();
    step(&mut doc, "presence.agent", json!({ "name": "Agent 1", "color": "#ff5a5f" }));
    step(&mut doc, "object.addCube", json!({ "name": "West", "location": [-3, 0, 0], "size": 1 }));
    step(&mut doc, "presence.agent", json!({ "name": "Agent 2" }));
    step(&mut doc, "object.addCube", json!({ "name": "East", "location": [3, 0, 0], "size": 1 }));
    let placed = run(&mut doc, "presence.place", json!({}));
    let agents: Vec<&Value> = placed["peers"].as_array().unwrap().iter().filter(|peer| peer["agent"] == true).collect();
    assert_eq!(agents.iter().map(|peer| peer["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Agent 1", "Agent 2"]);
    assert_eq!(agents[0]["color"], "#ff5a5f");
    assert_eq!(agents[0]["principal"], "agent:Agent 1");
    assert!(agents[1]["color"].as_str().unwrap().starts_with('#'), "a colour picked from the name");
    assert!(agents[0]["pointer"][0].as_f64().unwrap() < agents[1]["pointer"][0].as_f64().unwrap(), "West is left of East");
    // Naming changes nothing in the scene, and a bad name or colour is refused.
    let revision = doc.inspect().unwrap()["objects"].as_array().unwrap().len();
    assert!(doc.execute_as("presence.agent", json!({ "name": "" }), &agent).is_err());
    assert!(doc.execute_as("presence.agent", json!({ "name": "A", "color": "red" }), &agent).is_err());
    assert_eq!(doc.inspect().unwrap()["objects"].as_array().unwrap().len(), revision);
}
