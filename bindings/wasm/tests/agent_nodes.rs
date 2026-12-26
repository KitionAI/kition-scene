//! Node groups as an agent works with them: a group, a node and what a value names by typed ids,
//! colours as `kdm.Color`, a ramp as its stops, in what it writes, in what it reads and in the
//! answers. The air of a landscape is the world's volume, a node group: an agent sets how thick it
//! is and gives the landscape its own air back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute_as(command, params.clone(), &Origin::agent("agent:nodes")).unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

/// What `command` is refused with; the scene stays as it was.
fn refused(doc: &mut SceneDocument, command: &str, params: Value) -> String {
    let before = doc.scene().clone();
    let error = doc.execute_as(command, params.clone(), &Origin::agent("agent:nodes")).expect_err(&format!("{command} {params} ran"));
    assert_eq!(doc.scene(), &before, "a refusal changes nothing");
    error.to_string()
}

fn read(doc: &SceneDocument) -> Value {
    doc.agent_inspect().unwrap()
}

fn named(doc: &SceneDocument, name: &str) -> Value {
    read(doc)["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}")).clone()
}

/// The node group `id` as an agent reads it.
fn group(doc: &SceneDocument, id: &Value) -> Value {
    read(doc)["nodeGroups"].as_array().unwrap().iter().find(|group| group["id"] == *id).unwrap_or_else(|| panic!("no {id}")).clone()
}

/// The node `id` as an agent reads it.
fn node(doc: &SceneDocument, id: &Value) -> Value {
    let read = read(doc);
    let mut nodes = read["nodeGroups"].as_array().unwrap().iter().flat_map(|group| group["nodes"].as_array().unwrap());
    nodes.find(|node| node["id"] == *id).unwrap_or_else(|| panic!("no {id}")).clone()
}

/// The blue in the middle of the camera's fast picture.
fn blue(doc: &mut SceneDocument) -> f64 {
    let png = doc.render_png_at(1, Some(1.0)).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let step = pixels.len() / (info.width * info.height) as usize;
    let middle = (info.height / 2 * info.width + info.width / 2) as usize * step;
    f64::from(pixels[middle + 2]) / 255.0
}

/// A black wall 1,200 m ahead of the camera, over a river: all it shows is the air before it.
fn valley() -> SceneDocument {
    let mut doc = SceneDocument::create("Valley.kscene", 96, 54).unwrap();
    let (camera, cube) = (named(&doc, "Camera")["id"].clone(), named(&doc, "Cube")["id"].clone());
    run(&mut doc, "render.set", json!({ "width": 96, "height": 54, "landscape": true, "ao": false }));
    run(&mut doc, "edit.delete", json!({ "ids": [cube] }));
    run(&mut doc, "camera.set", json!({ "id": camera, "clipEnd": 10_000 }));
    run(&mut doc, "object.transform", json!({ "ids": [camera], "location": [0, 0, 30], "rotation": [90, 0, 0] }));
    let river = run(&mut doc, "material.new", json!({ "name": "River", "procedural": "river" }))["id"].clone();
    run(&mut doc, "mesh.add", json!({ "shape": "plane", "size": 4000, "material": river }));
    let black = json!({ "name": "Black", "baseColor": { "rgbFloat": [0, 0, 0] }, "roughness": 1, "ior": 1 });
    let black = run(&mut doc, "material.new", black)["id"].clone();
    run(&mut doc, "mesh.add", json!({ "shape": "cube", "size": 480, "location": [0, 1440, 30], "material": black }));
    doc
}

#[test]
fn an_agent_sets_how_thick_the_air_of_a_landscape_is() {
    let mut doc = valley();
    let own = blue(&mut doc);
    let made = run(&mut doc, "node.newGroup", json!({ "tree": "shader", "world": true, "name": "Air", "values": { "Density": 0 } }));
    assert!(made["id"].as_str().unwrap().starts_with("nodeGroup:") && made["node"].as_str().unwrap().starts_with("node:"), "{made}");
    assert_eq!(read(&doc)["world"]["volume"], made["id"], "the world reads it");
    assert_eq!(node(&doc, &made["node"])["values"], json!({ "Density": 0 }));
    let clear = blue(&mut doc);
    run(&mut doc, "node.setValue", json!({ "id": made["node"], "socket": "Density", "value": 0.003 }));
    let misty = blue(&mut doc);
    assert!(clear < own * 0.6 && misty > own * 1.05, "{clear} in clear air, {own} in the landscape's own, {misty} in mist");

    // Saved and opened again the air is the same.
    let mut reopened = SceneDocument::open("Valley.kscene", &doc.save_package().unwrap()).unwrap();
    assert_eq!(blue(&mut reopened), misty);
    // Without the group, or let go of, the landscape has its own.
    run(&mut reopened, "world.set", json!({ "volume": null }));
    assert_eq!(blue(&mut reopened), own);
    run(&mut doc, "node.removeGroup", json!({ "id": made["id"] }));
    assert_eq!((blue(&mut doc), &read(&doc)["world"]["volume"]), (own, &Value::Null));
}

