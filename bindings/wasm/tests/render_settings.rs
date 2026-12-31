//! Glass and alpha on materials, depth of field on cameras, and the world image, through
//! commands: settings, undo, saving, and what inspect reports.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::hdr;
use serde_json::{Value, json};

fn starter() -> SceneDocument {
    let mut made = SceneDocument::create("Untitled.kscene", 1280, 720).unwrap();
    SceneDocument::open("t.kscene", &made.save_file(None).unwrap()).unwrap()
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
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

#[test]
fn glass_and_alpha_are_material_settings() {
    let mut doc = starter();
    run(&mut doc, "material.set", json!({ "material": "Material", "transmission": 1, "ior": 1.33, "alphaMode": "clip", "alphaCutoff": 0.3 }));
    let material = &doc.inspect().unwrap()["materials"][0];
    assert_eq!((material["transmission"].as_f64(), material["ior"].as_f64()), (Some(1.0), Some(1.33)));
    assert_eq!((material["alphaMode"].as_str(), material["alphaCutoff"].as_f64()), (Some("clip"), Some(0.3)));
    assert!(doc.execute("material.set", json!({ "material": "Material", "alphaMode": "dither" })).is_err());
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.inspect().unwrap()["materials"][0]["ior"].as_f64(), Some(1.33));
}

#[test]
fn depth_of_field_focuses_on_an_object_until_it_is_gone() {
    let mut doc = starter();
    run(&mut doc, "camera.set", json!({ "object": "Camera", "dof": { "enabled": true, "fStop": 1.4, "focusObject": "Cube" } }));
    let camera = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Camera").unwrap()["camera"].clone()
    };
    let cube = doc.inspect().unwrap()["objects"][0]["id"].clone();
    assert_eq!(camera(&doc)["dof"]["enabled"], true);
    assert_eq!(camera(&doc)["dof"]["fStop"].as_f64(), Some(1.4));
    assert_eq!(camera(&doc)["dof"]["focusObject"], cube);
    assert!(doc.execute("camera.set", json!({ "object": "Camera", "dof": { "focusObject": "Camera" } })).is_err());
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    assert_eq!(camera(&doc)["dof"]["focusObject"], Value::Null);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(camera(&doc)["dof"]["focusObject"], cube);
}

#[test]
fn the_world_image_is_kept_saved_and_cleared() {
    let mut doc = starter();
    let sky = hdr::encode(8, 4, &[[0.2, 0.4, 2.0]; 32]);
    let set = run(&mut doc, "world.setImage", json!({ "base64": base64(&sky), "name": "Sky.hdr", "rotation": 90, "strength": 1.5 }));
    assert_eq!((set["width"].as_u64(), set["height"].as_u64()), (Some(8), Some(4)));
    let world = doc.inspect().unwrap()["world"].clone();
    assert_eq!(world["image"], set["image"]);
    assert_eq!((world["rotation"].as_f64(), world["strength"].as_f64()), (Some(90.0), Some(1.5)));
    // A render through the world image works, and the file keeps the image.
    run(&mut doc, "render.set", json!({ "width": 32, "height": 18 }));
    run(&mut doc, "render.image", json!({ "samples": 1 }));
    let bytes = doc.save_file(None).unwrap();
    let reopened = SceneDocument::open("t.kscene", &bytes).unwrap();
    assert_eq!(reopened.inspect().unwrap()["world"]["image"], set["image"]);
    run(&mut doc, "world.setImage", json!({ "clear": true }));
    assert_eq!(doc.inspect().unwrap()["world"]["image"], Value::Null);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(doc.inspect().unwrap()["world"]["image"], set["image"]);
    assert!(doc.execute("world.setImage", json!({ "base64": base64(b"not an image") })).is_err());
    assert!(doc.execute("world.setImage", json!({})).is_err());
}

#[test]
fn a_world_image_may_be_an_exr() {
    let mut doc = starter();
    let sky = include_bytes!("scenes/glow.exr");
    let set = run(&mut doc, "world.setImage", json!({ "base64": base64(sky), "name": "Glow.exr" }));
    assert_eq!((set["width"].as_u64(), set["height"].as_u64()), (Some(4), Some(2)));
    // The scene keeps its light, brighter than white, in a file that every reader of a scene knows.
    let scene = doc.scene();
    let kept = scene.image(scene.world.image.as_deref().unwrap()).unwrap();
    let (_, _, pixels) = hdr::decode(&kept.bytes).unwrap();
    assert!(pixels.iter().flatten().any(|value| *value > 1.5), "{pixels:?}");
    assert!(doc.execute("world.setImage", json!({ "base64": base64(&sky[..300]) })).is_err());
    assert_eq!(doc.inspect().unwrap()["world"]["image"], set["image"], "a damaged one changes nothing");
}

