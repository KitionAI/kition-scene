//! Where a `.kscene` file keeps the scene's KDM state (`docs/architecture.md` section 7.5), as the
//! headless executable's `file.identity` and `file.fork` (`kition_scene::SceneFiles`) and the
//! engine's static `forkFile` and `instantiateFormat` (`KitTemplates 1.0` TI1, TI5) read and write
//! it: `content.json`, the document's content (its state, no history), with `meta.json` naming the
//! document. Pure functions of the bytes.

use kition_kit::kdm::comment::{COMMENT_THREAD_TYPE, COMMENT_TYPE};
use kition_kit::kdm::{ActorId, KdmState, Origin};

/// `content.json`, or `None` for an empty file (one made for the kit before it saved a scene
/// there). Bytes that are not a `.kscene` file are refused.
pub fn embedded_kdm_state(file: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if file.is_empty() {
        return Ok(None);
    }
    Ok(Some(kition_scene_kscene::read(file).map_err(|error| error.to_string())?.content))
}

/// `file` holding `snapshot`'s content as `content.json` (its state alone, so none of the
/// source's history stays) and `meta.json`'s docId the snapshot's, as a save writes them; every
/// other entry (a package's `assets/`) as it was.
pub fn replace_kdm_state(file: &[u8], snapshot: &[u8]) -> Result<Vec<u8>, String> {
    let kdm_state = KdmState::load(kition_scene_kdm::schema(), snapshot, ActorId::random()).map_err(|error| error.to_string())?;
    with_kdm_state(file, &kdm_state)
}

fn with_kdm_state(file: &[u8], kdm_state: &KdmState) -> Result<Vec<u8>, String> {
    let mut parts = kition_scene_kscene::read(file).map_err(|error| error.to_string())?;
    parts.meta.doc_id = kdm_state.doc_id().to_string();
    parts.meta.schema_version = kdm_state.schema().schema_version;
    parts.content = kdm_state.content_snapshot().map_err(|error| error.to_string())?;
    kition_scene_kscene::write(&parts).map_err(|error| error.to_string())
}

/// `file` without the comment threads and comments its KDM state holds (TI5, a scene made from a
/// template with `comments: "drop"`), everything else as it was; unchanged when it holds none.
pub fn without_comments(file: &[u8]) -> Result<Vec<u8>, String> {
    let Some(content) = embedded_kdm_state(file)? else { return Ok(file.to_vec()) };
    let mut kdm_state = KdmState::load(kition_scene_kdm::schema(), &content, ActorId::random()).map_err(|error| error.to_string())?;
    let comments = kdm_state.objects_of_type(COMMENT_TYPE);
    let threads = kdm_state.objects_of_type(COMMENT_THREAD_TYPE);
    if comments.is_empty() && threads.is_empty() {
        return Ok(file.to_vec());
    }
    kdm_state
        .transact(&Origin::system("template"), |tx| {
            for id in comments.iter().chain(&threads) {
                if tx.exists(id) {
                    tx.delete(id)?;
                }
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    with_kdm_state(file, &kdm_state)
}
