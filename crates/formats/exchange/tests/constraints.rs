//! Constraints are baked into glTF: a camera
//! tracking a keyed empty comes back from our own file following it, frame by frame.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, TrackAxis, UpAxis};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{ObjectData, Property, Scene};

fn world(scene: &Scene, name: &str, frame: f32) -> Mat4 {
    let at = scene.at_frame(frame);
    at.world_matrix(at.object_named(name).unwrap().id).unwrap()
}

#[test]
fn a_tracking_camera_is_baked_into_its_animation() {
    let mut scene = Scene::starter();
    let camera = scene.object_named("Camera").unwrap().id;
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    scene.insert_key(goal, Property::Location, 1.0).unwrap();
    scene.object_mut(goal).unwrap().location = Vec3::new(3.0, 2.0, 1.0);
    scene.insert_key(goal, Property::Location, 21.0).unwrap();
    scene.go_to_frame(1.0);
    scene.object_mut(camera).unwrap().constraints.push(Constraint::new(ConstraintKind::TrackTo {
        target: Some(Target { object: goal, bone: None }),
        track_axis: TrackAxis::NegZ,
        up_axis: UpAxis::Y,
    }));
    scene.validate().unwrap();
    // The camera only turns because of its constraint: its own rotation is not keyed.
    assert!(!world(&scene, "Camera", 1.0).abs_diff_eq(world(&scene, "Camera", 21.0), 1e-3));

    let bytes = export(&scene, Format::Glb, None).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    for frame in [1.0, 6.0, 11.0, 21.0] {
        let (ours, theirs) = (world(&scene, "Camera", frame), world(&back, "Camera", frame));
        assert!(ours.abs_diff_eq(theirs, 2e-3), "frame {frame}:\n{ours:?}\n{theirs:?}");
    }
    // The baked copy has no constraint of its own.
    assert!(back.object_named("Camera").unwrap().constraints.is_empty());
}

/// The keys of an object that is not written, and that nothing written follows, do not count. What
/// the camera follows does, written or not.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_what_follows_moving() {
    let mut scene = Scene::starter();
    let camera = scene.object_named("Camera").unwrap().id;
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    let other = scene.add_object("Other", ObjectData::Empty { size: 1.0 });
    for (id, frame) in [(goal, 1.0_f32), (goal, 21.0), (other, 1.0), (other, 200_000.0)] {
        scene.object_mut(id).unwrap().location = Vec3::new(frame.min(3.0), 2.0, 1.0);
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    scene.go_to_frame(1.0);
    scene.object_mut(camera).unwrap().constraints.push(Constraint::new(ConstraintKind::TrackTo {
        target: Some(Target { object: goal, bone: None }),
        track_axis: TrackAxis::NegZ,
        up_axis: UpAxis::Y,
    }));
    // Turned off, or without influence, a constraint follows nothing.
    for (enabled, influence) in [(false, 1.0), (true, 0.0)] {
        let kind = ConstraintKind::DampedTrack { target: Some(Target { object: other, bone: None }), track_axis: TrackAxis::Y };
        scene.object_mut(camera).unwrap().constraints.push(Constraint { enabled, influence, ..Constraint::new(kind) });
    }
    assert_eq!(scene.with_followed(&[camera]).into_iter().collect::<Vec<_>>(), [camera, goal]);
    let bytes = export(&scene, Format::Glb, Some(&[camera])).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    for frame in [1.0, 11.0, 21.0] {
        let (ours, theirs) = (world(&scene, "Camera", frame), world(&back, "Camera", frame));
        assert!(ours.abs_diff_eq(theirs, 2e-3), "frame {frame}:\n{ours:?}\n{theirs:?}");
    }
    assert!(export(&scene, Format::Glb, None).is_err());
}

