//! An extrusion copies a specific vertex, even when a different one is closer after the move.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Mesh, Primitive, ShapeKey, VertexGroup, ops, ops_topology, vertex_data};

fn painted(mut mesh: Mesh) -> Mesh {
    let weights: Vec<f32> = (0..mesh.vertex_count()).map(|i| i as f32 / 8.0).collect();
    let offsets = weights.iter().map(|w| Vec3::Z * *w).collect();
    mesh.mask = weights.iter().map(|w| 1.0 - w).collect();
    mesh.groups.push(VertexGroup { name: "Arm".into(), weights });
    mesh.shape_keys.push(ShapeKey { name: "Lift".into(), offsets, value: 0.5 });
    mesh
}

fn attributes(mesh: &Mesh, vertex: u32) -> (f32, Vec3, f32) {
    let i = vertex as usize;
    (mesh.groups[0].weights[i], mesh.shape_keys[0].offsets[i], mesh.mask[i])
}

fn check_face(individual: bool) {
    let before = painted(Primitive::Cube { size: 2.0 }.build().unwrap());
    let top = before.faces.iter().position(|face| before.face_normal(face).z > 0.9).unwrap();
    let mut mesh = before.clone();
    if individual {
        ops_topology::extrude_individual(&mut mesh, &[top as u32], -1.25).unwrap();
    } else {
        ops::extrude_region(&mut mesh, &[top as u32], 0.5, 2.0 * Vec3::X).unwrap();
    }
    mesh.validate().unwrap();
    assert!(mesh.uvs_aligned());
    for (&source, &copy) in before.faces[top].iter().zip(&mesh.faces[top]) {
        assert_eq!(attributes(&mesh, copy), attributes(&before, source), "wrong face corner data for individual={individual}");
    }
    let mut posed = mesh.clone();
    vertex_data::apply_shape_keys(&mut posed);
    for (&source, &copy) in before.faces[top].iter().zip(&mesh.faces[top]) {
        let expected = mesh.position(copy).unwrap() + 0.5 * before.shape_keys[0].offsets[source as usize];
        assert_eq!(posed.position(copy).unwrap(), expected);
    }
}

#[test]
fn extrusion_copies_a_region_across_another_corner() {
    check_face(false);
}

#[test]
fn extrusion_copies_an_individual_face_inwards() {
    check_face(true);
}

#[test]
fn extrusion_preserves_distinct_loose_vertices_at_the_same_position() {
    let before = painted(Mesh { positions: vec![Vec3::ZERO, Vec3::ZERO, Vec3::X], ..Mesh::default() });
    let mut mesh = before.clone();
    let copies = ops_topology::extrude_loose(&mut mesh, &[0, 1].into(), 0.875 * Vec3::X).unwrap();
    mesh.validate().unwrap();
    assert_eq!(copies.len(), 2);
    for [source, copy] in &mesh.loose_edges {
        assert_eq!(attributes(&mesh, *copy), attributes(&before, *source), "wrong loose vertex data");
    }
    for vertex in 0..before.vertex_count() {
        assert_eq!(attributes(&mesh, vertex), attributes(&before, vertex));
    }
}
