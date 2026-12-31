//! Meshes and groomed hair as attachments (owner decision E3, 2026-12-03; the kit asset standard):
//! a geometry's bytes ([`crate::mesh_blob`], [`crate::hair_blob`]) are cut into parts, and each
//! part is an asset the host keeps, named `kition-asset:<sha256>`. The KDM state holds only an asset
//! reference (`KitModel` M30, what a `blob` field holds), so a change carries a reference, never
//! geometry bytes, and every reference names bytes the host keeps:
//!
//! - a geometry of one part: the reference to its bytes, `{ "asset", "mime", "size" }`;
//! - a geometry of several parts: the reference to its **parts list**, an asset of its own
//!   ([`PARTS_MIME`]) whose bytes are the JSON `{ "mime", "size", "parts": [<asset reference>, ...] }`
//!   (the geometry's type and size, and each part's reference in order).
//!
//! The reference's hash also names the decoded mesh in [`crate::mesh_blob::MeshCache`] (the bytes
//! or the parts list, both named by their content). A session that lacks the parts list asks for it
//! first, then for the parts it names.
//!
//! The parts are content-defined (a gear rolling hash over the last 64 bytes, as FastCDC cuts): a
//! cut falls where the bytes say, not at fixed offsets, so an edit moves only the cuts around it.
//! A sculpt stroke rewrites the positions of the vertices it touches in place; the parts around
//! them are new and every other part is the same asset as before.

use std::ops::Range;
use std::sync::Arc;

use kition_kit::kdm::asset::AssetRef;
use kition_kit::session::{BlobSource, sha256_hex};
use kition_scene_model::parallel;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::write::{NewBlob, Written};

/// No part is shorter (but the last), so a small geometry is one part.
pub const MIN_PART: usize = 16 * 1024;
/// No part is longer.
pub const MAX_PART: usize = 256 * 1024;
/// A cut falls after [`MIN_PART`] where the hash's top 16 bits are zero: parts average about
/// `MIN_PART + 64 KiB`.
const CUT_MASK: u64 = 0xffff << 48;
/// The bytes the rolling hash covers (a 64-bit gear hash forgets a byte after 64 shifts).
const WINDOW: usize = 64;

/// The gear hash's word for entry `index`: splitmix64's `index`-th output from a fixed seed.
fn gear_word(index: usize) -> u64 {
    let state = 0x6b69_7469_6f6e_7363u64.wrapping_add((index as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let mut z = state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The gear hash's table: 256 fixed pseudo-random words (splitmix64 from a fixed seed).
static GEAR: std::sync::LazyLock<[u64; 256]> = std::sync::LazyLock::new(|| std::array::from_fn(gear_word));

/// Where `bytes` is cut into parts: consecutive ranges covering it (none for no bytes).
pub fn cuts(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if bytes.len() - start <= MIN_PART {
            out.push(start..bytes.len());
            break;
        }
        let last = (start + MAX_PART).min(bytes.len());
        let mut end = last;
        let mut hash = 0u64;
        for (at, byte) in bytes.iter().enumerate().take(last).skip(start + MIN_PART - WINDOW) {
            // A byte indexes the 256-entry table, so `get` always finds its word.
            hash = (hash << 1).wrapping_add(GEAR.get(usize::from(*byte)).copied().unwrap_or(0));
            if at + 1 >= start + MIN_PART && hash & CUT_MASK == 0 {
                end = at + 1;
                break;
            }
        }
        out.push(start..end);
        start = end;
    }
    out
}

/// The media type of a geometry's parts list.
pub const PARTS_MIME: &str = "application/vnd.kition.scene.parts+json";

/// A parts list's bytes: the geometry's type and size and its parts' references, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PartsList {
    mime: String,
    size: u64,
    parts: Vec<AssetRef>,
}

/// The reference a geometry's register holds for its `bytes` (of type `mime`); the assets it names
/// (the bytes, or the parts and their list) go to `written.assets` for the session's store and the
/// host's asset store.
pub fn write(bytes: &[u8], mime: &str, written: &mut Written) -> Value {
    let ranges = cuts(bytes);
    if ranges.len() <= 1 {
        let hash = sha256_hex(bytes);
        written.assets.push(NewBlob { hash: hash.clone(), bytes: bytes.to_vec() });
        return json!(AssetRef::new(&hash, mime).with_size(bytes.len() as u64));
    }
    let parts = parallel::map(&ranges, 1, |range| {
        let part = bytes.get(range.clone()).unwrap_or_default();
        let reference = AssetRef::of_bytes(part, mime);
        (NewBlob { hash: reference.hash().unwrap_or_default().to_owned(), bytes: part.to_vec() }, reference)
    });
    let (assets, parts): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
    written.assets.extend(assets);
    let list = serde_json::to_vec(&PartsList { mime: mime.to_owned(), size: bytes.len() as u64, parts }).unwrap_or_default();
    let reference = AssetRef::of_bytes(&list, PARTS_MIME);
    written.assets.push(NewBlob { hash: reference.hash().unwrap_or_default().to_owned(), bytes: list });
    json!(reference)
}

/// A geometry as its register and the session's store name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// No geometry (null), or a damaged reference or parts list.
    None,
    /// A parts list the session lacks: its hash.
    List(String),
    /// The geometry's parts.
    Parts(Manifest),
}

