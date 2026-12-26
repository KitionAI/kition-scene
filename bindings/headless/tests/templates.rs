//! The template conformance check (`kition_headless::template_ready`, `KitTemplates 1.0` section
//! 12) on Kition Scene: its sample templates, instantiated through `template.instantiate` as a
//! host calls it, give documents that follow the rules. A `.kscene` embeds its KDM state, so a new
//! scene holds a copy under a new id (TI1); its comments are left out unless the caller keeps them
//! (TI5); a plain `.kscene` whose meshes are attachments comes back as a package holding them (TI3).
//! The engine's own `forkFile` and `instantiateFormat`, the page's steps, are checked on every
//! sample (`check_with_page`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_headless::template_ready::{self, Object, Page, Template, TemplateProbe};
use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_kit::KitDocument;
use kition_kit::kdm::asset::asset_hash_of;
use kition_kit::template::{InstantiateFormatParams, TemplateComments};
use kition_scene::SceneFiles;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const MANIFEST: &str = include_str!("../../../kit.json");

/// The comments a `.kscene` holds: its KDM state's `Comment` objects.
struct Probe;

impl TemplateProbe for Probe {
    fn comments(&self, file: &[u8], _format: &str) -> Result<usize, String> {
        template_ready::kdm_comments(&SceneFiles, file)
    }
}

/// A `.kscene` with one comment on the scene and no mesh (the new scene's cube deleted), so it
/// names no attachment: the sample that holds a KDM state without attachments.
fn commented() -> Vec<u8> {
    let mut doc = SceneDocument::create("commented.kscene", 320, 180).unwrap();
    doc.execute("edit.delete", json!({ "objects": ["Cube"] })).unwrap();
    doc.execute("comment.add", json!({ "anchor": { "page": "scene" }, "body": "Warmer light overall" })).unwrap();
    doc.save_file(None).unwrap()
}

/// A plain `.kscene` whose meshes are attachments (`kition-asset:<hash>`), with their objects.
fn with_attachments() -> (Vec<u8>, Vec<(String, Object)>) {
    let mut doc = SceneDocument::create("meshes.kscene", 320, 180).unwrap();
    doc.execute("object.addUvSphere", json!({ "name": "Ball", "location": [3, 0, 0] })).unwrap();
    let bytes = doc.save_file(None).unwrap();
    let assets = doc.asset_list();
    let objects: Vec<_> = assets
        .as_array()
        .unwrap()
        .iter()
        .map(|asset| {
            let reference = asset["asset"].as_str().unwrap();
            let mime = asset["mime"].as_str().unwrap_or("application/octet-stream").to_owned();
            (asset_hash_of(reference).unwrap().to_owned(), Object { bytes: doc.asset_bytes(reference), mime })
        })
        .collect();
    assert!(!objects.is_empty(), "the control: the scene names attachments: {assets}");
    (bytes, objects)
}

#[test]
fn scene_instantiates_templates_by_the_rules() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    assert!(manifest["headless"]["features"].as_array().unwrap().iter().any(|feature| feature == "template.instantiate"));
    let (meshes, objects) = with_attachments();
    let templates = [Template::new("commented.kscene", commented()).comments(1), Template::new("meshes.kscene", meshes).objects(objects)];
    let kit = || {
        let info = KitInfo::from_manifest(MANIFEST, kition_scene_kit::SANDBOXED, kition_scene_kit::EDITOR_STATE).unwrap();
        Headless::<SceneDocument>::with_kdm_state_port(info).with_file_identity(FileIdentity::Embedded(Arc::new(SceneFiles)))
    };
    if let Err(failures) = template_ready::check_with_page(MANIFEST, &templates, &Probe, Page::of::<SceneDocument>(), kit) {
        panic!("{}", failures.join("\n"));
    }
}

/// The engine's own fork (the page's `forkFile`) gives a `.kscene` a new id; its format function
/// leaves the comments out by default and keeps them when asked.
#[test]
fn the_engine_forks_and_drops_comments_as_headless_does() {
    let file = commented();
    let forked = SceneDocument::fork_file(&file, "kscene").unwrap();
    let id = |bytes: &[u8]| kition_scene_kscene::read(bytes).unwrap().meta.doc_id;
    assert_ne!(id(&forked), id(&file));
    let params = InstantiateFormatParams::default();
    let made = SceneDocument::instantiate_format(&forked, "kscene", &params).unwrap();
    assert_eq!(made.format, "kscene");
    assert_eq!(template_ready::kdm_comments(&SceneFiles, &made.bytes).unwrap(), 0);
    assert_eq!(id(&made.bytes), id(&forked), "dropping comments keeps the forked id");
    assert!(SceneDocument::open("made.kscene", &made.bytes).is_ok());
    let kept = InstantiateFormatParams { comments: TemplateComments::Keep, ..params };
    assert_eq!(SceneDocument::instantiate_format(&forked, "kscene", &kept).unwrap().bytes, forked);
}
