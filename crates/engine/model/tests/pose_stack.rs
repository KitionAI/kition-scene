//! Corrective edits on a skin driven by several armatures.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::armature::{ArmatureDeform, armature_mut, pose_shape_deltas, pose_shape_offsets};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Armature, Bone, Id, Modifier, ModifierKind, ObjectData, Primitive, Scene, ShapeKey, VertexGroup};

fn body(shared: bool) -> (Scene, Id, Id) {
    let mut scene = Scene::empty();
    let mut first = Bone::new("First", Vec3::ZERO, Vec3::Y);
    first.pose.rotation.z = 55.0;
    let mut second = Bone::new("Second", Vec3::ZERO, Vec3::Y);
    second.pose.rotation.x = -32.0;
    second.pose.location.z = 0.3;
    let a = scene.add_object("A", ObjectData::Armature(Armature { bones: vec![first] }));
    let b = scene.add_object("B", ObjectData::Armature(Armature { bones: vec![second] }));
    scene.object_mut(b).unwrap().rotation.y = -20.0;
    let mut mesh = Primitive::Cube { size: 1.0 }.build().unwrap();
    let count = mesh.positions.len();
    for name in ["First", "Second"] {
        mesh.groups.push(VertexGroup { name: name.into(), weights: vec![1.; count] });
    }
    let mut weights = vec![0.35; count];
    weights[0] = 1.;
    weights[1] = 0.;
    mesh.groups.push(VertexGroup { name: "Mask".into(), weights });
    mesh.shape_keys.push(ShapeKey { name: "Prior".into(), value: 0.6, offsets: vec![Vec3::X * 0.15; count] });
    let id = scene.add_object("Skin", ObjectData::Mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    object.location = Vec3::new(0.1, -0.3, 0.5);
    object.rotation.z = 15.;
    object.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some(a), preserve_volume: false, deform: ArmatureDeform::default() }));
    let mut disabled = Modifier::new(ModifierKind::Triangulate);
    disabled.enabled = false;
    object.modifiers.push(disabled);
    object.modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(b),
        preserve_volume: true,
        deform: ArmatureDeform { multi_modifier: shared, vertex_group: Some("Mask".into()), invert_vertex_group: true, ..Default::default() },
    }));
    (scene, id, b)
}

#[test]
fn pose_stack_matches_both_target_and_delta_across_a_masked_second_rig() {
    for shared in [true, false] {
        let (mut scene, id, _) = body(shared);
        let object = scene.object(id).unwrap();
        let mut target = object.evaluated_mesh(&scene).unwrap();
        let mut changes = vec![Vec3::ZERO; target.positions.len()];
        for (i, p) in target.positions.iter_mut().take(3).enumerate() {
            changes[i] = Vec3::new(0.01, 0.024, -0.055);
            *p += changes[i];
        }
        let offsets = pose_shape_offsets(object, &scene, &target).unwrap();
        let deltas = pose_shape_deltas(object, &scene, changes).unwrap();
        for (offset, delta) in offsets.iter().zip(&deltas) {
            assert!(offset.abs_diff_eq(*delta, 1e-5));
        }
        assert_eq!(deltas[3], Vec3::ZERO);
        assert!(deltas[0].distance(deltas[1]) > 1e-3);
        scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys.push(ShapeKey { name: "Fix".into(), value: 1.0, offsets });
        let actual = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
        for (point, goal) in actual.positions.iter().zip(&target.positions) {
            assert!(point.abs_diff_eq(*goal, 1e-5));
        }
    }
}

#[test]
fn pose_stack_checks_every_enabled_layer_up_to_the_first_surface_effect() {
    let (mut scene, id, b) = body(false);
    let target = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
    armature_mut(&mut scene, b).unwrap().bones[0].segments = 2;
    let object = scene.object(id).unwrap();
    assert!(pose_shape_offsets(object, &scene, &target).is_err());
    assert!(pose_shape_deltas(object, &scene, vec![Vec3::Y; target.positions.len()]).is_err());
    scene.object_mut(id).unwrap().modifiers[1].enabled = true;
    let object = scene.object(id).unwrap();
    assert!(pose_shape_offsets(object, &scene, &target).is_ok());
    assert!(pose_shape_deltas(object, &scene, vec![Vec3::Y; 1]).is_err());
}

