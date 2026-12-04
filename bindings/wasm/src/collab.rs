//! The members a host uses to share a scene (engine contract 2): open a scene from a replica the
//! host stored, the replica's id, the blob exchange (`blobs`, `blobsSince`, `addBlobs`; meshes and
//! groomed hair are blobs), the attachments (`assets`, `assetBytes`, `wantedAssets`, `addAsset`:
//! images, which the replica names `kition-asset:<sha256>` and the host's asset store keeps), and
//! the object model served over the change exchange (`ReplicaPort`) for
//! `kition-scene`. Follows Kition Board's `bindings/wasm/src/collab.rs`.

use std::collections::BTreeSet;
use std::sync::Arc;

use kition_kit::kdm::{ActorId, Origin, Replica, Schema, Version};
use kition_kit::session::{BlobSource, KitSession, KitSessionDocument};
use kition_kit::{KitCommand, KitDocument};
use kition_scene_kdm::blobs::{SharedBlobs, decode_bundle, encode_bundle};
use kition_scene_kdm::{SceneModel, read, write};
use serde_json::{Value, json};

use crate::SceneDocument;

/// Which blobs arrived with which version, so `blobsSince` answers what a peer at a version lacks.
#[derive(Clone, Debug, Default)]
pub struct BlobLog(Vec<(Version, Vec<String>)>);

impl BlobLog {
    /// Records `hashes` as new at `version`.
    pub fn record(&mut self, version: Version, hashes: Vec<String>) {
        if !hashes.is_empty() {
            self.0.push((version, hashes));
        }
    }

    /// Every hash logged.
    pub fn known(&self) -> BTreeSet<String> {
        self.0.iter().flat_map(|(_, hashes)| hashes.iter().cloned()).collect()
    }

    /// The hashes logged at versions `since` does not include.
    fn after(&self, since: &Version) -> BTreeSet<String> {
        self.0.iter().filter(|(version, _)| !since.includes(version)).flat_map(|(_, hashes)| hashes.iter().cloned()).collect()
    }
}

impl SceneDocument {
    /// The replica's document id (stable across saves; never the file's path).
    pub fn doc_id(&self) -> String {
        self.replica.replica().doc_id().to_string()
    }

    /// Opens a scene with the replica the host stored for it (`snapshot`, its history) and that
    /// replica's blobs (a blob bundle). Empty `bytes` open the replica alone. When both are given
    /// and are the same document, the file (which holds the content and no history) is taken into
    /// the stored replica (`kition_kit::session::take_file`): nothing when both hold the same
    /// state, otherwise the file's state, as one `system` transaction labelled `import` keyed by
    /// object id. A file of another document, or a replica that does not open, leaves the file as
    /// [`KitDocument::open`] opens it.
    pub fn open_with_replica(_name: &str, bytes: &[u8], snapshot: &[u8], blobs: &[u8]) -> Result<Self, String> {
        let store = SharedBlobs::default();
        for (hash, bytes) in decode_bundle(blobs)? {
            store.insert(&hash, &bytes)?;
        }
        if bytes.is_empty() {
            let replica = KitSession::<SceneModel>::open_snapshot(snapshot, Box::new(store.clone()), ActorId::random())
                .map_err(|error| format!("the stored replica does not open: {error}"))?;
            return Ok(Self::attach(replica, store, crate::Editor::default()));
        }
        let (file, opened) = crate::open_file(bytes, &store)?;
        let mut doc = match Replica::load(kition_scene_kdm::schema(), snapshot, ActorId::random()) {
            Ok(mut stored) if stored.doc_id() == opened.replica().doc_id() => {
                kition_kit::session::take_file(&mut stored, opened.replica()).map_err(|error| format!("damaged: {error}"))?;
                let stored = KitSession::<SceneModel>::from_replica(stored, Box::new(store.clone())).map_err(|error| format!("damaged: {error}"))?;
                Self::attach(stored, store, crate::Editor::default())
            }
            _ => Self::attach(opened, store, crate::Editor::default()),
        };
        doc.extra = file.extra;
        Ok(doc)
    }

