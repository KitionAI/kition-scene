//! What a drawn look is made of, in the fast renderer: light turned into tones, outlines, sheets
//! with holes, and nodes that follow the camera.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::uv_sets::UvSet;
use kition_scene_model::{Camera, Id, Image, Light, LightKind, Modifier, ModifierKind, ObjectData, Primitive, Scene};
use kition_scene_raster::{RenderOptions, render_camera_passes};
use serde_json::{Value, json};

const SIZE: u32 = 64;

/// A scene seen from 10 m straight above, 4 m across, in no light of the world's.
fn scene() -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 4.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location.z = 10.0;
    scene.camera = Some(camera);
    scene.world.strength = 0.0;
    (scene.render.width, scene.render.height) = (SIZE, SIZE);
    scene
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

/// A sun of irradiance π that leans `lean` degrees to the right.
fn sun(scene: &mut Scene, lean: f32) -> Id {
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: std::f32::consts::PI, radius: 0.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(0.0, lean, 0.0);
    sun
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

fn plain(scene: &mut Scene, color: [f32; 4]) -> Id {
    material(scene, &[("emission", json!({ "Color": color })), ("materialOutput", json!({}))], &[(1, "Emission", 2, "Surface")])
}

const BALL: Primitive = Primitive::UvSphere { radius: 1.0, segments: 64, rings: 32 };

/// The picture's light at places (x, y) of the ground.
fn seen<const N: usize>(scene: &Scene, shadows: bool, places: [(f32, f32); N]) -> [Vec3; N] {
    let canvas = render_camera_passes(scene, &RenderOptions { samples: 2, shadows, ambient_occlusion: false }, &mut Default::default()).unwrap();
    let pixel = |v: f32| ((v / 4.0 + 0.5) * SIZE as f32) as u32;
    places.map(|(x, y)| Vec3::from_slice(&canvas.pixel(pixel(x), pixel(-y)).unwrap()[..3]))
}

const DARK: Vec3 = Vec3::new(0.0, 0.0, 0.25);

fn close(found: Vec3, expected: Vec3) {
    assert!(found.abs_diff_eq(expected, 2e-3), "{found}, not {expected}");
}

#[test]
fn light_on_a_surface_makes_two_tones() {
    let mut scene = scene();
    let tones = two_tones(&mut scene);
    put(&mut scene, "Ball", BALL, Vec3::ZERO, tones);
    sun(&mut scene, 0.0);
    // Lit from straight above, the ball is brighter than a half where its slope is under 60°: out to 0.866.
    let [middle, inside, outside] = seen(&scene, false, [(0.0, 0.0), (0.8, 0.0), (0.93, 0.0)]);
    close(middle, Vec3::ONE);
    close(inside, Vec3::ONE);
    close(outside, DARK);
}

#[test]
fn a_shadow_is_one_of_the_tones_and_a_lamp_may_cast_none() {
    let mut scene = scene();
    let tones = two_tones(&mut scene);
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, tones);
    let grey = plain(&mut scene, [0.5, 0.5, 0.5, 1.0]);
    put(&mut scene, "Lid", Primitive::Plane { size: 1.0 }, Vec3::new(-1.0, 0.0, 1.0), grey);
    // Light from the upper left: the lid's shadow is a metre to its right.
    let sun = sun(&mut scene, -45.0);
    let [lid, under, open] = seen(&scene, true, [(-1.0, 0.0), (0.0, 0.0), (1.2, 0.0)]);
    close(lid, Vec3::splat(0.5));
    close(under, DARK);
    close(open, Vec3::ONE);
    scene.object_mut(sun).unwrap().casts_shadow = false;
    close(seen(&scene, true, [(0.0, 0.0)])[0], Vec3::ONE);
}

/// Ink on the sides turned away from the camera, nothing on those that face it.
fn ink(scene: &mut Scene) -> Id {
    material(
        scene,
        &[
            ("geometryInfo", json!({})),
            ("emission", json!({ "Color": [0.0, 1.0, 0.0, 1.0] })),
            ("transparentBsdf", json!({})),
            ("mixShader", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "Backfacing", 4, "Fac"), (2, "Emission", 4, "Shader"), (3, "BSDF", 4, "Shader_001"), (4, "Shader", 5, "Surface")],
    )
}

