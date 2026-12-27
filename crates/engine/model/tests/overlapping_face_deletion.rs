//! Deleting an overlapping surface must not transfer its attributes to the one left behind.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Mesh, ShapeKey, VertexGroup, ops};

fn overlapping() -> Mesh {
    let offsets = vec![Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE];
    Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
        faces: vec![vec![0, 1, 2], vec![3, 4, 5]],
        uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::ONE, Vec2::Y, Vec2::X]],
        loose_edges: vec![[5, 6]],
        seams: vec![[0, 1], [4, 5]],
        pinned: vec![0, 5],
        groups: vec![VertexGroup { name: "Arm".into(), weights: vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0] }],
        shape_keys: vec![ShapeKey { name: "Lift".into(), offsets, value: 0.5 }],
        mask: vec![1.0, 1.0, 1.0, 0.75, 0.5, 0.25, 0.0],
        face_sets: vec![1, 2],
        hidden: vec![false, true],
        ..Mesh::default()
    }
}

fn check_survivors(before: &Mesh, mesh: &Mesh, first: u32) {
    mesh.validate().unwrap();
    assert_eq!(mesh.faces, [vec![first, first + 1, first + 2]]);
    assert_eq!(mesh.loose_edges, [[first + 2, first + 3]]);
    assert_eq!(mesh.seams, [[first + 1, first + 2]]);
    assert_eq!(mesh.pinned, [first + 2]);
    assert_eq!(mesh.uvs, [before.uvs[1].clone()]);
    assert_eq!(mesh.face_sets, [2]);
    assert_eq!(mesh.hidden, [true]);
    let skip = 3 - first as usize;
    assert_eq!(mesh.groups[0].weights, before.groups[0].weights[skip..]);
    assert_eq!(mesh.shape_keys[0].offsets, before.shape_keys[0].offsets[skip..]);
    assert_eq!(mesh.mask, before.mask[skip..]);
}

#[test]
fn deleting_overlap_by_face_keeps_its_own_uvs() {
    let before = overlapping();
    let mut mesh = before.clone();
    ops::delete_faces(&mut mesh, &[0]).unwrap();
    assert_eq!(mesh.uvs[0], before.uvs[1], "the deleted triangle supplied the UVs");
    check_survivors(&before, &mesh, 0);
}

#[test]
fn deleting_overlap_by_vertex_keeps_its_own_weights() {
    let before = overlapping();
    let mut mesh = before.clone();
    ops::delete_vertices(&mut mesh, &[0]).unwrap();
    assert_eq!(mesh.groups[0].weights[2], 0.25, "the deleted corner supplied the weight");
    // Vertices 1 and 2 are still present as loose points.
    check_survivors(&before, &mesh, 2);
}

#[test]
fn deleting_a_face_keeps_a_point_that_stood_alone() {
    let mut mesh = overlapping();
    mesh.positions.push(Vec3::splat(5.0));
    mesh.groups[0].weights.push(0.875);
    mesh.shape_keys[0].offsets.push(Vec3::Y);
    mesh.mask.push(0.125);
    ops::delete_faces(&mut mesh, &[0]).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.positions.last(), Some(&Vec3::splat(5.0)), "the point was no part of the face");
    assert_eq!(mesh.positions.len(), 5);
    assert_eq!((mesh.groups[0].weights[4], mesh.mask[4]), (0.875, 0.125));
}

/// The first of three triangles was taken away without its face set and its hidden flag.
fn stale() -> Mesh {
    Mesh {
        positions: (0..6u8).map(|at| Vec3::new(f32::from(at), f32::from(at % 2), 0.0)).collect(),
        faces: vec![vec![0, 1, 2], vec![3, 4, 5]],
        face_sets: vec![1, 2, 3],
        hidden: vec![true, false, false],
        ..Mesh::default()
    }
}

#[test]
fn lists_of_another_length_are_not_shifted_onto_other_faces() {
    let mut mesh = stale();
    ops::delete_faces(&mut mesh, &[1]).unwrap();
    mesh.validate().unwrap();
    assert!(!mesh.hidden.contains(&true), "the face left was never hidden: {:?}", mesh.hidden);
    assert!(mesh.face_sets.is_empty(), "{:?}", mesh.face_sets);

    let mut mesh = stale();
    ops::subdivide(&mut mesh, &[0]).unwrap();
    mesh.validate().unwrap();
    assert!(!mesh.hidden.contains(&true), "no face was hidden: {:?}", mesh.hidden);
    assert!(mesh.face_sets.is_empty(), "{:?}", mesh.face_sets);
}
