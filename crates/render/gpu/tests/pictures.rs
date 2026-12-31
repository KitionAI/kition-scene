//! Whole pictures drawn by a GPU as the software renderer draws them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod alike;

use std::sync::Arc;

use alike::{Nodes, both, gpu, options, put, seen_from, sun};
use kition_scene_gpu::Gpu;
use kition_scene_model::glam::{Mat4, Quat, Vec3, Vec4};
use kition_scene_model::placements::Placements;
use kition_scene_model::{AlphaMode, Camera, Fill, Id, Light, LightKind, Mesh, ObjectData, Primitive, Scene};
use kition_scene_raster::{RenderOptions, render_camera_cached, render_camera_passes};
use serde_json::json;

const RED: [f32; 4] = [0.8, 0.2, 0.1, 1.0];
const GREEN: [f32; 4] = [0.2, 0.7, 0.3, 1.0];
const GREY: [f32; 4] = [0.6, 0.6, 0.6, 1.0];

fn plain(scene: &mut Scene, color: [f32; 4]) -> Id {
    let id = scene.add_material("Plain");
    let material = scene.material_mut(id).unwrap();
    (material.base_color, material.roughness) = (color, 0.5);
    id
}

/// A material that lets through all but `alpha` of what is behind it.
fn film(scene: &mut Scene, color: [f32; 4], alpha: f32) -> Id {
    let id = plain(scene, [color[0], color[1], color[2], alpha]);
    scene.material_mut(id).unwrap().alpha_mode = AlphaMode::Blend;
    id
}

fn shape(primitive: Primitive, smooth: bool) -> Mesh {
    let mut mesh = primitive.build().unwrap();
    mesh.smooth = smooth;
    mesh
}

fn ball(radius: f32) -> Mesh {
    shape(Primitive::UvSphere { radius, segments: 40, rings: 20 }, true)
}

fn floor(scene: &mut Scene) {
    let grey = plain(scene, GREY);
    put(scene, "Floor", shape(Primitive::Plane { size: 30.0 }, false), Vec3::ZERO, grey);
}

/// A view from 8 m away and 5 m up, that looks down at the middle.
fn view(size: [u32; 2]) -> Scene {
    seen_from(Vec3::new(0.0, -8.0, 5.0), Vec3::new(60.0, 0.0, 0.0), Camera { lens: 0.04, ..Camera::default() }, size)
}

/// A ball, a cube, a cylinder and a ring on the floor in a sun's light.
fn still(size: [u32; 2]) -> Scene {
    let mut scene = view(size);
    floor(&mut scene);
    let (red, green) = (plain(&mut scene, RED), plain(&mut scene, GREEN));
    put(&mut scene, "Ball", ball(1.0), Vec3::new(-2.0, 0.3, 1.0), red);
    let cube = put(&mut scene, "Cube", shape(Primitive::Cube { size: 1.4 }, false), Vec3::new(1.5, 1.0, 0.8), green);
    scene.object_mut(cube).unwrap().rotation = Vec3::new(10.0, 0.0, 33.0);
    let mut can = shape(Primitive::Cylinder { vertices: 24, radius: 0.5, depth: 1.5, fill: Default::default() }, true);
    can.smooth_angle = Some(40.0);
    let can = put(&mut scene, "Can", can, Vec3::new(0.0, -1.5, 0.75), red);
    // Turned inside out by a mirror.
    scene.object_mut(can).unwrap().scale = Vec3::new(-1.0, 1.3, 1.0);
    let ring = Primitive::Torus { major_segments: 32, minor_segments: 12, major_radius: 0.8, minor_radius: 0.2 };
    let ring = put(&mut scene, "Ring", shape(ring, true), Vec3::new(0.3, 1.5, 2.2), green);
    scene.object_mut(ring).unwrap().rotation = Vec3::new(70.0, 20.0, 0.0);
    sun(&mut scene, Vec3::new(35.0, 25.0, 0.0), 0.5, Vec3::new(1.0, 0.95, 0.85));
    scene
}

/// How many of a thousand pixels may differ: a few on edges, more with one sample to a pixel.
fn few(samples: u32) -> usize {
    if samples < 2 { 4 } else { 2 }
}

#[test]
fn solids_and_their_shadows() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    for samples in 1..=4 {
        both(gpu, &scene, &options(samples)).check(&format!("{samples} samples"), few(samples));
    }
    both(gpu, &scene, &RenderOptions { shadows: false, ..options(2) }).check("no shadows", few(2));
    // Two more suns, one of them sharp and one that casts none; something that casts none either.
    sun(&mut scene, Vec3::new(50.0, -40.0, 10.0), 0.0, Vec3::new(0.2, 0.4, 1.0));
    let soft = sun(&mut scene, Vec3::new(20.0, -60.0, 0.0), 4.0, Vec3::new(0.5, 0.1, 0.2));
    both(gpu, &scene, &options(2)).check("three suns", few(2));
    scene.object_mut(soft).unwrap().casts_shadow = false;
    scene.objects.iter_mut().find(|object| object.name == "Ball").unwrap().casts_shadow = false;
    both(gpu, &scene, &options(2)).check("without a sun's shadows and a ball's", few(2));
}

