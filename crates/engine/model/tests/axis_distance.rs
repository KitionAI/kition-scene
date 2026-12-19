//! Signed distances for corrective shapes on a moving rig.
#![allow(clippy::unwrap_used)]

use kition_scene_model::constraints::{Constraint, ConstraintKind, Target};
use kition_scene_model::drivers::{Driver, Source, Variable};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Armature, Bone, Id, ObjectData, Scene};

fn point(object: Id, bone: Option<&str>) -> Target {
    Target { object, bone: bone.map(str::to_owned) }
}

fn measure(a: Target, b: Target, axis: u8) -> Driver {
    Driver {
        expression: "offset".into(),
        variables: vec![Variable { name: "offset".into(), source: Source::AxisDistance { a: Some(a), b: Some(b), axis } }],
        ..Driver::default()
    }
}

#[test]
fn axis_distance_uses_reference_axes_through_scale_shear_and_reflection() {
    let mut scene = Scene::empty();
    let parent = scene.add_object("Parent", ObjectData::Empty { size: 1.0 });
    let a = scene.add_object("Guide", ObjectData::Empty { size: 1.0 });
    let b = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    scene.set_parent(a, Some(parent)).unwrap();
    scene.set_parent(b, Some(a)).unwrap();
    scene.object_mut(parent).unwrap().rotation.z = 51.0;
    scene.object_mut(parent).unwrap().scale = Vec3::new(2.0, 0.25, 1.5);
    let reference = scene.object_mut(a).unwrap();
    reference.rotation.z = -28.0;
    reference.location = Vec3::new(1.0, 3.0, -2.0);
    reference.scale = Vec3::new(0.75, -1.5, 0.6);
    scene.object_mut(b).unwrap().location = Vec3::new(-0.125, 0.5, 2.0);
    for (axis, want) in [(0, -0.125), (1, 0.5), (2, 2.0)] {
        let driver = measure(point(a, None), point(b, None), axis);
        driver.check().unwrap();
        assert!((driver.evaluate(&scene, 1.0).unwrap() - want).abs() < 1e-5);
    }
    let mut driver = measure(point(a, None), point(b, None), 1);
    scene.object_mut(b).unwrap().location.y = -0.5;
    assert!((driver.evaluate(&scene, 1.0).unwrap() + 0.5).abs() < 1e-5);
    scene.object_mut(a).unwrap().scale.x = 0.0;
    assert!(driver.evaluate(&scene, 1.0).is_err());
    scene.object_mut(a).unwrap().scale.x = 1.0;
    let source = &mut driver.variables.first_mut().unwrap().source;
    assert_eq!(source.objects(), vec![a, b]);
    source.forget(&[a]);
    assert_eq!(source.objects(), vec![b]);
    assert!(driver.evaluate(&scene, 1.0).is_err());
    let invalid = measure(point(a, None), point(b, None), 3);
    assert!(invalid.check().is_err());
    assert!(invalid.evaluate(&scene, 1.0).is_err());
}

#[test]
fn axis_distance_reads_solved_heads_in_the_rig_axes() {
    let mut scene = Scene::empty();
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 0.25 });
    scene.object_mut(goal).unwrap().location = Vec3::new(2.0, -0.25, 4.0);
    let mut root = Bone::new("Root", Vec3::Y, Vec3::Y + Vec3::X);
    root.pose.rotation.z = 35.0;
    root.roll = 70.0;
    let mut tip = Bone::new("Tip", Vec3::ZERO, Vec3::Y);
    tip.constraints.push(Constraint::new(ConstraintKind::CopyLocation {
        target: Some(point(goal, None)),
        axes: [true; 3],
        invert: [false; 3],
        offset: false,
        owner_space: Default::default(),
        target_space: Default::default(),
    }));
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![root, tip] }));
    let driver = measure(point(rig, Some("Root")), point(rig, Some("Tip")), 1);
    assert!((driver.evaluate(&scene, 1.0).unwrap() + 1.25).abs() < 1e-5);
    scene.object_mut(goal).unwrap().location.y = 1.125;
    assert!((driver.evaluate(&scene, 1.0).unwrap() - 0.125).abs() < 1e-5);
    let outside = measure(point(rig, Some("Root")), point(goal, None), 1);
    assert!((outside.evaluate(&scene, 1.0).unwrap() - 0.125).abs() < 1e-5);
    let missing = measure(point(rig, Some("Absent")), point(goal, None), 1);
    assert!(missing.evaluate(&scene, 1.0).is_err());
}

#[test]
fn axis_distance_retains_a_short_span_far_from_the_origin() {
    let mut scene = Scene::empty();
    let tip = Bone::new("Tip", Vec3::X * 0.002, Vec3::Y);
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![tip] }));
    scene.object_mut(rig).unwrap().location = Vec3::X * 100_000.0;
    let driver = measure(point(rig, None), point(rig, Some("Tip")), 0);
    assert!((driver.evaluate(&scene, 1.0).unwrap() - 0.002).abs() < 1e-7);
}
