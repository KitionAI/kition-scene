//! Editing a scene end to end: commands build and change a scene, it saves to `.kscene`, reopens
//! from those bytes, and describes itself exactly as before (every object, mesh, modifier,
//! material, the animation and the render settings) and renders the same picture. The undo
//! history is left out of the comparison because a file does not keep it.
#![allow(clippy::unwrap_used, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params.clone()).unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

fn described(doc: &SceneDocument) -> Value {
    let mut value = doc.inspect().unwrap();
    let object = value.as_object_mut().unwrap();
    for history in ["canUndo", "canRedo", "undo", "redo"] {
        object.remove(history);
    }
    value
}

fn object<'a>(described: &'a Value, name: &str) -> &'a Value {
    described["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}"))
}

/// Saves, reopens from the saved bytes, and checks the reopened scene is the one saved.
fn saves_and_reopens(mut doc: SceneDocument) -> SceneDocument {
    let before = described(&doc);
    let picture = doc.render(0.0, 0.0, 0.25, 160, 90).unwrap();
    // Reopened as a person does: the file, and the view state the host keeps beside it.
    let mut reopened = doc.reopen("Table.kscene").unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());
    assert_eq!(described(&reopened), before);
    assert_eq!(reopened.render(0.0, 0.0, 0.25, 160, 90).unwrap(), picture);
    let again = reopened.reopen("Table.kscene").unwrap();
    assert_eq!(described(&again), before);
    reopened
}

/// A table: a top, two legs and a ball, the default cube gone.
fn table() -> SceneDocument {
    let mut doc = SceneDocument::create("Table.kscene", 640, 360).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addCube", json!({ "name": "Top", "location": [0, 0, 0.75], "scale": [1, 0.6, 0.04] }));
    run(&mut doc, "object.addCylinder", json!({ "name": "Leg 1", "radius": 0.04, "depth": 0.72, "vertices": 16, "location": [0.9, 0.5, 0.36] }));
    run(&mut doc, "object.addCylinder", json!({ "name": "Leg 2", "radius": 0.04, "depth": 0.72, "vertices": 16, "location": [-0.9, 0.5, 0.36] }));
    run(&mut doc, "object.addUvSphere", json!({ "name": "Ball", "location": [0, 0, 1.2] }));
    doc
}

#[test]
fn objects_and_their_transforms_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [0.2, 0, 1.3], "rotation": [0, 0, 30], "scale": [0.5, 0.5, 0.5] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Leg 2"], "rotation": [0, 8, 0] }));
    let reopened = saves_and_reopens(doc);
    let scene = described(&reopened);
    let names: Vec<&str> = scene["objects"].as_array().unwrap().iter().filter_map(|object| object["name"].as_str()).collect();
    assert!(!names.contains(&"Cube"), "{names:?}");
    let ball = object(&scene, "Ball");
    assert_eq!(ball["location"], json!([0.2, 0.0, 1.3]));
    assert_eq!(ball["rotation"], json!([0.0, 0.0, 30.0]));
    assert_eq!(ball["scale"], json!([0.5, 0.5, 0.5]));
}

#[test]
fn materials_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "material.set", json!({ "material": "Material", "name": "Wood", "baseColor": "#8b5a2b", "roughness": 0.6 }));
    run(&mut doc, "material.assign", json!({ "material": "Wood", "objects": ["Top", "Leg 1", "Leg 2"] }));
    run(&mut doc, "select.objects", json!({ "objects": "Ball" }));
    let glass = run(&mut doc, "material.new", json!({}));
    run(
        &mut doc,
        "material.set",
        json!({ "material": glass["material"], "name": "Glass", "baseColor": "#d8f0ff", "roughness": 0.05, "transmission": 1, "ior": 1.45 }),
    );
    let reopened = saves_and_reopens(doc);
    let scene = described(&reopened);
    let materials = scene["materials"].as_array().unwrap();
    let wood = materials.iter().find(|material| material["name"] == "Wood").unwrap();
    assert_eq!((wood["roughness"].clone(), wood["users"].clone()), (json!(0.6), json!(3)));
    let glass = materials.iter().find(|material| material["name"] == "Glass").unwrap();
    assert_eq!((glass["transmission"].clone(), glass["ior"].clone()), (json!(1.0), json!(1.45)));
    assert_eq!(object(&scene, "Ball")["material"], glass["id"]);
}

