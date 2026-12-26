//! A sculpt captured on the posed mesh survives an actual skinning pass.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::armature::{ArmatureDeform, armature_mut, pose_shape_offsets};
use kition_scene_model::glam::Vec3;
use kition_scene_model::vertex_data::ShapeKey;
use kition_scene_model::{Armature, Bone, Id, Modifier, ModifierKind, ObjectData, Primitive, Scene, VertexGroup};

fn limb(preserve_volume: bool) -> (Scene, Id, Id) {
    let mut scene = Scene::empty();
    let mut a = Bone::new("Upper", Vec3::ZERO, Vec3::Y);
    a.pose.rotation.z = 50.0;
    let mut b = Bone::new("Lower", Vec3::Y, Vec3::Y * 2.0);
    b.pose.rotation.x = 25.0;
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![a, b] }));
    let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
    let n = mesh.positions.len();
    for (name, w) in [("Upper", 0.8), ("Lower", 0.2), ("Mask", 0.7)] {
        mesh.groups.push(VertexGroup { name: name.into(), weights: vec![w; n] });
    }
    mesh.groups[2].weights[0] = 0.0;
    mesh.shape_keys.push(ShapeKey { name: "Prior".into(), offsets: vec![Vec3::Z * 0.15; n], value: 0.5 });
    let id = scene.add_object("Sleeve", ObjectData::mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    object.location = Vec3::new(1.0, -0.4, -0.2);
    object.rotation.x = 17.0;
    object.modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume,
        deform: ArmatureDeform { vertex_group: Some("Mask".into()), ..Default::default() },
    }));
    (scene, id, rig)
}

#[test]
fn pose_shape_reproduces_the_sculpt_with_other_keys_active() {
    for dq in [false, true] {
        let (mut s, id, _) = limb(dq);
        let object = s.object(id).unwrap();
        let mut target = object.evaluated_mesh(&s).unwrap();
        target.positions[0] += Vec3::X * 0.1;
        target.positions[3] -= Vec3::Z * 0.3;
        let offsets = pose_shape_offsets(object, &s, &target).unwrap();
        assert!(offsets[0].abs_diff_eq(Vec3::X * 0.1, 1e-5));
        assert!(offsets[1].length() < 1e-5);
        s.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys.push(ShapeKey { name: "Correction".into(), offsets, value: 1.0 });
        let actual = s.object(id).unwrap().evaluated_mesh(&s).unwrap();
        for (got, want) in actual.positions.iter().zip(target.positions) {
            assert!(got.distance(want) < 1e-5, "{got:?} against {want:?}");
        }
    }
}

#[test]
fn pose_shape_refuses_topology_changes_and_non_affine_or_collapsed_skinning() {
    let (mut s, id, rig) = limb(false);
    let mut target = s.object(id).unwrap().evaluated_mesh(&s).unwrap();
    target.faces[0].reverse();
    assert!(pose_shape_offsets(s.object(id).unwrap(), &s, &target).is_err());
    target.faces[0].reverse();
    armature_mut(&mut s, rig).unwrap().bones[0].segments = 2;
    assert!(pose_shape_offsets(s.object(id).unwrap(), &s, &target).is_err());
    let bones = &mut armature_mut(&mut s, rig).unwrap().bones;
    bones[0].segments = 1;
    bones[0].pose.rotation = Vec3::ZERO;
    bones[1].pose.rotation = Vec3::Z * 180.0;
    let mesh = s.object_mut(id).unwrap().mesh_mut().unwrap();
    for (group, weight) in mesh.groups.iter_mut().zip([0.5, 0.5, 1.0]) {
        group.weights.fill(weight);
    }
    assert!(pose_shape_offsets(s.object(id).unwrap(), &s, &target).is_err());
}
