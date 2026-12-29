//! A camera render draws what a material's shader nodes give at each point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::{Canvas, RenderOptions, render_camera_passes};
use kition_scene_shader::{Pictures, Point, Program, Space};
use serde_json::{Value, json};

const SIZE: u32 = 80;

/// A 4 m plate on z = 0 with a shader group, seen from straight above. Returns the group.
fn plate() -> (Scene, Id) {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 4.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location.z = 5.0;
    scene.camera = Some(camera);
    let material = scene.add_material("Paint");
    let id = scene.add_object("Plate", ObjectData::mesh(Primitive::Plane { size: 4.0 }.build().unwrap()));
    scene.object_mut(id).unwrap().material = Some(material);
    let (group, first, output) = (scene.take_id(), scene.take_id(), scene.take_id());
    scene.node_groups.push(NodeGroup::shader(group, "Paint", first, output));
    scene.material_mut(material).unwrap().shader = Some(group);
    scene.world.color = Vec3::splat(0.5);
    scene.world.strength = 1.0;
    scene.render.width = SIZE;
    scene.render.height = SIZE;
    (scene, first)
}

/// Adds a node to the shader group and links its `from` output to `socket` of `to`.
fn feed(scene: &mut Scene, kind: &str, values: Value, from: &str, to: Id, socket: &str) -> Id {
    let id = scene.take_id();
    let values = values.as_object().unwrap().clone().into_iter().collect();
    let group = &mut scene.node_groups[0];
    group.nodes.push(Node { id, kind: kind.into(), location: [0.0, 0.0], values });
    group.links.push(Link { from: id, from_socket: from.into(), to, to_socket: socket.into() });
    id
}

fn set(scene: &mut Scene, node: Id, socket: &str, value: Value) {
    scene.node_groups[0].node_mut(node).unwrap().values.insert(socket.into(), value);
}

fn draw(scene: &Scene) -> Canvas {
    render_camera_passes(scene, &RenderOptions { samples: 1, shadows: false, ambient_occlusion: false }, &mut Default::default()).unwrap()
}

/// The pixel over the plate's point (x, y).
fn at(image: &Canvas, x: f32, y: f32) -> Vec3 {
    let [r, g, b, _] = image.pixel(((x / 4.0 + 0.5) * SIZE as f32) as u32, ((0.5 - y / 4.0) * SIZE as f32) as u32).unwrap();
    Vec3::new(r, g, b)
}

/// The world point in the middle of the pixel that shows (x, y).
fn middle(x: f32, y: f32) -> Vec3 {
    let snap = |v: f32| ((v / 4.0 + 0.5) * SIZE as f32).floor() + 0.5;
    Vec3::new((snap(x) / SIZE as f32 - 0.5) * 4.0, (0.5 - (((0.5 - y / 4.0) * SIZE as f32).floor() + 0.5) / SIZE as f32) * 4.0, 0.0)
}

const SPOTS: [(f32, f32); 6] = [(-1.7, 1.3), (-0.6, 0.4), (0.3, -1.2), (0.9, 0.7), (1.6, -0.3), (-1.1, -1.6)];

#[test]
fn a_texture_colours_each_point_as_the_graph_says() {
    let (mut scene, principled) = plate();
    set(&mut scene, principled, "Emission Strength", json!(1.0));
    set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
    set(&mut scene, principled, "IOR", json!(1.0));
    let noise = feed(&mut scene, "noiseTexture", json!({ "Scale": 1.3, "Detail": 3.0 }), "Color", principled, "Emission Color");
    feed(&mut scene, "textureCoordinate", json!({}), "Object", noise, "Vector");
    let image = draw(&scene);
    let program = Program::new(&scene, &scene.node_groups[0], &mut Pictures::default());
    let space = Space::new(glam::Mat4::IDENTITY, Vec3::new(-2.0, -2.0, 0.0), Vec3::new(2.0, 2.0, 0.0));
    let mut seen = Vec::new();
    for (x, y) in SPOTS {
        let expected = program.eval(&Point::at(middle(x, y), Vec3::Z), &space).flatten().emission;
        let shown = at(&image, x, y);
        assert!(shown.abs_diff_eq(expected, 2e-3), "at {x}, {y}: {shown} for {expected}");
        seen.push(shown);
    }
    assert!(seen.iter().any(|color| color.distance(seen[0]) > 0.05), "the texture varies: {seen:?}");
}

