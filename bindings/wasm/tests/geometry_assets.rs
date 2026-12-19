//! Meshes and groomed hair are attachments (owner decision E3, 2026-12-03): a mesh's bytes are cut
//! into parts where their content says (kition-scene-kdm `geometry.rs`), each part an asset the
//! host keeps, named `kition-asset:<sha256>`. A change carries the mesh's manifest (references),
//! never geometry bytes, and an edit makes new only the parts it touched: a sculpt stroke on a
//! dense mesh puts a few parts, not the mesh. The `.kscene` file holds references only.
//!
//! `cargo test -p kition-scene-kit --test geometry_assets -- --nocapture` prints the sizes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeSet;

use kition_kit::KitDocument;
use kition_kit::session::{__export_changes, __snapshot, __version};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn refs(doc: &SceneDocument) -> BTreeSet<String> {
    doc.asset_list().as_array().unwrap().iter().map(|asset| asset["asset"].as_str().unwrap().to_owned()).collect()
}

/// What one command sends: the change's bytes, the new parts, and their bytes.
struct Sent {
    change: usize,
    new_parts: usize,
    new_bytes: usize,
    parts: usize,
    mesh_bytes: usize,
}

fn measure(doc: &mut SceneDocument, object: &str, command: &str, params: Value) -> Sent {
    let (before, version) = (refs(doc), __version(doc));
    run(doc, command, params);
    let change = __export_changes(doc, &version).unwrap();
    assert!(doc.blobs_since(&version).unwrap().is_empty(), "no bytes travel beside the change");
    let after = refs(doc);
    let fresh: Vec<&String> = after.difference(&before).collect();
    let new_bytes = fresh.iter().map(|reference| doc.asset_bytes(reference).len()).sum();
    let listed = doc.asset_list();
    let mesh: Vec<&Value> = listed.as_array().unwrap().iter().filter(|asset| asset["name"] == format!("{object} mesh")).collect();
    let mesh_bytes = mesh.iter().map(|asset| doc.asset_bytes(asset["asset"].as_str().unwrap()).len()).sum();
    // The change names the new assets and holds none of their bytes: a mesh's new reference
    // (its bytes, or its parts list) is in the change, and each new part is in a new parts list.
    let lists: Vec<Vec<u8>> = listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|asset| asset["mime"] == kition_scene_kdm::geometry::PARTS_MIME && fresh.contains(&&asset["asset"].as_str().unwrap().to_owned()))
        .map(|asset| doc.asset_bytes(asset["asset"].as_str().unwrap()))
        .collect();
    for reference in &fresh {
        let bytes = doc.asset_bytes(reference);
        let hash = reference.trim_start_matches("kition-asset:").as_bytes();
        let named = change.windows(64).any(|window| window == hash) || lists.iter().any(|list| list.windows(64).any(|window| window == hash));
        assert!(named, "the change names {reference}, itself or through a new parts list");
        assert!(bytes.len() < 64 || !change.windows(64).any(|window| window == &bytes[..64]), "the change holds no part's bytes");
    }
    Sent { change: change.len(), new_parts: fresh.len(), new_bytes, parts: mesh.len(), mesh_bytes }
}

fn report(what: &str, sent: &Sent) {
    eprintln!(
        "{what}: mesh {} bytes in {} parts; change {} bytes; {} new parts, {} bytes to put",
        sent.mesh_bytes, sent.parts, sent.change, sent.new_parts, sent.new_bytes
    );
}

#[test]
fn a_typical_mesh_edit_sends_references_and_the_parts_it_made() {
    let mut doc = SceneDocument::create("Edit.kscene", 800, 600).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addUvSphere", json!({ "name": "Ball" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "faces": [0] }));
    let sent = measure(&mut doc, "Ball", "mesh.extrude", json!({ "distance": 0.25 }));
    report("UV sphere (32 x 16), extrude one face in Edit Mode", &sent);
    assert_eq!((sent.parts, sent.new_parts), (1, 1), "a small mesh is one part, sent again");
    assert!(sent.change < 4 * 1024, "the change is a reference: {} bytes", sent.change);
}

#[test]
fn a_sculpt_stroke_on_a_dense_mesh_puts_a_few_parts() {
    let mut doc = SceneDocument::create("Sculpt.kscene", 800, 600).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addGrid", json!({ "name": "Clay", "xSubdivisions": 450, "ySubdivisions": 450, "size": 2 }));
    run(&mut doc, "mode.sculpt", json!({}));
    let vertices = doc.scene().object_named("Clay").unwrap().mesh().unwrap().positions.len();
    assert!(vertices > 200_000, "{vertices} vertices");
    let sent = measure(&mut doc, "Clay", "sculpt.stroke", json!({ "points": [[0.2, 0.3, 0], [0.3, 0.3, 0]], "worldRadius": 0.05, "strength": 1 }));
    report(&format!("grid of {vertices} vertices, one sculpt stroke"), &sent);
    assert!(sent.parts > 50, "a dense mesh is many parts: {}", sent.parts);
    assert!(sent.new_parts >= 1 && sent.new_parts <= 8, "{} new parts of {}", sent.new_parts, sent.parts);
    assert!(sent.new_bytes * 10 < sent.mesh_bytes, "a stroke puts a small share of the mesh: {} of {}", sent.new_bytes, sent.mesh_bytes);
    assert!(sent.change < 32 * 1024, "the change is references: {} bytes", sent.change);

    // A peer on the KDM state alone lacks the parts until the host's store hands them over: first
    // the mesh's parts list (the asset its reference names), then the parts the list names.
    let mut peer = SceneDocument::open_with_kdm_state("Sculpt.kscene", &[], &__snapshot(&doc).unwrap(), &doc.blobs_bundle()).unwrap();
    let wanted = peer.wanted_assets();
    assert_eq!(wanted.len(), 1, "the parts list: {wanted:?}");
    peer.add_asset(&wanted[0], &doc.asset_bytes(&wanted[0])).unwrap();
    assert_eq!(peer.wanted_assets().len(), sent.parts - 1, "then every part the list names");
    assert!(peer.scene().object_named("Clay").unwrap().mesh().unwrap().positions.is_empty(), "no mesh before its parts came");
    assert!(peer.add_blobs(&doc.asset_bundle()).unwrap());
    assert!(peer.wanted_assets().is_empty());
    assert_eq!(peer.scene().object_named("Clay").unwrap().mesh(), doc.scene().object_named("Clay").unwrap().mesh());
    assert!(!peer.dirty(), "taking bytes is not an edit");
    let file = doc.save_file(None).unwrap();
    let alone = SceneDocument::open("Sculpt.kscene", &file).unwrap();
    assert!(alone.wanted_assets().is_empty());
    assert_eq!(alone.scene().object_named("Clay").unwrap().mesh(), doc.scene().object_named("Clay").unwrap().mesh());
}
