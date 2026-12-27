//! Coincident panels can carry different UV islands, sculpt sets and visibility.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Mesh, ShapeKey, VertexGroup, ops, ops_topology};

fn panels() -> Mesh {
    Mesh {
        positions: [Vec3::ZERO, Vec3::X, Vec3::Y].repeat(2),
        faces: vec![vec![0, 1, 2], vec![5, 4, 3]],
        uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::ONE, 2.0 * Vec2::X, Vec2::X]],
        face_sets: vec![2, 7],
        hidden: vec![false, true],
        seams: vec![[3, 4]],
        pinned: vec![5],
        ..Mesh::default()
    }
}

#[test]
fn extrusion_region_keeps_both_uv_islands_and_sculpt_sets() {
    let mut mesh = panels();
    let original = mesh.clone();
    let sides = ops::extrude_region(&mut mesh, &[1], 0.5, Vec3::X).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.uvs[1], original.uvs[1], "the moved cap changed its UV island");
    assert_eq!(mesh.uvs[0], original.uvs[0]);
    assert_eq!(mesh.face_sets, [2, 7, 7, 7, 7]);
    assert_eq!(mesh.hidden, [false, true, true, true, true]);
    assert_eq!(sides, [2, 3, 4]);
    assert_eq!(&mesh.uvs[2][..2], &original.uvs[1][..2]);
    assert_eq!(mesh.seams, original.seams);
    assert_eq!(mesh.pinned, original.pinned);
}

#[test]
fn extrusion_individual_keeps_the_unselected_panel_and_handles_both_orders() {
    let original = panels();
    for faces in [&[0][..], &[0, 1], &[1, 0]] {
        let mut mesh = original.clone();
        ops_topology::extrude_individual(&mut mesh, faces, 0.25).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.uvs[1], original.uvs[1], "an independent panel took the front UVs");
        assert_eq!(mesh.uvs[0], original.uvs[0]);
        for (i, &source) in faces.iter().enumerate() {
            let start = 2 + 3 * i;
            assert_eq!(&mesh.face_sets[start..start + 3], &[original.face_sets[source as usize]; 3]);
            assert_eq!(&mesh.hidden[start..start + 3], &[original.hidden[source as usize]; 3]);
        }
        assert_eq!(mesh.seams, original.seams);
        assert_eq!(mesh.pinned, original.pinned);
    }
}

#[test]
fn extrusion_edge_uses_its_incident_face_and_a_wire_has_no_donor() {
    let mut mesh = panels();
    mesh.positions.extend([Vec3::ZERO, Vec3::X]);
    mesh.loose_edges.push([6, 7]);
    let before = mesh.clone();
    ops_topology::extrude_loose(&mut mesh, &[3, 4, 6, 7].into(), Vec3::Z).unwrap();
    mesh.validate().unwrap();
    assert_eq!(&mesh.face_sets[..2], &[2, 7], "edge extrusion changed the existing sculpt sets");
    assert_eq!(&mesh.uvs[..2], &before.uvs);
    assert_eq!(mesh.seams, before.seams);
    assert_eq!(mesh.pinned, before.pinned);
    for (i, face) in mesh.faces.iter().enumerate().skip(2) {
        if face.contains(&6) {
            assert_eq!(mesh.face_sets[i], 0);
            assert!(!mesh.hidden[i]);
            assert_eq!(mesh.uvs[i], [Vec2::ZERO; 4]);
        } else {
            assert_eq!(mesh.face_sets[i], 7);
            assert!(mesh.hidden[i]);
            assert_eq!(&mesh.uvs[i][..2], &[Vec2::X, 2.0 * Vec2::X]);
        }
    }
}

#[test]
fn extrusion_keeps_pins_and_seams_local_even_without_face_data() {
    let mut mesh = Mesh { positions: panels().positions, faces: panels().faces, seams: vec![[3, 4]], pinned: vec![5], ..Mesh::default() };
    ops_topology::extrude_loose(&mut mesh, &[2].into(), Vec3::Z).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.pinned, [5], "the pin jumped between coincident vertices");
    assert_eq!(mesh.seams, [[3, 4]]);
    assert!(mesh.uvs.is_empty() && mesh.face_sets.is_empty() && mesh.hidden.is_empty());
}

