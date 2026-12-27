//! The members a host uses to share a scene (engine contract 2): open a scene from a KDM state the
//! host stored, the KDM state's id, the attachments (`assets`, `assetBytes`, `wantedAssets`,
//! `addAsset`, `addAssets`: images and the parts of meshes and groomed hair, which the KDM state names
//! `kition-asset:<sha256>` and the host's asset store keeps), the blob exchange (`blobs` and
//! `blobsSince` answer no bytes, so no change carries any; `addBlobs` takes hash-checked bytes a
//! host hands over, as attachments), and the object model served over the change exchange
//! (`KdmStatePort`) for `kition-scene`. Follows Kition Board's `bindings/wasm/src/collab.rs`.

use std::collections::BTreeSet;
use std::sync::Arc;

use kition_kit::kdm::asset::{asset_hash_of, asset_ref};
use kition_kit::kdm::{ActorId, KdmState, Origin, Schema};
use kition_kit::session::{BlobSource, KitSession, KitSessionDocument};
use kition_kit::{KitCommand, KitDocument};
use kition_scene_kdm::blobs::{SharedBlobs, decode_bundle, encode_bundle};
use kition_scene_kdm::{SceneModel, read};
use serde_json::{Value, json};

use crate::SceneDocument;

impl SceneDocument {
    /// The KDM state's document id (stable across saves; never the file's path).
    pub fn doc_id(&self) -> String {
        self.kdm_state.kdm_state().doc_id().to_string()
    }

    /// Opens a scene with the KDM state the host stored for it (`snapshot`, its history) and that
    /// KDM state's blobs (a blob bundle). Empty `bytes` open the KDM state alone. When both are given
    /// and are the same document, the file (which holds the content and no history) is taken into
    /// the stored KDM state (`kition_kit::session::take_file`): nothing when both hold the same
    /// state, otherwise the file's state, as one `system` transaction labelled `import` keyed by
    /// object id. A file of another document, or a KDM state that does not open, leaves the file as
    /// [`KitDocument::open`] opens it. The file wins in the comments too:
    /// [`Self::open_with_kdm_state_keeping`] keeps the stored ones when the file is unchanged since.
    pub fn open_with_kdm_state(name: &str, bytes: &[u8], snapshot: &[u8], blobs: &[u8]) -> Result<Self, String> {
        Self::open_with_kdm_state_keeping(name, bytes, snapshot, blobs, false)
    }

    /// [`Self::open_with_kdm_state`], with `file_unchanged` (the frame's `fileUnchanged`, the fifth
    /// argument of `openWithKdmState`): the file is as it was when the KDM state was stored, so the
    /// KDM state's comment threads and comments are the document's and stay
    /// (`kition_kit::session::take_file_keeping_comments`). A commenter's live there alone, since
    /// a read-only document's file is never written (Kit UI protocol UI-R7). A file changed since
    /// wins whole, its comments with it.
    pub fn open_with_kdm_state_keeping(_name: &str, bytes: &[u8], snapshot: &[u8], blobs: &[u8], file_unchanged: bool) -> Result<Self, String> {
        let store = SharedBlobs::default();
        for (hash, bytes) in decode_bundle(blobs)? {
            store.insert(&hash, &bytes)?;
        }
        if bytes.is_empty() {
            let kdm_state = KitSession::<SceneModel>::open_snapshot(snapshot, Box::new(store.clone()), ActorId::random())
                .map_err(|error| format!("the stored KDM state does not open: {error}"))?;
            return Ok(Self::attach(kdm_state, store, crate::Editor::default()));
        }
        let (file, opened) = crate::open_file(bytes, &store)?;
        let mut doc = match KdmState::load(kition_scene_kdm::schema(), snapshot, ActorId::random()) {
            Ok(mut stored) if stored.doc_id() == opened.kdm_state().doc_id() => {
                if file_unchanged {
                    kition_kit::session::take_file_keeping_comments(&mut stored, opened.kdm_state())
                } else {
                    kition_kit::session::take_file(&mut stored, opened.kdm_state())
                }
                .map_err(|error| format!("damaged: {error}"))?;
                let stored =
                    KitSession::<SceneModel>::from_kdm_state(stored, Box::new(store.clone())).map_err(|error| format!("damaged: {error}"))?;
                Self::attach(stored, store, crate::Editor::default())
            }
            _ => Self::attach(opened, store, crate::Editor::default()),
        };
        doc.extra = file.extra;
        Ok(doc)
    }

    /// The blob bundle the scene's KDM state travels with: empty. Every byte the scene references is
    /// an attachment the host's asset store shares, so no change and no bundle carries any.
    pub fn blobs_bundle(&self) -> Vec<u8> {
        Vec::new()
    }