#[test]
fn modifier_stacks_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "modifier.add", json!({ "object": "Ball", "kind": "subdivision", "levels": 2 }));
    run(&mut doc, "modifier.add", json!({ "object": "Top", "kind": "bevel", "width": 0.02, "segments": 3 }));
    run(&mut doc, "modifier.set", json!({ "object": "Ball", "name": "Subdivision", "levels": 3 }));
    run(&mut doc, "modifier.add", json!({ "object": "Ball", "kind": "mirror" }));
    run(&mut doc, "modifier.move", json!({ "object": "Ball", "name": "Mirror", "to": 0 }));
    let reopened = saves_and_reopens(doc);
    let scene = described(&reopened);
    let stack: Vec<&str> =
        object(&scene, "Ball")["modifiers"].as_array().unwrap().iter().map(|modifier| modifier["name"].as_str().unwrap()).collect();
    assert_eq!(stack, ["Mirror", "Subdivision"]);
    assert_eq!(object(&scene, "Ball")["modifiers"][1]["levels"], 3);
    assert_eq!(object(&scene, "Top")["modifiers"][0]["name"], "Bevel");
}

#[test]
fn mesh_edits_survive_save_and_reopen() {
    let mut doc = table();
    let before = object(&described(&doc), "Top")["mesh"].clone();
    run(&mut doc, "select.objects", json!({ "objects": "Top" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.inset", json!({ "thickness": 0.05 }));
    run(&mut doc, "mesh.extrude", json!({ "distance": 0.1 }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let edited = object(&described(&doc), "Top")["mesh"].clone();
    assert_ne!(edited["faces"], before["faces"], "the edits changed nothing: {edited}");
    let reopened = saves_and_reopens(doc);
    assert_eq!(object(&described(&reopened), "Top")["mesh"], edited);
}

#[test]
fn keyframed_motion_survives_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "select.objects", json!({ "objects": "Ball" }));
    run(&mut doc, "animation.insertKey", json!({ "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [0, 0, 2.4] }));
    run(&mut doc, "animation.insertKey", json!({ "properties": ["location"], "frame": 24 }));
    run(&mut doc, "frame.set", json!({ "frame": 12 }));
    let reopened = saves_and_reopens(doc);
    let scene = described(&reopened);
    assert_eq!(object(&scene, "Ball")["animated"], json!(["location"]));
}

/// Mesh `name`'s vertex positions and faces, as the agent reads them: the description keeps only
/// their counts.
fn geometry(doc: &SceneDocument, name: &str) -> Value {
    let read = doc.agent_inspect().unwrap();
    let mesh = &object(&read, name)["mesh"];
    assert!(mesh["positions"].is_array(), "{name} lists no positions: {mesh}");
    json!({ "positions": mesh["positions"], "faces": mesh["faces"] })
}

/// What the UV editor shows of mesh `name`: every face's corners and texture coordinates, the
/// seams and the pinned vertices (the description says only whether the mesh has coordinates).
fn uv_map(doc: &mut SceneDocument, name: &str) -> Value {
    run(doc, "mode.set", json!({ "mode": "edit", "object": name }));
    let layout = run(doc, "uv.layout", json!({ "all": true }));
    run(doc, "mode.set", json!({ "mode": "object" }));
    let member = |key: &str| layout.get(key).cloned().unwrap_or_else(|| panic!("uv.layout gave no `{key}`: {layout}"));
    let faces: Vec<Value> = member("faces").as_array().unwrap().iter().map(|face| json!([face["vertices"], face["uvs"]])).collect();
    json!({ "hasUvs": member("hasUvs"), "faces": faces, "seams": member("seams"), "pinned": member("pinned") })
}

/// A picture of `width` × `height` pixels of one colour, as the base64 of its PNG bytes.
fn png_base64(width: u32, height: u32, rgba: [u8; 4]) -> String {
    use base64::prelude::*;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&rgba.repeat((width * height) as usize)).unwrap();
    BASE64_STANDARD.encode(bytes)
}

/// The vertex and face counts the description gives mesh `name`.
fn counts(scene: &Value, name: &str) -> (u64, u64) {
    let mesh = &object(scene, name)["mesh"];
    (mesh["vertices"].as_u64().unwrap(), mesh["faces"].as_u64().unwrap())
}

/// Adds a cube named `name` on a row behind the table, `x` metres along it, and edits it.
fn editing_cube(doc: &mut SceneDocument, name: &str, x: f64) {
    run(doc, "mode.set", json!({ "mode": "object" }));
    run(doc, "object.addCube", json!({ "name": name, "location": [x, 4, 1] }));
    run(doc, "mode.set", json!({ "mode": "edit", "object": name }));
}

#[test]
fn added_meshes_curves_lights_and_cameras_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "object.addPlane", json!({ "name": "Rug", "size": 1.5, "location": [0, 0, 0.001] }));
    run(&mut doc, "object.addCircle", json!({ "name": "Coaster", "vertices": 12, "radius": 0.05, "fill": "ngon", "location": [0.3, 0.2, 0.8] }));
    run(&mut doc, "object.addIcoSphere", json!({ "name": "Marble", "subdivisions": 1, "radius": 0.03, "location": [-0.3, 0.1, 0.82] }));
    run(
        &mut doc,
        "object.addCone",
        json!({ "name": "Shade", "vertices": 8, "radius1": 0.2, "radius2": 0.05, "depth": 0.3, "fill": "triangleFan", "location": [-0.6, -0.2, 1] }),
    );
    run(
        &mut doc,
        "object.addTorus",
        json!({ "name": "Ring", "majorSegments": 16, "minorSegments": 6, "majorRadius": 0.1, "minorRadius": 0.02, "location": [0.5, -0.2, 0.8] }),
    );
    run(&mut doc, "object.addGrid", json!({ "name": "Tiles", "xSubdivisions": 3, "ySubdivisions": 2, "size": 3, "location": [0, 0, -0.01] }));
    run(&mut doc, "object.addLight", json!({ "name": "Spot", "lightKind": "spot", "power": 250, "color": "#ffcc88", "location": [1, -1, 3] }));
    run(&mut doc, "object.addCamera", json!({ "name": "Side camera", "lens": 0.035, "location": [6, 0, 1], "rotation": [90, 0, 90] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Marker", "size": 0.5, "location": [0, 0, 2] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig", "location": [-2, -2, 0] }));
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Wire", "radius": 0.5, "location": [2, -2, 0] }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Hoop", "radius": 0.4, "location": [2, 2, 0] }));
    run(&mut doc, "object.addCurvePath", json!({ "name": "Track", "radius": 0.25, "location": [-2, 2, 0] }));
    run(&mut doc, "object.addText", json!({ "name": "Label", "text": "Kition", "fontSize": 0.25, "extrude": 0.02, "location": [0, -2, 0] }));
    run(
        &mut doc,
        "object.addLattice",
        json!({ "name": "Cage", "resolution": { "u": 3, "v": 3, "w": 2 }, "scale": [1, 1, 0.5], "location": [0, 2, 1] }),
    );
    let added = |scene: &Value| {
        assert_eq!(counts(scene, "Rug"), (4, 1));
        assert_eq!(counts(scene, "Coaster"), (12, 1));
        assert_eq!(counts(scene, "Marble"), (12, 20));
        assert_eq!(counts(scene, "Shade"), (18, 24));
        assert_eq!(counts(scene, "Ring"), (96, 96));
        assert_eq!(counts(scene, "Tiles"), (12, 6));
        let spot = object(scene, "Spot");
        assert_eq!(
            (spot["kind"].clone(), spot["light"]["lightKind"].clone(), spot["light"]["power"].clone()),
            (json!("light"), json!("spot"), json!(250.0))
        );
        assert_eq!(spot["location"], json!([1.0, -1.0, 3.0]));
        let camera = object(scene, "Side camera");
        assert_eq!((camera["kind"].clone(), camera["camera"]["lens"].clone()), (json!("camera"), json!(0.035)));
        assert_eq!(camera["rotation"], json!([90.0, 0.0, 90.0]));
        let marker = object(scene, "Marker");
        assert_eq!((marker["kind"].clone(), marker["size"].clone()), (json!("empty"), json!(0.5)));
        let rig = object(scene, "Rig");
        assert_eq!((rig["kind"].clone(), rig["armature"]["bones"][0]["name"].clone()), (json!("armature"), json!("Bone")));
        assert_eq!(rig["location"], json!([-2.0, -2.0, 0.0]));
        for (name, cyclic) in [("Wire", false), ("Hoop", true), ("Track", false)] {
            let curve = object(scene, name);
            assert_eq!(curve["kind"], "curve", "{name}");
            assert_eq!(curve["summary"][0]["cyclic"], cyclic, "{name}: {}", curve["summary"]);
        }
        assert_eq!(object(scene, "Wire")["summary"][0]["kind"], "bezier");
        let label = object(scene, "Label");
        assert_eq!((label["kind"].clone(), label["text"]["text"].clone()), (json!("text"), json!("Kition")));
        assert!((label["text"]["fontSize"].as_f64().unwrap() - 0.25).abs() < 1e-6, "{}", label["text"]);
        let cage = object(scene, "Cage");
        assert_eq!((cage["kind"].clone(), cage["lattice"]["resolution"].clone()), (json!("lattice"), json!({ "u": 3, "v": 3, "w": 2 })));
    };
    added(&described(&doc));
    let reopened = saves_and_reopens(doc);
    added(&described(&reopened));
}

