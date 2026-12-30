//! The edge of the light on a coarse mesh with smooth normals, under a low sun: it goes where the
//! normals turn from the light, not where the flat triangles do.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

const SIDE: u32 = 64;

/// A white ball of radius 1 in `segments`, seen from straight above in a frame 2 metres wide,
/// under a sun 20 degrees over the horizon that is off by `turn` degrees.
fn ball(segments: u32, smooth: bool, turn: f32, shadow: bool) -> Vec<f32> {
    let mut scene = Scene::empty();
    scene.world.color = Vec3::ZERO;
    (scene.render.width, scene.render.height) = (SIDE, SIDE);
    let mut mesh = Primitive::UvSphere { segments, rings: segments * 2 / 3, radius: 1.0 }.build().unwrap();
    mesh.smooth = smooth;
    let ball = scene.add_object("Ball", ObjectData::mesh(mesh));
    let white = scene.add_material("White");
    let material = scene.material_mut(white).unwrap();
    (material.base_color, material.roughness, material.ior) = ([0.8, 0.8, 0.8, 1.0], 1.0, 1.0);
    let object = scene.object_mut(ball).unwrap();
    (object.material, object.casts_shadow) = (Some(white), shadow);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, radius: 0.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(0.0, 70.0, turn);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 2.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::new(0.0, 0.0, 10.0);
    scene.camera = Some(camera);
    let mut tracer = Tracer::new(&scene, TraceOptions { samples: 32, bounces: 0, ..Default::default() }).unwrap();
    tracer.finish();
    tracer.linear().iter().map(|pixel| pixel[1]).collect()
}

/// The largest step from a pixel to the next in the middle of the ball, over the brightest.
fn step(picture: &[f32]) -> f32 {
    let side = SIDE as usize;
    let middle = |x: usize, y: usize| Vec3::new(x as f32 + 0.5 - 32.0, y as f32 + 0.5 - 32.0, 0.0).length() < 24.0;
    let at = |x: usize, y: usize| picture[y * side + x];
    let steps = (0..side - 1).flat_map(|y| (0..side - 1).map(move |x| (x, y))).filter(|(x, y)| middle(*x, *y));
    let largest = steps.map(|(x, y)| (at(x + 1, y) - at(x, y)).abs().max((at(x, y + 1) - at(x, y)).abs())).fold(0.0, f32::max);
    largest / picture.iter().copied().fold(0.0, f32::max)
}

#[test]
fn a_coarse_ball_has_a_soft_round_edge() {
    for turn in [0.0, 10.0, 25.0] {
        let picture = ball(12, true, turn, true);
        // Flat, the light ends at the triangles' sides; a finer ball says how soft it may be.
        let (flat, fine) = (step(&ball(12, false, turn, true)), step(&ball(96, true, turn, true)));
        assert!(flat > 0.15, "{turn}: {flat}");
        assert!(step(&picture) < 0.09 && fine < 0.09, "{turn}: {} {fine}", step(&picture));
        // As much light as the finer ball gets.
        let sum = |picture: &[f32]| picture.iter().sum::<f32>();
        let share = sum(&picture) / sum(&ball(96, true, turn, true));
        assert!((share - 1.0).abs() < 0.06, "{turn}: {share}");
    }
}

#[test]
fn nothing_shades_a_round_mesh_but_what_stands_before_it() {
    let (with, without) = (ball(12, true, 10.0, true), ball(12, true, 10.0, false));
    let apart = with.iter().zip(&without).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(apart < 0.02 * without.iter().copied().fold(0.0, f32::max), "{apart}");
}
