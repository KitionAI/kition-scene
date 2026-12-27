//! Rigid bodies as an agent works with them, through the kits' MCP server's tools and the
//! `kition-scene` executable: blocks on a slope, named by id, simulated and keyed in one
//! `scene_run`; where they are at any frame is read from the keys, stays when the file is saved
//! and opened again, and is in the exported model.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kit::KitDocument;
use kition_kits::tools::CallOptions;
use serde_json::{Value, json};

const LAST: u64 = 60;
const BLOCKS: usize = 6;

/// The steps that make a slope and [`BLOCKS`] blocks above it.
fn build() -> Vec<Value> {
    let mut steps = vec![json!({ "command": "mesh.add", "as": "slope", "params": {
        "shape": "grid", "size": 16, "rotation": [0, 18, 0], "location": [0, 0, -4], "name": "Slope" } })];
    for n in 0..BLOCKS {
        steps.push(json!({ "command": "mesh.add", "as": format!("block{n}"), "params": {
            "shape": "cube", "size": 0.5, "location": [-3.0 + 0.2 * n as f64, 0.3 * n as f64, -1.5 + 0.7 * n as f64],
            "rotation": [10 * n, 25, 5 * n], "name": format!("Block {n}") } }));
    }
    steps
}

/// The steps that make them rigid bodies and key their fall.
fn simulate() -> Vec<Value> {
    let blocks: Vec<String> = (0..BLOCKS).map(|n| format!("$block{n}")).collect();
    vec![
        json!({ "command": "physics.world.set", "params": { "gravity": [0, 0, -9.81], "frameStart": 1, "frameEnd": LAST } }),
        json!({ "command": "physics.rigidBody.add", "params": { "ids": ["$slope"], "kind": "passive", "shape": "mesh", "friction": 0.3 } }),
        json!({ "command": "physics.rigidBody.add", "params": { "ids": blocks, "kind": "active", "mass": 2, "friction": 0.3 } }),
        json!({ "command": "physics.bakeToKeys", "params": { "ids": blocks } }),
    ]
}