/// A material's group with a colour, a ramp and a setting, linked in one go, and a geometry group
/// whose nodes name an object, a material and another group.
fn graph() -> (SceneDocument, Vec<Value>) {
    let mut doc = SceneDocument::create("Nodes.kscene", 96, 54).unwrap();
    let (cube, camera) = (named(&doc, "Cube"), named(&doc, "Camera")["id"].clone());
    let rust = run(&mut doc, "material.new", json!({ "name": "Rust" }))["id"].clone();
    let look = run(&mut doc, "node.newGroup", json!({ "tree": "shader", "material": rust, "values": { "Roughness": 0.4 } }));
    let stops = json!([{ "position": 0.25, "color": { "rgbFloat": [0.1, 0.0, 0.0] } }, { "position": 0.75, "color": { "rgbFloat": [0.5, 0.25, 0.125], "alpha": 0.5 } }]);
    let ramp = run(&mut doc, "node.addNode", json!({ "id": look["id"], "kind": "colorRamp", "values": { "ramp": { "stops": stops } } }));
    let noise = run(&mut doc, "node.addNode", json!({ "id": look["id"], "kind": "noiseTexture", "values": { "Scale": 6 }, "location": [-400, 40] }));
    run(&mut doc, "node.link", json!({ "from": noise["id"], "fromSocket": "Fac", "to": ramp["id"], "toSocket": "Fac" }));
    run(&mut doc, "node.link", json!({ "from": ramp["id"], "fromSocket": "Color", "to": look["node"], "toSocket": "Base Color" }));
    run(&mut doc, "node.setValue", json!({ "id": look["node"], "socket": "Emission Color", "value": { "rgbFloat": [2, 1, 0.5] } }));

    let shape = run(&mut doc, "node.newGroup", json!({ "name": "Shape" }));
    let inner = run(&mut doc, "node.newGroup", json!({ "name": "Inner", "tree": "geometry" }));
    run(&mut doc, "node.addInput", json!({ "id": inner["id"], "name": "Target", "kind": "object", "default": camera }));
    let info = run(&mut doc, "node.addNode", json!({ "id": shape["id"], "kind": "objectInfo", "values": { "Object": camera } }));
    let paint = run(&mut doc, "node.addNode", json!({ "id": shape["id"], "kind": "setMaterial", "values": { "Material": rust } }));
    let uses = run(&mut doc, "node.addNode", json!({ "id": shape["id"], "kind": "group", "values": { "group": inner["id"], "Target": cube["id"] } }));
    run(&mut doc, "node.addInput", json!({ "id": shape["id"], "name": "Source", "kind": "object" }));
    run(&mut doc, "modifier.add", json!({ "id": cube["id"], "kind": "geometryNodes", "group": shape["id"], "inputs": { "Source": camera } }));
    let nodes = [&ramp, &noise, &info, &paint, &uses].iter().map(|made| made["id"].clone()).chain([look["node"].clone()]).collect();
    (doc, nodes)
}