    /// What a peer at `since` needs besides the changes: no bytes ([`Self::blobs_bundle`]).
    pub fn blobs_since(&self, _since: &[u8]) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }

    /// The bytes of every attachment the scene references that this session holds, as a bundle:
    /// what a host that keeps no asset store of its own hands another session of the scene (an
    /// agent's draft session, a test's peer) through [`Self::add_blobs`] or `openWithKdmState`.
    pub fn asset_bundle(&self) -> Vec<u8> {
        encode_bundle(&self.asset_pairs(read::asset_hashes(self.kdm_state.kdm_state(), &self.blobs)))
    }

    pub(crate) fn asset_pairs(&self, hashes: BTreeSet<String>) -> Vec<(String, Arc<[u8]>)> {
        hashes.into_iter().filter_map(|hash| self.blobs.get(&hash).map(|bytes| (hash, bytes))).collect()
    }

    /// The scene as a package: its `.kscene` file with the bytes of every attachment it names that
    /// this session holds beside the content (`assets/<sha256>`, kition-scene-kscene's [`pack`]),
    /// for a process with no host to keep the assets (a conformance fixture, a sample, a case
    /// input). Opening it puts them in the session's store, and a scene opened from a package saves
    /// as one ([`KitDocument::save`]).
    ///
    /// [`pack`]: kition_scene_kscene::pack
    pub fn save_package(&self) -> Result<Vec<u8>, String> {
        let mut container = kition_scene_kscene::read(&self.file_bytes()?).map_err(|error| error.to_string())?;
        self.pack(&mut container);
        kition_scene_kscene::write(&container).map_err(|error| error.to_string())
    }

    /// `container` with its packed assets those the scene names now (the bytes this session holds).
    pub(crate) fn pack(&self, container: &mut kition_scene_kscene::Container) {
        container.extra.retain(|(name, _)| !name.starts_with(kition_scene_kscene::PACKED));
        let assets =
            self.asset_pairs(read::asset_hashes(self.kdm_state.kdm_state(), &self.blobs)).into_iter().map(|(hash, bytes)| (hash, bytes.to_vec()));
        kition_scene_kscene::pack(container, assets);
    }

    /// Takes attachments' bytes a host hands over as a bundle (an agent's draft, a checkpoint),
    /// each checked against its hash; not an edit. Answers whether the view changed: something the
    /// scene references that was missing filled in.
    pub fn add_blobs(&mut self, bundle: &[u8]) -> Result<bool, String> {
        let mut fresh = Vec::new();
        for (hash, bytes) in decode_bundle(bundle)? {
            if self.blobs.insert(&hash, &bytes)? {
                fresh.push(hash);
            }
        }
        // Asked for after the bytes went in: a geometry's parts list names its parts.
        let wanted = read::asset_hashes(self.kdm_state.kdm_state(), &self.blobs);
        let late = fresh.iter().any(|hash| wanted.contains(hash));
        if late {
            self.reread_attachments()?;
        }
        Ok(late)
    }

    /// The scene read again after bytes it lacked came; what the person was doing stays.
    fn reread_attachments(&mut self) -> Result<(), String> {
        let read = read::read(self.kdm_state.kdm_state(), &self.blobs, &mut kition_scene_kdm::mesh_blob::MeshCache::default())?;
        self.kdm_state.model_mut().take(read);
        let content = self.content;
        self.follow_remote();
        self.content = content;
        Ok(())
    }

    /// Every attachment the scene names (the parts of each mesh and groomed hair, then the images),
    /// as asset references (`KitModel` M30), `[{asset, mime, name, size?}]` (`asset` is
    /// `kition-asset:<sha256>`): what the editor keeps in the host's asset store.
    pub fn asset_list(&self) -> Value {
        json!(read::assets(self.kdm_state.kdm_state(), &self.blobs))
    }

    /// An attachment's bytes, when this session holds them (else empty).
    pub fn asset_bytes(&self, reference: &str) -> Vec<u8> {
        asset_hash_of(reference).and_then(|hash| self.blobs.get(hash)).map(|bytes| bytes.to_vec()).unwrap_or_default()
    }

    /// The references of the attachments the scene names whose bytes this session lacks.
    pub fn wanted_assets(&self) -> Vec<String> {
        self.kdm_state.model().missing_assets(self.kdm_state.kdm_state(), &self.blobs).iter().map(|hash| asset_ref(hash)).collect()
    }

    /// The names of what the scene shows without its bytes: the objects whose mesh or hair this
    /// session lacks, and the images.
    pub fn missing_names(&self) -> Vec<String> {
        let absent = self.absent();
        let objects = self.scene.objects.iter().filter(|object| absent.object(object.id)).map(|object| object.name.clone());
        let images = self.scene.images.iter().filter(|image| absent.images.contains(&image.hash)).map(|image| image.name.clone());
        objects.chain(images).collect()
    }

    /// Takes an attachment's bytes from the host's asset store (not an edit: nothing is recorded and
    /// the scene stays saved). Answers whether what the scene shows changed: an image it names came.
    pub fn add_asset(&mut self, reference: &str, bytes: &[u8]) -> Result<bool, String> {
        let hash = asset_hash_of(reference).ok_or_else(|| format!("invalid-params: {reference} is not an asset reference"))?;
        let new = self.blobs.insert(hash, bytes)?;
        if !new || !read::asset_hashes(self.kdm_state.kdm_state(), &self.blobs).contains(hash) {
            return Ok(false);
        }
        self.reread_attachments()?;
        Ok(true)
    }

    /// [`KitDocument::reconcile_reread`]: `fresh` is this clean session's file read again after
    /// another program saved it. A `.kscene` file holds the scene's content (rule M16b): nothing
    /// happens when it holds the KDM state's state; otherwise the file's state is written by object
    /// id as one `system` transaction labelled `import`, outside both undo histories and repaired
    /// like any import, with the file's blobs. The entries the kit does not know are the file's now,
    /// for the next save to write back, and a clean session stays clean: it is what the file holds.
    /// Object ids, both undo histories and the editor state stay. A file of another scene is not
    /// reconciled (`false`, nothing changed). Refuses, changing nothing, when the file no longer has
    /// what the editor state names (`deleted selected object 4`).
    pub(crate) fn reread_file(&mut self, fresh: &Self) -> Result<bool, String> {
        if fresh.kdm_state.kdm_state().doc_id() != self.kdm_state.kdm_state().doc_id() {
            return Ok(false);
        }
        if let Some(reason) = self.unresolved_in(&fresh.kdm_state.model().stored) {
            return Err(reason);
        }
        let clean = !self.dirty();
        let theirs_blobs = fresh.asset_pairs(fresh.blobs.hashes().into_iter().collect());
        let before = kition_kit::session::state(self.kdm_state.kdm_state()).map_err(|error| error.to_string())?;
        let after = kition_kit::session::state(fresh.kdm_state.kdm_state()).map_err(|error| error.to_string())?;
        // Attachments: kept, never sent with the changes.
        let mut came = false;
        for (hash, bytes) in theirs_blobs {
            came |= self.blobs.insert(&hash, &bytes)?;
        }
        if before != after {
            let schema = kition_scene_kdm::schema();
            self.kdm_state
                .execute(&Origin::system("import"), |_, tx| kition_kit::session::write_state(tx, &schema, &before, &after))
                .map_err(|error| error.to_string())?;
            self.kdm_state_changed();
        }
        // The file may hold what the scene named and this session lacked.
        if came && !self.absent().is_empty() {
            self.reread_attachments()?;
        }
        self.extra.clone_from(&fresh.extra);
        self.on_file = self.kdm_state.version();
        if clean {
            self.saved = self.content;
        }
        Ok(true)
    }
}

