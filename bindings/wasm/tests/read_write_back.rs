//! What inspect reads goes back unchanged: a modifier, a constraint, a curve object, a text object,
//! a camera and a material's image reference, each read and written back through its command, leave the scene as
//! it was.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Map, Value, json};

fn starter() -> SceneDocument {
    let mut doc = SceneDocument::create("Untitled.kscene", 320, 200).unwrap();
    doc.reopen("t.kscene").unwrap()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

/// The parts of inspect that are the scene (not the undo state).
fn scene_of(doc: &SceneDocument) -> Value {
    let inspected = doc.inspect().unwrap();
    json!({ "objects": inspected["objects"], "materials": inspected["materials"], "images": inspected["images"], "world": inspected["world"] })
}

fn object<'a>(scene: &'a Value, name: &str) -> &'a Value {
    scene["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}"))
}

/// `read`'s members with `extra` added: the parameters that write the read value back.
fn with(read: &Value, extra: Value) -> Value {
    let mut params: Map<String, Value> = read.as_object().unwrap().clone();
    params.extend(extra.as_object().unwrap().clone());
    Value::Object(params)
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let triple = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            out.push(if index <= chunk.len() { TABLE[((triple >> (18 - 6 * index)) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn red_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 255].repeat(4)).unwrap();
    out
}

#[test]
fn a_modifier_read_by_inspect_goes_back_unchanged() {
    let mut doc = starter();
    run(&mut doc, "object.addCube", json!({ "name": "Cutter", "size": 0.5, "location": [0.5, 0, 0] }));
    run(
        &mut doc,
        "modifier.add",
        json!({ "object": "Cube", "kind": "mirror", "axes": { "x": true, "y": false, "z": true }, "mergeThreshold": 0.01 }),
    );
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "bevel", "width": 0.05, "segments": 3, "angleLimit": 40 }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "boolean", "operation": "union", "operand": "Cutter" }));
    let set = run(&mut doc, "material.setTexture", json!({ "material": "Material", "base64": base64(&red_png()), "name": "red.png" }));
    let added = run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "displace", "strength": 0.2 }));
    run(&mut doc, "modifier.set", json!({ "object": "Cube", "index": added["index"], "image": set["image"], "coordinates": "uv" }));
    run(&mut doc, "modifier.set", json!({ "object": "Cube", "index": 1, "enabled": false }));

    let before = scene_of(&doc);
    let cube = object(&before, "Cube").clone();
    let modifiers = cube["modifiers"].as_array().unwrap();
    assert_eq!(modifiers.len(), 4);
    assert_eq!(modifiers[3]["image"], set["image"], "the displace image reads as the reference image.list gives");
    for modifier in modifiers {
        run(&mut doc, "modifier.set", with(modifier, json!({ "object": cube["id"] })));
    }
    assert_eq!(scene_of(&doc), before, "writing the modifiers back as read changed the scene");
    assert!(
        doc.execute("modifier.set", with(&modifiers[0], json!({ "object": cube["id"], "kind": "array" }))).unwrap_err().contains("`kind`"),
        "a modifier's kind does not change through modifier.set"
    );
}

#[test]
fn a_constraint_read_by_inspect_goes_back_unchanged() {
    let mut doc = starter();
    run(&mut doc, "object.addEmpty", json!({ "name": "Aim", "location": [2, 1, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "trackTo", "target": "Aim", "trackAxis": "-z", "upAxis": "y" }));
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Cube", "kind": "copyLocation", "target": "Aim", "axes": { "x": true, "y": false, "z": true }, "influence": 0.5 }),
    );
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Cube", "kind": "limitRotation", "limit": { "x": true, "y": true, "z": false }, "min": [-30, -10, 0], "max": [45, 10, 0] }),
    );

    let before = scene_of(&doc);
    let cube = object(&before, "Cube").clone();
    let constraints = cube["constraints"].as_array().unwrap();
    assert_eq!(constraints.len(), 3);
    assert_eq!(constraints[0]["target"], json!({ "object": object(&before, "Aim")["id"] }), "a target without a bone reads without `bone`");
    for constraint in constraints {
        run(&mut doc, "constraint.set", with(constraint, json!({ "object": cube["id"] })));
    }
    assert_eq!(scene_of(&doc), before, "writing the constraints back as read changed the scene");
    assert!(
        doc.execute("constraint.set", with(&constraints[0], json!({ "object": cube["id"], "kind": "floor" }))).unwrap_err().contains("`kind`"),
        "a constraint's kind does not change through constraint.set"
    );
}

