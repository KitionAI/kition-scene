//! A glTF file with its buffer and pictures beside it, imported as the editor imports a picked one:
//! each file lent under a name in one folder, `file.import {path}` on the first.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::host::{HandleTable, set_handles};
use kition_scene_kit::SceneDocument;
use serde_json::json;

/// A triangle (positions, coordinates, indices) whose buffer and picture are files of their own.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kition-scene-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("textures")).unwrap();
    let mut bin: Vec<u8> = Vec::new();
    for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend(value.to_le_bytes());
    }
    for index in [0u16, 1, 2] {
        bin.extend(index.to_le_bytes());
    }
    std::fs::write(dir.join("house.bin"), &bin).unwrap();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[200, 40, 90, 255].repeat(4)).unwrap();
    std::fs::write(dir.join("textures/red brick.png"), &png).unwrap();
    let gltf = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "House", "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "indices": 2, "material": 0 }] }],
        "materials": [{ "name": "Brick", "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } }],
        "textures": [{ "source": 0 }],
        "images": [{ "uri": "textures/red%20brick.png" }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" },
            { "bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR" },
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 60, "byteLength": 6 },
        ],
        "buffers": [{ "uri": "house.bin", "byteLength": 66 }],
    });
    std::fs::write(dir.join("house.gltf"), gltf.to_string()).unwrap();
    dir
}

#[test]
fn a_gltf_lent_with_the_files_beside_it_imports() {
    let dir = folder("lent-parts");
    let table = |parts: &[&str]| parts.iter().fold(HandleTable::default(), |table, part| table.grant(&format!("fh_import1/{part}"), dir.join(part)));
    let mut doc = SceneDocument::create("t.kscene", 640, 420).unwrap();
    // A part that was not lent is named, and nothing is imported.
    let before = doc.scene().objects.len();
    for (parts, named) in [(&["house.gltf"][..], "house.bin"), (&["house.gltf", "house.bin"][..], "textures/red%20brick.png")] {
        set_handles(Some(Box::new(table(parts))));
        let error = doc.execute("file.import", json!({ "path": "fh_import1/house.gltf" })).unwrap_err();
        assert!(error.contains(named), "{error}");
        assert_eq!(doc.scene().objects.len(), before);
    }
    set_handles(Some(Box::new(table(&["house.gltf", "house.bin", "textures/red brick.png"]))));
    doc.execute("file.import", json!({ "path": "fh_import1/house.gltf" })).unwrap();
    set_handles(None);
    let house = doc.scene().object_named("House").unwrap();
    assert_eq!(house.mesh().unwrap().faces.len(), 1);
    let material = doc.scene().material(house.material.unwrap()).unwrap();
    assert!(material.base_color_texture.as_deref().and_then(|hash| doc.scene().image(hash)).is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}
