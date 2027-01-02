//! The premise guard and receipts when the `.kscene` file itself changes: a
//! colleague's program, an engine of this kit that shares nothing with the server under test,
//! opens the scene, edits it and writes it back, so the server sees only a changed file. The agent
//! works through the kits' MCP server's tools (`kition_kits::tools::call_as`, the library
//! `kition mcp` serves) on the `kition-scene` executable, holding the ids and the `revision`
//! of an inspect made before the colleague's edit.
//!
//! Kition Scene's addresses: objects by id (tool ids, stored in the file), each write holding
//! what its command reads or replaces; object names (the premise holds the name of the object a
//! name names now); a mesh's vertices and faces by index (`elements`, whose premise is the mesh's
//! derived `~topology`); an object by a world point (`pick`, a place told by `covers`: the guard
//! asks the kit what was at the point at `basis`). An object's location, rotation, scale, parent and
//! parent inverse are its `position` fields: a colleague's change of one is a move (`relocated`),
//! which a position-independent command by id (a name, a material slot) is not refused for.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::collections::BTreeMap;
use std::time::Instant;

use common::*;
use kition_kits::tools::{CallOptions, Guard};
use serde_json::{Value, json};

const CUBES: usize = 8;

fn rename(object: impl Into<Value>, name: &str) -> Value {
    json!({ "command": "object.rename", "params": { "object": object.into(), "name": name } })
}

fn rename_at(at: [f64; 3], name: &str) -> Value {
    json!({ "command": "object.rename", "params": { "pick": at, "name": name } })
}

/// The faces of mesh `id` in the file, as a new engine reads it (vertex indexes per face).
fn faces_on_disk(file: &std::path::Path, id: u64) -> Vec<Vec<u32>> {
    let doc = on_disk(file);
    doc.scene().object(u32::try_from(id).unwrap()).unwrap().mesh().unwrap().faces.iter().map(|face| face.to_vec()).collect()
}

fn name_on_disk(file: &std::path::Path, id: u64) -> String {
    object_on_disk(file, id).unwrap()["name"].as_str().unwrap().to_owned()
}

/// A rename by the object's typed id (`object.set`); a name names nothing for an agent.
fn rename_id(object: &str, name: &str) -> Value {
    json!({ "command": "object.set", "params": { "ids": [object], "name": name } })
}

fn extrude_id(object: &str, face: u64) -> Value {
    json!({ "command": "mesh.extrude", "params": { "id": object, "faces": [face], "distance": 0.5 } })
}

/// The faces of mesh `id` in the file, as a new engine reads it (vertex indexes per face).
fn faces_on_disk_id(file: &std::path::Path, id: &str) -> Vec<Vec<u32>> {
    let doc = on_disk(file);
    doc.scene().object(u32::try_from(number(id)).unwrap()).unwrap().mesh().unwrap().faces.iter().map(|face| face.to_vec()).collect()
}

fn location_on_disk_id(file: &std::path::Path, id: &str) -> Value {
    typed_object_on_disk(file, id).unwrap()["location"].clone()
}

fn name_on_disk_id(file: &std::path::Path, id: &str) -> String {
    typed_object_on_disk(file, id).unwrap()["name"].as_str().unwrap().to_owned()
}

/// The conflicts' reasons, joined.
fn reasons(refused: &Value) -> String {
    refused["conflicts"].as_array().unwrap().iter().map(|c| c["reason"].as_str().unwrap().to_owned()).collect::<Vec<_>>().join("+")
}

// ---- 1. An unrelated object ----

/// The colleague renames C5 and moves C6; the agent's writes on C2 with `basis` apply (a rename,
/// and a move by id through `on`), and `others` names the colleague's objects only.
#[tokio::test(flavor = "multi_thread")]
async fn a_colleagues_change_of_another_object_applies_and_others_names_it() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let names = typed_ids_by_name(&details);
    let (mine, renamed, moved) = (names["C2"].clone(), names["C5"].clone(), names["C6"].clone());
    f.colleague(&[("object.rename", json!({ "object": renamed, "name": "Theirs" }))]);
    let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    let others = &ran["others"];
    assert_eq!(others["by"], json!(["outside"]), "{ran}");
    assert_eq!(ids(&others["changed"]), std::slice::from_ref(&renamed), "{others}");
    assert!(others.get("unnamed").is_none(), "{others}");
    println!("s1: others for one unrelated rename: {} bytes: {others}", others.to_string().len());
    f.colleague(&[("object.translate", json!({ "objects": [moved], "offset": [0, 0, 2] }))]);
    let ran = f
        .ok(
            "run",
            json!({ "basis": revision(&ran), "steps": [{ "command": "object.transform", "params": { "ids": [mine], "location": [10, 0, 0] } }] }),
        )
        .await;
    assert_eq!(ids(&ran["others"]["changed"]), std::slice::from_ref(&moved), "{ran}");
    println!("s1: others for one unrelated move: {} bytes: {}", ran["others"].to_string().len(), ran["others"]);
    assert_eq!(name_on_disk_id(&f.file(), &mine), "Mine");
    assert_eq!(location_on_disk_id(&f.file(), &mine), json!([10.0, 0.0, 0.0]));
    f.shutdown().await;
}

// ---- 2. The target's same field ----

/// The colleague renames the target, then the agent renames it with the `basis` of an inspect that
/// showed the old name: refused as `changed`, nothing written; the retry after an inspect applies.
/// The same for the target's location along one axis: refused as `relocated` (a leaf of a
/// position field, `location.1`, is a move; it was `changed`).
#[tokio::test(flavor = "multi_thread")]
async fn a_colleagues_change_of_the_targets_field_is_refused_and_the_retry_applies() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("object.rename", json!({ "object": mine, "name": "Theirs" }))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    assert_conflict(&refused, &mine.to_string(), "changed");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    println!("s2: refused changed: {} bytes: {refused}", refused.to_string().len());
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    assert_eq!(name_on_disk_id(&f.file(), &mine), "Mine");

    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.transform", json!({ "objects": [mine], "location": [9, 9, 0] }))]);
    // C2 stood at [9, 0, 0]: one coordinate changes.
    let step = json!({ "command": "object.transform", "params": { "ids": [mine], "location": [1, 1, 0] } });
    let refused = f.refused("run", json!({ "basis": basis, "steps": [step] })).await;
    assert_conflict(&refused, &mine.to_string(), "relocated");
    println!("s2: location: refused {}", refused["conflicts"]);
    assert_eq!(location_on_disk_id(&f.file(), &mine), json!([9.0, 9.0, 0.0]), "the colleague's location kept");
    f.shutdown().await;
}

/// `object.hide` is the editor's, and a number, its digits or `on` name nothing for an agent: the
/// agent's hide of the target in each form is refused, naming object.set, after the colleague's
/// hide or rename alike, and the file is unchanged. (The hidden field's premise: wasm
/// `declarations_independent` row object.hide; by the typed id: `object_properties_hold_the_field_they_write`
/// in premises.rs.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_hide_by_number_digits_or_on_is_refused_naming_object_set() {
    for theirs in ["hide", "rename"] {
        let f = Fixture::new(CUBES);
        let (details, basis) = f.inspect().await;
        let mine = ids_by_name(&details)["C2"];
        if theirs == "hide" {
            f.colleague(&[("object.hide", json!({ "objects": [mine] }))]);
        } else {
            f.colleague(&[("object.rename", json!({ "object": mine, "name": "Theirs" }))]);
        }
        for (how, step) in [
            ("digits in objects", json!({ "command": "object.hide", "params": { "objects": [mine.to_string()] } })),
            ("on", json!({ "command": "object.hide", "on": [mine] })),
            ("a number in objects", json!({ "command": "object.hide", "params": { "objects": [mine] } })),
        ] {
            let before = std::fs::read(f.file()).unwrap();
            let refused = f.refused("run", json!({ "basis": basis, "steps": [step] })).await;
            assert_names_the_kept_way(&refused, "object.set");
            assert_eq!(std::fs::read(f.file()).unwrap(), before, "{how}");
        }
        f.shutdown().await;
    }
}