/// Suns that are seen under an angle, over solid things and over ones that let light through.
#[test]
fn wide_suns() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let mist = film(&mut scene, GREEN, 0.4);
    let pane = put(&mut scene, "Pane", shape(Primitive::Plane { size: 1.5 }, false), Vec3::new(0.0, -1.5, 1.6), mist);
    scene.object_mut(pane).unwrap().rotation = Vec3::new(20.0, 10.0, 0.0);
    let suns: Vec<Id> = scene.objects.iter().filter(|object| matches!(object.data, ObjectData::Light(_))).map(|object| object.id).collect();
    for angle in [0.5, 3.0, 25.0, 120.0] {
        for id in &suns {
            let ObjectData::Light(light) = &mut scene.object_mut(*id).unwrap().data else { panic!("a light") };
            light.angle = angle;
        }
        for samples in [1, 2] {
            both(gpu, &scene, &options(samples)).check(&format!("a sun {angle} degrees wide, {samples} samples"), few(samples));
        }
    }
}

/// A lamp at a place, turned by an angle about each axis (degrees).
fn lamp(scene: &mut Scene, light: Light, at: Vec3, rotation: Vec3) -> Id {
    let id = scene.add_object("Lamp", ObjectData::Light(light));
    let object = scene.object_mut(id).unwrap();
    (object.location, object.rotation) = (at, rotation);
    id
}

/// The things of [`still`] without its sun.
fn dark(size: [u32; 2]) -> Scene {
    let mut scene = still(size);
    scene.objects.retain(|object| !matches!(object.data, ObjectData::Light(_)));
    scene
}

#[test]
fn lamps_and_their_shadows() {
    let Some(gpu) = gpu() else { return };
    let high = Vec3::new(1.0, -2.0, 4.0);
    let lights = [
        (Light { power: 700.0, ..Light::new(LightKind::Point) }, high, Vec3::ZERO),
        (Light { power: 900.0, spot_size: 55.0, ..Light::new(LightKind::Spot) }, high, Vec3::new(20.0, 12.0, 0.0)),
        (Light { power: 300.0, height: None, ..Light::new(LightKind::Area) }, high, Vec3::new(25.0, 10.0, 30.0)),
        (Light { power: 300.0, height: Some(0.3), ..Light::new(LightKind::Area) }, high, Vec3::new(25.0, 10.0, 30.0)),
        // It stands on the floor, partly below the horizon of what it lights.
        (Light { power: 200.0, height: Some(2.0), ..Light::new(LightKind::Area) }, Vec3::new(-4.0, -1.5, 0.7), Vec3::new(0.0, -90.0, 10.0)),
    ];
    for (light, at, rotation) in lights {
        for radius in [0.0, 0.1, 0.8, 2.5] {
            let mut scene = dark([240, 160]);
            let (kind, height) = (light.kind, light.height);
            lamp(&mut scene, Light { radius, ..light.clone() }, at, rotation);
            both(gpu, &scene, &options(2)).check(&format!("{kind:?} {radius} by {height:?} at {}", at.x), few(2));
        }
    }
}

/// What a lamp shines on is metal, partly metal, smooth or rough; several lamps and a sun shine at once.
#[test]
fn lamps_on_every_surface() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    lamp(&mut scene, Light { power: 300.0, radius: 0.4, ..Light::new(LightKind::Point) }, Vec3::new(-2.0, -3.0, 3.0), Vec3::ZERO);
    lamp(&mut scene, Light { power: 200.0, radius: 1.2, ..Light::new(LightKind::Area) }, Vec3::new(2.5, -2.0, 3.0), Vec3::new(30.0, 30.0, 0.0));
    lamp(&mut scene, Light { power: 400.0, radius: 0.2, ..Light::new(LightKind::Spot) }, Vec3::new(0.0, 3.0, 4.0), Vec3::new(-30.0, 0.0, 0.0));
    for samples in [1, 3] {
        both(gpu, &scene, &options(samples)).check(&format!("four lights, {samples} samples"), few(samples));
    }
    both(gpu, &scene, &RenderOptions { shadows: false, ..options(2) }).check("four lights without shadows", few(2));
    let metal = scene.objects.iter().find(|object| object.name == "Ball").unwrap().material.unwrap();
    for (metallic, roughness) in [(1.0, 0.8), (1.0, 0.65), (0.5, 0.5), (0.0, 0.1)] {
        let metal = scene.material_mut(metal).unwrap();
        (metal.metallic, metal.roughness) = (metallic, roughness);
        both(gpu, &scene, &options(2)).check(&format!("{metallic} metal, {roughness} rough"), few(2));
    }
}