#[test]
fn a_constant_of_the_graph_replaces_the_material_s_own() {
    let (mut scene, principled) = plate();
    let own = at(&draw(&scene), 0.3, 0.3);
    set(&mut scene, principled, "Base Color", json!([0.8, 0.0, 0.0, 1.0]));
    let red = at(&draw(&scene), 0.3, 0.3);
    assert!((own.x - own.y).abs() < 1e-4 && red.x > 4.0 * red.y, "{own} then {red}");
}

#[test]
fn a_pattern_in_object_space_moves_with_its_object() {
    let (mut scene, principled) = plate();
    let checker = feed(
        &mut scene,
        "checkerTexture",
        json!({ "Scale": 1.0, "Color1": [0.9, 0.0, 0.0, 1.0], "Color2": [0.0, 0.0, 0.9, 1.0] }),
        "Color",
        principled,
        "Base Color",
    );
    // Half a check aside, so the borders lie at 0.5 m, 1.5 m and so on.
    let mapping = feed(&mut scene, "mapping", json!({ "Location": [0.5, 0.5, 0.5] }), "Vector", checker, "Vector");
    feed(&mut scene, "textureCoordinate", json!({}), "Object", mapping, "Vector");
    let still = draw(&scene);
    let red = |image: &Canvas, x: f32, y: f32| at(image, x, y).x > at(image, x, y).z;
    assert_ne!(red(&still, 0.0, 0.0), red(&still, 1.0, 0.0));
    let plate = scene.object_named("Plate").unwrap().id;
    scene.object_mut(plate).unwrap().location.x = 1.0;
    let moved = draw(&scene);
    for x in [0.0, 1.0] {
        assert_eq!(red(&still, x - 1.0, 0.2), red(&moved, x, 0.2), "the check at {x} came along");
    }
}

#[test]
fn a_bump_turns_the_surface_to_the_light() {
    let (mut scene, principled) = plate();
    let lamp = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    // From +X at 45°.
    scene.object_mut(lamp).unwrap().rotation = Vec3::new(0.0, 45.0, 0.0);
    set(&mut scene, principled, "Roughness", json!(1.0));
    let flat = draw(&scene);
    let bump = feed(&mut scene, "bump", json!({ "Strength": 1.0, "Distance": 0.5 }), "Normal", principled, "Normal");
    let wave = feed(&mut scene, "waveTexture", json!({ "Scale": 0.25 }), "Fac", bump, "Height");
    feed(&mut scene, "textureCoordinate", json!({}), "Object", wave, "Vector");
    let bumped = draw(&scene);
    let row: Vec<f32> = (0..SIZE).map(|x| bumped.pixel(x, SIZE / 2).unwrap()[0]).collect();
    let (low, high) = row.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(*v), high.max(*v)));
    let level = at(&flat, 0.0, 0.0).x;
    assert!(low < level * 0.8 && high > level * 1.1, "{low} to {high} around {level}");
}

#[test]
fn alpha_from_the_graph_opens_holes() {
    let (mut scene, principled) = plate();
    scene.world.color = Vec3::new(0.0, 0.0, 0.7);
    set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
    set(&mut scene, principled, "IOR", json!(1.0));
    let checker = feed(
        &mut scene,
        "checkerTexture",
        json!({ "Scale": 1.0, "Color1": [1.0, 1.0, 1.0, 1.0], "Color2": [0.0, 0.0, 0.0, 1.0] }),
        "Fac",
        principled,
        "Alpha",
    );
    let mapping = feed(&mut scene, "mapping", json!({ "Location": [0.5, 0.5, 0.5] }), "Vector", checker, "Vector");
    feed(&mut scene, "textureCoordinate", json!({}), "Object", mapping, "Vector");
    let image = draw(&scene);
    let (here, there) = (at(&image, 0.0, 0.0).z, at(&image, 1.0, 0.0).z);
    assert!((here - there).abs() > 0.6 && here.max(there) > 0.65, "{here} and {there}");
}

