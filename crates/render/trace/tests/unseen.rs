//! An object that something does not see is, for that, not there, and there for the rest; and a sky
//! made of nodes is seen and lights as the nodes say.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::{Camera, Id, ObjectData, Primitive, Scene, Unseen};
use kition_scene_trace::{TraceOptions, Tracer};
use serde_json::json;

fn plane(scene: &mut Scene, name: &str, size: f32, at: Vec3, turn: Vec3) -> Id {
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Plane { size }.build().unwrap()));
    let material = scene.add_material(name);
    let object = scene.object_mut(id).unwrap();
    (object.location, object.rotation, object.material) = (at, turn, Some(material));
    id
}

/// A dark scene seen by a camera at `at` turned by `turn`, in a frame half a metre wide.
fn seen_from(at: Vec3, turn: Vec3) -> Scene {
    let mut scene = Scene::empty();
    scene.world.color = Vec3::ZERO;
    (scene.render.width, scene.render.height) = (8, 8);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 0.5, ..Camera::default() }));
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (at, turn);
    scene.camera = Some(camera);
    scene
}

/// The mean of the picture.
fn seen(scene: &Scene) -> Vec3 {
    let mut tracer = Tracer::new(scene, TraceOptions { samples: 64, bounces: 4, ..Default::default() }).unwrap();
    tracer.finish();
    let picture = tracer.linear();
    picture.iter().sum::<Vec3>() / picture.len() as f32
}

/// The light in the picture with a glowing panel that everything sees, and with one that this
/// does not.
fn with_and_without(mut scene: Scene, panel: Id, unseen: Unseen) -> (f32, f32) {
    let glow = scene.object(panel).unwrap().material.unwrap();
    let material = scene.material_mut(glow).unwrap();
    (material.base_color, material.emission, material.emission_strength) = ([0.0, 0.0, 0.0, 1.0], Vec3::ONE, 4.0);
    let with = seen(&scene).y;
    scene.object_mut(panel).unwrap().unseen = unseen;
    (with, seen(&scene).y)
}

/// A panel two metres over a white floor, seen from above.
fn over_a_floor() -> (Scene, Id) {
    let mut scene = seen_from(Vec3::Z * 10.0, Vec3::ZERO);
    plane(&mut scene, "Floor", 20.0, Vec3::ZERO, Vec3::ZERO);
    let panel = plane(&mut scene, "Panel", 2.0, Vec3::Z * 2.0, Vec3::ZERO);
    (scene, panel)
}

#[test]
fn a_panel_the_camera_does_not_see_still_lights_the_floor() {
    let (scene, panel) = over_a_floor();
    let (with, without) = with_and_without(scene, panel, Unseen { by_camera: true, ..Default::default() });
    assert!((with - 4.0).abs() < 0.05, "the panel itself {with}");
    // The floor under it: the form factor of a square of side 2 at a distance of 2 is 0.239, and
    // the default material gives back about 0.8 of it.
    assert!((0.6..0.9).contains(&without), "the floor under it {without}");
}

#[test]
fn matt_surfaces_get_no_light_from_what_they_do_not_see() {
    let (mut scene, panel) = over_a_floor();
    // The camera looks past the panel.
    scene.object_mut(panel).unwrap().location.x = 1.5;
    let (with, without) = with_and_without(scene, panel, Unseen { by_diffuse: true, by_glossy: true, ..Default::default() });
    assert!(with > 0.3 && without < with * 0.01, "{with} with it, {without} without");
}

#[test]
fn a_mirror_does_not_show_what_glossy_surfaces_do_not_see() {
    let mut scene = seen_from(Vec3::new(3.0, 0.0, 3.0), Vec3::new(0.0, 45.0, 0.0));
    let mirror = plane(&mut scene, "Mirror", 4.0, Vec3::ZERO, Vec3::ZERO);
    let material = scene.object(mirror).unwrap().material.unwrap();
    let material = scene.material_mut(material).unwrap();
    (material.base_color, material.metallic, material.roughness) = ([1.0; 4], 1.0, 0.0);
    let panel = plane(&mut scene, "Panel", 2.0, Vec3::new(-2.0, 0.0, 2.0), Vec3::new(0.0, 135.0, 0.0));
    let (with, without) = with_and_without(scene, panel, Unseen { by_glossy: true, ..Default::default() });
    assert!(with > 3.5 && without == 0.0, "{with} with it, {without} without");
}

