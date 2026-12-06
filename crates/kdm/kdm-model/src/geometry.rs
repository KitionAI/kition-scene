//! Meshes and groomed hair as attachments (owner decision E3, 2026-12-03; the kit asset standard):
//! a geometry's bytes ([`crate::mesh_blob`], [`crate::hair_blob`]) are cut into parts, and each
//! part is an asset the host keeps, named `kition-asset:<sha256>`. The replica holds only the
//! geometry's manifest, so a change carries references, never geometry bytes. The manifest is the
//! whole geometry's asset reference (`KitModel` M30, what a `blob` field holds) with the kit's own
//! `chunks` beside it, the parts' references in order:
//!
//! ```json
//! { "asset": "kition-asset:<sha256 of the whole>", "mime": "...", "size": 123456,
//!   "chunks": ["kition-asset:<sha256>", ...] }
//! ```
//!
//! A geometry of one part has no `chunks`: its one part is the whole, the asset `asset` names. The
//! whole's hash also names the decoded mesh in [`crate::mesh_blob::MeshCache`].
//!
//! The parts are content-defined (a gear rolling hash over the last 64 bytes, as FastCDC cuts): a
//! cut falls where the bytes say, not at fixed offsets, so an edit moves only the cuts around it.
//! A sculpt stroke rewrites the positions of the vertices it touches in place; the parts around
//! them are new and every other part is the same asset as before.

use std::ops::Range;

use kition_kit::kdm::asset::{AssetRef, asset_hash_of, asset_ref};
use kition_kit::session::{BlobSource, sha256_hex};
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

/// The manifest of a geometry's `bytes` (of type `mime`) for the replica; its parts go to
/// `written.assets` for the session's store and the host's asset store.
pub fn write(bytes: &[u8], mime: &str, written: &mut Written) -> Value {
    let hash = sha256_hex(bytes);
    let ranges = cuts(bytes);
    let whole = json!({ "asset": asset_ref(&hash), "mime": mime, "size": bytes.len() });
    if ranges.len() <= 1 {
        written.assets.push(NewBlob { hash, bytes: bytes.to_vec() });
        return whole;
    }
    let mut chunks = Vec::with_capacity(ranges.len());
    for range in ranges {
        let part = bytes.get(range).unwrap_or_default();
        let part_hash = sha256_hex(part);
        chunks.push(Value::String(asset_ref(&part_hash)));
        written.assets.push(NewBlob { hash: part_hash, bytes: part.to_vec() });
    }
    let mut manifest = whole;
    if let Some(members) = manifest.as_object_mut() {
        members.insert("chunks".into(), Value::Array(chunks));
    }
    manifest
}

/// A geometry's manifest as the replica holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The SHA-256 of the whole geometry.
    pub hash: String,
    pub mime: String,
    pub size: u64,
    /// The SHA-256 of each part, in order (the whole's own for a geometry of one part).
    pub parts: Vec<String>,
}

/// The manifest `value` holds, or `None` for no geometry (null) or a damaged one (no size, or a
/// reference or part that is not `kition-asset:<sha256>`).
pub fn manifest(value: &Value) -> Option<Manifest> {
    let reference: AssetRef = serde_json::from_value(value.clone()).ok()?;
    let hash = reference.hash()?.to_owned();
    let size = reference.size?;
    let parts = match value.get("chunks") {
        None => vec![hash.clone()],
        Some(Value::Array(chunks)) => {
            chunks.iter().map(|chunk| chunk.as_str().and_then(asset_hash_of).map(str::to_owned)).collect::<Option<Vec<_>>>()?
        }
        Some(_) => return None,
    };
    Some(Manifest { hash, mime: reference.mime, size, parts })
}

impl Manifest {
    /// The parts `blobs` lacks.
    pub fn missing(&self, blobs: &dyn BlobSource) -> Vec<String> {
        self.parts.iter().filter(|part| blobs.get(part).is_none()).cloned().collect()
    }

    /// The whole geometry from its parts in `blobs`: `None` while one has not arrived. Each part was
    /// checked against its hash when it was stored; the whole must have the manifest's size.
    pub fn assemble(&self, blobs: &dyn BlobSource) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(usize::try_from(self.size).unwrap_or(0));
        for part in &self.parts {
            out.extend_from_slice(&blobs.get(part)?);
        }
        (out.len() as u64 == self.size).then_some(out)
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

    #[test]
    fn an_edit_in_place_makes_only_the_parts_around_it_new() {
        let before = noise(4 * 1024 * 1024, 2);
        let mut after = before.clone();
        for byte in &mut after[2_000_000..2_000_400] {
            *byte ^= 0x5a;
        }
        let (mut old, mut new) = (Written::default(), Written::default());
        write(&before, "application/octet-stream", &mut old);
        let manifest = manifest(&write(&after, "application/octet-stream", &mut new)).unwrap();
        let known: std::collections::BTreeSet<_> = old.assets.iter().map(|part| part.hash.clone()).collect();
        let fresh = new.assets.iter().filter(|part| !known.contains(&part.hash)).count();
        assert!(manifest.parts.len() > 20, "{} parts", manifest.parts.len());
        assert!(fresh <= 2, "{fresh} new parts of {}", manifest.parts.len());
        // An insertion moves the cuts only around it.
        let mut longer = before.clone();
        longer.splice(1_000_000..1_000_000, noise(5000, 3));
        let mut inserted = Written::default();
        write(&longer, "application/octet-stream", &mut inserted);
        let fresh = inserted.assets.iter().filter(|part| !known.contains(&part.hash)).count();
        assert!(fresh <= 3, "{fresh} new parts after an insertion");
    }

    #[test]
    fn the_whole_comes_back_from_its_parts_and_a_one_part_manifest_names_the_whole() {
        let store = SharedBlobs::default();
        let bytes = noise(1024 * 1024, 4);
        let mut written = Written::default();
        let value = write(&bytes, "application/vnd.kition.scene.mesh", &mut written);
        let manifest = manifest(&value).unwrap();
        assert_eq!(manifest.hash, sha256_hex(&bytes));
        assert_eq!(manifest.missing(&store).len(), manifest.parts.len());
        assert_eq!(manifest.assemble(&store), None, "not before every part arrived");
        for part in &written.assets {
            store.insert(&part.hash, &part.bytes).unwrap();
        }
        assert_eq!(manifest.assemble(&store), Some(bytes));

        let small = noise(1000, 5);
        let mut written = Written::default();
        let value = write(&small, "application/vnd.kition.scene.hair", &mut written);
        assert_eq!(value["asset"], asset_ref(&sha256_hex(&small)));
        assert!(value.get("chunks").is_none());
        let one = super::manifest(&value).unwrap();
        assert_eq!(one.parts, vec![sha256_hex(&small)]);
        assert!(value.get("hash").is_none(), "the hash is written once, in the reference: {value}");
        assert!(super::manifest(&json!({ "asset": asset_ref(&sha256_hex(&small)), "mime": "m", "size": 1, "chunks": ["elsewhere:x"] })).is_none());
    }
}