#[test]
fn a_mirror_shows_the_colours_of_the_graph() {
    let (mut scene, principled) = plate();
    // The plate hangs behind the camera, facing down; a metal floor faces up at it.
    let plate = scene.object_named("Plate").unwrap().id;
    let object = scene.object_mut(plate).unwrap();
    object.location.z = 9.0;
    object.rotation.x = 180.0;
    scene.world.strength = 0.0;
    set(&mut scene, principled, "Emission Strength", json!(1.0));
    let checker = feed(
        &mut scene,
        "checkerTexture",
        json!({ "Scale": 1.0, "Color1": [0.9, 0.0, 0.0, 1.0], "Color2": [0.0, 0.0, 0.9, 1.0] }),
        "Color",
        principled,
        "Emission Color",
    );
    let mapping = feed(&mut scene, "mapping", json!({ "Location": [0.5, 0.5, 0.5] }), "Vector", checker, "Vector");
    feed(&mut scene, "textureCoordinate", json!({}), "Object", mapping, "Vector");
    let steel = scene.add_material("Steel");
    let finish = scene.material_mut(steel).unwrap();
    (finish.metallic, finish.roughness, finish.base_color) = (1.0, 0.03, [1.0; 4]);
    let floor = scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 4.0 }.build().unwrap()));
    scene.object_mut(floor).unwrap().material = Some(steel);
    scene.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    let image = draw(&scene);
    // Rays leave the floor as from an eye 5 m up: from x = 0.4 one meets the plate at 1.12.
    let (here, there) = (at(&image, 0.0, 0.0), at(&image, 0.4, 0.0));
    assert!((here.x - here.z) * (there.x - there.z) < -0.25, "{here} and {there}");
}

#[test]
fn time_of_the_scene_reaches_the_graph_of_a_material() {
    let (mut scene, principled) = plate();
    scene.animation.timeline.fps = 20.0;
    set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
    set(&mut scene, principled, "Emission Color", json!([1.0, 1.0, 1.0, 1.0]));
    set(&mut scene, principled, "IOR", json!(1.0));
    let time = feed(&mut scene, "sceneTime", json!({}), "Seconds", principled, "Emission Strength");
    // A movie's frames share what is kept from one to the next.
    let mut kept = Default::default();
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    let mut shown = |scene: &mut Scene, frame: f32| {
        scene.go_to_frame(frame);
        at(&render_camera_passes(scene, &options, &mut kept).unwrap(), 0.3, 0.3).x
    };
    for (frame, seconds) in [(5.0, 0.25), (15.0, 0.75), (5.0, 0.25)] {
        let light = shown(&mut scene, frame);
        assert!((light - seconds).abs() < 2e-3, "{light} at frame {frame}");
    }
    // The other output counts frames.
    let group = &mut scene.node_groups[0];
    group.links.iter_mut().find(|link| link.from == time).unwrap().from_socket = "Frame".into();
    let light = shown(&mut scene, 3.0);
    assert!((light - 3.0).abs() < 2e-3, "{light} at frame 3");
}

/// Alpha from the nodes counts once: a sheet over a wall is the wall and the solid sheet mixed by it, for the sheet's own light
/// and for the light that falls on it.
#[test]
fn a_see_through_surface_covers_by_its_alpha_once() {
    let sheet = |alpha: f32, glows: bool| {
        let (mut scene, principled) = plate();
        set(&mut scene, principled, "Alpha", json!(alpha));
        set(&mut scene, principled, "Base Color", if glows { json!([0.0, 0.0, 0.0, 1.0]) } else { json!([0.7, 0.3, 0.1, 1.0]) });
        set(&mut scene, principled, "Emission Color", json!([0.2, 0.5, 0.9, 1.0]));
        set(&mut scene, principled, "Emission Strength", json!(if glows { 1.0 } else { 0.0 }));
        set(&mut scene, principled, "IOR", json!(1.0));
        let paint = scene.materials.iter().find(|material| material.name == "Paint").unwrap().id;
        scene.material_mut(paint).unwrap().alpha_mode = kition_scene_model::AlphaMode::Blend;
        let wall = scene.add_object("Wall", ObjectData::mesh(Primitive::Plane { size: 4.0 }.build().unwrap()));
        let grey = scene.add_material("Grey");
        scene.material_mut(grey).unwrap().base_color = [0.3, 0.3, 0.3, 1.0];
        let wall = scene.object_mut(wall).unwrap();
        wall.material = Some(grey);
        wall.location.z = -1.0;
        at(&draw(&scene), 0.3, -1.2)
    };
    for glows in [true, false] {
        let (wall, solid) = (sheet(0.0, glows), sheet(1.0, glows));
        assert!((wall - solid).length() > 0.1, "the sheet and the wall differ: {wall:?} {solid:?}");
        for alpha in [0.2, 0.5, 0.8] {
            let (seen, expected) = (sheet(alpha, glows), wall.lerp(solid, alpha));
            assert!((seen - expected).length() < 0.01, "alpha {alpha}, its own light {glows}: {seen:?} for {expected:?}");
        }
    }
}

/// The plate with a lamp that sends out nothing, so the world alone lights it (a scene without lamps gets studio light).
fn lit_plate() -> (Scene, Id) {
    let (mut scene, principled) = plate();
    scene.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    (scene, principled)
}

