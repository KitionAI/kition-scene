//! NLA groups/transitions and Limits through the document transaction and file boundaries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};
fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|e| panic!("{command}: {e}"))
}
mod scenes;

fn cube(doc: &SceneDocument) -> Value {
    doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|o| o["name"] == "Cube").unwrap().clone()
}
fn at(doc: &mut SceneDocument, frame: f64) -> f64 {
    run(doc, "frame.set", json!({"frame":frame}));
    cube(doc)["location"][0].as_f64().unwrap()
}
fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
}

#[test]
fn two_strips_take_transition_meta_and_round_trip_undo() {
    let mut doc = scenes::two_strips();
    let before = cube(&doc)["nla"].clone();
    assert_eq!(before["tracks"][0]["strips"].as_array().unwrap().len(), 2);
    near(at(&mut doc, 16.0), 10.0);
    run(&mut doc, "nla.addTransition", json!({"object":"Cube","track":0,"strip":0}));
    assert_eq!(cube(&doc)["nla"]["tracks"][0]["strips"][1]["kind"], "transition");
    near(at(&mut doc, 16.0), 5.0);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(cube(&doc)["nla"], before);
    run(&mut doc, "edit.redo", json!({}));
    near(at(&mut doc, 16.0), 5.0);
    run(&mut doc, "nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":2}));
    assert_eq!(cube(&doc)["nla"]["tracks"][0]["strips"][0]["children"].as_array().unwrap().len(), 3);
    near(at(&mut doc, 16.0), 5.0);
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":0,"start":11,"end":71}));
    near(at(&mut doc, 41.0), 5.0);
    near(at(&mut doc, 21.0), 5.0);
    run(&mut doc, "edit.undo", json!({}));
    near(at(&mut doc, 16.0), 5.0);
    run(&mut doc, "edit.redo", json!({}));
    let saved = doc.save_file(None).unwrap();
    let mut back = SceneDocument::open("Saved.kscene", &saved).unwrap();
    assert_eq!(cube(&back)["nla"], cube(&doc)["nla"]);
    near(at(&mut back, 41.0), 5.0);
    run(&mut back, "nla.dissolveMeta", json!({"object":"Cube","track":0,"strip":0}));
    assert_eq!(cube(&back)["nla"]["tracks"][0]["strips"].as_array().unwrap().len(), 3);
    near(at(&mut back, 41.0), 5.0);
    run(&mut back, "edit.undo", json!({}));
    assert_eq!(cube(&back)["nla"]["tracks"][0]["strips"][0]["kind"], "meta");
}

#[test]
fn limits_are_transactional_and_survive_action_tweaking_and_save() {
    let mut doc = scenes::two_strips();
    run(&mut doc, "nla.tweak", json!({"object":"Cube","track":0,"strip":0}));
    let target = cube(&doc)["id"].clone();
    let params = json!({"id":target,"property":"location","index":0,"kind":"limits","minX":3,"maxX":8,"minY":4,"maxY":6});
    let schema = doc.commands().into_iter().find(|command| command.id == "graph.setModifier").unwrap().schema.unwrap();
    kition_kit::schema::check_params(
        &schema,
        json!({"id":target,"property":"location","index":0,"modifier":0,"minX":null,"maxX":null,"minY":null,"maxY":null}).as_object().unwrap(),
    )
    .unwrap();
    run(&mut doc, "graph.addModifier", params);
    near(at(&mut doc, 1.0), 4.0);
    near(at(&mut doc, 11.0), 6.0);
    run(&mut doc, "edit.undo", json!({}));
    near(at(&mut doc, 11.0), 10.0);
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "graph.setModifier", json!({"id":target,"property":"location","index":0,"modifier":0,"minY":null}));
    near(at(&mut doc, 1.0), 2.0);
    run(&mut doc, "nla.tweakExit", json!({"object":"Cube"}));
    let mut back = SceneDocument::open("Saved.kscene", &doc.save_file(None).unwrap()).unwrap();
    near(at(&mut back, 1.0), 2.0);
    near(at(&mut back, 11.0), 6.0);
}

