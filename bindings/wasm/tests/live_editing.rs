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
    let mut joined = SceneDocument::open_with_replica(FILE, &bytes, &snapshot, &doc.blobs_bundle()).unwrap();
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
    let blobs = docs[writer].blobs_bundle();
    *seq += 1;
    for (i, doc) in docs.iter_mut().enumerate() {
        if i == writer {
            import(doc, LiveRequest::Accept(*seq, changes.clone()));
        } else {
            doc.add_blobs(&blobs).unwrap();
            import(doc, LiveRequest::Receive(*seq, changes.clone(), None));
        }
    }
}

fn base() -> SceneDocument {
    let mut doc = SceneDocument::create(FILE, 320, 240).unwrap();
    run(&mut doc, "object.addText", json!({"name":"Words","body":"T"}));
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
    let body = |doc: &SceneDocument| match &doc.scene().object_named("Words").unwrap().data {
        kition_scene_model::ObjectData::Text(text) => text.body.clone(),
        _ => unreachable!(),
    };
    assert_eq!(body(&docs[0]), "T猫🌐");
    run(&mut docs[0], "object.hide", json!({"objects":["Words","Cube"]}));
    run(&mut docs[1], "object.rename", json!({"object":"Camera","name":"PeerCamera"}));
    submit(&mut docs, 1, &mut seq);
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
        submit(&mut docs, i, &mut seq);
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
    let mut first = SceneDocument::open_with_replica(FILE, &[], &__snapshot(&source).unwrap(), &source.blobs_bundle()).unwrap();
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