#[test]
fn pose_stack_sparse_edits_leave_unrelated_collapsed_vertices_alone() {
    let (mut scene, id, b) = body(false);
    let bone = &mut armature_mut(&mut scene, b).unwrap().bones[0];
    bone.pose.rotation = Vec3::Z * 180.;
    scene.object_mut(b).unwrap().rotation = Vec3::ZERO;
    let object = scene.object_mut(id).unwrap();
    if let ModifierKind::Armature { preserve_volume, .. } = &mut object.modifiers[2].kind {
        *preserve_volume = false;
    }
    let mesh = object.mesh_mut().unwrap();
    mesh.groups[2].weights[1] = 0.5;
    let mut edit = vec![Vec3::ZERO; mesh.positions.len()];
    edit[0] = Vec3::Z * 0.1;
    let object = scene.object(id).unwrap();
    let result = pose_shape_deltas(object, &scene, edit.clone()).unwrap();
    assert_eq!(result[1], Vec3::ZERO);
    edit[1] = Vec3::X;
    assert!(pose_shape_deltas(object, &scene, edit).is_err());
}

#[test]
fn shape_rotation_uses_full_key_through_both_rigs_and_keeps_the_live_mix() {
    use kition_scene_model::vertex_data::ShapeEdit;
    for shared in [false, true] {
        let (mut scene, id, _) = body(shared);
        let mesh = scene.object_mut(id).unwrap().mesh_mut().unwrap();
        let count = mesh.positions.len();
        mesh.shape_keys.push(ShapeKey { name: "Turn".into(), value: 1., offsets: vec![Vec3::Y * 0.04; count] });
        let points = |s: &Scene| s.object(id).unwrap().evaluated_mesh(s).unwrap().positions;
        let full = points(&scene);
        scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[1].value = 0.;
        let off = points(&scene);
        let edit = ShapeEdit { rotation: Some(90. * Vec3::Z), offset: 0.02 * Vec3::Y, posed: true, ..Default::default() };
        assert_eq!(edit.apply(&mut scene, id, "Turn", &[0, 1].into()).unwrap(), 2);
        assert_eq!(off, points(&scene));
        let centre = (full[0] + full[1]) * 0.5;
        for weight in [0.5, 1.] {
            scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[1].value = weight;
            let actual = points(&scene);
            for (i, v) in actual.iter().enumerate() {
                let r = full[i] - centre;
                let turned = if i < 2 { centre + Vec3::new(-r.y, r.x, r.z) + 0.02 * Vec3::Y } else { full[i] };
                assert!(v.distance(off[i].lerp(turned, weight)) < 1e-5);
            }
        }
    }
}

#[test]
fn shape_rotation_fades_the_angle_and_keeps_the_arc_radius() {
    use kition_scene_model::{
        Mesh,
        proportional::{Falloff, Proportional},
        vertex_data::ShapeEdit,
    };
    let mut s = Scene::empty();
    let positions = vec![Vec3::X, 2. * Vec3::X, 3. * Vec3::X, Vec3::X];
    let mesh = Mesh {
        positions: positions.clone(),
        loose_edges: vec![[0, 1], [1, 2]],
        shape_keys: vec![ShapeKey { name: "Turn".into(), value: 1., offsets: vec![Vec3::ZERO; 4] }],
        ..Default::default()
    };
    let id = s.add_object("Strip", ObjectData::Mesh(mesh));
    let edit = ShapeEdit {
        rotation: Some(180. * Vec3::Z),
        origin: Some(Vec3::ZERO),
        proportional: Some(Proportional { radius: 2., falloff: Falloff::Linear, connected: true }),
        ..Default::default()
    };
    assert_eq!(edit.apply(&mut s, id, "Turn", &[0].into()).unwrap(), 2);
    let mesh = s.object(id).unwrap().evaluated_mesh(&s).unwrap();
    assert!(mesh.positions[0].abs_diff_eq(-Vec3::X, 1e-5));
    assert!(mesh.positions[1].abs_diff_eq(2. * Vec3::Y, 1e-5));
    assert_eq!(&mesh.positions[2..], &positions[2..]);
    let before = s.object(id).unwrap().mesh().unwrap().clone();
    let bad = ShapeEdit { rotation: Some(Vec3::splat(f32::INFINITY)), ..Default::default() };
    assert!(bad.apply(&mut s, id, "Turn", &[0].into()).is_err());
    assert!(edit.apply(&mut s, id, "Turn", &[0, 4].into()).is_err());
    assert_eq!(s.object(id).unwrap().mesh().unwrap(), &before);
}

