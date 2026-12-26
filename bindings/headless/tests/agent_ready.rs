//! The KHP Agent-ready phases (KHP `spec/conformance.md`) through kition-sdk's shared check
//! (`kition_headless::agent_ready`), against the backend `kition-scene` serves, on the fixtures in
//! `conformance/`: what `kit.json` claims with `level: agent-ready`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::Arc;

use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_scene_kit::SceneDocument;

const MANIFEST: &str = include_str!("../../../kit.json");

#[test]
fn passes_the_shared_agent_ready_check() {
    // As the executable: packages that carry their assets, and an agent's reads.
    kition_scene_kit::saves_packages(true);
    kition_scene_kit::agent_reads(true);
    let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let kit = KitInfo::from_manifest(MANIFEST, kition_scene_kit::SANDBOXED, kition_scene_kit::EDITOR_STATE).unwrap();
    let backend = || {
        Headless::<SceneDocument>::with_kdm_state_port(kit.clone())
            .with_file_identity(FileIdentity::Embedded(Arc::new(kition_scene::SceneFiles)))
            .with_document_data()
    };
    if let Err(failures) = kition_headless::agent_ready::check(MANIFEST, repo, backend) {
        panic!("{failures:#?}");
    }
}
