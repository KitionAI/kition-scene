//! Editing a scene end to end: commands build and change a scene, it saves to `.kscene`, reopens
//! from those bytes, and describes itself exactly as before (every object, mesh, modifier,
//! material, the animation and the render settings) and renders the same picture. The undo
//! history is left out of the comparison because a file does not keep it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::Mesh;
use kition_scene_model::glam::Vec3;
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

/// Mesh `name` as the scene stores it.
fn mesh<'a>(doc: &'a SceneDocument, name: &str) -> &'a Mesh {
    doc.scene().object_named(name).unwrap().mesh().unwrap()
}

/// Points in tenths of a millimetre and in order, to compare whatever order they were made in.
fn placed(points: impl IntoIterator<Item = [f64; 3]>) -> Vec<[i64; 3]> {
    let mut points: Vec<_> = points.into_iter().map(|point| point.map(|value| (value * 1e4).round() as i64)).collect();
    points.sort_unstable();
    points
}

/// The corners of a level square around the vertical axis, `reach` to each side and at height `z`.
fn square(reach: f64, z: f64) -> [[f64; 3]; 4] {
    [[-reach, -reach, z], [reach, -reach, z], [reach, reach, z], [-reach, reach, z]]
}

/// Checks that mesh `name` has these points and this many faces, every edge between two of them.
fn is_solid(doc: &SceneDocument, name: &str, points: &[&[[f64; 3]]], faces: usize) {
    let mesh = mesh(doc, name);
    assert_eq!(placed(mesh.positions.iter().map(|point| point.to_array().map(f64::from))), placed(points.concat()), "{name}");
    assert_eq!(mesh.faces.len(), faces, "{name}: {:?}", mesh.faces);
    let mut sides = std::collections::BTreeMap::new();
    for face in &mesh.faces {
        for (index, a) in face.iter().enumerate() {
            let b = &face[(index + 1) % face.len()];
            *sides.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    assert!(sides.values().all(|faces| *faces == 2), "{name} is open: {sides:?}");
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
    // The card stands where it did, half a metre to each side of its new origin, and the camera
    // looks at its target.
    let stands = |doc: &SceneDocument| {
        let card = mesh(doc, "Card").positions.iter().map(|point| point.to_array().map(f64::from));
        assert_eq!(placed(card), placed(square(0.5, 0.0)));
        let camera = doc.scene().object_named("Top camera").unwrap();
        let world = doc.scene().world_matrix(camera.id).unwrap();
        let (looks, target) = (world.transform_vector3(Vec3::NEG_Z), Vec3::new(1.0, 1.0, 0.0) - Vec3::Z * 10.0);
        assert!(looks.normalize().dot(target.normalize()) > 0.99999, "{looks}");
    };
    changed(&described(&doc));
    stands(&doc);
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    stands(&reopened);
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

    // Each edit made its own shape: the points where they belong, and no hole.
    let (floor, top) = (square(1.0, -1.0), square(1.0, 1.0));
    let ends = |x: f64, z: f64| [[x, -1.0, z], [x, 1.0, z]];
    let rounded = 0.8 + 0.2 * std::f64::consts::FRAC_1_SQRT_2;
    is_solid(&doc, "Bevelled", &[&floor, &ends(1.0, 1.0), &ends(-1.0, 0.8), &ends(-0.8, 1.0), &ends(-rounded, rounded)], 8);
    let middles = [[0.0, -1.0, 1.0], [0.0, 1.0, 1.0], [-1.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]];
    is_solid(&doc, "Subdivided", &[&floor, &top, &middles], 9);
    is_solid(&doc, "Loop cut", &[&floor, &top, &square(1.0, -1.0 / 3.0), &square(1.0, 1.0 / 3.0)], 14);
    is_solid(&doc, "Merged", &[&floor, &[[0.0, 0.0, 1.0]]], 5);
    is_solid(&doc, "Flipped", &[&floor, &top], 6);
    is_solid(&doc, "Raised", &[&floor, &square(1.0, 1.5)], 6);
    is_solid(&doc, "Tapered", &[&floor, &square(0.5, 1.0)], 6);
    let corner = std::f64::consts::SQRT_2;
    is_solid(&doc, "Twisted", &[&floor, &[[corner, 0.0, 1.0], [0.0, corner, 1.0], [-corner, 0.0, 1.0], [0.0, -corner, 1.0]]], 6);
    is_solid(&doc, "Bridged", &[&floor, &top, &square(1.0, 2.0)], 10);
    let bridged = mesh(&doc, "Bridged");
    for [a, b] in bridged.edges() {
        let along = bridged.positions[b as usize] - bridged.positions[a as usize];
        assert!(along.z == 0.0 || (along.x, along.y) == (0.0, 0.0), "a wall of the bridge is twisted: {along}");
    }
    let half_way = mesh(&doc, "Slid").positions.iter().map(|point| f64::from(point.z)).find(|z| z.abs() < 0.9).unwrap();
    assert!((half_way.abs() - 0.5).abs() < 1e-4, "the loop slid to {half_way}");
    is_solid(&doc, "Slid", &[&floor, &top, &square(1.0, half_way)], 10);
    // Only the top of the flipped cube looks the other way.
    let looks =
        |name: &str| mesh(&doc, name).faces.iter().map(|face| mesh(&doc, name).face_normal(face).to_array().map(f32::round)).collect::<Vec<_>>();
    let (outward, flipped) = (looks("Plain"), looks("Flipped"));
    let turned: Vec<usize> = (0..6).filter(|face| outward[*face] != flipped[*face]).collect();
    assert_eq!((turned, outward[5], flipped[5]), (vec![5], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]));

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
    assert_eq!(rendered["frames"], 2);
    assert!(sky["image"].as_str().unwrap().starts_with("kition-asset:"), "{sky}");
    // Colours are given as a screen shows them, and kept as light.
    let near = |color: &Value, want: [f64; 3]| {
        let got: Vec<f64> = color.as_array().unwrap().iter().map(|value| value.as_f64().unwrap()).collect();
        assert!(got.len() == 3 && got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1e-3), "{color} is not {want:?}");
    };
    let changed = |scene: &Value| {
        let light = &object(scene, "Light")["light"];
        assert_eq!((light["lightKind"].clone(), light["power"].clone(), light["radius"].clone()), (json!("area"), json!(500.0), json!(0.5)));
        let spot = &object(scene, "Spot")["light"];
        assert_eq!((spot["spotSize"].clone(), spot["power"].clone()), (json!(35.0), json!(800.0)));
        near(&light["color"], [1.0, 0.6867, 0.3916]);
        let world = &scene["world"];
        near(&world["color"], [0.0144, 0.0296, 0.0513]);
        assert!(scene["images"].as_array().unwrap().iter().any(|image| image["asset"] == sky["image"]), "{}", scene["images"]);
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
    // Where each projection puts the corners of a cube two metres wide: vertex 0 is the lowest
    // corner, and its number has 4 for the far side along X, 2 along Y and 1 along Z.
    type Corner = (usize, [f64; 2]);
    let laid = |map: &Value| -> Vec<Vec<Corner>> {
        let faces = map["faces"].as_array().unwrap().iter();
        let corner = |vertex: &Value, uv: &Value| (vertex.as_u64().unwrap() as usize, [uv[0].as_f64().unwrap(), uv[1].as_f64().unwrap()]);
        faces
            .map(|face| face[0].as_array().unwrap().iter().zip(face[1].as_array().unwrap()).map(|(vertex, uv)| corner(vertex, uv)).collect())
            .collect()
    };
    let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
    let side = |vertex: usize, bit: usize| if vertex & bit == 0 { -1.0 } else { 1.0 };
    for (name, map) in names.iter().zip(&maps).filter(|(name, _)| **name != "Cleared") {
        assert_eq!(map["hasUvs"], true, "{name}");
        assert_eq!(laid(map).iter().map(Vec::len).collect::<Vec<_>>(), [4; 6], "{name}");
    }
    let mut shortest = f64::INFINITY;
    let mut longest = 0.0_f64;
    for face in laid(&maps[0]) {
        for (index, (_, [u, v])) in face.iter().enumerate() {
            assert!((-1e-4..=1.0001).contains(u) && (-1e-4..=1.0001).contains(v), "Smart leaves the picture: {face:?}");
            let next = face[(index + 1) % 4].1;
            let length = (next[0] - u).hypot(next[1] - v);
            (shortest, longest) = (shortest.min(length), longest.max(length));
        }
    }
    assert!(shortest > 0.1 && longest - shortest < 1e-4, "Smart gives the sides of a cube {shortest} to {longest}");
    for face in laid(&maps[1]) {
        let mut corners: Vec<[i64; 2]> = face.iter().map(|(_, uv)| uv.map(|value| (value * 100.0).round() as i64)).collect();
        corners.sort_unstable();
        assert_eq!(corners, [[-50, -50], [-50, 150], [150, -50], [150, 150]], "Boxed");
    }
    for face in laid(&maps[2]) {
        assert!(face.iter().all(|(vertex, uv)| (uv[1] - (side(*vertex, 1) + 1.0) / 2.0).abs() < 1e-4), "Rolled: {face:?}");
        let around = face.iter().map(|(_, uv)| uv[0]);
        let width = around.clone().fold(f64::MIN, f64::max) - around.fold(f64::MAX, f64::min);
        let level = face.iter().all(|(vertex, _)| vertex & 1 == face[0].0 & 1);
        assert!(level || (width - 0.25).abs() < 1e-4, "Rolled gives a side {width} of the way round");
    }
    for (vertex, uv) in laid(&maps[3]).concat() {
        assert!((uv[1] - (0.5 + side(vertex, 1) * 0.195_913)).abs() < 1e-4, "Wrapped puts vertex {vertex} at {uv:?}");
    }
    for (vertex, uv) in laid(&maps[4]).concat() {
        assert!(same(uv, [side(vertex, 2) / 3.0 + 0.5, side(vertex, 1) / 3.0 + 0.5]), "Flat puts vertex {vertex} at {uv:?}");
    }
    for face in laid(&maps[5]) {
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(face.iter().zip(square).all(|((_, uv), corner)| same(*uv, corner)), "Reset: {face:?}");
    }
    // The two faces along the stitched edge: apart they have their own ends of it, now the same.
    let along = |map: &Value| -> Vec<Vec<[f64; 2]>> {
        let ends =
            |face: &Vec<Corner>| [0, 1].iter().filter_map(|end| face.iter().find(|(vertex, _)| vertex == end).map(|(_, uv)| *uv)).collect::<Vec<_>>();
        laid(map).iter().map(ends).filter(|ends| ends.len() == 2).collect()
    };
    let joined = |map: &Value| {
        let faces = along(map);
        assert_eq!(faces.len(), 2);
        faces[0].iter().zip(&faces[1]).all(|(one, other)| same(*one, *other))
    };
    assert!(!joined(&apart) && joined(&maps[7]), "stitched: {:?}", along(&maps[7]));
    assert_eq!(maps[8]["faces"], plain["faces"], "a pin moves nothing");
    assert_eq!((maps[6]["hasUvs"].clone(), object(&described(&doc), "Cleared")["mesh"]["uvs"].clone()), (json!(false), json!(false)));
    assert_ne!(maps[7]["faces"], apart["faces"], "the stitch moved nothing");
    assert_eq!(maps[8]["pinned"], json!([1]));
    let mut reopened = saves_and_reopens(doc);
    let again: Vec<Value> = names.iter().map(|name| uv_map(&mut reopened, name)).collect();
    for (name, (map, back)) in names.iter().zip(maps.iter().zip(&again)) {
        assert_eq!(back, map, "{name}");
    }
}

#[test]
fn keys_drivers_and_keying_sets_survive_save_and_reopen() {
    let mut doc = table();
    // Drivers first: the file keeps channels object by object, and Leg 1 comes before the ball.
    let top_z = json!({ "name": "h", "kind": "transform", "target": { "object": "Top" }, "channel": "location", "axis": 2 });
    run(&mut doc, "driver.add", json!({ "object": "Leg 1", "property": "location", "index": 2, "expression": "h + 0.5", "variables": [top_z] }));
    assert!((object(&described(&doc), "Leg 1")["location"][2].as_f64().unwrap() - 1.25).abs() < 1e-4);
    run(&mut doc, "driver.set", json!({ "object": "Leg 1", "property": "location", "index": 2, "expression": "h * 2" }));
    run(&mut doc, "driver.add", json!({ "object": "Leg 2", "property": "scale", "index": 0, "kind": "scripted", "expression": "1" }));
    assert_eq!(described(&doc)["animation"]["drivers"].as_array().unwrap().len(), 2);
    run(&mut doc, "driver.remove", json!({ "object": "Leg 2", "property": "scale", "index": 0 }));

    // The ball keyed at frames 1, 11 and 21 on its location and rotation.
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location", "rotation"] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [0, 0, 2], "rotation": [0, 0, 90] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location", "rotation"] }));
    run(&mut doc, "frame.set", json!({ "frame": 21 }));
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [1, 0, 1.2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location", "rotation"] }));
    let ball = object(&described(&doc), "Ball")["id"].clone();
    run(&mut doc, "animation.deleteKey", json!({ "objects": "Ball", "properties": ["location"], "frame": 11 }));
    run(&mut doc, "animation.clear", json!({ "objects": "Ball", "properties": ["rotation"] }));
    let constant = json!({ "objects": "Ball", "properties": ["location"], "interpolation": "constant", "frame": 1 });
    run(&mut doc, "animation.setInterpolation", constant);
    run(&mut doc, "graph.moveKey", json!({ "id": ball, "property": "location", "index": 2, "frame": 21, "toFrame": 25, "value": 3 }));
    run(&mut doc, "graph.setInterpolation", json!({ "id": ball, "property": "location", "index": 0, "frame": 21, "interpolation": "linear" }));
    run(&mut doc, "graph.deleteKey", json!({ "id": ball, "property": "location", "index": 1, "frame": 21 }));
    run(&mut doc, "frame.range", json!({ "start": 1, "end": 48, "fps": 30 }));

    run(&mut doc, "keyingSet.new", json!({ "name": "Lighting" }));
    run(&mut doc, "keyingSet.addPaths", json!({ "name": "Lighting", "objects": "Light", "properties": ["power", "color"] }));
    run(&mut doc, "keyingSet.addPaths", json!({ "name": "Lighting", "objects": ["Top"] }));
    run(&mut doc, "keyingSet.removePath", json!({ "name": "Lighting", "index": 0 }));
    run(&mut doc, "keyingSet.new", json!({ "name": "Spare" }));
    assert_eq!(described(&doc)["animation"]["keyingSets"]["active"], "Spare");
    run(&mut doc, "keyingSet.remove", json!({ "name": "Spare" }));
    assert!(described(&doc)["animation"]["keyingSets"]["active"].is_null(), "removing the active set leaves none active");
    run(&mut doc, "keyingSet.setActive", json!({ "name": "Lighting" }));
    // Between the keys the constant first keys hold.
    run(&mut doc, "frame.set", json!({ "frame": 13 }));

    let changed = |scene: &Value| {
        let animation = &scene["animation"];
        assert_eq!((animation["start"].clone(), animation["end"].clone(), animation["fps"].clone()), (json!(1), json!(48), json!(30.0)));
        let channel = |index: u64| {
            let channels = animation["channels"].as_array().unwrap();
            let found = channels.iter().find(|entry| entry["object"] == ball && entry["property"] == "location" && entry["index"] == index);
            found.unwrap_or_else(|| panic!("no location channel {index}: {channels:?}"))["keys"].clone()
        };
        let frames = |keys: &Value| keys.as_array().unwrap().iter().map(|key| key["frame"].as_f64().unwrap()).collect::<Vec<_>>();
        let (x, y, z) = (channel(0), channel(1), channel(2));
        assert_eq!(frames(&x), [1.0, 21.0]);
        assert_eq!((x[0]["interpolation"].clone(), x[1]["interpolation"].clone()), (json!("constant"), json!("linear")));
        assert_eq!(frames(&y), [1.0]);
        assert_eq!(frames(&z), [1.0, 25.0]);
        assert_eq!((z[0]["interpolation"].clone(), z[1]["interpolation"].clone()), (json!("constant"), json!("bezier")));
        assert_eq!(z[1]["value"], 3.0);
        let ball_now = object(scene, "Ball");
        assert_eq!(ball_now["animated"], json!(["location"]));
        let location: Vec<f64> = (0..3).map(|axis| ball_now["location"][axis].as_f64().unwrap()).collect();
        assert!(location[0].abs() < 1e-4 && location[1].abs() < 1e-4 && (location[2] - 1.2).abs() < 1e-4, "{location:?}");
        assert!((ball_now["rotation"][2].as_f64().unwrap() - 90.0).abs() < 1e-3, "clearing the keys kept the rotation: {ball_now}");

        let drivers = animation["drivers"].as_array().unwrap();
        assert_eq!(drivers.len(), 1, "{drivers:?}");
        let driver = &drivers[0];
        assert_eq!(driver["object"], object(scene, "Leg 1")["id"]);
        assert_eq!((driver["property"].clone(), driver["index"].clone()), (json!("location"), json!(2)));
        assert_eq!((driver["kind"].clone(), driver["expression"].clone()), (json!("scripted"), json!("h * 2")));
        let variable = &driver["variables"][0];
        assert_eq!((variable["name"].clone(), variable["kind"].clone(), variable["axis"].clone()), (json!("h"), json!("transform"), json!(2)));
        assert_eq!(variable["target"]["object"], object(scene, "Top")["id"]);
        assert!((driver["value"].as_f64().unwrap() - 1.5).abs() < 1e-4, "{driver}");
        assert!((object(scene, "Leg 1")["location"][2].as_f64().unwrap() - 1.5).abs() < 1e-4);

        let sets = &animation["keyingSets"];
        assert_eq!(sets["active"], "Lighting");
        let names: Vec<&str> = sets["sets"].as_array().unwrap().iter().map(|set| set["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Lighting"]);
        let paths = sets["sets"][0]["paths"].as_array().unwrap();
        let named: Vec<(&str, &str)> = paths.iter().map(|path| (path["name"].as_str().unwrap(), path["property"].as_str().unwrap())).collect();
        assert_eq!(named, [("Light", "color"), ("Top", "location"), ("Top", "rotation"), ("Top", "scale")]);
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn actions_and_nla_tracks_survive_save_and_reopen() {
    let mut doc = table();
    // The ball rises from 1.2 to 2 over frames 1 to 11, evenly.
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location"] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [0, 0, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location"] }));
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Ball", "interpolation": "linear" }));
    let ball = object(&described(&doc), "Ball")["id"].clone();
    assert_eq!(run(&mut doc, "action.new", json!({ "name": "Rise", "object": "Ball" }))["channels"], 3);
    run(&mut doc, "action.new", json!({ "name": "Spare" }));
    run(&mut doc, "action.rename", json!({ "name": "Spare", "to": "Idle" }));
    run(&mut doc, "action.new", json!({ "name": "Gone" }));
    run(&mut doc, "action.remove", json!({ "name": "Gone" }));
    run(&mut doc, "action.assign", json!({ "objects": "Top", "action": "Rise" }));

    // The ball's own keys become the action Lift, played by a strip on its first track.
    run(&mut doc, "nla.pushDown", json!({ "object": "Ball", "name": "Lift" }));
    assert!(object(&described(&doc), "Ball").get("animated").is_none(), "push down takes the ball's own keys");
    assert_eq!(run(&mut doc, "nla.addTrack", json!({ "object": "Ball", "name": "Extra" }))["track"], 1);
    run(&mut doc, "nla.addStrip", json!({ "object": "Ball", "action": "Rise", "track": 1, "start": 21 }));
    run(&mut doc, "nla.setTrack", json!({ "object": "Ball", "track": 1, "name": "Upper", "muted": true }));
    assert_eq!(run(&mut doc, "nla.addTrack", json!({ "object": "Ball", "name": "Scratch" }))["track"], 2);
    run(&mut doc, "nla.addStrip", json!({ "object": "Ball", "action": "Rise", "track": 2, "start": 41 }));
    run(&mut doc, "nla.removeStrip", json!({ "object": "Ball", "track": 2, "strip": 0 }));
    let scratch = object(&described(&doc), "Ball")["nla"]["tracks"][2].clone();
    assert_eq!((scratch["name"].clone(), scratch["strips"].clone()), (json!("Scratch"), json!([])));
    run(&mut doc, "nla.removeTrack", json!({ "object": "Ball", "track": 2 }));
    run(&mut doc, "nla.setAction", json!({ "object": "Ball", "blend": "add", "influence": 0.5, "extrapolation": "holdForward" }));

    // Tweaking the first strip: a key set at frame 6 goes into Lift.
    run(&mut doc, "nla.tweak", json!({ "object": "Ball", "track": 0, "strip": 0 }));
    let tweaking = described(&doc);
    assert_eq!(object(&tweaking, "Ball")["nla"]["tweak"]["track"], 0);
    assert_eq!(object(&tweaking, "Ball")["animated"], json!(["location"]), "Lift's keys are the ball's own while tweaking");
    run(&mut doc, "frame.set", json!({ "frame": 6 }));
    run(&mut doc, "object.transform", json!({ "objects": ["Ball"], "location": [0, 0, 5] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Ball", "properties": ["location"] }));
    // Lift's keys, which the description lists only while they are tweaked.
    let own_keys = |scene: &Value| -> Vec<Value> {
        scene["animation"]["channels"].as_array().unwrap().iter().filter(|channel| channel["object"] == ball).cloned().collect()
    };
    let lift = own_keys(&described(&doc));
    assert_eq!(lift.len(), 3, "{lift:?}");
    let frames: Vec<f64> = lift[2]["keys"].as_array().unwrap().iter().map(|key| key["frame"].as_f64().unwrap()).collect();
    assert_eq!(frames, [1.0, 6.0, 11.0]);
    run(&mut doc, "nla.tweakExit", json!({ "object": "Ball" }));

    let changed = |scene: &Value| {
        let actions = scene["animation"]["actions"].as_array().unwrap();
        let names: Vec<&str> = actions.iter().map(|action| action["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Rise", "Idle", "Lift"]);
        for played in [&actions[0], &actions[2]] {
            assert_eq!((played["channels"].clone(), played["range"].clone()), (json!(3), json!([1.0, 11.0])), "{played}");
        }
        assert_eq!(actions[1]["channels"], 0);
        assert_eq!(object(scene, "Top")["animated"], json!(["location"]));
        let ball_now = object(scene, "Ball");
        assert!(ball_now.get("animated").is_none(), "{ball_now}");
        let nla = &ball_now["nla"];
        assert!(nla["tweak"].is_null(), "{nla}");
        assert_eq!(nla["action"], json!({ "blend": "add", "influence": 0.5, "extrapolation": "holdForward" }));
        let tracks = nla["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 2, "{nla}");
        let (lower, upper) = (&tracks[0], &tracks[1]);
        assert_eq!((lower["name"].clone(), lower["muted"].clone()), (json!("NlaTrack"), json!(false)));
        let strip = &lower["strips"][0];
        assert_eq!((strip["action"].clone(), strip["start"].clone(), strip["end"].clone()), (json!("Lift"), json!(1.0), json!(11.0)));
        assert_eq!((upper["name"].clone(), upper["muted"].clone()), (json!("Upper"), json!(true)));
        let strip = &upper["strips"][0];
        assert_eq!((strip["action"].clone(), strip["start"].clone(), strip["end"].clone()), (json!("Rise"), json!(21.0), json!(31.0)));
        let height = |name: &str| object(scene, name)["location"][2].as_f64().unwrap();
        assert!((height("Ball") - 5.0).abs() < 1e-4, "the key set through the strip plays from Lift");
        assert!((height("Top") - 1.6).abs() < 1e-4, "the top plays Rise's keys");
    };
    changed(&described(&doc));
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    // The actions' own keys, which the description leaves out: Rise plays on another object, and
    // tweaking the strip again lists Lift's keys as they were.
    run(&mut reopened, "action.assign", json!({ "objects": "Leg 2", "action": "Rise" }));
    let leg = object(&described(&reopened), "Leg 2")["location"].clone();
    assert!(leg[0].as_f64().unwrap().abs() < 1e-4 && (leg[2].as_f64().unwrap() - 1.6).abs() < 1e-4, "{leg}");
    run(&mut reopened, "nla.tweak", json!({ "object": "Ball", "track": 0, "strip": 0 }));
    assert_eq!(own_keys(&described(&reopened)), lift);
    // Near an end the even rise is not where a smooth one is (1.283).
    run(&mut reopened, "frame.set", json!({ "frame": 3 }));
    let height = object(&described(&reopened), "Top")["location"][2].as_f64().unwrap();
    assert!((height - 1.36).abs() < 1e-4, "the top rises evenly, not to {height}");
}

#[test]
fn bones_poses_vertex_groups_shape_keys_and_constraints_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [3, 2, 1] }));
    run(&mut doc, "object.addCube", json!({ "name": "Crate", "location": [0, -2, 0.5], "scale": [0.5, 0.5, 0.5] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig", "location": [-2, -2, 0] }));

    // Vertex groups and shape keys on the top, first because the file lists animation channels in
    // the scene's object order: weights set and taken out, a group removed, a key removed, offsets
    // moved, a key renamed with its value set and keyed.
    run(&mut doc, "vertexGroup.add", json!({ "object": "Top", "name": "Front" }));
    run(&mut doc, "vertexGroup.add", json!({ "object": "Top", "name": "Spare" }));
    run(&mut doc, "vertexGroup.remove", json!({ "object": "Top", "name": "Spare" }));
    run(&mut doc, "vertexGroup.assign", json!({ "object": "Top", "name": "Front", "vertices": [0, 1, 2, 3], "weight": 0.5 }));
    run(&mut doc, "vertexGroup.unassign", json!({ "object": "Top", "name": "Front", "vertices": [3] }));
    run(&mut doc, "shapeKey.add", json!({ "object": "Top", "name": "Raised" }));
    run(&mut doc, "shapeKey.add", json!({ "object": "Top", "name": "Spare" }));
    run(&mut doc, "shapeKey.remove", json!({ "object": "Top", "name": "Spare" }));
    run(&mut doc, "shapeKey.offset", json!({ "object": "Top", "name": "Raised", "offset": [0, 0, 1], "vertices": [4, 5, 6, 7] }));
    run(&mut doc, "shapeKey.set", json!({ "object": "Top", "name": "Raised", "value": 0.5, "rename": "Lift" }));
    run(&mut doc, "shapeKey.insertKey", json!({ "object": "Top", "name": "Lift", "frame": 1 }));

    // Bones: one added under the first, one extruded from it, then renamed, rolled and kept from deforming.
    run(&mut doc, "mode.armature", json!({ "object": "Rig" }));
    run(&mut doc, "bone.add", json!({ "name": "Arm", "head": [0.5, 0, 0], "tail": [1.5, 0, 0], "parent": "Bone" }));
    run(&mut doc, "bone.select", json!({ "bones": "Bone" }));
    assert_eq!(run(&mut doc, "bone.extrude", json!({ "length": 0.5 }))["bones"], json!(["Bone.001"]));
    run(&mut doc, "bone.set", json!({ "bone": "Bone.001", "name": "Neck", "roll": 30, "deform": false }));

    // A pose on one bone, a pose set and cleared on another, and the posed bone keyed on frame 1;
    // its rotation's extra key on frame 10 is deleted again.
    run(&mut doc, "mode.pose", json!({ "object": "Rig", "on": true }));
    run(&mut doc, "pose.set", json!({ "bones": "Arm", "location": [0, 0.2, 0], "rotation": [0, 0, 45], "scale": [1, 2, 1] }));
    run(&mut doc, "pose.set", json!({ "bones": "Neck", "rotation": [10, 0, 0] }));
    assert_eq!(object(&described(&doc), "Rig")["armature"]["bones"][2]["pose"]["rotation"], json!([10.0, 0.0, 0.0]));
    run(&mut doc, "pose.clear", json!({ "bones": "Neck" }));
    let arm_keys = |doc: &SceneDocument| {
        let scene = described(doc);
        let channels = scene["animation"]["channels"].as_array().unwrap();
        channels.iter().filter(|channel| channel["path"] == "Arm").map(|channel| channel["keys"].as_array().unwrap().len()).sum::<usize>()
    };
    run(&mut doc, "pose.insertKey", json!({ "bones": "Arm", "properties": ["location", "rotation", "scale"], "frame": 1 }));
    run(&mut doc, "pose.insertKey", json!({ "bones": "Arm", "properties": ["rotation"], "frame": 10 }));
    assert_eq!(arm_keys(&doc), 12);
    run(&mut doc, "pose.deleteKey", json!({ "bones": "Arm", "properties": ["rotation"], "frame": 10 }));
    assert_eq!(arm_keys(&doc), 9);
    run(&mut doc, "mode.pose", json!({ "object": "Rig", "on": false }));

    // Constraints: on the ball a damped track (changed) and a copy of the goal's X (moved first), a
    // third one removed; Child Of on both legs, the goal then raised a metre: one leg's inverse set
    // again, the other's cleared; a copy of the goal's X applied to the crate.
    run(&mut doc, "constraint.add", json!({ "object": "Ball", "kind": "dampedTrack", "target": "Goal" }));
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Ball", "kind": "copyLocation", "target": "Goal", "rename": "Follow", "axes": { "x": true, "y": false, "z": false } }),
    );
    run(&mut doc, "constraint.add", json!({ "object": "Ball", "kind": "limitRotation", "rename": "Spare" }));
    run(&mut doc, "constraint.set", json!({ "object": "Ball", "name": "Damped Track", "influence": 0.5, "trackAxis": "-z" }));
    run(&mut doc, "constraint.remove", json!({ "object": "Ball", "name": "Spare" }));
    run(&mut doc, "constraint.move", json!({ "object": "Ball", "name": "Follow", "to": 0 }));
    run(&mut doc, "constraint.add", json!({ "object": "Leg 1", "kind": "childOf", "target": "Goal" }));
    run(&mut doc, "constraint.add", json!({ "object": "Leg 2", "kind": "childOf", "target": "Goal" }));
    run(&mut doc, "object.transform", json!({ "objects": ["Goal"], "location": [3, 2, 2] }));
    let near = |at: &Value, want: [f64; 3]| {
        let got: Vec<f64> = at.as_array().unwrap().iter().map(|value| value.as_f64().unwrap()).collect();
        assert!(got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1e-4), "{at} is not {want:?}");
    };
    near(&object(&described(&doc), "Leg 2")["worldLocation"], [-0.9, 0.5, 1.36]);
    run(&mut doc, "constraint.setInverse", json!({ "object": "Leg 2", "name": "Child Of" }));
    run(&mut doc, "constraint.clearInverse", json!({ "object": "Leg 1", "name": "Child Of" }));
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Crate", "kind": "copyLocation", "target": "Goal", "axes": { "x": true, "y": false, "z": false } }),
    );
    run(&mut doc, "constraint.apply", json!({ "object": "Crate", "name": "Copy Location" }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));

    let changed = |scene: &Value| {
        let bones = object(scene, "Rig")["armature"]["bones"].as_array().unwrap();
        let names: Vec<&str> = bones.iter().map(|bone| bone["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Bone", "Arm", "Neck"]);
        let arm = &bones[1];
        assert_eq!((arm["head"].clone(), arm["tail"].clone()), (json!([0.5, 0.0, 0.0]), json!([1.5, 0.0, 0.0])));
        assert_eq!((arm["parent"].clone(), arm["connected"].clone()), (json!("Bone"), json!(false)));
        let posed = json!({
            "location": [0.0, 0.2, 0.0], "rotation": [0.0, 0.0, 45.0], "scale": [1.0, 2.0, 1.0],
            "shearXy": 0.0, "shearXz": 0.0, "shearYz": 0.0
        });
        assert_eq!(arm["pose"], posed);
        let neck = &bones[2];
        assert_eq!((neck["head"].clone(), neck["tail"].clone()), (json!([0.0, 0.0, 1.0]), json!([0.0, 0.0, 1.5])));
        assert_eq!((neck["parent"].clone(), neck["connected"].clone()), (json!("Bone"), json!(true)));
        assert_eq!((neck["roll"].clone(), neck["deform"].clone()), (json!(30.0), json!(false)));
        let rest = json!({
            "location": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0],
            "shearXy": 0.0, "shearXz": 0.0, "shearYz": 0.0
        });
        assert_eq!(neck["pose"], rest);
        let channels = scene["animation"]["channels"].as_array().unwrap();
        let keyed: Vec<&Value> = channels.iter().filter(|channel| channel["path"] == "Arm").collect();
        assert_eq!(keyed.len(), 9, "{}", scene["animation"]["channels"]);
        for channel in &keyed {
            assert_eq!(channel["keys"].as_array().unwrap().len(), 1, "{channel}");
            assert_eq!(channel["keys"][0]["frame"], 1.0, "{channel}");
        }
        let turn = keyed.iter().find(|channel| channel["property"] == "boneRotation" && channel["index"] == 2).unwrap();
        assert_eq!(turn["keys"][0]["value"], 45.0);
        let top = object(scene, "Top");
        assert_eq!(top["vertexGroups"], json!([{ "name": "Front", "vertices": 3 }]));
        assert_eq!(top["shapeKeys"], json!([{ "name": "Lift", "value": 0.5 }]));
        let lift = channels.iter().find(|channel| channel["property"] == "shapeKey").unwrap();
        assert_eq!((lift["path"].clone(), lift["object"].clone(), lift["keys"][0]["value"].clone()), (json!("Lift"), top["id"].clone(), json!(0.5)));
        let ball = object(scene, "Ball");
        let stack: Vec<(&str, &str)> =
            ball["constraints"].as_array().unwrap().iter().map(|item| (item["name"].as_str().unwrap(), item["kind"].as_str().unwrap())).collect();
        assert_eq!(stack, [("Follow", "copyLocation"), ("Damped Track", "dampedTrack")]);
        assert_eq!((ball["constraints"][1]["influence"].clone(), ball["constraints"][1]["trackAxis"].clone()), (json!(0.5), json!("-z")));
        near(&ball["worldLocation"], [3.0, 0.0, 1.2]);
        for leg in ["Leg 1", "Leg 2"] {
            let constraints = object(scene, leg)["constraints"].as_array().unwrap();
            assert_eq!(constraints.len(), 1, "{leg}");
            assert_eq!(
                (constraints[0]["kind"].clone(), constraints[0]["target"]["object"].clone()),
                (json!("childOf"), object(scene, "Goal")["id"].clone())
            );
        }
        near(&object(scene, "Leg 1")["worldLocation"], [3.9, 2.5, 2.36]);
        near(&object(scene, "Leg 2")["worldLocation"], [-0.9, 0.5, 0.36]);
        let crate_ = object(scene, "Crate");
        assert!(crate_.get("constraints").is_none(), "{crate_}");
        near(&crate_["location"], [3.0, -2.0, 0.5]);
    };
    // What the description leaves out: the group's weights and the key's offsets.
    let stored = |doc: &SceneDocument| {
        let mesh = doc.scene().object_named("Top").unwrap().mesh().unwrap();
        let weights = mesh.groups.iter().find(|group| group.name == "Front").unwrap().weights.clone();
        let lift = mesh.shape_keys.iter().find(|key| key.name == "Lift").unwrap();
        (weights, lift.offsets.iter().map(|offset| offset.to_array()).collect::<Vec<_>>())
    };
    changed(&described(&doc));
    let data = stored(&doc);
    assert_eq!(data.0, [0.5, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!((data.1.len(), data.1[0], data.1[4], data.1[7]), (8, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]));
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(stored(&reopened), data);
    // Both legs still hang on the goal, each from where its inverse put it.
    run(&mut reopened, "object.transform", json!({ "objects": ["Goal"], "location": [3, 2, 3] }));
    let raised = described(&reopened);
    near(&object(&raised, "Leg 1")["worldLocation"], [3.9, 2.5, 3.36]);
    near(&object(&raised, "Leg 2")["worldLocation"], [-0.9, 0.5, 1.36]);
}

