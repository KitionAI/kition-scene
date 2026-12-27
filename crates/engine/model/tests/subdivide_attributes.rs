//! Subdivide carries attributes by corner, edge and face, including across a UV seam.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Mesh, ShapeKey, VertexGroup, ops};

#[test]
fn subdivision_keeps_a_coincident_face_independent() {
    let square = [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y];
    let uv = vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
    let other: Vec<_> = uv.iter().map(|point| *point + Vec2::X).collect();
    let mut mesh = Mesh {
        positions: square.repeat(2),
        faces: vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]],
        uvs: vec![uv, other.clone()],
        seams: vec![[1, 2], [4, 5]],
        pinned: vec![4],
        groups: vec![VertexGroup { name: "Other".into(), weights: vec![0., 0., 0., 0., 1., 1., 1., 1.] }],
        mask: vec![0., 0., 1., 0., 1., 1., 1., 1.],
        face_sets: vec![2, 7],
        hidden: vec![false, true],
        ..Mesh::default()
    };
    mesh.validate().unwrap();
    assert_eq!(ops::subdivide(&mut mesh, &[0]).unwrap(), [0, 1, 2, 3]);
    assert_eq!(mesh.uvs[4], other, "Subdivide changed the untouched UVs");
    assert_eq!(mesh.face_sets, [2, 2, 2, 2, 7]);
    assert_eq!(mesh.hidden, [false, false, false, false, true]);
    assert_eq!(mesh.seams, [[1, 9], [2, 9], [4, 5]]);
    assert_eq!(mesh.pinned, [4]);
    assert_eq!(mesh.groups[0].weights, [0., 0., 0., 0., 1., 1., 1., 1., 0., 0., 0., 0., 0.]);
    assert_eq!(mesh.mask[12], 0.25);
    assert_eq!(mesh.uvs[0], [Vec2::ZERO, Vec2::X * 0.5, Vec2::ONE * 0.5, Vec2::Y * 0.5]);
    mesh.validate().unwrap();
}

#[test]
fn subdivision_interpolates_weights_and_each_side_of_a_seam() {
    let mut mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y],
        faces: vec![vec![0, 1, 2], vec![2, 1, 3]],
        uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::ONE, Vec2::X * 2., Vec2::new(2., 1.)]],
        seams: vec![[1, 2]],
        groups: vec![VertexGroup { name: "Right".into(), weights: vec![0., 1., 0., 1.] }],
        shape_keys: vec![ShapeKey { name: "Up".into(), offsets: vec![Vec3::ZERO, Vec3::Z, Vec3::ZERO, Vec3::Z], value: 0.5 }],
        ..Mesh::default()
    };
    mesh.validate().unwrap();
    ops::subdivide(&mut mesh, &[0]).unwrap();
    assert_eq!(mesh.groups[0].weights[4], 0.5, "edge midpoint lost the blended weight");
    assert_eq!(mesh.shape_keys[0].offsets[5], Vec3::Z * 0.5);
    assert_eq!(mesh.seams, [[1, 5], [2, 5]]);
    assert_eq!(mesh.faces[4], [2, 5, 1, 3]);
    assert_eq!(mesh.uvs[4][1], Vec2::new(1.5, 0.5));
    assert_eq!(mesh.uvs[3], [Vec2::X * 0.5, Vec2::ONE * 0.5, Vec2::Y * 0.5]);
    mesh.validate().unwrap();
}

#[test]
fn subdivision_drops_a_seam_that_is_no_edge_and_keeps_large_offsets() {
    let mut mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
        faces: vec![vec![0, 1, 2, 3]],
        // The second joins opposite corners, where the mesh has no edge.
        seams: vec![[0, 1], [0, 2]],
        shape_keys: vec![ShapeKey { name: "Far".into(), offsets: vec![Vec3::X * 2e38; 4], value: 1.0 }],
        ..Mesh::default()
    };
    ops::subdivide(&mut mesh, &[0]).unwrap();
    assert_eq!(mesh.seams, [[0, 4], [1, 4]]);
    for offset in &mesh.shape_keys[0].offsets {
        assert!((offset.x / 2e38 - 1.0).abs() < 1e-5, "the mean of equal offsets is that offset: {offset}");
    }
    mesh.validate().unwrap();
}
