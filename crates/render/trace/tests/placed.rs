//! A mesh that stands in many places is traced as if each place had an object of its own.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_scene_model::glam::{Mat4, Quat, Vec3, Vec4};
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::placements::Placements;
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};
use serde_json::{Value, json};

const SIZE: u32 = 96;

/// A floor with a chrome ball on it in the sun, seen from in front and above.
fn stage() -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 0.035, ..Camera::default() }));
    let eye = scene.object_mut(camera).unwrap();
    (eye.location, eye.rotation) = (Vec3::new(0.0, -6.0, 3.0), Vec3::new(65.0, 0.0, 0.0));
    scene.camera = Some(camera);
    scene.world.strength = 0.3;
    (scene.render.width, scene.render.height) = (SIZE, SIZE);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 4.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(30.0, 20.0, 0.0);
    scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 8.0 }.build().unwrap()));
    let mut ball = Primitive::UvSphere { radius: 0.7, segments: 32, rings: 16 }.build().unwrap();
    ball.smooth = true;
    let ball = scene.add_object("Ball", ObjectData::mesh(ball));
    let chrome = scene.add_material("Chrome");
    let material = scene.material_mut(chrome).unwrap();
    (material.metallic, material.roughness) = (1.0, 0.05);
    let ball = scene.object_mut(ball).unwrap();
    (ball.material, ball.location) = (Some(chrome), Vec3::new(0.0, 0.6, 0.7));
    scene
}

/// A matt material whose colour is what `node` gives.
fn painted(scene: &mut Scene, node: (&str, &str, Value)) -> Id {
    let (kind, socket, values) = node;
    let ids = [(); 4].map(|()| scene.take_id());
    let make = |id: Id, kind: &str, values: Value| Node {
        id,
        kind: kind.into(),
        location: [0.0; 2],
        values: values.as_object().unwrap().clone().into_iter().collect(),
    };
    let link = |from: Id, from_socket: &str, to: Id, to_socket: &str| Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() };
    let group = NodeGroup {
        id: ids[0],
        name: "Painted".into(),
        tree: Tree::Shader,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: vec![make(ids[1], kind, values), make(ids[2], "diffuseBsdf", json!({})), make(ids[3], "materialOutput", json!({}))],
        links: vec![link(ids[1], socket, ids[2], "Color"), link(ids[2], "BSDF", ids[3], "Surface")],
    };
    group.validate(&[]).unwrap();
    scene.node_groups.push(group);
    let material = scene.add_material("Painted");
    scene.material_mut(material).unwrap().shader = Some(ids[0]);
    material
}

const COLOURS: [[f32; 4]; 4] = [[0.8, 0.1, 0.1, 1.0], [0.1, 0.7, 0.1, 1.0], [0.1, 0.2, 0.9, 1.0], [0.8, 0.7, 0.1, 1.0]];

fn places() -> Vec<Mat4> {
    let at = |x: f32, y: f32, turn: f32, size: f32| {
        Mat4::from_scale_rotation_translation(Vec3::splat(size), Quat::from_rotation_z(turn), Vec3::new(x, y, 0.4 * size))
    };
    vec![at(-1.4, -0.4, 0.3, 1.0), at(1.3, -0.6, 0.9, 0.8), at(-0.4, -1.3, 0.0, 0.6), at(1.2, 1.4, 1.2, 1.5)]
}

fn cube() -> ObjectData {
    ObjectData::mesh(Primitive::Cube { size: 0.8 }.build().unwrap())
}

/// Cubes that are one object with four places, coloured by `node`.
fn together(node: (&str, &str, Value)) -> Scene {
    let mut scene = stage();
    let material = painted(&mut scene, node);
    let cubes = scene.add_object("Cubes", cube());
    let object = scene.object_mut(cubes).unwrap();
    (object.material, object.location) = (Some(material), Vec3::new(0.0, 0.0, 0.0));
    let colours = COLOURS.map(Vec4::from).to_vec();
    object.placed = Some(Arc::new(Placements { places: places(), values: vec![("hue".into(), colours)] }));
    scene
}

/// The same cubes as four objects.
fn apart() -> Scene {
    let mut scene = stage();
    for (place, colour) in places().into_iter().zip(COLOURS) {
        let material = painted(&mut scene, ("rgb", "Color", json!({ "Color": colour })));
        let id = scene.add_object("Cube", cube());
        let object = scene.object_mut(id).unwrap();
        let (size, _, at) = place.to_scale_rotation_translation();
        let turn = place.transform_vector3(Vec3::X);
        (object.material, object.location, object.scale) = (Some(material), at, size);
        object.rotation = Vec3::new(0.0, 0.0, turn.y.atan2(turn.x).to_degrees());
    }
    scene
}

fn draw(scene: &Scene) -> Vec<Vec3> {
    let options = TraceOptions { samples: 24, bounces: 4, denoise: false, seed: 3, clamp_indirect: 0.0, volume_bounces: 0, passes: false };
    let mut tracer = Tracer::new(scene, options).unwrap();
    tracer.finish();
    tracer.linear()
}

/// How far two pictures are apart on the average.
fn apart_by(a: &[Vec3], b: &[Vec3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (*a - *b).abs().element_sum() / 3.0).sum::<f32>() / a.len() as f32
}

#[test]
fn places_look_like_objects_of_their_own() {
    let (one, four) = (draw(&together(("attribute", "Color", json!({ "Name": "hue", "attributeType": "instancer" })))), draw(&apart()));
    // The rays are the same: only their rounding differs.
    let mean = apart_by(&one, &four);
    assert!(mean < 2e-3, "{mean}");
    assert!(apart_by(&one, &draw(&stage())) > 0.02);
}

#[test]
fn each_place_has_a_number_of_its_own() {
    let scene = together(("objectData", "Random", json!({})));
    let mut single = scene.clone();
    let object = single.objects.iter_mut().find(|object| object.placed.is_some()).unwrap();
    object.placed = Some(Arc::new(Placements { places: places()[..1].to_vec(), values: Vec::new() }));
    assert!(apart_by(&draw(&scene), &draw(&single)) > 0.01);
}