#[test]
fn a_text_object_read_by_inspect_goes_back_unchanged() {
    let mut doc = starter();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(
        &mut doc,
        "object.addText",
        json!({ "name": "Label", "text": "Two\nlines", "fontSize": 0.5, "extrude": 0.05, "align": "center", "lineSpacing": 1.2, "offsetX": 0.25 }),
    );
    run(&mut doc, "text.set", json!({ "object": "Label", "verticalAlign": "center", "boxWidth": 3, "boxHeight": 1, "overflow": "scale" }));
    let read = object(&scene_of(&doc), "Label")["text"].clone();
    assert_eq!((read["text"].as_str(), read["verticalAlign"].as_str(), read["boxWidth"].as_f64()), (Some("Two\nlines"), Some("center"), Some(3.0)));
    assert!(read.get("evaluated").is_none(), "the evaluated counts are beside the stored text, not in it");

    let before = scene_of(&doc);
    run(&mut doc, "text.set", with(&read, json!({ "object": "Label" })));
    assert_eq!(scene_of(&doc), before, "writing the text back as read changed the scene");

    run(&mut doc, "text.set", json!({ "object": "Label", "followCurve": "Path", "align": "justify" }));
    let following = scene_of(&doc);
    let read = object(&following, "Label")["text"].clone();
    assert_eq!(read["followCurve"], object(&following, "Path")["id"]);
    run(&mut doc, "text.set", with(&read, json!({ "object": "Label" })));
    assert_eq!(scene_of(&doc), following, "a text on a curve, written back as read, is unchanged");
    run(&mut doc, "text.set", json!({ "object": "Label", "followCurve": null }));
    assert!(object(&scene_of(&doc), "Label")["text"].get("followCurve").is_none(), "an absent curve is left out");
}

