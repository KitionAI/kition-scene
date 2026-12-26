//! Tool ids (KitObjectModel OM9): every object, material, node group and node
//! holds the engine's id (the id `scene_inspect` lists and commands take) in its read-only `key`
//! field, and every image its asset reference in `asset` (`kition-asset:<sha256>`), which the
//! schema names as the type's tool id. The ids are stored in the `.kscene` file's KDM state, so they survive saving, reopening and
//! another program rewriting the file. Objects, materials, node groups, nodes and modifiers share one
//! id space (the engine mints them from one counter per actor); each type's tool id names its kind
//! (`object:12`, `material:7`, `nodeGroup:3`, `node:4`, `modifier:9`), the one form an agent reads
//! and writes. The repair numbers a
//! record that has no key (a batch created it: the field is read-only) and gives another key to
//! an object or material whose key another object or material holds, the same on every KDM state
//! that takes the same changes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::kdm::{ActorId, DocId, KdmState, ObjectId, Origin};
use kition_kit::session::MemoryBlobs;
use kition_scene_kdm::mesh_blob::MeshCache;
use kition_scene_kdm::read::read_scene;
use kition_scene_kdm::write::write_scene;
use kition_scene_kdm::{repair, root_id, schema};
use kition_scene_model::Scene;
use serde_json::{Map, Value, json};

fn create(scene: &Scene) -> (KdmState, MemoryBlobs) {
    let mut blobs = MemoryBlobs::default();
    let (kdm_state, written) =
        KdmState::create_with(schema(), DocId::new(), ActorId::random(), &Origin::system("create"), |tx| write_scene(tx, scene)).unwrap();
    for blob in written.assets {
        kition_kit::session::BlobSink::put(&mut blobs, &blob.bytes, "application/octet-stream");
    }
    (kdm_state, blobs)
}

/// A second KDM state of `base` (a snapshot of `a` before its edits) takes `a`'s changes in order;
/// then each repairs on its own.
fn follow_and_repair(a: &mut KdmState, base: &[u8]) -> KdmState {
    let mut b = KdmState::load(schema(), base, ActorId::random()).unwrap();
    b.import_changes(&a.export_changes(&b.version()).unwrap()).unwrap();
    for kdm_state in [&mut *a, &mut b] {
        kdm_state.transact(&Origin::system("repair"), |tx| Ok(repair::repair(tx).unwrap())).unwrap();
    }
    b
}

/// The schema names `key` as the tool id of objects, materials, node groups and nodes (read-only
/// and optional, so a batch may create them), and `asset` as an image's; tool ids change nothing
/// stored, so the schema version stays.
#[test]
fn the_schema_declares_tool_ids() {
    let parsed: Value = serde_json::from_str(kition_scene_kdm::SCHEMA).unwrap();
    for (ty, prefix) in [("Object", "object:"), ("Material", "material:"), ("NodeGroup", "nodeGroup:"), ("Node", "node:"), ("Modifier", "modifier:")]
    {
        assert_eq!(parsed["types"][ty]["toolId"], json!({ "field": "key", "prefix": prefix }), "{ty}");
        assert_eq!(
            parsed["types"][ty]["fields"]["key"],
            json!({ "kind": "integer", "optional": true, "readOnly": true,
            "minimum": 1, "maximum": u32::MAX, "multipleOf": 1 }),
            "{ty}"
        );
    }
    assert_eq!(parsed["types"]["Image"]["toolId"], json!({ "field": "asset" }));
    assert_eq!(parsed["types"]["Image"]["fields"]["asset"]["readOnly"], true);
    assert!(parsed["types"]["Link"].get("toolId").is_none(), "links are told under their node group");
    assert_eq!(schema().schema_version, 1, "tool ids change nothing stored");
}

/// The fields of `object` but `key`: a copy a batch could create.
fn without_key(kdm_state: &KdmState, object: &ObjectId) -> Map<String, Value> {
    let ty = kdm_state.object_type(object).unwrap();
    let mut fields = Map::new();
    for name in schema().types[&ty].fields.keys() {
        if name == "key" {
            continue;
        }
        let value = kdm_state.get(object, name).unwrap_or(Value::Null);
        if !value.is_null() {
            fields.insert(name.clone(), value);
        }
    }
    fields
}

/// An object and a material a batch created without a key are numbered by the repair, the same
/// on every KDM state that takes the batch, and the scene reads them with those keys (before, an
/// object without a key was left out of the scene).
#[test]
fn records_created_without_a_key_are_numbered_alike_on_every_kdm_state() {
    let (mut a, blobs) = create(&Scene::starter());
    let base = a.snapshot().unwrap();
    let cube = a.list(&root_id(), "objects").unwrap()[0].clone();
    let material = a.list(&root_id(), "materials").unwrap()[0].clone();
    let (object_fields, material_fields) = (without_key(&a, &cube), without_key(&a, &material));
    a.transact(&Origin::person("b"), |tx| {
        let made = tx.create("Object", object_fields.clone())?;
        tx.list_insert(&root_id(), "objects", 0, &made)?;
        let made = tx.create("Material", material_fields.clone())?;
        tx.list_insert(&root_id(), "materials", 1, &made)?;
        Ok(())
    })
    .unwrap();
    let b = follow_and_repair(&mut a, &base);
    assert_eq!(a.state_json().unwrap(), b.state_json().unwrap(), "both KDM states write the same keys");
    let keys: Vec<Value> =
        ["objects", "materials"].iter().flat_map(|list| a.list(&root_id(), list).unwrap()).map(|object| a.get(&object, "key").unwrap()).collect();
    assert!(keys.iter().all(Value::is_u64), "every record numbered: {keys:?}");
    let mut unique = keys.clone();
    unique.sort_by_key(|key| key.as_u64());
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "every record has its own key: {keys:?}");
    let scene = read_scene(&a, &blobs, &mut MeshCache::default()).unwrap();
    assert_eq!(scene.objects.len(), 4, "the copy is read");
    assert_eq!(scene.materials.len(), 2);
}

/// A material whose key an object holds (a batch wrote it) is given another: objects and
/// materials share one id space.
#[test]
fn a_material_holding_an_objects_key_is_given_another() {
    let (mut a, _) = create(&Scene::starter());
    let base = a.snapshot().unwrap();
    let cube = a.list(&root_id(), "objects").unwrap()[0].clone();
    let material = a.list(&root_id(), "materials").unwrap()[0].clone();
    let taken = a.get(&cube, "key").unwrap();
    a.transact(&Origin::person("b"), |tx| tx.set(&material, "key", taken.clone())).unwrap();
    let b = follow_and_repair(&mut a, &base);
    let now = a.get(&material, "key").unwrap();
    assert_eq!(now, b.get(&material, "key").unwrap(), "the same on both KDM states");
    assert_ne!(now, taken, "the material was given a key of its own");
    assert_eq!(a.get(&cube, "key").unwrap(), taken, "the object keeps its key");
}
