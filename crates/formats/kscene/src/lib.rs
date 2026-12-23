//! The `.kscene` file (`docs/architecture.md` section 7.5): the Kition document file of kition-sdk's
//! `KitModel` (M25 to M27), read and written by kition-sdk's `kition-container` for the scene's
//! format ([`SCENE`]). A ZIP whose entries are, in this order,
//!
//! | Entry | Compression | Content |
//! | --- | --- | --- |
//! | `mimetype` | STORE, first, no extra field | the ASCII bytes `application/vnd.kition.scene+zip` |
//! | `meta.json` | DEFLATE | [`Meta`] (`format` `kition-scene`, `formatVersion`, `kit` `kit.scene`, `kdm`, `schemaVersion`, `docId`) |
//! | `content.json` | DEFLATE (level 6) | the scene's content: the KDM content encoding (kition-sdk data model 7.4), its state and nothing else |
//!
//! The file holds no history (rule M16b), no editor state (a person's view, selection and current
//! frame are the host's view state, Kit UI protocol section 7n), no preview, and no asset bytes:
//! the content names meshes, groomed hair and images by asset references (`kition-asset:<sha256>`,
//! `KitModel` M30), and the host keeps their bytes (the kit asset standard). Any other entry with a
//! safe name is kept byte for byte and written back ([`Container::extra`]).
//!
//! A **package** is such a file with the bytes of assets it names beside the content, under
//! `assets/<sha256>` ([`with_packed_assets`], read back by [`packed_assets`]): a copy for a process
//! that has no host to keep the assets (a conformance fixture, a sample, a case input). The entries
//! are ones the container keeps as it keeps any other.
//!
//! The reader refuses, opening nothing and never panicking, what `kition-container` refuses
//! (`not-a-scene`: no stored `mimetype` first entry naming the scene's media type, or a `meta.json`
//! naming another format; `damaged`: a missing part, an unsafe or duplicate entry name,
//! encryption, ZIP64, a limit broken; `too-new`: a newer `formatVersion`) and, on top of it,
//! (`damaged`) a `meta.json` naming another kit or no document, and any `blobs/` entry (asset bytes
//! are the host's, never the file's); the writer leaves such an entry out. The same parts give the
//! same bytes.
#![forbid(unsafe_code)]

use kition_kit::kdm::asset::{is_asset_hash, sha256_hex};

pub use kition_container::{Container, ContainerError, FORMAT_VERSION, Format, Meta};

/// The file's media type, also its `mimetype` entry.
pub const MIME: &str = "application/vnd.kition.scene+zip";
/// `meta.json`'s `format`.
pub const FORMAT: &str = "kition-scene";
/// `meta.json`'s `kit`.
pub const KIT: &str = "kit.scene";

/// Kition Scene's file format.
pub const SCENE: Format = Format { media_type: MIME, name: FORMAT, kit: KIT, product: "Kition Scene", not_ours: "not-a-scene", too_new: "too-new" };

/// The entries a scene file never holds: asset bytes outside a package's `assets/`.
const BLOBS: &str = "blobs/";
/// Where a package keeps the bytes of the assets its content names.
pub const PACKED: &str = "assets/";

/// Whether the bytes start like a `.kscene` file: a ZIP whose first local entry is a stored
/// `mimetype` holding the scene's media type.
pub fn sniff(bytes: &[u8]) -> bool {
    SCENE.is_container(bytes)
}

/// Reads a `.kscene` file's parts. Never writes, never panics on bad input.
pub fn read(bytes: &[u8]) -> Result<Container, ContainerError> {
    let container = SCENE.read(bytes)?;
    if container.meta.kit != KIT {
        return Err(ContainerError::Damaged(format!("meta.json names the kit {:?}, not {KIT}", container.meta.kit)));
    }
    if container.meta.doc_id.is_empty() {
        return Err(ContainerError::Damaged("meta.json names no document".into()));
    }
    if let Some((name, _)) = container.extra.iter().find(|(name, _)| name.starts_with(BLOBS)) {
        return Err(ContainerError::Damaged(format!("{name}: a scene file holds no asset bytes (they are the host's assets)")));
    }
    Ok(container)
}

/// Writes a `.kscene` file: the entries in the order of the module docs, unknown entries last (a
/// `blobs/` entry left out). `meta.format`, `meta.formatVersion` and `meta.kit` are set here.
pub fn write(container: &Container) -> Result<Vec<u8>, ContainerError> {
    if container.extra.iter().any(|(name, _)| name.starts_with(BLOBS)) {
        let extra = container.extra.iter().filter(|(name, _)| !name.starts_with(BLOBS)).cloned().collect();
        return SCENE.write(&Container { extra, ..container.clone() });
    }
    SCENE.write(container)
}

/// `container` packed with `assets` (each `(sha256, bytes)`) beside its content, as
/// `assets/<sha256>` entries sorted by name; entries it already has and empty assets are left out.
pub fn pack(container: &mut Container, assets: impl IntoIterator<Item = (String, Vec<u8>)>) {
    for (hash, bytes) in assets {
        let name = format!("{PACKED}{hash}");
        if !bytes.is_empty() && is_asset_hash(&hash) && !container.extra.iter().any(|(known, _)| *known == name) {
            container.extra.push((name, bytes));
        }
    }
    container.extra.sort_by(|a, b| a.0.cmp(&b.0));
}

/// `bytes` (a `.kscene` file) as a package holding `assets` ([`pack`]).
pub fn with_packed_assets(bytes: &[u8], assets: impl IntoIterator<Item = (String, Vec<u8>)>) -> Result<Vec<u8>, ContainerError> {
    let mut container = read(bytes)?;
    pack(&mut container, assets);
    write(&container)
}