/// The object model (`KitObjectModel 1.0`) headless, over the document's change exchange.
impl kition_kit::session::model::KdmStatePort for SceneDocument {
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

    /// A shared scene with no file yet: the KDM state and its blobs alone, failing rather than
    /// falling back to an empty scene.
    fn model_open_kdm_state(name: &str, snapshot: &[u8], blobs: &[u8]) -> Result<Self, String> {
        Self::open_with_kdm_state(name, &[], snapshot, blobs)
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
        /// Every attachment the scene names, as JSON asset references `[{asset, mime, name, size?}]`.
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

        /// The names of the objects and images shown without their bytes, as JSON.
        #[wasm_bindgen(js_name = missingNames)]
        pub fn missing_names(&self) -> String {
            serde_json::Value::from(self.0.missing_names()).to_string()
        }

        /// The page's host keeps no assets: every save is a package from now on ([`crate::saves_packages`]).
        #[wasm_bindgen(js_name = savesPackages)]
        pub fn saves_packages(&self) {
            crate::saves_packages(true);
        }

        /// Whether a save carries the bytes of the attachments it names ([`SceneDocument::carries_assets`]).
        #[wasm_bindgen(js_name = carriesAssets)]
        pub fn carries_assets(&self) -> bool {
            self.0.carries_assets()
        }

        #[wasm_bindgen(js_name = addAsset)]
        pub fn add_asset(&mut self, reference: &str, bytes: &[u8]) -> Result<bool, JsError> {
            self.0.add_asset(reference, bytes).map_err(error)
        }

        /// Takes many attachments' bytes at once (a bundle of hash-checked bytes), reading the scene
        /// again once; not an edit, so a viewer takes them too.
        #[wasm_bindgen(js_name = addAssets)]
        pub fn add_assets(&mut self, bundle: &[u8]) -> Result<bool, JsError> {
            self.0.add_blobs(bundle).map_err(error)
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

        /// `fileUnchanged`: the file is as it was when the KDM state was stored, so the KDM state's
        /// comments (a commenter's among them) stay.
        #[wasm_bindgen(js_name = openWithKdmState)]
        pub fn open_with_kdm_state(
            name: &str,
            bytes: &[u8],
            snapshot: &[u8],
            blobs: &[u8],
            file_unchanged: Option<bool>,
        ) -> Result<WebDocument, JsError> {
            SceneDocument::open_with_kdm_state_keeping(name, bytes, snapshot, blobs, file_unchanged == Some(true)).map(WebDocument).map_err(error)
        }

        #[wasm_bindgen(getter, js_name = hasKdmState)]
        pub fn has_kdm_state(&self) -> bool {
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
