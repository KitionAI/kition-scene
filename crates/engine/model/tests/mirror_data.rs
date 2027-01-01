//! The reflected half follows the same source vertices before and after applying a Mirror.
#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3, Vec4};
use kition_scene_model::{Mesh, Modifier, ModifierKind, ObjectData, Scene, ShapeKey, VertexAttribute, VertexGroup, uv_sets::UvSet, vertex_data};

fn mirror(mesh: &Mesh, merge: bool) -> Mesh {
    let mut scene = Scene::default();
    let id = scene.add_object("Panel", ObjectData::mesh(mesh.clone()));
    let modifier = Modifier::new(ModifierKind::Mirror { axes: [true, false, false], merge, merge_threshold: 0.001 });
    let reflected = modifier.apply(mesh, scene.object(id).unwrap(), &scene);
    reflected.validate().unwrap();
    reflected
}

fn panel() -> Mesh {
    Mesh { positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y], faces: vec![vec![0, 1, 2]], ..Mesh::default() }
}

#[test]
fn mirror_keeps_only_one_copy_of_isolated_points_on_the_plane_and_both_elsewhere() {
    let mut mesh = panel();
    mesh.positions.extend([Vec3::Z, Vec3::X + Vec3::Z]);
    mesh.pinned = vec![3, 4];
    let out = mirror(&mesh, true);
    assert_eq!(out.positions.len(), 7);
    let pinned: Vec<_> = out.pinned.iter().map(|&i| out.positions[i as usize]).collect();
    assert_eq!(pinned, [Vec3::Z, Vec3::X + Vec3::Z, Vec3::NEG_X + Vec3::Z]);
}

#[test]
fn mirror_keeps_a_wire_on_the_seam_once_and_pins_its_other_ends() {
    let mut mesh = panel();
    mesh.faces.clear();
    mesh.loose_edges = vec![[0, 2], [0, 1]];
    mesh.pinned = vec![1, 2];
    mesh.mask = vec![0.0, 0.75, 0.5];
    let out = mirror(&mesh, true);
    assert_eq!(out.loose_edges, [[0, 2], [0, 1], [0, 3]]);
    assert_eq!(out.pinned, [1, 2, 3]);
    assert_eq!(out.mask, [0.0, 0.75, 0.5, 0.75]);
}

#[test]
fn mirror_applied_with_merge_keeps_shape_keys_and_mask() {
    let mut mesh = panel();
    mesh.shape_keys.push(ShapeKey { name: "Reach".into(), value: 0.5, offsets: vec![Vec3::ZERO, Vec3::X, Vec3::ZERO] });
    mesh.mask = vec![0.2, 0.7, 0.1];
    let out = mirror(&mesh, true);
    assert_eq!(out.shape_keys.len(), 1);
    assert_eq!(out.shape_keys[0].offsets, [Vec3::ZERO, Vec3::X, Vec3::ZERO, Vec3::NEG_X]);
    assert_eq!(out.mask, [0.2, 0.7, 0.1, 0.7]);
}

#[test]
fn mirror_applied_with_merge_pairs_each_weight_and_material_attribute() {
    let mut mesh = panel();
    mesh.groups.push(VertexGroup { name: "Arm".into(), weights: vec![0.0, 0.9, 0.1] });
    mesh.attributes.push(VertexAttribute { name: "Tint".into(), values: vec![Vec4::X, Vec4::Y, Vec4::Z] });
    let out = mirror(&mesh, true);
    assert_eq!(out.groups[0].weights, [0.0, 0.9, 0.1, 0.9]);
    assert_eq!(out.attributes[0].values, [Vec4::X, Vec4::Y, Vec4::Z, Vec4::Y]);
}

#[test]
fn mirror_merges_only_partners_within_the_threshold_on_overlapping_panels() {
    let mut mesh = panel();
    mesh.positions[0].x = 0.001;
    mesh.positions[1].x = 0.002;
    mesh.append(&mesh.clone());
    mesh.groups.push(VertexGroup { name: "Arm".into(), weights: vec![0.0, 0.2, 0.1, 0.6, 0.9, 0.7] });
    mesh.face_sets = vec![1, 2];
    mesh.hidden = vec![false, true];
    mesh.seams = vec![[0, 1], [3, 4]];
    let out = mirror(&mesh, true);
    assert_eq!(out.positions.len(), 8);
    assert_eq!(out.faces, [vec![0, 1, 2], vec![3, 4, 5], vec![2, 6, 0], vec![5, 7, 3]]);
    assert_eq!(out.groups[0].weights, [0.0, 0.2, 0.1, 0.6, 0.9, 0.7, 0.2, 0.9]);
    assert_eq!(out.face_sets, [1, 2, 1, 2]);
    assert_eq!(out.hidden, [false, true, false, true]);
    assert_eq!(out.seams, [[0, 1], [0, 6], [3, 4], [3, 7]]);
}

#[test]
fn mirror_applied_without_merge_moves_the_same_way_as_preview() {
    let mut mesh = panel();
    mesh.shape_keys.push(ShapeKey { name: "Reach".into(), value: 0.5, offsets: vec![Vec3::ZERO, Vec3::X, Vec3::ZERO] });
    let mut applied = mirror(&mesh, false);
    vertex_data::apply_shape_keys(&mut applied);
    vertex_data::apply_shape_keys(&mut mesh);
    let preview = mirror(&mesh, false);
    assert_eq!(applied.positions, preview.positions);
}

#[test]
fn mirror_turns_corner_normals_with_the_surface() {
    let mut mesh = panel();
    let normal = Vec3::new(0.6, 0.0, 0.8);
    mesh.set_own_normals(&[vec![normal; 3]]);
    let out = mirror(&mesh, false);
    let reflected = out.corner_normals()[1][1];
    assert!((reflected - Vec3::new(-0.6, 0.0, 0.8)).length() < 1e-5, "{reflected}");
}

#[test]
fn mirror_keeps_corner_normals_and_uvs_along_the_seam() {
    let mut mesh = panel();
    mesh.set_own_normals(&[vec![Vec3::Z, Vec3::new(0.6, 0.0, 0.8), Vec3::new(0.0, 0.8, 0.6)]]);
    mesh.uvs = vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y]];
    mesh.uv_sets.push(UvSet::new("Detail", &mesh.faces, vec![Vec2::ONE, Vec2::X, Vec2::ZERO]).unwrap());
    let out = mirror(&mesh, true);
    assert!(out.has_own_normals());
    assert_eq!(out.uvs[1], [Vec2::Y, Vec2::X, Vec2::ZERO]);
    assert_eq!(out.uv_set("Detail").unwrap()[1], [Vec2::ZERO, Vec2::X, Vec2::ONE]);
    assert!(out.faces.iter().all(|face| out.face_normal(face).z > 0.99));
    let normals = out.corner_normals();
    for (original, copy) in normals[0].iter().zip(normals[1].iter().rev()) {
        assert!((*original * Vec3::new(-1.0, 1.0, 1.0)).abs_diff_eq(*copy, 1e-5));
    }
}
