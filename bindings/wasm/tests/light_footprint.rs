//! An agent can light a close-up, reopen it and turn just the light.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn named(doc: &SceneDocument, name: &str) -> Value {
    doc.agent_inspect().unwrap()["objects"].as_array().unwrap().iter().find(|o| o["name"] == name).unwrap().clone()
}

#[test]
fn a_strip_light_round_trips_and_turns_in_an_agent_render() {
    let mut doc = SceneDocument::create("Plate.kscene", 160, 90).unwrap();
    let agent = Origin::agent("agent:studio");
    let camera = named(&doc, "Camera")["id"].clone();
    let original = named(&doc, "Light")["id"].clone();
    let material = named(&doc, "Cube")["material"].clone();
    doc.execute_as("render.set", json!({"width":160, "height":90, "ao":false}), &agent).unwrap();
    doc.execute_as("world.set", json!({"strength":0.0}), &agent).unwrap();
    doc.execute_as("object.set", json!({"ids":[original], "hidden":true}), &agent).unwrap();
    doc.execute_as("object.transform", json!({"ids":[camera], "location":[0,0,5], "rotation":[0,0,0]}), &agent).unwrap();
    doc.execute_as("material.set", json!({"id":material,"metallic":1.0,"roughness":0.14}), &agent).unwrap();
    doc.execute_as(
        "light.add",
        json!({"name":"Strip","lightKind":"area","location":[0,0,4],"scale":[3.0,0.25,1.0],"radius":1.0,"power":5.0}),
        &agent,
    )
    .unwrap();
    let strip = named(&doc, "Strip");
    let id = &strip["id"];
    let wide = doc.render_png_at(1, Some(1.0)).unwrap();
    doc.execute_as("light.set", json!({"id":id,"radius":0.25}), &agent).unwrap();
    assert_ne!(doc.render_png_at(1, Some(1.0)).unwrap(), wide);
    doc.execute_as("light.set", json!({"id":id,"radius":1.0}), &agent).unwrap();
    let mut reopened = SceneDocument::open("Plate.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(named(&reopened, "Strip")["light"], strip["light"]);
    assert_eq!(named(&reopened, "Strip")["scale"], strip["scale"]);
    assert_eq!(reopened.render_png_at(1, Some(1.0)).unwrap(), wide);
    reopened.execute_as("object.transform", json!({"ids":[id],"rotation":[0,0,90]}), &agent).unwrap();
    assert_ne!(reopened.render_png_at(1, Some(1.0)).unwrap(), wide);
}