#[test]
fn freestyle_lines_are_render_settings() {
    let mut doc = starter();
    let render = |doc: &SceneDocument| doc.inspect().unwrap()["render"].clone();
    assert_eq!(render(&doc)["freestyle"], false);
    assert_eq!(render(&doc)["lineThickness"], 1.0);
    run(&mut doc, "render.set", json!({ "freestyle": true, "lineThickness": 2.5, "lineColor": "#ff0000", "creaseAngle": 120 }));
    let shown = render(&doc);
    assert_eq!((shown["freestyle"].clone(), shown["lineThickness"].clone(), shown["creaseAngle"].clone()), (json!(true), json!(2.5), json!(120.0)));
    assert_eq!(shown["lineColor"], json!([1.0, 0.0, 0.0]));
    // Out of range is refused, and leaves the settings as they were.
    for params in [
        json!({ "lineThickness": -1 }),
        json!({ "lineThickness": 65 }),
        json!({ "creaseAngle": 181 }),
        json!({ "freestyle": false, "creaseAngle": -5 }),
    ] {
        assert!(doc.execute("render.set", params.clone()).is_err(), "{params}");
    }
    assert_eq!(render(&doc), shown);
    // Saved with the scene; undone in one step.
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.inspect().unwrap()["render"], shown);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(render(&doc)["freestyle"], false);
}

#[test]
fn casting_a_shadow_is_an_object_setting() {
    let mut doc = starter();
    let casts = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["castsShadow"].clone()
    };
    assert_eq!(casts(&doc), Value::Null, "an object casts a shadow by default, and that goes unsaid");
    let answer = run(&mut doc, "object.shadow", json!({ "objects": ["Cube"], "castsShadow": false }));
    assert_eq!(answer["castsShadow"], false);
    assert_eq!(casts(&doc), false);
    assert!(doc.execute("object.shadow", json!({ "objects": ["Cube"] })).is_err(), "`castsShadow` is required");
    assert!(doc.execute("object.shadow", json!({ "objects": ["Cube"], "castsShadow": "no" })).is_err());
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.inspect().unwrap()["objects"], doc.inspect().unwrap()["objects"]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(casts(&doc), Value::Null);
}

#[test]
fn an_agent_sets_whether_objects_cast_a_shadow() {
    let mut doc = starter();
    let agent = kition_kit::kdm::Origin::agent("agent:studio");
    let id = doc.agent_inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["id"].clone();
    doc.execute_as("object.set", json!({ "ids": [id], "castsShadow": false }), &agent).unwrap();
    assert!(!doc.scene().object_named("Cube").unwrap().casts_shadow);
    doc.execute_as("object.set", json!({ "ids": [id], "castsShadow": true }), &agent).unwrap();
    assert!(doc.scene().object_named("Cube").unwrap().casts_shadow);
    assert!(doc.execute_as("object.set", json!({ "ids": [id], "castsShadow": 1 }), &agent).is_err());
}

#[test]
fn line_art_usage_is_an_object_setting() {
    let mut doc = starter();
    let usage = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["lineArt"].clone()
    };
    assert_eq!(usage(&doc), Value::Null, "include is the default and goes unsaid");
    let answer = run(&mut doc, "object.lineArt", json!({ "objects": ["Cube"], "usage": "occlusionOnly" }));
    assert_eq!(answer["usage"], "occlusionOnly");
    assert_eq!(usage(&doc), "occlusionOnly");
    assert!(doc.execute("object.lineArt", json!({ "objects": ["Cube"], "usage": "hidden" })).is_err());
    assert!(doc.execute("object.lineArt", json!({ "objects": ["Cube"] })).is_err(), "`usage` is required");
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.inspect().unwrap()["objects"], doc.inspect().unwrap()["objects"]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(usage(&doc), Value::Null);
}

