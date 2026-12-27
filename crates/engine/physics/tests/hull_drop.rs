//! A tapered stand with a shallow bevel at the top, from issue #10.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::{Quat, Vec3};
use kition_scene_physics::rigid::{Body, Motion, World};
use kition_scene_physics::shape::{Poly, Shape, hull};

#[test]
fn a_box_rests_on_a_tapered_hull() {
    for sides in [48, 64, 96] {
        let mut points = Vec::new();
        // The sample stores the coordinates rounded to seven decimal places.
        let coord = |x: f64| ((x * 1e7).round() / 1e7) as f32;
        for (radius, z) in [(0.780, 0.236), (0.659, 3.030), (0.620, 3.035)] {
            for i in 0..sides {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(sides);
                points.push(Vec3::new(coord(-radius * angle.cos()), coord(-radius * angle.sin()), z));
            }
        }
        let stand = hull(&points).unwrap();
        for face in &stand.faces {
            for &point in &points {
                let distance = face.normal.dot(point) - face.offset;
                assert!(distance <= 0.001, "{sides} sides: point outside hull plane by {distance} m");
            }
        }

        let mut world = World::new(Vec3::new(0.0, 0.0, -9.81), 10);
        let block = Poly::cuboid(Vec3::ZERO, Vec3::splat(0.25)).unwrap();
        world.bodies.push(Body::new(Shape::Poly(stand), Motion::Static, Vec3::ZERO, Quat::IDENTITY, 0.0));
        world.bodies.push(Body::new(Shape::Poly(block), Motion::Dynamic, Vec3::Z * 5.0, Quat::IDENTITY, 1.0));
        for body in &mut world.bodies {
            body.margin = 0.001;
        }
        // Frame 1 to frame 60 at the sample's 30 fps and eight substeps per frame.
        for _ in 0..(59 * 8) {
            world.step((1.0 / 30.0) / 8.0);
        }
        let z = world.bodies[1].position.z;
        assert!((z - 3.285).abs() < 0.002, "{sides} sides: the box settled at {z} m");
    }
}