#[test]
fn curves_texts_and_lattices_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Wire", "location": [2, -2, 0] }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Hoop", "radius": 0.5, "location": [2, 2, 0] }));
    run(&mut doc, "object.addCurvePath", json!({ "name": "Track", "location": [-2, 2, 0] }));
    run(&mut doc, "object.addText", json!({ "name": "Label", "text": "Kition", "location": [0, -2, 0] }));
    run(&mut doc, "object.addLattice", json!({ "name": "Cage", "location": [0, 2, 1] }));

    // Settings and splines set by name, in object mode.
    run(
        &mut doc,
        "curve.setSplines",
        json!({ "object": "Track", "splines": [{ "kind": "poly", "points": [{ "co": [0, 0, 0] }, { "co": [1, 0, 0] }, { "co": [1, 1, 0] }] }] }),
    );
    run(
        &mut doc,
        "curve.set",
        json!({
            "object": "Hoop",
            "bevelDepth": 0.25,
            "bevelResolution": 2,
            "extrude": 0.5,
            "fillMode": "half",
            "fillCaps": true,
            "resolution": 8,
            "taperRadius": "multiply",
            "bevelObject": "Track",
        }),
    );
    run(
        &mut doc,
        "text.set",
        json!({
            "object": "Label",
            "fontSize": 0.5,
            "extrude": 0.125,
            "align": "center",
            "lineSpacing": 1.5,
            "characterSpacing": 1.25,
            "offsetX": 0.25,
            "shear": 0.25,
            "followCurve": "Track",
        }),
    );

    // The Bezier curve's points in curve edit mode.
    let wire_points = |doc: &SceneDocument| object(&described(doc), "Wire")["curve"]["splines"][0]["points"].clone();
    run(&mut doc, "select.objects", json!({ "objects": "Wire" }));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "curve.select", json!({ "points": [1] }));
    run(&mut doc, "curve.extrude", json!({ "offset": [0.5, 0, 0] }));
    assert_eq!(wire_points(&doc).as_array().unwrap().len(), 3);
    assert_eq!(wire_points(&doc)[2]["co"], json!([1.5, 0.0, 0.0]));
    run(&mut doc, "curve.translate", json!({ "offset": [0, 0.5, 0] }));
    assert_eq!(wire_points(&doc)[2]["co"], json!([1.5, 0.5, 0.0]));
    run(&mut doc, "curve.select", json!({ "points": [0, 1, 2] }));
    run(&mut doc, "curve.subdivide", json!({}));
    assert_eq!(wire_points(&doc).as_array().unwrap().len(), 5);
    run(&mut doc, "curve.select", json!({ "points": [0, 1] }));
    run(&mut doc, "curve.setHandleType", json!({ "kind": "vector" }));
    run(&mut doc, "curve.toggleCyclic", json!({}));
    run(&mut doc, "curve.select", json!({ "points": [3] }));
    run(&mut doc, "curve.deletePoints", json!({}));
    run(&mut doc, "mode.shape", json!({}));

    // The text typed into in text edit mode.
    run(&mut doc, "select.objects", json!({ "objects": "Label" }));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "text.caret", json!({ "place": "start" }));
    run(&mut doc, "text.insert", json!({ "text": "My " }));
    assert_eq!(object(&described(&doc), "Label")["text"]["text"], "My Kition");
    run(&mut doc, "text.caret", json!({ "place": "end" }));
    run(&mut doc, "text.delete", json!({ "count": 3 }));
    run(&mut doc, "mode.shape", json!({}));

    // The lattice resized and its points moved, by index and as the edit mode's selection.
    run(&mut doc, "lattice.set", json!({ "object": "Cage", "resolution": { "u": 3, "v": 2, "w": 2 }, "interpolation": "linear" }));
    run(&mut doc, "lattice.movePoints", json!({ "object": "Cage", "points": [0, 11], "offset": [0, 0, 0.25] }));
    run(&mut doc, "select.objects", json!({ "objects": "Cage" }));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "lattice.select", json!({ "points": [5] }));
    run(&mut doc, "lattice.movePoints", json!({ "offset": [0.25, 0, 0] }));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));

    let changed = |scene: &Value| {
        assert_eq!(scene["mode"]["mode"], "object");
        let id = |name: &str| object(scene, name)["id"].clone();
        let hoop = &object(scene, "Hoop")["curve"];
        assert_eq!((hoop["bevelDepth"].clone(), hoop["bevelResolution"].clone(), hoop["extrude"].clone()), (json!(0.25), json!(2), json!(0.5)));
        assert_eq!((hoop["fillMode"].clone(), hoop["taperRadius"].clone()), (json!("half"), json!("multiply")));
        assert_eq!(hoop["fillCaps"], true);
        assert_eq!((hoop["resolution"].clone(), hoop["splines"][0]["resolution"].clone()), (json!(8), json!(8)));
        assert_eq!(hoop["bevelObject"], id("Track"));
        let track = object(scene, "Track");
        assert_eq!(track["summary"], json!([{ "kind": "poly", "points": 3, "cyclic": false }]));
        assert_eq!(track["curve"]["splines"][0]["points"][2]["co"], json!([1.0, 1.0, 0.0]));
        let wire = object(scene, "Wire");
        assert_eq!(wire["summary"], json!([{ "kind": "bezier", "points": 4, "cyclic": true }]));
        let points = &wire["curve"]["splines"][0]["points"];
        assert_eq!((points[0]["co"].clone(), points[3]["co"].clone()), (json!([-1.0, 0.0, 0.0]), json!([1.5, 0.5, 0.0])));
        for (index, side) in [(0_usize, "leftKind"), (0, "rightKind"), (1, "leftKind"), (1, "rightKind")] {
            assert_eq!(points[index][side], "vector", "point {index} {side}: {points}");
        }
        assert_eq!(wire["curve"]["splines"][0]["cyclic"], true);
        let label = &object(scene, "Label")["text"];
        assert_eq!(label["text"], "My Kit");
        assert_eq!((label["fontSize"].clone(), label["extrude"].clone(), label["align"].clone()), (json!(0.5), json!(0.125), json!("center")));
        assert_eq!((label["lineSpacing"].clone(), label["characterSpacing"].clone()), (json!(1.5), json!(1.25)));
        assert_eq!((label["offsetX"].clone(), label["shear"].clone()), (json!(0.25), json!(0.25)));
        assert_eq!(label["followCurve"], id("Track"));
        let cage = &object(scene, "Cage")["lattice"];
        assert_eq!((cage["resolution"].clone(), cage["interpolation"].clone()), (json!({ "u": 3, "v": 2, "w": 2 }), json!("linear")));
        assert_eq!((cage["pointCount"].clone(), cage["moved"].clone()), (json!(12), json!([0, 5, 11])));
        let at = |index: usize| cage["points"][index].clone();
        assert_eq!((at(0), at(5), at(11)), (json!([-0.5, -0.5, -0.25]), json!([0.75, 0.5, -0.5]), json!([0.5, 0.5, 0.75])));
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn hair_systems_and_grooming_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "particle.add", json!({ "object": "Ball", "name": "Spare" }));
    run(&mut doc, "particle.add", json!({ "object": "Ball", "name": "Fur", "kind": "hair", "hairLength": 1, "count": 400 }));
    run(&mut doc, "particle.add", json!({ "object": "Ball", "name": "Stubble", "kind": "hair", "hairLength": 0.5, "count": 100 }));
    run(&mut doc, "particle.add", json!({ "object": "Ball", "name": "Combed", "kind": "hair", "hairLength": 0.5, "count": 200 }));
    run(&mut doc, "particle.remove", json!({ "object": "Ball", "system": "Spare" }));
    let stats = |doc: &mut SceneDocument, system: &str| run(doc, "particle.stats", json!({ "object": "Ball", "system": system }));
    run(&mut doc, "view.front", json!({}));
    run(&mut doc, "view.frameSelected", json!({}));
    let (x, y) = (f64::from(doc.width()) / 2.0, f64::from(doc.height()) / 2.0);

    // The short hair cut, then its edit deleted: it grows as set again.
    run(&mut doc, "mode.particleEdit", json!({ "object": "Ball", "system": "Stubble", "on": true }));
    run(&mut doc, "particleEdit.stroke", json!({ "kind": "cut", "radius": 2000, "strength": 1, "points": [[x, y]] }));
    assert_eq!(stats(&mut doc, "Stubble")["groomed"], true);
    run(&mut doc, "particleEdit.reset", json!({}));
    let stubble = stats(&mut doc, "Stubble");
    assert_eq!(stubble["groomed"], false);
    assert!((stubble["meanLength"].as_f64().unwrap() - 0.5).abs() < 1e-3, "{stubble}");

    // Hair that is only combed leans to the right, where the comb went, and keeps its length.
    run(&mut doc, "mode.particleEdit", json!({ "object": "Ball", "system": "Combed", "on": true }));
    run(&mut doc, "particleEdit.stroke", json!({ "kind": "comb", "radius": 150, "points": [[x - 150.0, y], [x, y], [x + 150.0, y]] }));
    let parted = stats(&mut doc, "Combed");
    assert!((parted["meanLength"].as_f64().unwrap() - 0.5).abs() < 1e-3, "{parted}");

    // The long hair combed across and cut.
    run(&mut doc, "mode.particleEdit", json!({ "object": "Ball", "system": "Fur", "on": true }));
    let combed = run(&mut doc, "particleEdit.stroke", json!({ "kind": "comb", "radius": 150, "points": [[x - 150.0, y], [x, y], [x + 150.0, y]] }));
    assert!(combed["touched"].as_u64().unwrap() > 10, "{combed}");
    run(&mut doc, "particleEdit.stroke", json!({ "kind": "cut", "radius": 2000, "strength": 1, "points": [[x, y]] }));
    run(&mut doc, "mode.particleEdit", json!({ "on": false }));
    run(&mut doc, "mode.set", json!({ "mode": "object" }));
    let fur = stats(&mut doc, "Fur");
    assert_eq!(fur["groomed"], true);
    assert!(fur["meanLength"].as_f64().unwrap() < 0.95, "{fur}");

    let changed = |scene: &Value| {
        let systems = scene["particles"].as_array().unwrap();
        let names: Vec<&str> = systems.iter().map(|system| system["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Fur", "Stubble", "Combed"]);
        assert_eq!((systems[0]["kind"].clone(), systems[0]["index"].clone(), systems[0]["groomed"].clone()), (json!("hair"), json!(0), json!(true)));
        assert_eq!((systems[1]["kind"].clone(), systems[1]["index"].clone(), systems[1]["groomed"].clone()), (json!("hair"), json!(1), json!(false)));
        assert_eq!(systems[0]["object"], object(scene, "Ball")["id"]);
    };
    // What the description leaves out: the groomed strands themselves.
    let strands = |doc: &SceneDocument| {
        let ball = doc.scene().object_named("Ball").unwrap();
        ball.particles.iter().map(|system| system.groomed.clone()).collect::<Vec<_>>()
    };
    changed(&described(&doc));
    let groomed = strands(&doc);
    assert!(!groomed[0].is_empty() && groomed[1].is_empty(), "the fur is groomed, the stubble is not");
    // Hair grows straight out of the ball, and a comb bends it at its root: how far each strand
    // starts to the right of straight out.
    let lean = |strand: &Vec<Vec3>| (strand[1] - strand[0]).normalize().x - strand[0].normalize().x;
    let leaning = groomed[2].iter().filter(|strand| lean(strand) > 0.2).count();
    assert!(groomed[2].len() == 200 && leaning > 20, "{leaning} of {} strands lean where the comb went", groomed[2].len());
    assert!(groomed[2].iter().all(|strand| lean(strand) > -0.2), "a strand leans against the comb");
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(strands(&reopened), groomed);
    assert_eq!((stats(&mut reopened, "Fur"), stats(&mut reopened, "Stubble")), (fur, stubble));
    assert_eq!(stats(&mut reopened, "Combed"), parted);
}