#[test]
fn a_curve_object_read_by_inspect_goes_back_unchanged() {
    let mut doc = starter();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Taper" }));
    run(
        &mut doc,
        "curve.setSplines",
        json!({ "object": "Path", "splines": [
            { "kind": "bezier", "points": [{ "co": [0, 0, 0], "tilt": 30 }, { "co": [1, 1, 0], "leftKind": "vector", "radius": 0.5 }, { "co": [2, 0, 0] }], "resolution": 6 },
            { "kind": "nurbs", "points": [{ "co": [0, 2, 0] }, { "co": [1, 3, 0], "weight": 2 }, { "co": [2, 2, 0] }, { "co": [3, 3, 0] }], "order": 3, "endpoint": false, "cyclic": true },
            { "kind": "poly", "points": [{ "co": [0, -1, 0] }, { "co": [1, -1, 0] }] }
        ] }),
    );
    run(
        &mut doc,
        "curve.set",
        json!({ "object": "Path", "bevelObject": "Profile", "taperObject": "Taper", "taperRadius": "multiply", "extrude": 0.2, "fillMode": "half", "resolution": 8 }),
    );
    let splines = object(&scene_of(&doc), "Path")["curve"]["splines"].clone();
    run(&mut doc, "curve.set", json!({ "object": "Path", "resolution": 10, "splines": splines }));
    let scene = scene_of(&doc);
    let path = object(&scene, "Path");
    let read = path["curve"].clone();
    assert_eq!(read["bevelObject"], object(&scene, "Profile")["id"]);
    assert_eq!(read["taperRadius"], "multiply");
    assert_eq!(read["resolution"], 10);
    assert_eq!(read["splines"][0]["resolution"], 8, "splines given with a resolution keep their own");
    assert!(read.get("summary").is_none() && read.get("evaluated").is_none(), "what is derived is beside the stored curve, not in it");
    assert_eq!(path["summary"].as_array().unwrap().len(), 3);
    assert_eq!(path["summary"][1], json!({ "kind": "nurbs", "points": 4, "cyclic": true }));
    assert!(path["evaluated"]["vertices"].as_u64().unwrap() > 0);

    let before = scene_of(&doc);
    run(&mut doc, "curve.set", with(&read, json!({ "object": "Path" })));
    assert_eq!(scene_of(&doc), before, "writing the curve back as read changed the scene");

    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": null, "taperObject": null, "taperRadius": "override" }));
    let cleared = object(&scene_of(&doc), "Path")["curve"].clone();
    assert!(
        cleared.get("bevelObject").is_none() && cleared.get("taperObject").is_none() && cleared.get("taperRadius").is_none(),
        "absent members are left out"
    );
    assert!(doc.execute("curve.set", json!({ "object": "Path", "bevelObject": "Path" })).is_err(), "a curve is not its own bevel");
    let refused = doc.execute("curve.set", json!({ "object": "Path", "taperRadius": "times" })).unwrap_err();
    assert!(refused.contains("taperRadius") && refused.contains("times") && refused.contains("multiply"), "{refused}");
}

#[test]
fn a_camera_read_by_inspect_goes_back_unchanged() {
    let mut doc = starter();
    run(
        &mut doc,
        "camera.set",
        json!({ "object": "Camera", "lens": 0.035, "sensorFit": "vertical", "sensorHeight": 0.02,
                "dof": { "enabled": true, "fStop": 1.8, "focusObject": "Cube", "blades": 6, "rotation": 15, "ratio": 1.25 } }),
    );
    let before = scene_of(&doc);
    let camera = object(&before, "Camera")["camera"].clone();
    assert_eq!(camera["dof"]["enabled"], true);
    assert_eq!(camera["dof"]["focusObject"], object(&before, "Cube")["id"]);
    assert_eq!((camera["dof"]["rotation"].as_f64(), camera["dof"]["ratio"].as_f64()), (Some(15.0), Some(1.25)));
    run(&mut doc, "camera.set", with(&camera, json!({ "object": "Camera" })));
    assert_eq!(scene_of(&doc), before, "writing the camera back as read changed the scene");

    // With depth of field off and no object in focus, the read leaves `focusObject` out and still
    // goes back as it is.
    run(&mut doc, "camera.set", json!({ "object": "Camera", "dof": { "enabled": false, "focusObject": null } }));
    let off = scene_of(&doc);
    let camera = object(&off, "Camera")["camera"].clone();
    assert!(camera["dof"].get("focusObject").is_none(), "{camera}");
    run(&mut doc, "camera.set", with(&camera, json!({ "object": "Camera" })));
    assert_eq!(scene_of(&doc), off);
}