// ---- 3. The target deleted ----

#[tokio::test(flavor = "multi_thread")]
async fn a_colleague_deleting_the_target_is_refused_as_deleted() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("edit.delete", json!({ "objects": [mine] }))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    assert_conflict(&refused, &mine.to_string(), "deleted");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    println!("s3: refused deleted: {}", refused["conflicts"]);
    f.shutdown().await;
}

// ---- 4. The target moved ----
//
// A change of one coordinate of a `position` json field is told at its leaf
// (`location.0`) and is a move, as a move along three axes (told whole) is. The scenarios below
// move along one axis.

/// The colleague moves the target C2 30 m along x; the agent renames it by id (`object.rename`,
/// declared position-independent): applied, `others` telling the move.
#[tokio::test(flavor = "multi_thread")]
async fn s4a_a_rename_by_id_after_a_move_of_the_target_applies() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("object.translate", json!({ "objects": [mine], "offset": [30, 0, 0] }))]);
    let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    assert_eq!(ids(&ran["others"]["changed"]), std::slice::from_ref(&mine), "{ran}");
    println!("s4a: rename by id after a move along x: applied; others {}", ran["others"]);
    // Moved along all three axes, the move is told whole and is a move: the rename applies.
    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.translate", json!({ "objects": [mine], "offset": [1, 1, 1] }))]);
    let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    println!("s4a: rename by id after a move along x, y and z: applied; others {}", ran["others"]);
    f.shutdown().await;
}

/// The same move; a move by id (`object.transform`) is refused as `relocated` (it was `changed`).
#[tokio::test(flavor = "multi_thread")]
async fn s4b_a_move_by_id_after_a_move_of_the_target_is_refused() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("object.translate", json!({ "objects": [mine], "offset": [30, 0, 0] }))]);
    let refused = f
        .refused("run", json!({ "basis": basis, "steps": [{ "command": "object.transform", "params": { "ids": [mine], "location": [10, 0, 0] } }] }))
        .await;
    assert_conflict(&refused, &mine.to_string(), "relocated");
    assert_eq!(location_on_disk_id(&f.file(), &mine), json!([39.0, 0.0, 0.0]), "nothing written");
    println!("s4b: translate by id refused: {}", refused["conflicts"]);
    f.shutdown().await;
}

/// The same move; an agent's write by the world point where the target stood (`pick`) is refused,
/// naming object.set; nothing written. (`pick` on the editor's path: wasm `places.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn s4c_an_agents_write_by_point_after_a_move_of_the_target_is_refused_naming_object_set() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = ids_by_name(&details)["C2"];
    f.colleague(&[("object.translate", json!({ "objects": [mine], "offset": [30, 0, 0] }))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_at(spot(2), "Picked")] })).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    f.shutdown().await;
}

/// The colleague moves C2 away and C3 to where C2 stood (along x, then along all three axes); the
/// agent's write by that point is refused, naming object.set, and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn s4d_an_agents_write_by_point_after_another_object_took_the_place_is_refused_naming_object_set() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let names = ids_by_name(&details);
    let (mine, other) = (names["C2"], names["C3"]);
    f.colleague(&[
        ("object.translate", json!({ "objects": [mine], "offset": [60, 0, 0] })),
        ("object.translate", json!({ "objects": [other], "offset": [-3, 0, 0] })),
    ]);
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_at(spot(2), "Picked")] })).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert_eq!(name_on_disk(&f.file(), other), "C3", "nothing written");
    let (_, basis) = f.inspect().await;
    let c4 = names["C4"];
    f.colleague(&[
        ("object.translate", json!({ "objects": [other], "offset": [0, 30, 1] })),
        ("object.transform", json!({ "objects": [c4], "location": [spot(2)[0], spot(2)[1], 0.25] })),
    ]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_at(spot(2), "Picked2")] })).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    f.shutdown().await;
}

// ---- 5. The target mesh's topology ----

/// The colleague subdivides the target's mesh (6 faces become 24), or deletes one of its faces:
/// the agent's extrude of face 0 by index (`elements`) is refused as `changed` on the mesh's
/// topology (`~topology`; it was `relocated` on the whole mesh), and
/// the saved file proves nothing was written; a rename of the object by id applies.
#[tokio::test(flavor = "multi_thread")]
async fn a_topology_change_refuses_a_write_by_element_index() {
    for theirs in [json!({ "command": "mesh.subdivide" }), json!({ "command": "mesh.deleteFaces", "faces": [3] })] {
        let f = Fixture::new(CUBES);
        let (details, basis) = f.inspect().await;
        let mine = typed_ids_by_name(&details)["C2"].clone();
        let command = theirs["command"].as_str().unwrap();
        let mut elements = json!({ "object": mine });
        if let Some(faces) = theirs.get("faces") {
            elements["faces"] = faces.clone();
        }
        f.colleague(&[(command, json!({ "elements": elements }))]);
        let before = std::fs::read(f.file()).unwrap();
        let faces = faces_on_disk_id(&f.file(), &mine);
        let refused = f.refused("run", json!({ "basis": basis, "steps": [extrude_id(&mine, 0)] })).await;
        let conflict = assert_conflict(&refused, &mine.to_string(), "changed");
        assert!(refused["others"]["changed"][0]["fields"].as_array().unwrap().contains(&json!("~topology")), "{refused}");
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "{command}: nothing written");
        assert_eq!(faces_on_disk_id(&f.file(), &mine), faces);
        println!("s5 {command}: extrude by face index refused relocated: {conflict}");
        let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
        println!("s5 {command}: rename by id applied; others {} bytes", ran["others"].to_string().len());
        f.shutdown().await;
    }
}

/// The colleague moves one vertex of the target's mesh (its topology stays): the agent's extrude
/// of face 0 still names the same face, and applies (its premise is the mesh's topology,
/// `~topology`, a derived value).
#[tokio::test(flavor = "multi_thread")]
async fn s5b_a_vertex_move_keeps_a_write_by_element_index() {
    let f = Fixture::new(CUBES);
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("mesh.translate", json!({ "elements": { "object": mine, "vertices": [7] }, "offset": [0, 0, 0.25] }))]);
    let ran = f.ok("run", json!({ "basis": basis, "steps": [extrude_id(&mine, 0)] })).await;
    println!("s5b: extrude after a vertex move: applied; others {}", ran["others"]);
    f.shutdown().await;
}

// ---- 6. The target's parent ----

