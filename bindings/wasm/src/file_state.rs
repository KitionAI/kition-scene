//! Where a `.kscene` file keeps the scene's KDM state (`docs/architecture.md` section 7.5), as the
//! headless executable's `file.identity` and `file.fork` (`kition_scene::SceneFiles`) and the
//! engine's static `forkFile` and `instantiateFormat` (`KitTemplates 1.0` TI1, TI5) read and write
//! it: `content.json`, the document's content (its state, no history), with `meta.json` naming the
//! document. Pure functions of the bytes.

use kition_kit::kdm::{ActorId, KdmError, KdmState};

/// `content.json`, or `None` for an empty file (one made for the kit before it saved a scene
/// there). Bytes that are not a `.kscene` file are refused, and so is one whose content does not
/// read as a file's: a host's snapshot in its place is damage, as when the file is opened.
pub fn embedded_kdm_state(file: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if file.is_empty() {
        return Ok(None);
    }
    let content = kition_scene_kscene::read(file).map_err(|error| error.to_string())?.content;
    load_content(&content)?;
    Ok(Some(content))
}

/// The KDM state a `.kscene` file's `content.json` holds, on a new line of changes. A file holds
/// content, never a host's snapshot (kition-sdk data model 7.4, C10).
pub(crate) fn load_content(content: &[u8]) -> Result<KdmState, String> {
    KdmState::load_content(kition_scene_kdm::schema(), content, ActorId::random()).map_err(|error| match error {
        KdmError::NewerSchema { .. } => format!("too-new: {error}"),
        other => format!("damaged: {other}"),
    })
}

/// `file` holding `snapshot`'s content as `content.json` (its state alone, so none of the
/// source's history stays) and `meta.json`'s docId the snapshot's, as a save writes them; every
/// other entry (a package's `assets/`) as it was.
pub fn replace_kdm_state(file: &[u8], snapshot: &[u8]) -> Result<Vec<u8>, String> {
    let kdm_state = KdmState::load(kition_scene_kdm::schema(), snapshot, ActorId::random()).map_err(|error| error.to_string())?;
    let mut parts = kition_scene_kscene::read(file).map_err(|error| error.to_string())?;
    parts.meta.doc_id = kdm_state.doc_id().to_string();
    parts.meta.schema_version = kdm_state.schema().schema_version;
    parts.content = kdm_state.content_snapshot().map_err(|error| error.to_string())?;
    kition_scene_kscene::write(&parts).map_err(|error| error.to_string())
}
