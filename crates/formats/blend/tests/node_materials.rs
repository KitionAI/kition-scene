//! Materials made of nodes, curves with a material, and shape keys, read from a small file made for
//! this test (cut down to the blocks the reader looks at).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::node_tree::{Node, NodeGroup};
use kition_scene_model::{Material, Scene};
use serde_json::json;

fn scene() -> Scene {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/node-materials.blend")).unwrap();
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    scene
}

fn material<'a>(scene: &'a Scene, object: &str) -> &'a Material {
    scene.material(scene.object_named(object).unwrap().material.unwrap()).unwrap()
}

fn shader<'a>(scene: &'a Scene, object: &str) -> &'a NodeGroup {
    scene.node_group(material(scene, object).shader.unwrap()).unwrap()
}

/// The node that feeds an input of another.
fn feeding<'a>(group: &'a NodeGroup, to: &Node, socket: &str) -> &'a Node {
    let link = group.links.iter().find(|link| link.to == to.id && link.to_socket == socket).unwrap();
    group.node(link.from).unwrap()
}

fn only<'a>(group: &'a NodeGroup, kind: &str) -> &'a Node {
    let found: Vec<&Node> = group.nodes.iter().filter(|node| node.kind == kind).collect();
    assert_eq!(found.len(), 1, "{kind}: {:?}", group.nodes);
    found[0]
}

#[test]
fn a_material_made_of_nodes_keeps_them() {
    let scene = scene();
    let group = shader(&scene, "Panel");
    let surface = only(group, "principledBsdf");
    assert_eq!(surface.values.get("Coat Weight").and_then(|value| value.as_f64()), Some(0.5));
    // The base goes through a ramp to a noise that sits in a group there, past a reroute; the bump
    // reads the same noise.
    let ramp = feeding(group, surface, "Base Color");
    let bump = feeding(group, surface, "Normal");
    assert_eq!((ramp.kind.as_str(), bump.kind.as_str()), ("colorRamp", "bump"));
    let noise = only(group, "noiseTexture");
    assert_eq!(feeding(group, ramp, "Fac").id, noise.id);
    assert_eq!(feeding(group, bump, "Height").id, noise.id);
    // The group's own input gives the noise its scale.
    assert_eq!(noise.values.get("Scale"), Some(&json!(7.0)));
    assert_eq!(noise.values.get("Detail"), Some(&json!(3.0)));
}

#[test]
fn a_surface_that_is_no_principled_one_comes_in_whole() {
    let scene = scene();
    let group = shader(&scene, "Shade");
    let sum = only(group, "addShader");
    let kinds: Vec<&str> = group.links.iter().filter(|link| link.to == sum.id).map(|link| group.node(link.from).unwrap().kind.as_str()).collect();
    assert_eq!(kinds, ["translucentBsdf", "emission"]);
    assert_eq!(only(group, "emission").values.get("Strength"), Some(&json!(2.0)));
}

#[test]
fn a_material_its_fields_can_hold_gets_no_nodes() {
    let scene = scene();
    let plain = material(&scene, "Keyed");
    assert!(plain.shader.is_none());
    assert_eq!((plain.base_color[2], plain.roughness), (0.4, 0.7));
}

#[test]
fn a_curve_keeps_its_material() {
    let scene = scene();
    let ink = material(&scene, "Line");
    assert_eq!((ink.name.as_str(), ink.base_color[0]), ("Ink", 0.05));
}

#[test]
fn shape_keys_come_in_with_their_values() {
    let scene = scene();
    let keys = &scene.object_named("Keyed").unwrap().mesh().unwrap().shape_keys;
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].name.as_str(), keys[0].value), ("Lifted", 0.25));
    assert_eq!(keys[0].offsets.iter().map(|offset| offset.z).collect::<Vec<f32>>(), [0.0, 0.0, 1.0, 0.0]);
}
