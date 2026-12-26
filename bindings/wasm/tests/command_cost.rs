//! What a command costs does not grow with the meshes it leaves alone: renaming, moving and keying
//! one object takes the same work beside twenty finely divided spheres as beside twenty coarse ones.
//! Each command used to walk every edge of every mesh several times (its reads counted them, its
//! checks and its undo step compared them), so in a scene of 300,000 vertices a new name took
//! seconds.
//!
//! The work is counted by this thread's processor time, not by the clock, so what else runs on the
//! machine does not count.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const MESHES: usize = 20;
/// More would mean that a command still walks the meshes it leaves alone: these have 380 times the
/// vertices.
const LIMIT: f64 = 3.0;

/// A command's parameters in each round.
type Params = fn(usize) -> Value;

/// The seconds a processor has spent on this thread.
fn worked() -> f64 {
    let spent = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    spent.tv_sec as f64 + spent.tv_nsec as f64 * 1e-9
}

/// A scene of [`MESHES`] spheres, read once.
fn spheres(segments: u32, rings: u32) -> SceneDocument {
    let mut doc = SceneDocument::create("Scene.kscene", 320, 180).unwrap();
    for n in 0..MESHES {
        let place = json!([3 * n, 0, 0]);
        doc.execute("object.addUvSphere", json!({ "segments": segments, "rings": rings, "name": format!("Ball {n}"), "location": place })).unwrap();
    }
    doc.inspect().unwrap();
    doc
}

/// The work of one command and the read after it, the least of several.
fn cost(doc: &mut SceneDocument, command: &str, params: impl Fn(usize) -> Value) -> f64 {
    let person = Origin::person("person:cost");
    (0..6)
        .map(|round| {
            let before = worked();
            doc.execute_as(command, params(round), &person).unwrap();
            doc.inspect().unwrap();
            worked() - before
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn a_command_costs_the_same_beside_large_meshes() {
    let (mut coarse, mut fine) = (spheres(8, 6), spheres(160, 101));
    let vertices = |doc: &SceneDocument| doc.inspect().unwrap()["objects"].as_array().unwrap().last().unwrap()["mesh"]["vertices"].as_u64().unwrap();
    assert!(vertices(&fine) > 300 * vertices(&coarse), "{} and {}", vertices(&fine), vertices(&coarse));
    let commands: [(&str, Params); 3] = [
        (
            "object.rename",
            |round| json!({ "object": format!("Ball 0{}", " again".repeat(round)), "name": format!("Ball 0{}", " again".repeat(round + 1)) }),
        ),
        ("object.transform", |round| json!({ "objects": ["Ball 1"], "location": [round, 1, 2] })),
        ("animation.setKey", |round| json!({ "object": "Ball 2", "property": "location", "frame": 1 + round, "value": [round, 1, 2] })),
    ];
    for (command, params) in commands {
        let (small, large) = (cost(&mut coarse, command, params), cost(&mut fine, command, params));
        println!("{command}: {:.2} ms beside coarse meshes, {:.2} ms beside fine ones", small * 1e3, large * 1e3);
        assert!(large < small * LIMIT, "{command}: {:.2} ms and {:.2} ms", small * 1e3, large * 1e3);
    }
}
