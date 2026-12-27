//! Ordered edits through the same import and export ports as the editor.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::live_port::LiveRequest;
use kition_kit::session::{__export_changes, __snapshot, __version, KitSessionDocument};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const FILE: &str = "Together.kscene";

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap()
}

fn import(doc: &mut SceneDocument, request: LiveRequest) {
    request.through(|key| KitSessionDocument::import_changes(doc, key), str::to_owned).unwrap();
}

fn pending(doc: &SceneDocument) -> Vec<u8> {
    LiveRequest::Export.through(|key| __export_changes(doc, key), str::to_owned).unwrap()
}

fn join(doc: &mut SceneDocument, seq: u64) -> SceneDocument {
    let bytes = doc.save(Some(FILE)).unwrap();
    let snapshot = __snapshot(doc).unwrap();
    let mut joined = SceneDocument::open_with_kdm_state(FILE, &bytes, &snapshot, &doc.blobs_bundle()).unwrap();
    assert_eq!(__version(&joined), __version(doc), "opening the checkpoint appended a change");
    assert!(__snapshot(&joined).unwrap() == snapshot, "opening changed the snapshot");
    assert_eq!(joined.save(Some(FILE)).unwrap(), bytes);
    import(&mut joined, LiveRequest::Start(seq));
    assert!(!joined.dirty(), "negotiating live editing dirtied the checkpoint");
    assert!(pending(&joined).is_empty());
    joined
}

fn submit(docs: &mut [SceneDocument], writer: usize, seq: &mut u64) {
    let changes = pending(&docs[writer]);
    assert!(!changes.is_empty());
    // A change carries no bytes: the attachments it names (the parts of a mesh) come from the
    // host's asset store, which the writer's editor keeps them in.
    assert!(docs[writer].blobs_bundle().is_empty() && docs[writer].blobs_since(&[]).unwrap().is_empty());
    let writer_assets = docs[writer].asset_bundle();
    *seq += 1;
    for (i, doc) in docs.iter_mut().enumerate() {
        if i == writer {
            import(doc, LiveRequest::Accept(*seq, changes.clone()));
        } else {
            import(doc, LiveRequest::Receive(*seq, changes.clone(), None));
            if !doc.wanted_assets().is_empty() {
                doc.add_blobs(&writer_assets).unwrap();
            }
            assert!(doc.wanted_assets().is_empty(), "every attachment the change names came from the store");
        }
    }
}

fn base() -> SceneDocument {
    let mut doc = SceneDocument::create(FILE, 320, 240).unwrap();
    run(&mut doc, "object.addText", json!({"name":"Words","text":"T"}));
    doc
}

