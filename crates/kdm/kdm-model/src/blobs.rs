//! A scene's blobs (meshes and images; `docs/architecture.md` section 7.1): a store the session and the
//! document share, and the blob bundle hosts exchange (`blobs`, `addBlobs`, `blobsSince`).
//!
//! Ported from Kition Board's `crates/kdm/kdm-model/src/blobs.rs`.
//!
//! The bundle is kition-sdk's blob encoding (`KdmStatePort::model_open_kdm_state`):
//! `(64-char hex SHA-256, u64 LE length, bytes) * N`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use kition_kit::kdm::asset::{AssetRef, is_asset_hash};
use kition_kit::session::{BlobSink, BlobSource, sha256_hex};
use kition_scene_model::parallel;

use crate::write::NewBlob;

/// The asset bytes some session of this process holds, by hash, as long as one does: a scene file
/// opened again in the same process (a reopened `.kscene`, a KDM state opened beside its file) finds
/// them here, as it would in the host's store, before the editor hands them over.
fn held() -> &'static Mutex<HashMap<String, Weak<[u8]>>> {
    static HELD: OnceLock<Mutex<HashMap<String, Weak<[u8]>>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// The process's copy of the asset `hash` (`bytes`): the one some session holds, else `bytes`, then
/// held. One lock for both, so two sessions that take the same bytes at once share one copy and
/// either keeps it findable while it holds it.
fn share(hash: &str, bytes: &[u8]) -> Arc<[u8]> {
    if let Some(known) = recall(hash) {
        return known;
    }
    let mut kept = [(hash, Arc::from(bytes))];
    share_all(&mut kept);
    let [(_, bytes)] = kept;
    bytes
}

/// [`share`] for many assets at once: each one's bytes become the copy some session holds.
fn share_all(assets: &mut [(&str, Arc<[u8]>)]) {
    let Ok(mut held) = held().lock() else { return };
    held.retain(|_, known| known.strong_count() > 0);
    for (hash, bytes) in assets {
        match held.get(*hash).and_then(Weak::upgrade) {
            Some(known) => *bytes = known,
            None => {
                held.insert((*hash).to_owned(), Arc::downgrade(bytes));
            }
        }
    }
}

/// The bytes of the asset `hash`, when some session of this process still holds them.
pub fn recall(hash: &str) -> Option<Arc<[u8]>> {
    held().lock().ok()?.get(hash)?.upgrade()
}

/// Blob bytes by their SHA-256 (lower-case hex), shared by clones: the session holds one clone as
/// its store and the document another, to enumerate what the store holds.
#[derive(Clone, Debug, Default)]
pub struct SharedBlobs(Arc<Mutex<BTreeMap<String, Arc<[u8]>>>>);

impl SharedBlobs {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Arc<[u8]>>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Isolated writes for a speculative request, sharing the immutable byte arrays.
    pub fn fork(&self) -> Self {
        Self(Arc::new(Mutex::new(self.lock().clone())))
    }

    /// Adds bytes under `hash`; answers whether they were new. Bytes that do not hash to `hash`
    /// are refused.
    pub fn insert(&self, hash: &str, bytes: &[u8]) -> Result<bool, String> {
        if sha256_hex(bytes) != hash {
            return Err(format!("damaged: blob {hash} does not hash to its name"));
        }
        let mut store = self.lock();
        if store.contains_key(hash) {
            return Ok(false);
        }
        store.insert(hash.to_owned(), share(hash, bytes));
        Ok(true)
    }

    /// Adds many blobs at once, each checked as [`Self::insert`] checks it; those that do not hash
    /// to their name are left out. Answers how many the store now holds of them.
    pub fn insert_all(&self, blobs: &[(&str, &[u8])]) -> usize {
        let checked = parallel::map(blobs, 1, |(hash, bytes)| (sha256_hex(bytes) == *hash).then(|| (*hash, Arc::from(*bytes))));
        let mut taken: Vec<(&str, Arc<[u8]>)> = checked.into_iter().flatten().collect();
        share_all(&mut taken);
        let count = taken.len();
        let mut store = self.lock();
        for (hash, bytes) in taken {
            store.entry(hash.to_owned()).or_insert(bytes);
        }
        count
    }

    /// Adds the assets a write needs beside it; an error when one does not hash to its name.
    pub fn insert_written(&self, assets: &[NewBlob]) -> Result<(), String> {
        let blobs: Vec<(&str, &[u8])> = assets.iter().map(|asset| (asset.hash.as_str(), asset.bytes.as_slice())).collect();
        if self.insert_all(&blobs) < blobs.len() {
            return Err("damaged: an asset does not hash to its name".into());
        }
        Ok(())
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.lock().contains_key(hash)
    }