#[test]
fn physics_settings_survive_save_and_reopen() {
    let mut doc = table();
    // The physics entry of object `name` in the description, null when it has none.
    let physics_of = |scene: &Value, name: &str| -> Value {
        let id = object(scene, name)["id"].clone();
        scene["physics"]["objects"].as_array().unwrap().iter().find(|entry| entry["id"] == id).cloned().unwrap_or(Value::Null)
    };
    run(
        &mut doc,
        "physics.world.set",
        json!({ "gravity": [0, 0, -5], "substeps": 20, "iterations": 12, "timeScale": 0.5, "frameStart": 5, "frameEnd": 60 }),
    );

    // Rigid bodies: a passive top, an active ball changed after it was added, a leg's added and removed.
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": ["Top"], "kind": "passive", "shape": "box", "friction": 0.75 }));
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": ["Ball"], "mass": 2, "shape": "sphere" }));
    run(&mut doc, "physics.rigidBody.set", json!({ "objects": ["Ball"], "restitution": 0.5, "linearDamping": 0.25, "deactivation": true }));
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": ["Leg 2"] }));
    assert_eq!(physics_of(&described(&doc), "Leg 2")["rigidBody"]["kind"], "active");
    run(&mut doc, "physics.rigidBody.remove", json!({ "objects": ["Leg 2"] }));
    assert!(physics_of(&described(&doc), "Leg 2").is_null());

    // Collision kept where cloth is removed; a soft body and its collision both removed.
    run(&mut doc, "physics.collision.add", json!({ "objects": ["Leg 1"], "thickness": 0.25, "friction": 2, "damping": 0.5 }));
    run(&mut doc, "physics.cloth.add", json!({ "objects": ["Leg 1"], "quality": 8 }));
    assert_eq!(physics_of(&described(&doc), "Leg 1")["cloth"]["quality"], 8);
    run(&mut doc, "physics.cloth.remove", json!({ "objects": ["Leg 1"] }));
    run(&mut doc, "physics.softBody.add", json!({ "objects": ["Leg 2"], "mass": 2 }));
    run(&mut doc, "physics.collision.add", json!({ "objects": ["Leg 2"] }));
    let leg = physics_of(&described(&doc), "Leg 2");
    assert!(leg["softBody"].is_object() && leg["collision"].is_object(), "{leg}");
    run(&mut doc, "physics.softBody.remove", json!({ "objects": ["Leg 2"] }));
    assert!(physics_of(&described(&doc), "Leg 2").get("softBody").is_none());
    run(&mut doc, "physics.collision.remove", json!({ "objects": ["Leg 2"] }));

    // Force fields: a new wind changed after, one added to an empty, one added and removed.
    run(&mut doc, "physics.field.new", json!({ "kind": "wind", "name": "Breeze", "location": [-3, 0, 1], "strength": 2, "flow": 0.5 }));
    run(&mut doc, "physics.field.set", json!({ "objects": ["Breeze"], "strength": 4, "falloffPower": 2, "maxDistance": 8 }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Swirl", "location": [3, 0, 1] }));
    run(&mut doc, "physics.field.add", json!({ "objects": ["Swirl"], "kind": "turbulence", "size": 0.5, "seed": 3 }));
    run(&mut doc, "physics.field.new", json!({ "name": "Gust", "location": [0, 3, 1] }));
    assert_eq!(physics_of(&described(&doc), "Gust")["field"]["kind"], "force");
    run(&mut doc, "physics.field.remove", json!({ "objects": ["Gust"] }));

    // A rigid body constraint added to an empty and removed.
    run(&mut doc, "object.addEmpty", json!({ "name": "Joint", "location": [0, 0, 1] }));
    run(&mut doc, "physics.constraint.add", json!({ "objects": ["Joint"], "kind": "hinge", "object1": "Top", "object2": "Ball" }));
    assert_eq!(physics_of(&described(&doc), "Joint")["rigidConstraint"]["kind"], "hinge");
    run(&mut doc, "physics.constraint.remove", json!({ "objects": ["Joint"] }));

    let changed = |scene: &Value| {
        assert_eq!(
            scene["physics"]["world"],
            json!({ "gravity": [0.0, 0.0, -5.0], "substeps": 20, "iterations": 12, "timeScale": 0.5, "frameStart": 5, "frameEnd": 60 })
        );
        let top = physics_of(scene, "Top")["rigidBody"].clone();
        assert_eq!((top["kind"].clone(), top["shape"].clone(), top["friction"].clone()), (json!("passive"), json!("box"), json!(0.75)));
        let ball = physics_of(scene, "Ball")["rigidBody"].clone();
        assert_eq!((ball["kind"].clone(), ball["mass"].clone(), ball["shape"].clone()), (json!("active"), json!(2.0), json!("sphere")));
        assert_eq!((ball["restitution"].clone(), ball["linearDamping"].clone()), (json!(0.5), json!(0.25)));
        assert_eq!(ball["deactivation"], true);
        let leg = physics_of(scene, "Leg 1");
        assert_eq!(leg["collision"], json!({ "thickness": 0.25, "friction": 2.0, "damping": 0.5 }));
        assert!(leg.get("cloth").is_none(), "{leg}");
        assert!(physics_of(scene, "Leg 2").is_null(), "{}", physics_of(scene, "Leg 2"));
        let breeze = physics_of(scene, "Breeze")["field"].clone();
        assert_eq!((breeze["kind"].clone(), breeze["strength"].clone(), breeze["flow"].clone()), (json!("wind"), json!(4.0), json!(0.5)));
        assert_eq!((breeze["falloffPower"].clone(), breeze["maxDistance"].clone()), (json!(2.0), json!(8.0)));
        assert_eq!(object(scene, "Breeze")["location"], json!([-3.0, 0.0, 1.0]));
        let swirl = physics_of(scene, "Swirl")["field"].clone();
        assert_eq!((swirl["kind"].clone(), swirl["size"].clone(), swirl["seed"].clone()), (json!("turbulence"), json!(0.5), json!(3)));
        assert_eq!(object(scene, "Gust")["kind"], "empty");
        assert!(physics_of(scene, "Gust").is_null(), "{}", physics_of(scene, "Gust"));
        assert!(physics_of(scene, "Joint").is_null(), "{}", physics_of(scene, "Joint"));
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn geometry_node_groups_survive_save_and_reopen() {
    let mut doc = table();
    // Groups: one on the ball, one renamed, one removed.
    let lift = run(&mut doc, "node.newGroup", json!({ "object": "Ball", "name": "Lift" }));
    let (input, output) = (lift["input"].clone(), lift["output"].clone());
    let spare = run(&mut doc, "node.newGroup", json!({ "name": "Spare" }));
    run(&mut doc, "node.renameGroup", json!({ "group": "Spare", "name": "Kept" }));
    let gone = run(&mut doc, "node.newGroup", json!({ "name": "Gone" }));
    run(&mut doc, "node.removeGroup", json!({ "group": "Gone" }));

    // The interface: an input and an output kept, one of each removed.
    run(&mut doc, "node.addInput", json!({ "group": "Lift", "name": "Height", "kind": "float", "default": 1.5 }));
    run(&mut doc, "node.addInput", json!({ "group": "Lift", "name": "Count", "kind": "int", "default": 2 }));
    run(&mut doc, "node.removeInput", json!({ "group": "Lift", "name": "Count" }));
    run(&mut doc, "node.addOutput", json!({ "group": "Lift", "name": "Lift", "kind": "float" }));
    run(&mut doc, "node.addOutput", json!({ "group": "Lift", "name": "Offset", "kind": "vector" }));
    run(&mut doc, "node.removeOutput", json!({ "group": "Lift", "name": "Offset" }));

    // The ball lifted by Height; a link unlinked, a node removed with its link, two nodes moved.
    let combine = run(&mut doc, "node.addNode", json!({ "group": "Lift", "kind": "combineXyz", "location": [-200, 100] }))["node"].clone();
    let transform = run(&mut doc, "node.addNode", json!({ "group": "Lift", "kind": "transform", "location": [0, 0] }))["node"].clone();
    let math = run(&mut doc, "node.addNode", json!({ "group": "Lift", "kind": "math", "location": [-400, 200] }))["node"].clone();
    let link = |doc: &mut SceneDocument, from: &Value, from_socket: &str, to: &Value, to_socket: &str| {
        run(doc, "node.link", json!({ "group": "Lift", "from": from, "fromSocket": from_socket, "to": to, "toSocket": to_socket }));
    };
    link(&mut doc, &input, "Height", &combine, "Z");
    link(&mut doc, &input, "Geometry", &transform, "Geometry");
    link(&mut doc, &combine, "Vector", &transform, "Translation");
    link(&mut doc, &transform, "Geometry", &output, "Geometry");
    link(&mut doc, &input, "Height", &output, "Lift");
    link(&mut doc, &math, "Value", &combine, "X");
    assert_eq!(run(&mut doc, "node.unlink", json!({ "group": "Lift", "to": output, "toSocket": "Lift" }))["removed"], 1);
    assert_eq!(run(&mut doc, "node.removeNodes", json!({ "group": "Lift", "nodes": [math] }))["removed"], json!([math]));
    run(&mut doc, "node.moveNodes", json!({ "group": "Lift", "nodes": [combine], "offset": [-50, 25] }));
    run(&mut doc, "node.moveNodes", json!({ "group": "Lift", "nodes": [transform], "location": [150, -40] }));

    // A repeat zone in the kept group: one item kept, one removed.
    let zone = run(&mut doc, "node.addNode", json!({ "group": "Kept", "kind": "repeatInput", "values": { "Iterations": 2 } }));
    let (start, end) = (zone["node"].clone(), zone["output"].clone());
    run(&mut doc, "node.addZoneItem", json!({ "group": "Kept", "node": start, "name": "Count", "kind": "int" }));
    run(&mut doc, "node.addZoneItem", json!({ "group": "Kept", "node": end, "name": "Weight", "kind": "float" }));
    run(&mut doc, "node.removeZoneItem", json!({ "group": "Kept", "node": start, "name": "Weight" }));

    let changed = |scene: &Value| {
        let groups = scene["nodeGroups"].as_array().unwrap();
        let names: Vec<&str> = groups.iter().filter_map(|group| group["name"].as_str()).collect();
        assert_eq!(names, ["Lift", "Kept"]);
        assert!(!groups.iter().any(|group| group["id"] == gone["group"]), "{names:?}");
        let group = |name: &str| groups.iter().find(|group| group["name"] == name).cloned().unwrap();
        let (lifted, kept) = (group("Lift"), group("Kept"));
        assert_eq!((lifted["id"].clone(), kept["id"].clone()), (lift["group"].clone(), spare["group"].clone()));
        assert_eq!(object(scene, "Ball")["modifiers"][0]["group"], lift["group"]);
        let socket_names = |sockets: &Value| sockets.as_array().unwrap().iter().map(|socket| socket["name"].clone()).collect::<Vec<_>>();
        assert_eq!(socket_names(&lifted["inputs"]), ["Height"]);
        assert_eq!(lifted["inputs"][0]["default"], 1.5);
        assert_eq!(socket_names(&lifted["outputs"]), ["Lift"]);
        let node = |group: &Value, id: &Value| group["nodes"].as_array().unwrap().iter().find(|node| node["id"] == *id).cloned().unwrap();
        let ids: Vec<Value> = lifted["nodes"].as_array().unwrap().iter().map(|node| node["id"].clone()).collect();
        assert_eq!(ids, [input.clone(), output.clone(), combine.clone(), transform.clone()]);
        assert_eq!(node(&lifted, &combine)["location"], json!([-250.0, 125.0]));
        assert_eq!(node(&lifted, &transform)["location"], json!([150.0, -40.0]));
        let links = lifted["links"].as_array().unwrap();
        let expected = [
            json!({ "from": input, "fromSocket": "Height", "to": combine, "toSocket": "Z" }),
            json!({ "from": input, "fromSocket": "Geometry", "to": transform, "toSocket": "Geometry" }),
            json!({ "from": combine, "fromSocket": "Vector", "to": transform, "toSocket": "Translation" }),
            json!({ "from": transform, "fromSocket": "Geometry", "to": output, "toSocket": "Geometry" }),
        ];
        for link in &expected {
            assert!(links.contains(link), "{link} is not among {links:?}");
        }
        assert_eq!(links.len(), expected.len(), "{links:?}");
        let (opening, closing) = (node(&kept, &start), node(&kept, &end));
        assert_eq!((opening["zone"]["pair"].clone(), opening["values"]["Iterations"].clone()), (end.clone(), json!(2)));
        let socket_ids: Vec<&str> = closing["inputs"].as_array().unwrap().iter().map(|socket| socket["id"].as_str().unwrap()).collect();
        assert_eq!(socket_ids, ["Geometry", "Count"]);
    };
    changed(&described(&doc));
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
}

#[test]
fn compositing_groups_images_and_mattes_survive_save_and_reopen() {
    let mut doc = table();
    run(&mut doc, "render.set", json!({ "width": 64, "height": 36 }));
    // The camera looks straight at the ball, so the middle of the render is the ball.
    run(&mut doc, "object.lookAt", json!({ "object": "Camera", "target": [0, 0, 1.2] }));
    let grade = run(&mut doc, "compositor.new", json!({ "name": "Grade" }));
    let spare = run(&mut doc, "compositor.new", json!({ "name": "Spare", "use": false }));
    assert_eq!((grade["used"].clone(), spare["used"].clone()), (json!(true), json!(false)));
    run(&mut doc, "compositor.set", json!({ "group": "Spare" }));
    assert_eq!(described(&doc)["render"]["compositor"], spare["group"]);
    run(&mut doc, "compositor.set", json!({ "group": "Grade", "compositing": false }));

    // A picture on one Image node; another given the same picture, then cleared; a third that keeps it.
    let logo = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "image", "location": [0, 300] }))["node"].clone();
    let blank = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "image", "location": [0, 500] }))["node"].clone();
    let set = run(&mut doc, "compositor.setImage", json!({ "node": logo, "base64": png_base64(2, 2, [255, 0, 0, 255]), "name": "Logo.png" }));
    assert!(set["image"].as_str().unwrap().starts_with("kition-asset:"), "{set}");
    assert_eq!(run(&mut doc, "compositor.setImage", json!({ "node": blank, "image": set["image"] }))["image"], set["image"]);
    run(&mut doc, "compositor.setImage", json!({ "node": blank, "clear": true }));
    let again = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "image", "location": [0, 700] }))["node"].clone();
    run(&mut doc, "compositor.setImage", json!({ "node": again, "image": set["image"] }));

    // The output keeps only the matte; the Viewer shows the render with the picture over it.
    let crypto = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "cryptomatte" }))["node"].clone();
    let over = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "alphaOver" }))["node"].clone();
    let viewer = run(&mut doc, "node.addNode", json!({ "group": "Grade", "kind": "viewer" }))["node"].clone();
    let link = |doc: &mut SceneDocument, from: &Value, from_socket: &str, to: &Value, to_socket: &str| {
        run(doc, "node.link", json!({ "group": "Grade", "from": from, "fromSocket": from_socket, "to": to, "toSocket": to_socket }));
    };
    link(&mut doc, &grade["renderLayers"], "Image", &crypto, "Image");
    link(&mut doc, &crypto, "Image", &grade["output"], "Image");
    link(&mut doc, &grade["renderLayers"], "Image", &over, "Background");
    link(&mut doc, &logo, "Image", &over, "Foreground");
    link(&mut doc, &over, "Image", &viewer, "Image");
    let pick = |doc: &mut SceneDocument, remove: bool| {
        run(doc, "compositor.pickMatte", json!({ "node": crypto, "x": 0.5, "y": 0.5, "remove": remove }))["matte"].clone()
    };
    assert_eq!(pick(&mut doc, false), "Ball");
    assert_eq!(pick(&mut doc, true), "");
    assert_eq!(pick(&mut doc, false), "Ball");

    // compositor.preview only reads: its pictures are compared before the save and after the reopen.
    let previews = |doc: &mut SceneDocument| {
        let output = run(doc, "compositor.preview", json!({ "size": 32 }));
        [output, run(doc, "compositor.preview", json!({ "size": 32, "viewer": true }))]
    };
    let shown = previews(&mut doc);
    assert_eq!((shown[0]["width"].clone(), shown[0]["height"].clone(), shown[0]["group"].clone()), (json!(32), json!(18), grade["group"].clone()));
    assert_ne!(shown[0]["base64"], shown[1]["base64"], "the Viewer shows the same picture as the output");

    let changed = |scene: &Value| {
        let render = &scene["render"];
        assert_eq!((render["compositor"].clone(), render["compositing"].clone()), (grade["group"].clone(), json!(false)));
        let groups = scene["nodeGroups"].as_array().unwrap();
        let group = |id: &Value| groups.iter().find(|group| group["id"] == *id).cloned().unwrap();
        let (graded, spared) = (group(&grade["group"]), group(&spare["group"]));
        assert_eq!((graded["name"].clone(), graded["tree"].clone()), (json!("Grade"), json!("compositor")));
        assert_eq!((spared["name"].clone(), spared["tree"].clone()), (json!("Spare"), json!("compositor")));
        let node = |id: &Value| graded["nodes"].as_array().unwrap().iter().find(|node| node["id"] == *id).cloned().unwrap();
        assert_eq!(node(&logo)["values"]["Image"], set["image"]);
        assert_eq!(node(&again)["values"]["Image"], set["image"]);
        assert!(node(&blank)["values"].get("Image").is_none(), "{}", node(&blank));
        assert_eq!(node(&crypto)["values"]["Matte ID"], "Ball");
        let images = scene["images"].as_array().unwrap();
        assert_eq!(images.len(), 1, "{images:?}");
        assert_eq!((images[0]["asset"].clone(), images[0]["name"].clone()), (set["image"].clone(), json!("Logo.png")));
    };
    changed(&described(&doc));
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(previews(&mut reopened), shown, "the reopened scene composites other pictures");
}