#[test]
fn shared_action_tweak_keeps_the_first_edit_when_the_other_strip_exits() {
    let mut doc = scenes::two_strips();
    run(&mut doc, "object.addCube", json!({"name":"Other"}));
    run(&mut doc, "nla.addStrip", json!({"object":"Other","action":"Move","start":1}));
    run(&mut doc, "nla.tweak", json!({"object":"Cube","track":0,"strip":0}));
    let id = cube(&doc)["id"].clone();
    run(&mut doc, "graph.moveKey", json!({"id":id,"property":"location","index":0,"frame":11,"value":16}));
    near(at(&mut doc, 11.0), 16.0);
    let before = doc.inspect().unwrap();
    let other = json!({"object":"Other","track":0,"strip":0});
    let second = doc.execute("nla.tweak", other.clone());
    if let Err(reason) = &second {
        assert!(reason.starts_with("not-allowed") && reason.contains("Move") && reason.contains("Cube"), "{reason}");
        assert_eq!(doc.inspect().unwrap(), before);
    }
    run(&mut doc, "nla.tweakExit", json!({"object":"Cube"}));
    // A second session that started above still holds the old value of 10.
    if second.is_err() {
        run(&mut doc, "nla.tweak", other);
    }
    run(&mut doc, "nla.tweakExit", json!({"object":"Other"}));
    let mut saved = SceneDocument::open("Shared.kscene", &doc.save_file(None).unwrap()).unwrap();
    let x = at(&mut saved, 11.0);
    assert!((x - 16.0).abs() < 1e-4, "a stale tweak overwrote the first edit: {x}");
    assert!(second.is_err(), "the second edit must wait for the shared action");
    near(at(&mut saved, 31.0), 16.0);
}

#[test]
fn shared_action_tweak_does_not_block_different_actions() {
    let mut doc = scenes::two_strips();
    run(&mut doc, "object.addCube", json!({"name":"Other"}));
    run(&mut doc, "animation.insertKey", json!({"objects":"Other","properties":["location"]}));
    run(&mut doc, "nla.pushDown", json!({"object":"Other","name":"Slide"}));
    for name in ["Cube", "Other"] {
        run(&mut doc, "nla.tweak", json!({"object":name,"track":0,"strip":0}));
    }
    for name in ["Other", "Cube"] {
        run(&mut doc, "nla.tweakExit", json!({"object":name}));
    }
    near(at(&mut doc, 11.0), 10.0);
}

#[test]
fn invalid_group_edits_leave_the_document_unchanged() {
    let mut doc = scenes::two_strips();
    run(&mut doc, "nla.addTransition", json!({"object":"Cube","track":0,"strip":0}));
    let before = cube(&doc)["nla"].clone();
    for (command, params) in [
        ("nla.addTransition", json!({"object":"Cube","track":0,"strip":0})),
        ("nla.makeMeta", json!({"object":"Cube","track":0,"first":1,"last":2})),
        ("nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":99})),
        ("nla.dissolveMeta", json!({"object":"Cube","track":0,"strip":0})),
        ("nla.setStrip", json!({"object":"Cube","track":0,"strip":1,"start":12})),
    ] {
        assert!(doc.execute(command, params).is_err(), "{command}");
        assert_eq!(cube(&doc)["nla"], before);
    }
    run(&mut doc, "nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":2}));
    let before = cube(&doc)["nla"].clone();
    for values in [json!({"end":0}), json!({"end":1e30}), json!({"scale":2}), json!({"repeat":2}), json!({"reversed":true})] {
        let mut params = json!({"object":"Cube","track":0,"strip":0});
        for (key, value) in values.as_object().unwrap() {
            params[key] = value.clone();
        }
        assert!(doc.execute("nla.setStrip", params).is_err());
        assert_eq!(cube(&doc)["nla"], before);
    }
    for _ in 0..15 {
        run(&mut doc, "nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":0}));
    }
    let before = cube(&doc)["nla"].clone();
    assert!(doc.execute("nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":0})).is_err());
    assert_eq!(cube(&doc)["nla"], before);
}