/// C2 is C3's child. After the colleague moves C3 20 m along y, an agent's write by the point
/// where C2 stood is refused, naming object.set, and its `object.translate` through `on` is
/// refused, naming object.transform; after the colleague reparents C2 to C4 in place, the write by
/// C2's point is refused alike. Nothing is written. (`pick` and `covered`: wasm `places.rs`; what
/// a parent carries: `c8f8_receipts_in_space`.)
#[tokio::test(flavor = "multi_thread")]
async fn s6_an_agents_writes_by_point_or_on_under_a_moved_or_new_parent_are_refused() {
    let f = Fixture::new(CUBES);
    let (details, _) = f.inspect().await;
    let names = ids_by_name(&details);
    let (mine, parent, other) = (names["C2"], names["C3"], names["C4"]);
    f.ok("run", json!({ "steps": [{ "command": "object.parent", "params": { "ids": [typed(mine)], "parent": typed(parent) } }] })).await;
    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.translate", json!({ "objects": [parent], "offset": [0, 20, 0] }))]);
    let before = std::fs::read(f.file()).unwrap();
    let at_point = f.refused("run", json!({ "basis": basis, "steps": [rename_at(spot(2), "Picked")] })).await;
    assert_names_the_kept_way(&at_point, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    let by_on = f
        .refused("run", json!({ "basis": basis, "steps": [{ "command": "object.translate", "on": [mine], "params": { "offset": [0, 0, 1] } }] }))
        .await;
    assert_names_the_kept_way(&by_on, "object.transform");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.parent", json!({ "objects": [mine], "parent": other }))]);
    let before = std::fs::read(f.file()).unwrap();
    let kept = f.refused("run", json!({ "basis": basis, "steps": [rename_at([spot(2)[0], spot(2)[1] + 20.0, 1.0], "Picked")] })).await;
    assert_names_the_kept_way(&kept, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
    f.shutdown().await;
}

// ---- 7. Names and indexes that name another object now ----

/// After a name swap by another agent (whose `object.rename` is refused too) or in the file, an
/// agent's `object.rename` by id and its write by the name are refused, naming object.set; neither
/// writes anything. (By the typed id after a rename: `a_colleagues_change_of_the_targets_field_is_refused_and_the_retry_applies`.)
#[tokio::test(flavor = "multi_thread")]
async fn s7a_an_agents_rename_by_id_or_by_a_swapped_name_is_refused_naming_object_set() {
    let swap = |c2: u64, c3: u64| {
        [
            ("object.rename", json!({ "object": c2, "name": "Swap" })),
            ("object.rename", json!({ "object": c3, "name": "C2" })),
            ("object.rename", json!({ "object": c2, "name": "C3" })),
        ]
    };
    for how in ["another agent", "the file", "the file, cubes told apart"] {
        let f = Fixture::new(CUBES);
        let (details, _) = f.inspect().await;
        let names = ids_by_name(&details);
        let (c2, c3) = (names["C2"], names["C3"]);
        if how == "the file, cubes told apart" {
            f.colleague(&[("modifier.add", json!({ "object": c2, "kind": "bevel" }))]);
        }
        let (_, basis) = f.inspect().await;
        if how == "another agent" {
            let steps: Vec<Value> = swap(c2, c3).into_iter().map(|(command, params)| json!({ "command": command, "params": params })).collect();
            let other = f.refused_by("agent-other", "run", json!({ "steps": steps })).await;
            assert_names_the_kept_way(&other, "object.set");
        } else {
            f.colleague(&swap(c2, c3));
        }
        let before = std::fs::read(f.file()).unwrap();
        let by_id = f.refused("run", json!({ "basis": basis, "steps": [rename(c3, "Mine")] })).await;
        assert_names_the_kept_way(&by_id, "object.set");
        let refused = f.refused("run", json!({ "basis": basis, "steps": [rename("C2", "Mine")] })).await;
        assert_names_the_kept_way(&refused, "object.set");
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
        f.shutdown().await;
    }
}

/// The colleague moves C2's second modifier to the top of its stack; the agent's `modifier.set`
/// by `object` and `index` is refused, naming the modifier's `id`, and the colleague's order is
/// kept. (A modifier by its id after an insert above it: premise_destinations
/// `modifier_destination_refuses_an_insert_before`.)
#[tokio::test(flavor = "multi_thread")]
async fn s7b_an_agents_modifier_write_by_index_is_refused_naming_id() {
    let f = Fixture::new(CUBES);
    let (details, _) = f.inspect().await;
    let mine = ids_by_name(&details)["C2"];
    f.colleague(&[
        ("modifier.add", json!({ "object": mine, "kind": "bevel", "width": 0.1 })),
        ("modifier.add", json!({ "object": mine, "kind": "subdivision", "levels": 1 })),
    ]);
    let (_, basis) = f.inspect().await;
    f.colleague(&[("modifier.move", json!({ "object": mine, "index": 1, "to": 0 }))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f
        .refused("run", json!({ "basis": basis, "steps": [{ "command": "modifier.set", "params": { "object": mine, "index": 0, "width": 0.3 } }] }))
        .await;
    assert_names_the_kept_way(&refused, "`id`");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "the colleague's order kept");
    f.shutdown().await;
}

// ---- 8. Guard modes ----

#[tokio::test(flavor = "multi_thread")]
async fn epoch_refuses_an_unrelated_change_and_off_overwrites_the_target() {
    let f = Fixture::with(CUBES, CallOptions { guard: Guard::Epoch, ..CallOptions::default() });
    let (details, basis) = f.inspect().await;
    let names = typed_ids_by_name(&details);
    f.colleague(&[("object.rename", json!({ "object": names["C5"], "name": "Theirs" }))]);
    let refused = f.refused("run", json!({ "basis": basis, "steps": [rename_id(&names["C2"], "Mine")] })).await;
    assert_eq!(refused["error"]["code"], "conflict", "{refused}");
    assert_eq!(name_on_disk_id(&f.file(), &names["C2"]), "C2", "nothing written");
    f.shutdown().await;

    let f = Fixture::with(CUBES, CallOptions { guard: Guard::Off, ..CallOptions::default() });
    let (details, basis) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    f.colleague(&[("object.rename", json!({ "object": mine, "name": "Theirs" }))]);
    let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
    assert_eq!(ids(&ran["others"]["changed"]), std::slice::from_ref(&mine), "{ran}");
    assert_eq!(name_on_disk_id(&f.file(), &mine), "Mine", "the colleague's name overwritten");
    f.shutdown().await;
}

// ---- 9. Saved again unchanged ----

/// The file saved again with no change, by the colleague's engine and by a bare rewrite (the ZIP's
/// entries in another order, stored): no notice, no refusal, nothing in `others`.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_saved_again_unchanged_is_no_change() {
    for how in ["engine", "rewrite"] {
        let f = Fixture::new(CUBES);
        let (details, basis) = f.inspect().await;
        let mine = typed_ids_by_name(&details)["C2"].clone();
        let bytes = std::fs::read(f.file()).unwrap();
        let resave = || if how == "engine" { drop(f.colleague(&[])) } else { rewrite(&f.file()) };
        resave();
        println!("s9 {how}: same bytes {}", std::fs::read(f.file()).unwrap() == bytes);
        let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, "Mine")] })).await;
        assert!(ran.get("others").is_none_or(Value::is_null), "{how}: {ran}");
        resave();
        let seen = f.ok("inspect", json!({})).await;
        assert!(seen.get("changedOutside").is_none_or(|told| told.is_null() || told == false), "{how}: {seen}");
        let ran = f.ok("run", json!({ "basis": revision(&seen), "steps": [rename_id(&mine, "Again")] })).await;
        assert!(ran.get("others").is_none_or(Value::is_null), "{how}: {ran}");
        f.shutdown().await;
    }
}

// ---- 10. False refusals ----