#[test]
fn sculpted_shapes_masks_and_face_sets_survive_save_and_reopen() {
    let mut doc = table();
    // Clay, a grid seen from the top and centred in the view, takes a stroke, the box gestures and
    // the face sets; three more grids keep one mask each.
    run(&mut doc, "object.addGrid", json!({ "name": "Clay", "xSubdivisions": 20, "ySubdivisions": 20, "size": 2, "location": [0, 6, 0] }));
    for (name, x) in [("Filled", -4), ("Cleared", 0), ("Smoothed", 4)] {
        run(&mut doc, "object.addGrid", json!({ "name": name, "xSubdivisions": 20, "ySubdivisions": 20, "size": 2, "location": [x, 10, 0] }));
    }
    run(&mut doc, "select.objects", json!({ "objects": "Clay" }));
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "view.frameSelected", json!({}));
    let (vertices, faces) = counts(&described(&doc), "Clay");
    let flat = geometry(&doc, "Clay");
    let sculpt = |doc: &SceneDocument| described(doc)["mode"]["sculpt"].clone();
    let masked = |doc: &SceneDocument| described(doc)["mode"]["sculpt"]["masked"].as_u64().unwrap();
    run(&mut doc, "mode.sculpt", json!({ "object": "Clay", "on": true }));

    let stroke = run(&mut doc, "sculpt.stroke", json!({ "points": [[-0.3, 6, 0], [0.3, 6, 0]], "worldRadius": 0.3, "strength": 1 }));
    assert!(stroke["touched"].as_u64().unwrap() > 0, "{stroke}");
    assert!(object(&described(&doc), "Clay")["dimensions"][2].as_f64().unwrap() > 0.01, "the stroke raised nothing");
    // The whole grid is one loose part, so one face set; clearing drops it.
    assert_eq!(run(&mut doc, "sculpt.faceSetsFromLooseParts", json!({}))["faceSets"], 1);
    assert_eq!(sculpt(&doc)["faceSets"], json!([1]));
    run(&mut doc, "sculpt.faceSetsClear", json!({}));
    assert_eq!(sculpt(&doc)["faceSets"], json!([]));
    // A box over the left half of the view masks the grid's left half; inverted, the right half.
    let boxed = run(&mut doc, "sculpt.gesture", json!({ "action": "mask", "points": [[0, 0], [320, 360]] }));
    let left = masked(&doc);
    assert!(left > 0 && left < vertices, "{boxed}");
    assert_eq!(boxed["changed"], left);
    run(&mut doc, "sculpt.maskInvert", json!({}));
    let right = masked(&doc);
    assert_eq!(right, vertices - left);
    // The masked half becomes face set 1. With it hidden, the rest becomes set 2, and a box over
    // the top left quarter of the view makes set 3.
    let from_mask = run(&mut doc, "sculpt.faceSetsFromMask", json!({}));
    assert_eq!(from_mask["faceSet"], 1);
    let in_one = from_mask["faces"].as_u64().unwrap();
    assert!(in_one > 0 && in_one < faces, "{from_mask}");
    assert_eq!(run(&mut doc, "sculpt.faceSetVisibility", json!({ "action": "hide", "faceSet": 1 }))["hiddenFaces"], in_one);
    let from_visible = run(&mut doc, "sculpt.faceSetsFromVisible", json!({}));
    assert_eq!((from_visible["faceSet"].clone(), from_visible["faces"].clone()), (json!(2), json!(faces - in_one)));
    let quarter = run(&mut doc, "sculpt.gesture", json!({ "action": "faceSet", "points": [[0, 0], [320, 180]] }));
    assert!(quarter["changed"].as_u64().unwrap() > 0, "{quarter}");
    assert_eq!(sculpt(&doc)["faceSets"], json!([1, 2, 3]));
    run(&mut doc, "sculpt.showAllFaces", json!({}));
    assert_eq!(sculpt(&doc)["hiddenFaces"], 0);
    // Shift+H and H act on the face set under the pointer: set 2 at the bottom left, set 1 on the
    // right.
    let hover = |x: f64, y: f64| kition_kit::tools::ToolPointer {
        action: kition_kit::tools::PointerAction::Move,
        x,
        y,
        mods: kition_kit::tools::ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: kition_kit::tools::PointerButton::default(),
        clicks: 1,
    };
    kition_kit::tools::KitTools::pointer(&mut doc, &hover(250.0, 250.0)).unwrap();
    let isolated = run(&mut doc, "sculpt.isolateFaceSet", json!({}));
    assert_eq!(isolated["faceSet"], 2);
    let shown = faces - isolated["hiddenFaces"].as_u64().unwrap();
    assert!(shown > 0 && shown < faces - in_one, "{isolated}");
    let clay = mesh(&doc, "Clay");
    assert_eq!((clay.face_sets.len() as u64, clay.hidden.len() as u64), (faces, faces));
    assert!(clay.face_sets.iter().zip(&clay.hidden).all(|(set, hidden)| *hidden == (*set != 2)), "only set 2 is shown");
    run(&mut doc, "sculpt.showAllFaces", json!({}));
    kition_kit::tools::KitTools::pointer(&mut doc, &hover(390.0, 180.0)).unwrap();
    let hidden = run(&mut doc, "sculpt.hideFaceSet", json!({}));
    assert_eq!((hidden["faceSet"].clone(), hidden["hiddenFaces"].clone()), (json!(1), json!(in_one)));

    // One mask command on each of the other grids.
    run(&mut doc, "mode.sculpt", json!({ "object": "Filled", "on": true }));
    run(&mut doc, "sculpt.maskFill", json!({}));
    let filled = counts(&described(&doc), "Filled").0;
    assert_eq!(masked(&doc), filled);
    run(&mut doc, "mode.sculpt", json!({ "object": "Cleared", "on": true }));
    run(&mut doc, "sculpt.maskFill", json!({}));
    run(&mut doc, "sculpt.maskClear", json!({}));
    assert_eq!(masked(&doc), 0);
    run(&mut doc, "mode.sculpt", json!({ "object": "Smoothed", "on": true }));
    run(&mut doc, "sculpt.stroke", json!({ "kind": "mask", "points": [[4, 10, 0]], "worldRadius": 0.4 }));
    let painted = masked(&doc);
    assert!(painted > 0, "the mask brush masked nothing");
    run(&mut doc, "sculpt.maskSmooth", json!({}));
    let smoothed = masked(&doc);
    assert!(smoothed > painted, "smoothing did not spread the mask: {painted} then {smoothed}");
    run(&mut doc, "mode.sculpt", json!({ "on": false }));

    // Dynamic topology cuts Lump into triangles, and a detail flood refines it.
    run(&mut doc, "object.addCube", json!({ "name": "Lump", "location": [6, 6, 1] }));
    run(&mut doc, "mode.sculpt", json!({ "object": "Lump", "on": true }));
    assert_eq!(run(&mut doc, "sculpt.dyntopo", json!({ "enabled": true, "mode": "constant", "resolution": 4 }))["triangulated"], true);
    assert_eq!(counts(&described(&doc), "Lump"), (8, 12));
    let flood = run(&mut doc, "sculpt.detailFlood", json!({}));
    let lump = (flood["vertices"].as_u64().unwrap(), flood["faces"].as_u64().unwrap());
    assert!(lump.1 > 100, "{flood}");
    assert_eq!(counts(&described(&doc), "Lump"), lump);
    assert_eq!(sculpt(&doc)["triangles"], true);
    run(&mut doc, "sculpt.dyntopo", json!({ "enabled": false }));
    run(&mut doc, "mode.sculpt", json!({ "on": false }));
    // A voxel remesh rebuilds Block.
    run(&mut doc, "object.addCube", json!({ "name": "Block", "location": [-6, 6, 1] }));
    let remeshed = run(&mut doc, "sculpt.remesh", json!({ "object": "Block", "voxelSize": 0.1 }));
    let block = (remeshed["vertices"].as_u64().unwrap(), remeshed["faces"].as_u64().unwrap());
    assert!(block.1 > 1500, "{remeshed}");

    let changed = |scene: &Value| {
        let clay = &object(scene, "Clay")["mesh"];
        assert_eq!((clay["faceSets"].clone(), clay["hiddenFaces"].clone()), (json!(3), json!(in_one)));
        assert!(object(scene, "Clay")["dimensions"][2].as_f64().unwrap() > 0.01);
        assert_eq!(counts(scene, "Lump"), lump);
        assert_eq!(counts(scene, "Block"), block);
    };
    // The masks (the description leaves them out) as sculpt mode counts them, and the picture of
    // Clay in sculpt mode, darkened where masked, coloured by face set, without its hidden faces.
    let masks = |doc: &mut SceneDocument| {
        let mut read = Vec::new();
        for name in ["Filled", "Cleared", "Smoothed", "Clay"] {
            run(doc, "mode.sculpt", json!({ "object": name, "on": true }));
            read.push(described(doc)["mode"]["sculpt"]["masked"].clone());
        }
        let picture = doc.render(0.0, 0.0, 0.25, 160, 90).unwrap();
        run(doc, "mode.sculpt", json!({ "on": false }));
        (read, picture)
    };
    changed(&described(&doc));
    let sculpted = geometry(&doc, "Clay");
    assert_ne!(sculpted["positions"], flat["positions"]);
    // The strengths themselves: smoothing leaves some between none and all.
    let strengths = |doc: &SceneDocument| ["Filled", "Cleared", "Smoothed", "Clay"].map(|name| mesh(doc, name).mask.clone());
    let masked_by = strengths(&doc);
    assert!(masked_by[0].len() as u64 == filled && masked_by[0].iter().all(|strength| *strength == 1.0));
    assert!(masked_by[2].iter().filter(|strength| **strength > 0.01 && **strength < 0.99).count() > 4, "{:?}", masked_by[2]);
    let (read, picture) = masks(&mut doc);
    assert_eq!(read, [json!(filled), json!(0), json!(smoothed), json!(right)]);
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(geometry(&reopened, "Clay"), sculpted);
    assert_eq!(strengths(&reopened), masked_by);
    let (back, back_picture) = masks(&mut reopened);
    assert_eq!(back, read);
    assert!(back_picture == picture, "sculpt mode draws Clay's mask, face sets or hidden faces differently after reopening");
}