#[test]
fn transition_and_group_commands_count_nested_descendants() {
    use kition_kit::kdm::{ActorId, DocId, KdmState, Origin};
    use kition_scene_model::animation::Action;
    use kition_scene_model::nla::{NlaStrip, NlaTrack};
    use kition_scene_model::{ObjectData, Scene};
    let mut scene = Scene::empty();
    let object = scene.add_object("Cube", ObjectData::Empty { size: 1.0 });
    let action = Action { name: "Move".into(), channels: Vec::new() };
    scene.animation.actions.push(action.clone());
    let strips = (0..1023).map(|i| NlaStrip::new(format!("Strip {i}"), &action, 1.0 + i as f32 * 3.0)).collect();
    scene.object_mut(object).unwrap().nla.tracks.push(NlaTrack { name: "Track".into(), strips, muted: false, solo: false });
    scene.nla_make_meta(object, 0, 0, 1021).unwrap();
    scene.validate().unwrap();
    let (kdm_state, _) =
        KdmState::create_with(kition_scene_kdm::schema(), DocId::new(), ActorId::from_u64(1).unwrap(), &Origin::system("create"), |tx| {
            kition_scene_kdm::write::write_scene(tx, &scene)
        })
        .unwrap();
    let file = kition_scene_kscene::Container {
        meta: kition_scene_kscene::Meta {
            kdm: kition_kit::kdm::KDM_VERSION,
            schema_version: 1,
            doc_id: kdm_state.doc_id().to_string(),
            ..Default::default()
        },
        content: kdm_state.content_snapshot().unwrap(),
        ..Default::default()
    };
    let mut doc = SceneDocument::open("Full.kscene", &kition_scene_kscene::write(&file).unwrap()).unwrap();
    let before = cube(&doc)["nla"].clone();
    for (command, params) in
        [("nla.addTransition", json!({"object":"Cube","track":0,"strip":0})), ("nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":1}))]
    {
        assert!(doc.execute(command, params).is_err(), "{command}");
        assert_eq!(cube(&doc)["nla"], before);
    }
}

#[test]
fn transitions_follow_moved_and_resized_neighbors() {
    fn bounds(doc: &SceneDocument) -> Value {
        json!(
            cube(doc)["nla"]["tracks"][0]["strips"]
                .as_array()
                .unwrap()
                .iter()
                .map(|strip| { json!({"kind":strip["kind"],"start":strip["start"],"end":strip["end"]}) })
                .collect::<Vec<_>>()
        )
    }
    let reference: Value = serde_json::from_str(include_str!("../../../crates/engine/model/tests/fixtures/nla-groups-move-reference.json")).unwrap();
    let mut doc = scenes::two_strips();
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":1,"start":31}));
    run(&mut doc, "nla.addTransition", json!({"object":"Cube","track":0,"strip":0}));
    assert_eq!(bounds(&doc), reference["states"]["initial"]);
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":0,"start":12}));
    assert_eq!(bounds(&doc), reference["states"]["leftMoved"]);
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":0,"scale":0.5}));
    assert_eq!(bounds(&doc), reference["states"]["leftScaled"]);
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":2,"start":24}));
    assert_eq!(bounds(&doc), reference["states"]["rightMoved"]);
    run(&mut doc, "nla.makeMeta", json!({"object":"Cube","track":0,"first":0,"last":0}));
    run(&mut doc, "nla.setStrip", json!({"object":"Cube","track":0,"strip":0,"start":18}));
    assert_eq!(bounds(&doc), reference["states"]["metaMoved"]);
}