#[test]
fn glass_does_not_show_what_is_unseen_through_it() {
    let (mut scene, panel) = over_a_floor();
    let pane = scene.add_object("Pane", ObjectData::mesh(Primitive::Cube { size: 1.0 }.build().unwrap()));
    let glass = scene.add_material("Glass");
    let material = scene.material_mut(glass).unwrap();
    (material.base_color, material.transmission, material.roughness) = ([1.0; 4], 1.0, 0.0);
    let object = scene.object_mut(pane).unwrap();
    (object.location, object.material) = (Vec3::Z * 5.0, Some(glass));
    let unseen = Unseen { by_transmission: true, by_diffuse: true, by_glossy: true, ..Default::default() };
    let (with, without) = with_and_without(scene, panel, unseen);
    assert!(with > 3.0 && without < 0.01, "{with} with it, {without} without");
}

/// A shader group whose surface is a light of the colour that a node's output gives.
fn sky(scene: &mut Scene, node: Node, output: &str) {
    let (id, shine, end) = (scene.take_id(), scene.take_id(), scene.take_id());
    let mut group = NodeGroup::shader(id, "Sky", shine, end);
    let light = group.node_mut(shine).unwrap();
    light.kind = "emission".into();
    light.values = [("Strength".to_owned(), json!(1.0))].into();
    group.links = vec![
        Link { from: node.id, from_socket: output.into(), to: shine, to_socket: "Color".into() },
        Link { from: shine, from_socket: "Emission".into(), to: end, to_socket: "Surface".into() },
    ];
    group.nodes.push(node);
    scene.node_groups.push(group);
    scene.world.surface = Some(id);
}

fn node(scene: &mut Scene, kind: &str, values: &[(&str, serde_json::Value)]) -> Node {
    let values = values.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
    Node { id: scene.take_id(), kind: kind.into(), location: [0.0, 0.0], values }
}

#[test]
fn a_sky_of_nodes_has_the_colour_of_each_direction() {
    let look = |turn: Vec3, strength: f32, rotation: f32| {
        let mut scene = seen_from(Vec3::ZERO, turn);
        let direction = node(&mut scene, "textureCoordinate", &[]);
        sky(&mut scene, direction, "Generated");
        (scene.world.strength, scene.world.rotation) = (strength, rotation);
        seen(&scene)
    };
    let close = |found: Vec3, expected: Vec3| assert!((found - expected).abs().max_element() < 0.01, "{found}, not {expected}");
    // Its coordinates are the direction, and there is no light less than none.
    close(look(Vec3::new(90.0, 0.0, 0.0), 1.0, 0.0), Vec3::Y);
    close(look(Vec3::new(90.0, 0.0, -90.0), 3.0, 0.0), Vec3::X * 3.0);
    close(look(Vec3::new(180.0, 0.0, 0.0), 1.0, 0.0), Vec3::Z);
    close(look(Vec3::ZERO, 1.0, 0.0), Vec3::ZERO);
    // Turned about the up axis as an image is.
    let turned = look(Vec3::new(90.0, 0.0, 0.0), 1.0, 90.0);
    assert!((turned.x - 1.0).abs() < 0.01 || turned.max_element() < 0.01, "{turned}");
}