/// The value of `id`'s `property` at `frame`: the straight line between the keys an agent reads.
fn at(details: &Value, id: &str, property: &str, frame: f64) -> [f64; 3] {
    let channels = details["animation"]["channels"].as_array().unwrap();
    let channel =
        channels.iter().find(|channel| channel["id"] == id && channel["property"] == property).unwrap_or_else(|| panic!("{property} of {id}"));
    let keys: Vec<(f64, [f64; 3])> = channel["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| (key["frame"].as_f64().unwrap(), std::array::from_fn(|axis| key["value"][axis].as_f64().unwrap())))
        .collect();
    let next = keys.iter().position(|(at, _)| *at >= frame).unwrap_or(keys.len() - 1);
    let (from, to) = (keys[next.saturating_sub(1)], keys[next]);
    let part = if to.0 > from.0 { (frame - from.0) / (to.0 - from.0) } else { 1.0 };
    std::array::from_fn(|axis| from.1[axis] + (to.1[axis] - from.1[axis]) * part)
}

#[tokio::test(flavor = "multi_thread")]
async fn blocks_fall_on_a_slope_and_stay_where_they_fell() {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    let ran = fx.ok("run", json!({ "steps": build().into_iter().chain(simulate()).collect::<Vec<_>>() })).await;
    let baked = ran["completed"].as_array().unwrap().last().unwrap()["result"].clone();
    assert_eq!(baked["ids"].as_array().map(Vec::len), Some(BLOCKS), "typed ids of what is keyed: {baked}");
    assert_eq!((baked["frameStart"].as_u64(), baked["frameEnd"].as_u64()), (Some(1), Some(LAST)), "{baked}");

    // Read: the settings by id, and each block's place at any frame.
    let (details, _) = fx.inspect().await;
    let names = typed_ids_by_name(&details);
    let physics = &details["physics"];
    assert_eq!(physics["world"]["frameEnd"], LAST);
    assert!(physics.get("state").is_none() && physics.get("frames").is_none(), "a person's bake is not an agent's: {physics}");
    let slope = physics["objects"].as_array().unwrap().iter().find(|body| body["id"] == json!(names["Slope"])).unwrap();
    assert_eq!((&slope["rigidBody"]["kind"], &slope["rigidBody"]["shape"]), (&json!("passive"), &json!("mesh")));
    let tilt = 18f64.to_radians();
    for n in 0..BLOCKS {
        let id = &names[&format!("Block {n}")];
        let (first, last) = (at(&details, id, "location", 1.0), at(&details, id, "location", LAST as f64));
        assert!(first[2] - last[2] > 1.0, "Block {n} fell: {first:?} to {last:?}");
        assert!(last[0] > first[0] + 0.1, "and slid down the slope: {first:?} to {last:?}");
        // How far its middle is above the slope's surface.
        let above = (last[2] + 4.0) * tilt.cos() + last[0] * tilt.sin();
        assert!(above > 0.2, "Block {n} is on the slope, not through it: {above} m");
    }

    // Saved, and read by another engine: the same places, frame by frame, with nothing to bake.
    let mut reopened = on_disk(&fx.file());
    for frame in [1, 7, 23, 40, LAST] {
        reopened.execute("frame.set", json!({ "frame": frame })).unwrap();
        let shown = reopened.inspect().unwrap();
        for n in 0..BLOCKS {
            let name = format!("Block {n}");
            let object = shown["objects"].as_array().unwrap().iter().find(|object| object["name"] == json!(name)).unwrap();
            let read = at(&details, &names[&name], "location", frame as f64);
            for axis in 0..3 {
                let shown = object["worldLocation"][axis].as_f64().unwrap();
                assert!((shown - read[axis]).abs() < 1e-3, "{name} at frame {frame}: {shown} for {}", read[axis]);
            }
        }
    }

    // In the exported model: an animation with a translation and a rotation of each block.
    fx.ok("export", json!({ "to": "Blocks.glb" })).await;
    let glb = std::fs::read(fx.workspace.join("Blocks.glb")).unwrap();
    assert_eq!(&glb[..4], b"glTF");
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let model: Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
    let channels: Vec<&Value> =
        model["animations"].as_array().unwrap().iter().flat_map(|animation| animation["channels"].as_array().unwrap()).collect();
    for path in ["translation", "rotation"] {
        let moved = channels.iter().filter(|channel| channel["target"]["path"] == path).count();
        assert!(moved >= BLOCKS, "{moved} nodes have a {path}");
    }
    fx.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_scene_is_simulated_again() {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    fx.ok("run", json!({ "steps": build().into_iter().chain(simulate()).collect::<Vec<_>>() })).await;
    let (before, _) = fx.inspect().await;
    let names = typed_ids_by_name(&before);
    let blocks: Vec<&String> = (0..BLOCKS).map(|n| &names[&format!("Block {n}")]).collect();
    // On the moon: the same start, a slower fall.
    fx.ok(
        "run",
        json!({ "steps": [
            { "command": "physics.world.set", "params": { "gravity": [0, 0, -1.62] } },
            { "command": "physics.rigidBody.add", "params": { "ids": blocks, "kind": "active" } },
            { "command": "physics.bakeToKeys", "params": {} },
        ] }),
    )
    .await;
    let (after, _) = fx.inspect().await;
    for (n, id) in blocks.iter().enumerate() {
        assert_eq!(at(&after, id, "location", 1.0), at(&before, id, "location", 1.0), "Block {n} starts where it did");
        assert!(at(&after, id, "location", 12.0)[2] > at(&before, id, "location", 12.0)[2] + 0.1, "Block {n} falls slower");
    }
    // Out of the physics, the motion stays.
    fx.ok("run", json!({ "steps": [{ "command": "physics.rigidBody.remove", "params": { "ids": blocks } }] })).await;
    let (removed, _) = fx.inspect().await;
    assert_eq!(removed["animation"]["channels"], after["animation"]["channels"]);
    assert_eq!(removed["physics"]["objects"].as_array().map(Vec::len), Some(1), "only the slope is a body: {}", removed["physics"]);
    fx.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_cannot_simulate_is_refused_with_the_way() {
    let fx = Fixture::from_bytes(&scene(1), CallOptions::default());
    let step = |command: &str, params: Value| json!({ "steps": [{ "command": command, "params": params }] });
    let (details, _) = fx.inspect().await;
    let cube = typed_ids_by_name(&details)["C0"].clone();
    let refused = fx.refused("run", step("physics.bakeToKeys", json!({}))).await;
    assert_names_the_kept_way(&refused, "physics.rigidBody.add");
    let refused = fx.refused("run", step("physics.bakeToKeys", json!({ "ids": [cube] }))).await;
    assert_names_the_kept_way(&refused, "a rigid body that is active");
    // The editor's own bake, which a file does not keep.
    for command in ["physics.bake", "physics.bakeStep"] {
        let refused = fx.refused("run", step(command, json!({}))).await;
        assert_names_the_kept_way(&refused, "physics.bakeToKeys");
    }
    let refused = fx.refused("run", step("physics.rigidBody.set", json!({ "ids": [cube], "mass": 3 }))).await;
    assert_names_the_kept_way(&refused, "physics.rigidBody.add");
    fx.shutdown().await;
}

fn world_and_wind() -> [Value; 2] {
    [
        json!({ "command": "physics.world.set", "params": { "frameEnd": 90 } }),
        json!({ "command": "physics.field.new", "params": { "kind": "wind", "strength": 9 } }),
    ]
}

fn check_wind(fx: &Fixture, end: u32) {
    let reopened = on_disk(&fx.file()).inspect().unwrap();
    let physics = &reopened["physics"];
    assert_eq!(physics["world"]["frameEnd"], end);
    assert_eq!(physics["objects"].as_array().unwrap().len(), 1);
    let field = &physics["objects"][0]["field"];
    assert_eq!(field["kind"], "wind");
    assert_eq!(field["strength"].as_f64(), Some(9.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn guarded_wind_and_world_settings_work_in_either_order() {
    let [world, wind] = world_and_wind();
    for steps in [[wind.clone(), world.clone()], [world, wind]] {
        let fx = Fixture::new(0);
        let (_, basis) = fx.inspect().await;
        fx.ok("run", json!({ "basis": basis, "steps": steps })).await;
        check_wind(&fx, 90);
        fx.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn guarded_wind_is_independent_of_a_colleagues_world_edit() {
    let fx = Fixture::new(0);
    let (_, basis) = fx.inspect().await;
    fx.colleague(&[("physics.world.set", json!({ "frameEnd": 120 }))]);
    let before = std::fs::read(fx.file()).unwrap();
    let [world, wind] = world_and_wind();
    let refused = fx.refused("run", json!({ "basis": basis, "steps": [world, wind] })).await;
    assert_eq!(refused["error"]["code"], "conflict", "{refused}");
    assert_eq!(std::fs::read(fx.file()).unwrap(), before);

    fx.ok("run", json!({ "basis": basis, "steps": [wind] })).await;
    check_wind(&fx, 120);
    fx.shutdown().await;
}

/// A run that fails part way takes back its own steps, and leaves the agent the steps of the runs
/// before it to undo.
// regressions/issue-failed-run-drops-undo
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_run_leaves_the_agent_its_undo_steps() {
    let fx = Fixture::new(1);
    let cube = typed_ids_by_name(&fx.inspect().await.0)["C0"].clone();
    let add = |name: &str| json!({ "command": "mesh.add", "params": { "shape": "cube", "name": name } });
    fx.ok("run", json!({ "steps": [add("First")] })).await;
    // The cube is no rigid body, so nothing of it can be keyed.
    let bake = json!({ "command": "physics.bakeToKeys", "params": { "ids": [cube] } });
    let refused = fx.refused("run", json!({ "steps": [add("Second"), bake] })).await;
    assert_eq!(refused["rolledBack"].as_array().map(Vec::len), Some(1), "{refused}");
    let after = ids_by_name(&fx.inspect().await.0);
    assert!(after.contains_key("First") && !after.contains_key("Second"), "{after:?}");
    fx.ok("run", json!({ "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    let undone = ids_by_name(&fx.inspect().await.0);
    assert!(undone.contains_key("C0") && !undone.contains_key("First"), "the run before the failed one is undone: {undone:?}");
    fx.shutdown().await;
}