    /// Every hash the store holds, sorted.
    pub fn hashes(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
}

impl BlobSource for SharedBlobs {
    fn get(&self, hash: &str) -> Option<Arc<[u8]>> {
        self.lock().get(hash).cloned()
    }
}

impl BlobSink for SharedBlobs {
    fn put(&mut self, bytes: &[u8], mime: &str) -> AssetRef {
        let hash = sha256_hex(bytes);
        let mut store = self.lock();
        if !store.contains_key(&hash) {
            store.insert(hash.clone(), share(&hash, bytes));
        }
        AssetRef::new(&hash, mime).with_size(bytes.len() as u64)
    }
}

/// The blob bundle of `blobs`.
pub fn encode_bundle(blobs: &[(String, Arc<[u8]>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blobs.iter().map(|(_, bytes)| 72 + bytes.len()).sum());
    for (hash, bytes) in blobs {
        out.extend_from_slice(hash.as_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// The blobs of a bundle; refuses a truncated bundle, a malformed hash, and bytes that do not hash
/// to their name.
pub fn decode_bundle(bundle: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < bundle.len() {
        let hash = bundle.get(at..at + 64).ok_or("damaged: the blob bundle ends inside a hash")?;
        let hash = std::str::from_utf8(hash).map_err(|_| "damaged: a blob hash is not text")?;
        if !is_asset_hash(hash) {
            return Err(format!("damaged: {hash:?} is not a lower-case SHA-256"));
        }
        let length = bundle.get(at + 64..at + 72).ok_or("damaged: the blob bundle ends inside a length")?;
        let mut le = [0u8; 8];
        le.copy_from_slice(length);
        let length = usize::try_from(u64::from_le_bytes(le)).map_err(|_| "damaged: a blob is too large")?;
        let start = at + 72;
        let end = start.checked_add(length).ok_or("damaged: a blob is too large")?;
        let bytes = bundle.get(start..end).ok_or("damaged: the blob bundle ends inside a blob")?;
        if sha256_hex(bytes) != hash {
            return Err(format!("damaged: blob {hash} does not hash to its name"));
        }
        out.push((hash.to_owned(), bytes.to_vec()));
        at = end;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_round_trips_and_refuses_damage() {
        let one: Arc<[u8]> = Arc::from(&b"\x89PNG one"[..]);
        let two: Arc<[u8]> = Arc::from(&b"two"[..]);
        let blobs = vec![(sha256_hex(&one), one.clone()), (sha256_hex(&two), two.clone())];
        let bundle = encode_bundle(&blobs);
        let back = decode_bundle(&bundle).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].1, one.to_vec());
        assert!(decode_bundle(&[]).unwrap().is_empty());
        assert!(decode_bundle(&bundle[..bundle.len() - 1]).is_err(), "truncated");
        let mut wrong = bundle.clone();
        let last = wrong.len() - 1;
        wrong[last] ^= 1;
        assert!(decode_bundle(&wrong).is_err(), "bytes that do not hash to their name");
        let mut huge = sha256_hex(b"x").into_bytes();
        huge.extend_from_slice(&u64::MAX.to_le_bytes());
        assert!(decode_bundle(&huge).is_err(), "a length past the end never panics");
    }

    #[test]
    fn the_store_is_shared_by_clones_and_checks_hashes() {
        let store = SharedBlobs::default();
        let mut sink = store.clone();
        let blob = sink.put(b"bytes", "image/png");
        let hash = blob.hash().unwrap();
        assert!(store.contains(hash));
        assert_eq!(store.get(hash).unwrap().as_ref(), b"bytes");
        assert!(!store.insert(hash, b"bytes").unwrap(), "already there");
        assert!(store.insert(hash, b"other").is_err());
    }

    #[test]
    fn many_blobs_go_in_at_once_and_damaged_ones_are_left_out() {
        let store = SharedBlobs::default();
        let bytes: Vec<Vec<u8>> = (0..200u32).map(|index| index.to_le_bytes().repeat(50)).collect();
        let hashes: Vec<String> = bytes.iter().map(|bytes| sha256_hex(bytes)).collect();
        store.insert(&hashes[3], &bytes[3]).unwrap();
        let mut blobs: Vec<(&str, &[u8])> = hashes.iter().map(String::as_str).zip(bytes.iter().map(Vec::as_slice)).collect();
        blobs[7].1 = b"other";
        assert_eq!(store.insert_all(&blobs), 199);
        assert_eq!(store.len(), 199);
        assert!(!store.contains(&hashes[7]));
        for index in (0..200).filter(|index| *index != 7) {
            assert_eq!(store.get(&hashes[index]).unwrap().as_ref(), bytes[index].as_slice());
        }
    }
}
