//! Glass, alpha, depth of field, and the world image in the path tracer.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::hdr;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::{AlphaMode, Image, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, render};
use serde_json::json;

fn small(mut scene: Scene) -> Scene {
    scene.render.width = 64;
    scene.render.height = 36;
    scene
}

fn options(samples: u32) -> TraceOptions {
    TraceOptions { samples, bounces: 6, denoise: false, seed: 1, clamp_indirect: 0.0, volume_bounces: 0, passes: false }
}

fn pixel(image: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * width + x) * 4) as usize;
    [image[at], image[at + 1], image[at + 2]]
}

/// The starter scene with the cube's material changed and a red wall behind it.
fn with_wall(edit: impl FnOnce(&mut kition_scene_model::Material)) -> Scene {
    let mut scene = small(Scene::starter());
    let cube = scene.object_named("Cube").unwrap().id;
    let material = scene.object(cube).unwrap().material.unwrap();
    edit(scene.material_mut(material).unwrap());
    let wall = scene.add_object("Wall", ObjectData::mesh(Primitive::Plane { size: 30.0 }.build().unwrap()));
    let red = scene.add_material("Red");
    scene.material_mut(red).unwrap().base_color = [0.8, 0.02, 0.02, 1.0];
    scene.material_mut(red).unwrap().emission = Vec3::new(1.0, 0.0, 0.0);
    scene.material_mut(red).unwrap().emission_strength = 1.0;
    let object = scene.object_mut(wall).unwrap();
    object.material = Some(red);
    object.location = Vec3::new(-6.0, 6.0, 0.0);
    object.rotation = Vec3::new(90.0, 0.0, 46.69205);
    scene
}

#[test]
fn glass_and_alpha_show_the_wall_through_the_cube() {
    let (opaque, width, _) = render(&with_wall(|_| {}), options(16)).unwrap();
    let (glass, ..) = render(
        &with_wall(|material| {
            material.transmission = 1.0;
            material.roughness = 0.0;
        }),
        options(16),
    )
    .unwrap();
    let (clipped, ..) = render(
        &with_wall(|material| {
            material.base_color[3] = 0.2;
            material.alpha_mode = AlphaMode::Clip;
        }),
        options(16),
    )
    .unwrap();
    let [r, g, _] = pixel(&opaque, width, 32, 18);
    assert!(r.abs_diff(g) < 20, "a grey cube: {r} {g}");
    let [r, g, _] = pixel(&glass, width, 32, 18);
    assert!(r > g + 30, "the red wall through the glass: {r} {g}");
    let [r, g, _] = pixel(&clipped, width, 32, 18);
    assert!(r > g + 60, "the wall alone where the cube is clipped away: {r} {g}");
}

#[test]
fn depth_of_field_keeps_the_focused_object_sharp_and_blurs_the_rest() {
    let sharp = small(Scene::starter());
    let focused = |focus_on_cube: bool| {
        let mut scene = sharp.clone();
        let cube = scene.object_named("Cube").unwrap().id;
        let camera = scene.camera.unwrap();
        if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
            camera.dof.enabled = true;
            camera.dof.f_stop = 0.2;
            camera.dof.focus_distance = 2.0;
            camera.dof.focus_object = focus_on_cube.then_some(cube);
        }
        scene
    };
    let (pinhole, ..) = render(&sharp, options(64)).unwrap();
    let difference = |image: &[u8]| -> f64 { image.iter().zip(&pinhole).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / image.len() as f64 };
    let (on_cube, ..) = render(&focused(true), options(64)).unwrap();
    let (near, ..) = render(&focused(false), options(64)).unwrap();
    let (in_focus, out_of_focus) = (difference(&on_cube), difference(&near));
    assert!(out_of_focus > in_focus * 3.0, "focused on the cube {in_focus:.2}, focused 2 m away {out_of_focus:.2}");
}

#[test]
fn a_world_image_lights_the_scene() {
    let (width, height) = (32, 16);
    let pixels: Vec<[f32; 3]> = (0..width * height).map(|index| if index / width < height / 2 { [0.1, 0.3, 1.0] } else { [0.0, 0.0, 0.0] }).collect();
    let mut scene = small(Scene::starter());
    let light = scene.object_named("Light").unwrap().id;
    scene.remove_objects(&[light]).unwrap();
    let hash = scene.add_image(Image::new("Sky.hdr", hdr::encode(width, height, &pixels)).unwrap());
    scene.world.image = Some(hash);
    let (image, w, _) = render(&scene, options(32)).unwrap();
    let [r, _, b] = pixel(&image, w, 32, 12);
    assert!(b > r + 20, "the cube's top is lit by the blue sky: {r} {b}");
}