#[test]
fn live_editing_checkpoint_text_and_personal_multi_object_undo() {
    let mut base = base();
    let mut docs = vec![join(&mut base, 0), join(&mut base, 0)];
    let mut seq = 0;
    run(&mut docs[0], "text.insert", json!({"object":"Words","text":"猫"}));
    run(&mut docs[1], "text.insert", json!({"object":"Words","text":"🌐"}));
    submit(&mut docs, 0, &mut seq);
    submit(&mut docs, 1, &mut seq);
    let body = |doc: &SceneDocument| {
        doc.scene()
            .object_named("Words")
            .and_then(|o| match &o.data {
                kition_scene_model::ObjectData::Text(text) => Some(text.body.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(body(&docs[0]), "T猫🌐");
    run(&mut docs[0], "object.hide", json!({"objects":["Words","Cube"]}));
    run(&mut docs[1], "object.rename", json!({"object":"Camera","name":"PeerCamera"}));
    submit(&mut docs, 1, &mut seq);
    let touched = LiveRequest::TouchedObjects(vec![pending(&docs[0])]).through(|key| __export_changes(&docs[1], key), str::to_owned).unwrap();
    let observed: Vec<Vec<String>> = serde_json::from_slice(&touched).unwrap();
    assert_eq!(observed[0].len(), 2, "history reports both hidden objects");
    submit(&mut docs, 0, &mut seq);
    for doc in &docs {
        assert!(doc.scene().object_named("Cube").unwrap().hidden);
        assert!(doc.scene().object_named("Words").unwrap().hidden);
    }
    run(&mut docs[0], "edit.undo", json!({}));
    submit(&mut docs, 0, &mut seq);
    for doc in &docs {
        assert!(!doc.scene().object_named("Words").unwrap().hidden);
        assert!(!doc.scene().object_named("Cube").unwrap().hidden);
        assert!(doc.scene().object_named("PeerCamera").is_some());
        assert_eq!(body(doc), "T猫🌐");
    }
    let third = join(&mut docs[1], seq);
    docs.push(third);
    let mut random = 98765u32;
    for turn in 0..35 {
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        let i = random as usize % 3;
        let command = if random & 8 == 0 { "object.addCube" } else { "object.addEmpty" };
        run(&mut docs[i], command, json!({"name":format!("Item {turn}")}));
        let j = (i + 1) % 3;
        run(&mut docs[j], "text.insert", json!({"object":"Words","text":format!("{turn}")}));
        // A third person moves or reorders an object every engine already has, concurrently
        // with the two unsent edits above.
        let k = (i + 2) % 3;
        let target = if turn == 0 { "Cube".to_owned() } else { format!("Item {}", random as usize % turn) };
        if random & 16 == 0 {
            run(&mut docs[k], "object.translate", json!({"objects":[target],"offset":[1,0,0]}));
        } else {
            let at = docs[k].scene().objects.iter().position(|o| o.name == target).unwrap();
            run(&mut docs[k], "object.order", json!({"object":target,"index":usize::from(at == 0)}));
        }
        submit(&mut docs, i, &mut seq);
        submit(&mut docs, k, &mut seq);
        submit(&mut docs, j, &mut seq);
    }
    let cold = join(&mut docs[2], seq);
    for doc in &docs {
        assert!(__snapshot(doc).unwrap() == __snapshot(&cold).unwrap());
        assert!(pending(doc).is_empty());
    }
}

#[test]
fn live_editing_remote_during_transform_and_deletion_in_text_edit() {
    let mut source = base();
    // Start directly to test the gesture independently of checkpoint cleanliness.
    let mut first = SceneDocument::open_with_kdm_state(FILE, &[], &__snapshot(&source).unwrap(), &source.asset_bundle()).unwrap();
    import(&mut first, LiveRequest::Start(0));
    import(&mut source, LiveRequest::Start(0));
    let mut docs = [first, source];
    let mut seq = 0;
    run(&mut docs[0], "select.objects", json!({"objects":"Cube"}));
    run(&mut docs[0], "modal.begin", json!({"kind":"move","at":[100,100]}));
    for key in ["x", "3"] {
        run(&mut docs[0], "modal.key", json!({"key":key}));
    }
    run(&mut docs[1], "text.insert", json!({"object":"Words","text":"!"}));
    submit(&mut docs, 1, &mut seq);
    assert_eq!(run(&mut docs[0], "modal.state", json!({}))["active"], true);
    run(&mut docs[0], "modal.confirm", json!({}));
    submit(&mut docs, 0, &mut seq);
    for doc in &docs {
        assert_eq!(doc.scene().object_named("Cube").unwrap().location.x, 3.);
    }
    run(&mut docs[0], "select.objects", json!({"objects":"Words"}));
    run(&mut docs[0], "mode.shape", json!({}));
    run(&mut docs[1], "edit.delete", json!({"objects":["Words"]}));
    submit(&mut docs, 1, &mut seq);
    assert!(docs[0].session().shape.is_none());
    assert!(docs[0].session().editor.selected.is_empty());
}

#[test]
fn live_editing_repeated_letters_stay_at_the_authored_caret() {
    let mut source = base();
    run(&mut source, "text.set", json!({"object":"Words","text":"aaaa"}));
    let mut docs = [join(&mut source, 0), join(&mut source, 0)];
    for doc in &mut docs {
        run(doc, "select.objects", json!({"objects":"Words"}));
        run(doc, "mode.shape", json!({}));
    }
    run(&mut docs[0], "text.caret", json!({"by":-4}));
    run(&mut docs[1], "text.caret", json!({"by":-2}));
    run(&mut docs[0], "text.insert", json!({"text":"a"}));
    let mut seq = 0;
    submit(&mut docs, 0, &mut seq);
    assert_eq!(docs[1].inspect().unwrap()["mode"]["caret"], 3, "the incoming first a moves the caret between the original middle letters");
    run(&mut docs[1], "text.insert", json!({"text":"😀"}));
    submit(&mut docs, 1, &mut seq);
    for doc in &docs {
        assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "textEdit");
        assert!(matches!(&doc.scene().object_named("Words").unwrap().data, kition_scene_model::ObjectData::Text(t) if t.body == "aaa😀aa"));
    }
}

#[test]
fn live_editing_scopes_follow_durable_owners_on_two_engines() {
    let mut source = base();
    run(&mut source, "object.parent", json!({"objects":["Cube","Words"],"parent":"Camera"}));
    run(&mut source, "action.new", json!({"name":"Walk"}));
    let mut a = join(&mut source, 0);
    let mut b = join(&mut source, 0);
    let scope = |doc: &SceneDocument, command, params| doc.lease_scopes(command, &params).unwrap().as_array().unwrap().clone();
    let cube = scope(&a, "object.rename", json!({"object":"Cube","name":"Box"}));
    let text = scope(&b, "text.set", json!({"object":"Words","fontSize":2}));
    assert_eq!(cube.len(), 1);
    assert_eq!(text.len(), 1);
    assert_ne!(cube, text);
    let parent = scope(&a, "object.translate", json!({"objects":["Camera"],"offset":[1,0,0]}));
    assert!(parent.contains(&cube[0]) && parent.contains(&text[0]), "parent reserves both descendants");
    let move_cube = scope(&b, "object.translate", json!({"objects":["Cube"],"offset":[2,0,0]}));
    assert_eq!(move_cube, cube, "siblings can move independently");
    let delete = scope(&b, "edit.delete", json!({"objects":["Camera"]}));
    assert!(parent.iter().all(|s| delete.contains(s)));
    let order = scope(&a, "object.order", json!({"object":"Cube","index":0}));
    assert!(order.contains(&json!({"type":"page","page":cube[0]["page"]})));
    assert!(scope(&b, "object.addCube", json!({})).is_empty());
    assert!(scope(&b, "text.insert", json!({"object":"Words","text":"A"})).is_empty());
    run(&mut b, "select.objects", json!({"objects":"Cube"}));
    assert_eq!(scope(&b, "mode.toggle", json!({})), cube);
    let rename_action = scope(&a, "action.rename", json!({"name":"Walk","to":"Run"}));
    assert!(rename_action.iter().any(|s| s["type"] == "object" && s["page"] == "scene.actions"));
    let version = __version(&a);
    assert_eq!(scope(&a, "modelBatch", json!({"ops":[{"op":"set","target":cube[0]["id"],"field":"hidden","value":true}]})), cube);
    assert_eq!(__version(&a), version);
    assert!(pending(&a).is_empty());
    run(&mut a, "object.rename", json!({"object":"Cube","name":"Box"}));
    assert_eq!(scope(&a, "object.rename", json!({"object":"Box","name":"Renamed"})), cube);
}

/// A command's leases are planned by running it on a fork (the trial run): the plan writes nothing,
/// and every existing object a command changes is in its plan (lease gap L4), whatever the table of
/// what commands read names.
#[test]
fn live_editing_trial_run_plans_every_object_a_command_changes() {
    let mut source = base();
    run(&mut source, "object.addCube", json!({"name":"Second","location":[3,0,0]}));
    let names = ["Cube", "Second", "Words", "Light", "Camera"];
    let mut checked = 0;
    for (command, params) in [
        ("object.join", json!({})),
        ("object.shadeSmooth", json!({"objects":["Second"]})),
        ("object.hide", json!({"objects":["Second","Words"]})),
        ("object.parent", json!({"objects":["Second"],"parent":"Cube"})),
        ("object.convertToMesh", json!({"objects":["Words"]})),
    ] {
        let mut doc = join(&mut source, 0);
        // Join takes the selection: the active object last.
        run(&mut doc, "select.objects", json!({"objects":["Second","Cube"]}));
        assert!(pending(&doc).is_empty());
        let all = doc.lease_scopes("edit.delete", &json!({"objects":names})).unwrap();
        let objects: Vec<String> = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["page"] == "scene.objects" && s["type"] == "object")
            .map(|s| s["id"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(objects.len(), names.len(), "{all}");
        let version = __version(&doc);
        let plan = doc.lease_scopes(command, &params).unwrap_or_else(|e| panic!("{command} has no plan: {e}"));
        assert_eq!(__version(&doc), version, "planning {command} wrote a change");
        assert!(pending(&doc).is_empty(), "planning {command} left a change to send");
        let plan = plan.as_array().unwrap().clone();
        doc.execute(command, params.clone()).unwrap_or_else(|e| panic!("{command}: {e}"));
        let sent = pending(&doc);
        assert!(!sent.is_empty(), "{command} changed nothing");
        checked += 1;
        let changes: Value =
            serde_json::from_slice(&sent).unwrap_or_else(|e| panic!("{command}: {e} {:?}", String::from_utf8_lossy(&sent[..sent.len().min(80)])));
        for op in changes["changes"].as_array().into_iter().flatten().flat_map(|c| c["ops"].as_array().cloned().unwrap_or_default()) {
            let Some(id) = op["id"].as_str() else { continue };
            if objects.iter().any(|o| o == id) && op["field"] != "text" {
                assert!(plan.iter().any(|s| s["id"] == id), "{command} changes object {id} outside its plan {plan:?}");
            }
        }
    }
    assert_eq!(checked, 5);
}

#[test]
fn live_editing_remote_topology_releases_the_path_anchor() {
    use kition_kit::tools::{KitTools, PointerAction, PointerButton, ToolMods, ToolPointer};
    use kition_scene_model::glam::Vec4;
    let mut base = base();
    let mut docs = [join(&mut base, 0), join(&mut base, 0)];
    let mut seq = 0;
    let at = |doc: &SceneDocument, vertex: usize| {
        let projector = doc.session().editor.view.projector(doc.scene(), doc.width(), doc.height());
        let object = doc.scene().object_named("Cube").unwrap();
        let point = doc.scene().world_matrix(object.id).unwrap().transform_point3(object.mesh().unwrap().positions[vertex]);
        projector.to_screen(projector.view_projection() * Vec4::new(point.x, point.y, point.z, 1.0))
    };
    let click = |doc: &mut SceneDocument, vertex: usize, mods: ToolMods| {
        let at = at(doc, vertex);
        for action in [PointerAction::Down, PointerAction::Up] {
            let button = PointerButton::default();
            doc.pointer(&ToolPointer { action, x: f64::from(at.x), y: f64::from(at.y), mods, pressure: 1.0, zoom: 1.0, button, clicks: 1 }).unwrap();
        }
    };
    for doc in &mut docs {
        run(doc, "view.frameAll", json!({}));
        run(doc, "select.objects", json!({ "objects": "Cube" }));
        run(doc, "mode.set", json!({ "mode": "edit" }));
    }
    run(&mut docs[0], "view.toggleXray", json!({ "value": true }));
    run(&mut docs[0], "mesh.select", json!({ "vertices": [] }));
    click(&mut docs[0], 1, ToolMods::default());
    assert_eq!(docs[0].session().vertices, [1].into(), "the control: the click chose vertex 1");
    // The other person deletes vertex 0: vertex 1 is another corner now.
    run(&mut docs[1], "mesh.select", json!({ "vertices": [0] }));
    run(&mut docs[1], "mesh.deleteVertices", json!({}));
    submit(&mut docs, 1, &mut seq);
    assert_eq!(docs[0].scene().object_named("Cube").unwrap().mesh().unwrap().positions.len(), 7);
    run(&mut docs[0], "mesh.select", json!({ "vertices": [] }));
    click(&mut docs[0], 5, ToolMods { command: true, ..ToolMods::default() });
    assert_eq!(docs[0].session().vertices, [5].into(), "a path from a vertex nobody clicked");
}
