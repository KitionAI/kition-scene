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
