//! Modifiers at the ends of the number range: a bound holds exactly whatever the value it bounds,
//! and a curve that runs out of numbers writes none.
#![allow(clippy::unwrap_used)]

use kition_scene_model::drivers::Driver;
use kition_scene_model::fmodifier::{FModifier, FModifierKind, PolynomialMode};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Channel, Id, Interpolation, Keyframe, ObjectData, Property, Scene};

fn generator(coefficients: &[f32]) -> FModifier {
    FModifier::new(FModifierKind::Generator { mode: PolynomialMode::Expanded, coefficients: coefficients.to_vec(), additive: false })
}

fn channel(target: Id, index: u8, modifiers: Vec<FModifier>) -> Channel {
    let keys = vec![Keyframe { frame: 1.0, value: 2.0, interpolation: Interpolation::Linear }];
    Channel { target, property: Property::Location, index, path: String::new(), keys, driver: None, modifiers }
}

#[test]
fn a_limit_is_exact_however_far_the_value_is_past_it() {
    let limits = |min_y, max_y| FModifier::new(FModifierKind::Limits { min_x: None, max_x: None, min_y, max_y });
    for frame in [10.0, 1_000_000.0, 100_000_000.0] {
        let above = channel(1, 0, vec![generator(&[0.0, 1.0]), limits(None, Some(0.1))]);
        assert_eq!(above.evaluate(frame), Some(0.1), "at {frame}");
        let below = channel(1, 0, vec![generator(&[0.0, -1.0]), limits(Some(-0.1), None)]);
        assert_eq!(below.evaluate(frame), Some(-0.1), "at {frame}");
    }
}

#[test]
fn a_curve_without_a_finite_value_leaves_the_property_alone() {
    let mut scene = Scene::empty();
    let id = scene.add_object("Steep", ObjectData::Empty { size: 1.0 });
    // The frame to the 20th power is past the largest number from frame 85 on.
    let steep: Vec<f32> = (0..21).map(|power| if power == 20 { 1.0 } else { 0.0 }).collect();
    scene.animation.channels.push(channel(id, 0, vec![generator(&steep)]));
    let mut driven = channel(id, 1, vec![generator(&steep)]);
    driven.keys.clear();
    driven.driver = Some(Driver { expression: "frame".into(), ..Driver::default() });
    scene.animation.channels.push(driven);
    scene.animation.channels.push(channel(id, 2, Vec::new()));

    scene.go_to_frame(1.0);
    assert_eq!(scene.object(id).unwrap().location, Vec3::new(1.0, 1.0, 2.0));
    scene.go_to_frame(100.0);
    assert_eq!(scene.object(id).unwrap().location, Vec3::new(1.0, 1.0, 2.0), "a value that is no number was written");
    scene.validate().unwrap();
}