    /// Every blob the scene references that the store holds, as a blob bundle.
    pub fn blobs_bundle(&self) -> Vec<u8> {
        encode_bundle(&self.blob_pairs(read::blob_hashes(self.replica.replica())))
    }

    /// The blobs a peer at `since` (an encoded version; empty for none) needs to reach this
    /// document's state, as a blob bundle.
    pub fn blobs_since(&self, since: &[u8]) -> Result<Vec<u8>, String> {
        if since.is_empty() {
            return Ok(self.blobs_bundle());
        }
        let since = Version::decode(since).map_err(|error| error.to_string())?;
        let mut hashes = self.blob_log.after(&since);
        // Blobs that came another way (a file, a peer) count as new: a peer that has them ignores them.
        let known = self.blob_log.known();
        hashes.extend(read::blob_hashes(self.replica.replica()).into_iter().filter(|hash| !known.contains(hash)));
        Ok(encode_bundle(&self.blob_pairs(hashes)))
    }

    fn blob_pairs(&self, hashes: BTreeSet<String>) -> Vec<(String, Arc<[u8]>)> {
        hashes.into_iter().filter_map(|hash| self.blobs.get(&hash).map(|bytes| (hash, bytes))).collect()
    }

    /// Takes a peer's blobs (before or after their changes). Answers whether the view changed: a
    /// mesh or an image the scene references that was missing fills in.
    pub fn add_blobs(&mut self, bundle: &[u8]) -> Result<bool, String> {
        let wanted = read::blob_hashes(self.replica.replica());
        let mut added = Vec::new();
        let mut late = false;
        for (hash, bytes) in decode_bundle(bundle)? {
            if self.blobs.insert(&hash, &bytes)? {
                late |= wanted.contains(&hash);
                added.push(hash);
            }
        }
        self.blob_log.record(self.replica.version(), added);
        if late {
            let stored = read::read_scene(self.replica.replica(), &self.blobs, &mut kition_scene_kdm::mesh_blob::MeshCache::default())?;
            self.replica.model_mut().adopt(stored);
            self.follow_remote();
        }
        Ok(late)
    }

    /// Every image the scene names, as `[{ref, mime, name}]` (`ref` is `kition-asset:<sha256>`): the
    /// attachments the editor keeps in the host's asset store.
    pub fn asset_list(&self) -> Value {
        let replica = self.replica.replica();
        let images = replica.list(&kition_scene_kdm::root_id(), "images").unwrap_or_default();
        Value::Array(
            images
                .iter()
                .filter_map(|id| {
                    let get = |field: &str| replica.get(id, field).ok().and_then(|value| value.as_str().map(str::to_owned));
                    Some(json!({ "ref": get("asset")?, "mime": get("mime").unwrap_or_default(), "name": get("name").unwrap_or_default() }))
                })
                .collect(),
        )
    }

    /// An attachment's bytes, when this session holds them (else empty).
    pub fn asset_bytes(&self, reference: &str) -> Vec<u8> {
        asset_hash(reference).and_then(|hash| self.blobs.get(hash)).map(|bytes| bytes.to_vec()).unwrap_or_default()
    }

    /// The references of the images the scene names whose bytes this session lacks.
    pub fn wanted_assets(&self) -> Vec<String> {
        self.replica.model().missing_assets(self.replica.replica(), &self.blobs).iter().map(|hash| write::asset_ref(hash)).collect()
    }

