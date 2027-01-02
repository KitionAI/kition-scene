//! SDK guard and receipt changes exercised through the real cube server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod common;
use common::*;
use serde_json::json;

/// A name names nothing for an agent: after a rename away (by a colleague, or by another agent
/// whose `object.rename` is refused too), an agent's `object.hide` of `objects: ["C0"]` is
/// refused, naming object.set, and the file is unchanged. (Names on the editor's path: wasm
/// `object_params::every_parameter_that_takes_a_name_is_declared`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_write_by_a_name_is_refused_naming_object_set() {
    for outside in [false, true] {
        let f = Fixture::new(3);
        let (details, basis) = f.inspect().await;
        let id = ids_by_name(&details)["C0"];
        if outside {
            f.colleague(&[("object.rename", json!({"object": id, "name": "Away"}))]);
        } else {
            let other = f.refused_by("other", "run", json!({"steps": [{"command":"object.rename", "params":{"object":id,"name":"Away"}}]})).await;
            assert_names_the_kept_way(&other, "object.set");
        }
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.hide","params":{"objects":["C0"]}}]})).await;
        assert_names_the_kept_way(&refused, "object.set");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

/// After names swapped in the file, an agent's `object.rename` through `on` and its
/// `object.hide` by a name are refused, naming object.set, and nothing is renumbered.
/// (A rename by the typed id after a colleague's rename is refused as `changed`: outside.rs
/// `a_colleagues_change_of_the_targets_field_is_refused_and_the_retry_applies`.)
#[tokio::test(flavor = "multi_thread")]
async fn after_swapped_names_an_agents_rename_by_on_or_hide_by_name_is_refused() {
    let f = Fixture::new(3);
    let (details, basis) = f.inspect().await;
    let ids = ids_by_name(&details);
    f.colleague(&[
        ("object.rename", json!({"object":ids["C0"],"name":"Swap"})),
        ("object.rename", json!({"object":ids["C1"],"name":"C0"})),
        ("object.rename", json!({"object":ids["C0"],"name":"C1"})),
    ]);
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.rename","on":[ids["C0"]],"params":{"name":"Mine"}}]})).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert!(refused.get("others").is_none_or(|others| others.get("renumbered").is_none()), "{refused}");
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.hide","params":{"objects":["C0"]}}]})).await;
    assert_names_the_kept_way(&refused, "object.set");
    f.shutdown().await;
}

/// A world point names nothing for an agent: after the target's parent moved or was deleted, the
/// kit still answers the pick with the child on the editor's path (`under`), and an agent's
/// `object.rename` by `pick` is refused, naming object.set, with the name unchanged. (Effect and
/// premise of `pick`: wasm `places.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_rename_by_pick_is_refused_while_under_still_names_the_child() {
    for how in ["move", "delete"] {
        let f = Fixture::new(3);
        let (details, _) = f.inspect().await;
        let ids = ids_by_name(&details);
        let (child, parent) = (ids["C0"], ids["C1"]);
        f.ok("run", json!({"steps":[{"command":"object.parent","params":{"ids":[typed(child)],"parent":typed(parent)}}]})).await;
        let (_, basis) = f.inspect().await;
        match how {
            "move" => {
                f.colleague(&[("object.translate", json!({"objects":[parent],"offset":[0,0,0.5]}))]);
            }
            _ => {
                f.colleague(&[("edit.delete", json!({"objects":[parent]}))]);
            }
        }
        let doc = on_disk(&f.file());
        use kition_kit::KitDocument;
        assert_eq!(doc.under("object.rename", &json!({"pick":spot(0)})).unwrap().unwrap().objects, vec![json!(typed(child))]);
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.rename","params":{"pick":spot(0),"name":"Picked"}}]})).await;
        assert_names_the_kept_way(&refused, "object.set");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        assert_eq!(object_on_disk(&f.file(), child).unwrap()["name"], "C0");
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_writers_parent_move_reports_what_it_carries() {
    let f = Fixture::new(6);
    let (details, _) = f.inspect().await;
    let ids = typed_ids_by_name(&details);
    let kids: Vec<String> = (0..5).map(|i| ids[&format!("C{i}")].clone()).collect();
    f.ok("run", json!({"steps":[{"command":"object.parent","params":{"ids":kids,"parent":ids["C5"]}}]})).await;
    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.translate", json!({"objects":[ids["C5"]],"offset":[0,0,1]}))]);
    let ran = f.ok("run", json!({"basis":basis,"steps":[{"command":"object.set","params":{"ids":[ids["Cube"]],"name":"Seen"}}]})).await;
    assert_eq!(entry(&ran["others"]["changed"], &ids["C5"])["carries"], json!({"count":5,"what":"world transform"}));
    println!("premise_guards carries: {} bytes {}", ran["others"].to_string().len(), ran["others"]);
    f.colleague(&[("object.rename", json!({"object":ids["C5"],"name":"RenamedParent"}))]);
    let renamed =
        f.ok("run", json!({"basis":revision(&ran),"steps":[{"command":"object.set","params":{"ids":[ids["Cube"]],"name":"SeenAgain"}}]})).await;
    println!("premise_guards parent rename receipt: {}", renamed["others"]);
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_hundred_equal_offsets_have_one_complete_footprint() {
    let f = Fixture::new(200);
    let (details, _) = f.inspect().await;
    let ids = typed_ids_by_name(&details);
    let all: Vec<String> = (0..200).map(|i| ids[&format!("C{i}")].clone()).collect();
    // Every cube stands at its spot: each placed one metre up, in one write. It is what
    // `object.transform` writes, one op a cube: a run takes at most 50 steps, a batch 200 ops.
    let moves: Vec<serde_json::Value> =
        all.iter().enumerate().map(|(i, id)| json!({"op":"set","target":id,"field":"location","value":[spot(i)[0], spot(i)[1], 1.0]})).collect();
    let ran = f.batch_ok(json!({"ops":moves})).await;
    let changes = &ran["changes"];
    let footprint = &changes["footprint"][0];
    assert_eq!(footprint["ids"].as_array().unwrap().len(), 200, "{changes}");
    let actual: std::collections::BTreeSet<String> = footprint["ids"].as_array().unwrap().iter().filter_map(id_text).collect();
    assert_eq!(actual, all.iter().cloned().collect(), "every moved id, exactly once");
    assert_eq!(footprint["edits"], json!([{"field":"location.2","by":1}]));
    assert!(changes.get("truncated").is_none(), "{changes}");
    println!("premise_guards offset 200: {} bytes {}", changes.to_string().len(), changes);
    f.shutdown().await;
}

/// A world point names nothing for an agent, however many objects cover it: an agent's
/// `object.rename` by `pick` over 1,000 covering objects is refused, naming object.set, and the
/// file is unchanged. (`covered` on the editor's path: wasm `places.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_rename_by_pick_over_a_thousand_objects_is_refused() {
    let f = Fixture::new(1000);
    let (details, _) = f.inspect().await;
    let ids = ids_by_name(&details);
    let all: Vec<_> = (0..1000).map(|i| ids[&format!("C{i}")]).collect();
    // All 1,000 bounds cover the same point.
    let typed_all: Vec<String> = all.iter().map(|id| typed(*id)).collect();
    f.ok("run", json!({"steps":[{"command":"object.transform","params":{"ids":typed_all,"location":spot(0)}}]})).await;
    let (_, basis) = f.inspect().await;
    f.colleague(&[("object.translate", json!({"objects":all,"offset":[0,0,0.25]}))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.rename","params":{"pick":spot(0),"name":"Picked"}}]})).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

/// Particles are not part of an agent's set this round: an agent's boid rule is refused, saying
/// so, and the file is unchanged. (The boid target's premise: wasm `declarations_independent`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_boid_rule_is_refused_as_not_in_this_round() {
    let f = Fixture::new(3);
    let (details, _) = f.inspect().await;
    let ids = ids_by_name(&details);
    // The emitter is the person's (particle.add is the editor's too).
    f.colleague(&[("particle.add", json!({"object":ids["C0"],"count":10}))]);
    let (_, basis) = f.inspect().await;
    f.colleague(&[("edit.delete", json!({"objects":[ids["C1"]]}))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"particle.set","params":{"object":ids["C0"],"physics":"boids","boids":{"rules":[{"kind":"goal","target":ids["C1"]}]}}}]})).await;
    assert_names_the_kept_way(&refused, "(particles)");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

/// The graph editor's key edits are the editor's: an agent's `graph.moveKey` or
/// `graph.addModifier` on a material's channel is refused, naming animation.setKey, and the file
/// is unchanged. (Premise: wasm `declarations_independent` rows graph.*.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_graph_edit_of_a_material_channel_is_refused_naming_set_key() {
    for command in ["graph.moveKey", "graph.addModifier"] {
        let f = Fixture::new(1);
        let (details, _) = f.inspect().await;
        let cube = ids_by_name(&details)["C0"];
        // The material and its key are the person's (these commands are the editor's).
        f.colleague(&[
            ("material.new", json!({"name":"M","assign":false})),
            ("material.assign", json!({"material":"M","objects":[cube]})),
            ("animation.insertKey", json!({"objects":[cube],"properties":["baseColor"],"frame":1})),
        ]);
        let doc = on_disk(&f.file());
        use kition_kit::KitDocument;
        let material = doc.inspect().unwrap()["materials"].as_array().unwrap().iter().find(|m| m["name"] == "M").unwrap()["id"].clone();
        let (_, basis) = f.inspect().await;
        f.colleague(&[("graph.moveKey", json!({"id":material,"property":"baseColor","frame":1,"value":0.4}))]);
        let before = std::fs::read(f.file()).unwrap();
        let params = if command == "graph.moveKey" {
            json!({"id":material,"property":"baseColor","frame":1,"value":0.8})
        } else {
            json!({"id":material,"property":"baseColor","kind":"noise"})
        };
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":command,"params":params}]})).await;
        assert_names_the_kept_way(&refused, "animation.setKey");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

/// Drivers are not part of an agent's set this round: an agent's `driver.add` with each kind of
/// variable is refused, saying so, and the file is unchanged. (The variables' premises: wasm
/// `declarations_independent` row driver.add.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_driver_is_refused_as_not_in_this_round() {
    use kition_kit::KitDocument;
    for (kind, member) in [("singleProperty", "target"), ("transform", "target"), ("distance", "a"), ("distance", "b"), ("rotationDifference", "a")] {
        // The session selects nothing: a reread that deletes a selected object is refused by name
        // (kition-sdk call-context.md, "Session Continuity On Reread"), and C1, the last cube
        // added, would be selected.
        let mut doc = scene_doc(2);
        doc.execute("edit.deselectAll", json!({})).unwrap();
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (details, basis) = f.inspect().await;
        let ids = ids_by_name(&details);
        // A variable's source is only referenced: it has to exist (declarations_independent).
        f.colleague(&[("edit.delete", json!({"objects":[ids["C1"]]}))]);
        let mut variable = json!({"name":"v","kind":kind});
        // A single property names its object by id; the others as stored, `{object, bone?}`.
        variable[member] = if kind == "singleProperty" { json!(ids["C1"]) } else { json!({ "object": ids["C1"] }) };
        let before = std::fs::read(f.file()).unwrap();
        let refused = f
            .refused(
                "run",
                json!({"basis":basis,"steps":[{"command":"driver.add","params":{
                    "object":ids["C0"],"property":"location","variables":[variable]
                }}]}),
            )
            .await;
        assert_names_the_kept_way(&refused, "(drivers)");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

/// light.studio aims at a point (no object premise) or at an object by its typed id (a premise: a
/// colleague's move refuses it as `relocated`, a delete as `deleted`).
#[tokio::test(flavor = "multi_thread")]
async fn references_points_do_not_name_objects_but_scalar_references_do() {
    for form in ["point", "id", "deleted"] {
        // Cube last in the scene's list: removing it relocates no other object.
        let mut doc = scene_doc(1);
        kition_kit::KitDocument::execute(&mut doc, "object.order", json!({"object":"Cube","index":100})).unwrap();
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (details, basis) = f.inspect().await;
        let cube = typed_ids_by_name(&details)["Cube"].clone();
        if form == "deleted" {
            f.colleague(&[("edit.delete", json!({"objects":[cube]}))]);
        } else {
            f.colleague(&[("object.translate", json!({"objects":[cube],"offset":[0,0,1]}))]);
        }
        let target = if form == "point" { json!([number(&cube), 0, 0]) } else { json!(cube) };
        let call = json!({"basis":basis,"steps":[{"command":"light.studio","params":{"target":target}}]});
        if form == "point" {
            f.ok("run", call).await;
        } else {
            let before = std::fs::read(f.file()).unwrap();
            let refused = f.refused("run", call).await;
            assert_conflict(&refused, &cube, if form == "deleted" { "deleted" } else { "relocated" });
            assert_eq!(std::fs::read(f.file()).unwrap(), before);
        }
        f.shutdown().await;
    }
}

/// An object a node's or a modifier's value names is stored by id: it has to exist
/// (declarations_independent), so a write after a colleague deleted it is refused, naming it. A
/// number is no object, whatever object has that id.
#[tokio::test(flavor = "multi_thread")]
async fn references_typed_node_values_hold_ids_without_treating_numbers_as_ids() {
    use kition_kit::KitDocument;
    for command in ["node.setValue", "node.addNode", "node.addInput", "modifier.set", "modifier.add"] {
        let mut doc = scene_doc(2);
        let ids = ids_by_name(&doc.inspect().unwrap());
        let group = doc.execute("node.newGroup", json!({"name":"G","object":ids["C0"]})).unwrap()["group"].clone();
        doc.execute("node.addInput", json!({"group":group,"name":"Source","kind":"object"})).unwrap();
        let node = doc.execute("node.addNode", json!({"group":group,"kind":"objectInfo"})).unwrap()["node"].clone();
        // The session selects nothing: a reread that deletes a selected object is refused by name
        // (kition-sdk call-context.md, "Session Continuity On Reread"), and C1 would be selected.
        doc.execute("edit.deselectAll", json!({})).unwrap();
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (details, basis) = f.inspect().await;
        let (c0, c1) = (typed(ids["C0"]), typed(ids["C1"]));
        let modifier = entry(&details["objects"], &c0)["modifiers"][0]["id"].clone();
        let (group, node) = (format!("nodeGroup:{group}"), format!("node:{node}"));
        f.colleague(&[("edit.delete", json!({"objects":[ids["C1"]]}))]);
        let params = match command {
            "node.setValue" => json!({"id":node,"socket":"Object","value":c1}),
            "node.addNode" => json!({"id":group,"kind":"objectInfo","values":{"Object":c1}}),
            "node.addInput" => json!({"id":group,"name":"Other","kind":"object","default":c1}),
            "modifier.set" => json!({"id":modifier,"inputs":{"Source":c1}}),
            _ => json!({"id":c0,"kind":"geometryNodes","group":group,"inputs":{"Source":c1}}),
        };
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":command,"params":params}]})).await;
        assert_conflict(&refused, &c1, "deleted");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        // A float socket with exactly the same number has no object premise.
        f.ok(
            "run",
            json!({"basis":basis,"steps":[{"command":"node.addInput","params":{
                "id":group,"name":"Number","kind":"float","default":ids["C1"]
            }}]}),
        )
        .await;
        f.shutdown().await;
    }
}

/// A modifier is named by its own id: an agent's modifier writes by `object` and `index` are
/// refused, naming `id`, and the file is unchanged.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_modifier_writes_by_object_are_refused() {
    use kition_kit::KitDocument;
    let mut doc = scene_doc(2);
    let ids = ids_by_name(&doc.inspect().unwrap());
    let group = doc.execute("node.newGroup", json!({"name":"G","object":ids["C0"]})).unwrap()["group"].clone();
    doc.execute("node.addInput", json!({"group":group,"name":"Source","kind":"object"})).unwrap();
    let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
    let (_, basis) = f.inspect().await;
    let before = std::fs::read(f.file()).unwrap();
    for (command, params) in [
        ("modifier.set", json!({"object":ids["C0"],"index":0,"inputs":{"Source":ids["C1"]}})),
        ("modifier.add", json!({"object":ids["C0"],"kind":"geometryNodes","group":group,"inputs":{"Source":ids["C1"]}})),
    ] {
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":command,"params":params}]})).await;
        assert_names_the_kept_way(&refused, "`id`");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
    }
    f.shutdown().await;
}

/// A node write holds its node and the group's interface it reads: a colleague's change of the
/// same node refuses it, naming the node, and a change elsewhere lets it through.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_node_write_holds_the_node_and_no_other_object() {
    use kition_kit::KitDocument;
    for same in [true, false] {
        let mut doc = scene_doc(2);
        let ids = ids_by_name(&doc.inspect().unwrap());
        let made = doc.execute("node.newGroup", json!({"tree":"shader","world":true})).unwrap();
        doc.execute("edit.deselectAll", json!({})).unwrap();
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (details, basis) = f.inspect().await;
        let air = format!("node:{}", made["node"]);
        assert_eq!(details["world"]["volume"], json!(format!("nodeGroup:{}", made["group"])));
        f.colleague(&if same {
            [("node.setValue", json!({"group":made["group"],"node":made["node"],"id":"Density","value":0.01}))]
        } else {
            [("object.transform", json!({"objects":[ids["C1"]],"location":[0,0,5]}))]
        });
        let before = std::fs::read(f.file()).unwrap();
        let write = json!({"basis":basis,"steps":[{"command":"node.setValue","params":{"id":air,"socket":"Density","value":0.002}}]});
        if same {
            let refused = f.refused("run", write).await;
            assert_conflict(&refused, &air, "changed");
            assert_eq!(std::fs::read(f.file()).unwrap(), before);
        } else {
            f.ok("run", write).await;
            let (details, _) = f.inspect().await;
            let group = entry(&details["nodeGroups"], details["world"]["volume"].as_str().unwrap()).clone();
            assert_eq!(entry(&group["nodes"], &air)["values"]["Density"], 0.002, "{group}");
            assert_eq!(entry(&details["objects"], &typed(ids["C1"]))["location"], json!([0.0, 0.0, 5.0]));
        }
        f.shutdown().await;
    }
}
