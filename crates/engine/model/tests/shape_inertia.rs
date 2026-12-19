//! Shape-space follow-through and its interaction with skinning.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use kition_scene_model::armature::{ArmatureDeform, pose_shape_offsets};
use kition_scene_model::drivers::Driver;
use kition_scene_model::glam::Vec3;
use kition_scene_model::vertex_data::{ShapeKey, VertexGroup};
use kition_scene_model::{Armature, Bone, Channel, Id, Interpolation, Keyframe, Modifier, ModifierKind, ObjectData, Primitive, Property, Scene};

fn motion(interpolation: Interpolation) -> (Scene, Id) {
    let mut scene = Scene::empty();
    scene.animation.timeline.fps = 30.0;
    scene.animation.timeline.start = 1;
    let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
    let n = mesh.positions.len();
    mesh.shape_keys.push(ShapeKey { name: "Lift".into(), value: 0.0, offsets: vec![Vec3::Z; n] });
    let mut weights = vec![1.0; n];
    weights[0] = 0.0;
    weights[1] = 0.25;
    mesh.groups.push(VertexGroup { name: "Tips".into(), weights });
    let id = scene.add_object("Fin", ObjectData::Mesh(mesh));
    let kind = ModifierKind::Inertia { factor: 1.0, frequency: 3.0, damping: 1.0, vertex_group: Some("Tips".into()), invert_vertex_group: false };
    scene.object_mut(id).unwrap().modifiers.push(Modifier::new(kind));
    scene.animation.channels.push(Channel {
        target: id,
        property: Property::ShapeKey,
        index: 0,
        path: "Lift".into(),
        driver: None,
        modifiers: vec![],
        keys: vec![Keyframe { frame: 1.0, value: 0.0, interpolation }, Keyframe { frame: 6.5, value: 1.0, interpolation: Interpolation::Bezier }],
    });
    (scene, id)
}

fn lift(scene: &mut Scene, id: Id, frame: f32) -> Vec<f32> {
    scene.go_to_frame(frame);
    let object = scene.object(id).unwrap();
    let mesh = object.evaluated_mesh(scene).unwrap();
    mesh.positions.iter().zip(&object.mesh().unwrap().positions).map(|(p, q)| p.z - q.z).collect()
}

#[test]
fn shape_inertia_ramp_at_a_subframe_and_masks() {
    let (mut scene, id) = motion(Interpolation::Linear);
    // A critically damped spring driven by a ramp v*t has position
    // v * (t - 2/w + (t + 2/w) exp(-w*t)).
    let w = std::f32::consts::TAU * 3.0 / 30.0;
    let t = 2.75;
    let x = (t - 2.0 / w + (t + 2.0 / w) * (-w * t).exp()) / 5.5;
    let actual = lift(&mut scene, id, 3.75);
    assert!((actual[0] - 0.5).abs() < 1e-6);
    assert!((actual[1] - (0.375 + 0.25 * x)).abs() < 1e-6);
    assert!((actual[2] - x).abs() < 1e-6);
    lift(&mut scene, id, 30.0);
    assert_eq!(lift(&mut scene, id, 3.75), actual);
    let kind = &mut scene.object_mut(id).unwrap().modifiers[0].kind;
    if let ModifierKind::Inertia { invert_vertex_group, .. } = kind {
        *invert_vertex_group = true;
    }
    let opposite = lift(&mut scene, id, 3.75);
    assert!((opposite[0] - x).abs() < 1e-6);
    assert!((opposite[1] - (0.125 + 0.75 * x)).abs() < 1e-6);
    assert!((opposite[2] - 0.5).abs() < 1e-6);
}

#[test]
fn shape_inertia_step_holds_then_catches_up_and_invalidates_the_cache() {
    let (mut scene, id) = motion(Interpolation::Constant);
    assert!(lift(&mut scene, id, 6.5)[2].abs() < 1e-6);
    let cache = |s: &Scene| s.object(id).unwrap().evaluation_key(s);
    let step = cache(&scene);
    let x = lift(&mut scene, id, 7.5)[2];
    let w = std::f32::consts::TAU * 3.0 / 30.0;
    assert!((x - (1.0 - (1.0 + w) * (-w).exp())).abs() < 1e-6);
    let hold = cache(&scene);
    assert_ne!(step, hold);
    scene.animation.timeline.fps = 60.0;
    assert_ne!(cache(&scene), hold);
    assert!((lift(&mut scene, id, 8.5)[2] - x).abs() < 1e-6);
    let before = cache(&scene);
    scene.animation.channels[0].keys[0].value = 1.0;
    assert_ne!(cache(&scene), before);
    assert!((lift(&mut scene, id, 8.5)[2] - 1.0).abs() < 1e-6);
    scene.animation.channels[0].keys[0].value = 0.0;
    scene.animation.timeline.start = 7;
    assert!((lift(&mut scene, id, 8.5)[2] - 1.0).abs() < 1e-6);
}

#[test]
fn shape_inertia_curves_exclude_drivers_and_keep_pose_capture_exact() {
    let (mut scene, id) = motion(Interpolation::Bezier);
    let mut driven = scene.animation.channels[0].clone();
    driven.path = "Width".into();
    // A driver's keys remap its input. Read its second key even at frame 4.
    driven.driver = Some(Driver { expression: "6.5".into(), ..Driver::default() });
    scene.animation.channels.push(driven);
    let mesh = scene.object_mut(id).unwrap().mesh_mut().unwrap();
    let n = mesh.positions.len();
    mesh.shape_keys.push(ShapeKey { name: "Width".into(), value: 0.0, offsets: vec![Vec3::X; n] });
    mesh.groups.push(VertexGroup { name: "Bone".into(), weights: vec![1.0; n] });
    let positions = lift(&mut scene, id, 4.0);
    assert!(positions[2] > 0.0 && positions[2] < positions[0]);
    let object = scene.object(id).unwrap();
    let p = object.evaluated_mesh(&scene).unwrap().positions[2];
    assert!((p.x - object.mesh().unwrap().positions[2].x - 1.0).abs() < 1e-6);
    let mut bone = Bone::new("Bone", Vec3::ZERO, Vec3::Y);
    bone.pose.rotation.x = 45.0;
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![bone] }));
    scene.object_mut(id).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: true,
        deform: ArmatureDeform::default(),
    }));
    let object = scene.object(id).unwrap();
    let mut sculpt = object.evaluated_mesh(&scene).unwrap();
    sculpt.positions[1] += Vec3::Y * 0.2;
    let offsets = pose_shape_offsets(object, &scene, &sculpt).unwrap();
    assert!(offsets[2].length() < 1e-5);
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys.push(ShapeKey { name: "Correction".into(), value: 1.0, offsets });
    let out = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
    for (actual, expected) in out.positions.iter().zip(sculpt.positions) {
        assert!(actual.distance(expected) < 1e-5);
    }
}