/// Removing an action takes away the strips that play it inside meta strips too, with the
/// transition beside them (`Nla::follow_action`): the cube's two strips, A then B with a
/// transition between, are grouped into a meta strip and that one into another, and the person
/// removes action A by command. Only B plays; undo gives back the nested strips exactly, redo
/// takes them away again. (Before the plain model this was a concurrent removal and grouping,
/// merged; one person now reaches the same state through the command.)
#[test]
fn removing_an_action_takes_its_nested_strips_away() {
    use kition_kit::kdm::{ActorId, DocId, KdmState, Origin};
    use kition_scene_model::animation::{Action, ActionChannel, Property};
    use kition_scene_model::{Interpolation, Keyframe, ObjectData, Scene};
    let mut scene = Scene::empty();
    let id = scene.add_object("Cube", ObjectData::Empty { size: 1.0 });
    for (name, value) in [("A", 0.0), ("B", 30.0)] {
        scene.animation.actions.push(Action {
            name: name.into(),
            channels: vec![ActionChannel {
                property: Property::Location,
                index: 0,
                path: String::new(),
                keys: vec![
                    Keyframe { frame: 1.0, value, interpolation: Interpolation::Linear },
                    Keyframe { frame: 11.0, value: value + 10.0, interpolation: Interpolation::Linear },
                ],
                modifiers: Vec::new(),
            }],
        });
    }
    scene.nla_add_strip(id, None, "A", 1.0).unwrap();
    scene.nla_add_strip(id, Some(0), "B", 21.0).unwrap();
    scene.nla_add_transition(id, 0, 0).unwrap();
    scene.nla_make_meta(id, 0, 0, 2).unwrap();
    scene.nla_make_meta(id, 0, 0, 0).unwrap();
    scene.validate().unwrap();
    let (kdm_state, _) =
        KdmState::create_with(kition_scene_kdm::schema(), DocId::new(), ActorId::from_u64(1).unwrap(), &Origin::system("create"), |tx| {
            kition_scene_kdm::write::write_scene(tx, &scene)
        })
        .unwrap();
    let file = kition_scene_kscene::Container {
        meta: kition_scene_kscene::Meta {
            kdm: kition_kit::kdm::KDM_VERSION,
            schema_version: 1,
            doc_id: kdm_state.doc_id().to_string(),
            ..Default::default()
        },
        content: kdm_state.content_snapshot().unwrap(),
        ..Default::default()
    };
    let mut doc = SceneDocument::open("Nested.kscene", &kition_scene_kscene::write(&file).unwrap()).unwrap();
    let played = |doc: &SceneDocument| {
        let mut played = Vec::new();
        for track in &doc.scene().object_named("Cube").unwrap().nla.tracks {
            for strip in &track.strips {
                strip.visit_actions(&mut |name| played.push(name.to_string()));
            }
        }
        // The actions played, in name order (a meta strip visits its children in its own order).
        played.sort();
        played
    };
    assert_eq!(played(&doc), ["A", "B"], "the control: both play, nested");
    let before = cube(&doc)["nla"].clone();
    run(&mut doc, "action.remove", json!({ "name": "A" }));
    doc.scene().validate().unwrap();
    assert_eq!(played(&doc), ["B"]);
    let removed = cube(&doc)["nla"].clone();
    let back = SceneDocument::open("Saved.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(played(&back), ["B"], "the saved file plays B alone");
    assert_eq!(cube(&back)["nla"], removed);
    back.scene().validate().unwrap();
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(cube(&doc)["nla"], before, "undo gives back the nested strips");
    assert_eq!(played(&doc), ["A", "B"]);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(cube(&doc)["nla"], removed);
    assert_eq!(played(&doc), ["B"]);
}

fn remove_tweak_owner(command: &str, params: Value) {
    let mut doc = scenes::two_strips();
    run(&mut doc, "object.addCube", json!({"name":"Other"}));
    run(&mut doc, "nla.addStrip", json!({"object":"Other","action":"Move","start":1}));
    run(&mut doc, "nla.tweak", json!({"object":"Other","track":0,"strip":0}));
    let id = doc.scene().object_named("Other").unwrap().id;
    run(&mut doc, "graph.moveKey", json!({"id":id,"property":"location","index":0,"frame":11,"value":17}));
    run(&mut doc, "select.objects", json!({"objects":["Other","Cube"]}));
    let before = doc.inspect().unwrap();
    let removal = doc.execute(command, params.clone());
    if let Err(reason) = &removal {
        assert!(reason.starts_with("not-allowed") && reason.contains("Move") && reason.contains("Other"), "{reason}");
        assert_eq!(doc.inspect().unwrap(), before);
        run(&mut doc, "nla.tweakExit", json!({"object":"Other"}));
        run(&mut doc, command, params);
    }
    assert!(doc.scene().object_named("Other").is_none());
    let mut saved = SceneDocument::open("Remaining.kscene", &doc.save_file(None).unwrap()).unwrap();
    let x = at(&mut saved, 11.0);
    assert!((x - 17.0).abs() < 1e-4, "removing the tweak owner lost the edit: {command} left {x}");
    assert!(removal.is_err());
    near(at(&mut saved, 31.0), 17.0);
}

#[test]
fn tweak_owner_delete() {
    remove_tweak_owner("edit.delete", json!({"objects":["Camera","Other"]}));
}

#[test]
fn tweak_owner_join() {
    remove_tweak_owner("object.join", json!({}));
}