#[test]
fn what_an_agent_reads_of_nodes_is_what_it_writes() {
    let (mut doc, nodes) = graph();
    let whole = read(&doc);
    // Every id typed, every colour a colour, whatever node holds it.
    let camera = named(&doc, "Camera")["id"].clone();
    let rust = whole["materials"].as_array().unwrap().iter().find(|material| material["name"] == "Rust").unwrap().clone();
    let inner = whole["nodeGroups"].as_array().unwrap().iter().find(|group| group["name"] == "Inner").unwrap();
    let [ramp, _, info, paint, uses, surface] = nodes.iter().map(|id| node(&doc, id)).collect::<Vec<_>>().try_into().unwrap();
    assert_eq!(ramp["values"]["ramp"]["stops"][1], json!({ "position": 0.75, "color": { "rgbFloat": [0.5, 0.25, 0.125], "alpha": 0.5 } }));
    assert_eq!(info["values"]["Object"], camera);
    assert_eq!(paint["values"]["Material"], rust["id"]);
    assert_eq!(uses["values"], json!({ "group": inner["id"], "Target": named(&doc, "Cube")["id"] }));
    assert_eq!(surface["values"]["Emission Color"], json!({ "rgbFloat": [2.0, 1.0, 0.5] }));
    assert_eq!(surface["inputs"].as_array().unwrap().iter().find(|input| input["id"] == "Base Color").unwrap()["default"]["rgbFloat"][0], 0.8);
    assert_eq!(inner["inputs"][0]["default"], camera);
    let links = group(&doc, &rust["shader"])["links"].clone();
    assert!(links.as_array().unwrap().iter().any(|link| link["from"] == ramp["id"] && link["to"] == surface["id"]), "{links}");
    let modifier = named(&doc, "Cube")["modifiers"][0].clone();
    assert_eq!(modifier["inputs"], json!({ "Source": camera }));

    // Written back as it is read: each value, each link, the modifier.
    let before = doc.scene().clone();
    for id in &nodes {
        for (socket, value) in node(&doc, id)["values"].as_object().unwrap() {
            run(&mut doc, "node.setValue", json!({ "id": id, "socket": socket, "value": value }));
        }
    }
    for link in links.as_array().unwrap() {
        run(&mut doc, "node.link", link.clone());
    }
    let mut same = modifier.clone();
    same.as_object_mut().unwrap().remove("kind");
    run(&mut doc, "modifier.set", same);
    assert_eq!(doc.scene().materials, before.materials);
    assert_eq!(doc.scene().objects, before.objects);
    for (now, was) in doc.scene().node_groups.iter().zip(&before.node_groups) {
        assert_eq!(now.nodes, was.nodes);
        assert_eq!(now.links.len(), was.links.len());
    }
    // A second node of the same kind takes the first's values whole.
    for id in &nodes {
        let first = node(&doc, id);
        let of = read(&doc)["nodeGroups"].as_array().unwrap().iter().find(|group| group["nodes"].as_array().unwrap().contains(&first)).unwrap()["id"]
            .clone();
        let copy = run(&mut doc, "node.addNode", json!({ "id": of, "kind": first["kind"], "values": first["values"] }));
        assert_eq!(copy.as_object().unwrap().len(), 1, "{copy}");
        assert_eq!(node(&doc, &copy["id"])["values"], first["values"]);
    }
}

#[test]
fn an_agent_changes_a_groups_nodes_links_and_interface() {
    let (mut doc, nodes) = graph();
    let shape = read(&doc)["nodeGroups"].as_array().unwrap().iter().find(|group| group["name"] == "Shape").unwrap()["id"].clone();
    assert_eq!(run(&mut doc, "node.renameGroup", json!({ "id": shape, "name": "Form" })), json!({}));
    assert_eq!(run(&mut doc, "node.addOutput", json!({ "id": shape, "name": "Mask", "kind": "float" })), json!({}));
    let read_back = group(&doc, &shape);
    assert_eq!((&read_back["name"], &read_back["outputs"][0]["name"]), (&json!("Form"), &json!("Mask")));
    run(&mut doc, "node.removeOutput", json!({ "id": shape, "name": "Mask" }));
    run(&mut doc, "node.removeInput", json!({ "id": shape, "name": "Source" }));
    let read_back = group(&doc, &shape);
    assert_eq!((&read_back["inputs"], &read_back["outputs"]), (&json!([]), &json!([])));

    // A zone is two nodes, joined; an item goes through both.
    let zone = run(&mut doc, "node.addNode", json!({ "id": shape, "kind": "repeatInput" }));
    assert_eq!(node(&doc, &zone["id"])["zone"]["pair"], zone["output"]);
    run(&mut doc, "node.addZoneItem", json!({ "id": zone["id"], "name": "Count", "kind": "int" }));
    assert_eq!(node(&doc, &zone["output"])["zone"]["items"][1]["name"], "Count");
    assert_eq!(node(&doc, &zone["id"])["values"], json!({}), "a zone's pair is read in `zone`, not as a value to set");
    run(&mut doc, "node.removeZoneItem", json!({ "id": zone["output"], "name": "Count" }));
    let removed = run(&mut doc, "node.removeNodes", json!({ "ids": [zone["id"]] }));
    assert_eq!(removed, json!({ "removed": [zone["id"], zone["output"]] }));

    let (ramp, surface) = (&nodes[0], &nodes[5]);
    assert_eq!(run(&mut doc, "node.unlink", json!({ "to": surface, "toSocket": "Base Color" })), json!({ "removed": 1 }));
    run(&mut doc, "node.setValue", json!({ "id": ramp, "socket": "ramp", "value": null }));
    assert_eq!(node(&doc, ramp)["values"], json!({}), "null puts the default back");

    // What a kind takes: one kind whole, a tree's kinds by name.
    let one = run(&mut doc, "node.describe", json!({ "kind": "principledVolume" }));
    let color = one["inputs"].as_array().unwrap().iter().find(|input| input["id"] == "Color").unwrap();
    assert_eq!(color["default"], json!({ "rgbFloat": [0.5, 0.5, 0.5] }), "{one}");
    let every = run(&mut doc, "node.describe", json!({ "tree": "shader" }));
    let kinds = every["kinds"].as_array().unwrap();
    assert!(kinds.len() > 20 && kinds.iter().all(|kind| kind["title"].is_string() && kind.get("inputs").is_none()), "{every}");
}