/// One round of s10: the xorshift step.
fn xorshift(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Fifty rounds on 24 cubes: the colleague changes a cube picked at random (a fixed seed) among the
/// 23 other than the agent's target C7, then the agent writes C7 with the revision of its last
/// answer, by its typed id (`object.set`) and by its world point (`object.rename` by `pick`, the
/// editor's: refused every round, naming object.set, before any guard). `change` is what the
/// colleague does: `rename` (no position field) or `move` (0.5 m up: a position field). Answers
/// the conflicts by id and the refusals by point.
async fn fifty_rounds(guard: Guard, change: &str) -> (usize, usize) {
    const ROUNDS: u64 = 50;
    let f = Fixture::with(24, CallOptions { guard, ..CallOptions::default() });
    let (details, mut basis) = f.inspect().await;
    let names = ids_by_name(&details);
    let mine = names["C7"];
    let others: Vec<u64> = (0..24).filter(|n| *n != 7).map(|n| names[&format!("C{n}")]).collect();
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let (mut by_id, mut by_point) = (0, 0);
    for round in 0..ROUNDS {
        let theirs = others[usize::try_from(xorshift(&mut seed) % 23).unwrap()];
        match change {
            "rename" => f.colleague(&[("object.rename", json!({ "object": theirs, "name": format!("R{round}") }))]),
            _ => f.colleague(&[("object.translate", json!({ "objects": [theirs], "offset": [0, 0, 0.5] }))]),
        };
        // Both writes hold the revision from before the colleague's change.
        let seen = basis.clone();
        match f.call("run", json!({ "basis": seen, "steps": [rename_id(&typed(mine), &format!("A{round}"))] })).await {
            Ok(ran) => basis = revision(&ran),
            Err(error) => {
                assert_eq!(error["error"]["code"], "conflict", "{error}");
                by_id += 1;
                basis = revision(&error);
            }
        }
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({ "basis": seen, "steps": [rename_at(spot(7), &format!("B{round}"))] })).await;
        assert_names_the_kept_way(&refused, "object.set");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        by_point += 1;
    }
    f.shutdown().await;
    (by_id, by_point)
}

/// The colleague renames another cube each round: premise refuses no write by id, epoch every
/// one; an agent's write by point is refused every round under both, naming object.set.
#[tokio::test(flavor = "multi_thread")]
async fn fifty_unrelated_renames_refuse_nothing_by_id_under_premise_and_every_write_by_point() {
    let premise = fifty_rounds(Guard::Premise, "rename").await;
    let epoch = fifty_rounds(Guard::Epoch, "rename").await;
    println!("s10 rename others: premise (by id, by point) {premise:?}; epoch {epoch:?}");
    assert_eq!((premise, epoch), ((0, 50), (50, 50)));
}

/// The colleague moves another cube 0.5 m up each round: premise refuses no write by id, epoch
/// every one; an agent's write by point is refused every round under both, naming object.set.
#[tokio::test(flavor = "multi_thread")]
async fn s10b_fifty_unrelated_moves_refuse_nothing_by_id_under_premise_and_every_write_by_point() {
    let premise = fifty_rounds(Guard::Premise, "move").await;
    let epoch = fifty_rounds(Guard::Epoch, "move").await;
    println!("s10b move others: premise (by id, by point) {premise:?}; epoch {epoch:?}");
    assert_eq!((premise, epoch), ((0, 50), (50, 50)));
}

/// Fifty rounds as [`fifty_rounds`], by each addressing form: the agent writes C7 with
/// the revision of its last answer by its typed id (`object.set`), by its world point
/// (`object.rename` by `pick`), by face index (`mesh.extrude` of face 0 of `id`), and by its name
/// (`material.assign` of "C7"). The world point and the name are the editor's: refused every
/// round, naming object.set, before any guard. Answers the refusals per form.
async fn fifty_rounds_by_form(guard: Guard, change: &str) -> [usize; 4] {
    const ROUNDS: u64 = 50;
    let f = Fixture::with(24, CallOptions { guard, ..CallOptions::default() });
    f.ok("run", json!({ "steps": [{ "command": "material.new", "params": { "name": "M" } }] })).await;
    let (details, mut basis) = f.inspect().await;
    let names = ids_by_name(&details);
    let mine = names["C7"];
    let others: Vec<u64> = (0..24).filter(|n| *n != 7).map(|n| names[&format!("C{n}")]).collect();
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut refused = [0usize; 4];
    for round in 0..ROUNDS {
        let theirs = others[usize::try_from(xorshift(&mut seed) % 23).unwrap()];
        match change {
            "rename" => f.colleague(&[("object.rename", json!({ "object": theirs, "name": format!("R{round}") }))]),
            _ => f.colleague(&[("object.translate", json!({ "objects": [theirs], "offset": [0, 0, 0.5] }))]),
        };
        let seen = basis.clone();
        let writes = [
            (rename_id(&typed(mine), "C7"), false),
            (rename_at(spot(7), "C7"), true),
            (extrude_id(&typed(mine), 0), false),
            (json!({ "command": "material.assign", "params": { "material": "M", "objects": ["C7"] } }), true),
        ];
        for (form, (write, closed)) in writes.into_iter().enumerate() {
            if closed {
                let before = std::fs::read(f.file()).unwrap();
                let error = f.refused("run", json!({ "basis": seen, "steps": [write] })).await;
                assert_names_the_kept_way(&error, "object.set");
                assert_eq!(std::fs::read(f.file()).unwrap(), before);
                refused[form] += 1;
                continue;
            }
            match f.call("run", json!({ "basis": seen, "steps": [write] })).await {
                Ok(ran) => basis = revision(&ran),
                Err(error) => {
                    assert_eq!(error["error"]["code"], "conflict", "{error}");
                    refused[form] += 1;
                    basis = revision(&error);
                }
            }
        }
    }
    f.shutdown().await;
    refused
}

/// [`fifty_rounds_by_form`] with renames and with moves of other cubes: premise refuses no write by
/// id or by face index, epoch every one; the editor's forms (point, name) are refused every round.
#[tokio::test(flavor = "multi_thread")]
async fn s10c_fifty_unrelated_changes_by_every_addressing_form_and_the_editors_forms_refused() {
    for change in ["rename", "move"] {
        let premise = fifty_rounds_by_form(Guard::Premise, change).await;
        let epoch = fifty_rounds_by_form(Guard::Epoch, change).await;
        println!("s10c {change} others: refused (by id, by point, by face index, by name): premise {premise:?}; epoch {epoch:?}");
        assert_eq!((premise, epoch), ([0, 50, 0, 50], [50; 4]), "{change}");
    }
}

// ---- 11. Mixed editing ----