#[test]
fn extrusion_internal_seam_moves_to_the_only_surviving_edge() {
    let mut mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
        faces: vec![vec![0, 1, 2], vec![0, 2, 3]],
        seams: vec![[0, 1], [0, 2]],
        ..Mesh::default()
    };
    ops::extrude_region(&mut mesh, &[0, 1], 1.0, Vec3::ZERO).unwrap();
    mesh.validate().unwrap();
    let mut diagonal = [mesh.faces[0][0], mesh.faces[0][2]];
    diagonal.sort_unstable();
    assert_eq!(mesh.seams, [[0, 1], diagonal], "the internal seam vanished with its old edge");
}

#[test]
fn extrusion_batch_cannot_select_its_own_new_faces_or_vertices() {
    let mut mesh = panels();
    let before = mesh.clone();
    assert!(ops_topology::extrude_individual(&mut mesh, &[0, 2], 0.25).is_err(), "a new side wall was accepted as an input");
    assert_eq!(mesh, before);
    assert!(ops_topology::extrude_loose(&mut mesh, &[0, 6].into(), Vec3::X).is_err());
    assert_eq!(mesh, before);
}

#[test]
fn extrusion_keeps_the_back_independent_through_delete_flip_and_subdivide() {
    let mut mesh = panels();
    let back = mesh.uvs[1].clone();
    let mut offsets = vec![Vec3::ZERO; 6];
    offsets[4] = Vec3::Z;
    mesh.groups.push(VertexGroup { name: "Bend".into(), weights: vec![0., 0., 0., 0., 1., 0.] });
    mesh.shape_keys.push(ShapeKey { name: "Lift".into(), offsets, value: 0.5 });
    mesh.validate().unwrap();

    let mut remove = ops::extrude_region(&mut mesh, &[0], 0.5, Vec3::ZERO).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.uvs[1], back, "extruding the front replaced the untouched back UV island");
    assert_eq!(mesh.face_sets[1], 7);
    assert!(mesh.hidden[1]);
    assert_eq!(mesh.seams, [[3, 4]]);
    assert_eq!(mesh.pinned, [5]);

    // Discard the extruded shell, turn the remaining face over and refine it.
    remove.push(0);
    ops::delete_faces(&mut mesh, &remove).unwrap();
    ops::flip(&mut mesh, &[0]).unwrap();
    ops::subdivide(&mut mesh, &[0]).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.face_sets, [7; 4]);
    assert_eq!(mesh.hidden, [true; 4]);
    assert_eq!(mesh.pinned, [2]);
    assert_eq!(mesh.seams, [[0, 3], [1, 3]]);
    let midpoint = mesh.faces[0][1] as usize;
    assert_eq!(mesh.uvs[0][1], 1.5 * Vec2::X);
    assert_eq!(mesh.groups[0].weights[midpoint], 0.5);
    assert_eq!(mesh.shape_keys[0].offsets[midpoint], 0.5 * Vec3::Z);
}

#[test]
fn extrusion_discards_stale_face_lists_before_adding_walls() {
    for region in [false, true] {
        let mut mesh = panels();
        mesh.face_sets.push(99);
        mesh.hidden.pop();
        mesh.uvs.pop();
        if region {
            ops::extrude_region(&mut mesh, &[1], 0.5, Vec3::ZERO).unwrap();
        } else {
            ops_topology::extrude_loose(&mut mesh, &[3, 4].into(), Vec3::Z).unwrap();
        }
        assert!(mesh.hidden.is_empty() && mesh.face_sets.is_empty() && mesh.uvs.is_empty());
        mesh.validate().unwrap();
    }
}

#[test]
fn extrusion_rejects_missing_corners_before_copying_any_region_vertices() {
    for missing in [6, 99] {
        let mut mesh = panels();
        mesh.faces[1][0] = missing;
        let old = mesh.clone();
        assert!(ops::extrude_region(&mut mesh, &[0, 1], 0.25, Vec3::ZERO).is_err(), "a region used its own copy as a source");
        assert_eq!(mesh, old, "a rejected region left partial changes");
    }
}

#[test]
fn extrusion_rejects_missing_corners_before_the_first_individual_face() {
    for missing in [6, 99] {
        let mut mesh = panels();
        mesh.faces[1][0] = missing;
        let old = mesh.clone();
        assert!(ops_topology::extrude_individual(&mut mesh, &[0, 1], 0.25).is_err(), "the second face used the first face's copy");
        assert_eq!(mesh, old, "a rejected batch extruded its first face");
    }
}
