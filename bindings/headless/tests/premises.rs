//! What each call reads or replaces: the kit states, per command family
//! whose code was read for it, the premises of a call (`KitDocument::under`'s `premises`: fields or
//! paths, and positions), so that a colleague's change inside them refuses the agent's write and a
//! change outside them applies. Each family: one write with `basis` after a change made in the
//! file inside its premise (refused, with the reason), and one after a change outside it (applied;
//! without the stated premise the default, every field and position of the target, refused it).
//! Names and indexes into an object's lists (modifiers, constraints) are places with premises: a
//! write by them holds that name or that item.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use serde_json::{Value, json};

const CUBES: usize = 8;

/// One family's pair: on a fresh 8-cube scene, the agent's `setup` (no basis), then an inspect;
/// the colleague's change `inside` (refused with `reason` on the object named `on`), and on another
/// fresh scene its change `outside` (applied). `write` and the changes are built from the scene's
/// ids by name.
struct Family {
    name: &'static str,
    setup: fn(&Ids) -> Vec<Value>,
    write: fn(&Ids) -> Value,
    inside: fn(&Ids) -> Vec<(&'static str, Value)>,
    on: &'static str,
    reason: &'static str,
    outside: fn(&Ids) -> Vec<(&'static str, Value)>,
}

/// The scene's typed ids by name: objects, then materials by their names and each object's
/// modifiers as `<object>/<n>` (counted from 0, as the agent read them before the change).
type Ids = std::collections::BTreeMap<String, String>;

/// The typed ids an agent reads: objects by name, materials by name, modifiers by `<object>/<n>`.
fn typed_ids(details: &Value) -> Ids {
    let mut ids = typed_ids_by_name(details);
    for material in details["materials"].as_array().into_iter().flatten() {
        ids.insert(material["name"].as_str().unwrap().to_owned(), material["id"].as_str().unwrap().to_owned());
    }
    for object in details["objects"].as_array().into_iter().flatten() {
        for (n, modifier) in object["modifiers"].as_array().into_iter().flatten().enumerate() {
            ids.insert(format!("{}/{n}", object["name"].as_str().unwrap()), modifier["id"].as_str().unwrap().to_owned());
        }
    }
    ids
}

async fn check(family: Family) {
    for inside in [true, false] {
        let f = Fixture::new(CUBES);
        let (details, _) = f.inspect().await;
        let ids = typed_ids(&details);
        let setup = (family.setup)(&ids);
        if !setup.is_empty() {
            f.ok("run", json!({ "steps": setup })).await;
        }
        let (details, basis) = f.inspect().await;
        let ids = typed_ids(&details);
        let change = if inside { (family.inside)(&ids) } else { (family.outside)(&ids) };
        f.colleague(&change);
        let answer = f.call("run", json!({ "basis": basis, "steps": [(family.write)(&ids)] })).await;
        if inside {
            let refused = answer.err().unwrap_or_else(|| panic!("{}: refused after {change:?}", family.name));
            let id = ids.get(family.on).cloned().unwrap_or_else(|| family.on.to_owned());
            assert_conflict(&refused, &id, family.reason);
            println!("premises {}: inside refused: {}", family.name, refused["conflicts"]);
        } else {
            let ran = answer.unwrap_or_else(|error| panic!("{}: applied after {change:?}: {error}", family.name));
            println!("premises {}: outside applied; others {}", family.name, ran["others"]);
        }
        f.shutdown().await;
    }
}

fn none(_: &Ids) -> Vec<Value> {
    Vec::new()
}

/// A family closed to agents: its setup is the person's (run on the file as the editor does),
/// and after the colleague's change inside or outside what the write rests on, the agent's write
/// is refused alike, naming `kept`, with the file unchanged. (What the write rests on: wasm
/// `declarations_independent::every_write_rests_on_what_its_handler_reads`.)
async fn refused_family(family: Family, kept: &str) {
    for inside in [true, false] {
        let f = Fixture::new(CUBES);
        let (details, _) = f.inspect().await;
        let ids = typed_ids(&details);
        let steps = (family.setup)(&ids);
        let setup: Vec<(&str, Value)> = steps.iter().map(|step| (step["command"].as_str().unwrap(), step["params"].clone())).collect();
        if !setup.is_empty() {
            f.colleague(&setup);
        }
        let (details, basis) = f.inspect().await;
        let ids = typed_ids(&details);
        let change = if inside { (family.inside)(&ids) } else { (family.outside)(&ids) };
        f.colleague(&change);
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({ "basis": basis, "steps": [(family.write)(&ids)] })).await;
        assert_names_the_kept_way(&refused, kept);
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "{}: nothing written", family.name);
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn transform_holds_the_targets_place_not_its_content() {
    check(Family {
        name: "transform",
        setup: none,
        // C2 stands at [9, 0, 0]: placed 1 m along x.
        write: |ids| json!({ "command": "object.transform", "params": { "ids": [ids["C2"]], "location": [10, 0, 0] } }),
        inside: |ids| vec![("object.translate", json!({ "objects": [ids["C2"]], "offset": [0, 5, 0] }))],
        on: "C2",
        reason: "relocated",
        outside: |ids| {
            vec![("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })), ("material.new", json!({ "name": "M", "assign": false }))]
        },
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn object_properties_hold_the_field_they_write() {
    check(Family {
        name: "object properties",
        setup: none,
        write: |ids| json!({ "command": "object.set", "params": { "ids": [ids["C2"]], "hidden": true } }),
        inside: |ids| vec![("object.hide", json!({ "objects": [ids["C2"]] }))],
        on: "C2",
        reason: "changed",
        outside: |ids| {
            vec![
                ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })),
                ("object.translate", json!({ "objects": [ids["C2"]], "offset": [0, 5, 0] })),
            ]
        },
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_material_assignment_holds_the_slot_and_that_the_material_exists() {
    check(Family {
        name: "materials",
        setup: |_| {
            vec![json!({ "command": "material.new", "params": { "name": "M" } }), json!({ "command": "material.new", "params": { "name": "N" } })]
        },
        write: |ids| json!({ "command": "object.set", "params": { "ids": [ids["C2"]], "material": ids.get("M").cloned().unwrap_or_default() } }),
        inside: |ids| vec![("material.assign", json!({ "material": "N", "objects": [ids["C2"]] }))],
        on: "C2",
        reason: "changed",
        outside: |ids| {
            vec![("material.set", json!({ "material": "M", "roughness": 0.9 })), ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" }))]
        },
    })
    .await;
}

/// The bevel at index 0 and the subdivision at index 1: the agent sets the subdivision's levels by
/// index. A modifier added and moved above it shifts it (the stack told whole): refused. The
/// bevel's width changed (`modifiers.0`): applied.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_modifier_write_by_index_is_refused_naming_id() {
    refused_family(
        Family {
            name: "modifiers",
            setup: |ids| {
                vec![
                    json!({ "command": "modifier.add", "params": { "object": ids["C2"], "kind": "bevel", "width": 0.1 } }),
                    json!({ "command": "modifier.add", "params": { "object": ids["C2"], "kind": "subdivision", "levels": 1 } }),
                ]
            },
            write: |ids| json!({ "command": "modifier.set", "params": { "object": ids["C2"], "index": 1, "levels": 2 } }),
            inside: |ids| {
                vec![
                    ("modifier.add", json!({ "object": ids["C2"], "kind": "solidify", "thickness": 0.1 })),
                    ("modifier.move", json!({ "object": ids["C2"], "index": 2, "to": 0 })),
                ]
            },
            on: "C2",
            reason: "changed",
            outside: |ids| {
                vec![
                    ("modifier.set", json!({ "object": ids["C2"], "index": 0, "width": 0.3 })),
                    ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })),
                ]
            },
        },
        "`id`",
    )
    .await;
}

/// Two Copy Location constraints on C2 (targets C5 and C6): the agent sets the second's influence
/// by index. One added and moved above it: refused. The first's influence changed: applied.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_constraint_write_is_refused_as_not_in_this_round() {
    refused_family(Family {
        name: "constraints",
        setup: |ids| {
            vec![
                json!({ "command": "constraint.add", "params": { "object": ids["C2"], "kind": "copyLocation", "target": ids["C5"], "influence": 0.0 } }),
                json!({ "command": "constraint.add", "params": { "object": ids["C2"], "kind": "copyLocation", "target": ids["C6"], "influence": 0.0 } }),
            ]
        },
        write: |ids| json!({ "command": "constraint.set", "params": { "object": ids["C2"], "index": 1, "influence": 0.0 } }),
        inside: |ids| {
            vec![
                ("constraint.add", json!({ "object": ids["C2"], "kind": "copyLocation", "target": ids["C7"], "influence": 0.0 })),
                ("constraint.move", json!({ "object": ids["C2"], "index": 2, "to": 0 })),
            ]
        },
        on: "C2",
        reason: "changed",
        outside: |ids| {
            vec![("constraint.set", json!({ "object": ids["C2"], "index": 0, "influence": 0.0, "rename": "Theirs" })), ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" }))]
        },
    }, "(constraints)")
    .await;
}

/// An assignment to a vertex group names vertices by index: the mesh subdivided is refused, the
/// object renamed and moved applies.
#[tokio::test(flavor = "multi_thread")]
async fn vertex_groups_hold_the_mesh() {
    check(Family {
        name: "vertex groups",
        setup: |ids| vec![json!({ "command": "vertexGroup.assign", "params": { "id": ids["C2"], "name": "G", "vertices": [1] } })],
        write: |ids| json!({ "command": "vertexGroup.assign", "params": { "id": ids["C2"], "name": "G", "vertices": [0] } }),
        // An assignment names vertices by index: their topology, not where they are
        // (declarations_independent).
        inside: |ids| vec![("mesh.subdivide", json!({ "elements": { "object": ids["C2"], "faces": [0] } }))],
        on: "C2",
        reason: "changed",
        outside: |ids| {
            vec![
                ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })),
                ("object.translate", json!({ "objects": [ids["C2"]], "offset": [0, 5, 0] })),
            ]
        },
    })
    .await;
}

/// A bake shapes the cloth it names from its mesh, on the collision objects where they stand: the
/// mesh subdivided is refused, another object moved applies.
#[tokio::test(flavor = "multi_thread")]
async fn a_cloth_bake_holds_the_mesh_it_shapes() {
    check(Family {
        name: "cloth bake",
        setup: |ids| {
            vec![
                json!({ "command": "physics.world.set", "params": { "frameStart": 1, "frameEnd": 6 } }),
                json!({ "command": "physics.collision.add", "params": { "ids": [ids["C1"]] } }),
                json!({ "command": "physics.cloth.add", "params": { "ids": [ids["C2"]] } }),
            ]
        },
        write: |ids| json!({ "command": "physics.bakeToKeys", "params": { "ids": [ids["C2"]] } }),
        inside: |ids| vec![("mesh.subdivide", json!({ "elements": { "object": ids["C2"], "faces": [0] } }))],
        on: "C2",
        reason: "changed",
        outside: |ids| {
            vec![
                ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })),
                ("object.translate", json!({ "objects": [ids["C5"]], "offset": [0, 5, 0] })),
            ]
        },
    })
    .await;
}

