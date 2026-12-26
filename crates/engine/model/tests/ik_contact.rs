//! A planted point must stay reachable as a straight leg is loaded and unloaded.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, bone_matrices};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::ik::solve_chain;
use kition_scene_model::{Armature, Bone, ObjectData, Scene};

fn straight(length: f32) -> [Mat4; 2] {
    [Mat4::IDENTITY, Mat4::from_translation(Vec3::Y * length)]
}

fn tip(m: Mat4, length: f32) -> Vec3 {
    m.transform_point3(Vec3::Y * length)
}

#[test]
fn straight_limb_keeps_the_same_bend_across_the_axis() {
    let mut previous: Option<Vec3> = None;
    for i in -50..=50 {
        let target = Vec3::new(i as f32 * 0.0001, 0.16, 0.0);
        let pair = solve_chain(&straight(0.12), 0.12, target, Some(Vec3::X), 0.0, 500);
        let joint = pair[1].w_axis.truncate();
        assert!(tip(pair[1], 0.12).distance(target) < 1e-6);
        assert!(joint.distance(tip(pair[0], 0.12)) < 1e-6);
        assert!(joint.x > 0.08 && joint.z.abs() < 1e-6, "{target:?}: {joint:?}");
        if let Some(last) = previous {
            assert!(joint.distance(last) < 0.0002);
        }
        previous = Some(joint);
    }
}

#[test]
fn straight_limb_handles_folding_scale_and_reach_limits() {
    for (upper, lower, distance, reached) in
        [(1.0, 1.0, 0.0, 0.0), (2.0, 1.0, 0.0, 1.0), (1.0, 2.0, 0.1, 1.0), (2.0, 1.0, 4.0, 3.0), (1.0, 1.0, 2.0, 2.0)]
    {
        let pair = solve_chain(&straight(upper), lower, Vec3::Y * distance, Some(Vec3::X), 0.0, 500);
        assert!(tip(pair[1], lower).distance(Vec3::Y * reached) < 1e-5);
        assert!(tip(pair[0], upper).distance(pair[1].w_axis.truncate()) < 1e-5);
        assert!((pair[0].y_axis.length() - 1.0).abs() < 1e-5);
        assert!((pair[1].y_axis.length() - 1.0).abs() < 1e-5);
    }
    let frame = Mat4::from_translation(Vec3::new(5.0, -3.0, 2.0)) * Mat4::from_rotation_z(0.75) * Mat4::from_scale(Vec3::splat(0.25));
    let input = straight(1.0).map(|m| frame * m);
    let target = frame.transform_point3(Vec3::Y);
    let pole = frame.transform_point3(Vec3::X);
    let pair = solve_chain(&input, 1.0, target, Some(pole), std::f32::consts::FRAC_PI_2, 500);
    assert!(tip(pair[1], 1.0).distance(target) < 1e-5);
    assert!(frame.inverse().transform_point3(tip(pair[0], 1.0)).z < -0.8);
    for pole in [None, Some(target)] {
        let pair = solve_chain(&input, 1.0, target, pole, 0.0, 500);
        assert!(tip(pair[1], 1.0).distance(target) < 1e-5);
    }
}

#[test]
fn connected_ik_survives_partial_influence_and_moves_the_paw() {
    let mut scene = Scene::empty();
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 0.1 });
    scene.object_mut(goal).unwrap().location = Vec3::new(0.4, 1.4, 0.0);
    let upper = Bone::new("Upper", Vec3::ZERO, Vec3::Y);
    let mut lower = Bone::new("Lower", Vec3::Y, Vec3::Y * 2.0);
    lower.parent = Some("Upper".into());
    lower.connected = true;
    let mut paw = Bone::new("Paw", Vec3::Y * 2.0, Vec3::Y * 2.0 + Vec3::X);
    paw.parent = Some("Lower".into());
    paw.connected = true;
    lower.constraints.push(Constraint::new(ConstraintKind::Ik {
        target: Some(Target { object: goal, bone: None }),
        pole: None,
        pole_angle: 0.0,
        chain: 2,
        iterations: 500,
    }));
    let rig = scene.add_object("Leg", ObjectData::Armature(Armature { bones: vec![upper, lower, paw] }));
    for i in 0..=10 {
        kition_scene_model::armature::armature_mut(&mut scene, rig).unwrap().bones[1].constraints[0].influence = i as f32 / 10.0;
        let matrices = bone_matrices(&scene, rig, 0);
        assert!(tip(matrices["Upper"], 1.0).distance(matrices["Lower"].w_axis.truncate()) < 1e-5);
        assert!(tip(matrices["Lower"], 1.0).distance(matrices["Paw"].w_axis.truncate()) < 1e-5);
    }
}