/// The frames of a simulation count only for what follows a body in it: a camera that tracks a goal
/// standing still, with keys far from them, is written, and so is the body.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_keys_far_from_a_simulation_moving() {
    use kition_scene_model::glam::Quat;
    use kition_scene_model::physics::{Baked, BodyTrack, PhysicsCache};
    let mut scene = Scene::starter();
    let camera = scene.object_named("Camera").unwrap().id;
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    let body = scene.add_object("Body", ObjectData::Empty { size: 1.0 });
    for (frame, x) in [(200_000.0, 1.0), (200_010.0, 2.0)] {
        scene.object_mut(camera).unwrap().location.x = x;
        scene.insert_key(camera, Property::Location, frame).unwrap();
    }
    scene.object_mut(camera).unwrap().constraints.push(Constraint::new(ConstraintKind::TrackTo {
        target: Some(Target { object: goal, bone: None }),
        track_axis: TrackAxis::NegZ,
        up_axis: UpAxis::Y,
    }));
    let frames: Vec<_> = (0..11).map(|step| (Vec3::new(step as f32, 3.0, 0.0), Quat::IDENTITY)).collect();
    let bodies = [(body, BodyTrack { scale: Vec3::ONE, frames })].into_iter().collect();
    let baked = Baked { start: 1, frames: 11, bodies, ..Baked::default() };
    scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
    let bytes = export(&scene, Format::Glb, None).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    for (name, from) in [("Camera", 200_000.0), ("Body", 1.0)] {
        for step in [0.0, 5.0, 10.0] {
            let (ours, theirs) = (world(&scene, name, from + step), world(&back, name, from + step));
            assert!(ours.abs_diff_eq(theirs, 1e-2), "{name} at {}:\n{ours:?}\n{theirs:?}", from + step);
        }
    }
}

/// So do bones that no keyed object moves: they are written over the frames of what is written.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_driven_bones_moving() {
    use kition_scene_model::animation::Channel;
    use kition_scene_model::drivers::Driver;
    use kition_scene_model::{Armature, Bone, Modifier, ModifierKind, Primitive};
    let mut scene = Scene::empty();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![Bone::new("Bone", Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0))] }));
    let mesh = Primitive::Cylinder { vertices: 8, radius: 0.2, depth: 2.0, fill: kition_scene_model::Fill::Ngon }.build().unwrap();
    let column = scene.add_object("Column", ObjectData::mesh(mesh));
    scene.object_mut(column).unwrap().location = Vec3::new(0.0, 0.0, 1.0);
    kition_scene_model::armature::bind(&mut scene, column, rig, true).unwrap();
    scene.object_mut(column).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    let other = scene.add_object("Other", ObjectData::Empty { size: 1.0 });
    for (id, frame) in [(goal, 1.0_f32), (goal, 21.0), (other, 1.0), (other, 200_000.0)] {
        scene.object_mut(id).unwrap().location = Vec3::new(frame.min(3.0), 2.0, 1.0);
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    scene.animation.channels.push(Channel {
        target: rig,
        property: Property::BoneLocation,
        index: 0,
        path: "Bone".into(),
        keys: vec![],
        driver: Some(Driver { expression: "frame * 0.1".into(), ..Driver::default() }),
        modifiers: vec![],
    });
    scene.go_to_frame(1.0);
    let bytes = export(&scene, Format::Glb, Some(&[rig, column, goal])).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    let least = |scene: &Scene, frame: f32| {
        let at = scene.at_frame(frame);
        let object = at.object_named("Column").unwrap();
        let world = at.world_matrix(object.id).unwrap();
        object.evaluated_mesh(&at).unwrap().positions.iter().map(|point| world.transform_point3(*point).x).fold(f32::MAX, f32::min)
    };
    for frame in [1.0, 11.0, 21.0] {
        let (ours, theirs) = (least(&scene, frame), least(&back, frame));
        assert!((ours - theirs).abs() < 2e-3, "frame {frame}: {ours} and {theirs}");
    }
    assert!((least(&scene, 21.0) - least(&scene, 1.0)).abs() > 1.0);
}