#[test]
fn multires_levels_survive_save_and_reopen() {
    let mut doc = table();
    let near = |a: &Value, b: &Value| (0..3).all(|axis| (a[axis].as_f64().unwrap() - b[axis].as_f64().unwrap()).abs() < 1e-3);
    // Tower: two levels, a stroke on level 2, then everything above level 1 deleted.
    run(&mut doc, "object.addCube", json!({ "name": "Tower", "location": [-6, 6, 1] }));
    assert_eq!(run(&mut doc, "multires.subdivide", json!({ "object": "Tower" }))["levels"], 1);
    assert_eq!(run(&mut doc, "multires.subdivide", json!({ "object": "Tower" }))["levels"], 2);
    let tower = object(&described(&doc), "Tower").clone();
    assert_eq!((tower["mesh"]["multiresLevels"].clone(), tower["mesh"]["evaluated"]["vertices"].clone()), (json!(2), json!(98)));
    assert_eq!((tower["modifiers"][0]["kind"].clone(), tower["modifiers"][0]["sculptLevels"].clone()), (json!("multires"), json!(2)));
    run(&mut doc, "mode.sculpt", json!({ "object": "Tower", "on": true }));
    let raised =
        run(&mut doc, "sculpt.stroke", json!({ "points": [[-6, 6, 2]], "worldRadius": 0.6, "strength": 1, "symmetry": [false, false, false] }));
    assert_eq!(raised["level"], 2);
    run(&mut doc, "mode.sculpt", json!({ "on": false }));
    let sculpted = object(&described(&doc), "Tower").clone();
    assert_eq!(sculpted["mesh"]["vertices"], 8, "the stroke sculpted level 2, not the base");
    assert!(sculpted["dimensions"][2].as_f64().unwrap() > tower["dimensions"][2].as_f64().unwrap() + 0.01, "{}", sculpted["dimensions"]);
    run(&mut doc, "modifier.set", json!({ "object": "Tower", "index": 0, "sculptLevels": 1 }));
    assert_eq!(run(&mut doc, "multires.deleteHigher", json!({ "object": "Tower" }))["levels"], 1);
    // Pillar: inflated on level 1, then its base fitted to that shape.
    run(&mut doc, "object.addCube", json!({ "name": "Pillar", "location": [10, 6, 1] }));
    run(&mut doc, "multires.subdivide", json!({ "object": "Pillar" }));
    run(&mut doc, "mode.sculpt", json!({ "object": "Pillar", "on": true }));
    run(&mut doc, "sculpt.stroke", json!({ "kind": "inflate", "points": [[10, 6, 2], [10, 6, 0]], "worldRadius": 2, "strength": 1 }));
    run(&mut doc, "mode.sculpt", json!({ "on": false }));
    let shaped = object(&described(&doc), "Pillar")["dimensions"].clone();
    let base = geometry(&doc, "Pillar");
    run(&mut doc, "multires.applyBase", json!({ "object": "Pillar" }));
    assert_ne!(geometry(&doc, "Pillar")["positions"], base["positions"], "Apply Base moved no vertex of the base");
    assert!(near(&object(&described(&doc), "Pillar")["dimensions"], &shaped));
    // Statue: a plain level 1 takes the shape of Pillar's level 1, from a copy of Pillar with its
    // modifier applied.
    run(&mut doc, "object.addCube", json!({ "name": "Statue", "location": [14, 6, 1] }));
    run(&mut doc, "multires.subdivide", json!({ "object": "Statue" }));
    run(&mut doc, "edit.duplicate", json!({ "objects": "Pillar", "offset": [0, 4, 0] }));
    let copy = described(&doc)["selection"]["active"].clone();
    run(&mut doc, "modifier.apply", json!({ "object": copy, "index": 0 }));
    let scene = described(&doc);
    let copied = scene["objects"].as_array().unwrap().iter().find(|object| object["id"] == copy).unwrap()["dimensions"].clone();
    let plain = object(&scene, "Statue")["dimensions"].clone();
    assert_ne!(copied, plain);
    assert_eq!(run(&mut doc, "multires.reshape", json!({ "object": "Statue", "from": copy }))["levels"], 1);

    let changed = |scene: &Value| {
        let tower = object(scene, "Tower");
        assert_eq!((tower["mesh"]["multiresLevels"].clone(), tower["mesh"]["evaluated"]["vertices"].clone()), (json!(1), json!(26)));
        assert_eq!((tower["modifiers"][0]["levels"].clone(), tower["modifiers"][0]["sculptLevels"].clone()), (json!(1), json!(1)));
        assert_eq!(object(scene, "Pillar")["mesh"]["multiresLevels"], 1);
        assert!(near(&object(scene, "Pillar")["dimensions"], &shaped), "{}", object(scene, "Pillar")["dimensions"]);
        assert_eq!(object(scene, "Statue")["mesh"]["multiresLevels"], 1);
        assert!(near(&object(scene, "Statue")["dimensions"], &copied), "{} vs {copied}", object(scene, "Statue")["dimensions"]);
    };
    changed(&described(&doc));
    let names = ["Tower", "Pillar", "Statue"];
    let shapes: Vec<Value> = names.iter().map(|name| geometry(&doc, name)).collect();
    // What each level adds to the one below it.
    let details = |doc: &SceneDocument| names.map(|name| mesh(doc, name).multires.clone());
    let detail = details(&doc);
    assert!(detail[2].iter().flatten().any(|offset| offset.length() > 0.01), "the reshaped level has no detail");
    let reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(details(&reopened), detail);
    for (name, shape) in names.iter().zip(&shapes) {
        assert_eq!(geometry(&reopened, name), *shape, "{name}");
    }
}

