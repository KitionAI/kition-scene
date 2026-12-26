//! The image comes from the saved scene, regardless of names and seek order.
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn png(doc: &mut SceneDocument, frame: i32) -> Result<Value, String> {
    let result = doc.execute("file.export", json!({"format":"png","frame":frame,"samples":1}))?;
    result.get("base64").cloned().ok_or_else(|| format!("PNG export at frame {frame} has no base64 data"))
}

#[test]
fn landscape_camera() -> Result<(), String> {
    let mut doc = SceneDocument::create("view.kscene", 1280, 720).unwrap();
    doc.execute("render.set", json!({"width":96,"height":54})).unwrap();
    let id = doc.execute("material.new", json!({"name":"Clay","assign":false,"procedural":"river"})).unwrap()["material"].clone();
    doc.execute("material.assign", json!({"material":id,"objects":["Cube"]})).unwrap();
    let plain = png(&mut doc, 1)?;
    assert!(plain.as_str().is_some_and(|s| !s.is_empty()));
    doc.execute("render.set", json!({"landscape":true})).unwrap();
    let river = png(&mut doc, 1)?;
    assert_ne!(river, plain);
    doc.execute("material.set", json!({"material":id,"name":"Morning"})).unwrap();
    assert_eq!(river, png(&mut doc, 1)?);
    assert!(doc.execute("material.set", json!({"material":id,"procedural":"notASurface"})).is_err());
    assert!(doc.execute("render.set", json!({"landscape":"true"})).is_err());
    let mut reopened = SceneDocument::open("view.kscene", &doc.save_package().unwrap()).unwrap();
    let info = reopened.inspect().unwrap();
    assert_eq!(info["render"]["landscape"], true);
    assert!(info["materials"].as_array().unwrap().iter().any(|m| m["name"] == "Morning" && m["procedural"] == "river"));
    assert!(reopened.scene().images.is_empty());
    assert_ne!(png(&mut reopened, 24)?, river);
    assert_eq!(png(&mut reopened, 1)?, river);
    reopened.execute("material.set", json!({"material":"Morning","procedural":"masonry"})).unwrap();
    assert_ne!(png(&mut reopened, 1)?, river);
    reopened.execute("edit.undo", json!({})).unwrap();
    assert_eq!(png(&mut reopened, 1)?, river);
    let movie = reopened.execute("file.export", json!({"format":"mp4","start":1,"end":3,"samples":1})).unwrap();
    assert_eq!(movie["frames"], 3);
    assert_eq!(movie["mime"], "video/mp4");
    assert_eq!(png(&mut reopened, 1)?, river);
    reopened.execute("render.set", json!({"landscape":false})).unwrap();
    assert_eq!(png(&mut reopened, 1)?, plain);
    Ok(())
}

#[test]
fn a_cloud_material_is_saved_and_offered() -> Result<(), String> {
    let mut doc = SceneDocument::create("clouds.kscene", 1280, 720).unwrap();
    doc.execute("render.set", json!({"width":96,"height":54,"landscape":true})).unwrap();
    let painted = png(&mut doc, 1)?;
    doc.execute("material.new", json!({"name":"Cumulus","procedural":"cloud"})).unwrap();
    doc.execute("material.assign", json!({"material":"Cumulus","objects":["Cube"]})).unwrap();
    let modelled = png(&mut doc, 1)?;
    assert_ne!(painted, modelled);
    let mut reopened = SceneDocument::open("clouds.kscene", &doc.save_package().unwrap()).unwrap();
    let info = reopened.inspect().unwrap();
    assert!(info["materials"].as_array().unwrap().iter().any(|m| m["name"] == "Cumulus" && m["procedural"] == "cloud"));
    assert_eq!(modelled, png(&mut reopened, 1)?);
    Ok(())
}
