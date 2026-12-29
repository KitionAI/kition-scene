//! A path-traced picture is filtered as a fast one is: a Blackman-Harris window that reaches the
//! render setting's number of pixels to each side.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::f32::consts::TAU;

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

const SIDE: u32 = 16;

/// White on the left half of the picture and black on the right, the edge between two pixels.
fn edge(filter_scale: f32) -> Vec<f32> {
    let mut scene = Scene::empty();
    let sheet = scene.add_object("Sheet", ObjectData::mesh(Primitive::Plane { size: 8.0 }.build().unwrap()));
    let white = scene.add_material("White");
    let surface = scene.material_mut(white).unwrap();
    surface.base_color = [0.0, 0.0, 0.0, 1.0];
    (surface.emission, surface.emission_strength, surface.ior) = (Vec3::ONE, 1.0, 1.0);
    let object = scene.object_mut(sheet).unwrap();
    (object.material, object.location.x) = (Some(white), -4.0);
    scene.world.strength = 0.0;
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 2.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 2.0;
    scene.camera = Some(camera);
    (scene.render.width, scene.render.height, scene.render.filter_scale) = (SIDE, SIDE, filter_scale);
    let options = TraceOptions { samples: 256, bounces: 0, denoise: false, seed: 2, clamp_indirect: 0.0, volume_bounces: 0, passes: false };
    let mut tracer = Tracer::new(&scene, options).unwrap();
    tracer.finish();
    let light = tracer.linear();
    // A row of pixels, each the mean of those above and below it.
    (0..SIDE).map(|x| (0..SIDE).map(|y| light[(y * SIDE + x) as usize].x).sum::<f32>() / SIDE as f32).collect()
}

/// The share of the window left of a line `offset` pixels to the right of its middle.
fn share(offset: f32, radius: f32) -> f32 {
    let x = (offset / (2.0 * radius)).clamp(-0.5, 0.5);
    let area = |x: f32| x + (0.48829 * (TAU * x).sin() + 0.07064 * (2.0 * TAU * x).sin() + 0.003_893_3 * (3.0 * TAU * x).sin()) / (TAU * 0.35875);
    (area(x) - area(-0.5)) / (area(0.5) - area(-0.5))
}

#[test]
fn an_edge_is_as_soft_as_the_filter_is_wide() {
    for radius in [1.0, 1.5, 2.0] {
        for (x, seen) in edge(radius).into_iter().enumerate() {
            let expected = share(SIDE as f32 / 2.0 - (x as f32 + 0.5), radius);
            assert!((seen - expected).abs() < 0.01, "radius {radius}, pixel {x}: {seen} against {expected}");
        }
    }
    let hard = edge(0.0);
    assert!(
        hard[..8].iter().all(|value| *value == 1.0) && hard[8..].iter().all(|value| *value == 0.0),
        "without a filter a pixel keeps to itself: {hard:?}"
    );
}
