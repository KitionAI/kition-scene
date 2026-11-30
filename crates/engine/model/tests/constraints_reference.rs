//! IK constraints against reference poses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, bone_matrices};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Armature, Bone, Id, ObjectData, Scene};

fn empty(scene: &mut Scene, name: &str, location: Vec3, rotation: Vec3) -> Id {
    let id = scene.add_object(name, ObjectData::Empty { size: 1.0 });
    let object = scene.object_mut(id).unwrap();
    object.location = location;
    object.rotation = rotation;
    id
}

fn on(object: Id) -> Option<Target> {
    Some(Target { object, bone: None })
}

/// An IK chain (bones head → tail, connected when they meet) with an IK on the last bone; the
/// heads after solving.
fn ik_heads(bones: &[([f32; 3], [f32; 3])], goal: [f32; 3], pole: Option<([f32; 3], f32)>) -> Vec<Vec3> {
    let mut scene = Scene::empty();
    let target = empty(&mut scene, "Goal", Vec3::from(goal), Vec3::ZERO);
    let pole = pole.map(|(at, angle)| (empty(&mut scene, "Pole", Vec3::from(at), Vec3::ZERO), angle));
    let mut list: Vec<Bone> = Vec::new();
    for (index, (head, tail)) in bones.iter().enumerate() {
        let mut bone = Bone::new(format!("B{index}"), Vec3::from(*head), Vec3::from(*tail));
        if let Some(previous) = list.last() {
            bone.parent = Some(previous.name.clone());
            bone.connected = previous.tail.distance(bone.head) < 1e-6;
        }
        list.push(bone);
    }
    list.last_mut().unwrap().constraints.push(Constraint::new(ConstraintKind::Ik {
        target: on(target),
        pole: pole.map(|(id, _)| Target { object: id, bone: None }),
        pole_angle: pole.map_or(0.0, |(_, angle)| angle),
        chain: 0,
        iterations: 500,
    }));
    let names: Vec<String> = list.iter().map(|bone| bone.name.clone()).collect();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: list }));
    let posed = bone_matrices(&scene, rig, 0);
    names.iter().map(|name| posed[name].transform_point3(Vec3::ZERO)).collect()
}

fn close(found: &[Vec3], expected: &[[f32; 3]], tolerance: f32, label: &str) {
    for (got, want) in found.iter().zip(expected) {
        assert!(got.distance(Vec3::from(*want)) <= tolerance, "{label}: {got} against {want:?}");
    }
}

#[test]
fn ik_lands_where_the_reference_does() {
    let two = [([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 0.0, 1.0], [0.0, 0.2, 2.0])];
    let straight = [([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 0.0, 1.0], [0.0, 0.0, 2.0])];
    let three = [([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 0.0, 1.0], [0.0, 0.3, 1.8]), ([0.0, 0.3, 1.8], [0.0, 0.2, 2.6])];
    // The bend keeps the rest pose's side.
    close(&ik_heads(&two, [0.0, 0.6, 1.4], None), &[[0.0, 0.0, 0.0], [0.0, -0.3146, 0.9492]], 1e-3, "bent");
    // A straight chain bends in the plane of the target, away from it.
    close(&ik_heads(&straight, [0.3, 0.4, 1.2], None), &[[0.0, 0.0, 0.0], [-0.2708, -0.3611, 0.8923]], 1e-3, "straight");
    close(&ik_heads(&two, [1.5, 0.5, 0.5], None), &[[0.0, 0.0, 0.0], [0.6553, -0.0111, 0.7553]], 0.04, "sideways");
    // The pole turns the chain about the root–goal line.
    close(&ik_heads(&two, [0.0, 0.6, 1.4], Some(([2.0, 0.0, 1.0], 0.0))), &[[0.0, 0.0, 0.0], [-0.1281, -0.3032, 0.9443]], 1e-3, "pole 0°");
    close(
        &ik_heads(&two, [0.0, 0.6, 1.4], Some(([2.0, 0.0, 1.0], -std::f32::consts::FRAC_PI_2))),
        &[[0.0, 0.0, 0.0], [-0.6506, 0.4126, 0.6375]],
        1e-3,
        "pole −90°",
    );
    // Out of reach: straight at the goal.
    close(&ik_heads(&two, [0.0, 3.0, 3.0], None), &[[0.0, 0.0, 0.0], [0.0, 0.705, 0.7092]], 0.01, "unreachable");
    // Three bones share the bend as the reference poses do.
    close(&ik_heads(&three, [0.5, 0.5, 1.5], None), &[[0.0, 0.0, 0.0], [-0.1829, 0.2311, 0.9556], [0.0126, 1.0394, 1.1515]], 0.05, "three");
    close(&ik_heads(&three, [0.0, 0.8, 1.6], None), &[[0.0, 0.0, 0.0], [0.0, 0.16, 0.9871], [0.0, 0.9976, 0.8184]], 0.05, "three, planar");
    close(&ik_heads(&three, [-0.4, 0.2, 2.2], None), &[[0.0, 0.0, 0.0], [0.0276, 0.1167, 0.9928], [-0.1262, 0.682, 1.6147]], 0.05, "three, behind");
}
