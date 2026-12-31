//! The shapes of lights, against what they give a floor by the geometry of their form; the soft edge
//! of a spot's cone; and many lights, each of which is looked at from time to time only, but always
//! when the floor mirrors it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

/// A matt floor under `lamps`, seen from straight above in a frame `across` metres wide.
fn floor(lamps: &[(Light, Vec3)], across: f32) -> Scene {
    let mut scene = Scene::empty();
    scene.world.color = Vec3::ZERO;
    (scene.render.width, scene.render.height) = (32, 32);
    let floor = scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 40.0 }.build().unwrap()));
    let grey = scene.add_material("Grey");
    let material = scene.material_mut(grey).unwrap();
    (material.base_color, material.roughness) = ([0.5, 0.5, 0.5, 1.0], 1.0);
    scene.object_mut(floor).unwrap().material = Some(grey);
    for (light, at) in lamps {
        let lamp = scene.add_object("Lamp", ObjectData::Light(light.clone()));
        let object = scene.object_mut(lamp).unwrap();
        object.location = *at;
        object.unseen.by_camera = true;
    }
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: across, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::new(0.0, 0.0, 30.0);
    scene.camera = Some(camera);
    scene
}

fn picture(scene: &Scene, samples: u32) -> Vec<f32> {
    let mut tracer = Tracer::new(scene, TraceOptions { samples, bounces: 0, ..Default::default() }).unwrap();
    tracer.finish();
    tracer.linear().iter().map(|pixel| pixel[1]).collect()
}

/// A sun as strong as 2, `angle` degrees wide, straight above.
fn sun(angle: f32) -> Light {
    Light { power: 2.0, angle, ..Light::new(LightKind::Sun) }
}

/// The light on the floor right under one light, `height` metres below it.
fn under(light: &Light, height: f32) -> f32 {
    let picture = picture(&floor(&[(light.clone(), Vec3::new(0.0, 0.0, height))], 0.02), 32);
    picture.iter().sum::<f32>() / picture.len() as f32
}

fn close(found: f32, expected: f32, what: &str) {
    assert!((found / expected - 1.0).abs() < 0.02, "{what}: {found}, not {expected}");
}

#[test]
fn a_panel_lights_as_its_form_does() {
    // Over a floor at a distance of 1, what a point of it gets of 1 W: a square of side 2, a disc
    // as wide, and a strip of 2 by 0.5 (the form factors of a parallel rectangle and disc).
    let panel = Light { power: 100.0, radius: 2.0, ..Light::new(LightKind::Area) };
    let square = under(&panel, 1.0);
    assert!(square > 0.0);
    close(under(&Light { round: true, ..panel.clone() }, 1.0) / square, 0.159_155 / 0.138_532, "the disc against the square");
    close(under(&Light { height: Some(0.5), ..panel }, 1.0) / square, 0.197_685 / 0.138_532, "the strip against the square");
}

#[test]
fn a_soft_falloff_lights_as_a_disc_that_faces_the_floor() {
    let ball = Light { power: 100.0, radius: 1.0, ..Light::new(LightKind::Point) };
    let disc = Light { soft_falloff: true, ..ball.clone() };
    // Intensity over d² from a ball, over d² + r² from a disc.
    let far = under(&ball, 2.0);
    close(under(&disc, 2.0) / far, 0.8, "two metres away");
    // Within its radius a ball gives nothing, a disc what it gives anywhere.
    assert_eq!(under(&ball, 0.5), 0.0);
    close(under(&disc, 0.5) / far, 3.2, "half a metre away");
}

#[test]
fn a_spot_softens_over_its_share_of_the_cone() {
    let spot = |blend: f32| Light { power: 100.0, radius: 0.0, spot_size: 60.0, spot_blend: blend, ..Light::new(LightKind::Spot) };
    // One metre up, so that the cone's edge is 0.577 m from the middle.
    let across = |blend: f32| picture(&floor(&[(spot(blend), Vec3::Z)], 1.6), 16);
    let (sharp, soft) = (across(0.0), across(1.0));
    let at = |picture: &[f32], x: f32| picture[16 * 32 + (16.0 + x * 20.0) as usize];
    close(at(&soft, 0.02), at(&sharp, 0.02), "in the middle");
    // The pixel's middle is 0.325 m out: 18° of the 30°.
    let t: f32 = ((1.0 / 1.0_f32.hypot(0.325)) - 0.866_025) / (1.0 - 0.866_025);
    close(at(&soft, 0.31) / at(&sharp, 0.31), t * t * (3.0 - 2.0 * t), "half way out");
    assert_eq!((at(&sharp, 0.7), at(&soft, 0.7)), (0.0, 0.0));
}

#[test]
fn many_lights_give_together_what_each_gives_alone() {
    // A street of lamps of very different powers, some of them close to the floor.
    let lamps: Vec<(Light, Vec3)> = (0..24)
        .map(|index| {
            let turn = index as f32 * 2.4;
            let at = Vec3::new(turn.cos(), turn.sin(), 0.0) * (index as f32 / 4.0) + Vec3::Z * (0.5 + (index % 5) as f32);
            (Light { power: 1.0 + (index % 7) as f32 * 40.0, radius: 0.0, ..Light::new(LightKind::Point) }, at)
        })
        .collect();
    let mut alone = vec![0.0f32; 32 * 32];
    for lamp in &lamps {
        for (sum, light) in alone.iter_mut().zip(picture(&floor(std::slice::from_ref(lamp), 8.0), 16)) {
            *sum += light;
        }
    }
    let together = picture(&floor(&lamps, 8.0), 256);
    let mean = |picture: &[f32]| picture.iter().sum::<f32>() / picture.len() as f32;
    assert!((mean(&together) / mean(&alone) - 1.0).abs() < 0.005, "{} together, {} one by one", mean(&together), mean(&alone));
    // Not only on the whole: in every quarter of the floor.
    for (y, x) in [(0, 0), (0, 16), (16, 0), (16, 16)] {
        let quarter = |picture: &[f32]| (0..256).map(|index| picture[(y + index / 16) * 32 + x + index % 16]).sum::<f32>();
        close(quarter(&together), quarter(&alone), "a quarter of the floor");
    }
}