/// `animation.insertKey` (a key of the current transform) is the editor's: the agent's key at
/// frame 10 is refused, naming animation.setKey, after another key at frame 20 or a rename alike.
/// (Effect: wasm `animation.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_transform_insert_key_is_refused_naming_set_key() {
    refused_family(
        Family {
            name: "keyframes",
            setup: none,
            write: |ids| json!({ "command": "animation.insertKey", "params": { "objects": [ids["C2"]], "frame": 10 } }),
            inside: |ids| vec![("animation.insertKey", json!({ "objects": [ids["C2"]], "frame": 20 }))],
            on: "C2",
            reason: "changed",
            outside: |ids| vec![("object.rename", json!({ "object": ids["C2"], "name": "Theirs" }))],
        },
        "animation.setKey",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn light_settings_hold_the_lights_data() {
    check(Family {
        name: "lights and cameras",
        setup: none,
        write: |ids| json!({ "command": "light.set", "params": { "id": ids["Light"], "power": 500 } }),
        inside: |ids| vec![("light.set", json!({ "object": ids["Light"], "color": [1, 0, 0] }))],
        on: "Light",
        reason: "changed",
        outside: |ids| {
            vec![
                ("object.rename", json!({ "object": ids["Light"], "name": "Theirs" })),
                ("object.translate", json!({ "objects": [ids["Light"]], "offset": [0, 1, 0] })),
            ]
        },
    })
    .await;
}

/// Parenting C2 to C5 keeps C2's world transform: it reads both objects' places. C5 moved: refused.
/// Both renamed: applied.
#[tokio::test(flavor = "multi_thread")]
async fn parenting_holds_the_childs_and_the_parents_places() {
    check(Family {
        name: "hierarchy",
        setup: none,
        write: |ids| json!({ "command": "object.parent", "params": { "ids": [ids["C2"]], "parent": ids["C5"] } }),
        inside: |ids| vec![("object.translate", json!({ "objects": [ids["C5"]], "offset": [0, 5, 0] }))],
        on: "C5",
        reason: "relocated",
        outside: |ids| {
            vec![
                ("object.rename", json!({ "object": ids["C2"], "name": "Theirs" })),
                ("object.rename", json!({ "object": ids["C5"], "name": "Parent" })),
            ]
        },
    })
    .await;
}

// ---- Names ----

/// A name names nothing for an agent: its `modifier.set` of `object: "C2"`, `index: 0` is
/// refused, naming the modifier's `id`, after another agent's swap, rename of another object or
/// rename away alike (those renames, by `object.rename`, are refused too), and the file is
/// unchanged. (Names on the editor's path: wasm `object_params`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_modifier_write_by_a_name_is_refused_naming_id() {
    for how in ["swap", "other", "away"] {
        let f = Fixture::new(CUBES);
        let (details, _) = f.inspect().await;
        let ids = ids_by_name(&details);
        let (c2, c3) = (ids["C2"], ids["C3"]);
        // The bevels are the person's.
        f.colleague(&[("modifier.add", json!({ "object": c2, "kind": "bevel" })), ("modifier.add", json!({ "object": c3, "kind": "bevel" }))]);
        let (_, basis) = f.inspect().await;
        let rename = |id: u64, name: &str| json!({ "command": "object.rename", "params": { "object": id, "name": name } });
        let steps = match how {
            "swap" => vec![rename(c2, "Swap"), rename(c3, "C2"), rename(c2, "C3")],
            "other" => vec![rename(ids["C4"], "Theirs")],
            _ => vec![rename(c2, "Theirs")],
        };
        let other = f.refused_by("agent-other", "run", json!({ "steps": steps })).await;
        assert_names_the_kept_way(&other, "object.set");
        let step = json!({ "command": "modifier.set", "params": { "object": "C2", "index": 0, "width": 0.3 } });
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({ "basis": basis, "steps": [step] })).await;
        assert_names_the_kept_way(&refused, "`id`");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

// ---- The object model's writable fields ----

/// An object's kind, parent and material are ids and an enum the kit's commands keep consistent
/// (a parent with its parent inverse, a material that exists, a kind with its data): the object
/// model marks them read-only, so a `scene_batch` that sets one is refused and
/// kition-env never samples a task that sets one to a number ("Change the parent of the object
/// named "Light" to 2."). The commands still set them (`object.parent`, `material.assign`).
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_cannot_set_an_objects_kind_parent_or_material() {
    let f = Fixture::new(CUBES);
    let (details, _) = f.inspect().await;
    let ids = typed_ids_by_name(&details);
    for (field, value) in [("parent", json!(2)), ("material", json!(1)), ("kind", json!("light"))] {
        let answer = f.batch(json!({ "ops": [{ "op": "set", "target": ids["C2"], "field": field, "value": value }] })).await;
        let refused = answer.err().unwrap_or_else(|| panic!("a batch set {field}"));
        println!("premises read-only: batch set {field}: {}", refused["error"]["message"]);
    }
    f.ok("run", json!({ "steps": [{ "command": "object.parent", "params": { "ids": [ids["C2"]], "parent": ids["C3"] } }] })).await;
    f.shutdown().await;
}

/// Raw `scene_batch` operations need a per-type `batchOps` premise contract (kition-sdk
/// call-context.md, "Isolated Planning And Raw Batches"). Every raw batch is followed by the
/// scene's repair, which lets go of references to objects, materials, images, node groups and
/// actions that are gone: a field whose value the repair reads that way (an object's `data`) has
/// no contract and is refused before anything runs; a field it never reads (a name) is direct; a
/// delete is held as the kit's own delete command holds it (`edit.delete`).
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_runs_only_what_its_premise_contract_declares() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let ids = typed_ids_by_name(&details);
    let before = std::fs::read(f.file()).unwrap();
    // A valid value (a mesh object's data names its kind), so the model's scratch check passes and
    // the refusal is the missing contract's.
    let refused = f.batch_refused(json!({ "ops": [{ "op": "set", "target": ids["C2"], "field": "data", "value": { "kind": "mesh" } }] })).await;
    // Refused before it runs: kition-kits first lets the model check the raw operation on a scratch
    // copy and answers that check's error when there is one, else that no contract is declared.
    println!("premises batchOps: data refused: {}", refused["error"]);
    assert!(matches!(refused["error"]["code"].as_str(), Some("conflict" | "invalid-op")), "{refused}");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refused batch writes nothing");
    f.batch_ok(json!({ "basis": basis, "ops": [{ "op": "set", "target": ids["C2"], "field": "name", "value": "Renamed" }] })).await;
    assert_eq!(typed_object_on_disk(&f.file(), &ids["C2"]).unwrap()["name"], "Renamed");
    f.batch_ok(json!({ "ops": [{ "op": "delete", "target": ids["C3"] }] })).await;
    assert!(typed_object_on_disk(&f.file(), &ids["C3"]).is_none());
    f.shutdown().await;
}