#[test]
fn object_moves_parents_and_visibility_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "object.addCube", json!({ "name": "Crate", "location": [2, 0, 0.25], "scale": [2, 1, 0.5] }));
    run(&mut doc, "object.addPlane", json!({ "name": "Card", "location": [0, 2, 0] }));
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({ "object": "Card", "positions": [[1, 1, 0], [2, 1, 0], [2, 2, 0], [1, 2, 0]], "faces": [[0, 1, 2, 3]] }),
    );
    run(&mut doc, "object.addCube", json!({ "name": "Block A", "location": [0, -3, 0.5], "scale": [0.5, 0.5, 0.5] }));
    run(&mut doc, "object.addCube", json!({ "name": "Block B", "location": [1, -3, 0.5], "scale": [0.5, 0.5, 0.5] }));
    run(&mut doc, "object.addCamera", json!({ "name": "Top camera", "location": [0, 0, 10] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig", "location": [3, 0, 0] }));
    run(&mut doc, "object.addCylinder", json!({ "name": "Arm", "radius": 0.1, "depth": 1, "vertices": 8, "location": [3, 0, 0.5] }));
    run(&mut doc, "object.addText", json!({ "name": "Sign", "text": "Hi", "fontSize": 0.3, "location": [-3, 0, 0] }));

    run(&mut doc, "object.translate", json!({ "objects": ["Ball"], "offset": [0.5, 0, 0] }));
    run(&mut doc, "object.rotate", json!({ "objects": ["Leg 1"], "axis": "z", "angle": 45 }));
    run(&mut doc, "object.scale", json!({ "objects": ["Top"], "factor": [1.5, 1, 1] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": ["Crate"] }));
    run(&mut doc, "object.originToGeometry", json!({ "objects": ["Card"] }));
    run(&mut doc, "object.order", json!({ "object": "Ball", "index": 0 }));
    run(&mut doc, "object.rename", json!({ "object": "Leg 2", "name": "Back leg" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Ball"], "parent": "Crate" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Leg 1"], "parent": "Crate" }));
    assert!(object(&described(&doc), "Leg 1")["parent"].is_u64());
    run(&mut doc, "object.clearParent", json!({ "objects": ["Leg 1"] }));
    run(&mut doc, "object.hide", json!({ "objects": ["Back leg", "Card"] }));
    run(&mut doc, "object.reveal", json!({ "objects": ["Card"] }));
    run(&mut doc, "select.objects", json!({ "objects": ["Block B", "Block A"] }));
    run(&mut doc, "object.join", json!({}));
    run(&mut doc, "object.setCamera", json!({ "object": "Top camera" }));
    let facing = object(&described(&doc), "Top camera")["rotation"].clone();
    run(&mut doc, "object.lookAt", json!({ "object": "Top camera", "target": [1, 1, 0] }));
    run(&mut doc, "object.parentArmature", json!({ "objects": ["Arm"], "armature": "Rig", "weights": "automatic" }));
    run(&mut doc, "object.convertToMesh", json!({ "objects": ["Sign"] }));

    let changed = |scene: &Value| {
        let id = |name: &str| object(scene, name)["id"].clone();
        let names: Vec<&str> = scene["objects"].as_array().unwrap().iter().filter_map(|object| object["name"].as_str()).collect();
        assert_eq!(names.first(), Some(&"Ball"), "{names:?}");
        assert!(names.contains(&"Back leg") && !names.contains(&"Leg 2") && !names.contains(&"Block B"), "{names:?}");
        let ball = object(scene, "Ball");
        assert_eq!((ball["location"].clone(), ball["parent"].clone()), (json!([0.5, 0.0, 1.2]), id("Crate")));
        let leg = object(scene, "Leg 1");
        assert!((leg["rotation"][2].as_f64().unwrap() - 45.0).abs() < 1e-3, "{leg}");
        assert!(leg.get("parent").is_none(), "{leg}");
        assert_eq!(object(scene, "Top")["scale"], json!([1.5, 0.6, 0.04]));
        let crate_ = object(scene, "Crate");
        assert_eq!((crate_["scale"].clone(), crate_["dimensions"].clone()), (json!([1.0, 1.0, 1.0]), json!([4.0, 2.0, 1.0])));
        assert_eq!(object(scene, "Card")["location"], json!([1.5, 3.5, 0.0]));
        assert_eq!(object(scene, "Back leg")["hidden"], true);
        assert!(object(scene, "Card").get("hidden").is_none());
        assert_eq!(counts(scene, "Block A"), (16, 12));
        assert_eq!(scene["camera"], id("Top camera"));
        assert_ne!(object(scene, "Top camera")["rotation"], facing);
        let arm = object(scene, "Arm");
        assert_eq!((arm["parent"].clone(), arm["modifiers"][0]["kind"].clone()), (id("Rig"), json!("armature")));
        assert_eq!(arm["vertexGroups"][0]["name"], "Bone", "{arm}");
        let sign = object(scene, "Sign");
        assert_eq!(sign["kind"], "mesh");
        assert!(sign["mesh"]["faces"].as_u64().unwrap() > 0, "{sign}");
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn mesh_tool_results_survive_save_and_reopen() {
    let mut doc = table();
    editing_cube(&mut doc, "Plain", -3.0);
    let cube = geometry(&doc, "Plain");
    let mut edited: Vec<&str> = Vec::new();

    editing_cube(&mut doc, "Bevelled", 3.0);
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3] }));
    run(&mut doc, "mesh.bevel", json!({ "width": 0.2, "segments": 2 }));
    edited.push("Bevelled");

    editing_cube(&mut doc, "Subdivided", 6.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.subdivide", json!({}));
    edited.push("Subdivided");

    editing_cube(&mut doc, "Loop cut", 9.0);
    run(&mut doc, "mesh.loopCut", json!({ "edge": [0, 1], "cuts": 2 }));
    edited.push("Loop cut");

    editing_cube(&mut doc, "Merged", 12.0);
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3, 5, 7] }));
    run(&mut doc, "mesh.merge", json!({}));
    assert_eq!(counts(&described(&doc), "Merged").0, 5);
    edited.push("Merged");

    editing_cube(&mut doc, "Open", 15.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.deleteFaces", json!({}));
    assert_eq!(counts(&described(&doc), "Open"), (8, 5));
    edited.push("Open");

    editing_cube(&mut doc, "Clipped", 18.0);
    run(&mut doc, "mesh.select", json!({ "vertices": [7] }));
    run(&mut doc, "mesh.deleteVertices", json!({}));
    assert_eq!(counts(&described(&doc), "Clipped"), (7, 3));
    edited.push("Clipped");

    editing_cube(&mut doc, "Refilled", 21.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.deleteFaces", json!({}));
    assert_eq!(counts(&described(&doc), "Refilled"), (8, 5));
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3, 7] }));
    run(&mut doc, "mesh.fill", json!({ "vertices": [7, 3, 1] }));
    assert_eq!(counts(&described(&doc), "Refilled"), (8, 6));
    edited.push("Refilled");

    editing_cube(&mut doc, "Flipped", 24.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.flip", json!({}));
    edited.push("Flipped");

    editing_cube(&mut doc, "Recalculated", 27.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.flip", json!({}));
    assert_ne!(geometry(&doc, "Recalculated"), cube, "the flip changed nothing");
    run(&mut doc, "mesh.recalculateNormals", json!({}));
    assert_eq!(geometry(&doc, "Recalculated"), cube, "recalculating turns the flipped top back out");
    edited.push("Recalculated");

    editing_cube(&mut doc, "Raised", 30.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.translate", json!({ "offset": [0, 0, 0.5] }));
    assert_eq!(object(&described(&doc), "Raised")["dimensions"], json!([2.0, 2.0, 2.5]));
    edited.push("Raised");

    editing_cube(&mut doc, "Tapered", 33.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.scale", json!({ "factor": 0.5 }));
    edited.push("Tapered");

    editing_cube(&mut doc, "Twisted", 36.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.rotate", json!({ "axis": "z", "angle": 45 }));
    edited.push("Twisted");

    editing_cube(&mut doc, "Pyramid", 39.0);
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object": "Pyramid",
            "positions": [[-1, -1, -1], [1, -1, -1], [1, 1, -1], [-1, 1, -1], [0, 0, 1]],
            "faces": [[0, 3, 2, 1], [0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
        }),
    );
    assert_eq!(counts(&described(&doc), "Pyramid"), (5, 5));
    edited.push("Pyramid");

    editing_cube(&mut doc, "Extruded", 42.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5, 1] }));
    run(&mut doc, "mesh.extrudeIndividual", json!({ "distance": 0.5 }));
    assert_eq!(counts(&described(&doc), "Extruded"), (16, 14));
    edited.push("Extruded");

    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    run(&mut doc, "object.addGrid", json!({ "name": "Patch", "xSubdivisions": 2, "ySubdivisions": 2, "location": [45, 4, 1] }));
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Patch" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [4] }));
    run(&mut doc, "mesh.dissolveVertices", json!({}));
    assert_eq!(counts(&described(&doc), "Patch").0, 8);
    edited.push("Patch");

    editing_cube(&mut doc, "Dissolved edge", 48.0);
    run(&mut doc, "mesh.select", json!({ "vertices": [3, 7] }));
    run(&mut doc, "mesh.dissolveEdges", json!({}));
    assert_eq!(counts(&described(&doc), "Dissolved edge"), (6, 5));
    edited.push("Dissolved edge");

    editing_cube(&mut doc, "Dissolved faces", 51.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5, 1] }));
    run(&mut doc, "mesh.dissolveFaces", json!({}));
    assert_eq!(counts(&described(&doc), "Dissolved faces").1, 5);
    edited.push("Dissolved faces");

    // The open top's outline and the square cut from it, joined into one mesh and bridged.
    editing_cube(&mut doc, "Bridged", 54.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.separate", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    run(&mut doc, "object.translate", json!({ "objects": ["Bridged.001"], "offset": [0, 0, 1] }));
    run(&mut doc, "select.objects", json!({ "objects": ["Bridged.001", "Bridged"] }));
    run(&mut doc, "object.join", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Bridged" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3, 5, 7, 8, 9, 10, 11] }));
    assert_eq!(run(&mut doc, "mesh.bridge", json!({}))["faces"], 4);
    edited.push("Bridged");

    editing_cube(&mut doc, "Lidless", 57.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.separate", json!({ "name": "Lid" }));
    assert_eq!((counts(&described(&doc), "Lidless"), counts(&described(&doc), "Lid")), ((8, 5), (4, 1)));
    edited.extend(["Lidless", "Lid"]);

    editing_cube(&mut doc, "Bisected", 60.0);
    run(&mut doc, "mesh.bisect", json!({ "point": [0, 0, 0.3], "normal": [0, 0, 1], "clearOuter": true, "fill": true }));
    assert_eq!(counts(&described(&doc), "Bisected"), (8, 6));
    edited.push("Bisected");

    editing_cube(&mut doc, "Mirrored", 63.0);
    run(&mut doc, "mesh.symmetrize", json!({ "axis": "x" }));
    assert_eq!(counts(&described(&doc), "Mirrored"), (12, 10));
    edited.push("Mirrored");

    editing_cube(&mut doc, "Spun", 66.0);
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    run(&mut doc, "mesh.spin", json!({ "steps": 4, "angle": 90, "axis": [0, 1, 0], "center": [3, 0, 0] }));
    assert_eq!(counts(&described(&doc), "Spun").0, 8 + 4 * 4);
    edited.push("Spun");

    editing_cube(&mut doc, "Chamfered", 69.0);
    run(&mut doc, "mesh.bevelVertices", json!({ "width": 0.2 }));
    assert_eq!(counts(&described(&doc), "Chamfered"), (24, 14));
    edited.push("Chamfered");

    editing_cube(&mut doc, "Seamed", 72.0);
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3, 5, 7] }));
    run(&mut doc, "mesh.markSeam", json!({}));

    editing_cube(&mut doc, "Unseamed", 75.0);
    run(&mut doc, "mesh.markSeam", json!({}));
    run(&mut doc, "mesh.select", json!({ "vertices": [1, 3] }));
    run(&mut doc, "mesh.clearSeam", json!({}));

    // A cut straight across the top, seen from above.
    editing_cube(&mut doc, "Knifed", 0.0);
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "edit.selectAll", json!({ "action": "deselect" }));
    run(&mut doc, "mesh.knife", json!({ "points": [[-2, 4, 2], [2, 4, 2]] }));
    assert_eq!(counts(&described(&doc), "Knifed"), (10, 7));
    edited.push("Knifed");

    editing_cube(&mut doc, "Slid", 78.0);
    let ring = run(&mut doc, "mesh.loopCut", json!({ "edge": [0, 1] }))["vertices"].clone();
    run(&mut doc, "mesh.select", json!({ "vertices": ring }));
    let cut = geometry(&doc, "Slid");
    assert_eq!(run(&mut doc, "mesh.edgeSlide", json!({ "factor": 0.5 }))["moved"], 4);
    assert_ne!(geometry(&doc, "Slid"), cut, "the loop did not slide");
    edited.push("Slid");
    run(&mut doc, "mode.set", json!({ "mode": "object" }));

    let shapes: Vec<Value> = edited.iter().map(|name| geometry(&doc, name)).collect();
    for (name, shape) in edited.iter().zip(&shapes).filter(|(name, _)| **name != "Recalculated") {
        assert_ne!(*shape, cube, "{name} is still the plain cube");
    }
    let seams = [uv_map(&mut doc, "Seamed"), uv_map(&mut doc, "Unseamed")];
    assert_eq!(seams[0]["seams"].as_array().unwrap().len(), 4, "{}", seams[0]["seams"]);
    assert_eq!(seams[1]["seams"].as_array().unwrap().len(), 11, "{}", seams[1]["seams"]);
    let mut reopened = saves_and_reopens(doc);
    for (name, shape) in edited.iter().zip(&shapes) {
        assert_eq!(geometry(&reopened, name), *shape, "{name}");
    }
    assert_eq!([uv_map(&mut reopened, "Seamed"), uv_map(&mut reopened, "Unseamed")], seams);
}