#[test]
fn a_shell_turned_inside_out_draws_an_outline_and_casts_no_shadow_of_its_front() {
    let mut scene = scene();
    let (paper, ink, tones) = (plain(&mut scene, [1.0, 0.0, 0.0, 1.0]), ink(&mut scene), two_tones(&mut scene));
    put(&mut scene, "Ball", BALL, Vec3::Z * 2.0, paper);
    let shell = put(&mut scene, "Shell", BALL, Vec3::Z * 2.0, ink);
    // Grown outwards by a tenth and turned over: seen from outside, its near half is the back of it.
    let turned = ModifierKind::Solidify { thickness: -0.1, offset: -1.0, rim: false, outer: false, inner: true };
    scene.object_mut(shell).unwrap().modifiers.push(Modifier::new(turned));
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, tones);
    sun(&mut scene, 0.0);
    let [ball, line, floor] = seen(&scene, true, [(0.5, 0.5), (1.05, 0.0), (1.4, 0.0)]);
    close(ball, Vec3::X);
    close(line, Vec3::Y);
    close(floor, Vec3::ONE);
}

/// A sheet that is there in every other square of a metre and gives `color`.
fn holed(scene: &mut Scene, color: [f32; 4]) -> Id {
    material(
        scene,
        &[
            ("textureCoordinate", json!({})),
            ("checkerTexture", json!({ "Scale": 1.0 })),
            ("transparentBsdf", json!({})),
            ("emission", json!({ "Color": color })),
            ("mixShader", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "Object", 2, "Vector"), (2, "Fac", 5, "Fac"), (3, "BSDF", 5, "Shader"), (4, "Emission", 5, "Shader_001"), (5, "Shader", 6, "Surface")],
    )
}

#[test]
fn a_sheet_with_holes_shows_and_lights_what_is_under_them() {
    let mut scene = scene();
    let (sheet, under, floor) = (holed(&mut scene, [0.0, 1.0, 0.0, 1.0]), holed(&mut scene, [1.0, 0.0, 0.0, 1.0]), two_tones(&mut scene));
    // Another sheet lies half a square over, under the first.
    put(&mut scene, "Sheet", Primitive::Plane { size: 8.0 }, Vec3::Z * 2.0, sheet);
    let other = put(&mut scene, "Under", Primitive::Plane { size: 8.0 }, Vec3::new(0.5, 0.0, 1.0), under);
    put(&mut scene, "Floor", Primitive::Plane { size: 8.0 }, Vec3::ZERO, floor);
    sun(&mut scene, 0.0);
    let places = [(0.25, 0.5), (0.75, 0.5), (1.25, 0.5), (1.75, 0.5)];
    let picture = seen(&scene, true, places);
    // Half a metre each: the first sheet, the first, then the other or the floor through a hole.
    let (own, holes) = if picture[0].y > 0.5 && picture[0].x < 0.5 { ([0, 1], [2, 3]) } else { ([2, 3], [0, 1]) };
    own.iter().for_each(|&at| close(picture[at], Vec3::Y));
    assert!(holes.iter().any(|&at| picture[at].abs_diff_eq(Vec3::X, 2e-3)), "{picture:?}");
    assert!(holes.iter().any(|&at| picture[at].abs_diff_eq(Vec3::ONE, 2e-3)), "light falls through both: {picture:?}");
    // Without the light through the holes the floor there is dark.
    scene.object_mut(other).unwrap().material = Some(sheet);
    scene.object_mut(other).unwrap().location.x = 1.0;
    let picture = seen(&scene, true, places);
    assert!(picture.iter().all(|color| color.abs_diff_eq(Vec3::Y, 2e-3)), "{picture:?}");
}

/// How much of it is there follows its texture coordinates: a normal bent all the way along them does
/// not point up at all, and the sheet lies flat.
#[test]
fn a_sheet_whose_holes_follow_its_texture_coordinates_shows_what_is_under_it() {
    let mut scene = scene();
    let sheet = material(
        &mut scene,
        &[
            ("normalMap", json!({ "Color": [1.0, 0.5, 0.5, 1.0] })),
            ("separateXyz", json!({})),
            ("transparentBsdf", json!({})),
            ("emission", json!({ "Color": [1.0, 0.0, 0.0, 1.0] })),
            ("mixShader", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "Normal", 2, "Vector"), (2, "Z", 5, "Fac"), (3, "BSDF", 5, "Shader"), (4, "Emission", 5, "Shader_001"), (5, "Shader", 6, "Surface")],
    );
    let floor = material(
        &mut scene,
        &[("emission", json!({ "Color": [0.0, 1.0, 0.0, 1.0] })), ("materialOutput", json!({}))],
        &[(1, "Emission", 2, "Surface")],
    );
    put(&mut scene, "Floor", Primitive::Plane { size: 4.0 }, Vec3::ZERO, floor);
    put(&mut scene, "Sheet", Primitive::Plane { size: 2.0 }, Vec3::Z, sheet);
    let [through, beside] = seen(&scene, false, [(0.0, 0.0), (1.5, 0.0)]);
    close(through, Vec3::Y);
    close(beside, Vec3::Y);
}