/// Films, cut-outs and wires before lamps: shadow maps that hold more than depths.
#[test]
fn what_lamps_shine_through() {
    let Some(gpu) = gpu() else { return };
    for (kind, radius) in [(LightKind::Point, 0.0), (LightKind::Point, 0.3), (LightKind::Area, 1.5), (LightKind::Spot, 0.2)] {
        let mut scene = dark([240, 160]);
        lamp(&mut scene, Light { power: 500.0, radius, spot_size: 70.0, ..Light::new(kind) }, Vec3::new(0.5, -1.0, 5.0), Vec3::new(5.0, 5.0, 0.0));
        let (blue, thin, red) = (film(&mut scene, [0.1, 0.2, 0.9, 1.0], 0.45), film(&mut scene, GREEN, 0.2), plain(&mut scene, RED));
        for (at, material) in [(2.0, blue), (2.6, thin), (3.1, blue)] {
            let sheet = put(&mut scene, "Film", shape(Primitive::Plane { size: 2.0 }, false), Vec3::new(at - 2.5, 0.2, at), material);
            scene.object_mut(sheet).unwrap().rotation = Vec3::new(5.0, at * 4.0, 20.0);
        }
        let lace = lace(&mut scene, 3.0, 0.6);
        put(&mut scene, "Lace", ball(0.6), Vec3::new(2.5, -1.5, 1.2), lace);
        for x in 0..6 {
            let wire = Primitive::Cylinder { vertices: 6, radius: 0.006, depth: 3.0, fill: Default::default() };
            let wire = put(&mut scene, "Wire", shape(wire, false), Vec3::new(-3.0 + 0.3 * x as f32, -2.0, 1.4), red);
            scene.object_mut(wire).unwrap().rotation = Vec3::new(90.0, 0.0, 15.0 * x as f32);
        }
        both(gpu, &scene, &options(2)).check(&format!("films before a {kind:?} of {radius}"), 8);
    }
}

fn cornered(samples: u32) -> RenderOptions {
    RenderOptions { ambient_occlusion: true, ..options(samples) }
}

/// Two walls and a box in the corner, all of surfaces with nodes: light comes back to none of them.
#[test]
fn corners_are_darker() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let lace = lace(&mut scene, 3.0, 1.0);
    scene.objects.iter_mut().filter(|object| object.material.is_some()).for_each(|object| object.material = Some(lace));
    for samples in 1..=3 {
        both(gpu, &scene, &cornered(samples)).check(&format!("dark corners, {samples} samples"), 8);
    }
    let settings = &mut scene.render.ambient_occlusion;
    (settings.distance, settings.strength) = (Some(1.5), 2.5);
    both(gpu, &scene, &cornered(2)).check("dark corners, far and strong", 8);
    let camera = scene.camera.unwrap();
    let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data else { panic!("a camera") };
    (camera.orthographic, camera.ortho_scale) = (true, 7.0);
    both(gpu, &scene, &cornered(2)).check("dark corners without perspective", 8);
}

#[test]
fn light_comes_back_to_corners() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    for samples in 1..=4 {
        both(gpu, &scene, &cornered(samples)).check(&format!("light in corners, {samples} samples"), few(samples));
    }
    lamp(&mut scene, Light { power: 300.0, radius: 0.4, ..Light::new(LightKind::Point) }, Vec3::new(-2.0, -3.0, 3.0), Vec3::ZERO);
    let settings = &mut scene.render.ambient_occlusion;
    (settings.distance, settings.strength) = (Some(1.5), 2.0);
    both(gpu, &scene, &cornered(2)).check("light in corners from far", few(2));
    both(gpu, &scene, &RenderOptions { shadows: false, ..cornered(2) }).check("no light in corners without shadows", few(2));
}

/// Rays that just touch a wide curve of few flat faces: it is as round as its normals say, not as its faces.
#[test]
fn light_comes_back_along_a_curve() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let red = plain(&mut scene, RED);
    let bowl = Primitive::Cylinder { vertices: 8, radius: 4.0, depth: 3.0, fill: Fill::Nothing };
    put(&mut scene, "Bowl", shape(bowl, true), Vec3::new(0.0, 0.5, 1.5), red);
    scene.render.ambient_occlusion.distance = Some(6.0);
    for samples in 1..=2 {
        both(gpu, &scene, &cornered(samples)).check(&format!("light along a curve, {samples} samples"), 8);
    }
}

/// What the rays meet has holes, and a film that they do not meet; something moves and the rest does not.
#[test]
fn light_comes_back_from_every_surface() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let (cut, blue) = (lace(&mut scene, 5.0, 1.0), film(&mut scene, [0.1, 0.2, 0.9, 1.0], 0.45));
    scene.material_mut(cut).unwrap().alpha_mode = AlphaMode::Clip;
    let wall = |scene: &mut Scene, name: &str, at: Vec3, turn: Vec3, material: Id| {
        let wall = put(scene, name, shape(Primitive::Plane { size: 4.0 }, false), at, material);
        scene.object_mut(wall).unwrap().rotation = turn;
    };
    let red = plain(&mut scene, RED);
    wall(&mut scene, "Back", Vec3::new(0.0, 2.4, 2.0), Vec3::new(90.0, 0.0, 0.0), cut);
    wall(&mut scene, "Side", Vec3::new(2.4, 0.4, 2.0), Vec3::new(0.0, 90.0, 0.0), red);
    wall(&mut scene, "Film", Vec3::new(0.2, 0.0, 0.3), Vec3::new(3.0, 0.0, 0.0), blue);
    scene.render.ambient_occlusion.distance = Some(1.0);
    let mut cache = Default::default();
    for turn in 0..3 {
        let ring = scene.objects.iter_mut().find(|object| object.name == "Ring").unwrap();
        ring.location.z -= 0.4 * turn as f32;
        let drawn = gpu.render(&scene, &cornered(2), &mut cache, true).unwrap().unwrap();
        let software = render_camera_passes(&scene, &cornered(2), &mut Default::default()).unwrap();
        alike::Pair { software, gpu: drawn, drew: true }.check(&format!("light from every surface, {turn}"), 8);
    }
}