#[test]
fn removed_and_applied_modifiers_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "modifier.add", json!({ "object": "Ball", "kind": "subdivision", "levels": 1 }));
    run(&mut doc, "modifier.add", json!({ "object": "Ball", "kind": "bevel", "width": 0.02 }));
    run(&mut doc, "modifier.remove", json!({ "object": "Ball", "name": "Bevel" }));
    run(&mut doc, "modifier.add", json!({ "object": "Top", "kind": "subdivision", "levels": 1 }));
    run(&mut doc, "modifier.apply", json!({ "object": "Top", "name": "Subdivision" }));
    run(&mut doc, "object.addPlane", json!({ "name": "Ground", "size": 2, "location": [0, -3, 0] }));
    run(&mut doc, "modifier.add", json!({ "object": "Ground", "kind": "displace", "strength": 0.2 }));
    let set = run(
        &mut doc,
        "modifier.setImage",
        json!({ "object": "Ground", "name": "Displace", "base64": png_base64(2, 2, [255, 255, 255, 255]), "imageName": "Bumps.png" }),
    );
    assert!(set["image"].as_str().unwrap().starts_with("kition-asset:"), "{set}");
    let changed = |scene: &Value| {
        let stack: Vec<&str> =
            object(scene, "Ball")["modifiers"].as_array().unwrap().iter().map(|modifier| modifier["name"].as_str().unwrap()).collect();
        assert_eq!(stack, ["Subdivision"]);
        let top = object(scene, "Top");
        assert!(top.get("modifiers").is_none(), "{top}");
        assert_eq!(counts(scene, "Top"), (26, 24), "the subdivision is in the mesh now");
        assert_eq!(object(scene, "Ground")["modifiers"][0]["image"], set["image"]);
        assert!(scene["images"].as_array().unwrap().iter().any(|image| image["asset"] == set["image"]), "{}", scene["images"]);
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn material_removal_deletion_and_textures_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "material.assign", json!({ "material": "Material", "objects": ["Top", "Leg 1", "Leg 2"] }));
    run(&mut doc, "material.clear", json!({ "objects": ["Leg 2"] }));
    run(&mut doc, "material.new", json!({ "name": "Spare", "assign": false }));
    run(&mut doc, "material.delete", json!({ "material": "Spare" }));
    run(&mut doc, "material.new", json!({ "name": "Paint", "assign": false }));
    run(&mut doc, "material.assign", json!({ "material": "Paint", "objects": ["Ball"] }));
    run(&mut doc, "material.delete", json!({ "material": "Paint", "force": true }));
    let colour =
        run(&mut doc, "material.setTexture", json!({ "material": "Material", "base64": png_base64(2, 2, [160, 110, 60, 255]), "name": "Grain.png" }));
    let normal = run(
        &mut doc,
        "material.setTexture",
        json!({ "material": "Material", "slot": "normal", "base64": png_base64(2, 2, [128, 128, 255, 255]), "name": "Bumps.png" }),
    );
    let changed = |scene: &Value| {
        let materials = scene["materials"].as_array().unwrap();
        let names: Vec<&str> = materials.iter().filter_map(|material| material["name"].as_str()).collect();
        assert_eq!(names, ["Material"]);
        let material = materials.iter().find(|material| material["name"] == "Material").unwrap();
        assert_eq!(material["users"], 2);
        assert_eq!((material["baseColorTexture"].clone(), material["normalTexture"].clone()), (colour["image"].clone(), normal["image"].clone()));
        assert_eq!(object(scene, "Top")["material"], material["id"]);
        assert!(object(scene, "Leg 2").get("material").is_none());
        assert!(object(scene, "Ball").get("material").is_none());
        assert_eq!(scene["images"].as_array().unwrap().len(), 2, "{}", scene["images"]);
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn lights_and_the_world_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "light.set", json!({ "object": "Light", "lightKind": "area", "color": "#ffd8a8", "power": 500, "radius": 0.5 }));
    run(&mut doc, "object.addLight", json!({ "name": "Spot", "lightKind": "spot", "location": [2, -2, 3] }));
    run(&mut doc, "light.set", json!({ "object": "Spot", "spotSize": 35, "power": 800 }));
    run(&mut doc, "world.set", json!({ "color": "#203040", "strength": 0.8 }));
    let sky = run(&mut doc, "world.setImage", json!({ "base64": png_base64(4, 2, [90, 140, 220, 255]), "name": "Sky.png", "rotation": 45 }));
    run(&mut doc, "render.set", json!({ "width": 32, "height": 18 }));
    let frames = json!({ "start": 1, "end": 2 });
    let rendered = run(&mut doc, "render.animation", frames.clone());
    let changed = |scene: &Value| {
        let light = &object(scene, "Light")["light"];
        assert_eq!((light["lightKind"].clone(), light["power"].clone(), light["radius"].clone()), (json!("area"), json!(500.0), json!(0.5)));
        let spot = &object(scene, "Spot")["light"];
        assert_eq!((spot["spotSize"].clone(), spot["power"].clone()), (json!(35.0), json!(800.0)));
        let world = &scene["world"];
        assert_eq!((world["image"].clone(), world["strength"].clone(), world["rotation"].clone()), (sky["image"].clone(), json!(0.8), json!(45.0)));
    };
    changed(&described(&doc));
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(run(&mut reopened, "render.animation", frames), rendered, "the reopened scene renders other frames");
}

