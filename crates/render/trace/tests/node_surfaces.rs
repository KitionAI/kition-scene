//! What the shader nodes' layers do to light in the path tracer, against what the light does by
//! hand: wax, thin sheets, varnish, felt, and surfaces that glow.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};
use serde_json::{Value, json};

const SIDE: u32 = 24;

/// A scene looked at from `eye` through a long lens, 24 pixels a side; `tilt` turns the camera up
/// from looking straight down.
fn scene(eye: Vec3, tilt: f32, sky: f32) -> Scene {
    let mut scene = Scene::empty();
    scene.world.color = Vec3::splat(sky);
    (scene.render.width, scene.render.height) = (SIDE, SIDE);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { lens: 0.2, ..Camera::default() }));
    let object = scene.object_mut(camera).unwrap();
    object.location = eye;
    object.rotation = Vec3::new(tilt, 0.0, 0.0);
    scene.camera = Some(camera);
    scene
}

/// A material whose surface is one node, `kind`, with the given inputs.
fn surface(scene: &mut Scene, kind: &str, socket: &str, values: &[(&str, Value)]) -> Id {
    let group = scene.take_id();
    let (node, output) = (scene.take_id(), scene.take_id());
    let mut graph = NodeGroup::shader(group, kind, node, output);
    graph.nodes.retain(|item| item.id != node);
    graph.nodes.push(Node {
        id: node,
        kind: kind.into(),
        location: [0.0, 0.0],
        values: values.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect(),
    });
    graph.links = vec![Link { from: node, from_socket: socket.into(), to: output, to_socket: "Surface".into() }];
    scene.node_groups.push(graph);
    let material = scene.add_material(kind);
    scene.material_mut(material).unwrap().shader = Some(group);
    material
}

fn put(scene: &mut Scene, name: &str, primitive: Primitive, material: Id, smooth: bool) -> Id {
    let mut mesh = primitive.build().unwrap();
    mesh.smooth = smooth;
    let id = scene.add_object(name, ObjectData::mesh(mesh));
    scene.object_mut(id).unwrap().material = Some(material);
    id
}

/// The light in the middle of the picture: the mean over its central pixels, and how far they
/// stray from it as a share.
fn middle(scene: &Scene, samples: u32) -> (Vec3, f32) {
    let options = TraceOptions { samples, bounces: 6, denoise: false, seed: 3, clamp_indirect: 0.0, volume_bounces: 0, passes: false };
    let mut tracer = Tracer::new(scene, options).unwrap();
    tracer.finish();
    let light = tracer.linear();
    let place = |x: u32, y: u32| light[(y * SIDE + x) as usize];
    let core: Vec<Vec3> = (10..14).flat_map(|y| (10..14).map(move |x| place(x, y))).collect();
    let mean = core.iter().sum::<Vec3>() / core.len() as f32;
    let stray = (core.iter().map(|value| (value.y - mean.y).powi(2)).sum::<f32>() / core.len() as f32).sqrt();
    (mean, stray / mean.y.max(1e-6))
}

fn ball(kind: &str, socket: &str, values: &[(&str, Value)], sky: f32) -> Scene {
    let mut scene = scene(Vec3::new(0.0, -12.0, 0.0), 90.0, sky);
    let material = surface(&mut scene, kind, socket, values);
    put(&mut scene, "Ball", Primitive::UvSphere { segments: 96, rings: 48, radius: 1.0 }, material, true);
    scene
}

#[test]
fn wax_sends_back_the_colour_it_states() {
    // Seen head on, light goes in deeper than it does on average over all angles, so a little
    // less than the colour comes back: 0.79, 0.50 and 0.35 for a half-space.
    let values = [("Color", json!([0.85, 0.55, 0.4, 1.0])), ("Scale", json!(0.002)), ("Radius", json!([1.0, 1.0, 1.0]))];
    let (light, _) = middle(&ball("subsurfaceScattering", "BSSRDF", &values, 1.0), 128);
    for (seen, stated) in light.to_array().into_iter().zip([0.82, 0.50, 0.35]) {
        assert!((seen - stated).abs() < 0.03, "{light}");
    }
}

#[test]
fn light_reaches_further_in_wax_with_a_larger_radius() {
    // A lamp behind a ball: it shows through only when light goes far in the wax.
    let lit_from_behind = |scale: f64| {
        let values = [("Color", json!([0.8, 0.8, 0.8, 1.0])), ("Scale", json!(scale)), ("Radius", json!([1.0, 0.2, 0.05]))];
        let mut scene = ball("subsurfaceScattering", "BSSRDF", &values, 0.0);
        let mut sun = Light::new(LightKind::Sun);
        sun.power = 5.0;
        let sun = scene.add_object("Sun", ObjectData::Light(sun));
        scene.object_mut(sun).unwrap().rotation = Vec3::new(-90.0, 0.0, 0.0);
        middle(&scene, 64).0
    };
    let (dense, clear) = (lit_from_behind(0.002), lit_from_behind(0.8));
    assert!(dense.max_element() < 0.002, "{dense}");
    assert!(clear.x > 0.05 && clear.x > 2.0 * clear.y && clear.y > 2.0 * clear.z, "red light goes furthest: {clear}");
}