/// What the rays meet is coloured by the way its triangles face, which its size and its bend turn.
#[test]
fn light_comes_back_from_what_shows_its_own_normal() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let mut nodes = Nodes::default();
    let point = nodes.add("geometryInfo", json!({}));
    let parts = nodes.from("vectorMath", json!({ "operation": "absolute" }), &[("Vector", point, "True Normal")]);
    let paler = nodes.from("vectorMath", json!({ "operation": "multiply", "Vector_001": [0.3, 0.3, 0.3] }), &[("Vector", parts, "Vector")]);
    let cloth = nodes.from("diffuseBsdf", json!({}), &[("Color", paler, "Vector")]);
    let shown = nodes.material(&mut scene, cloth, "BSDF");
    let mut bent = shape(Primitive::Plane { size: 2.0 }, false);
    bent.positions[0].z += 0.9;
    let wall = put(&mut scene, "Bent wall", bent, Vec3::new(0.0, 2.2, 1.0), shown);
    let wall = scene.object_mut(wall).unwrap();
    (wall.rotation, wall.scale) = (Vec3::new(80.0, 0.0, 0.0), Vec3::new(3.0, 1.5, 0.4));
    scene.render.ambient_occlusion.distance = Some(2.0);
    both(gpu, &scene, &cornered(2)).check("light from what shows its normal", 8);
}

/// Where nothing of a surface is there is a hole, even if nothing is enough for it to be drawn.
#[test]
fn holes_where_nothing_is_enough() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let lace = lace(&mut scene, 3.0, 1.0);
    let material = scene.material_mut(lace).unwrap();
    (material.alpha_mode, material.alpha_cutoff) = (AlphaMode::Clip, 0.0);
    let wall = put(&mut scene, "Lace wall", shape(Primitive::Plane { size: 4.0 }, false), Vec3::new(0.0, 2.2, 2.0), lace);
    scene.object_mut(wall).unwrap().rotation = Vec3::new(90.0, 0.0, 0.0);
    put(&mut scene, "Lace ball", ball(0.9), Vec3::new(-1.0, -1.8, 1.0), lace);
    scene.render.ambient_occlusion.distance = Some(1.0);
    let pair = both(gpu, &scene, &options(2));
    pair.check("holes where nothing is enough", 8);
    let material = scene.material_mut(lace).unwrap();
    material.alpha_cutoff = 0.5;
    let halves = both(gpu, &scene, &options(2));
    assert_eq!(pair.software.object, halves.software.object, "the holes are the same");
    assert_eq!(pair.software.color, halves.software.color, "the shadows of the holes are the same");
    scene.material_mut(lace).unwrap().alpha_cutoff = 0.0;
    both(gpu, &scene, &cornered(2)).check("holes where nothing is enough, in corners", 8);
}

/// Soot in a light so strong that it is seen.
#[test]
fn the_darkest_surfaces() {
    let Some(gpu) = gpu() else { return };
    let mut scene = dark([160, 100]);
    for color in [2e-6, 1e-5, 6e-5] {
        let soot = plain(&mut scene, [color, 2.0 * color, 3.0 * color, 1.0]);
        let material = scene.material_mut(soot).unwrap();
        (material.ior, material.roughness) = (1.0, 1.0);
        scene.objects.iter_mut().filter(|object| object.material.is_some()).for_each(|object| object.material = Some(soot));
        let mut lit = scene.clone();
        lamp(&mut lit, Light { power: 0.8 / color, radius: 0.1, ..Light::new(LightKind::Point) }, Vec3::new(0.0, -3.0, 3.0), Vec3::ZERO);
        both(gpu, &lit, &options(1)).check(&format!("a surface of {color}"), few(1));
    }
}

/// Where `count` things stand on the floor in rows, each turned its own way.
fn rows(count: usize, height: f32) -> Vec<Mat4> {
    let place = |index: usize| {
        let at = Vec3::new((index % 50) as f32 * 0.16 - 4.0, (index / 50) as f32 * 0.2 - 3.0, height);
        Mat4::from_rotation_translation(Quat::from_rotation_z(index as f32), at)
    };
    (0..count).map(place).collect()
}