#[test]
fn duplicate_camera_focus_follows_the_selected_subject() {
    let mut doc = starter();
    run(&mut doc, "camera.set", json!({ "object": "Camera", "dof": { "enabled": true, "focusObject": "Cube" } }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Camera", "Cube"], "offset": [0, 3, 0] }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = SceneDocument::open("shot.kscene", &doc.save_file(None).unwrap()).unwrap();
    let focus = |doc: &SceneDocument, name: &str| {
        let objects = &doc.inspect().unwrap()["objects"];
        let camera = objects.as_array().unwrap().iter().find(|object| object["name"] == name).unwrap();
        camera["camera"]["dof"]["focusObject"].clone()
    };
    let original = json!(doc.scene().object_named("Cube").unwrap().id);
    let copy = json!(doc.scene().object_named("Cube.001").unwrap().id);
    assert_eq!(focus(&doc, "Camera.001"), copy, "the copied camera still focuses on the original");
    assert_eq!(focus(&doc, "Camera"), original);
    run(&mut doc, "edit.duplicate", json!({ "objects": "Camera" }));
    assert_eq!(focus(&doc, "Camera.002"), original);
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    assert_eq!(focus(&doc, "Camera.001"), copy);
    assert_eq!(focus(&doc, "Camera.002"), Value::Null);
}

#[test]
fn a_light_keeps_the_shape_it_is_given() {
    let mut doc = starter();
    let light = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Light").unwrap()["light"].clone()
    };
    let new = light(&doc);
    assert!(["spotBlend", "height", "round", "softFalloff"].iter().all(|key| new[key].is_null()), "a new light says nothing of them: {new}");
    run(&mut doc, "light.set", json!({ "object": "Light", "lightKind": "spot", "spotBlend": 0.5, "softFalloff": true }));
    assert_eq!((light(&doc)["spotBlend"].clone(), light(&doc)["softFalloff"].clone()), (json!(0.5), json!(true)));
    run(&mut doc, "light.set", json!({ "object": "Light", "lightKind": "area", "radius": 2, "height": 0.5, "round": true }));
    assert_eq!((light(&doc)["height"].clone(), light(&doc)["round"].clone()), (json!(0.5), json!(true)));
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(light(&reopened), light(&doc));
    // What cannot be is refused, and changes nothing.
    for wrong in [json!({ "spotBlend": 1.5 }), json!({ "height": -1 }), json!({ "height": "tall" }), json!({ "round": 1 })] {
        let mut params = wrong.clone();
        params["object"] = json!("Light");
        assert!(doc.execute("light.set", params).is_err(), "{wrong}");
    }
    assert_eq!(light(&reopened), light(&doc));
    run(&mut doc, "light.set", json!({ "object": "Light", "height": null }));
    assert_eq!(light(&doc)["height"], Value::Null, "a square again");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(light(&doc)["height"], json!(0.5));
}

#[test]
fn a_sun_keeps_how_wide_it_looks() {
    let mut doc = starter();
    let light = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Light").unwrap()["light"].clone()
    };
    assert_eq!(light(&doc)["angle"], Value::Null, "a new light says nothing of it");
    run(&mut doc, "light.set", json!({ "object": "Light", "lightKind": "sun", "angle": 11.4 }));
    assert_eq!(light(&doc)["angle"], json!(11.4));
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(light(&reopened), light(&doc));
    for wrong in [json!(-1), json!(181), json!("wide")] {
        assert!(doc.execute("light.set", json!({ "object": "Light", "angle": wrong })).is_err(), "{wrong}");
    }
    run(&mut doc, "light.set", json!({ "object": "Light", "angle": 0 }));
    assert_eq!(light(&doc)["angle"], Value::Null, "a point again");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(light(&doc)["angle"], json!(11.4));
    let agent = kition_kit::kdm::Origin::agent("agent:studio");
    doc.execute_as("light.add", json!({ "lightKind": "sun", "name": "Low sun", "angle": 0.53 }), &agent).unwrap();
    let kition_scene_model::ObjectData::Light(sun) = &doc.scene().object_named("Low sun").unwrap().data else { panic!("a light") };
    assert_eq!(sun.angle, 0.53);
}