    /// Takes an attachment's bytes from the host's asset store (not an edit: nothing is recorded and
    /// the scene stays saved). Answers whether what the scene shows changed: an image it names came.
    pub fn add_asset(&mut self, reference: &str, bytes: &[u8]) -> Result<bool, String> {
        let hash = asset_hash(reference).ok_or_else(|| format!("invalid-params: {reference} is not an asset reference"))?;
        let new = self.blobs.insert(hash, bytes)?;
        if !new || !read::asset_hashes(self.replica.replica()).contains(hash) {
            return Ok(false);
        }
        let stored = read::read_scene(self.replica.replica(), &self.blobs, &mut kition_scene_kdm::mesh_blob::MeshCache::default())?;
        self.replica.model_mut().adopt(stored);
        let content = self.content;
        self.follow_remote();
        self.content = content;
        Ok(true)
    }

    /// [`KitDocument::reconcile_reread`]: `fresh` is this clean session's file read again after
    /// another program saved it. A `.kscene` file holds the scene's content (rule M16b): nothing
    /// happens when it holds the replica's state; otherwise the file's state is written by object
    /// id as one `system` transaction labelled `import`, outside both undo histories and repaired
    /// like any import, with the file's blobs. Object ids, both undo histories and the editor state
    /// stay. A file of another scene is not reconciled (`false`, nothing changed). Refuses,
    /// changing nothing, when the file no longer has what the editor state names (`deleted
    /// selected object 4`).
    pub(crate) fn reread_file(&mut self, fresh: &Self) -> Result<bool, String> {
        if fresh.replica.replica().doc_id() != self.replica.replica().doc_id() {
            return Ok(false);
        }
        if let Some(reason) = self.unresolved_in(&fresh.replica.model().stored) {
            return Err(reason);
        }
        let theirs_blobs = fresh.blob_pairs(fresh.blobs.hashes().into_iter().collect());
        let before = kition_kit::session::state(self.replica.replica()).map_err(|error| error.to_string())?;
        let after = kition_kit::session::state(fresh.replica.replica()).map_err(|error| error.to_string())?;
        let mut added = Vec::new();
        let travelling = read::blob_hashes(fresh.replica.replica());
        for (hash, bytes) in theirs_blobs {
            // Images are attachments: kept, never sent with the changes.
            if self.blobs.insert(&hash, &bytes)? && travelling.contains(&hash) {
                added.push(hash);
            }
        }
        if before != after {
            let schema = kition_scene_kdm::schema();
            self.replica
                .execute(&Origin::system("import"), |_, tx| kition_kit::session::write_state(tx, &schema, &before, &after))
                .map_err(|error| error.to_string())?;
            self.replica_changed();
        }
        self.blob_log.record(self.replica.version(), added);
        Ok(true)
    }
}

/// The object model (`KitObjectModel 1.0`) headless, over the document's change exchange.
impl kition_kit::session::model::ReplicaPort for SceneDocument {
    fn model_schema(&self) -> Arc<Schema> {
        kition_scene_kdm::schema()
    }

    fn model_export(&mut self, since: &[u8]) -> Result<Vec<u8>, String> {
        kition_kit::session::__export_changes(self, since)
    }

    fn model_import(&mut self, bytes: &[u8]) -> Result<(), String> {
        KitSessionDocument::import_changes(self, bytes).map(|_| ())
    }

    fn model_command(&mut self, command: &str, params: Value, origin: &Origin) -> Result<Value, String> {
        self.execute_as(command, params, origin)
    }

    fn model_commands(&self) -> Vec<KitCommand> {
        self.commands()
    }