#[test]
fn one_mesh_in_many_places() {
    let Some(gpu) = gpu() else { return };
    let mut scene = view([240, 160]);
    floor(&mut scene);
    // Each has a colour of its own, and a third of them are not seen by the sun or stand behind others.
    let mut nodes = Nodes::default();
    let hue = nodes.add("attribute", json!({ "Name": "hue", "attributeType": "instancer" }));
    let paint = nodes.from("principledBsdf", json!({ "Roughness": 0.6 }), &[("Base Color", hue, "Color")]);
    let paint = nodes.material(&mut scene, paint, "BSDF");
    let cubes = put(&mut scene, "Cubes", shape(Primitive::Cube { size: 0.09 }, false), Vec3::ZERO, paint);
    let hues = (0..1500).map(|index| Vec4::new((index % 7) as f32 / 7.0, (index % 11) as f32 / 11.0, 0.4, 1.0)).collect();
    scene.object_mut(cubes).unwrap().placed = Some(Arc::new(Placements { places: rows(1500, 0.05), values: vec![("hue".into(), hues)] }));
    // Films over them, one before the other.
    let thin = film(&mut scene, GREEN, 0.3);
    let films = put(&mut scene, "Films", shape(Primitive::Plane { size: 0.2 }, false), Vec3::ZERO, thin);
    scene.object_mut(films).unwrap().placed = Some(Arc::new(Placements { places: rows(400, 0.4), values: Vec::new() }));
    // The first mesh again between two others, in another colour.
    let (red, grey) = (plain(&mut scene, RED), plain(&mut scene, GREY));
    let mesh = scene.object(cubes).unwrap().data.clone();
    for (index, material) in [red, grey, red].into_iter().enumerate() {
        let one = put(&mut scene, "Large", ball(0.5), Vec3::new(index as f32 - 1.0, 2.0, 0.5), material);
        let object = scene.object_mut(one).unwrap();
        if index == 1 {
            (object.data, object.scale) = (mesh.clone(), Vec3::splat(9.0));
        }
    }
    sun(&mut scene, Vec3::new(40.0, 30.0, 0.0), 0.0, Vec3::ONE);
    both(gpu, &scene, &options(2)).check("one mesh in many places", 5);
}

#[test]
fn films_in_one_place_lie_in_the_order_they_are_listed() {
    let Some(gpu) = gpu() else { return };
    let mut scene = view([160, 120]);
    floor(&mut scene);
    let mut nodes = Nodes::default();
    let hue = nodes.add("attribute", json!({ "Name": "hue", "attributeType": "instancer" }));
    let paint = nodes.from("principledBsdf", json!({ "Alpha": 0.6 }), &[("Base Color", hue, "Color")]);
    let paint = nodes.material(&mut scene, paint, "BSDF");
    scene.material_mut(paint).unwrap().alpha_mode = AlphaMode::Blend;
    let films = put(&mut scene, "Films", shape(Primitive::Plane { size: 3.0 }, false), Vec3::Z, paint);
    sun(&mut scene, Vec3::new(40.0, 30.0, 0.0), 0.0, Vec3::ONE);
    // Four sheets in the same place, and two elsewhere: one before the other depends on nothing but
    // which is listed first.
    let places = [0.0f32, 0.0, 3.5, 0.0, 3.5, 0.0].map(|x| Mat4::from_translation(Vec3::new(x, 0.0, 0.0))).to_vec();
    let mut hues = vec![Vec4::X, Vec4::Y, Vec4::Z, Vec4::new(1.0, 1.0, 0.0, 1.0), Vec4::new(0.0, 1.0, 1.0, 1.0), Vec4::ONE];
    let mut last = None;
    for name in ["as listed", "the other way"] {
        let values = vec![("hue".into(), hues.clone())];
        scene.object_mut(films).unwrap().placed = Some(Arc::new(Placements { places: places.clone(), values }));
        let pair = both(gpu, &scene, &options(1));
        pair.check(name, 5);
        let differ = last.replace(pair.gpu.color.clone()).is_none_or(|before: Vec<[f32; 4]>| before != pair.gpu.color);
        assert!(differ, "the order shows");
        hues.reverse();
    }
}

#[test]
fn many_meshes_of_their_own() {
    let Some(gpu) = gpu() else { return };
    let mut scene = view([240, 160]);
    floor(&mut scene);
    let looks = [plain(&mut scene, RED), plain(&mut scene, GREEN), plain(&mut scene, GREY)];
    // Some with an odd number of words, in more memory than is written at once.
    for (index, place) in rows(240, 0.1).into_iter().enumerate() {
        let mesh = shape(Primitive::UvSphere { radius: 0.08, segments: 24 + (index % 5) as u32, rings: 13 }, index % 2 == 0);
        put(&mut scene, "Ball", mesh, place.w_axis.truncate(), looks[index % 3]);
    }
    sun(&mut scene, Vec3::new(40.0, 30.0, 0.0), 0.0, Vec3::ONE);
    both(gpu, &scene, &options(2)).check("many meshes", 5);
}

#[test]
fn without_perspective() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([200, 160]);
    let camera = scene.camera.unwrap();
    let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data else { panic!("a camera") };
    (camera.orthographic, camera.ortho_scale) = (true, 7.0);
    both(gpu, &scene, &options(2)).check("orthographic", few(2));
    // One that sees as far as it can: what is close together still lies one before the other.
    let ObjectData::Camera(camera) = &mut scene.object_mut(scene.camera.unwrap()).unwrap().data else { panic!("a camera") };
    camera.clip_end = 1e9;
    both(gpu, &scene, &options(2)).check("orthographic, very far", few(2));
}