#[test]
fn an_object_keeps_a_colour_of_its_own() {
    let mut doc = starter();
    let agent = kition_kit::kdm::Origin::agent("agent:studio");
    let cube = doc.scene().object_named("Cube").unwrap().id;
    let own = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["color"].clone()
    };
    assert_eq!(own(&doc), Value::Null, "white is not said");
    let id = doc.agent_inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["id"].clone();
    doc.execute_as("object.set", json!({ "ids": [id], "color": { "rgbFloat": [0.5, 0.25, 1.0], "alpha": 0.5 } }), &agent).unwrap();
    assert_eq!(doc.scene().object(cube).unwrap().color, [0.5, 0.25, 1.0, 0.5]);
    assert_eq!(own(&doc), json!([0.5, 0.25, 1.0, 0.5]));
    let told = doc.agent_inspect().unwrap();
    let told = told["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap();
    assert_eq!(told["color"], json!({ "rgbFloat": [0.5, 0.25, 1.0], "alpha": 0.5 }), "an agent reads it as it writes it");
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.scene().object(cube).unwrap().color, [0.5, 0.25, 1.0, 0.5]);
    // A colour of another form is refused, and changes nothing.
    assert!(doc.execute_as("object.set", json!({ "ids": [id], "color": "red" }), &agent).is_err());
    assert_eq!(own(&doc), own(&reopened));
}

#[test]
fn an_agent_adds_a_light_with_its_shape() {
    let mut doc = starter();
    let agent = kition_kit::kdm::Origin::agent("agent:studio");
    doc.execute_as("light.add", json!({ "lightKind": "area", "name": "Strip", "radius": 2, "height": 0.25, "round": true }), &agent).unwrap();
    let kition_scene_model::ObjectData::Light(strip) = &doc.scene().object_named("Strip").unwrap().data else { panic!("a light") };
    assert_eq!((strip.radius, strip.height, strip.round, strip.soft_falloff), (2.0, Some(0.25), true, false));
}

#[test]
fn what_does_not_see_an_object_is_its_setting() {
    let mut doc = starter();
    let cube = |doc: &SceneDocument| {
        doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["unseenBy"].clone()
    };
    assert_eq!(cube(&doc), Value::Null, "everything sees an object by default, and that goes unsaid");
    let answer = run(&mut doc, "object.shadow", json!({ "objects": ["Cube"], "unseenBy": ["glossy", "camera"] }));
    assert_eq!(answer["unseenBy"], json!(["camera", "glossy"]));
    assert_eq!(cube(&doc), json!(["camera", "glossy"]));
    assert!(doc.scene().object_named("Cube").unwrap().casts_shadow, "its shadow is another setting");
    assert!(doc.execute("object.shadow", json!({ "objects": ["Cube"], "unseenBy": ["mirror"] })).is_err());
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(cube(&reopened), cube(&doc));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(cube(&doc), Value::Null);
    // An agent has the same in object.set, and takes it back with an empty list.
    let agent = kition_kit::kdm::Origin::agent("agent:studio");
    let id = doc.agent_inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Cube").unwrap()["id"].clone();
    doc.execute_as("object.set", json!({ "ids": [id], "unseenBy": ["diffuse"] }), &agent).unwrap();
    assert_eq!(cube(&doc), json!(["diffuse"]));
    doc.execute_as("object.set", json!({ "ids": [id], "unseenBy": [] }), &agent).unwrap();
    assert_eq!(cube(&doc), Value::Null);
}

#[test]
fn a_shader_group_gives_the_world_its_light() {
    let mut doc = starter();
    let world = |doc: &SceneDocument| doc.inspect().unwrap()["world"]["surface"].clone();
    let group = run(&mut doc, "node.newGroup", json!({ "tree": "shader", "name": "Sky" }))["group"].clone();
    assert_eq!(world(&doc), Value::Null);
    run(&mut doc, "world.set", json!({ "surface": group }));
    assert_eq!(world(&doc), group);
    let reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(world(&reopened), group);
    // An image takes its place, and so does the colour when the world is cleared.
    let sky = hdr::encode(8, 4, &[[1.0, 0.5, 0.25]; 32]);
    run(&mut doc, "world.setImage", json!({ "base64": base64(&sky), "name": "sky.hdr" }));
    assert_eq!(world(&doc), Value::Null);
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "world.setImage", json!({ "clear": true }));
    assert_eq!(world(&doc), Value::Null);
    // The world lets go of a group that is deleted.
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(world(&doc), group);
    run(&mut doc, "node.removeGroup", json!({ "group": group }));
    assert_eq!(world(&doc), Value::Null);
    assert!(doc.execute("world.set", json!({ "surface": "No such group" })).is_err());
}