#[test]
fn uv_maps_seams_and_pins_survive_save_and_reopen() {
    let mut doc = table();
    let names = ["Smart", "Boxed", "Rolled", "Wrapped", "Flat", "Reset", "Cleared", "Stitched", "Pinned"];
    for (index, name) in names.iter().enumerate() {
        run(&mut doc, "object.addCube", json!({ "name": name, "location": [3.0 * index as f64, 4, 1] }));
    }
    let plain = uv_map(&mut doc, "Smart");
    run(&mut doc, "uv.smartProject", json!({ "objects": ["Smart"], "angleLimit": 45, "margin": 0.05 }));
    run(&mut doc, "uv.cubeProject", json!({ "objects": ["Boxed"], "size": 1 }));
    run(&mut doc, "uv.cylinderProject", json!({ "objects": ["Rolled"] }));
    run(&mut doc, "uv.sphereProject", json!({ "objects": ["Wrapped"] }));
    run(&mut doc, "uv.planarProject", json!({ "objects": ["Flat"], "axis": "x", "size": 3 }));
    run(&mut doc, "uv.cubeProject", json!({ "objects": ["Reset"], "size": 1 }));
    let boxed = uv_map(&mut doc, "Reset");
    run(&mut doc, "uv.reset", json!({ "objects": ["Reset"] }));
    run(&mut doc, "uv.clear", json!({ "objects": ["Cleared"] }));
    // Every edge a seam, unwrapped into six islands; then two of them stitched along one edge.
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Stitched" }));
    run(&mut doc, "mesh.markSeam", json!({}));
    run(&mut doc, "uv.unwrap", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let apart = uv_map(&mut doc, "Stitched");
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Stitched" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [0, 1] }));
    assert_eq!(run(&mut doc, "uv.stitch", json!({}))["edges"], 1);
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Pinned" }));
    run(&mut doc, "mesh.select", json!({ "vertices": [0, 1] }));
    run(&mut doc, "uv.pin", json!({}));
    assert_eq!(run(&mut doc, "uv.layout", json!({ "all": true }))["pinned"], json!([0, 1]));
    run(&mut doc, "mesh.select", json!({ "vertices": [0] }));
    run(&mut doc, "uv.unpin", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));

    let maps: Vec<Value> = names.iter().map(|name| uv_map(&mut doc, name)).collect();
    for (name, map) in names.iter().zip(&maps).take(5) {
        assert_ne!(map["faces"], plain["faces"], "{name} kept the cube's own coordinates");
    }
    assert_ne!(maps[5]["faces"], boxed["faces"], "the reset changed nothing");
    assert_eq!((maps[6]["hasUvs"].clone(), object(&described(&doc), "Cleared")["mesh"]["uvs"].clone()), (json!(false), json!(false)));
    assert_ne!(maps[7]["faces"], apart["faces"], "the stitch moved nothing");
    assert_eq!(maps[8]["pinned"], json!([1]));
    let mut reopened = saves_and_reopens(doc);
    let again: Vec<Value> = names.iter().map(|name| uv_map(&mut reopened, name)).collect();
    for (name, (map, back)) in names.iter().zip(maps.iter().zip(&again)) {
        assert_eq!(back, map, "{name}");
    }
}