    /// A shared scene with no file yet: the replica and its blobs alone, failing rather than
    /// falling back to an empty scene.
    fn model_open_replica(name: &str, snapshot: &[u8], blobs: &[u8]) -> Result<Self, String> {
        Self::open_with_replica(name, &[], snapshot, blobs)
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use kition_kit::wasm_bindgen::prelude::*;

    use crate::__kition_kit_export::WebDocument;
    use crate::SceneDocument;

    fn error(message: String) -> JsError {
        JsError::new(&message)
    }

    #[wasm_bindgen(js_class = "SceneDocument", wasm_bindgen = kition_kit::wasm_bindgen)]
    impl WebDocument {
        /// Every image the scene names, as JSON `[{ref, mime, name}]`.
        pub fn assets(&self) -> String {
            self.0.asset_list().to_string()
        }

        #[wasm_bindgen(js_name = assetBytes)]
        pub fn asset_bytes(&self, reference: &str) -> Vec<u8> {
            self.0.asset_bytes(reference)
        }

        /// The references of the images the scene names and lacks, as JSON.
        #[wasm_bindgen(js_name = wantedAssets)]
        pub fn wanted_assets(&self) -> String {
            serde_json::Value::from(self.0.wanted_assets()).to_string()
        }

        #[wasm_bindgen(js_name = addAsset)]
        pub fn add_asset(&mut self, reference: &str, bytes: &[u8]) -> Result<bool, JsError> {
            self.0.add_asset(reference, bytes).map_err(error)
        }

        #[wasm_bindgen(js_name = sceneLeaseScopes)]
        pub fn scene_lease_scopes(&mut self, command: &str, params: &str, agent: &str) -> Result<String, JsError> {
            let params = serde_json::from_str(params).map_err(|e| error(format!("{e}")))?;
            use kition_kit::KitDocument;
            if agent.is_empty() {
                return self.0.lease_scopes(command, &params).map(|v| v.to_string()).map_err(error);
            }
            let context: serde_json::Value = serde_json::from_str(agent).map_err(|e| error(format!("{e}")))?;
            let person = self.0.snapshot();
            let scopes = (|| {
                if let Some(state) = context["state"].as_str() {
                    self.0.restore_editor_state(&serde_json::from_str(state).map_err(|e| format!("{e}"))?)?;
                }
                if !context["set"].is_null() {
                    self.0.set_context(&serde_json::from_value(context["set"].clone()).map_err(|e| format!("{e}"))?)?;
                }
                self.0.lease_scopes(command, &params)
            })();
            self.0.put_back(&person);
            scopes.map(|v| v.to_string()).map_err(error)
        }

        #[wasm_bindgen(js_name = collaborationPanelIds)]
        pub fn collaboration_panel_ids(&self) -> Result<String, JsError> {
            serde_json::to_string(&self.0.panel_ids()).map_err(|e| error(e.to_string()))
        }

        #[wasm_bindgen(js_name = collaborationPlaces)]
        pub fn collaboration_places(&self, targets: &str) -> Result<String, JsError> {
            let targets = serde_json::from_str(targets).map_err(|e| error(format!("{e}")))?;
            Ok(self.0.collaboration_places(targets).to_string())
        }

        #[wasm_bindgen(js_name = openWithReplica)]
        pub fn open_with_replica(name: &str, bytes: &[u8], snapshot: &[u8], blobs: &[u8]) -> Result<WebDocument, JsError> {
            SceneDocument::open_with_replica(name, bytes, snapshot, blobs).map(WebDocument).map_err(error)
        }

        #[wasm_bindgen(getter, js_name = hasReplica)]
        pub fn has_replica(&self) -> bool {
            true
        }

        #[wasm_bindgen(getter, js_name = docId)]
        pub fn doc_id(&self) -> String {
            self.0.doc_id()
        }

        pub fn blobs(&self) -> Vec<u8> {
            self.0.blobs_bundle()
        }

        #[wasm_bindgen(js_name = blobsSince)]
        pub fn blobs_since(&self, since: &[u8]) -> Result<Vec<u8>, JsError> {
            self.0.blobs_since(since).map_err(error)
        }

        #[wasm_bindgen(js_name = addBlobs)]
        pub fn add_blobs(&mut self, bytes: &[u8]) -> Result<bool, JsError> {
            self.0.add_blobs(bytes).map_err(error)
        }
    }
}

/// The SHA-256 a `kition-asset:` reference names.
fn asset_hash(reference: &str) -> Option<&str> {
    reference.strip_prefix(write::ASSET_PREFIX).filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
}
