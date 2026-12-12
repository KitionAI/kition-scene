//! Stale insertion destinations and typed point-or-object unions.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod common;
use common::*;
use kition_kit::KitDocument;
use serde_json::{Value, json};

/// The outliner's order is the person's: another agent's and this agent's `object.order` are both
/// refused, saying so, and the file keeps the colleague's insert only. (Premise: wasm
/// `declarations_independent` row object.order.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_outliner_order_is_refused_after_an_insert() {
    for outside in [false, true] {
        for before in [false, true] {
            let f = Fixture::new(5);
            let (details, basis) = f.inspect().await;
            let names = ids_by_name(&details);
            let mut steps = vec![("object.addCube", json!({"name":"Inserted"}))];
            if before {
                steps.push(("object.order", json!({"object":"Inserted","index":2})));
            }
            if outside {
                f.colleague(&steps);
            } else {
                let steps: Vec<Value> = steps.into_iter().map(|(command, params)| json!({"command":command,"params":params})).collect();
                let answer = f.refused_by("other", "run", json!({"steps":steps})).await;
                assert_names_the_kept_way(&answer, "mesh.add");
            }
            let step = json!({"basis":basis,"steps":[{"command":"object.order","params":{"object":names["Cube"],"index":4}}]});
            let bytes = std::fs::read(f.file()).unwrap();
            let refused = f.refused("run", step).await;
            assert_names_the_kept_way(&refused, "the outliner's order is the person's");
            assert_eq!(std::fs::read(f.file()).unwrap(), bytes);
            f.shutdown().await;
        }
    }
}

