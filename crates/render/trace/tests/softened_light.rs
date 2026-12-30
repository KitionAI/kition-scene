//! Light focused through glass onto a matt floor: a denoised picture has it without specks and as
//! bright as it is, and a picture that is not denoised keeps its sharp edges.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

const SIDE: u32 = 40;

/// A glass ball over a grey floor, lit from the side, with a camera on the floor beside it.
fn lens() -> Scene {
    let mut scene = Scene::empty();
    scene.world.color = Vec3::ZERO;
    (scene.render.width, scene.render.height) = (SIDE, SIDE);
    let floor = scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    let grey = scene.add_material("Grey");
    let material = scene.material_mut(grey).unwrap();
    (material.base_color, material.roughness) = ([0.5, 0.5, 0.5, 1.0], 1.0);
    scene.object_mut(floor).unwrap().material = Some(grey);
    let mut round = Primitive::UvSphere { segments: 48, rings: 24, radius: 0.5 }.build().unwrap();
    round.smooth = true;
    let ball = scene.add_object("Ball", ObjectData::mesh(round));
    let glass = scene.add_material("Glass");
    let material = scene.material_mut(glass).unwrap();
    (material.base_color, material.roughness, material.transmission) = ([1.0, 1.0, 1.0, 1.0], 0.0, 1.0);
    let object = scene.object_mut(ball).unwrap();
    (object.material, object.location) = (Some(glass), Vec3::new(0.0, 0.0, 0.6));
    let mut lamp = Light::new(LightKind::Area);
    (lamp.power, lamp.radius) = (300.0, 0.25);
    let lamp = scene.add_object("Lamp", ObjectData::Light(lamp));
    let object = scene.object_mut(lamp).unwrap();
    (object.location, object.rotation) = (Vec3::new(-3.0, 0.0, 3.6), Vec3::new(0.0, -45.0, 0.0));
    let camera = scene.add_object("Camera", ObjectData::Camera(Default::default()));
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (Vec3::new(0.7, 0.0, 6.0), Vec3::ZERO);
    scene.camera = Some(camera);
    scene
}

fn picture(samples: u32, denoise: bool, seed: u64) -> Vec<f32> {
    let mut tracer = Tracer::new(&lens(), TraceOptions { samples, bounces: 6, denoise, seed, clamp_indirect: 0.0, ..Default::default() }).unwrap();
    tracer.finish();
    tracer.linear().iter().map(|pixel| pixel[1]).collect()
}

#[test]
fn light_through_glass_has_no_specks_when_noise_is_smoothed_away() {
    let mean = |picture: &[f32]| picture.iter().sum::<f32>() / picture.len() as f32;
    // How far two pictures of the same scene are apart, against how bright they are.
    let apart = |samples: u32, denoise: bool| {
        let (a, b) = (picture(samples, denoise, 1), picture(samples, denoise, 2));
        a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32 / mean(&a)
    };
    let (exact, soft) = (mean(&picture(1024, false, 3)), mean(&picture(64, true, 3)));
    eprintln!("sent {exact}, softened {soft}");
    assert!((soft / exact - 1.0).abs() < 0.25, "the softened light is {soft}, {exact} was sent");
    let (specks, smooth) = (apart(32, false), apart(32, true));
    eprintln!("specks {specks}, smooth {smooth}");
    assert!(smooth < specks * 0.3, "{smooth} against {specks}");
}

/// A bright lamp mirrored in a polished floor is as bright there as the lamp is.
#[test]
fn a_mirrored_lamp_is_not_dimmed() {
    let mut scene = lens();
    let ball = scene.object_named("Ball").unwrap().id;
    scene.object_mut(ball).unwrap().location = Vec3::new(0.0, 60.0, 0.0);
    let floor = scene.object_named("Floor").unwrap().material.unwrap();
    let material = scene.material_mut(floor).unwrap();
    (material.base_color, material.roughness, material.metallic) = ([1.0, 1.0, 1.0, 1.0], 0.02, 1.0);
    let camera = scene.camera.unwrap();
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (Vec3::new(3.0, 0.0, 3.6), Vec3::new(0.0, 39.8, 0.0));
    let brightest = |clamp_indirect: f32| {
        let mut tracer = Tracer::new(&scene, TraceOptions { samples: 64, clamp_indirect, ..Default::default() }).unwrap();
        tracer.finish();
        tracer.linear().iter().map(|pixel| pixel[1]).fold(0.0f32, f32::max)
    };
    let (limited, whole) = (brightest(10.0), brightest(0.0));
    assert!(whole > 100.0, "{whole}");
    assert!((limited / whole - 1.0).abs() < 1e-3, "{limited} against {whole}");
}