/// One row of s11's table: rounds, applied, refused necessary, refused false, applied wrongly,
/// failed at the kit, the refusals' reasons.
type Cell = (usize, usize, usize, usize, usize, usize, BTreeMap<String, usize>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Theirs {
    /// Another cube moved 0.5 m up.
    MoveOther,
    /// The target moved 30 m along x (away from its point).
    MoveTarget,
    /// The target's mesh subdivided (6 faces to 24).
    TopologyTarget,
    /// Another cube's mesh subdivided.
    TopologyOther,
    /// Another cube deleted.
    DeleteOther,
    /// Another cube parented to a third.
    ReparentOther,
    /// The material every cube shares changed (roughness).
    SharedMaterial,
    /// Another cube moved to the target's point.
    MoveIntoTarget,
    /// The target's parent (C11) moved 30 m along y.
    MoveParent,
    /// One vertex of the target's mesh moved 0.25 m up.
    VertexTarget,
    /// The target's name swapped with another cube's.
    RenameSwap,
    /// The target turned 30 degrees about z.
    RotateTarget,
    /// A modifier added to the target and moved to the top of its stack.
    InsertModifierAbove,
}

/// Fifty rounds of mixed editing, each on a fresh scene of 12 cubes sharing one material, the
/// target C5 (C11's child, with a bevel modifier): the agent inspects; the colleague makes one
/// change ([`Theirs`], picked by a fixed, printed seed); the agent, each with the revision of its
/// inspect, (A) renames the target by its typed id (`object.set`), (C) extrudes face 0 of the
/// target's mesh by index (`mesh.extrude {id, faces}`); (D) a rename by the name "C5", (B) a
/// rename at the target's world point (`pick`) and (E) a modifier width by index are the editor's
/// forms and are refused every round, naming the agent's way, with nothing written. A refusal of
/// (A) or (C) is necessary when what the write names changed, or what it replaces: (A) the target
/// deleted (never in this mix) or its name changed (a lost update); (C) the target's faces (its
/// topology) changed.
/// Prints the table (their change, write, rounds, applied, refused necessary, refused false,
/// applied wrongly, failed at the kit, the reasons); asserts no write is applied wrongly.
#[tokio::test(flavor = "multi_thread")]
async fn fifty_rounds_of_mixed_editing_by_id_and_face_index_with_the_editors_forms_refused() {
    const ROUNDS: usize = 50;
    const N: usize = 12;
    const MINE: usize = 5;
    const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
    let kinds = [
        Theirs::MoveOther,
        Theirs::MoveTarget,
        Theirs::TopologyTarget,
        Theirs::TopologyOther,
        Theirs::DeleteOther,
        Theirs::ReparentOther,
        Theirs::SharedMaterial,
        Theirs::MoveIntoTarget,
        Theirs::MoveParent,
        Theirs::VertexTarget,
        Theirs::RenameSwap,
        Theirs::RotateTarget,
        Theirs::InsertModifierAbove,
    ];
    println!("s11: seed {SEED:#x}");
    let mut doc = scene_doc(N);
    {
        use kition_kit::KitDocument;
        doc.execute("material.new", json!({ "name": "Shared", "assign": false })).unwrap();
        let all: Vec<String> = (0..N).map(|n| format!("C{n}")).collect();
        doc.execute("material.assign", json!({ "material": "Shared", "objects": all })).unwrap();
        // The target is C11's child (its world place unchanged), for `MoveParent`.
        doc.execute("object.parent", json!({ "objects": [format!("C{MINE}")], "parent": format!("C{}", N - 1) })).unwrap();
        doc.execute("modifier.add", json!({ "object": format!("C{MINE}"), "kind": "bevel", "width": 0.1 })).unwrap();
        // The session selects nothing: a reread that deletes a selected object is refused by name
        // (kition-sdk call-context.md, "Session Continuity On Reread"), and `DeleteOther` may
        // delete the object the setup left selected.
        doc.execute("edit.deselectAll", json!({})).unwrap();
    }
    let bytes = doc.save_package().unwrap();
    // Per their change and write: rounds, applied, refused necessary, refused false, applied
    // wrongly, failed at the kit (not refused by the guard: the step itself found nothing to act
    // on, nothing written), the refusals' reasons.
    let mut table: BTreeMap<(Theirs, char), Cell> = BTreeMap::new();
    let mut seed = SEED;
    let mut next = |below: usize| usize::try_from(xorshift(&mut seed) % u64::try_from(below).unwrap()).unwrap();
    for _ in 0..ROUNDS {
        let kind = kinds[next(kinds.len())];
        let f = Fixture::from_bytes(&bytes, CallOptions::default());
        let (details, basis) = f.inspect().await;
        let names = ids_by_name(&details);
        let mine = names[&format!("C{MINE}")];
        let pick = |k: usize| names[&format!("C{}", if k >= MINE { k + 1 } else { k })];
        let other = pick(next(N - 1));
        let third = loop {
            let candidate = pick(next(N - 1));
            if candidate != other {
                break candidate;
            }
        };
        let theirs: Vec<(&str, Value)> = match kind {
            Theirs::MoveOther => vec![("object.translate", json!({ "objects": [other], "offset": [0, 0, 0.5] }))],
            Theirs::MoveTarget => vec![("object.translate", json!({ "objects": [mine], "offset": [30, 0, 0] }))],
            Theirs::TopologyTarget => vec![("mesh.subdivide", json!({ "elements": { "object": mine } }))],
            Theirs::TopologyOther => vec![("mesh.subdivide", json!({ "elements": { "object": other } }))],
            Theirs::DeleteOther => vec![("edit.delete", json!({ "objects": [other] }))],
            Theirs::ReparentOther => vec![("object.parent", json!({ "objects": [other], "parent": third }))],
            Theirs::SharedMaterial => vec![("material.set", json!({ "material": "Shared", "roughness": 0.9 }))],
            Theirs::MoveIntoTarget => vec![("object.transform", json!({ "objects": [other], "location": spot(MINE) }))],
            Theirs::MoveParent => vec![("object.translate", json!({ "objects": [names[&format!("C{}", N - 1)]], "offset": [0, 30, 0] }))],
            Theirs::VertexTarget => vec![("mesh.translate", json!({ "elements": { "object": mine, "vertices": [7] }, "offset": [0, 0, 0.25] }))],
            Theirs::RenameSwap => {
                let swapped = details["objects"].as_array().unwrap().iter().find(|object| object["id"] == typed(other)).unwrap()["name"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                vec![
                    ("object.rename", json!({ "object": mine, "name": "Swap" })),
                    ("object.rename", json!({ "object": other, "name": format!("C{MINE}") })),
                    ("object.rename", json!({ "object": mine, "name": swapped })),
                ]
            }
            Theirs::RotateTarget => vec![("object.rotate", json!({ "objects": [mine], "axis": "z", "angle": 30 }))],
            Theirs::InsertModifierAbove => vec![
                ("modifier.add", json!({ "object": mine, "kind": "solidify", "thickness": 0.05 })),
                ("modifier.move", json!({ "object": mine, "index": 1, "to": 0 })),
            ],
        };
        let faces = faces_on_disk(&f.file(), mine);
        let renamed = || name_on_disk(&f.file(), mine) != format!("C{MINE}");
        f.colleague(&theirs);
        let renamed = renamed();
        let now_faces = faces_on_disk(&f.file(), mine);
        // (D) by a name, (B) by a world point and (E) by a modifier's index are the editor's forms:
        // refused, naming the agent's one way, before any guard; nothing written.
        let before = std::fs::read(f.file()).unwrap();
        let d = f.refused("run", json!({ "basis": basis, "steps": [rename(format!("C{MINE}"), "D")] })).await;
        assert_names_the_kept_way(&d, "object.set");
        let b = f.refused("run", json!({ "basis": basis, "steps": [rename_at(spot(MINE), "B")] })).await;
        assert_names_the_kept_way(&b, "object.set");
        let e = f
            .refused(
                "run",
                json!({ "basis": basis, "steps": [{ "command": "modifier.set", "params": { "object": mine, "index": 0, "width": 0.3 } }] }),
            )
            .await;
        assert_names_the_kept_way(&e, "`id`");
        assert_eq!(std::fs::read(f.file()).unwrap(), before, "nothing written");
        // (A) by the typed id and (C) by face index of `id`: the guard decides.
        let a = f.call("run", json!({ "basis": basis, "steps": [rename_id(&typed(mine), "A")] })).await;
        let c = f.call("run", json!({ "basis": basis, "steps": [extrude_id(&typed(mine), 0)] })).await;
        for (write, answer, necessary) in [('A', a, renamed), ('C', c, now_faces != faces)] {
            let cell = table.entry((kind, write)).or_default();
            cell.0 += 1;
            match answer {
                Ok(_) if necessary => {
                    cell.4 += 1;
                    println!("s11: {write} applied wrongly after {theirs:?}");
                }
                Ok(_) => cell.1 += 1,
                Err(error) if error["error"]["code"] != "conflict" => {
                    cell.5 += 1;
                    println!("s11: {write} failed at the kit after {theirs:?} (necessary {necessary}): {}", error["error"]["message"]);
                }
                Err(error) => {
                    *cell.6.entry(reasons(&error)).or_default() += 1;
                    if necessary {
                        cell.2 += 1;
                    } else {
                        cell.3 += 1;
                        println!("s11: {write} refused falsely after {theirs:?}: {} (others: {})", error["conflicts"], error["others"]);
                    }
                }
            }
        }
        f.shutdown().await;
    }
    println!("s11: their change | write | rounds | applied | refused, necessary | refused, false | applied, wrongly | failed at the kit | reasons");
    let mut wrong = 0;
    let mut false_refusals = 0;
    let mut kit_failures = 0;
    for ((kind, write), (rounds, applied, needed, needless, wrongly, failed, reasons)) in &table {
        println!("s11: {kind:?} | {write} | {rounds} | {applied} | {needed} | {needless} | {wrongly} | {failed} | {reasons:?}");
        wrong += wrongly;
        false_refusals += needless;
        kit_failures += failed;
    }
    assert_eq!(wrong, 0, "no write applied whose premise changed");
    assert_eq!(false_refusals, 0, "no write refused whose premise still holds");
    assert_eq!(kit_failures, 0, "no write failed after passing the guard");
}

// ---- Timings ----

/// The median time of an agent's write (dev profile, ten runs each): plain (no `basis`), with
/// `basis` and nothing changed, after an unrelated change made in the file, and refused after a
/// change of its target made in the file, on the 8-cube scene, on a lab scene of several kinds of
/// mesh ([`lab`]) and on a 200-cube scene.
/// Printed, not asserted.
#[tokio::test(flavor = "multi_thread")]
async fn timings_of_a_write() {
    for (name, bytes) in [("8 cubes", scene(CUBES)), ("lab", lab()), ("200 cubes", scene(200))] {
        let f = Fixture::from_bytes(&bytes, CallOptions::default());
        let (details, _) = f.inspect().await;
        let objects = details["objects"].as_array().unwrap();
        let vertices: u64 = objects.iter().filter_map(|object| object["mesh"]["vertices"].as_u64()).sum();
        let (mine, theirs) = (objects[0]["id"].as_str().unwrap().to_owned(), objects[1]["id"].as_str().unwrap().to_owned());
        let [mut plain, mut based, mut unrelated, mut refused] = std::array::from_fn::<Vec<f64>, 4, _>(|_| Vec::new());
        for round in 0..10u32 {
            let start = Instant::now();
            f.ok("run", json!({ "steps": [rename_id(&mine, &format!("P{round}"))] })).await;
            plain.push(start.elapsed().as_secs_f64() * 1000.0);
            let (_, basis) = f.inspect().await;
            let start = Instant::now();
            let ran = f.ok("run", json!({ "basis": basis, "steps": [rename_id(&mine, &format!("B{round}"))] })).await;
            based.push(start.elapsed().as_secs_f64() * 1000.0);
            f.colleague(&[("object.rename", json!({ "object": theirs, "name": format!("T{round}") }))]);
            let start = Instant::now();
            let ran = f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&mine, &format!("U{round}"))] })).await;
            unrelated.push(start.elapsed().as_secs_f64() * 1000.0);
            f.colleague(&[("object.rename", json!({ "object": mine, "name": format!("C{round}") }))]);
            let start = Instant::now();
            let answer = f.call("run", json!({ "basis": revision(&ran), "steps": [rename_id(&mine, &format!("R{round}"))] })).await;
            refused.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(answer.as_ref().err().map(|error| error["error"]["code"].clone()), Some(json!("conflict")), "{name}: {answer:?}");
        }
        println!(
            "timings ({name}: {} objects, {vertices} vertices): plain {:.1} ms, with basis {:.1} ms, after an unrelated file change {:.1} ms, refused {:.1} ms",
            objects.len(),
            median(plain),
            median(based),
            median(unrelated),
            median(refused)
        );
        f.shutdown().await;
    }
}