/// The specular level and tint of the nodes set how much of the world a surface reflects: 0.5 is the IOR's own reflectance.
#[test]
fn the_specular_level_sets_how_much_of_the_world_a_surface_reflects() {
    let shown = |level: f32, tint: Value, varies: bool| {
        let (mut scene, principled) = lit_plate();
        set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
        if varies {
            feed(&mut scene, "noiseTexture", json!({}), "Fac", principled, "Roughness");
        }
        set(&mut scene, principled, "Specular IOR Level", json!(level));
        set(&mut scene, principled, "Specular Tint", tint);
        at(&draw(&scene), 0.3, 0.3)
    };
    let white = json!([1.0, 1.0, 1.0, 1.0]);
    for varies in [false, true] {
        // The IOR 1.5 reflects 4% of a world of 0.5.
        for (level, expected) in [(0.0, 0.0), (0.25, 0.01), (0.5, 0.02), (1.0, 0.04)] {
            let seen = shown(level, white.clone(), varies);
            assert!(seen.abs_diff_eq(Vec3::splat(expected), 5e-4), "level {level}: {seen}, not {expected}");
        }
        let tinted = shown(0.5, json!([1.0, 0.5, 0.0, 1.0]), varies);
        assert!(tinted.abs_diff_eq(Vec3::new(0.02, 0.01, 0.0), 5e-4), "{tinted}");
    }
}

/// A surface without a specular part has no sheen at grazing angles either.
#[test]
fn a_surface_without_a_specular_part_stays_black_at_grazing_angles() {
    let shown = |level: f32| {
        let (mut scene, principled) = lit_plate();
        set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
        set(&mut scene, principled, "Roughness", json!(0.05));
        set(&mut scene, principled, "Specular IOR Level", json!(level));
        // 5° above the plate.
        let eye = scene.camera.unwrap();
        let eye = scene.object_mut(eye).unwrap();
        (eye.location, eye.rotation) = (Vec3::new(0.0, -5.0 * 85f32.to_radians().sin(), 5.0 * 85f32.to_radians().cos()), Vec3::new(85.0, 0.0, 0.0));
        at(&draw(&scene), 0.0, 0.0)
    };
    let (shiny, dull) = (shown(0.5), shown(0.0));
    assert!(shiny.x > 0.2, "{shiny}");
    assert!(dull.max_element() < 1e-3, "{dull}");
}

/// Surfaces that only send out light or only scatter it reflect nothing of the world.
#[test]
fn light_and_diffuse_nodes_reflect_nothing() {
    for (kind, values, expected) in [
        ("emission", json!({ "Color": [0.1, 0.2, 0.3, 1.0], "Strength": 1.0 }), Vec3::new(0.1, 0.2, 0.3)),
        ("diffuseBsdf", json!({ "Color": [0.0, 0.0, 0.0, 1.0] }), Vec3::ZERO),
    ] {
        let (mut scene, principled) = lit_plate();
        let link = scene.node_groups[0].links.iter().position(|link| link.from == principled).unwrap();
        let link = scene.node_groups[0].links.remove(link);
        let output = if kind == "emission" { "Emission" } else { "BSDF" };
        feed(&mut scene, kind, values, output, link.to, &link.to_socket);
        let seen = at(&draw(&scene), 0.3, 0.3);
        assert!(seen.abs_diff_eq(expected, 1e-3), "{kind}: {seen}, not {expected}");
    }
}

#[test]
fn a_mesh_attribute_colours_each_point() {
    let (mut scene, principled) = plate();
    set(&mut scene, principled, "Emission Strength", json!(1.0));
    set(&mut scene, principled, "Base Color", json!([0.0, 0.0, 0.0, 1.0]));
    set(&mut scene, principled, "IOR", json!(1.0));
    feed(&mut scene, "attribute", json!({ "Name": "tint" }), "Color", principled, "Emission Color");
    let mesh = scene.objects.iter_mut().find_map(|object| object.mesh_mut()).unwrap();
    let values = mesh.positions.iter().map(|point| glam::Vec4::new(point.x / 4.0 + 0.5, point.y / 4.0 + 0.5, 0.25, 1.0)).collect();
    mesh.attributes = vec![kition_scene_model::VertexAttribute { name: "tint".into(), values }];
    let image = draw(&scene);
    for (x, y) in SPOTS {
        let here = middle(x, y);
        let expected = Vec3::new(here.x / 4.0 + 0.5, here.y / 4.0 + 0.5, 0.25);
        assert!((at(&image, x, y) - expected).abs().max_element() < 2e-3, "({x}, {y}): {} against {expected}", at(&image, x, y));
    }
}
