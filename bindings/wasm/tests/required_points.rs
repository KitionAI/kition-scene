//! A point can be written as coordinates or an object id. Its two forms
//! must not make the whole parameter optional in the agent catalogue.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

#[test]
fn required_targets_survive_the_agent_schema_conversion() {
    kition_scene_kit::agent_reads(true);
    let mut doc = SceneDocument::create("Targets.kscene", 320, 180).unwrap();
    let agent = Origin::agent("agent:targets");
    let commands = doc.agent_commands();
    let parameter = |id: &str, key: &str| {
        let command = commands.iter().find(|c| c.id == id).unwrap();
        command.schema.as_ref().unwrap().get(key).unwrap()
    };
    let before = doc.inspect().unwrap();
    let cube = before["objects"].as_array().unwrap().iter().find(|o| o["name"] == "Cube").unwrap();
    for (id, key) in [("light.studio", "target"), ("object.hop", "to"), ("object.gather", "center"), ("object.wave", "origin")] {
        let param = parameter(id, key);
        assert_eq!(param.get("required"), Some(&Value::Bool(true)), "{id}.{key}");
        let forms = param["oneOf"].as_array().unwrap();
        for kind in ["string", "array"] {
            assert!(forms.iter().any(|form| form["type"] == kind), "{id}.{key} {kind}");
        }
        let params = if id == "light.studio" { json!({}) } else { json!({"ids": [cube["id"]], "start": 1}) };
        let error = doc.execute_as(id, params, &agent).unwrap_err();
        assert!(error.contains(&format!("`{key}` is required")), "{id}: {error}");
        assert_eq!(doc.inspect().unwrap(), before);
    }
    assert_ne!(parameter("camera.move", "target").get("required"), Some(&Value::Bool(true)));
    for origin in [json!([0.0, 0.0, 0.0]), cube["id"].clone()] {
        doc.execute_as("object.wave", json!({"ids": [cube["id"]], "start": 1, "origin": origin}), &agent).unwrap();
    }
}

#[test]
fn agent_parameters_describe_only_inputs_an_agent_can_use() {
    kition_scene_kit::agent_reads(true);
    let doc = SceneDocument::create("Motion.kscene", 320, 180).unwrap();
    let commands = doc.agent_commands();
    for id in ["camera.handheld", "camera.move", "camera.shake", "object.drop", "object.gather", "object.hop", "object.pop", "object.wave"] {
        let command = commands.iter().find(|c| c.id == id).unwrap();
        let params = command.schema.as_ref().unwrap();
        let when = if id == "camera.shake" { "frame" } else { "start" };
        assert_eq!(params[when]["required"], true);
        let text = params[when]["description"].as_str().unwrap();
        assert!(!text.is_empty() && !text.contains("the current frame") && !text.contains("the scene's first frame"), "{id}: {text}");
        if id == "object.wave" {
            let color = params["color"]["description"].as_str().unwrap();
            assert!(color.contains("rgbFloat") && !color.contains("#rrggbb"), "{color}");
        }
    }
}
