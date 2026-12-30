//! `kition-scene`: the Scene kit for Kition's agent. The same document the in-page editor runs
//! (`kition-scene-kit`), served headless over the Kit Protocol by `kition-headless`, as the kit's
//! `kit.json` declares it, with the object model (`model.describe`, `model.batch`) and the KDM state
//! methods over the document's change exchange (engine contract 2), and the identity a file
//! carries (`file.identity`, `file.fork`: a `.kscene` embeds its KDM state,
//! `kition_scene::SceneFiles`). Every file it saves is a package, the bytes of its meshes, hair and
//! images beside the content.

use std::sync::Arc;

use kition_headless::{FileIdentity, Headless, KitInfo};

/// `inspect()` keys about the editing session rather than the file.
const VOLATILE: &[&str] = kition_scene_kit::EDITOR_STATE;

fn main() -> std::process::ExitCode {
    // The faces for the characters Inter lacks are files the kit brings, asked of the host once a
    // scene's text needs one: the editor has the same.
    kition_scene_kit::fonts_from_package();
    let kit = KitInfo::from_manifest(include_str!("../../../kit.json"), kition_scene_kit::SANDBOXED, VOLATILE)
        .and_then(|kit| kit.with_resources(include_str!("../../../resources.lock.json")));
    let kit = match kit {
        Ok(kit) => kit,
        Err(error) => {
            eprintln!("kit: {error}");
            return std::process::ExitCode::from(2);
        }
    };
    // No host keeps this process's assets: its files carry them (`assets/<sha256>`), so a mesh
    // made here opens in the editor too.
    kition_scene_kit::saves_packages(true);
    // Every call here is Kition's agent's: `inspect` answers the agent's reads (typed ids, one
    // form per value).
    kition_scene_kit::agent_reads(true);
    // Fast renders and movies are drawn by the machine's GPU where it draws them as the engine does.
    kition_scene_kit::draws_with_gpu(true);
    // `kition mcp` and `kition serve` keep the comments part (a mirror of the scene's) in `.kition/data/<fileId>/`:
    // it is brought into the document opened from the file and written with each save.
    let backend = Headless::<kition_scene_kit::SceneDocument>::with_kdm_state_port(kit.clone())
        .with_file_identity(FileIdentity::Embedded(Arc::new(kition_scene::SceneFiles)))
        .with_document_data();
    kition_headless::serve_backend(&kit, backend)
}
