//! What a drawn look is made of, path traced: light turned into tones, an outline, and a lamp
//! whose light nothing keeps off.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::{Camera, Id, Light, LightKind, Modifier, ModifierKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};
use serde_json::{Value, json};

const SIZE: u32 = 64;
const BALL: Primitive = Primitive::UvSphere { radius: 1.0, segments: 64, rings: 32 };
const DARK: Vec3 = Vec3::new(0.0, 0.0, 0.25);

/// A scene seen from 10 m straight above, 4 m across, in the light of a sun that leans `lean`
/// degrees to the right.
fn scene(lean: f32) -> (Scene, Id) {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 4.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location.z = 10.0;
    scene.camera = Some(camera);
    scene.world.strength = 0.0;
    (scene.render.width, scene.render.height) = (SIZE, SIZE);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: std::f32::consts::PI, radius: 0.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(0.0, lean, 0.0);
    (scene, sun)
}

/// A material of nodes (their kind and values, numbered from 1) and links; the last node is the output.
fn material(scene: &mut Scene, nodes: &[(&str, Value)], links: &[(u32, &str, u32, &str)]) -> Id {
    let first = scene.take_id();
    let ids: Vec<Id> = nodes.iter().map(|_| scene.take_id()).collect();
    let values = |values: &Value| values.as_object().unwrap().clone().into_iter().collect();
    let nodes = nodes.iter().zip(&ids).map(|((kind, v), id)| Node { id: *id, kind: (*kind).into(), location: [0.0; 2], values: values(v) }).collect();
    let id = |number: u32| ids[number as usize - 1];
    let link = |&(from, from_socket, to, to_socket): &(u32, &str, u32, &str)| Link {
        from: id(from),
        from_socket: from_socket.into(),
        to: id(to),
        to_socket: to_socket.into(),
    };
    let links = links.iter().map(link).collect();
    let group = NodeGroup { id: first, name: "Drawn".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links };
    group.validate(&[]).unwrap();
    scene.node_groups.push(group);
    let material = scene.add_material("Drawn");
    scene.material_mut(material).unwrap().shader = Some(first);
    material
}

fn put(scene: &mut Scene, name: &str, primitive: Primitive, at: Vec3, material: Id) -> Id {
    let mut mesh = primitive.build().unwrap();
    mesh.smooth = true;
    let id = scene.add_object(name, ObjectData::mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    (object.location, object.material) = (at, Some(material));
    id
}

/// White where the light on a white surface is over a half, else a dark blue.
fn two_tones(scene: &mut Scene) -> Id {
    material(
        scene,
        &[
            ("diffuseBsdf", json!({ "Color": [1.0, 1.0, 1.0, 1.0] })),
            ("shaderToRgb", json!({})),
            ("math", json!({ "operation": "greaterThan", "Value_001": 0.5 })),
            ("mixColor", json!({ "A": [0.0, 0.0, 0.25, 1.0], "B": [1.0, 1.0, 1.0, 1.0] })),
            ("emission", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "BSDF", 2, "Shader"), (2, "Color", 3, "Value"), (3, "Value", 4, "Factor"), (4, "Result", 5, "Color"), (5, "Emission", 6, "Surface")],
    )
}

/// The picture's light at places (x, y) of the ground.
fn seen<const N: usize>(scene: &Scene, places: [(f32, f32); N]) -> [Vec3; N] {
    let mut tracer = Tracer::new(scene, TraceOptions { samples: 16, bounces: 2, denoise: false, ..Default::default() }).unwrap();
    tracer.finish();
    let picture = tracer.linear();
    let pixel = |v: f32| ((v / 4.0 + 0.5) * SIZE as f32) as usize;
    places.map(|(x, y)| picture[pixel(-y) * SIZE as usize + pixel(x)])
}

fn close(found: Vec3, expected: Vec3) {
    assert!(found.abs_diff_eq(expected, 2e-3), "{found}, not {expected}");
}

#[test]
fn light_on_a_surface_makes_two_tones_and_a_shadow_is_one_of_them() {
    let (mut scene, sun) = scene(-45.0);
    let tones = two_tones(&mut scene);
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, tones);
    put(&mut scene, "Lid", Primitive::Plane { size: 1.0 }, Vec3::new(-1.0, 0.0, 1.0), tones);
    let [lid, under, open] = seen(&scene, [(-1.0, 0.0), (0.0, 0.0), (1.2, 0.0)]);
    close(lid, Vec3::ONE);
    close(under, DARK);
    close(open, Vec3::ONE);
    scene.object_mut(sun).unwrap().casts_shadow = false;
    close(seen(&scene, [(0.0, 0.0)])[0], Vec3::ONE);
    // Lit from straight above, a ball is brighter than a half where its slope is under 60°: out to 0.866.
    scene.object_mut(sun).unwrap().rotation = Vec3::ZERO;
    put(&mut scene, "Ball", BALL, Vec3::Z, tones);
    let [inside, outside] = seen(&scene, [(0.8, 0.0), (0.93, 0.0)]);
    close(inside, Vec3::ONE);
    close(outside, DARK);
}

#[test]
fn the_world_s_light_is_in_the_tones() {
    let (mut scene, sun) = scene(0.0);
    scene.object_mut(sun).unwrap().hidden = true;
    let tones = two_tones(&mut scene);
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, tones);
    scene.world.strength = 1.0;
    for (sky, expected) in [(0.4, DARK), (0.6, Vec3::ONE)] {
        scene.world.color = Vec3::splat(sky);
        close(seen(&scene, [(0.3, 0.4)])[0], expected);
    }
}

#[test]
fn a_shell_turned_inside_out_draws_an_outline() {
    let (mut scene, _) = scene(0.0);
    let tones = two_tones(&mut scene);
    let ink = material(
        &mut scene,
        &[
            ("geometryInfo", json!({})),
            ("emission", json!({ "Color": [0.0, 1.0, 0.0, 1.0] })),
            ("transparentBsdf", json!({})),
            ("mixShader", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "Backfacing", 4, "Fac"), (2, "Emission", 4, "Shader"), (3, "BSDF", 4, "Shader_001"), (4, "Shader", 5, "Surface")],
    );
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, tones);
    put(&mut scene, "Ball", BALL, Vec3::Z * 2.0, tones);
    let shell = put(&mut scene, "Shell", BALL, Vec3::Z * 2.0, ink);
    let turned = ModifierKind::Solidify { thickness: -0.1, offset: -1.0, rim: false, outer: false, inner: true };
    let shell = scene.object_mut(shell).unwrap();
    shell.modifiers.push(Modifier::new(turned));
    // A path looks for the sun from under the shell, where it is all ink.
    shell.casts_shadow = false;
    let [ball, line, floor] = seen(&scene, [(0.5, 0.5), (1.05, 0.0), (1.4, 0.0)]);
    close(line, Vec3::Y);
    close(floor, Vec3::ONE);
    // The ball is under the shell's near side, which is not there: its light passes.
    close(ball, Vec3::ONE);
}