#[test]
fn a_lamp_mirrored_in_a_floor_is_clear_among_brighter_ones() {
    // Right over the floor a weak blue lamp, which a polished metal floor mirrors to the camera;
    // around it a ring of strong white ones, which it mirrors away.
    let blue = Light { power: 5.0, radius: 0.0, color: Vec3::Z, ..Light::new(LightKind::Point) };
    let mut lamps = vec![(blue, Vec3::Z * 4.0)];
    lamps.extend((0..30).map(|index| {
        let turn = index as f32 * std::f32::consts::TAU / 30.0;
        (Light { power: 300.0, radius: 0.0, ..Light::new(LightKind::Point) }, Vec3::new(turn.cos() * 6.0, turn.sin() * 6.0, 1.0))
    }));
    let polished = |lamps: &[(Light, Vec3)]| {
        let mut scene = floor(lamps, 0.02);
        let metal = scene.objects.iter().find_map(|object| object.material).unwrap();
        let material = scene.material_mut(metal).unwrap();
        (material.metallic, material.roughness) = (1.0, 0.3);
        let mut tracer = Tracer::new(&scene, TraceOptions { samples: 16, bounces: 0, ..Default::default() }).unwrap();
        tracer.finish();
        tracer.linear().iter().map(|pixel| pixel[2]).collect::<Vec<f32>>()
    };
    let mean = |picture: &[f32]| picture.iter().sum::<f32>() / picture.len() as f32;
    let together = polished(&lamps);
    let alone: f32 = lamps.iter().map(|lamp| mean(&polished(std::slice::from_ref(lamp)))).sum();
    close(mean(&together), alone, "all of them");
    // The floor is the same everywhere in so small a frame: what differs is noise.
    let spread = (together.iter().map(|value| (value - alone).powi(2)).sum::<f32>() / together.len() as f32).sqrt();
    assert!(spread < 0.05 * alone, "{spread} around {alone}");
}

#[test]
fn a_wide_sun_lights_as_much_and_has_soft_shadows() {
    let point = under(&sun(0.0), 5.0);
    assert!(point > 0.0);
    for angle in [0.5, 11.0, 40.0] {
        close(under(&sun(angle), 5.0) / point, 1.0, "a wide sun against a point");
    }
    // Half of the sky over the floor is shut out two metres up. A sun 20 degrees wide goes down
    // behind the edge over 2 tan 10 degrees to each side of it, one that is a point at once.
    let edge = |angle: f32| {
        let mut scene = floor(&[(sun(angle), Vec3::Z * 5.0)], 2.0);
        let board = scene.add_object("Board", ObjectData::mesh(Primitive::Plane { size: 20.0 }.build().unwrap()));
        let object = scene.object_mut(board).unwrap();
        (object.location, object.unseen.by_camera) = (Vec3::new(-10.0, 0.0, 2.0), true);
        let picture = picture(&scene, 128);
        // The mean of each column, from 1 metre left of the edge to 1 metre right of it.
        (0..32).map(|x| (0..32).map(|y| picture[y * 32 + x]).sum::<f32>() / (32.0 * point)).collect::<Vec<f32>>()
    };
    let (sharp, soft) = (edge(0.0), edge(20.0));
    assert!(sharp[..15].iter().all(|share| *share < 0.01) && sharp[17..].iter().all(|share| *share > 0.99), "{sharp:?}");
    let reach = (2.0 * 10.0f32.to_radians().tan() / 2.0 * 32.0).ceil() as usize;
    assert!(soft[..16 - reach].iter().all(|share| *share < 0.01) && soft[16 + reach..].iter().all(|share| *share > 0.99), "{soft:?}");
    assert!((soft[15] + soft[16] - 1.0).abs() < 0.05, "half of it at the edge: {soft:?}");
    assert!(soft[12] > 0.05 && soft[19] < 0.95, "{soft:?}");
}

#[test]
fn a_wide_sun_shows_in_a_mirror_as_bright_as_it_lights() {
    let mut scene = floor(&[(sun(20.0), Vec3::Z * 5.0)], 0.5);
    let grey = scene.object_named("Floor").unwrap().material.unwrap();
    let material = scene.material_mut(grey).unwrap();
    (material.metallic, material.roughness) = (1.0, 0.0);
    let seen = |scene: &Scene| {
        let mut tracer = Tracer::new(scene, TraceOptions { samples: 32, bounces: 2, ..Default::default() }).unwrap();
        tracer.finish();
        tracer.linear().iter().map(|pixel| pixel[1]).sum::<f32>() / 1024.0
    };
    // Its light comes evenly from a disc of the sky; the metal gives half of it back.
    let brightness = 2.0 / (std::f32::consts::PI * 10.0f32.to_radians().sin().powi(2));
    close(seen(&scene), 0.5 * brightness, "the sun in the floor");
    // What looks up to it sees the world alone, as with other lights.
    let camera = scene.camera.unwrap();
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (Vec3::Z, Vec3::new(180.0, 0.0, 0.0));
    assert_eq!(seen(&scene), 0.0);
}