#[test]
fn an_image_reference_read_from_a_material_goes_back_unchanged() {
    let mut doc = starter();
    let set = run(&mut doc, "material.setTexture", json!({ "material": "Material", "base64": base64(&red_png()), "name": "red.png" }));
    run(&mut doc, "material.setTexture", json!({ "material": "Material", "slot": "normal", "base64": base64(&red_png()), "name": "normal.png" }));
    let before = scene_of(&doc);
    let material = before["materials"][0].clone();
    assert_eq!(material["baseColorTexture"], set["image"]);
    assert!(material.get("metallicRoughnessTexture").is_none(), "an empty slot is left out, not null");
    run(
        &mut doc,
        "material.set",
        json!({ "material": material["id"], "baseColorTexture": material["baseColorTexture"], "normalTexture": material["normalTexture"] }),
    );
    assert_eq!(scene_of(&doc), before, "writing the image references back as read changed the scene");

    // The reference also moves an image to another slot, and null empties a slot.
    run(&mut doc, "material.set", json!({ "material": material["id"], "metallicRoughnessTexture": set["image"], "normalTexture": null }));
    let after = doc.inspect().unwrap()["materials"][0].clone();
    assert_eq!(after["metallicRoughnessTexture"], set["image"]);
    assert!(after.get("normalTexture").is_none());
    let error = doc.execute("material.set", json!({ "material": material["id"], "baseColorTexture": "red.png" })).unwrap_err();
    assert!(error.contains("`baseColorTexture`") && error.contains("kition-asset:"), "{error}");
}

#[test]
fn a_drivers_variables_read_by_inspect_go_back_unchanged() {
    let mut doc = starter();
    run(&mut doc, "object.addEmpty", json!({ "name": "Handle", "location": [1, 2, 0] }));
    run(
        &mut doc,
        "driver.add",
        json!({ "object": "Cube", "property": "location", "index": 2, "kind": "scripted", "expression": "h + gap + base",
                "variables": [
                    { "name": "h", "kind": "transform", "target": { "object": "Handle" }, "channel": "rotation", "axis": 2, "space": "local" },
                    { "name": "gap", "kind": "distance", "a": { "object": "Handle" }, "b": { "object": "Light" } },
                    { "name": "base", "kind": "singleProperty", "target": "Handle", "property": "location", "index": 1 }
                ] }),
    );
    let read = doc.inspect().unwrap()["animation"]["drivers"][0]["variables"].clone();
    let handle = object(&scene_of(&doc), "Handle")["id"].clone();
    assert_eq!(
        read[0],
        json!({ "name": "h", "kind": "transform", "target": { "object": handle }, "channel": "rotation", "axis": 2, "space": "local" })
    );
    assert_eq!(read[2]["target"], handle, "a single property names its object by id");
    let before = doc.inspect().unwrap()["animation"].clone();
    run(&mut doc, "driver.set", json!({ "object": "Cube", "property": "location", "index": 2, "variables": read }));
    assert_eq!(doc.inspect().unwrap()["animation"], before, "writing the variables back as read changed the drivers");
    let error = doc
        .execute("driver.set", json!({ "object": "Cube", "property": "location", "index": 2, "variables": [{ "name": "d", "kind": "distance", "a": "Handle", "aBone": "Bone" }] }))
        .unwrap_err();
    assert!(error.contains("`aBone`") && error.contains("a, b"), "{error}");
}

#[test]
fn emission_map_survives_the_package_and_can_be_cleared() {
    let mut doc = starter();
    let set = run(&mut doc, "material.setTexture", json!({"material":"Material", "slot":"emission", "base64":base64(&red_png()), "name":"glow.png"}));
    let mut reopened = SceneDocument::open("glow.kscene", &doc.save_package().unwrap()).unwrap();
    let material = reopened.inspect().unwrap()["materials"][0].clone();
    assert!(set["image"].is_string());
    assert_eq!(material["emissionTexture"], set["image"]);
    // Clearing a last use prunes the image. Keep it on another material for the write-back.
    run(&mut reopened, "material.new", json!({"name":"Keeper", "assign":false}));
    run(&mut reopened, "material.set", json!({"material":"Keeper", "emissionTexture":set["image"]}));
    run(&mut reopened, "material.set", json!({"material":material["id"], "emissionTexture":null}));
    assert!(reopened.inspect().unwrap()["materials"][0].get("emissionTexture").is_none());
    run(&mut reopened, "material.set", json!({"material":material["id"], "emissionTexture":material["emissionTexture"]}));
    assert_eq!(reopened.inspect().unwrap()["materials"][0], material);
}