/// The entries a package names as assets (`assets/<sha256>`), as `(sha256, bytes)`, for a store
/// that checks the bytes against their name when it takes them.
pub fn packed(extra: &[(String, Vec<u8>)]) -> impl Iterator<Item = (&str, &[u8])> {
    extra.iter().filter_map(|(name, bytes)| {
        let hash = name.strip_prefix(PACKED).filter(|hash| is_asset_hash(hash))?;
        Some((hash, bytes.as_slice()))
    })
}

/// The assets a package carries (`assets/<sha256>`), as `(sha256, bytes)`; entries whose bytes do
/// not hash to their name are left out.
pub fn packed_assets(extra: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    packed(extra).filter(|(hash, bytes)| sha256_hex(bytes) == *hash).map(|(hash, bytes)| (hash.to_owned(), bytes.to_vec())).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use std::io::{Cursor, Read};

    use super::*;

    fn sample() -> Container {
        Container {
            meta: Meta { kdm: 1, schema_version: 1, doc_id: "doc".into(), ..Meta::default() },
            content: b"content bytes".to_vec(),
            extra: Vec::new(),
        }
    }

    #[test]
    fn a_file_round_trips_byte_for_byte() {
        let bytes = write(&sample()).unwrap();
        assert!(sniff(&bytes));
        let back = read(&bytes).unwrap();
        assert_eq!(back.content, b"content bytes");
        assert_eq!((back.meta.format.as_str(), back.meta.kit.as_str()), (FORMAT, KIT));
        assert_eq!(write(&back).unwrap(), bytes);
    }

    /// The file holds the content and what identifies it, nothing of a person's session (no
    /// `editor.json`: view state is the host's, Kit UI protocol section 7n), no preview image and
    /// no asset bytes.
    #[test]
    fn the_file_holds_only_the_content_and_its_identity() {
        let file = Container { extra: vec![(format!("blobs/{}", "a".repeat(64)), b"mesh".to_vec())], ..sample() };
        let bytes = write(&file).unwrap();
        let archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let names: Vec<&str> = archive.file_names().collect();
        assert_eq!(names, ["mimetype", "meta.json", "content.json"], "a blob is left out");
    }

    /// An entry the kit does not know (another program's, a later version's part) is kept byte for
    /// byte and written back after the content; an entry whose name is not safe makes the file
    /// damaged (the shared container's rule).
    #[test]
    fn unknown_entries_are_written_back_unchanged() {
        let file = Container { extra: vec![("notes/readme.txt".into(), b"kept".to_vec()), ("thumbnail.png".into(), vec![1, 2, 3])], ..sample() };
        let bytes = write(&file).unwrap();
        let back = read(&bytes).unwrap();
        assert_eq!(back.extra, file.extra);
        assert_eq!(write(&back).unwrap(), bytes, "written back to the same bytes");
    }

    #[test]
    fn meta_json_holds_only_what_identifies_the_content() {
        let bytes = write(&sample()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut text = String::new();
        archive.by_name("meta.json").unwrap().read_to_string(&mut text).unwrap();
        let meta: serde_json::Value = serde_json::from_str(&text).unwrap();
        let keys: Vec<&str> = meta.as_object().unwrap().keys().map(String::as_str).collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, ["docId", "format", "formatVersion", "kdm", "kit", "schemaVersion"], "{meta}");
        assert_eq!(meta["formatVersion"], 1);
    }

    #[test]
    fn damaged_files_are_refused() {
        assert!(matches!(read(b"not a scene"), Err(ContainerError::NotOurs { code: "not-a-scene", .. })));
        let bytes = write(&sample()).unwrap();
        for cut in [10, bytes.len() / 2, bytes.len() - 1] {
            assert!(read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let nameless = Container { meta: Meta { doc_id: String::new(), ..sample().meta }, ..sample() };
        assert!(matches!(read(&write(&nameless).unwrap()), Err(ContainerError::Damaged(_))), "a file that names no document");
    }

    /// A file with asset bytes outside a package's `assets/` (a `blobs/` entry) is damaged.
    #[test]
    fn a_file_holding_blobs_is_damaged() {
        use std::io::Write;
        let meta = br#"{"format":"kition-scene","formatVersion":1,"kit":"kit.scene","kdm":1,"schemaVersion":1,"docId":"doc"}"#;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [("mimetype", MIME.as_bytes()), ("meta.json", &meta[..]), ("content.json", b"{}"), ("blobs/abc", b"mesh")] {
            zip.start_file(name, stored).unwrap();
            zip.write_all(data).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        assert!(matches!(read(&bytes), Err(ContainerError::Damaged(message)) if message.contains("blobs/abc")));
    }

    #[test]
    fn a_package_carries_its_assets_and_they_read_back_checked() {
        let mesh = b"mesh bytes".to_vec();
        let hash = sha256_hex(&mesh);
        let bytes = with_packed_assets(&write(&sample()).unwrap(), [(hash.clone(), mesh.clone()), (sha256_hex(b"x"), Vec::new())]).unwrap();
        let back = read(&bytes).unwrap();
        assert_eq!(back.extra, vec![(format!("assets/{hash}"), mesh.clone())], "an empty asset is left out");
        assert_eq!(packed_assets(&back.extra), vec![(hash.clone(), mesh)]);
        assert_eq!(with_packed_assets(&bytes, []).unwrap(), bytes, "packing nothing more changes nothing");
        assert!(packed_assets(&[(format!("assets/{hash}"), b"other".to_vec())]).is_empty(), "bytes that do not hash to their name");
    }
}