// ---- Receipts in space; timings ----

/// Receipt bytes and wording (printed): a subdivide of a cube; a move of 1 and of 2,000 vertices;
/// a move of a parent of 5 and of 200 children (with the command's result, which says how many
/// objects moved with it, `carried`), the same parent move made by a colleague in the file as the
/// next write's `others` tells it; a move of 200 objects by one offset; a change of a material 50
/// cubes share, and the same change by a colleague as `others` tells it.
#[tokio::test(flavor = "multi_thread")]
async fn c8f8_receipts_in_space() {
    let show = |name: &str, what: &Value| {
        let text = what.to_string();
        let excerpt: String = text.chars().take(700).collect();
        println!("c8f8 receipt: {name}: {} bytes: {excerpt}{}", text.len(), if text.len() > 700 { "…" } else { "" });
        if text.len() > 700 {
            println!("c8f8 receipt: {name}: entries {}, ends: …{}", what["changed"].as_array().map_or(0, Vec::len), &text[text.len() - 160..]);
        }
    };
    let f = Fixture::new(CUBES);
    let (details, _) = f.inspect().await;
    let mine = typed_ids_by_name(&details)["C2"].clone();
    let ran = f.ok("run", json!({ "steps": [{ "command": "mesh.subdivide", "params": { "id": mine } }] })).await;
    show("subdivide a cube", &ran["changes"]);
    let ran =
        f.ok("run", json!({ "steps": [{ "command": "mesh.translate", "params": { "id": mine, "vertices": [7], "offset": [0, 0, 0.25] } }] })).await;
    show("move 1 vertex", &ran["changes"]);
    // A dense mesh: subdivided until it has at least 2,000 vertices.
    let mut count = 0u64;
    while count < 2000 {
        f.ok("run", json!({ "steps": [{ "command": "mesh.subdivide", "params": { "id": mine } }] })).await;
        let (details, _) = f.inspect().await;
        count = details["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["id"] == mine)
            .and_then(|object| object["mesh"]["vertices"].as_u64())
            .unwrap();
    }
    let vertices: Vec<u64> = (0..2000).collect();
    let ran = f
        .ok("run", json!({ "steps": [{ "command": "mesh.translate", "params": { "id": mine, "vertices": vertices, "offset": [0, 0, 0.1] } }] }))
        .await;
    show(&format!("move 2,000 vertices (of {count})"), &ran["changes"]);
    f.shutdown().await;
    for children in [5usize, 200] {
        let f = Fixture::with(children + 1, CallOptions::default());
        let (details, _) = f.inspect().await;
        let names = typed_ids_by_name(&details);
        let parent = names[&format!("C{children}")].clone();
        let kids: Vec<String> = (0..children).map(|n| names[&format!("C{n}")].clone()).collect();
        f.ok("run", json!({ "steps": [{ "command": "object.parent", "params": { "ids": kids, "parent": parent } }] })).await;
        // The parent stands at its spot: placed 1 m up.
        let [x, y, _] = spot(children);
        let ran = f.ok("run", json!({ "steps": [{ "command": "object.transform", "params": { "ids": [parent], "location": [x, y, 1.0] } }] })).await;
        show(&format!("move a parent of {children} children"), &ran["changes"]);
        println!("c8f8 receipt: move a parent of {children} children: result {}", ran["completed"][0]["result"]);
        assert_eq!(ran["completed"][0]["result"]["carried"]["count"], children, "{ran}");
        f.colleague(&[("object.translate", json!({ "objects": [parent], "offset": [0, 0, 1] }))]);
        let ran = f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&names["C0"], "Seen")] })).await;
        show(&format!("others: a colleague moved a parent of {children} children"), &ran["others"]);
        assert_eq!(entry(&ran["others"]["changed"], &parent.to_string())["carries"], json!({ "count": children, "what": "world transform" }));
        f.shutdown().await;
    }
    let f = Fixture::with(200, CallOptions::default());
    let (details, _) = f.inspect().await;
    let names = typed_ids_by_name(&details);
    let all: Vec<String> = (0..200).map(|n| names[&format!("C{n}")].clone()).collect();
    // Every cube stands at its spot: each placed 1 m up, in one batch (a run takes at most 50 steps).
    let moves: Vec<Value> = all
        .iter()
        .enumerate()
        .map(|(n, id)| json!({ "op": "set", "target": id, "field": "location", "value": [spot(n)[0], spot(n)[1], 1.0] }))
        .collect();
    let ran = f.batch_ok(json!({ "ops": moves })).await;
    show("move 200 objects by one offset", &ran["changes"]);
    f.shutdown().await;
    let f = Fixture::with(50, CallOptions::default());
    let (details, _) = f.inspect().await;
    let names = typed_ids_by_name(&details);
    let all: Vec<String> = (0..50).map(|n| names[&format!("C{n}")].clone()).collect();
    f.ok("run", json!({ "steps": [{ "command": "material.new", "params": { "name": "Shared" } }] })).await;
    let (details, _) = f.inspect().await;
    let shared = details["materials"].as_array().unwrap().iter().find(|material| material["name"] == "Shared").unwrap()["id"].clone();
    f.ok("run", json!({ "steps": [{ "command": "object.set", "params": { "ids": all, "material": shared } }] })).await;
    let ran = f.ok("run", json!({ "steps": [{ "command": "material.set", "params": { "id": shared, "roughness": 0.9 } }] })).await;
    show("change a material 50 cubes share", &ran["changes"]);
    f.colleague(&[("material.set", json!({ "material": "Shared", "roughness": 0.2 }))]);
    let (details, _) = f.inspect().await;
    let c0 = typed_ids_by_name(&details)["C0"].clone();
    let ran = f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&c0, "Seen")] })).await;
    show("others: a colleague changed a material 50 cubes share", &ran["others"]);
    f.shutdown().await;
}