#[test]
fn close_to_the_eye_and_far_away() {
    let Some(gpu) = gpu() else { return };
    // The floor passes under the camera and out to the horizon, and a tube goes around it.
    let mut scene =
        seen_from(Vec3::new(0.3, 0.2, 0.4), Vec3::new(86.0, 3.0, 12.0), Camera { lens: 0.024, clip_end: 1000.0, ..Camera::default() }, [240, 135]);
    let (grey, red) = (plain(&mut scene, GREY), plain(&mut scene, RED));
    put(&mut scene, "Ground", shape(Primitive::Plane { size: 900.0 }, false), Vec3::ZERO, grey);
    let tube = shape(Primitive::Cylinder { vertices: 12, radius: 1.5, depth: 9.0, fill: kition_scene_model::Fill::Nothing }, false);
    let tube = put(&mut scene, "Tube", tube, Vec3::new(0.0, 1.0, 0.6), red);
    scene.object_mut(tube).unwrap().rotation = Vec3::new(90.0, 0.0, 0.0);
    sun(&mut scene, Vec3::new(40.0, 30.0, 0.0), 0.1, Vec3::ONE);
    both(gpu, &scene, &options(2)).check("in a tube", few(2));
    scene.object_mut(tube).unwrap().location.y = 30.0;
    both(gpu, &scene, &options(1)).check("before a tube", few(1));
}

#[test]
fn what_is_seen_through() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let (blue, thin) = (film(&mut scene, [0.1, 0.2, 0.9, 1.0], 0.45), film(&mut scene, GREEN, 0.2));
    put(&mut scene, "Bubble", ball(1.1), Vec3::new(-0.6, -1.4, 1.3), blue);
    let sheet = put(&mut scene, "Sheet", shape(Primitive::Plane { size: 3.0 }, false), Vec3::new(1.0, -0.6, 1.2), thin);
    scene.object_mut(sheet).unwrap().rotation = Vec3::new(65.0, 20.0, 0.0);
    // One that goes through the others and through the floor.
    let cross = put(&mut scene, "Cross", shape(Primitive::Cube { size: 1.6 }, false), Vec3::new(0.2, -1.2, 0.5), thin);
    scene.object_mut(cross).unwrap().rotation = Vec3::new(15.0, 25.0, 40.0);
    for samples in [1, 2] {
        both(gpu, &scene, &options(samples)).check(&format!("films, {samples} samples"), 5);
    }
    // Glass, clear and rough and half there.
    for (transmission, roughness, metallic) in [(1.0, 0.0, 0.0), (0.7, 0.6, 0.0), (0.5, 0.9, 0.5)] {
        let glass = scene.material_mut(blue).unwrap();
        (glass.alpha_mode, glass.base_color, glass.transmission, glass.roughness, glass.metallic) =
            (AlphaMode::Opaque, [0.7, 0.9, 1.0, 1.0], transmission, roughness, metallic);
        both(gpu, &scene, &options(2)).check(&format!("glass that lets {transmission} through"), 5);
    }
    // There or not there, by its alpha.
    for (alpha, few) in [(0.3, 5), (0.7, 5)] {
        let clipped = scene.material_mut(blue).unwrap();
        (clipped.alpha_mode, clipped.transmission, clipped.metallic, clipped.base_color[3]) = (AlphaMode::Clip, 0.0, 0.0, alpha);
        both(gpu, &scene, &options(2)).check(&format!("clipped at {alpha}"), few);
    }
    // Nothing of it is there, and that is enough.
    let clipped = scene.material_mut(blue).unwrap();
    (clipped.alpha_cutoff, clipped.base_color[3]) = (0.0, 0.0);
    both(gpu, &scene, &options(2)).check("clipped at nothing", 5);
}

/// Glass in some places and none in others, which hide what is behind them.
#[test]
fn glass_in_places() {
    let Some(gpu) = gpu() else { return };
    // In the squares of a checker.
    let mut scene = still([240, 160]);
    let mut nodes = Nodes::default();
    let at = nodes.add("textureCoordinate", json!({}));
    let checks = nodes.from("checkerTexture", json!({ "Scale": 3.0 }), &[("Vector", at, "Generated")]);
    let glass = nodes.from("principledBsdf", json!({ "Base Color": GREEN, "Roughness": 0.2 }), &[("Transmission Weight", checks, "Fac")]);
    let glass = nodes.material(&mut scene, glass, "BSDF");
    put(&mut scene, "Bubble", ball(1.1), Vec3::new(-0.6, -1.4, 1.3), glass);
    both(gpu, &scene, &options(2)).check("glass in squares", 8);
    // On one side, with nothing on the other.
    for [front, back] in [["glass", "hole"], ["hole", "glass"]] {
        let mut scene = still([240, 160]);
        let mut nodes = Nodes::default();
        let point = nodes.add("geometryInfo", json!({}));
        let mut side = |what: &str| match what {
            "glass" => nodes.add("principledBsdf", json!({ "Base Color": GREEN, "Roughness": 0.2, "Transmission Weight": 0.8 })),
            _ => nodes.add("transparentBsdf", json!({})),
        };
        let (front_side, back_side) = (side(front), side(back));
        let mix =
            nodes.from("mixShader", json!({}), &[("Fac", point, "Backfacing"), ("Shader", front_side, "BSDF"), ("Shader_001", back_side, "BSDF")]);
        let glass = nodes.material(&mut scene, mix, "Shader");
        let mut bowl = ball(1.1);
        bowl.faces.truncate(bowl.faces.len() / 2);
        bowl.uvs.truncate(bowl.faces.len());
        put(&mut scene, "Bowl", bowl, Vec3::new(-0.6, -1.4, 1.3), glass);
        both(gpu, &scene, &options(2)).check(&format!("{front} in front, {back} behind"), 8);
    }
}