/// An agent's `object.order` by id is refused after a colleague's insert past the gap, saying the
/// order is the person's; the colleague's order stays. (Effect of object.order: wasm
/// `commands_model::object_order_moves_an_object_to_its_place`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_order_by_id_is_refused_and_the_colleagues_order_stays() {
    let f = Fixture::new(5);
    let (details, basis) = f.inspect().await;
    let ids = ids_by_name(&details);
    f.colleague(&[("object.addCube", json!({"name":"Inserted"})), ("object.order", json!({"object":"Inserted","index":6}))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.order","params":{"object":ids["C4"],"index":4}}]})).await;
    assert_names_the_kept_way(&refused, "the outliner's order is the person's");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

/// An agent's `object.order` by a world point is refused (the order and `pick` are the person's),
/// and the file is unchanged. (Premise: wasm `places.rs`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_order_by_pick_is_refused() {
    let f = Fixture::new(2);
    let (details, basis) = f.inspect().await;
    let id = ids_by_name(&details)["C0"];
    f.colleague(&[("object.translate", json!({"objects":[id],"offset":[0,0,10]}))]);
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.order","params":{"pick":spot(0),"index":1}}]})).await;
    assert_names_the_kept_way(&refused, "the outliner's order is the person's");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

/// An agent's `object.order` by a number or a world point after a colleague's insert before the
/// gap is refused, saying the order is the person's.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_order_by_number_or_pick_is_refused_after_an_insert() {
    for by_pick in [false, true] {
        let f = Fixture::new(5);
        let (_, basis) = f.inspect().await;
        f.colleague(&[("object.addCube", json!({"name":"Inserted","location":[100,0,0]})), ("object.order", json!({"object":"Inserted","index":2}))]);
        let params = if by_pick { json!({"pick":[0,0,0],"index":4}) } else { json!({"object":2,"index":4}) };
        let write = json!({"basis":basis,"steps":[{"command":"object.order","params":params}]});
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", write).await;
        assert_names_the_kept_way(&refused, "the outliner's order is the person's");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

/// A family closed to agents: after another writer's insert before the destination (a colleague,
/// or another agent whose editor commands are refused too), the agent's `command` is refused,
/// naming `kept`, and the file is unchanged. (Premise: wasm
/// `declarations_independent::every_write_rests_on_what_its_handler_reads`.)
async fn a_closed_family_is_refused(setup: &[(&str, Value)], other: &[(&str, Value)], command: &str, params: Value, kept: &str) {
    for outside in [false, true] {
        let mut doc = scene_doc(2);
        for (command, params) in setup {
            doc.execute(command, params.clone()).unwrap();
        }
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (_, basis) = f.inspect().await;
        if outside {
            f.colleague(other);
        } else {
            let steps: Vec<Value> = other.iter().map(|(command, params)| json!({"command":command,"params":params})).collect();
            let answer = f.refused_by("other", "run", json!({"steps":steps})).await;
            assert_names_the_kept_way(&answer, "editor's");
        }
        let before = std::fs::read(f.file()).unwrap();
        let answer = f.refused("run", json!({"basis":basis,"steps":[{"command":command,"params":params}]})).await;
        assert_names_the_kept_way(&answer, kept);
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn modifier_destination_refuses_an_insert_before() {
    for outside in [false, true] {
        let mut doc = scene_doc(2);
        for (command, params) in
            [("modifier.add", json!({"object":"Cube","kind":"bevel"})), ("modifier.add", json!({"object":"Cube","kind":"mirror"}))]
        {
            doc.execute(command, params).unwrap();
        }
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (details, basis) = f.inspect().await;
        let cube = details["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap().clone();
        // The modifier the agent read first, by its id.
        let first = cube["modifiers"][0]["id"].clone();
        if outside {
            f.colleague(&[
                ("modifier.add", json!({"object":"Cube","kind":"solidify"})),
                ("modifier.move", json!({"object":"Cube","index":2,"to":0})),
            ]);
        } else {
            let added = f.call_by("other", "run", json!({"steps":[{"command":"modifier.add","params":{"id":cube["id"],"kind":"solidify"}}]})).await;
            assert!(added.get("error").is_none(), "{added}");
            let solidify = added["completed"][0]["result"]["id"].clone();
            let moved = f.call_by("other", "run", json!({"steps":[{"command":"modifier.move","params":{"id":solidify,"to":1}}]})).await;
            assert!(moved.get("error").is_none(), "{moved}");
        }
        let before = std::fs::read(f.file()).unwrap();
        let answer = f.refused("run", json!({"basis":basis,"steps":[{"command":"modifier.move","params":{"id":first,"to":2}}]})).await;
        assert!(answer.to_string().contains("changed") || answer.to_string().contains("relocated"), "{answer}");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_constraint_move_is_refused_as_not_in_this_round() {
    a_closed_family_is_refused(
        &[
            ("constraint.add", json!({"object":"Cube","kind":"copyLocation","target":"C0","influence":0})),
            ("constraint.add", json!({"object":"Cube","kind":"copyLocation","target":"C1","influence":0})),
        ],
        &[
            ("constraint.add", json!({"object":"Cube","kind":"copyLocation","target":"C0","influence":0})),
            ("constraint.move", json!({"object":"Cube","index":2,"to":0})),
        ],
        "constraint.move",
        json!({"object":"Cube","index":0,"to":1}),
        "(constraints)",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_insert_key_is_refused_naming_set_key() {
    a_closed_family_is_refused(
        &[("animation.insertKey", json!({"objects":["Cube"],"frame":1}))],
        &[("animation.insertKey", json!({"objects":["Cube"],"frame":5}))],
        "animation.insertKey",
        json!({"objects":["Cube"],"frame":10}),
        "animation.setKey",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_nla_track_insert_is_refused_as_not_in_this_round() {
    a_closed_family_is_refused(
        &[("nla.addTrack", json!({"object":"Cube","name":"A"}))],
        &[("nla.addTrack", json!({"object":"Cube","name":"B","index":0}))],
        "nla.addTrack",
        json!({"object":"Cube","name":"Mine","index":1}),
        "(the NLA)",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_nla_track_move_is_refused_as_not_in_this_round() {
    a_closed_family_is_refused(
        &[("nla.addTrack", json!({"object":"Cube","name":"A"})), ("nla.addTrack", json!({"object":"Cube","name":"B"}))],
        &[("nla.addTrack", json!({"object":"Cube","name":"Other","index":0}))],
        "nla.setTrack",
        json!({"object":"Cube","track":0,"moveTo":1}),
        "(the NLA)",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_nla_strip_insert_is_refused_as_not_in_this_round() {
    a_closed_family_is_refused(
        &[
            ("animation.insertKey", json!({"objects":["Cube"],"frame":1})),
            ("animation.insertKey", json!({"objects":["Cube"],"frame":3})),
            ("nla.pushDown", json!({"object":"Cube","name":"A"})),
        ],
        &[("nla.addStrip", json!({"object":"Cube","action":"A","track":0,"start":10}))],
        "nla.addStrip",
        json!({"object":"Cube","action":"A","track":0,"start":20}),
        "(the NLA)",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_graph_modifier_move_is_refused_naming_set_key() {
    a_closed_family_is_refused(
        &[
            ("animation.insertKey", json!({"objects":["Cube"],"properties":["location"],"frame":1})),
            ("graph.addModifier", json!({"id":2,"property":"location","kind":"noise"})),
            ("graph.addModifier", json!({"id":2,"property":"location","kind":"cycles"})),
        ],
        &[
            ("graph.addModifier", json!({"id":2,"property":"location","kind":"limits"})),
            ("graph.setModifier", json!({"id":2,"property":"location","modifier":2,"moveTo":0})),
        ],
        "graph.setModifier",
        json!({"id":2,"property":"location","modifier":0,"moveTo":1}),
        "animation.setKey",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_text_insert_is_refused_naming_text_set() {
    a_closed_family_is_refused(
        &[("object.addText", json!({"name":"T","text":"abc"}))],
        &[("text.insert", json!({"object":"T","text":"before"}))],
        "text.insert",
        json!({"object":"T","text":"mine"}),
        "text.set",
    )
    .await;
}

/// A curve's and an armature's edit mode, their selections and inserts are the editor's: an
/// agent's run of them after a colleague's same edit is refused at its first step, naming why,
/// and the file is unchanged. (Premise: wasm `declarations_independent` rows curve.extrude,
/// bone.extrude.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_curve_or_bone_insert_in_edit_mode_is_refused() {
    for (add, mode, select, insert, selection) in [
        ("object.addCurveBezier", "mode.shape", "curve.select", "curve.extrude", json!({"points":[0]})),
        ("object.addArmature", "mode.armature", "bone.select", "bone.extrude", json!({"bones":"Bone"})),
    ] {
        let mut doc = scene_doc(1);
        doc.execute(add, json!({"name":"Edited"})).unwrap();
        let id = ids_by_name(&doc.inspect().unwrap())["Edited"];
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (_, basis) = f.inspect().await;
        f.colleague(&[("select.objects", json!({"objects":[id]})), (mode, json!({})), (select, selection.clone()), (insert, json!({}))]);
        let steps = json!([
            {"command":mode,"on":[id]},
            {"command":select,"params":selection},
            {"command":insert}
        ]);
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":steps})).await;
        assert_names_the_kept_way(&refused, "editor's");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

/// A point-or-object member takes a point or an object's typed id: a point applies after a
/// colleague's rename or delete of the object at its coordinates' number, and a name or a bare
/// number is refused, naming `object:<n>`, with the file unchanged. (The typed id's premise:
/// premise_guards `references_points_do_not_name_objects_but_scalar_references_do`; names on the
/// editor's path: wasm `object_params`.)
#[tokio::test(flavor = "multi_thread")]
async fn union_members_take_a_point_or_a_typed_id_and_refuse_a_name_or_a_number() {
    for (command, path) in [
        ("camera.move", "target"),
        ("camera.move", "to"),
        ("light.studio", "target"),
        ("object.hop", "to"),
        ("object.gather", "center"),
        ("object.wave", "origin"),
    ] {
        for form in [json!("Cube"), json!(2), json!([2, 0, 0])] {
            for deleted in [false, true] {
                let mut doc = scene_doc(2);
                // Removing the last object cannot relocate the command's own camera/objects.
                doc.execute("object.order", json!({"object":"Cube","index":100})).unwrap();
                let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
                let (details, basis) = f.inspect().await;
                let ids = ids_by_name(&details);
                assert_eq!(ids["Cube"], 2);
                let other = if deleted { ("edit.delete", json!({"objects":[2]})) } else { ("object.rename", json!({"object":2,"name":"Away"})) };
                f.colleague(&[other]);
                let mut params = match command {
                    "camera.move" => {
                        json!({"id":typed(ids["Camera"]),"preset":if path == "to" {"whip"} else {"pushIn"},"target":typed(ids["C1"]),"duration":2,"start":1})
                    }
                    "light.studio" => json!({}),
                    _ => json!({"ids":[typed(ids["C0"])],"duration":2,"start":1}),
                };
                params[path] = form.clone();
                let write = json!({"basis":basis,"steps":[{"command":command,"params":params}]});
                if form.is_array() {
                    f.ok("run", write).await;
                } else {
                    let before = std::fs::read(f.file()).unwrap();
                    let refused = f.refused("run", write).await;
                    // A name is refused by the kit, naming the typed id; a number already by the
                    // schema's types (a string or a point, a list of numbers).
                    if form.is_string() {
                        assert_names_the_kept_way(&refused, "object:<n>");
                    } else {
                        assert_names_the_kept_way(&refused, "expected a string");
                        assert_names_the_kept_way(&refused, "or a list of a number");
                    }
                    assert_eq!(std::fs::read(f.file()).unwrap(), before);
                }
                f.shutdown().await;
            }
        }
    }
}
