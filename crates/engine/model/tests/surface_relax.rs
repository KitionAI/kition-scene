//! Redistribute strain after posing without softening the outline.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Quat, Vec3};
use kition_scene_model::vertex_data::{ShapeKey, VertexGroup};
use kition_scene_model::{Mesh, Modifier, ModifierKind, Object, ObjectData, Scene};

fn patch() -> Mesh {
    Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, -Vec3::X, -Vec3::Y],
        faces: vec![vec![0, 1, 2], vec![0, 2, 3], vec![0, 3, 4], vec![0, 4, 1]],
        ..Default::default()
    }
}

fn relax(iterations: u32, group: Option<&str>, invert: bool) -> Modifier {
    Modifier::new(ModifierKind::Relax { factor: 0.8, iterations, vertex_group: group.map(str::to_owned), invert_vertex_group: invert })
}

#[test]
fn surface_relax_follows_a_keyed_pose_and_protects_the_boundary() {
    let mut mesh = patch();
    let mut offsets = vec![Vec3::ZERO; 5];
    offsets[0] = Vec3::new(0.26, 0.0, 0.1);
    mesh.shape_keys.push(ShapeKey { name: "Fold".into(), offsets, value: 1.0 });
    mesh.groups.push(VertexGroup { name: "Pin".into(), weights: vec![1.0, 0.0, 0.0, 0.0, 0.0] });
    let mut object = Object::new(1, "Fan", ObjectData::Mesh(mesh));
    let scene = Scene::empty();
    let input = object.evaluated_mesh(&scene).unwrap();
    object.modifiers.push(relax(6, Some("Pin"), true));
    assert_eq!(object.evaluated_mesh(&scene).unwrap().positions, input.positions);
    object.modifiers[0] = relax(6, Some("Pin"), false);
    let result = object.evaluated_mesh(&scene).unwrap();
    let center = result.positions[0];
    assert!(center.x >= 0.0 && center.x < 0.14);
    assert!(center.y.abs() < 1e-6);
    assert_eq!(center.z, input.positions[0].z);
    assert_eq!(result.positions[1..], input.positions[1..]);
    assert_eq!(result.faces, input.faces);
    assert_eq!(result.groups, input.groups);
    assert_eq!(result.positions, object.evaluated_mesh(&scene).unwrap().positions);
}

#[test]
fn surface_relax_respects_irregular_spacing_and_a_moving_local_plane() {
    let mut mesh = patch();
    mesh.positions[2] *= 1.7;
    mesh.positions[3] *= 0.8;
    let scene = Scene::empty();
    let object = Object::new(1, "Patch", ObjectData::Mesh(mesh.clone()));
    let rotate = Quat::from_rotation_x(0.72) * Quat::from_rotation_y(1.4);
    let transform = |v: Vec3| rotate * (v * 3.0) + Vec3::new(2.0, -1.0, 7.0);
    let mut moved = mesh.clone();
    moved.positions = mesh.positions.iter().copied().map(transform).collect();
    let step = relax(8, None, false);
    let result = step.apply(&moved, &object, &scene);
    assert!(result.positions[0].abs_diff_eq(moved.positions[0], 1e-5));
    mesh.positions[0].x += 0.35;
    moved.positions[0] = transform(mesh.positions[0]);
    let local = step.apply(&mesh, &object, &scene);
    let world = step.apply(&moved, &object, &scene);
    assert!(local.positions[0].x < 0.29);
    assert!(world.positions[0].abs_diff_eq(transform(local.positions[0]), 1e-5));
}

#[test]
fn surface_relax_limits_a_pinched_face_and_skips_invalid_fans() {
    let base = patch();
    let mut posed = base.clone();
    let object = Object::new(1, "Patch", ObjectData::Mesh(base));
    let scene = Scene::empty();
    let step = relax(100, None, false);
    posed.positions[0] = 0.99 * Vec3::X;
    let reduced = step.apply(&posed, &object, &scene);
    assert!((0.986..0.99).contains(&reduced.positions[0].x));
    for (face, _) in posed.triangles() {
        let [a, b, c] = face.map(|i| reduced.positions[i as usize]);
        assert!((b - a).cross(c - a).z > 0.0);
    }
    posed.positions[0] = Vec3::X;
    assert_eq!(step.apply(&posed, &object, &scene), posed);
    posed.positions[0] = 0.25 * Vec3::X;
    assert_eq!(relax(0, None, false).apply(&posed, &object, &scene), posed);
    assert_eq!(relax(2, Some("Gone"), false).apply(&posed, &object, &scene), posed);
    posed.faces.pop();
    assert_eq!(step.apply(&posed, &object, &scene), posed);
    let open = Object::new(1, "Open", ObjectData::Mesh(posed.clone()));
    posed.positions[0] = 0.45 * Vec3::X;
    assert_eq!(step.apply(&posed, &open, &scene), posed);
}

#[test]
fn surface_relax_scales_the_step_by_the_painted_weight() {
    let mut rest = patch();
    rest.groups.push(VertexGroup { name: "Seam".into(), weights: vec![0.25, 1.0, 1.0, 1.0, 1.0] });
    let mut posed = rest.clone();
    posed.positions[0] = Vec3::X * 0.09;
    let object = Object::new(1, "Patch", ObjectData::Mesh(rest));
    let scene = Scene::empty();
    let original = posed.positions[0];
    let full = relax(1, None, false).apply(&posed, &object, &scene).positions[0];
    assert!(full.x < original.x);
    for (inverted, weight) in [(false, 0.25), (true, 0.75)] {
        let partial = relax(1, Some("Seam"), inverted).apply(&posed, &object, &scene);
        assert!(partial.positions[0].abs_diff_eq(original.lerp(full, weight), 1e-6));
    }
}