/// Holes in the squares of a checker, which let some of the light through where they are not.
fn lace(scene: &mut Scene, scale: f32, alpha: f32) -> Id {
    let mut nodes = Nodes::default();
    let at = nodes.add("textureCoordinate", json!({}));
    // A sheet must not lie where one check ends and another begins.
    let moved = nodes.from("vectorMath", json!({ "operation": "add", "Vector_001": [0.02, 0.03, 0.05] }), &[("Vector", at, "Object")]);
    let checks = nodes.from("checkerTexture", json!({ "Scale": scale }), &[("Vector", moved, "Vector")]);
    let part = nodes.from("math", json!({ "operation": "multiply", "Value_001": alpha }), &[("Value", checks, "Fac")]);
    let hole = nodes.add("transparentBsdf", json!({}));
    let cloth = nodes.add("diffuseBsdf", json!({ "Color": RED }));
    let mix = nodes.from("mixShader", json!({}), &[("Fac", part, "Value"), ("Shader", hole, "BSDF"), ("Shader_001", cloth, "BSDF")]);
    nodes.material(scene, mix, "Shader")
}

#[test]
fn holes_and_the_light_through_them() {
    let Some(gpu) = gpu() else { return };
    for (alpha, scale) in [(1.0, 3.0), (0.6, 3.0), (0.4, 11.0)] {
        for mode in [AlphaMode::Opaque, AlphaMode::Clip, AlphaMode::Blend] {
            let mut scene = still([240, 160]);
            let lace = lace(&mut scene, scale, alpha);
            scene.material_mut(lace).unwrap().alpha_mode = mode;
            let sheet = put(&mut scene, "Lace", shape(Primitive::Plane { size: 3.5 }, false), Vec3::new(0.4, -0.5, 2.2), lace);
            scene.object_mut(sheet).unwrap().rotation = Vec3::new(20.0, 8.0, 30.0);
            put(&mut scene, "Lace ball", ball(0.9), Vec3::new(-1.0, -1.8, 1.0), lace);
            both(gpu, &scene, &options(2)).check(&format!("{mode:?} lace, {alpha} there"), 8);
        }
    }
}

#[test]
fn films_dim_the_light() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let (blue, thin) = (film(&mut scene, [0.1, 0.2, 0.9, 1.0], 0.45), film(&mut scene, GREEN, 0.2));
    for (at, material) in [(2.0, blue), (2.6, thin), (3.1, blue)] {
        let sheet = put(&mut scene, "Film", shape(Primitive::Plane { size: 2.5 }, false), Vec3::new(at - 2.5, 0.2, at), material);
        scene.object_mut(sheet).unwrap().rotation = Vec3::new(5.0, at * 4.0, 20.0);
    }
    sun(&mut scene, Vec3::new(10.0, -30.0, 0.0), 1.5, Vec3::new(0.6, 0.6, 0.9));
    both(gpu, &scene, &options(2)).check("three films over a floor", 5);
}

/// A sheet that is there where its bent normal points up. A shadow knows no tangents to bend it along.
#[test]
fn holes_that_follow_tangents() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let mut nodes = Nodes::default();
    let bent = nodes.add("normalMap", json!({ "Color": [0.9, 0.5, 0.7, 1.0] }));
    let parts = nodes.from("separateXyz", json!({}), &[("Vector", bent, "Normal")]);
    let hole = nodes.add("transparentBsdf", json!({}));
    let cloth = nodes.add("diffuseBsdf", json!({ "Color": RED }));
    let mix = nodes.from("mixShader", json!({}), &[("Fac", parts, "Z"), ("Shader", hole, "BSDF"), ("Shader_001", cloth, "BSDF")]);
    let sheet = nodes.material(&mut scene, mix, "Shader");
    put(&mut scene, "Sheet", shape(Primitive::Plane { size: 2.5 }, false), Vec3::new(0.0, 0.0, 2.6), sheet);
    both(gpu, &scene, &options(2)).check("a bent sheet", 8);
}

/// The sides turned away from the eye as an outline, the others not there at all.
#[test]
fn outlines_of_one_side() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([240, 160]);
    let mut nodes = Nodes::default();
    let point = nodes.add("geometryInfo", json!({}));
    let ink = nodes.add("emission", json!({ "Color": [0.02, 0.0, 0.05, 1.0] }));
    let hole = nodes.add("transparentBsdf", json!({}));
    let mix = nodes.from("mixShader", json!({}), &[("Fac", point, "Backfacing"), ("Shader", ink, "Emission"), ("Shader_001", hole, "BSDF")]);
    let ink = nodes.material(&mut scene, mix, "Shader");
    let mut shell = ball(1.08);
    for face in &mut shell.faces {
        face.reverse();
    }
    for uv in &mut shell.uvs {
        uv.reverse();
    }
    put(&mut scene, "Shell", shell, Vec3::new(-2.0, 0.3, 1.0), ink);
    both(gpu, &scene, &options(2)).check("an outline", 5);
}