/// The starter scene with a subdivided sheet above it, a floor that collides, and a head growing
/// hair: meshes of several sizes, saved as a package (the kit's process has no host to keep their
/// bytes).
fn lab() -> Vec<u8> {
    use kition_kit::KitDocument;
    let mut doc = scene_doc(0);
    for (command, params) in [
        ("object.addGrid", json!({ "name": "Sheet", "xSubdivisions": 20, "ySubdivisions": 20, "size": 2, "location": [0, 0, 2] })),
        ("object.addPlane", json!({ "name": "Floor", "size": 10 })),
        ("physics.collision.add", json!({ "objects": "Floor" })),
        ("object.addUvSphere", json!({ "name": "Head", "location": [3, 0, 2] })),
        ("particle.add", json!({ "object": "Head", "kind": "hair" })),
    ] {
        doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
    doc.save_package().unwrap()
}

/// The median time (ten runs each, dev profile) of an agent's write on the 8-cube scene, a lab
/// scene of several kinds of mesh ([`lab`]) and a 200-cube scene: plain (no `basis`); with
/// `basis`, nothing changed; after an unrelated change made in the file; refused
/// after a change of its target made in the file; by world point (the editor's form: the time to
/// refuse it, naming object.set, asserted); by face index after a vertex move made in the file (the
/// derived values read for the change set and the premise). And the first write a fresh server
/// makes on the file, which reads every object's derived values once, against the second. The
/// times are printed, not asserted.
#[tokio::test(flavor = "multi_thread")]
async fn c8f8_timings_of_writes_that_ask_the_kit_and_of_refusing_a_write_by_point() {
    for (name, bytes) in [("8 cubes", scene(CUBES)), ("lab", lab()), ("200 cubes", scene(200))] {
        let f = Fixture::from_bytes(&bytes, CallOptions::default());
        let (details, _) = f.inspect().await;
        let objects = details["objects"].as_array().unwrap();
        // An agent reads a mesh's faces as a list (or their count beyond the listed size).
        let mesh = |object: &&Value| {
            let faces = &object["mesh"]["faces"];
            faces.as_u64().is_some_and(|faces| faces > 0) || faces.as_array().is_some_and(|faces| !faces.is_empty())
        };
        let meshes: Vec<&Value> = objects.iter().filter(mesh).collect();
        let (mine, theirs) = (
            number(meshes[0]["id"].as_str().unwrap()),
            number(objects.iter().find(|object| object["id"] != meshes[0]["id"]).unwrap()["id"].as_str().unwrap()),
        );
        let at: Vec<f64> = meshes[0]["worldLocation"].as_array().unwrap().iter().map(|value| value.as_f64().unwrap()).collect();
        let at = [at[0], at[1], at[2]];
        // The first write of a fresh server, and the second.
        let start = Instant::now();
        let id = typed(mine);
        let ran = f.ok("run", json!({ "steps": [rename_id(&id, "First")] })).await;
        let first = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&id, "Second")] })).await;
        let second = start.elapsed().as_secs_f64() * 1000.0;
        let [mut plain, mut based, mut unrelated, mut refused, mut by_point, mut by_face] = std::array::from_fn::<Vec<f64>, 6, _>(|_| Vec::new());
        for round in 0..10u32 {
            let start = Instant::now();
            let mut ran = f.ok("run", json!({ "steps": [rename_id(&id, &format!("P{round}"))] })).await;
            plain.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            ran = f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&id, &format!("B{round}"))] })).await;
            based.push(start.elapsed().as_secs_f64() * 1000.0);
            f.colleague(&[("object.rename", json!({ "object": theirs, "name": format!("T{round}") }))]);
            let start = Instant::now();
            ran = f.ok("run", json!({ "basis": revision(&ran), "steps": [rename_id(&id, &format!("U{round}"))] })).await;
            unrelated.push(start.elapsed().as_secs_f64() * 1000.0);
            f.colleague(&[("object.rename", json!({ "object": mine, "name": format!("C{round}") }))]);
            let start = Instant::now();
            let answer = f.call("run", json!({ "basis": revision(&ran), "steps": [rename_id(&id, &format!("R{round}"))] })).await;
            refused.push(start.elapsed().as_secs_f64() * 1000.0);
            let error = answer.unwrap_err();
            assert_eq!(error["error"]["code"], "conflict", "{name}: {error}");
            f.colleague(&[("object.translate", json!({ "objects": [theirs], "offset": [0, 0, 0.01] }))]);
            // A write by world point is the editor's: refused, naming object.set, before any guard.
            let start = Instant::now();
            let by_pick = f.refused("run", json!({ "basis": revision(&error), "steps": [rename_at(at, &format!("Q{round}"))] })).await;
            by_point.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_names_the_kept_way(&by_pick, "object.set");
            let (_, seen) = f.inspect().await;
            f.colleague(&[("mesh.translate", json!({ "elements": { "object": mine, "vertices": [0] }, "offset": [0, 0, 0.001] }))]);
            let start = Instant::now();
            f.ok("run", json!({ "basis": seen, "steps": [{ "command": "mesh.extrude", "params": { "id": id, "faces": [0], "distance": 0.001 } }] }))
                .await;
            by_face.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let vertices: u64 = objects.iter().filter_map(|object| object["mesh"]["vertices"].as_u64()).sum();
        println!(
            "c8f8 timings ({name}: {} objects, {vertices} vertices): plain {:.1} ms, with basis {:.1} ms, after an unrelated file change {:.1} ms, refused {:.1} ms, a write by point refused {:.1} ms, by face index after a vertex move {:.1} ms; first write {first:.1} ms, second {second:.1} ms",
            objects.len(),
            median(plain),
            median(based),
            median(unrelated),
            median(refused),
            median(by_point),
            median(by_face)
        );
        f.shutdown().await;
    }
}

