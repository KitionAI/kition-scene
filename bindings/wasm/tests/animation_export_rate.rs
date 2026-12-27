//! Exchange import converts seconds to frames at the receiving timeline's rate.
#![allow(clippy::unwrap_used)]

use kition_scene_exchange::Imported;
use kition_scene_model::{Property, Scene};

fn motion(fps: f32) -> Scene {
    let mut scene = Scene::starter();
    scene.animation.timeline.fps = fps;
    scene.animation.timeline.start = -2;
    scene.animation.timeline.end = 2;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.insert_key(cube, Property::Location, -2.0).unwrap();
    scene.object_mut(cube).unwrap().location.x = 4.0;
    scene.insert_key(cube, Property::Location, 2.0).unwrap();
    scene.validate().unwrap();
    scene
}

fn check(source: &Scene, imported: Imported, format: &str) {
    let mut back = Scene::empty();
    back.animation.timeline.fps = source.animation.timeline.fps;
    kition_scene_exchange::place(&mut back, imported).unwrap();
    back.validate().unwrap();
    let cube = back.object_named("Cube").unwrap().id;
    let frames = back.key_frames(&[cube]);
    assert_eq!((frames.first(), frames.last()), (Some(&-2.0), Some(&2.0)), "{format} changed the animation span");
    for frame in -2..=2 {
        let before = source.at_frame(frame as f32);
        let after = back.at_frame(frame as f32);
        let expected = before.object_named("Cube").unwrap().location;
        let got = after.object_named("Cube").unwrap().location;
        assert!(expected.abs_diff_eq(got, 1e-4), "{format} at frame {frame}: {got:?} instead of {expected:?}");
    }
}

#[test]
fn slow_timeline_usda() {
    for fps in [0.5, 24.0] {
        let scene = motion(fps);
        let bytes = kition_scene_usd::write(&scene, None).unwrap();
        check(&scene, kition_scene_usd::read(&bytes).unwrap(), "USDA");
    }
}

#[test]
fn slow_timeline_usdc() {
    for fps in [0.5, 24.0] {
        let scene = motion(fps);
        let bytes = kition_scene_usd::write_binary(&scene, None).unwrap();
        check(&scene, kition_scene_usd::read(&bytes).unwrap(), "USDC");
    }
}

#[test]
fn slow_timeline_fbx() {
    for fps in [0.5, 24.0] {
        let scene = motion(fps);
        let bytes = kition_scene_fbx::write(&scene, None).unwrap();
        check(&scene, kition_scene_fbx::read(&bytes).unwrap(), "FBX");
    }
}