/// A geometry's parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The hash the register's reference names (the bytes', or the parts list's): the decoded
    /// geometry's key.
    pub key: String,
    /// The geometry's type.
    pub mime: String,
    pub size: u64,
    /// The SHA-256 of each part, in order (the key itself for a geometry of one part).
    pub parts: Vec<String>,
}

/// What the register `value` names, reading a parts list from `blobs`.
pub fn named(value: &Value, blobs: &dyn BlobSource) -> Named {
    let Ok(reference) = serde_json::from_value::<AssetRef>(value.clone()) else { return Named::None };
    let (Some(hash), Some(size)) = (reference.hash().map(str::to_owned), reference.size) else { return Named::None };
    if reference.mime != PARTS_MIME {
        return Named::Parts(Manifest { parts: vec![hash.clone()], key: hash, mime: reference.mime, size });
    }
    let Some(bytes) = blobs.get(&hash) else { return Named::List(hash) };
    let Ok(list) = serde_json::from_slice::<PartsList>(&bytes) else { return Named::None };
    let Some(parts) = list.parts.iter().map(|part| part.hash().map(str::to_owned)).collect::<Option<Vec<_>>>() else { return Named::None };
    Named::Parts(Manifest { key: hash, mime: list.mime, size: list.size, parts })
}

/// The geometry's parts, when they are known (see [`named`]).
pub fn manifest(value: &Value, blobs: &dyn BlobSource) -> Option<Manifest> {
    match named(value, blobs) {
        Named::Parts(manifest) => Some(manifest),
        _ => None,
    }
}

impl Manifest {
    /// The parts `blobs` lacks.
    pub fn missing(&self, blobs: &dyn BlobSource) -> Vec<String> {
        self.parts.iter().filter(|part| blobs.get(part).is_none()).cloned().collect()
    }

    /// The whole geometry from its parts in `blobs`: `None` while one has not arrived. Each part was
    /// checked against its hash when it was stored; the whole must have the manifest's size.
    pub fn assemble(&self, blobs: &dyn BlobSource) -> Option<Vec<u8>> {
        self.join(&self.held(blobs)?)
    }

    /// The parts' bytes as `blobs` holds them: `None` while one has not arrived.
    pub fn held(&self, blobs: &dyn BlobSource) -> Option<Vec<Arc<[u8]>>> {
        self.parts.iter().map(|part| blobs.get(part)).collect()
    }

