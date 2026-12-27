//! X mirror on a seam with two vertices at the same position.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::Mesh;
use kition_scene_model::glam::Vec3;
use kition_scene_model::weight_paint::{Brush, Mirror, dab_mirrored, group_mut, mirror_map};

fn paint_seam(topology: bool) {
    let mut mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::Y, -Vec3::X, Vec3::ZERO, Vec3::X, Vec3::Y],
        faces: vec![vec![0, 1, 2], vec![3, 4, 5]],
        ..Mesh::default()
    };
    let partners = mirror_map(&mesh, topology);
    assert_eq!((partners[2], partners[4]), (Some(4), Some(2)));
    let mut mirror = Mirror { partners, names: false };
    group_mut(&mut mesh, "Spine").unwrap().weights[0] = 0.25;
    dab_mirrored(&mut mesh, "Spine", &[(3, 1.0)], &Brush::default(), &mirror).unwrap();
    let spine = &group_mut(&mut mesh, "Spine").unwrap().weights;
    assert_eq!((spine[0], spine[3]), (0.25, 1.0), "the dab crossed the split seam with topology={topology}");

    mirror.names = true;
    dab_mirrored(&mut mesh, "Arm.L", &[(3, 1.0), (4, 0.5)], &Brush::default(), &mirror).unwrap();
    let right = &group_mut(&mut mesh, "Arm.R").unwrap().weights;
    assert_eq!((right[0], right[3], right[2]), (0.0, 1.0, 0.5));
}

#[test]
fn centre_weights_by_position() {
    paint_seam(false);
}

#[test]
fn centre_weights_by_topology() {
    paint_seam(true);
}