#[test]
fn vertex_weights_survive_save_and_reopen() {
    let mut doc = table();
    // Weighted, a cube seen from the front and centred in the view: its front face covers the
    // middle of the view.
    run(&mut doc, "object.addCube", json!({ "name": "Weighted", "location": [-6, 0, 1] }));
    run(&mut doc, "select.objects", json!({ "objects": "Weighted" }));
    run(&mut doc, "view.front", json!({}));
    run(&mut doc, "view.frameSelected", json!({}));
    run(&mut doc, "mode.weightPaint", json!({ "object": "Weighted", "on": true }));
    // A wide brush without falloff reaches every corner.
    run(&mut doc, "paint.brush", json!({ "radius": 400, "falloff": "constant", "weight": 0.75 }));
    assert_eq!(run(&mut doc, "paint.stroke", json!({ "points": [[310, 180], [330, 180]], "group": "Stroked" }))["group"], "Stroked");
    assert_eq!(run(&mut doc, "paint.gradient", json!({ "from": [220, 180], "to": [420, 180], "group": "Faded" }))["group"], "Faded");
    run(&mut doc, "paint.vertices", json!({ "group": "Exact", "vertices": [0, 1, 2, 3, 4, 5, 6, 7], "weight": 0.5 }));
    run(&mut doc, "paint.vertices", json!({ "group": "Exact", "vertices": [0, 1], "weight": 0.25, "mode": "add" }));
    run(&mut doc, "paint.vertices", json!({ "group": "Spare", "vertices": [0, 1], "weight": 1 }));
    let count = |scene: &Value, group: &str| {
        let groups = object(scene, "Weighted")["vertexGroups"].as_array().unwrap().clone();
        groups.iter().find(|candidate| candidate["name"] == group).unwrap_or_else(|| panic!("no group {group}"))["vertices"].as_u64().unwrap()
    };
    let scene = described(&doc);
    assert!(count(&scene, "Stroked") > 0 && count(&scene, "Faded") > 0, "{}", object(&scene, "Weighted"));
    assert_eq!((count(&scene, "Exact"), count(&scene, "Spare")), (8, 2));
    run(&mut doc, "paint.group", json!({ "name": "Exact" }));
    let exact = run(&mut doc, "paint.sample", json!({ "at": [320, 180] }))["weight"].as_f64().unwrap();
    assert!([0.5, 0.75].iter().any(|weight| (exact - weight).abs() < 1e-6), "{exact}");
    let stored = |doc: &SceneDocument| -> Vec<(String, Vec<f32>)> {
        mesh(doc, "Weighted").groups.iter().map(|group| (group.name.clone(), group.weights.clone())).collect()
    };
    assert_eq!(stored(&doc)[2], ("Exact".into(), vec![0.75, 0.75, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]));
    // Spare, the paint group and locked, keeps its full weight on vertices 0 and 1: the other
    // groups lose those two and share what is left elsewhere.
    run(&mut doc, "paint.group", json!({ "name": "Spare" }));
    run(&mut doc, "paint.normalizeAll", json!({}));
    run(&mut doc, "paint.group", json!({ "name": "Exact" }));
    let normalized = run(&mut doc, "paint.sample", json!({ "at": [320, 180] }))["weight"].as_f64().unwrap();
    assert!(normalized < exact * 0.9, "normalizing shared out no weight: {exact} then {normalized}");
    // On the far side, which the samples below do not see: a weight set, and one added to it.
    run(&mut doc, "paint.vertices", json!({ "group": "Exact", "vertices": [2, 3], "weight": 0.25 }));
    run(&mut doc, "paint.vertices", json!({ "group": "Exact", "vertices": [3], "weight": 0.5, "mode": "add" }));
    let kept = stored(&doc);
    assert_eq!((kept[2].1[2], kept[2].1[3]), (0.25, 0.75));

    let changed = |scene: &Value| {
        let groups = object(scene, "Weighted")["vertexGroups"].as_array().unwrap().clone();
        let names: Vec<&str> = groups.iter().map(|group| group["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Stroked", "Faded", "Exact", "Spare"]);
        assert!(count(scene, "Stroked") > 0 && count(scene, "Faded") > 0, "{groups:?}");
        assert_eq!((count(scene, "Exact"), count(scene, "Spare")), (6, 2));
    };
    // Each group's weights as weight paint shows them (the description counts only the vertices
    // with weight): its picture, and the weights sampled under three pixels.
    let weights = |doc: &mut SceneDocument| {
        run(doc, "mode.weightPaint", json!({ "object": "Weighted", "on": true }));
        let mut read = Vec::new();
        for group in ["Stroked", "Faded", "Exact", "Spare"] {
            run(doc, "paint.group", json!({ "name": group }));
            let picture = doc.render(0.0, 0.0, 0.25, 160, 90).unwrap();
            let mut samples = Vec::new();
            for at in [[320, 180], [305, 170], [335, 190]] {
                samples.push(run(doc, "paint.sample", json!({ "at": at }))["weight"].clone());
            }
            read.push((group, picture, samples));
        }
        run(doc, "mode.weightPaint", json!({ "object": "Weighted", "on": false }));
        read
    };
    changed(&described(&doc));
    let read = weights(&mut doc);
    assert_eq!(read[2].2[0].as_f64(), Some(normalized));
    let mut reopened = saves_and_reopens(doc);
    changed(&described(&reopened));
    assert_eq!(stored(&reopened), kept);
    let back = weights(&mut reopened);
    for ((group, picture, samples), (_, back_picture, back_samples)) in read.iter().zip(&back) {
        assert_eq!(back_samples, samples, "{group}");
        assert!(back_picture == picture, "weight paint draws {group} differently after reopening");
    }
}
