//! Driver motion curves and armatures below animated parents.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use kition_scene_model::{
    Armature, Bone, ObjectData, Scene,
    armature::armature_mut,
    constraints::{Constraint, ConstraintKind, Target, bone_matrices},
    expression::{parse, valid_name},
    glam::Vec3,
};
use std::collections::BTreeMap;

#[test]
fn motion_curve_windows_and_fractional_frames() {
    let arc = parse("flightArc(frame,2,8,4) + flightArc(frame,8,12,-2)").unwrap();
    let pulse = parse("smoothPulse(frame,2,3,9)").unwrap();
    for (frame, height) in [(1., 0.), (2., 0.), (3.5, 3.), (5., 4.), (6.5, 3.), (8., 0.), (10., -2.), (12., 0.), (13., 0.)] {
        assert_eq!(arc.eval(&BTreeMap::from([("frame".into(), frame)])).unwrap(), height);
    }
    for (frame, weight) in [(1., 0.), (2., 0.), (2.25, 0.15625), (2.5, 0.5), (3., 1.), (6., 0.5), (9., 0.), (10., 0.)] {
        assert_eq!(pulse.eval(&BTreeMap::from([("frame".into(), frame)])).unwrap(), weight);
    }
    for name in ["flightArc", "smoothPulse"] {
        assert!(valid_name(name));
        let expr = parse(&format!("{name} + {name}(1,0,2,3)")).unwrap();
        assert_eq!(expr.names(), vec![name]);
        assert_eq!(expr.eval(&BTreeMap::from([(name.into(), 2.)])).unwrap(), if name == "flightArc" { 5. } else { 2.5 });
    }
}

#[test]
fn motion_curve_invalid_intervals_are_errors_even_outside_window() {
    for bad in ["flightArc(1,2,3)", "smoothPulse(1,2,3,4,5)"] {
        assert!(parse(bad).is_err());
    }
    for bad in ["flightArc(0,2,2,1)", "flightArc(4,2,1,1)", "smoothPulse(0,1,1,2)", "smoothPulse(4,1,2,2)", "smoothPulse(0,1,3,2)"] {
        assert!(parse(bad).unwrap().eval(&BTreeMap::new()).is_err());
    }
    let expr = parse("flightArc(0,1,2,h)").unwrap();
    assert!(expr.eval(&BTreeMap::from([("h".into(), f64::NAN)])).is_err());
}

#[test]
fn scaled_parent_keeps_contact_and_bend_in_rig_space() {
    let mut scene = Scene::empty();
    let root = scene.add_object("Carrier", ObjectData::Empty { size: 0.1 });
    let pitch = scene.add_object("Pivot", ObjectData::Empty { size: 0.1 });
    scene.object_mut(pitch).unwrap().parent = Some(root);
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 0.1 });
    let pole = scene.add_object("Pole", ObjectData::Empty { size: 0.1 });
    let target = Vec3::new(0.0, 0.14, 0.04);
    scene.object_mut(goal).unwrap().location = target;
    scene.object_mut(pole).unwrap().location = Vec3::new(0.13, -0.02, 0.01);
    let upper = Bone::new("Upper", Vec3::ZERO, Vec3::Y * 0.12);
    let mut lower = Bone::new("Lower", Vec3::Y * 0.12, Vec3::Y * 0.24);
    lower.connected = true;
    lower.parent = Some("Upper".into());
    lower.constraints.push(Constraint::new(ConstraintKind::Ik {
        target: Some(Target { object: goal, bone: None }),
        pole: Some(Target { object: pole, bone: None }),
        pole_angle: 0.,
        chain: 2,
        iterations: 50,
    }));
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![upper, lower] }));
    for id in [goal, pole, rig] {
        scene.object_mut(id).unwrap().parent = Some(pitch);
    }
    for influence in [0.5, 1.0] {
        armature_mut(&mut scene, rig).unwrap().bones[1].constraints[0].influence = influence;
        scene.object_mut(root).unwrap().location = Vec3::ZERO;
        scene.object_mut(root).unwrap().scale = Vec3::ONE;
        scene.object_mut(pitch).unwrap().rotation = Vec3::ZERO;
        let rest = bone_matrices(&scene, rig, 0);
        for scale in [0.8, 0.93, 1.2, -1.0] {
            scene.object_mut(root).unwrap().scale = Vec3::new(1., 1., scale);
            scene.object_mut(root).unwrap().location = Vec3::new(0., -13., 0.18);
            scene.object_mut(pitch).unwrap().rotation = Vec3::new(23., 0., 0.);
            let pose = bone_matrices(&scene, rig, 0);
            for name in ["Upper", "Lower"] {
                assert!(rest[name].abs_diff_eq(pose[name], 2e-5), "{name} at {scale} and {influence}");
            }
            assert!(pose["Upper"].transform_point3(Vec3::Y * 0.12).distance(pose["Lower"].w_axis.truncate()) < 1e-6);
            if influence == 1.0 {
                assert!(pose["Lower"].transform_point3(Vec3::Y * 0.12).distance(target) < 2e-6);
            }
        }
    }
}