#[test]
fn shape_smoothing_pins_the_boundary_and_scales_about_the_original_centre() {
    use kition_scene_model::{
        Mesh,
        vertex_data::{ShapeEdit, ShapeSmoothing},
    };
    let mut scene = Scene::empty();
    let basis = vec![Vec3::ZERO, Vec3::new(1., 0., 0.), Vec3::X * 2., Vec3::Y * 50.];
    let mesh = Mesh {
        positions: basis.clone(),
        loose_edges: vec![[0, 1], [1, 2], [2, 3]],
        shape_keys: vec![ShapeKey { name: "Peak".into(), value: 0., offsets: vec![Vec3::ZERO, Vec3::Y * 2., Vec3::ZERO, Vec3::ZERO] }],
        ..Default::default()
    };
    let id = scene.add_object("Strip", ObjectData::Mesh(mesh));
    let edit = ShapeEdit {
        smoothing: Some(ShapeSmoothing { factor: 0.5, iterations: 2 }),
        scale: Some(Vec3::new(1., 2., 1.)),
        rotation: Some(Vec3::Z * 90.),
        offset: Vec3::Z,
        ..Default::default()
    };
    assert_eq!(edit.apply(&mut scene, id, "Peak", &[1].into()).unwrap(), 1);
    let object = scene.object(id).unwrap();
    assert_eq!(object.evaluated_mesh(&scene).unwrap().positions, basis);
    assert_eq!(object.mesh().unwrap().positions, basis);
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.;
    // The peak falls from 2 to 1 to 0.5, then scales and turns around (1, 2, 0).
    let result = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
    assert!(result.positions[1].abs_diff_eq(Vec3::new(4., 2., 1.), 1e-5));
    for i in [0, 2, 3] {
        assert_eq!(result.positions[i], basis[i]);
    }
}

#[test]
fn shape_smoothing_fades_each_pass_and_interpolates_scale_from_identity() {
    use kition_scene_model::{
        Mesh,
        proportional::{Falloff, Proportional},
        vertex_data::{ShapeEdit, ShapeSmoothing},
    };
    let mut scene = Scene::empty();
    let mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::X * 2., Vec3::X],
        loose_edges: vec![[0, 1], [1, 2]],
        shape_keys: vec![ShapeKey { name: "Tip".into(), value: 1., offsets: vec![Vec3::ZERO; 4] }],
        ..Default::default()
    };
    let id = scene.add_object("Strip", ObjectData::Mesh(mesh));
    let edit = ShapeEdit {
        smoothing: Some(ShapeSmoothing { factor: 0.5, iterations: 2 }),
        scale: Some(Vec3::splat(1.5)),
        proportional: Some(Proportional { radius: 2., falloff: Falloff::Linear, connected: true }),
        ..Default::default()
    };
    assert_eq!(edit.apply(&mut scene, id, "Tip", &[0].into()).unwrap(), 2);
    // Passes give (0.5, 1) then (0.75, 1.0625). The scale factors are 1.5 and 1.25.
    let result = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
    assert_eq!(result.positions, vec![1.125 * Vec3::X, 1.328125 * Vec3::X, 2. * Vec3::X, Vec3::X]);
}