// ---- 12. Every kept write family holds what it reads, by the typed id the guard sees ----

/// One kept write family: the person's `setup`, the agent's write (built from the typed ids an
/// agent reads), another writer's change of the member that write reads on the same object, and
/// the typed id the refusal names.
struct Held {
    family: &'static str,
    setup: Vec<(&'static str, Value)>,
    write: fn(&Value) -> Value,
    same: Vec<(&'static str, Value)>,
    names: fn(&Value) -> String,
}

/// The typed id of what an agent reads by name: an object, a material, or `<object>/0` for an
/// object's first modifier.
fn read_id(details: &Value, name: &str) -> String {
    if let Some((object, _)) = name.split_once('/') {
        let object = details["objects"].as_array().unwrap().iter().find(|entry| entry["name"] == object).unwrap();
        return object["modifiers"][0]["id"].as_str().unwrap().to_owned();
    }
    for list in ["objects", "materials"] {
        if let Some(entry) = details[list].as_array().into_iter().flatten().find(|entry| entry["name"] == name) {
            return entry["id"].as_str().unwrap().to_owned();
        }
    }
    panic!("no {name}");
}

/// For each kept write family, through the real tools with `basis`: (a) another writer's change of
/// the member the write reads on the same object refuses the agent's write as a conflict naming
/// that object by the typed id the agent reads, and the file is unchanged; (b) another writer's
/// change of an unrelated object leaves the write applying, and the file holds both. Guards against
/// premises that name bare numbers while the guard reads changes by typed ids.
#[tokio::test(flavor = "multi_thread")]
async fn every_kept_write_family_holds_what_it_reads_by_the_typed_id() {
    let families = vec![
        Held {
            family: "object.set name",
            setup: vec![],
            write: |d| json!({ "command": "object.set", "params": { "ids": [read_id(d, "C2")], "name": "Mine" } }),
            same: vec![("object.rename", json!({ "object": "C2", "name": "Theirs" }))],
            names: |d| read_id(d, "C2"),
        },
        Held {
            family: "object.transform location",
            setup: vec![],
            write: |d| json!({ "command": "object.transform", "params": { "ids": [read_id(d, "C2")], "location": [9, 1, 0] } }),
            same: vec![("object.transform", json!({ "objects": ["C2"], "location": [9, 9, 0] }))],
            names: |d| read_id(d, "C2"),
        },
        Held {
            family: "object.parent",
            setup: vec![],
            write: |d| json!({ "command": "object.parent", "params": { "ids": [read_id(d, "C2")], "parent": read_id(d, "C3") } }),
            same: vec![("object.parent", json!({ "objects": ["C2"], "parent": "C4" }))],
            names: |d| read_id(d, "C2"),
        },
        Held {
            family: "light.set",
            setup: vec![],
            write: |d| json!({ "command": "light.set", "params": { "id": read_id(d, "Light"), "power": 500 } }),
            same: vec![("light.set", json!({ "object": "Light", "power": 50 }))],
            names: |d| read_id(d, "Light"),
        },
        Held {
            family: "camera.set",
            setup: vec![],
            write: |d| json!({ "command": "camera.set", "params": { "id": read_id(d, "Camera"), "lens": 0.035 } }),
            same: vec![("camera.set", json!({ "object": "Camera", "lens": 0.085 }))],
            names: |d| read_id(d, "Camera"),
        },
        Held {
            family: "material.set",
            setup: vec![("material.new", json!({ "name": "M", "assign": false }))],
            write: |d| json!({ "command": "material.set", "params": { "id": read_id(d, "M"), "roughness": 0.9 } }),
            same: vec![("material.set", json!({ "material": "M", "roughness": 0.1 }))],
            names: |d| read_id(d, "M"),
        },
        Held {
            family: "modifier.set",
            setup: vec![("modifier.add", json!({ "object": "C2", "kind": "bevel", "width": 0.1 }))],
            write: |d| json!({ "command": "modifier.set", "params": { "id": read_id(d, "C2/0"), "width": 0.3 } }),
            same: vec![("modifier.set", json!({ "object": "C2", "index": 0, "width": 0.2 }))],
            names: |d| read_id(d, "C2"),
        },
        Held {
            family: "mesh.extrude",
            setup: vec![],
            write: |d| json!({ "command": "mesh.extrude", "params": { "id": read_id(d, "C2"), "faces": [0], "distance": 0.5 } }),
            same: vec![("mesh.subdivide", json!({ "elements": { "object": "C2" } }))],
            names: |d| read_id(d, "C2"),
        },
        Held {
            family: "text.set",
            setup: vec![("object.addText", json!({ "name": "T", "text": "abc", "location": [0, -9, 0] }))],
            write: |d| json!({ "command": "text.set", "params": { "id": read_id(d, "T"), "text": "mine" } }),
            same: vec![("text.set", json!({ "object": "T", "text": "theirs" }))],
            names: |d| read_id(d, "T"),
        },
        Held {
            family: "animation.setKey",
            setup: vec![],
            write: |d| json!({ "command": "animation.setKey", "params": { "id": read_id(d, "C2"), "property": "location", "frame": 10, "value": [9, 0, 1] } }),
            same: vec![("animation.insertKey", json!({ "objects": ["C2"], "properties": ["location"], "frame": 10 }))],
            names: |d| read_id(d, "C2"),
        },
    ];
    for held in families {
        for same in [true, false] {
            let f = Fixture::new(CUBES);
            if !held.setup.is_empty() {
                f.colleague(&held.setup);
            }
            let (details, basis) = f.inspect().await;
            let write = (held.write)(&details);
            let c5 = read_id(&details, "C5");
            if same {
                f.colleague(&held.same);
                let before = std::fs::read(f.file()).unwrap();
                let refused = f.refused("run", json!({ "basis": basis, "steps": [write] })).await;
                assert_eq!(refused["error"]["code"], "conflict", "{}: {refused}", held.family);
                let named = (held.names)(&details);
                assert!(
                    refused["conflicts"].as_array().unwrap().iter().any(|conflict| id_text(&conflict["id"]).as_deref() == Some(named.as_str())),
                    "{}: the conflict names {named}: {refused}",
                    held.family
                );
                assert_eq!(std::fs::read(f.file()).unwrap(), before, "{}: nothing written", held.family);
            } else {
                f.colleague(&[("object.rename", json!({ "object": "C5", "name": "Unrelated" }))]);
                let before = std::fs::read(f.file()).unwrap();
                f.ok("run", json!({ "basis": basis, "steps": [write] })).await;
                assert_ne!(std::fs::read(f.file()).unwrap(), before, "{}: the agent's write saved", held.family);
                assert_eq!(name_on_disk_id(&f.file(), &c5), "Unrelated", "{}: the colleague's change kept", held.family);
            }
            f.shutdown().await;
        }
    }
}