#[test]
fn another_spelling_is_refused_saying_the_one_form() {
    let (mut doc, nodes) = graph();
    let groups = read(&doc)["nodeGroups"].clone();
    let (look, cube) = (groups[0]["id"].clone(), named(&doc, "Cube")["id"].clone());
    let [ramp, _, info, _, uses, surface] = nodes.try_into().unwrap();
    for (command, params, says) in [
        ("node.addNode", json!({ "group": look, "kind": "value" }), "`id`"),
        ("node.addNode", json!({ "id": groups[0]["name"], "kind": "value" }), "\"nodeGroup:<n>\""),
        ("node.newGroup", json!({ "tree": "geometry", "object": cube }), "`object` is no parameter"),
        ("node.newGroup", json!({ "tree": "geometry", "values": { "Density": 1 } }), "shader group's first node"),
        ("node.newGroup", json!({ "tree": "shader", "world": true, "values": { "Thickness": 1 } }), "`Density`"),
        ("node.setValue", json!({ "id": look, "socket": "Density", "value": 1 }), "\"node:<n>\""),
        ("node.setValue", json!({ "id": surface, "socket": "Roughness" }), "`value` is required"),
        (
            "node.setValue",
            json!({ "id": surface, "socket": "Roughness", "value": "rough" }),
            "`Roughness` of Principled BSDF got \"rough\": it takes a number",
        ),
        ("node.setValue", json!({ "id": surface, "socket": "Base Color", "value": [1, 0, 0] }), "rgbFloat"),
        ("node.setValue", json!({ "id": ramp, "socket": "ramp", "value": { "elements": [[0, [1, 0, 0]]] } }), "stops"),
        ("node.setValue", json!({ "id": info, "socket": "Object", "value": 1 }), "\"object:<n>\""),
        ("node.setValue", json!({ "id": uses, "socket": "group", "value": "Inner" }), "\"nodeGroup:<n>\""),
        ("node.link", json!({ "from": info, "fromSocket": "Geometry", "to": surface, "toSocket": "Base Color" }), "of one group"),
        ("node.removeNodes", json!({ "ids": [info, surface] }), "of one group"),
        ("node.unlink", json!({ "to": "node:99999", "toSocket": "Fac" }), "not-found"),
    ] {
        let said = refused(&mut doc, command, params.clone());
        assert!(said.contains(says), "{command} {params} says {says}: {said}");
    }
}

/// An image node added with its picture keeps it as one given the picture afterwards does.
#[test]
fn an_image_node_added_with_its_image_has_it() {
    let mut doc = SceneDocument::create("Image.kscene", 32, 18).unwrap();
    let picture = doc.execute("render.image", json!({ "samples": 1 })).unwrap()["base64"].clone();
    doc.execute("material.setTexture", json!({ "material": "Material", "base64": picture })).unwrap();
    let image = read(&doc)["images"][0]["asset"].clone();
    assert!(image.as_str().unwrap().starts_with("kition-asset:"), "{image}");
    let look = run(&mut doc, "node.newGroup", json!({ "tree": "shader" }))["id"].clone();
    let after = run(&mut doc, "node.addNode", json!({ "id": look, "kind": "imageTexture" }))["id"].clone();
    run(&mut doc, "node.setValue", json!({ "id": after, "socket": "Image", "value": image }));
    let with = run(&mut doc, "node.addNode", json!({ "id": look, "kind": "imageTexture", "values": { "Image": image } }))["id"].clone();
    assert_eq!(node(&doc, &with)["values"], node(&doc, &after)["values"]);
    let nodes = &doc.scene().node_groups[0].nodes;
    assert_eq!(nodes[nodes.len() - 1].values, nodes[nodes.len() - 2].values, "kept alike");
    let missing = format!("kition-asset:{}", "0".repeat(64));
    let said = refused(&mut doc, "node.addNode", json!({ "id": look, "kind": "imageTexture", "values": { "Image": missing } }));
    assert!(said.contains("not-found"), "{said}");
}
