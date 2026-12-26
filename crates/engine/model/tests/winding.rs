//! Winding changes do not move texture coordinates or sculpt data between coincident shells.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec2;
use kition_scene_model::{Mesh, Primitive, ops};

fn shells() -> Mesh {
    let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
    let mut other = mesh.clone();
    for uv in other.uvs.iter_mut().flatten() {
        *uv += Vec2::X;
    }
    other.seams = vec![[0, 1]];
    other.pinned = vec![1];
    other.face_sets = vec![2; other.faces.len()];
    other.hidden = vec![true; other.faces.len()];
    mesh.append(&other);
    mesh.validate().unwrap();
    mesh
}

#[test]
fn winding_flip_reverses_only_the_selected_corners() {
    let mut mesh = shells();
    let original = mesh.clone();
    let mut expected = original.clone();
    expected.faces[7].reverse();
    expected.uvs[7].reverse();
    ops::flip(&mut mesh, &[7]).unwrap();
    assert_eq!(mesh.uvs[7], expected.uvs[7], "Flip took UVs from the other shell");
    assert_eq!(mesh, expected);
    ops::flip(&mut mesh, &[7]).unwrap();
    assert_eq!(mesh, original);
}

#[test]
fn winding_recalculation_keeps_each_shell_independent() {
    let original = shells();
    // Repair a single inconsistent neighbour, then a whole inward-facing shell.
    for reversed in [7..8, 6..12] {
        let mut mesh = original.clone();
        for face in reversed {
            mesh.faces[face].reverse();
            mesh.uvs[face].reverse();
        }
        ops::recalculate_outside(&mut mesh);
        assert_eq!(mesh.faces, original.faces);
        assert_eq!(mesh.face_sets, original.face_sets, "Recalculate took face sets from the other shell");
        assert_eq!(mesh, original);
    }
}
