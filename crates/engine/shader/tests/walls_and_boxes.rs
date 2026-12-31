//! The Brick Texture's wall and a picture thrown on from the sides of a box, against the values the
//! same standard textures gave elsewhere (`fixtures/wall-reference.json`: at points of five walls
//! how much is mortar and each brick's own number; `fixtures/box-reference.json`: for a surface's
//! parts along the three axes, how much of each side it shows); and where the pictures lie.
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use glam::{Vec2, Vec3};
use kition_scene_shader::textures::{Wall, on_box, on_globe};
use serde_json::Value;

fn number(value: &Value) -> f32 {
    value.as_f64().expect("a number") as f32
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().expect("a list")
}

#[test]
fn walls_are_laid_where_the_reference_values_put_them() {
    let reference: Value = serde_json::from_str(include_str!("fixtures/wall-reference.json")).expect("the reference is JSON");
    let walls = list(&reference["walls"]);
    assert_eq!(walls.len(), 5);
    let mut tints = 0;
    for (index, wall) in walls.iter().enumerate() {
        let every = |key: &str| (wall[key][0].as_i64().expect("a number of rows") as i32, number(&wall[key][1]));
        let laid = Wall {
            width: number(&wall["width"]),
            height: number(&wall["height"]),
            mortar: number(&wall["mortar"]),
            smooth: number(&wall["smooth"]),
            offset: every("offset"),
            squash: every("squash"),
        };
        for point in list(&wall["points"]) {
            let (tint, mortar) = laid.at(Vec3::new(number(&point[0]), number(&point[1]), 0.0));
            assert!((mortar - number(&point[2])).abs() < 0.002, "wall {index} at {point}: {mortar} of it is mortar");
            if let Some(expected) = point[3].as_f64() {
                assert!((tint - expected as f32).abs() < 0.0005, "wall {index} at {point}: the brick's number is {tint}");
                tints += 1;
            }
        }
    }
    assert!(tints > 40, "{tints} bricks with a number to compare");
}

#[test]
fn a_box_shows_as_much_of_each_side_as_the_reference_values_say() {
    let reference: Value = serde_json::from_str(include_str!("fixtures/box-reference.json")).expect("the reference is JSON");
    for case in list(&reference["box"]) {
        let blend = number(&case["blend"]);
        for side in list(&case["sides"]) {
            let three = |value: &Value| Vec3::new(number(&value[0]), number(&value[1]), number(&value[2]));
            let (parts, expected) = (three(&side[0]), three(&side[1]));
            // The way a surface faces along an axis does not change how much of that side it shows.
            for signs in [Vec3::ONE, Vec3::new(-1.0, 1.0, -1.0)] {
                let [x, y, z] = on_box(Vec3::ZERO, parts * signs, blend).map(|(_, share)| share);
                let found = Vec3::new(x, y, z);
                assert!((found - expected).abs().max_element() < 0.002, "blend {blend}, {parts}: {found}, not {expected}");
            }
        }
    }
}

#[test]
fn a_picture_reads_the_right_way_round_on_every_side_of_a_box() {
    let point = Vec3::new(0.2, 0.3, 0.6);
    for (normal, side, place) in [
        (Vec3::X, 0, Vec2::new(0.3, 0.6)),
        (Vec3::NEG_X, 0, Vec2::new(0.7, 0.6)),
        (Vec3::Y, 1, Vec2::new(0.8, 0.6)),
        (Vec3::NEG_Y, 1, Vec2::new(0.2, 0.6)),
        (Vec3::Z, 2, Vec2::new(0.7, 0.2)),
        (Vec3::NEG_Z, 2, Vec2::new(0.3, 0.2)),
    ] {
        for blend in [0.0, 0.4] {
            let sides = on_box(point, normal, blend);
            let shown: Vec<usize> = (0..3).filter(|at| sides.get(*at).is_some_and(|(_, share)| *share > 0.0)).collect();
            assert_eq!(shown, [side], "a surface facing {normal} shows one side");
            let (at, share) = sides[side];
            assert!((at - place).abs().max_element() < 1e-6 && (share - 1.0).abs() < 1e-6, "{normal}: {at} {share}");
        }
    }
}

#[test]
fn a_picture_of_everything_around_is_looked_up_by_direction() {
    for (direction, place) in [
        (Vec3::X, Vec2::new(0.5, 0.5)),
        (Vec3::Y, Vec2::new(0.25, 0.5)),
        (Vec3::NEG_Y, Vec2::new(0.75, 0.5)),
        (Vec3::new(3.0, 0.0, 3.0), Vec2::new(0.5, 0.75)),
        (Vec3::new(1.0, -1.0, 0.0), Vec2::new(0.625, 0.5)),
    ] {
        let found = on_globe(direction, 512);
        assert!((found - place).abs().max_element() < 1e-5, "{direction}: {found}");
    }
    // Behind, the two sides of the picture meet; at its top it does not run over.
    let (left, right) = (on_globe(Vec3::new(-1.0, 1e-4, 0.0), 512).x, on_globe(Vec3::new(-1.0, -1e-4, 0.0), 512).x);
    assert!(left < 1e-3 && right > 0.999, "{left} {right}");
    assert!((on_globe(Vec3::Z, 512).y - (1.0 - 0.5 / 512.0)).abs() < 1e-6);
}
