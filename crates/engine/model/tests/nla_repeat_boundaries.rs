//! Scaled NLA strips distinguish an internal restart from the final held pose.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::animation::{Action, ActionChannel, Property};
use kition_scene_model::{Interpolation, Keyframe, ObjectData, Scene};

fn motion(scale: f32, repeat: f32, reversed: bool) -> Scene {
    let mut scene = Scene::empty();
    let object = scene.add_object("Animated", ObjectData::Empty { size: 1.0 });
    scene.animation.actions.push(Action {
        name: "Move".into(),
        channels: vec![ActionChannel {
            property: Property::Location,
            index: 0,
            path: String::new(),
            keys: vec![
                Keyframe { frame: 1.0, value: 2.0, interpolation: Interpolation::Linear },
                Keyframe { frame: 31.0, value: 32.0, interpolation: Interpolation::Linear },
            ],
            modifiers: Vec::new(),
        }],
    });
    scene.nla_add_strip(object, None, "Move", 1.0).unwrap();
    let strip = &mut scene.object_mut(object).unwrap().nla.tracks[0].strips[0];
    strip.scale = scale;
    strip.repeat = repeat;
    strip.reversed = reversed;
    scene.validate_animation().unwrap();
    scene
}

fn position(scene: &Scene, frame: f32) -> f32 {
    scene.at_frame(frame).object_named("Animated").unwrap().location.x
}

#[test]
fn scaled_strip_holds_the_final_pose() {
    for (reversed, last) in [(false, 32.0), (true, 2.0)] {
        let scene = motion(1.3, 1.0, reversed);
        assert_eq!(position(&scene, 40.0), last, "the final frame wrapped to the start");
        assert_eq!(position(&scene, 80.0), last);
    }
}

#[test]
fn scaled_strip_restarts_at_an_internal_boundary() {
    for (reversed, first) in [(false, 2.0), (true, 32.0)] {
        let scene = motion(0.3, 2.0, reversed);
        assert_eq!(position(&scene, 10.0), first, "an internal repeat showed the previous pose");
        assert!((position(&scene, 10.0_f32.next_down()) - first).abs() > 29.0);
        assert!((position(&scene, 10.0_f32.next_up()) - first).abs() < 0.001);
    }
}

#[test]
fn scaled_strip_holds_a_partial_repeat_inside_the_action() {
    let scene = motion(1.3, 1.5, false);
    assert!((position(&scene, 80.0) - 17.0).abs() < 0.001);
}

fn tweak_scaled_strip(reversed: bool) -> (Scene, kition_scene_model::Id) {
    let mut scene = motion(0.3, 2.0, reversed);
    let id = scene.object_named("Animated").unwrap().id;
    scene.animation.actions[0].channels[0].keys[1].frame = 1711.0;
    scene.object_mut(id).unwrap().nla.tracks[0].strips[0].action_end = 1711.0;
    scene.nla_tweak(id, 0, 0, false).unwrap();
    scene.validate_animation().unwrap();
    // At scale 0.3, 1710 action frames span exactly 513 scene frames.
    assert_eq!(scene.key_frames(&[id]), vec![1.0, 514.0]);
    (scene, id)
}

#[test]
fn scaled_tweak_deletes_the_key_shown_at_the_first_repeat_boundary() {
    let (mut scene, id) = tweak_scaled_strip(false);
    assert_eq!(scene.delete_key(id, Property::Location, 514.0), 1, "the displayed endpoint key was missed");
    assert_eq!(scene.key_frames(&[id]), vec![1.0]);
    assert!(scene.key_time(id, 514.0_f32.next_down()) < 1711.0);
    assert!(scene.key_time(id, 515.0) > 1711.0);
}

#[test]
fn scaled_tweak_replaces_the_endpoint_key_on_a_reversed_strip() {
    let (mut scene, id) = tweak_scaled_strip(true);
    scene.object_mut(id).unwrap().location.x = 9.0;
    scene.insert_key(id, Property::Location, 514.0).unwrap();
    scene.nla_tweak_exit(id).unwrap();
    let keys = &scene.animation.actions[0].channels[0].keys;
    assert_eq!(keys.len(), 2, "tweaking the reversed endpoint added a duplicate key");
    assert_eq!((keys[0].frame, keys[0].value), (1.0, 9.0));
    assert_eq!((keys[1].frame, keys[1].value), (1711.0, 32.0));
}

/// [`motion`] with its strip from `start` instead of 1.
fn motion_from(start: f32, scale: f32, repeat: f32, reversed: bool) -> Scene {
    let mut scene = motion(scale, repeat, reversed);
    let object = scene.object_named("Animated").unwrap().id;
    scene.object_mut(object).unwrap().nla.tracks[0].strips[0].start = start;
    scene.validate_animation().unwrap();
    scene
}

#[test]
fn a_partial_repeat_ends_on_its_own_pose_late_in_the_timeline() {
    // The strip is three thousandths of a frame short of a whole repeat, less than the frames
    // there are at 100,000: it ends at the frame the next repeat would start.
    for (reversed, last) in [(false, 31.997), (true, 2.003)] {
        let scene = motion_from(100_000.0, 1.0, 0.9999, reversed);
        for frame in [100_030.0, 100_031.0, 200_000.0] {
            assert!((position(&scene, frame) - last).abs() < 1e-3, "frame {frame} held {}", position(&scene, frame));
        }
    }
}

#[test]
fn the_frame_after_a_restart_is_in_the_next_repeat() {
    // Dividing by the scale put the frame right after the restart at 1 back before it.
    for (reversed, first, last) in [(false, 2.0, 32.0), (true, 32.0, 2.0)] {
        let scene = motion_from(-8.0, 0.3, 2.0, reversed);
        for frame in [1.0, 1.0_f32.next_up()] {
            assert!((position(&scene, frame) - first).abs() < 1e-3, "frame {frame} showed the end: {}", position(&scene, frame));
        }
        assert!((position(&scene, 1.0_f32.next_down()) - last).abs() < 1e-3);
    }
}
