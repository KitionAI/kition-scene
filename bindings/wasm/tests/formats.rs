//! FBX and USD through `file.export` and `file.import`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn doc() -> SceneDocument {
    let mut doc = SceneDocument::create("Untitled scene.kscene", 1280, 720).unwrap();
    SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap()
}

fn names(doc: &SceneDocument) -> Vec<String> {
    doc.inspect().unwrap()["objects"].as_array().unwrap().iter().map(|object| object["name"].as_str().unwrap().to_string()).collect()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

#[test]
fn fbx_usda_and_usdz_export_and_import_back_into_the_scene() {
    for (format, mime, magic) in [
        ("fbx", "application/octet-stream", "S2F5ZGFyYSBGQlggQmluYXJ5"),
        ("usda", "model/vnd.usda", "I3VzZGEgMS4w"),
        ("usdz", "model/vnd.usdz+zip", "UEsDB"),
    ] {
        let mut doc = doc();
        let exported = run(&mut doc, "file.export", json!({ "format": format }));
        assert_eq!(exported["mime"], mime);
        assert_eq!(exported["extension"], format);
        let base64 = exported["base64"].as_str().unwrap().to_string();
        assert!(base64.starts_with(magic), "{format}: {}", &base64[..24]);
        let imported = run(&mut doc, "file.import", json!({ "base64": base64, "format": format }));
        assert_eq!(imported["objects"].as_array().unwrap().len(), 3, "{format}");
        // The copies sit beside the originals under new names, and are selected.
        assert_eq!(names(&doc).len(), 6, "{format}: {:?}", names(&doc));
        assert_eq!(doc.inspect().unwrap()["selection"]["objects"].as_array().map(Vec::len), Some(3));
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(names(&doc), ["Cube", "Light", "Camera"]);
    }
}

#[test]
fn binary_usd_exports_succeed_and_unknown_or_malformed_imports_are_refused() {
    let mut doc = doc();
    let exported = run(&mut doc, "file.export", json!({ "format": "usdc" }));
    assert_eq!(exported["mime"], "application/octet-stream");
    assert_eq!(exported["extension"], "usdc");
    assert!(exported["base64"].as_str().unwrap().starts_with("UFhSLVVTREM"));
    let imported = run(&mut doc, "file.import", json!({ "base64": exported["base64"], "format": "usdc" }));
    assert_eq!(imported["objects"].as_array().unwrap().len(), 3);
    assert_eq!(names(&doc).len(), 6);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(names(&doc), ["Cube", "Light", "Camera"]);
    let error = doc.execute("file.import", json!({ "base64": "AAAA", "format": "dae" })).unwrap_err().to_string();
    assert!(error.contains("fbx") && error.contains("usdz"), "{error}");
    // "PXR-USDC" and padding.
    let error = doc.execute("file.import", json!({ "base64": "UFhSLVVTREMAAAAA", "format": "usd" })).unwrap_err().to_string();
    assert!(error.contains("unsupported"), "{error}");
    assert_eq!(names(&doc), ["Cube", "Light", "Camera"]);
}

#[test]
fn curves_and_texts_go_out_to_fbx_and_usda_as_meshes() {
    for format in ["fbx", "usda"] {
        let mut doc = doc();
        run(&mut doc, "edit.delete", json!({ "objects": ["Cube", "Light", "Camera"] }));
        run(&mut doc, "object.addCurveCircle", json!({}));
        run(&mut doc, "object.addText", json!({}));
        let exported = run(&mut doc, "file.export", json!({ "format": format }));
        let base64 = exported["base64"].as_str().unwrap().to_string();
        let imported = run(&mut doc, "file.import", json!({ "base64": base64, "format": format }));
        let ids: Vec<u64> = imported["objects"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
        let objects = doc.inspect().unwrap()["objects"].as_array().unwrap().clone();
        let back: Vec<&Value> = objects.iter().filter(|object| object["id"].as_u64().is_some_and(|id| ids.contains(&id))).collect();
        // The text always makes faces; the circle has none until it is bevelled or filled, so it
        // may come back with no geometry.
        assert!(!back.is_empty(), "{format}: nothing imported");
        assert!(back.iter().all(|object| object["kind"] == "mesh"), "{format}: {back:?}");
        assert!(back.iter().any(|object| object["mesh"]["faces"].as_u64().unwrap_or(0) > 0), "{format}: the text's faces came back");
    }
}

fn unbase64(text: &str) -> Vec<u8> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut count, mut out) = (0u32, 0, Vec::new());
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        bits = (bits << 6) | TABLE.iter().position(|item| *item == byte).unwrap() as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let triple = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let bits = (u32::from(triple[0]) << 16) | (u32::from(triple[1]) << 8) | u32::from(triple[2]);
        for slot in 0..4 {
            out.push(if slot <= chunk.len() { TABLE[((bits >> (18 - 6 * slot)) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The JSON chunk of an exported GLB answer.
fn glb_json(answer: &Value) -> Value {
    let bytes = unbase64(answer["base64"].as_str().unwrap());
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + length]).unwrap()
}

fn node_names(json: &Value) -> Vec<String> {
    json["nodes"].as_array().unwrap().iter().map(|node| node["name"].as_str().unwrap().to_string()).collect()
}

/// The rest of the file comes in, and the answer says which picture did not and why.
#[test]
fn an_import_answers_what_it_left_out() {
    let mut doc = doc();
    let exported = run(&mut doc, "file.export", json!({ "format": "gltf" }));
    let mut file: Value = serde_json::from_slice(&unbase64(exported["base64"].as_str().unwrap())).unwrap();
    let import =
        |doc: &mut SceneDocument, file: &Value| run(doc, "file.import", json!({ "base64": base64(file.to_string().as_bytes()), "format": "gltf" }));
    let whole = import(&mut doc, &file);
    assert!(whole.get("warning").is_none(), "{whole}");
    file["images"] = json!([{ "name": "Banner", "uri": "data:image/gif;base64,R0lGODlhAQABAAAAACw=" }]);
    file["textures"] = json!([{ "source": 0 }]);
    file["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({ "index": 0 });
    let answer = import(&mut doc, &file);
    assert_eq!(answer["objects"].as_array().unwrap().len(), 3);
    assert!(answer["warning"].as_str().unwrap().contains("Banner (it is not a PNG, JPEG or WebP picture)"), "{answer}");
    // The editor says it in the person's language, from its parts.
    let banner = json!({ "name": "Banner", "why": "notPngJpegOrWebp" });
    assert_eq!(answer["leftOut"], json!([{ "kind": "pictures", "items": [banner], "more": 0 }]));
}

/// The answer says which material the edges of an object take when the file gave them another one.
#[test]
fn an_import_answers_which_material_the_edges_take() {
    let mut doc = doc();
    let mut import = |wire: &str| {
        let file = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\no Kite\nusemtl Silk\nf 1 2 3\n{wire}l 3 4\n");
        run(&mut doc, "file.import", json!({ "base64": base64(file.as_bytes()), "format": "obj" }))
    };
    assert_eq!(
        import("usemtl Cord\n")["warning"],
        "An object here has one material, so its edges without a face show that of its faces: Kite shows Silk, not Cord. To keep them, give the edges \
         of each material an object of their own in the file."
    );
    let whole = import("");
    assert!(whole.get("warning").is_none(), "{whole}");
}

#[test]
fn exporting_a_parent_takes_its_descendants_only_when_asked() {
    let mut doc = doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Holder" }));
    run(&mut doc, "object.addCube", json!({ "name": "Kid", "location": [2, 0, 0] }));
    run(&mut doc, "object.addCube", json!({ "name": "Grandkid", "location": [4, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Kid"], "parent": "Holder" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Grandkid"], "parent": "Kid" }));
    // An empty alone is nothing to export: refused, naming the way to take its children.
    let error = doc.execute("file.export", json!({ "format": "glb", "ids": ["Holder"] })).unwrap_err();
    assert!(error.starts_with("invalid-params") && error.contains("includeChildren"), "{error}");
    let answer = run(&mut doc, "file.export", json!({ "format": "glb", "ids": ["Holder"], "includeChildren": true }));
    let json = glb_json(&answer);
    assert_eq!(node_names(&json), ["Holder", "Kid", "Grandkid"]);
    assert_eq!(json["meshes"].as_array().unwrap().len(), 2);
    // Without it, a child alone goes out with its ancestors as plain nodes, as before.
    let answer = run(&mut doc, "file.export", json!({ "format": "glb", "ids": ["Kid"] }));
    assert_eq!(glb_json(&answer)["meshes"].as_array().unwrap().len(), 1);
    // Other formats take it too; without `ids` it is refused.
    run(&mut doc, "file.export", json!({ "format": "obj", "ids": ["Holder"], "includeChildren": true }));
    let error = doc.execute("file.export", json!({ "format": "glb", "includeChildren": true })).unwrap_err();
    assert!(error.contains("`includeChildren` applies with `ids` only"), "{error}");
    let error = doc.execute("file.export", json!({ "format": "png", "includeChildren": true })).unwrap_err();
    assert!(error.contains("does not apply to png"), "{error}");
}

#[test]
fn object_parent_points_to_child_of_for_bones() {
    let doc = doc();
    let parent = doc.commands().into_iter().find(|command| command.id == "object.parent").unwrap();
    // The catalogue is an agent's, whose set has no constraints this round: object.parent says its
    // one form, `null` taking the objects off their parent, each staying where it is. The editor's
    // description points to a bone's Child Of constraint.
    assert!(parent.description.contains("`parent: null`") && parent.description.contains("stays where it is"), "{}", parent.description);
    let editor = kition_scene_kit::described::editor_description("object.parent");
    assert!(editor.contains("childOf") && editor.contains("targetBone"), "{editor}");
    let export = doc.commands().into_iter().find(|command| command.id == "file.export").unwrap();
    assert!(export.schema.unwrap()["includeChildren"]["type"] == "boolean");
}

/// A GLB of three clips: `Wave` and `Nod` turn the rig's bone, `Grin` keys the shape key of the
/// face it skins.
fn clip_file() -> String {
    use kition_scene_model::armature::{Armature, Bone};
    use kition_scene_model::glam::Vec3;
    use kition_scene_model::{Mesh, ObjectData, Property, Scene, ShapeKey};
    let mut scene = Scene::empty();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![Bone::new("Arm", Vec3::ZERO, Vec3::Z)] }));
    // Skinned by the rig (a glTF file knows bones by the skins that use them).
    let face = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        faces: vec![vec![0, 1, 2]],
        shape_keys: vec![ShapeKey { name: "Smile".into(), offsets: vec![Vec3::Z * 0.1; 3], value: 0.0 }],
        groups: vec![kition_scene_model::VertexGroup { name: "Arm".into(), weights: vec![1.0; 3] }],
        ..Mesh::default()
    };
    let face = scene.add_object("Face", ObjectData::mesh(face));
    scene.object_mut(face).unwrap().modifiers.push(kition_scene_model::Modifier::new(kition_scene_model::ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    let key = |frame: f32, value: f32| kition_scene_model::Keyframe { frame, value, interpolation: kition_scene_model::Interpolation::Linear };
    let channel = |property: Property, index: u8, path: &str, keys: Vec<kition_scene_model::Keyframe>| kition_scene_model::animation::ActionChannel {
        property,
        index,
        path: path.into(),
        keys,
        modifiers: Vec::new(),
    };
    for (name, object, channels) in [
        ("Wave", rig, vec![channel(Property::BoneRotation, 2, "Arm", vec![key(0.0, 0.0), key(24.0, 57.29578)])]),
        ("Nod", rig, vec![channel(Property::BoneRotation, 0, "Arm", vec![key(0.0, 0.0), key(12.0, 28.64789)])]),
        ("Grin", face, vec![channel(Property::ShapeKey, 0, "Smile", vec![key(0.0, 0.0), key(10.0, 1.0)])]),
    ] {
        scene.animation.actions.push(kition_scene_model::animation::Action { name: name.into(), channels });
        let track = scene.nla_add_track(object, Some(name), None).unwrap();
        scene.nla_add_strip(object, Some(track), name, 0.0).unwrap();
        scene.object_mut(object).unwrap().nla.tracks[track].muted = true;
    }
    base64(&kition_scene_exchange::export(&scene, kition_scene_exchange::Format::Glb, None).unwrap())
}

#[test]
fn imported_clips_are_listed_and_switched_with_action_assign() {
    let mut doc = doc();
    let answer = run(&mut doc, "file.import", json!({ "base64": clip_file(), "format": "glb" }));
    let listed: Vec<(String, bool)> = answer["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| (action["name"].as_str().unwrap().to_string(), action["playing"].as_bool().unwrap()))
        .collect();
    assert_eq!(listed, [("Wave".to_string(), true), ("Nod".into(), false), ("Grin".into(), false)]);
    assert_eq!(answer["actions"][1]["range"], json!([0.0, 12.0]));
    let inspected = doc.inspect().unwrap();
    let actions: Vec<&str> = inspected["animation"]["actions"].as_array().unwrap().iter().map(|action| action["name"].as_str().unwrap()).collect();
    assert_eq!(actions, ["Wave", "Nod", "Grin"]);
    let pose = |doc: &SceneDocument| {
        let rig = doc.scene().object_named("Rig").unwrap();
        let kition_scene_model::ObjectData::Armature(armature) = &rig.data else { panic!() };
        armature.bones[0].pose.rotation
    };
    run(&mut doc, "frame.set", json!({ "frame": 12 }));
    assert!((pose(&doc).z - 28.64789).abs() < 1e-3f32.to_degrees(), "{}", pose(&doc));
    // Nod plays instead: its keys replace the rig's own.
    run(&mut doc, "action.assign", json!({ "objects": ["Rig"], "action": "Nod" }));
    run(&mut doc, "frame.set", json!({ "frame": 12 }));
    assert!((pose(&doc).x - 28.64789).abs() < 1e-3f32.to_degrees() && pose(&doc).z.abs() < 1e-3f32.to_degrees(), "{}", pose(&doc));
    // A shape key clip goes onto the face's shape keys.
    let assigned = run(&mut doc, "action.assign", json!({ "objects": ["Face"], "action": "Grin" }));
    assert_eq!(assigned["channels"], 1);
    run(&mut doc, "frame.set", json!({ "frame": 5 }));
    let smile = doc.scene().object_named("Face").unwrap().mesh().unwrap().shape_keys[0].value;
    assert!((smile - 0.5).abs() < 1e-3, "{smile}");
    // Saved and opened again, the clips are still there, stashed.
    let mut doc = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    let rig = doc.scene().object_named("Rig").unwrap();
    let tracks: Vec<(&str, bool)> = rig.nla.tracks.iter().map(|track| (track.name.as_str(), track.muted)).collect();
    assert_eq!(tracks, [("Wave", true), ("Nod", true)]);
    // Back out: the three clips again, by name.
    let exported = glb_json(&run(&mut doc, "file.export", json!({ "format": "glb" })));
    let names: Vec<&str> = exported["animations"].as_array().unwrap().iter().map(|animation| animation["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Wave", "Nod", "Grin"]);
}