/// Two lights of one brightness and different hues meet at a line: the denoiser keeps the line
/// where the undenoised picture has it. An emissive surface reflects nothing, so its albedo guide
/// is its emission's colour (it was black for both, and the filter averaged across).
#[test]
fn the_denoiser_keeps_the_edge_between_two_emissive_surfaces() {
    let mut scene = small(Scene::starter());
    let cube = scene.object_named("Cube").unwrap().id;
    scene.remove_objects(&[cube]).unwrap();
    for (name, x, emission) in [("Warm", -15.0, Vec3::new(0.9, 0.25, 0.2)), ("Cool", 15.0, Vec3::new(0.2, 0.42, 0.9))] {
        let plane = scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 30.0 }.build().unwrap()));
        let material = scene.add_material(name);
        let edit = scene.material_mut(material).unwrap();
        edit.base_color = [0.0, 0.0, 0.0, 1.0];
        edit.emission = emission;
        edit.emission_strength = 1.0;
        let object = scene.object_mut(plane).unwrap();
        object.material = Some(material);
        object.location = Vec3::new(x, 0.0, 0.0);
    }
    let (raw, width, height) = render(&scene, options(4)).unwrap();
    let (denoised, ..) = render(&scene, TraceOptions { denoise: true, ..options(4) }).unwrap();
    let mut worst = 0u8;
    for y in 0..height {
        for x in 0..width {
            let (a, b) = (pixel(&raw, width, x, y), pixel(&denoised, width, x, y));
            worst = worst.max((0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap());
        }
    }
    assert!(worst <= 24, "the denoiser moved a pixel by {worst}");
}

#[test]
fn emission_map_colours_a_surface_in_the_dark() {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 0]).unwrap();
    let mut scene = small(Scene::starter());
    let hash = scene.add_image(Image::new("light.png", bytes).unwrap());
    scene.world.strength = 0.;
    for object in &mut scene.objects {
        if matches!(object.data, ObjectData::Light(_)) {
            object.hidden = true;
        }
    }
    let cube = scene.object_named("Cube").unwrap();
    let material = scene.material_mut(cube.material.unwrap()).unwrap();
    material.emission = Vec3::ONE;
    material.emission_strength = 1.;
    material.emission_texture = Some(hash);
    let (image, width, height) = render(&scene, options(2)).unwrap();
    let [r, g, b] = pixel(&image, width, width / 2, height / 2);
    assert!(r > 220 && g < 5 && b < 5, "{r} {g} {b}");
}

#[test]
fn time_of_the_scene_reaches_the_graph_of_a_material() {
    let mut scene = with_wall(|_| {});
    let (group, bsdf, output, time) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    let mut graph = NodeGroup::shader(group, "Pulse", bsdf, output);
    graph.node_mut(bsdf).unwrap().values.insert("Emission Color".into(), json!([0.0, 0.0, 1.0, 1.0]));
    graph.nodes.push(Node { id: time, kind: "sceneTime".into(), location: [0.0, 0.0], values: Default::default() });
    graph.links.push(Link { from: time, from_socket: "Seconds".into(), to: bsdf, to_socket: "Emission Strength".into() });
    scene.node_groups.push(graph);
    let cube = scene.object_named("Cube").unwrap().id;
    let material = scene.object(cube).unwrap().material.unwrap();
    scene.material_mut(material).unwrap().shader = Some(group);
    scene.animation.timeline.fps = 24.0;
    let mut blue = |frame: f32| {
        scene.go_to_frame(frame);
        pixel(&render(&scene, options(8)).unwrap().0, 64, 32, 18)[2]
    };
    let (first, second) = (blue(0.0), blue(24.0));
    assert!(second > 200 && first < 150, "blue {first} at the start, {second} a second later");
}

/// The specular level of the nodes sets how much of the world a surface reflects; without it a black surface is black.
#[test]
fn the_specular_level_of_the_nodes_sets_how_much_a_surface_reflects() {
    let shown = |level: f32| {
        let mut scene = small(Scene::starter());
        let lamps: Vec<_> = scene.objects.iter().filter(|object| matches!(object.data, ObjectData::Light(_))).map(|object| object.id).collect();
        for lamp in lamps {
            let ObjectData::Light(light) = &mut scene.object_mut(lamp).unwrap().data else { continue };
            light.power = 0.0;
        }
        scene.world.color = Vec3::ONE;
        scene.world.strength = 1.0;
        let (group, bsdf, output) = (scene.take_id(), scene.take_id(), scene.take_id());
        let mut graph = NodeGroup::shader(group, "Black", bsdf, output);
        let values = &mut graph.node_mut(bsdf).unwrap().values;
        values.insert("Base Color".into(), json!([0.0, 0.0, 0.0, 1.0]));
        values.insert("Specular IOR Level".into(), json!(level));
        scene.node_groups.push(graph);
        let cube = scene.object_named("Cube").unwrap().id;
        let material = scene.object(cube).unwrap().material.unwrap();
        scene.material_mut(material).unwrap().shader = Some(group);
        pixel(&render(&scene, options(16)).unwrap().0, 64, 32, 18)[1]
    };
    let (none, usual, twice) = (shown(0.0), shown(0.5), shown(1.0));
    assert_eq!(none, 0, "a black surface without a specular part");
    assert!(usual > 20 && twice > usual + 10, "level 0.5 gives {usual}, level 1 {twice}");
}
