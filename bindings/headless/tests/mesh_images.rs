//! An image on a mesh an agent writes itself, through the kits' MCP server's tools and the
//! `kition-scene` executable: two planes of one size with one image material, the second given its
//! shape again by `mesh.setGeometry`. With `faceUvs`, or after `uv.cubeProject`, its picture is the
//! first's; with neither, the answer and `scene_check` say the image shows as one colour.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kits::tools::CallOptions;
use serde_json::{Value, json};

/// The picture of a plane 2 m wide with an image on it, after `then` runs on it (`$plane`), the
/// steps' answers and the codes `scene_check` finds.
async fn pictured(then: Vec<Value>) -> (Vec<u8>, Vec<Value>, Vec<String>) {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    // An image with something to see: a picture of the starter scene.
    fx.ok("export", json!({ "to": "Image.png" })).await;
    let (details, _) = fx.inspect().await;
    let named = |name: &str| {
        let object = details["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap();
        object["id"].as_str().unwrap().to_owned()
    };
    let mut steps = vec![
        json!({ "command": "edit.delete", "params": { "ids": [named("Cube")] } }),
        json!({ "command": "object.transform", "params": { "ids": [named("Camera")], "location": [0, 0, 4], "rotation": [0, 0, 0] } }),
        json!({ "command": "material.new", "as": "paper", "params": { "name": "Paper" } }),
        json!({ "command": "material.setTexture", "params": { "id": "$paper", "path": "Image.png" } }),
        json!({ "command": "mesh.add", "as": "plane", "params": { "shape": "plane", "size": 2, "material": "$paper", "name": "Plane" } }),
    ];
    steps.extend(then);
    let ran = fx.ok("run", json!({ "steps": steps })).await;
    fx.ok("export", json!({ "to": "Plane.png", "options": { "engine": "fast" } })).await;
    let picture = std::fs::read(fx.workspace.join("Plane.png")).unwrap();
    let checked = fx.ok("check", json!({})).await;
    let codes = checked["diagnostics"].as_array().unwrap().iter().map(|found| found["code"].as_str().unwrap().to_owned()).collect();
    fx.shutdown().await;
    (picture, ran["completed"].as_array().unwrap().clone(), codes)
}

/// `mesh.setGeometry` of the same plane, its corners counted round, with `uvs` when given.
fn shaped(uvs: Option<Value>) -> Value {
    let mut params = json!({ "id": "$plane", "positions": [[-1, -1, 0], [1, -1, 0], [1, 1, 0], [-1, 1, 0]], "faces": [[0, 1, 2, 3]] });
    if let Some(uvs) = uvs {
        params["faceUvs"] = uvs;
    }
    json!({ "command": "mesh.setGeometry", "params": params })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mesh_given_its_coordinates_shows_the_image_as_the_made_one_does() {
    let given = shaped(Some(json!([[[0, 0], [1, 0], [1, 1], [0, 1]]])));
    let projected = json!({ "command": "uv.cubeProject", "params": { "ids": ["$plane"], "size": 2 } });
    let ((made, _, clean), (with, answers, also), (boxed, _, too), (without, told, found)) =
        tokio::join!(pictured(vec![]), pictured(vec![given]), pictured(vec![shaped(None), projected]), pictured(vec![shaped(None)]),);
    let missing = "scene.textureWithoutUvs".to_owned();
    assert!(!clean.contains(&missing) && !also.contains(&missing) && !too.contains(&missing), "{clean:?} {also:?} {too:?}");
    assert!(with == made, "with `faceUvs` the plane is the one mesh.add makes");
    assert!(boxed == made, "a box projection 2 m wide covers the plane once");
    let quiet = answers.last().unwrap();
    assert!(!quiet.to_string().contains("warning"), "{quiet}");
    // Without them the image is one colour, and both the answer and the check say so.
    assert!(without != made);
    let last = told.last().unwrap().to_string();
    assert!(last.contains("warning") && last.contains("faceUvs") && last.contains("uv.cubeProject"), "{last}");
    assert!(found.contains(&missing), "{found:?}");
}