#[test]
fn a_constrained_bone_is_baked_into_the_skin_animation() {
    use kition_scene_model::{Armature, Bone, Modifier, ModifierKind, Primitive};
    let mut scene = Scene::empty();
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    scene.object_mut(goal).unwrap().location = Vec3::new(0.0, 1.0, 3.0);
    scene.insert_key(goal, Property::Location, 1.0).unwrap();
    scene.object_mut(goal).unwrap().location = Vec3::new(2.0, -1.0, 2.0);
    scene.insert_key(goal, Property::Location, 11.0).unwrap();
    scene.go_to_frame(1.0);
    let mut lower = Bone::new("Lower", Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0));
    lower.roll = 0.0;
    let mut upper = Bone::new("Upper", Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 2.0));
    upper.parent = Some("Lower".into());
    upper.connected = true;
    upper
        .constraints
        .push(Constraint::new(ConstraintKind::DampedTrack { target: Some(Target { object: goal, bone: None }), track_axis: TrackAxis::Y }));
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![lower, upper] }));
    let mesh = Primitive::Cylinder { vertices: 8, radius: 0.2, depth: 2.0, fill: kition_scene_model::Fill::Ngon }.build().unwrap();
    let column = scene.add_object("Column", ObjectData::mesh(mesh));
    scene.object_mut(column).unwrap().location = Vec3::new(0.0, 0.0, 1.0);
    kition_scene_model::armature::bind(&mut scene, column, rig, true).unwrap();
    scene.object_mut(column).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    scene.validate().unwrap();

    let posed = |scene: &Scene, frame: f32| -> Vec<Vec3> {
        let at = scene.at_frame(frame);
        let object = at.object_named("Column").unwrap();
        let world = at.world_matrix(object.id).unwrap();
        object.evaluated_mesh(&at).unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect()
    };
    let bytes = export(&scene, Format::Glb, None).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    for frame in [1.0, 6.0, 11.0] {
        let (ours, theirs) = (posed(&scene, frame), posed(&back, frame));
        // Vertices may come back in another order: each must have a baked twin.
        let worst = ours.iter().map(|point| theirs.iter().map(|other| point.distance(*other)).fold(f32::MAX, f32::min)).fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "frame {frame}: a vertex is {worst} m from the baked one");
    }
    // The bone really moved with its target.
    assert!(posed(&scene, 1.0).iter().zip(posed(&scene, 11.0)).any(|(a, b)| a.distance(b) > 0.1));
}

/// Constraints that are turned off, or without influence, move nothing: what has them is not sampled
/// over the frames of the others, however many those are.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_what_a_constraint_turned_off_holds() {
    use kition_scene_model::{Armature, Bone, Modifier, ModifierKind, Primitive};
    let mut scene = Scene::empty();
    let mesh = Primitive::Cylinder { vertices: 8, radius: 0.2, depth: 2.0, fill: kition_scene_model::Fill::Ngon }.build().unwrap();
    let column = scene.add_object("Column", ObjectData::mesh(mesh.clone()));
    let far = scene.add_object("Far", ObjectData::mesh(mesh));
    let off = |enabled, influence| {
        let kind = ConstraintKind::DampedTrack { target: Some(Target { object: far, bone: None }), track_axis: TrackAxis::Y };
        Constraint { enabled, influence, ..Constraint::new(kind) }
    };
    let mut bone = Bone::new("Bone", Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0));
    bone.constraints.extend([off(false, 1.0), off(true, 0.0)]);
    scene.object_mut(column).unwrap().constraints.push(off(false, 1.0));
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![bone] }));
    kition_scene_model::armature::bind(&mut scene, column, rig, true).unwrap();
    scene.object_mut(column).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    for frame in [1.0, 200_000.0_f32] {
        scene.object_mut(far).unwrap().location.x = frame.min(5.0);
        scene.insert_key(far, Property::Location, frame).unwrap();
    }
    for key in scene.animation.channels.iter_mut().flat_map(|channel| &mut channel.keys) {
        key.interpolation = kition_scene_model::Interpolation::Constant;
    }
    scene.go_to_frame(1.0);
    let bytes = export(&scene, Format::Glb, None).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, Format::Glb).unwrap()).unwrap();
    for frame in [1.0, 200_000.0] {
        assert!((world(&back, "Far", frame).w_axis.x - frame.min(5.0)).abs() < 1e-3, "frame {frame}");
    }
}
