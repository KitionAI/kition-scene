//! The common commands of KitCommon 1.0 (section 3): `file.export` takes `ids` for the objects it
//! writes and `scale` for a PNG's size, and refuses a parameter that does not apply to the format
//! (CM-F3); `file.inspect` reads the whole scene without the editor's session; `file.properties`
//! answers the scene's facts and no metadata. None of them changes the scene.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn decode(base64: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let clean: Vec<u8> = base64.bytes().filter(|byte| *byte != b'=').collect();
    for chunk in clean.chunks(4) {
        let mut value = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            value |= (TABLE.iter().position(|item| item == byte).unwrap() as u32) << (18 - 6 * index);
        }
        out.extend(value.to_be_bytes().iter().skip(1).take(chunk.len() - 1));
    }
    out
}

/// The OBJ export's object names (`o` lines).
fn obj_objects(answer: &Value) -> Vec<String> {
    let text = String::from_utf8(decode(answer["base64"].as_str().unwrap())).unwrap();
    text.lines().filter_map(|line| line.strip_prefix("o ")).map(str::to_owned).collect()
}

/// A PNG's width and height, from its header.
fn png_size(answer: &Value) -> (u32, u32) {
    let bytes = decode(answer["base64"].as_str().unwrap());
    assert_eq!(&bytes[1..4], b"PNG");
    (u32::from_be_bytes(bytes[16..20].try_into().unwrap()), u32::from_be_bytes(bytes[20..24].try_into().unwrap()))
}

/// The starter scene with a sphere beside the cube, rendered small.
fn scene() -> SceneDocument {
    let mut doc = SceneDocument::create("Common.kscene", 320, 240).unwrap();
    run(&mut doc, "object.addUvSphere", json!({ "location": [3, 0, 0] }));
    run(&mut doc, "render.set", json!({ "width": 64, "height": 48 }));
    doc
}

#[test]
fn export_takes_ids_and_refuses_what_does_not_apply() {
    let mut doc = scene();
    let before = doc.save_file(None).unwrap();
    let whole = obj_objects(&run(&mut doc, "file.export", json!({ "format": "obj" })));
    assert!(whole.iter().any(|name| name.starts_with("Cube")) && whole.iter().any(|name| name.starts_with("Sphere")), "{whole:?}");
    // By name or by id (its digits, as the editor's Selection scope sends them).
    let named = obj_objects(&run(&mut doc, "file.export", json!({ "format": "obj", "ids": ["Sphere"] })));
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].starts_with("Sphere"), "{named:?}");
    let sphere = doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Sphere").unwrap()["id"].clone();
    let by_id = obj_objects(&run(&mut doc, "file.export", json!({ "format": "obj", "ids": [sphere.to_string()] })));
    assert_eq!(by_id, named);
    // CM-F3: a parameter of another format is refused, not ignored.
    for (format, params) in
        [("png", json!({ "ids": ["Cube"] })), ("obj", json!({ "scale": 2 })), ("glb", json!({ "samples": 1 })), ("stl", json!({ "frame": 3 }))]
    {
        let mut call = params;
        call["format"] = json!(format);
        let error = doc.execute("file.export", call.clone()).unwrap_err();
        assert!(error.contains("does not apply"), "{call}: {error}");
    }
    assert!(doc.execute("file.export", json!({ "format": "obj", "ids": [] })).is_err(), "an empty `ids` names nothing");
    assert!(doc.execute("file.export", json!({ "format": "obj", "ids": ["Nothing"] })).is_err());
    assert_eq!(doc.save_file(None).unwrap(), before, "exports change nothing");
}

#[test]
fn a_png_export_is_the_render_at_its_scale() {
    let mut doc = scene();
    let plain = run(&mut doc, "file.export", json!({ "format": "png" }));
    assert_eq!(png_size(&plain), (64, 48));
    // The editor's dialog sends the defaults it shows: the same picture.
    assert_eq!(run(&mut doc, "file.export", json!({ "format": "png", "scale": 1, "samples": 2 }))["base64"], plain["base64"]);
    assert_eq!(png_size(&run(&mut doc, "file.export", json!({ "format": "png", "scale": 2 }))), (128, 96));
    assert_eq!(png_size(&run(&mut doc, "file.export", json!({ "format": "png", "scale": 0.5 }))), (32, 24));
    assert!(doc.execute("file.export", json!({ "format": "png", "scale": 5 })).is_err());
    assert!(doc.execute("file.export", json!({ "format": "png", "samples": 9 })).is_err());
}