#[test]
fn a_thin_sheet_glows_with_the_light_behind_it() {
    let sheet = |kind: &str| {
        let mut scene = scene(Vec3::new(0.0, 0.0, 6.0), 0.0, 0.0);
        let material = surface(&mut scene, kind, "BSDF", &[("Color", json!([0.6, 0.3, 0.1, 1.0]))]);
        put(&mut scene, "Sheet", Primitive::Plane { size: 20.0 }, material, false);
        let mut sun = Light::new(LightKind::Sun);
        (sun.power, sun.radius) = (3.0, 0.0);
        let sun = scene.add_object("Sun", ObjectData::Light(sun));
        // Straight up, against the way the camera looks.
        scene.object_mut(sun).unwrap().rotation = Vec3::new(180.0, 0.0, 0.0);
        middle(&scene, 16).0
    };
    let through = sheet("translucentBsdf");
    let expected = Vec3::new(0.6, 0.3, 0.1) * 3.0 / std::f32::consts::PI;
    assert!((through - expected).abs().max_element() < 0.01, "{through} against {expected}");
    assert_eq!(sheet("diffuseBsdf"), Vec3::ZERO, "no light comes through a board");
}

#[test]
fn varnish_reflects_over_what_it_covers() {
    let seen = |base: f64, coat: f64| {
        let values = [
            ("Base Color", json!([base, base, base, 1.0])),
            ("Specular IOR Level", json!(0.0)),
            ("Roughness", json!(1.0)),
            ("Coat Weight", json!(coat)),
            ("Coat Roughness", json!(0.05)),
        ];
        middle(&ball("principledBsdf", "BSDF", &values, 1.0), 64).0.y
    };
    // Head on a coat of index 1.5 sends back 4 %, and the base gets the rest.
    let (bare, coated, black) = (seen(0.5, 0.0), seen(0.5, 1.0), seen(0.0, 1.0));
    assert!((bare - 0.5).abs() < 0.01, "{bare}");
    assert!((black - 0.04).abs() < 0.006, "{black}");
    assert!((coated - (0.04 + 0.96 * 0.5)).abs() < 0.015, "{coated}");
}

#[test]
fn felt_is_lit_at_its_rim() {
    let values = [
        ("Base Color", json!([0.0, 0.0, 0.0, 1.0])),
        ("Specular IOR Level", json!(0.0)),
        ("Sheen Weight", json!(1.0)),
        ("Sheen Roughness", json!(0.4)),
    ];
    let scene = ball("principledBsdf", "BSDF", &values, 1.0);
    let options = TraceOptions { samples: 128, bounces: 4, denoise: false, seed: 1, clamp_indirect: 0.0, volume_bounces: 0, passes: false };
    let mut tracer = Tracer::new(&scene, options).unwrap();
    tracer.finish();
    let light = tracer.linear();
    let row = |x: u32| light[(12 * SIDE + x) as usize].y;
    // The picture is 2.16 across at the ball, so its second pixel is 0.95 from the middle.
    assert!(row(12) < 0.03, "{}", row(12));
    assert!(row(1) > 5.0 * row(12), "{} at the rim, {} in the middle", row(1), row(12));
}

#[test]
fn a_small_glowing_tile_lights_a_floor_without_specks() {
    let mut scene = scene(Vec3::new(0.0, -6.0, 6.0), 45.0, 0.0);
    let floor = scene.add_material("Floor");
    let material = scene.material_mut(floor).unwrap();
    material.base_color = [0.5, 0.5, 0.5, 1.0];
    material.roughness = 1.0;
    material.ior = 1.0;
    put(&mut scene, "Floor", Primitive::Plane { size: 60.0 }, floor, false);
    let glow = surface(&mut scene, "emission", "Emission", &[("Color", json!([1.0, 1.0, 1.0, 1.0])), ("Strength", json!(400.0))]);
    let tile = put(&mut scene, "Tile", Primitive::Plane { size: 0.1 }, glow, false);
    scene.object_mut(tile).unwrap().location = Vec3::new(0.0, 0.0, 2.0);
    let (light, stray) = middle(&scene, 16);
    // Its light at the middle of the floor: the radiance times the solid angle, off a grey floor.
    let expected = 0.5 / std::f32::consts::PI * 400.0 * 0.1 * 0.1 / 4.0;
    assert!((light.y / expected - 1.0).abs() < 0.06, "{light} against {expected}");
    assert!(stray < 0.08, "pixels beside one another are alike: {stray}");
}

