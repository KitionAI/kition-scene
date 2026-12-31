//! A mesh that stands in many places is drawn as if each place had an object of its own: its
//! colours, its shadows, and what shiny things show of it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_scene_model::glam::{Mat4, Quat, Vec3, Vec4};
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::placements::Placements;
use kition_scene_model::{AlphaMode, Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::cache::MeshCache;
use kition_scene_raster::{Canvas, RenderOptions, render_camera_passes};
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

/// The same cubes as four objects, of these colours.
fn apart(colours: [[f32; 4]; 4]) -> Scene {
    let mut scene = stage();
    for (place, colour) in places().into_iter().zip(colours) {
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

fn draw(scene: &Scene, ambient_occlusion: bool) -> Canvas {
    let options = RenderOptions { samples: 2, ambient_occlusion, shadows: true };
    render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap()
}

/// How far two pictures are apart at most, and on the average.
fn apart_by(a: &Canvas, b: &Canvas) -> (f32, f32) {
    let differences: Vec<f32> = a.color.iter().zip(&b.color).flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b[i]).abs())).collect();
    (differences.iter().copied().fold(0.0, f32::max), differences.iter().sum::<f32>() / differences.len() as f32)
}

#[test]
fn places_look_like_objects_of_their_own() {
    // One colour, with the light that comes back into the corners.
    let grey = [0.7, 0.7, 0.7, 1.0];
    let (one, four) = (draw(&together(("rgb", "Color", json!({ "Color": grey }))), true), draw(&apart([grey; 4]), true));
    let (most, mean) = apart_by(&one, &four);
    // Light from close by is evened out over all the places at once: a few samples differ where one
    // stands before another.
    assert!(most < 0.05 && mean < 5e-5, "{most} at most, {mean} on the average");
    // They are there.
    assert!(apart_by(&one, &draw(&stage(), true)).1 > 0.02);
}

#[test]
fn each_place_has_its_own_values() {
    let one = draw(&together(("attribute", "Color", json!({ "Name": "hue", "attributeType": "instancer" }))), false);
    let (most, mean) = apart_by(&one, &draw(&apart(COLOURS), false));
    assert!(most < 1e-3, "{most} at most, {mean} on the average");
    // The chrome ball shows a red cube on its left and a green one on its right.
    let ball = |x: usize, y: usize| one.color[y * SIZE as usize + x];
    let (left, right) = (ball(42, 40), ball(53, 41));
    assert!(left[0] > 1.5 * left[1] && right[1] > 1.5 * right[0], "{left:?} {right:?}");
}

#[test]
fn each_place_has_a_number_of_its_own() {
    let scene = together(("objectData", "Random", json!({})));
    let picture = draw(&scene, false);
    // In a scene without places the same node gives the one object one number.
    let mut single = scene.clone();
    let object = single.objects.iter_mut().find(|object| object.placed.is_some()).unwrap();
    object.placed = Some(Arc::new(Placements { places: places()[..1].to_vec(), values: Vec::new() }));
    assert!(apart_by(&picture, &draw(&single, false)).1 > 0.01);
    // The object's colour is every place's.
    let mut scene = together(("objectData", "Color", json!({})));
    let plain = draw(&scene, false);
    scene.objects.iter_mut().find(|object| object.placed.is_some()).unwrap().color = [1.0, 0.0, 0.0, 1.0];
    let red = draw(&scene, false);
    let redder = |canvas: &Canvas| canvas.color.iter().map(|c| c[0] - c[1]).sum::<f32>();
    assert!(redder(&red) > redder(&plain) + 100.0, "{} {}", redder(&red), redder(&plain));
}

/// A grey material that lets through all but what `node` gives.
fn veiled(scene: &mut Scene, node: (&str, &str, Value)) -> Id {
    let (kind, socket, values) = node;
    let [group, surface, output, value] = [(); 4].map(|()| scene.take_id());
    let mut graph = NodeGroup::shader(group, "Veiled", surface, output);
    let values = values.as_object().unwrap().clone().into_iter().collect();
    graph.nodes.push(Node { id: value, kind: kind.into(), location: [0.0; 2], values });
    graph.links.push(Link { from: value, from_socket: socket.into(), to: surface, to_socket: "Alpha".into() });
    graph.validate(&[]).unwrap();
    scene.node_groups.push(graph);
    let material = scene.add_material("Veiled");
    let made = scene.material_mut(material).unwrap();
    (made.shader, made.alpha_mode) = (Some(group), AlphaMode::Blend);
    material
}

#[test]
fn each_place_dims_the_light_by_its_own_values() {
    let alphas = [0.9, 0.2, 0.6, 0.35];
    let mut one = together(("rgb", "Color", json!({})));
    let veil = veiled(&mut one, ("attribute", "Fac", json!({ "Name": "veil", "attributeType": "instancer" })));
    let cubes = one.objects.iter_mut().find(|object| object.placed.is_some()).unwrap();
    let values = vec![("veil".into(), alphas.map(Vec4::splat).to_vec())];
    (cubes.material, cubes.placed) = (Some(veil), Some(Arc::new(Placements { places: places(), values })));
    let mut four = apart(COLOURS);
    let ids: Vec<Id> = four.objects.iter().filter(|object| object.name.starts_with("Cube")).map(|object| object.id).collect();
    assert_eq!(ids.len(), 4);
    for (id, alpha) in ids.into_iter().zip(alphas) {
        let veil = veiled(&mut four, ("value", "Value", json!({ "Value": alpha })));
        four.object_mut(id).unwrap().material = Some(veil);
    }
    let picture = draw(&one, false);
    let (most, mean) = apart_by(&picture, &draw(&four, false));
    assert!(most < 2e-3, "{most} at most, {mean} on the average");
    // It is their shadows as well: with one value for all of them the floor is another.
    let cubes = one.objects.iter_mut().find(|object| object.placed.is_some()).unwrap();
    cubes.placed = Some(Arc::new(Placements { places: places(), values: vec![("veil".into(), vec![Vec4::splat(0.9); 4])] }));
    let even = draw(&one, false);
    let floor = one.object_named("Floor").unwrap().id;
    let darker = (0..even.color.len())
        .filter(|at| even.object[*at] == floor && picture.object[*at] == floor && even.color[*at][1] < 0.8 * picture.color[*at][1]);
    let darker = darker.count();
    assert!(darker > 15, "{darker}");
}

#[test]
fn shadows_kept_from_the_last_picture_follow_what_an_object_is() {
    let mut scene = together(("rgb", "Color", json!({})));
    let veil = veiled(&mut scene, ("objectData", "Alpha", json!({})));
    let id = scene.objects.iter().find(|object| object.placed.is_some()).unwrap().id;
    scene.object_mut(id).unwrap().material = Some(veil);
    let options = RenderOptions { samples: 1, ambient_occlusion: false, shadows: true };
    let mut kept = MeshCache::new();
    for alpha in [1.0, 0.25, 0.7] {
        scene.object_mut(id).unwrap().color[3] = alpha;
        let warm = render_camera_passes(&scene, &options, &mut kept).unwrap();
        assert_eq!(warm.color, render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().color, "{alpha}");
    }
}
