//! Insetting a face must not pick up the paint or deformation of an overlapping panel.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Mesh, ShapeKey, VertexGroup, ops};

fn panels() -> Mesh {
    let mut mesh = Mesh {
        positions: [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y].repeat(2),
        faces: vec![vec![0, 1, 2, 3], vec![7, 6, 5, 4]],
        face_sets: vec![2, 7],
        hidden: vec![false, true],
        seams: vec![[0, 1], [4, 5]],
        pinned: vec![0, 6],
        ..Mesh::default()
    };
    for (i, face) in mesh.faces.iter().enumerate() {
        mesh.uvs.push(face.iter().map(|&v| mesh.positions[v as usize].truncate() + Vec2::X * (i * 2) as f32).collect());
    }
    mesh
}

#[test]
fn inset_attributes_follow_the_selected_panel_into_every_ring() {
    for faces in [&[0][..], &[1], &[1, 0, 1]] {
        let mut mesh = panels();
        let original = mesh.clone();
        let made = ops::inset(&mut mesh, faces, 0.125).unwrap();
        mesh.validate().unwrap();
        let selected = faces.iter().copied().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(made.len(), 4 * selected.len());
        for untouched in (0..2).filter(|i| !selected.contains(&(*i as u32))) {
            assert_eq!(mesh.uvs[untouched], original.uvs[untouched], "the other panel changed");
        }
        for (i, face) in mesh.faces.iter().enumerate() {
            let source = if i < 2 { i } else { usize::from(face[0] >= 4) };
            assert_eq!(mesh.face_sets[i], original.face_sets[source]);
            assert_eq!(mesh.hidden[i], original.hidden[source]);
            for (corner, &v) in face.iter().enumerate() {
                let expected = mesh.positions[v as usize].truncate() + Vec2::X * (source * 2) as f32;
                assert!(mesh.corner_uv(i, corner).distance(expected) < 1e-6, "UV at face {i}, corner {corner}");
            }
        }
    }
}

#[test]
fn inset_attributes_keep_paint_and_shape_keys_on_their_original_vertices() {
    let mut mesh = panels();
    let weights = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0];
    let offsets = weights.iter().map(|&w| Vec3::Z * w).collect();
    mesh.groups.push(VertexGroup { name: "Bend".into(), weights: weights.clone() });
    mesh.shape_keys.push(ShapeKey { name: "Raise".into(), offsets, value: 0.5 });
    mesh.mask = weights.clone();
    let old = mesh.clone();
    ops::inset(&mut mesh, &[1], 0.125).unwrap();
    mesh.validate().unwrap();
    assert_eq!(&mesh.groups[0].weights[..8], &weights, "inset changed existing weights");
    assert_eq!(&mesh.shape_keys[0].offsets[..8], &old.shape_keys[0].offsets);
    assert_eq!(&mesh.mask[..8], &weights);
    for (&v, &source) in mesh.faces[1].iter().zip(&old.faces[1]) {
        let weight = weights[source as usize];
        assert_eq!(mesh.groups[0].weights[v as usize], weight);
        assert_eq!(mesh.mask[v as usize], weight);
        assert_eq!(mesh.shape_keys[0].offsets[v as usize], Vec3::Z * weight);
    }
}

#[test]
fn inset_attributes_keep_seams_and_pins_without_a_uv_layer() {
    let mut mesh = panels();
    mesh.uvs.clear();
    mesh.face_sets.clear();
    mesh.hidden.clear();
    let old = mesh.clone();
    ops::inset(&mut mesh, &[1], 0.0).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.pinned, old.pinned, "inset moved a pin");
    assert_eq!(mesh.seams, old.seams);
    assert!(mesh.uvs.is_empty() && mesh.face_sets.is_empty() && mesh.hidden.is_empty());
}

#[test]
fn inset_attributes_survive_rejection_and_zero_width() {
    let mut mesh = panels();
    let old = mesh.clone();
    assert!(ops::inset(&mut mesh, &[0, 2], 0.25).is_err());
    assert_eq!(mesh, old);
    assert!(ops::inset(&mut mesh, &[1], f32::NAN).is_err());
    assert_eq!(mesh, old);
    ops::inset(&mut mesh, &[1], 0.0).unwrap();
    assert_eq!(&mesh.uvs[..2], &old.uvs);
    assert_eq!(mesh.uvs[2], [old.uvs[1][0], old.uvs[1][1], old.uvs[1][1], old.uvs[1][0]]);
    mesh.validate().unwrap();
}

#[test]
fn inset_attributes_check_the_original_corners_before_making_new_vertices() {
    let mut mesh = panels();
    // The first inset would create vertex 8. The second face cannot already use it.
    mesh.faces[1][0] = mesh.vertex_count();
    let old = mesh.clone();
    assert!(ops::inset(&mut mesh, &[0, 1], 0.125).is_err(), "inset accepted a corner it had just created");
    assert_eq!(mesh, old);

    let mut missing = Mesh { faces: vec![vec![0, 1, 2]], ..Mesh::default() };
    let old = missing.clone();
    assert!(ops::inset(&mut missing, &[0], 0.125).is_err());
    assert_eq!(missing, old);
}
