//! What the `kition-scene` executable serves beside the engine: where a `.kscene` file keeps the
//! scene's KDM state (`file.identity` and `file.fork`, Kit Process Protocol section 5.6).

use std::sync::Arc;

use kition_kit::kdm::Schema;
use kition_kit_server::{ErrorReason, RpcError};

include!(concat!(env!("OUT_DIR"), "/shipped_fonts.rs"));

/// Gives text objects the faces the editor loads for the characters Inter lacks (Chinese,
/// Japanese, Korean), built into the executable (`build.rs`), so a render, an export and a check
/// here have the letters the editor has; answers how many were added.
pub fn add_shipped_fonts() -> usize {
    SHIPPED.iter().map(|bytes| kition_scene_kit::add_font(*bytes)).sum()
}

/// Where a `.kscene` file keeps the scene's KDM state (`docs/architecture.md` section 7.5): `content.json`,
/// the document's content (its state, no history), naming its meshes and images by asset
/// references (the host keeps their bytes). A fork's file holds the copy's content there and
/// `meta.json`'s docId the copy's; entries the file had beside them stay (a package's `assets/`);
/// nothing else (a `.kscene` holds no editor state; the assets a package carries are written by the
/// save, `kition_scene_kit::saves_packages`).
pub struct SceneFiles;

fn unsupported(error: impl std::fmt::Display) -> RpcError {
    RpcError::kit_detail(ErrorReason::UnsupportedFormat, error.to_string())
}

impl kition_headless::EmbeddedKdmState for SceneFiles {
    fn schema(&self) -> Arc<Schema> {
        kition_scene_kdm::schema()
    }

    /// `content.json`, or `None` for an empty file (one made for the kit before it saved a scene
    /// there). Bytes that are not a `.kscene` file are `unsupported_format`.
    fn kdm_state(&self, file: &[u8]) -> Result<Option<Vec<u8>>, RpcError> {
        kition_scene_kit::file_state::embedded_kdm_state(file).map_err(unsupported)
    }

    /// `file` holding `snapshot`'s content as `content.json` (its state alone, so none of the
    /// source's history stays) and `meta.json`'s docId the snapshot's, as a save writes them; the
    /// engine's `forkFile` writes the same (`kition_scene_kit::file_state`).
    fn replace(&self, file: &[u8], snapshot: &[u8]) -> Result<Vec<u8>, RpcError> {
        kition_scene_kit::file_state::replace_kdm_state(file, snapshot).map_err(unsupported)
    }
}
