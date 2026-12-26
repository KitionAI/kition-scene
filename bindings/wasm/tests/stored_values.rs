//! Every committed `.kscene` (`conformance/`, `cases/` and `web/public/sample/`) holds what the
//! schema describes (`KitModel` M31): opened, its KDM state passes `kition_kdm::testing::conformance`
//! with nothing undescribed, every type resolved and no violation. The scene using every stored
//! feature is checked in `crates/kdm/kdm-model/tests/stored_values.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::{Path, PathBuf};

use kition_kit::KitDocument;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;

/// The committed `.kscene` files, sorted.
fn committed() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    let mut stack: Vec<PathBuf> = ["conformance", "cases", "web/public/sample"].iter().map(|dir| root.join(dir)).collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|extension| extension == "kscene") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn every_committed_scene_conforms_to_the_schema() {
    let files = committed();
    assert!(files.len() >= 18, "the committed scenes: {files:?}");
    for file in files {
        let name = file.display().to_string();
        let doc = SceneDocument::open(&name, &std::fs::read(&file).unwrap()).unwrap_or_else(|error| panic!("{name}: {error}"));
        let report = kition_kit::kdm::testing::conformance(KitSessionDocument::session(&doc).kdm_state()).unwrap();
        assert!(report.is_clean(), "{name}:\n{report}");
    }
}
