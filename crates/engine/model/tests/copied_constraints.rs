//! A Child Of whose target is copied with its owner takes the copies' offset once, on the axes
//! it follows and on those it leaves to the owner.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, target_world};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{ObjectData, Scene};

#[test]
fn a_child_of_with_axes_off_takes_the_offset_of_the_copies_once() {
    let offset = Vec3::new(3.0, -1.0, 0.5);
    for location in [[true; 3], [false, true, true], [true, false, false], [false; 3]] {
        for turns in [[true; 3], [false, false, true]] {
            let mut scene = Scene::empty();
            let add = |scene: &mut Scene, name: &str, at: Vec3| {
                let id = scene.add_object(name, ObjectData::Empty { size: 1.0 });
                scene.object_mut(id).unwrap().location = at;
                id
            };
            let goal = add(&mut scene, "Goal", Vec3::new(2.0, 1.0, 0.0));
            scene.object_mut(goal).unwrap().rotation = Vec3::new(0.0, 0.0, 90.0);
            scene.object_mut(goal).unwrap().scale = Vec3::new(2.0, 1.0, 1.0);
            let owner = add(&mut scene, "Owner", Vec3::new(1.0, 0.0, 0.0));
            let target = Target { object: goal, bone: None };
            let world = target_world(&scene, &target).unwrap();
            let mut kind = ConstraintKind::ChildOf { target: Some(target), inverse: world.inverse(), location, rotation: turns, scale: [true; 3] };
            scene.object_mut(owner).unwrap().constraints.push(Constraint::new(kind.clone()));

            let second_goal = add(&mut scene, "Goal", Vec3::new(2.0, 1.0, 0.0) + offset);
            scene.object_mut(second_goal).unwrap().rotation = Vec3::new(0.0, 0.0, 90.0);
            scene.object_mut(second_goal).unwrap().scale = Vec3::new(2.0, 1.0, 1.0);
            let second = add(&mut scene, "Owner", Vec3::new(1.0, 0.0, 0.0) + offset);
            kind.absorb_copied_offset(world, offset);
            kind.retarget_copies(&BTreeMap::from([(goal, second_goal), (owner, second)]));
            scene.object_mut(second).unwrap().constraints.push(Constraint::new(kind));

            for further in [Vec3::ZERO, Vec3::new(0.5, 4.0, -2.0)] {
                for goal in [goal, second_goal] {
                    scene.object_mut(goal).unwrap().location += further;
                }
                let wanted = Mat4::from_translation(offset) * scene.world_matrix(owner).unwrap();
                let copy = scene.world_matrix(second).unwrap();
                assert!(copy.abs_diff_eq(wanted, 1e-4), "location {location:?}, rotation {turns:?}, both {further} on: {copy} is not {wanted}");
            }
        }
    }
}