// ---- Comment threads ----

/// A run of one step of `command`.
fn step(command: &str, params: Value) -> Value {
    json!({ "steps": [{ "command": command, "params": params }] })
}

/// Thread `id` as comment.list reads it.
async fn thread(f: &Fixture, id: &str) -> Value {
    let listed = f.ok("run", step("comment.list", json!({}))).await;
    listed["completed"][0]["result"]["threads"]
        .as_array()
        .and_then(|threads| threads.iter().find(|thread| thread["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("no thread {id} in {listed}"))
}

/// The bodies of thread `id`'s comments, in order.
async fn bodies(f: &Fixture, id: &str) -> Vec<String> {
    thread(f, id).await["comments"].as_array().unwrap().iter().map(|comment| comment["body"].as_str().unwrap().to_owned()).collect()
}

/// The ids a conflict refusal names.
fn conflicts(refused: &Value) -> Vec<String> {
    refused["conflicts"].as_array().into_iter().flatten().filter_map(|conflict| id_text(&conflict["id"])).collect()
}

/// Two writers on the comment threads, through the real tools with `basis`: `comment.reply` and
/// `comment.resolve` on a thread another writer resolved or reopened since the basis are refused as
/// a conflict naming the thread by its `thread:` id, and the thread is as the other writer left
/// it; after another writer's change of another thread they apply, and both changes are kept.
/// `comment.edit` of the agent's own comment applies beside another writer's resolve of another
/// thread. Without a premise on the thread, a write by its id held nothing and another writer's
/// resolve was overwritten without a word.
#[tokio::test(flavor = "multi_thread")]
async fn comment_writes_hold_the_thread_they_name_against_another_writer() {
    let f = Fixture::new(2);
    let add = |body: &str| step("comment.add", json!({ "anchor": { "page": "scene" }, "body": body }));
    let mine = f.ok("run", add("Mine")).await["completed"][0]["result"]["id"].as_str().unwrap().to_owned();
    let theirs = f.call_by("other", "run", add("Theirs")).await["completed"][0]["result"]["id"].as_str().unwrap().to_owned();
    assert!(mine.starts_with("thread:") && theirs.starts_with("thread:"), "{mine} {theirs}");
    for (command, params, their_resolved) in
        [("comment.reply", json!({ "id": mine, "body": "Done." }), true), ("comment.resolve", json!({ "id": mine, "resolved": true }), false)]
    {
        let (_, basis) = f.inspect().await;
        f.call_by("other", "run", step("comment.resolve", json!({ "id": mine, "resolved": their_resolved }))).await;
        let before = thread(&f, &mine).await;
        let mut write = step(command, params.clone());
        write["basis"] = json!(basis);
        let refused = f.call("run", write.clone()).await.err().unwrap_or_else(|| panic!("{command} on a thread another writer changed ran"));
        assert_eq!(refused["error"]["code"], "conflict", "{command}: {refused}");
        assert!(conflicts(&refused).contains(&mine), "{command}: the thread by its typed id {mine}: {refused}");
        assert_eq!(thread(&f, &mine).await, before, "{command}: nothing written");
        let (_, basis) = f.inspect().await;
        f.call_by("other", "run", step("comment.reply", json!({ "id": theirs, "body": command }))).await;
        write["basis"] = json!(basis);
        f.ok("run", write).await;
        assert_eq!(bodies(&f, &theirs).await.last().map(String::as_str), Some(command), "{command}: theirs is kept");
    }
    let now = thread(&f, &mine).await;
    assert_eq!(now["resolved"], true, "{now}");
    assert!(bodies(&f, &mine).await.iter().any(|body| body == "Done."), "{now}");
    let comment = now["comments"][0]["id"].as_str().unwrap().to_owned();
    assert!(comment.starts_with("comment:"), "{now}");
    let (_, basis) = f.inspect().await;
    f.call_by("other", "run", step("comment.resolve", json!({ "id": theirs }))).await;
    f.ok("run", json!({ "basis": basis, "steps": [{ "command": "comment.edit", "params": { "id": comment, "body": "Mine, edited" } }] })).await;
    assert_eq!(bodies(&f, &mine).await[0], "Mine, edited");
    assert_eq!(thread(&f, &theirs).await["resolved"], true, "theirs is kept");
    f.shutdown().await;
}