#[test]
fn nodes_follow_the_camera() {
    let mut scene = scene();
    let depth = material(
        &mut scene,
        &[("cameraData", json!({})), ("emission", json!({})), ("materialOutput", json!({}))],
        &[(1, "View Z Depth", 2, "Strength"), (2, "Emission", 3, "Surface")],
    );
    put(&mut scene, "Low", Primitive::Plane { size: 8.0 }, Vec3::ZERO, depth);
    put(&mut scene, "High", Primitive::Plane { size: 1.0 }, Vec3::Z * 4.0, depth);
    let [high, low] = seen(&scene, false, [(0.0, 0.0), (1.5, 0.0)]);
    close(high, Vec3::splat(6.0));
    close(low, Vec3::splat(10.0));
    // A normal in the camera's space, and back: up in the world is towards the camera, against its Z.
    let normal = material(
        &mut scene,
        &[
            ("geometryInfo", json!({})),
            ("vectorTransform", json!({ "transformType": "normal", "convertFrom": "world", "convertTo": "camera" })),
            ("vectorMath", json!({ "operation": "multiply", "Vector_001": [0.0, 0.0, -1.0] })),
            ("emission", json!({})),
            ("materialOutput", json!({})),
        ],
        &[(1, "True Normal", 2, "Vector"), (2, "Vector", 3, "Vector"), (3, "Vector", 4, "Color"), (4, "Emission", 5, "Surface")],
    );
    for name in ["Low", "High"] {
        let id = scene.object_named(name).unwrap().id;
        scene.object_mut(id).unwrap().material = Some(normal);
    }
    close(seen(&scene, false, [(1.5, 0.0)])[0], Vec3::Z);
}

fn png(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, rgba.len() as u32 / 4, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(rgba).unwrap();
    out
}

#[test]
fn a_picture_read_for_its_alpha_keeps_the_colour_under_it() {
    let mut scene = scene();
    let hash = scene.add_image(Image::new("half.png", png(&[255, 255, 255, 51])).unwrap());
    // The same picture twice: read for its colour alone it is as much of it as is there.
    let both = material(
        &mut scene,
        &[
            ("imageTexture", json!({ "Image": hash })),
            ("imageTexture", json!({ "Image": hash })),
            ("combineXyz", json!({})),
            ("separateXyz", json!({})),
            ("separateXyz", json!({})),
            ("emission", json!({})),
            ("materialOutput", json!({})),
        ],
        &[
            (1, "Color", 4, "Vector"),
            (2, "Color", 5, "Vector"),
            (4, "X", 3, "X"),
            (5, "X", 3, "Y"),
            (2, "Alpha", 3, "Z"),
            (3, "Vector", 6, "Color"),
            (6, "Emission", 7, "Surface"),
        ],
    );
    put(&mut scene, "Card", Primitive::Plane { size: 4.0 }, Vec3::ZERO, both);
    close(seen(&scene, false, [(0.3, 0.2)])[0], Vec3::new(0.2, 1.0, 0.2));
}

#[test]
fn another_set_of_texture_coordinates_lays_a_colour_out() {
    let mut scene = scene();
    let paint = material(
        &mut scene,
        &[("attribute", json!({ "Name": "flat" })), ("emission", json!({})), ("materialOutput", json!({}))],
        &[(1, "Vector", 2, "Color"), (2, "Emission", 3, "Surface")],
    );
    let id = put(&mut scene, "Card", Primitive::Plane { size: 4.0 }, Vec3::ZERO, paint);
    let mesh = scene.object_mut(id).unwrap().mesh_mut().unwrap();
    // From 0 at the left to 1 at the right, and the other way up from the bottom.
    let layout = |vertex: &u32| {
        let at = mesh.positions[*vertex as usize];
        Vec2::new(at.x / 4.0 + 0.5, 0.5 - at.y / 4.0)
    };
    let corners = mesh.faces.iter().flatten().map(layout);
    let set = UvSet::new("flat", &mesh.faces, corners.collect()).unwrap();
    mesh.uv_sets.push(set);
    let [a, b] = seen(&scene, false, [(-1.0, 1.0), (1.0, 0.0)]);
    assert!(a.abs_diff_eq(Vec3::new(0.25, 0.25, 0.0), 0.02) && b.abs_diff_eq(Vec3::new(0.75, 0.5, 0.0), 0.02), "{a} {b}");
}
