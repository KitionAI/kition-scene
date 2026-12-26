//! Drive a corrective shape from the angle of the solved joint.
#![allow(clippy::unwrap_used)]

use kition_scene_model::armature::armature_mut;
use kition_scene_model::constraints::{Constraint, ConstraintKind, Target};
use kition_scene_model::drivers::{Driver, Source, Variable};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Armature, Bone, ObjectData, Scene};

#[test]
fn bend_angle_reads_the_solved_joint_and_ignores_twist() {
    let mut scene = Scene::empty();
    let upper = Bone::new("Upper", Vec3::ZERO, Vec3::Y);
    let mut lower = Bone::new("Lower", Vec3::Y, 2.0 * Vec3::Y);
    lower.parent = Some("Upper".into());
    lower.connected = true;
    lower.roll = 67.0;
    lower.pose.rotation.y = 42.0;
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![upper, lower] }));
    let mut driver = Driver {
        expression: "bend".into(),
        variables: vec![Variable {
            name: "bend".into(),
            source: Source::BendAngle { target: Some(Target { object: rig, bone: Some("Lower".into()) }) },
        }],
        ..Driver::default()
    };
    assert!(driver.evaluate(&scene, 1.0).unwrap().abs() < 1e-5);
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 0.1 });
    let child = armature_mut(&mut scene, rig).unwrap().bone_mut("Lower").unwrap();
    child.constraints.push(Constraint::new(ConstraintKind::Ik {
        target: Some(Target { object: goal, bone: None }),
        pole: None,
        pole_angle: 0.0,
        chain: 2,
        iterations: 500,
    }));
    // Each segment has length 2 in the world-space IK solve.
    scene.object_mut(rig).unwrap().scale = Vec3::splat(2.0);
    scene.object_mut(goal).unwrap().location = Vec3::Y * (2.0 * 2.0f32.sqrt());
    assert!((driver.evaluate(&scene, 1.0).unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    // With a fourfold difference in axis scales, equal longitudinal
    // and transverse components in rig space have a 4:1 world ratio.
    // The two world lengths stay 2, so the axial span is 4 * 4/sqrt(17).
    scene.object_mut(rig).unwrap().scale = Vec3::new(0.5, 2.0, 0.5);
    scene.object_mut(goal).unwrap().location = Vec3::Y * (16.0 / 17.0f32.sqrt());
    assert!((driver.evaluate(&scene, 1.0).unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    scene.object_mut(goal).unwrap().location = Vec3::Y * 4.0;
    assert!(driver.evaluate(&scene, 1.0).unwrap().abs() < 1e-5);
    let variable = driver.variables.first_mut().unwrap();
    assert_eq!(variable.source.objects(), vec![rig]);
    variable.source.forget(&[rig]);
    assert!(variable.source.objects().is_empty());
    assert!(driver.evaluate(&scene, 1.0).is_err());
}
