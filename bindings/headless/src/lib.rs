//! What the `kition-scene` executable serves beside the engine: where a `.kscene` file keeps the
//! scene's KDM state (`file.identity` and `file.fork`, Kit Process Protocol section 5.6).

use std::sync::Arc;

use kition_kit::kdm::{ActorId, KdmState, Schema};
use kition_kit_server::{ErrorReason, RpcError};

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
        if file.is_empty() {
            return Ok(None);
        }
        Ok(Some(kition_scene_kscene::read(file).map_err(unsupported)?.content))
    }

    /// `file` holding `snapshot`'s content as `content.json` (its state alone, so none of the
    /// source's history stays) and `meta.json`'s docId the snapshot's, as a save writes them.
    fn replace(&self, file: &[u8], snapshot: &[u8]) -> Result<Vec<u8>, RpcError> {
        let mut parts = kition_scene_kscene::read(file).map_err(unsupported)?;
        let kdm_state = KdmState::load(kition_scene_kdm::schema(), snapshot, ActorId::random()).map_err(unsupported)?;
        parts.meta.doc_id = kdm_state.doc_id().to_string();
        parts.meta.schema_version = kdm_state.schema().schema_version;
        parts.content = kdm_state.content_snapshot().map_err(unsupported)?;
        kition_scene_kscene::write(&parts).map_err(unsupported)
    }
}
