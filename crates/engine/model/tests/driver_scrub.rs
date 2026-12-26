//! A small movement may still drive a large one on another channel.
#![allow(clippy::unwrap_used)]

use kition_scene_model::drivers::{Driver, Source, Variable};
use kition_scene_model::{Channel, ObjectData, Property, Scene};

#[test]
fn driver_scrub_preserves_small_changes_in_both_directions() {
    let mut scene = Scene::empty();
    let id = scene.add_object("Control", ObjectData::Empty { size: 0.1 });
    let channel = |index, expression: &str, variables| Channel {
        target: id,
        property: Property::Location,
        index,
        path: String::new(),
        keys: vec![],
        driver: Some(Driver { expression: expression.into(), variables, ..Driver::default() }),
        modifiers: vec![],
    };
    // The consumer runs first. The source moves by 5e-8 per frame.
    let input = Variable {
        name: "shift".into(),
        source: Source::SingleProperty { target: Some(id), property: Property::Location, index: 0, path: String::new() },
    };
    scene.animation.channels.push(channel(1, "shift * 1000000", vec![input]));
    scene.animation.channels.push(channel(0, "frame / 20000000", vec![]));
    for frame in [1.0, 2.0, 3.0, 2.0, 1.0] {
        scene.go_to_frame(frame);
        let p = scene.object(id).unwrap().location;
        assert_eq!(p.x, frame / 20000000.0);
        assert!((p.y - frame * 0.05).abs() < 1e-6);
    }
}

#[test]
fn keyed_driver_limits_follow_the_curve() {
    use kition_scene_model::fmodifier::{FModifier, FModifierKind};
    use kition_scene_model::{Interpolation, Keyframe};

    let mut scene = Scene::starter();
    let id = scene.object_named("Cube").unwrap().id;
    let linear = |frame, value| Keyframe { frame, value, interpolation: Interpolation::Linear };
    scene.animation.channels.push(Channel {
        target: id,
        property: Property::Location,
        index: 0,
        path: String::new(),
        keys: vec![linear(0.0, 0.0), linear(8.0, 16.0)],
        driver: Some(Driver { expression: "frame".into(), ..Driver::default() }),
        modifiers: vec![FModifier::new(FModifierKind::Limits { min_x: None, max_x: None, min_y: None, max_y: Some(3.0) })],
    });
    // The keys double the input before the value limit applies.
    for (frame, expected) in [(1.0, 2.0), (2.0, 3.0)] {
        scene.go_to_frame(frame);
        assert_eq!(scene.object(id).unwrap().location.x, expected);
    }
}