    /// The whole geometry from the parts' bytes ([`Self::held`]).
    pub fn join(&self, parts: &[Arc<[u8]>]) -> Option<Vec<u8>> {
        let whole = parts.concat();
        (whole.len() as u64 == self.size).then_some(whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blobs::SharedBlobs;

    fn noise(length: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect()
    }

    #[test]
    fn parts_cover_the_bytes_within_their_bounds() {
        assert!(cuts(&[]).is_empty());
        assert_eq!(cuts(&[7; 100]), vec![0..100]);
        let bytes = noise(3 * 1024 * 1024, 1);
        let ranges = cuts(&bytes);
        assert_eq!(ranges.first().map(|range| range.start), Some(0));
        assert_eq!(ranges.last().map(|range| range.end), Some(bytes.len()));
        assert!(ranges.windows(2).all(|pair| pair[0].end == pair[1].start));
        let (last, rest) = ranges.split_last().unwrap();
        assert!(rest.iter().all(|range| (MIN_PART..=MAX_PART).contains(&range.len())), "{ranges:?}");
        assert!(last.len() <= MAX_PART);
        // Bytes that never cut are cut at the longest part.
        assert!(cuts(&vec![0u8; 600 * 1024]).iter().all(|range| range.len() <= MAX_PART));
    }

    /// A store holding what a write put.
    fn stored(written: &Written) -> SharedBlobs {
        let store = SharedBlobs::default();
        for asset in &written.assets {
            store.insert(&asset.hash, &asset.bytes).unwrap();
        }
        store
    }

    #[test]
    fn an_edit_in_place_makes_only_the_parts_around_it_new() {
        let before = noise(4 * 1024 * 1024, 2);
        let mut after = before.clone();
        for byte in &mut after[2_000_000..2_000_400] {
            *byte ^= 0x5a;
        }
        let (mut old, mut new) = (Written::default(), Written::default());
        let old_value = write(&before, "application/octet-stream", &mut old);
        let value = write(&after, "application/octet-stream", &mut new);
        let known: std::collections::BTreeSet<_> = manifest(&old_value, &stored(&old)).unwrap().parts.into_iter().collect();
        let manifest = manifest(&value, &stored(&new)).unwrap();
        let fresh = manifest.parts.iter().filter(|part| !known.contains(*part)).count();
        assert!(manifest.parts.len() > 20, "{} parts", manifest.parts.len());
        assert!(fresh <= 2, "{fresh} new parts of {}", manifest.parts.len());
        // An insertion moves the cuts only around it.
        let mut longer = before.clone();
        longer.splice(1_000_000..1_000_000, noise(5000, 3));
        let mut inserted = Written::default();
        let value = write(&longer, "application/octet-stream", &mut inserted);
        let fresh = super::manifest(&value, &stored(&inserted)).unwrap().parts.iter().filter(|part| !known.contains(*part)).count();
        assert!(fresh <= 3, "{fresh} new parts after an insertion");
    }

    #[test]
    fn the_whole_comes_back_from_its_parts_and_a_one_part_manifest_names_the_whole() {
        let bytes = noise(1024 * 1024, 4);
        let mut written = Written::default();
        let value = write(&bytes, "application/vnd.kition.scene.mesh", &mut written);
        // The register names the parts list, an asset the write put like the parts: every
        // reference names bytes the host keeps.
        let list = value["asset"].as_str().and_then(kition_kit::kdm::asset::asset_hash_of).unwrap().to_owned();
        assert_eq!(value["mime"], PARTS_MIME);
        assert!(written.assets.iter().any(|asset| asset.hash == list));
        let store = SharedBlobs::default();
        assert_eq!(named(&value, &store), Named::List(list.clone()), "the parts list comes first");
        let list_bytes = &written.assets.iter().find(|asset| asset.hash == list).unwrap().bytes;
        store.insert(&list, list_bytes).unwrap();
        let manifest = manifest(&value, &store).unwrap();
        assert_eq!(manifest.key, list);
        assert_eq!(manifest.mime, "application/vnd.kition.scene.mesh");
        assert_eq!(manifest.missing(&store).len(), manifest.parts.len());
        assert_eq!(manifest.assemble(&store), None, "not before every part arrived");
        for part in &written.assets {
            store.insert(&part.hash, &part.bytes).unwrap();
        }
        assert_eq!(manifest.assemble(&store), Some(bytes));

        let small = noise(1000, 5);
        let mut written = Written::default();
        let value = write(&small, "application/vnd.kition.scene.hair", &mut written);
        assert_eq!(
            value,
            json!({ "asset": kition_kit::kdm::asset::asset_ref(&sha256_hex(&small)), "mime": "application/vnd.kition.scene.hair", "size": 1000 })
        );
        assert!(value.get("hash").is_none(), "the hash is written once, in the reference: {value}");
        let one = super::manifest(&value, &store).unwrap();
        assert_eq!(one.parts, vec![sha256_hex(&small)]);
        assert!(super::manifest(&json!({ "asset": "elsewhere:x", "mime": "m", "size": 1 }), &store).is_none());
        let damaged = AssetRef::of_bytes(b"not a list", PARTS_MIME);
        store.insert(damaged.hash().unwrap(), b"not a list").unwrap();
        assert_eq!(named(&json!(damaged), &store), Named::None, "a damaged parts list names nothing");
    }
}
