//! The Scene kit's scene as a KDM state (engine contract 2; `docs/architecture.md` section 7).
//!
//! [`SceneModel`] implements [`KitModel`]: its view is the scene as the KDM state stores it
//! ([`read::read_scene`]). The engine's commands keep running on a [`Scene`]; the bridge
//! ([`write::write_changes`]) writes what a command changed as one transaction, after
//! [`write::stored_form`] puts back the stored values of animated properties (the view shows
//! them at the local frame, which is never replicated). [`repair::repair`] is the deterministic
//! post-merge repair. Meshes, groomed hair ([`mesh_blob`], [`hair_blob`], in parts: [`geometry`])
//! and images are attachments the session's store ([`blobs`]) and the host's asset store keep.
#![forbid(unsafe_code)]

pub mod blobs;
pub mod geometry;
pub mod hair_blob;
pub mod held;
pub mod ids;
pub mod images;
pub mod mesh_blob;
pub mod nodes;
pub mod read;
pub mod repair;
pub mod write;

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use kition_kit::kdm::{ActorId, KdmError, KdmState, ObjectId, Schema, Tx};
use kition_kit::session::{BlobSink, BlobSource, Damage, KitError, KitModel};
use kition_scene_model::Scene;

pub use kition_kit;

/// The schema (`model/schema.json`).
pub const SCHEMA: &str = include_str!("../model/schema.json");

/// The root object's id.
pub const ROOT: &str = "scene";

/// The root `Scene` object's id: one per KDM state, so every reader finds it without an index.
pub fn root_id() -> ObjectId {
    ObjectId::from_string(ROOT)
}

/// The parsed schema, read once.
pub fn schema() -> Arc<Schema> {
    static PARSED: OnceLock<Arc<Schema>> = OnceLock::new();
    PARSED
        .get_or_init(|| {
            #[allow(clippy::expect_used)]
            Arc::new(Schema::parse(SCHEMA).expect("model/schema.json is a fixed, tested file"))
        })
        .clone()
}

pub(crate) type KdmResult<T> = std::result::Result<T, KdmError>;

pub(crate) fn kdm_err(error: impl std::fmt::Display) -> KdmError {
    KdmError::Engine(error.to_string())
}

pub(crate) fn kit_err(error: impl std::fmt::Display) -> KitError {
    KitError::new(error.to_string())
}

/// The engine's view of a KDM state: the scene as stored (animated properties at their stored
/// values, the timeline at frame 1), what of it has no bytes here, and the meshes decoded so far by
/// blob hash.
#[derive(Debug, Clone, Default)]
pub struct SceneModel {
    pub stored: Scene,
    absent: read::Absent,
    meshes: mesh_blob::MeshCache,
}

impl SceneModel {
    /// A view of `stored`, as the bridge leaves it after writing it. What had no bytes still has
    /// none, as long as the scene names it.
    pub fn adopt(&mut self, stored: Scene) {
        self.absent.retain(&stored);
        self.stored = stored;
    }

    /// Takes the scene `read` read and what of it has no bytes.
    pub fn take(&mut self, (stored, absent): (Scene, read::Absent)) {
        self.stored = stored;
        self.absent = absent;
    }

    /// What the scene names and the session has no bytes for.
    pub fn absent(&self) -> &read::Absent {
        &self.absent
    }

    /// Reads the KDM state again (after an undo, a redo, or a peer's changes).
    pub fn reload(&mut self, kdm_state: &KdmState, blobs: &dyn BlobSource) -> kition_kit::session::Result<()> {
        let read = read::read(kdm_state, blobs, &mut self.meshes).map_err(kit_err)?;
        self.take(read);
        Ok(())
    }

    /// The attachments the scene names whose bytes the session lacks (the host's asset store has them).
    pub fn missing_assets(&self, kdm_state: &KdmState, blobs: &dyn BlobSource) -> Vec<String> {
        read::asset_hashes(kdm_state, blobs).into_iter().filter(|hash| blobs.get(hash).is_none()).collect()
    }
}

impl KitModel for SceneModel {
    fn schema() -> Arc<Schema> {
        schema()
    }

    fn load(kdm_state: &KdmState, blobs: &dyn BlobSource) -> kition_kit::session::Result<Self> {
        let mut model = Self::default();
        model.reload(kdm_state, blobs)?;
        Ok(model)
    }

    /// The whole scene is read again: a scene's records are few, and decoded meshes are cached
    /// by their blob's hash.
    fn apply(&mut self, kdm_state: &KdmState, _changed: &BTreeSet<ObjectId>, blobs: &dyn BlobSource) -> kition_kit::session::Result<Damage> {
        self.reload(kdm_state, blobs)?;
        Ok(Damage::Full)
    }

    fn validate(tx: &mut Tx<'_>, _changed: &BTreeSet<ObjectId>) -> kition_kit::session::Result<bool> {
        Ok(repair::repair(tx)?)
    }

    /// A `.kscene` file is the KDM state itself; the document opens it with its own reader, and
    /// this one opens only a KDM state snapshot handed over as a file.
    fn import(_name: &str, bytes: &[u8], _blobs: &mut dyn BlobSink, actor: ActorId) -> kition_kit::session::Result<KdmState> {
        Ok(KdmState::load(schema(), bytes, actor)?)
    }

    /// The scene's content (`content.json`, the state and no history: rule M16b), as a `.kscene`
    /// file's content entry holds it.
    fn export(&self, kdm_state: &KdmState, _name: &str, _blobs: &dyn BlobSource) -> kition_kit::session::Result<Vec<u8>> {
        Ok(kdm_state.content_snapshot()?)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_schema_parses() {
        assert!(kition_kit::kdm::Schema::parse(super::SCHEMA).is_ok());
        assert_eq!(super::schema().kit, "kit.scene");
    }
}
