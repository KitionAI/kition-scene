//! The headless `kition-scene` saves on the direct path (feature `scene.file.content-only`): the
//! file a batch writes (on the environment's route: the kit offers agents no `scene_batch`) holds
//! the scene's content (`content.json`) and nothing of its history: no version, lineage, actor or
//! origin, and no overwritten value.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

/// Written once, overwritten at once: in no file.
const OVERWRITTEN: &str = "Ug5Le1Fo0Dw4";

/// Whether a file's content is the state alone: the content encoding's header with no version,
/// and no lineage, actor or origin anywhere (kition-sdk data model 7.4, C10).
fn holds_no_history(file: &[u8]) -> bool {
    let content = String::from_utf8(kition_scene_kscene::read(file).unwrap().content).unwrap();
    content.starts_with("{\"kdm\":1,\"kit\":\"kit.scene\",\"docId\":")
        && ["\"version\"", "\"lineage\"", "\"actor\"", "\"origin\""].iter().all(|key| !content.contains(key))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_batches_save_content_without_history() {
    let f = Fixture::new(2);
    assert!(holds_no_history(&std::fs::read(f.file()).unwrap()), "the fixture's file");
    let (details, _) = f.inspect().await;
    let cube = typed_ids_by_name(&details)["C0"].clone();
    let first = f.batch_ok(json!({ "ops": [{ "op": "set", "target": cube, "field": "name", "value": OVERWRITTEN }] })).await;
    assert!(first.get("error").is_none(), "{first}");
    let second = f.batch_ok(json!({ "ops": [{ "op": "set", "target": cube, "field": "name", "value": "Final" }] })).await;
    assert!(second.get("error").is_none(), "{second}");
    let file = std::fs::read(f.file()).unwrap();
    assert!(holds_no_history(&file), "the file holds no history");
    let content = kition_scene_kscene::read(&file).unwrap().content;
    assert!(!content.windows(OVERWRITTEN.len()).any(|window| window == OVERWRITTEN.as_bytes()), "the overwritten name is in no file");
    let named = on_disk(&f.file()).scene().object(u32::try_from(number(&cube)).unwrap()).unwrap().name.clone();
    assert_eq!(named, "Final");
    f.shutdown().await;
}

/// The hashes of the assets a file's content names (`kition-asset:<sha256>`).
fn named_assets(file: &[u8]) -> std::collections::BTreeSet<String> {
    let content = String::from_utf8(kition_scene_kscene::read(file).unwrap().content).unwrap();
    content.split("kition-asset:").skip(1).map(|rest| rest.chars().take(64).collect()).collect()
}

/// A mesh the agent adds to a plain `.kscene` (no `assets/` entries) is in the file the headless
/// `kition-scene` saves: the file is a package, every asset its content names beside it, so the
/// editor opens it with the mesh although the process that made it is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_mesh_the_agent_adds_is_saved_in_the_file() {
    let mut doc = SceneDocument::create(FILE, 320, 180).unwrap();
    doc.execute("edit.delete", json!({ "objects": ["Cube"] })).unwrap();
    let plain = doc.save_file(Some(FILE)).unwrap();
    assert!(kition_scene_kscene::packed_assets(&kition_scene_kscene::read(&plain).unwrap().extra).is_empty(), "the input is no package");
    let f = Fixture::from_bytes(&plain, Default::default());
    let ran =
        f.ok("run", json!({ "steps": [{ "command": "mesh.add", "params": { "shape": "uvSphere", "name": "Ball", "location": [0, 0, 1] } }] })).await;
    assert!(ran.get("error").is_none(), "{ran}");
    let file = std::fs::read(f.file()).unwrap();
    let named = named_assets(&file);
    assert!(!named.is_empty(), "the sphere's mesh is named by an asset reference");
    let packed: std::collections::BTreeSet<String> =
        kition_scene_kscene::packed_assets(&kition_scene_kscene::read(&file).unwrap().extra).into_iter().map(|(hash, _)| hash).collect();
    let missing: Vec<&String> = named.difference(&packed).collect();
    assert!(missing.is_empty(), "every asset the content names is in the file: {missing:?} are not");
    f.shutdown().await;
}
