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
