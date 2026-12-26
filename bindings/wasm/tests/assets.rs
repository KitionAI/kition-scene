//! Images are attachments (the kit asset standard): the KDM state names an image
//! `kition-asset:<sha256>` with its MIME type and never holds its bytes, so no change and no blob
//! bundle carries them; the session keeps the bytes, the editor hands it those it lacks from the
//! host's asset store (`wantedAssets`, `addAsset`). The `.kscene` file holds no bytes either; a
//! package (`save_package`) carries them for a process that has no store.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::Cursor;

use kition_kit::KitDocument;
use kition_kit::session::__snapshot;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn red_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 255].repeat(4)).unwrap();
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { char::from(TABLE[((n >> shift) & 63) as usize]) } else { '=' });
        }
    }
    out
}

#[test]
fn an_image_is_a_reference_and_its_bytes_travel_through_the_asset_store() {
    let png = red_png();
    let hash = kition_kit::session::sha256_hex(&png);
    let reference = format!("kition-asset:{hash}");
    let mut doc = SceneDocument::create("Asset.kscene", 320, 240).unwrap();
    doc.execute("material.setTexture", json!({ "material": "Material", "base64": base64(&png), "name": "Red" })).unwrap();

    // The KDM state names the image and holds no bytes; neither do its changes' blob bundles.
    let assets: Value = doc.asset_list();
    // The starter cube's mesh (one part) comes first: geometry is an attachment too (E3).
    let listed = assets.as_array().unwrap();
    assert_eq!(listed.len(), 2, "{assets}");
    assert_eq!((listed[0]["mime"].as_str(), listed[0]["name"].as_str()), (Some("application/vnd.kition.scene.mesh"), Some("Cube mesh")));
    assert_eq!(listed[1], json!({ "asset": reference, "mime": "image/png", "name": "Red", "size": png.len() }));
    assert_eq!(doc.asset_bytes(&reference), png, "the session keeps the bytes");
    assert!(doc.wanted_assets().is_empty());
    let snapshot = __snapshot(&doc).unwrap();
    assert!(!snapshot.windows(png.len()).any(|window| window == png.as_slice()), "the KDM state holds no image bytes");
    let bundle = doc.blobs_bundle();
    assert!(!bundle.windows(png.len()).any(|window| window == png.as_slice()), "a blob bundle carries no image bytes");

    // A collaborator who opens the KDM state without the file lacks the bytes until the host's
    // store hands them over; that is not an edit.
    let mut peer = SceneDocument::open_with_kdm_state("Asset.kscene", &[], &snapshot, &bundle).unwrap();
    // The starter cube's mesh is an attachment too: the store hands it over first.
    let cube: Vec<String> = doc
        .asset_list()
        .as_array()
        .unwrap()
        .iter()
        .map(|asset| asset["asset"].as_str().unwrap().to_owned())
        .filter(|asset| *asset != reference)
        .collect();
    let mut wanted = peer.wanted_assets();
    wanted.sort();
    let mut every = [cube.clone(), vec![reference.clone()]].concat();
    every.sort();
    assert_eq!(wanted, every);
    for part in &cube {
        assert!(peer.add_asset(part, &doc.asset_bytes(part)).unwrap());
    }
    assert_eq!(peer.wanted_assets(), vec![reference.clone()]);
    assert!(peer.asset_bytes(&reference).is_empty());
    assert!(peer.add_asset(&reference, b"not the picture").is_err(), "bytes that do not hash to the reference are refused");
    assert!(peer.add_asset(&reference, &png).unwrap(), "the image the scene names came");
    assert!(peer.wanted_assets().is_empty());
    assert!(!peer.dirty(), "taking an attachment's bytes is not an edit");
    assert!(!peer.add_asset(&reference, &png).unwrap(), "a second time changes nothing");

    // The file holds the reference and no bytes (KitModel M25): reopened in this process, the
    // scene finds them where a session of the process keeps them, as in the host's store.
    let file = doc.save_file(Some("Asset.kscene")).unwrap();
    let archive = zip::ZipArchive::new(Cursor::new(file.as_slice())).unwrap();
    assert_eq!(archive.file_names().count(), 3, "mimetype, meta.json and content.json");
    assert!(!file.windows(png.len()).any(|window| window == png.as_slice()), "the file holds no image bytes");
    let reopened = SceneDocument::open("Asset.kscene", &file).unwrap();
    assert!(reopened.wanted_assets().is_empty());
    assert_eq!(reopened.asset_bytes(&reference), png);
    // A package carries them (`assets/<sha256>`) for a process that has no store.
    let package = doc.save_package().unwrap();
    let archive = zip::ZipArchive::new(Cursor::new(package.as_slice())).unwrap();
    assert!(archive.file_names().any(|name| name == format!("assets/{hash}")));
}