#[test]
fn larger_than_the_room_kept_for_it() {
    let Some(gpu) = gpu() else { return };
    // More samples than are drawn at once.
    both(gpu, &still([720, 420]), &options(4)).check("in bands", few(4));
    // More layers, and more dimmed places in the shadow maps of three suns, than there is room for
    // at first: a GPU that has drawn nothing yet has to find that out.
    let fresh = Gpu::open().unwrap();
    let mut scene = view([720, 480]);
    floor(&mut scene);
    let thin = film(&mut scene, GREEN, 0.15);
    for layer in 0..5 {
        let at = Vec3::new(0.0, -2.0 + 0.3 * layer as f32, 0.5 + 0.4 * layer as f32);
        let sheet = put(&mut scene, "Film", shape(Primitive::Plane { size: 9.0 }, false), at, thin);
        let object = scene.object_mut(sheet).unwrap();
        (object.rotation, object.casts_shadow) = (Vec3::new(3.0 * layer as f32, 2.0, 0.0), layer == 4);
    }
    // Something wide around it, so that no shadow map is all film.
    let grey = plain(&mut scene, GREY);
    for x in [-9.0, 9.0] {
        put(&mut scene, "Post", shape(Primitive::Cube { size: 1.0 }, false), Vec3::new(x, 3.0, 0.5), grey);
    }
    for lean in [-20.0, 5.0, 25.0] {
        sun(&mut scene, Vec3::new(20.0, lean, 0.0), 0.1, Vec3::splat(0.4));
    }
    both(&fresh, &scene, &options(2)).check("five films", few(2));
}

/// Meshes, shaders and images are kept from picture to picture: none may be taken for another's.
#[test]
fn one_picture_after_another() {
    let Some(gpu) = gpu() else { return };
    let mut scene = still([160, 100]);
    let lace = lace(&mut scene, 3.0, 1.0);
    let first = both(gpu, &scene, &options(1));
    first.check("the first", few(1));
    for turn in 1..4 {
        let step = turn as f32;
        let name = ["Ball", "Cube", "Ring"][turn - 1];
        let object = scene.objects.iter_mut().find(|object| object.name == name).unwrap();
        (object.location.z, object.rotation.x) = (object.location.z + 0.2 * step, 30.0 * step);
        object.material = Some(lace);
        if let ObjectData::Mesh(mesh) = &mut object.data {
            mesh.positions.iter_mut().for_each(|at| at.x *= 1.0 + 0.1 * step);
        }
        both(gpu, &scene, &options(1)).check(&format!("after {turn} changes"), 8);
    }
    let again = both(gpu, &still([160, 100]), &options(1));
    assert_eq!(first.gpu.color, again.gpu.color);
}

/// As a picture for a screen, light brighter than white is cut off sample by sample.
#[test]
fn for_a_screen() {
    let Some(gpu) = gpu() else { return };
    let scene = still([200, 120]);
    let drawn = gpu.render(&scene, &options(3), &mut Default::default(), false).unwrap().unwrap();
    let software = render_camera_cached(&scene, &options(3), &mut Default::default()).unwrap();
    let far = drawn.color.iter().zip(&software.color).filter(|(a, b)| alike::apart(**a, **b) > alike::STEP).count();
    assert!(far * 1000 <= software.color.len() * few(3), "{far}");
}

/// One that no memory holds is refused before anything is drawn.
#[test]
fn far_too_large() {
    let scene = still([u32::MAX, u32::MAX]);
    let refused = render_camera_cached(&scene, &options(2), &mut Default::default()).err().unwrap();
    assert!(refused.contains("too large"), "{refused}");
    if let Some(gpu) = gpu() {
        assert!(gpu.render(&scene, &options(2), &mut Default::default(), false).is_err());
    }
}

/// Drawn by the software renderer alone, whoever is asked.
#[test]
fn pictures_it_leaves() {
    let Some(gpu) = gpu() else { return };
    let same = |scene: &Scene, options: &RenderOptions, name: &str| {
        let pair = both(gpu, scene, options);
        assert!(!pair.drew, "{name}: the GPU drew it after all");
        assert_eq!(pair.gpu.color, pair.software.color, "{name}");
    };
    let scene = still([80, 50]);
    let mut mirror = scene.clone();
    let metal = mirror.objects.iter().find(|object| object.name == "Ball").unwrap().material.unwrap();
    let metal = mirror.material_mut(metal).unwrap();
    (metal.metallic, metal.roughness) = (1.0, 0.1);
    same(&mirror, &options(1), "a mirror");
    let mut fibres = scene.clone();
    let cloth = fibres.objects.iter().find(|object| object.name == "Ball").unwrap().material.unwrap();
    fibres.material_mut(cloth).unwrap().sheen_color = Vec3::splat(0.5);
    same(&fibres, &options(1), "fibres");
    let mut dark = scene.clone();
    dark.objects.retain(|object| !matches!(object.data, ObjectData::Light(_)));
    same(&dark, &options(1), "no light of its own");
    // What is far away along parallel lines leaves the GPU too few depths for the rest.
    let mut wide = scene.clone();
    let ObjectData::Camera(camera) = &mut wide.object_mut(scene.camera.unwrap()).unwrap().data else { panic!("a camera") };
    (camera.orthographic, camera.ortho_scale, camera.clip_end) = (true, 7.0, 1e9);
    let red = plain(&mut wide, RED);
    put(&mut wide, "Moon", ball(1.0), Vec3::new(0.0, 1e7, -5e6), red);
    same(&wide, &options(1), "something very far away");
}