#[test]
fn an_even_sky_of_nodes_lights_as_the_world_colour_does() {
    let floor = |by_nodes: bool| {
        let mut scene = seen_from(Vec3::Z * 5.0, Vec3::ZERO);
        plane(&mut scene, "Floor", 4.0, Vec3::ZERO, Vec3::ZERO);
        scene.world.color = Vec3::new(0.25, 0.5, 1.0);
        if by_nodes {
            let even = node(&mut scene, "rgb", &[("Color", json!([0.25, 0.5, 1.0, 1.0]))]);
            sky(&mut scene, even, "Color");
            scene.world.color = Vec3::ZERO;
        }
        seen(&scene)
    };
    let (plain, nodes) = (floor(false), floor(true));
    assert!((nodes / plain - Vec3::ONE).abs().max_element() < 0.01, "{nodes}, not {plain}");
}

#[test]
fn a_sky_can_look_another_way_to_the_camera_than_it_lights() {
    // The camera sees a red sky; what the sky lights is blue.
    let mut scene = seen_from(Vec3::Z * 5.0, Vec3::ZERO);
    let ray = node(&mut scene, "lightPath", &[]);
    let from = ray.id;
    let colours = node(&mut scene, "mixColor", &[("A", json!([0.0, 0.0, 1.0, 1.0])), ("B", json!([1.0, 0.0, 0.0, 1.0]))]);
    let to = colours.id;
    sky(&mut scene, colours, "Result");
    let group = scene.node_groups.last_mut().unwrap();
    group.nodes.push(ray);
    group.links.push(Link { from, from_socket: "Is Camera Ray".into(), to, to_socket: "Factor".into() });
    let sky = seen(&scene);
    assert!((sky - Vec3::X).abs().max_element() < 0.01, "{sky}");
    let floor = plane(&mut scene, "Floor", 4.0, Vec3::ZERO, Vec3::ZERO);
    let lit = seen(&scene);
    assert!(lit.x < 0.01 && lit.z > 0.5, "{lit}");
    // A mirror shows the sky that lights, not the one the camera sees.
    let material = scene.object(floor).unwrap().material.unwrap();
    let material = scene.material_mut(material).unwrap();
    (material.metallic, material.roughness, material.base_color) = (1.0, 0.0, [1.0; 4]);
    let mirrored = seen(&scene);
    assert!((mirrored - Vec3::Z).abs().max_element() < 0.02, "{mirrored}");
}

#[test]
fn a_glow_that_hides_nothing_is_added_to_what_is_behind_it() {
    // A clear card that glows, as a halo is made, a metre over a panel that glows by itself.
    let mut scene = seen_from(Vec3::Z * 5.0, Vec3::ZERO);
    let behind = plane(&mut scene, "Behind", 4.0, Vec3::ZERO, Vec3::ZERO);
    let glow = scene.object(behind).unwrap().material.unwrap();
    let material = scene.material_mut(glow).unwrap();
    (material.base_color, material.ior, material.emission, material.emission_strength) = ([0.0, 0.0, 0.0, 1.0], 1.0, Vec3::X, 0.5);
    let halo = plane(&mut scene, "Halo", 4.0, Vec3::Z, Vec3::ZERO);
    let nodes = [
        node(&mut scene, "transparentBsdf", &[]),
        node(&mut scene, "emission", &[("Color", json!([0.0, 1.0, 0.0, 1.0])), ("Strength", json!(0.25))]),
        node(&mut scene, "addShader", &[]),
        node(&mut scene, "materialOutput", &[]),
    ];
    let [clear, light, sum, out] = nodes.each_ref().map(|node| node.id);
    let link = |from: Id, from_socket: &str, to: Id, to_socket: &str| Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() };
    let id = scene.take_id();
    scene.node_groups.push(NodeGroup {
        id,
        name: "Halo".into(),
        tree: kition_scene_model::node_tree::Tree::Shader,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: nodes.to_vec(),
        links: vec![link(clear, "BSDF", sum, "Shader"), link(light, "Emission", sum, "Shader_001"), link(sum, "Shader", out, "Surface")],
    });
    let material = scene.object(halo).unwrap().material.unwrap();
    scene.material_mut(material).unwrap().shader = Some(id);
    let both = seen(&scene);
    assert!((both - Vec3::new(0.5, 0.25, 0.0)).abs().max_element() < 0.01, "{both}");
}