#[test]
fn a_mesh_attribute_colours_the_surface() {
    // A sheet that glows with a colour going from red on the left to blue on the right.
    let mut scene = scene(Vec3::new(0.0, 0.0, 6.0), 0.0, 0.0);
    let material = surface(&mut scene, "emission", "Emission", &[]);
    let (id, group) = (scene.take_id(), scene.node_groups.first_mut().unwrap());
    let to = group.links[0].from;
    group.nodes.push(Node { id, kind: "attribute".into(), location: [0.0, 0.0], values: [("Name".to_owned(), json!("tint"))].into() });
    group.links.push(Link { from: id, from_socket: "Color".into(), to, to_socket: "Color".into() });
    let sheet = put(&mut scene, "Sheet", Primitive::Plane { size: 4.0 }, material, false);
    let look = |scene: &Scene| middle(scene, 8).0;
    assert_eq!(look(&scene), Vec3::ZERO, "a mesh without the attribute reads zero");
    let mesh = scene.object_mut(sheet).unwrap().mesh_mut().unwrap();
    let share = |x: f32| x / 4.0 + 0.5;
    let values = mesh.positions.iter().map(|point| glam_vec4(1.0 - share(point.x), 0.0, share(point.x))).collect();
    mesh.attributes = vec![kition_scene_model::VertexAttribute { name: "tint".into(), values }];
    assert!((look(&scene) - Vec3::new(0.5, 0.0, 0.5)).abs().max_element() < 0.02, "{}", look(&scene));
    scene.object_mut(sheet).unwrap().location.x = -1.0;
    assert!((look(&scene) - Vec3::new(0.25, 0.0, 0.75)).abs().max_element() < 0.02, "{}", look(&scene));
}

fn glam_vec4(r: f32, g: f32, b: f32) -> kition_scene_model::glam::Vec4 {
    kition_scene_model::glam::Vec4::new(r, g, b, 1.0)
}

#[test]
fn what_a_surface_lets_through_may_follow_how_far_the_ray_came() {
    // A pane that is there from five metres on, before a wall that shines.
    let seen = |away: f32| {
        let mut scene = scene(Vec3::new(0.0, -away, 0.0), 90.0, 0.0);
        let shining = surface(&mut scene, "emission", "Emission", &[("Color", json!([1.0, 1.0, 1.0, 1.0]))]);
        let wall = put(&mut scene, "Wall", Primitive::Plane { size: 20.0 }, shining, false);
        let object = scene.object_mut(wall).unwrap();
        (object.location, object.rotation) = (Vec3::new(0.0, 3.0, 0.0), Vec3::new(90.0, 0.0, 0.0));
        let pane = surface(&mut scene, "principledBsdf", "BSDF", &[("Base Color", json!([0.0, 0.0, 0.0, 1.0])), ("Specular IOR Level", json!(0.0))]);
        let group = scene.material(pane).unwrap().shader.unwrap();
        let (path, far) = (scene.take_id(), scene.take_id());
        let graph = scene.node_groups.iter_mut().find(|known| known.id == group).unwrap();
        let principled = graph.nodes.iter().find(|node| node.kind == "principledBsdf").unwrap().id;
        let values = |value: Value| value.as_object().unwrap().clone().into_iter().collect();
        graph.nodes.push(Node { id: path, kind: "lightPath".into(), location: [0.0; 2], values: values(json!({})) });
        let settings = json!({ "operation": "greaterThan", "Value_001": 5.0 });
        graph.nodes.push(Node { id: far, kind: "math".into(), location: [0.0; 2], values: values(settings) });
        let link = |from: Id, output: &str, to: Id, input: &str| Link { from, from_socket: output.into(), to, to_socket: input.into() };
        graph.links.extend([link(path, "Ray Length", far, "Value"), link(far, "Value", principled, "Alpha")]);
        let pane = put(&mut scene, "Pane", Primitive::Plane { size: 20.0 }, pane, false);
        scene.object_mut(pane).unwrap().rotation = Vec3::new(90.0, 0.0, 0.0);
        // Before it is one that is nowhere, which the ray is not to be measured from.
        let clear = surface(&mut scene, "principledBsdf", "BSDF", &[("Alpha", json!(0.0))]);
        let clear = put(&mut scene, "Clear", Primitive::Plane { size: 20.0 }, clear, false);
        let object = scene.object_mut(clear).unwrap();
        (object.location, object.rotation) = (Vec3::new(0.0, -2.0, 0.0), Vec3::new(90.0, 0.0, 0.0));
        middle(&scene, 8).0.x
    };
    let (near, far) = (seen(4.0), seen(6.0));
    assert!((near - 1.0).abs() < 1e-3 && far < 1e-3, "{near} {far}");
}