#[test]
fn a_png_export_can_be_path_traced() {
    let mut doc = scene();
    let before = doc.save_file(None).unwrap();
    let fast = run(&mut doc, "file.export", json!({ "format": "png" }));
    let traced = run(&mut doc, "file.export", json!({ "format": "png", "engine": "trace", "traceSamples": 4 }));
    assert_eq!(png_size(&traced), (64, 48));
    assert_ne!(traced["base64"], fast["base64"], "the trace engine draws its own picture");
    // The same render is the same picture, and it keeps no render under way.
    assert_eq!(run(&mut doc, "file.export", json!({ "format": "png", "engine": "trace", "traceSamples": 4 }))["base64"], traced["base64"]);
    assert!(doc.execute("render.trace.image", json!({})).is_err(), "an export leaves render.trace alone");
    assert_eq!(png_size(&run(&mut doc, "file.export", json!({ "format": "png", "engine": "trace", "traceSamples": 1, "scale": 0.5 }))), (32, 24));
    assert_ne!(
        run(&mut doc, "file.export", json!({ "format": "png", "engine": "trace", "traceSamples": 4, "denoise": false }))["base64"],
        traced["base64"],
        "denoise is on by default"
    );
    for (params, says) in [
        (json!({ "format": "png", "engine": "trace", "samples": 2 }), "fast engine only"),
        (json!({ "format": "png", "traceSamples": 8 }), "trace engine only"),
        (json!({ "format": "png", "engine": "trace", "traceSamples": 0 }), "between 1 and"),
        (json!({ "format": "png", "engine": "trace", "traceBounces": 0 }), "between 1 and"),
        (json!({ "format": "png", "engine": "cycles" }), "fast or trace"),
        (json!({ "format": "glb", "engine": "trace" }), "does not apply"),
    ] {
        let error = doc.execute("file.export", params.clone()).unwrap_err();
        assert!(error.contains(says), "{params}: {error}");
    }
    assert_eq!(doc.save_file(None).unwrap(), before, "exports change nothing");
}

#[test]
fn inspect_and_properties_read_the_scene() {
    let mut doc = scene();
    let before = doc.save_file(None).unwrap();
    let whole = run(&mut doc, "file.inspect", json!({}));
    assert_eq!(whole["objects"], doc.inspect().unwrap()["objects"]);
    for key in ["mode", "selection", "view", "tool"] {
        assert!(whole.get(key).is_none(), "file.inspect leaves out the session's {key}");
    }
    let properties = run(&mut doc, "file.properties", json!({}));
    let fact = |label: &str| {
        properties["facts"].as_array().unwrap().iter().find(|fact| fact["label"] == label).unwrap_or_else(|| panic!("no {label}"))["value"].clone()
    };
    let objects = doc.inspect().unwrap()["objects"].as_array().unwrap().len();
    assert_eq!(fact("Objects"), json!(objects.to_string()));
    assert_eq!(fact("Meshes"), json!("2"));
    assert_eq!(fact("Render size"), json!("64 × 48 px"));
    assert_eq!(properties["metadata"], json!({}));
    assert_eq!(doc.save_file(None).unwrap(), before, "reading changes nothing");
}

#[test]
fn export_loose_edges_names_only_affected_objects() {
    let mut doc = scene();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Thread" }));
    for format in ["fbx", "usda", "usdc", "usdz", "stl"] {
        let answer = run(&mut doc, "file.export", json!({ "format": format }));
        assert!(answer["base64"].is_string());
        let warning = answer["warnings"][0].as_str().unwrap();
        assert!(warning.contains("Thread") && warning.contains("edges") && !warning.contains("Cube"), "{format} {warning}");
        let cube = run(&mut doc, "file.export", json!({ "format": format, "ids": ["Cube"] }));
        assert!(cube.get("warnings").is_none());
    }
    for format in ["glb", "gltf", "obj"] {
        assert!(run(&mut doc, "file.export", json!({ "format": format })).get("warnings").is_none());
    }
}
