//! Results computed in the right space, once (found by the independent
//! reading of the write commands): a world offset or turn goes through the parent's frame (the parent's
//! world times the parent inverse), never through the object's own constraints; parenting and
//! clearing a parent keep the object where its own fields and its parents put it; Apply
//! Constraint bakes one constraint, once; a child of a scaled parent is scaled once; the promo
//! moves (hop, gather) plan in the world and key the parent's space; extrude adds `offset` to
//! the move along the normal on every path; a key's frame in tweak mode is the strip's action
//! frame for every key command; dynamic topology never runs on a mesh with multiresolution
//! levels.
//!
//! Cases `regressions/issue-parent-frame`, `issue-reparent-keeps-world`,
//! `issue-clear-parent-own-constraints`, `issue-apply-constraint-once`, `issue-constraint-influence-shear`,
//! `issue-scale-selected-children`, `issue-promo-parent-space`, `issue-extrude-offset`,
//! `issue-interpolation-tweak-frame`, `issue-dyntopo-multires-levels`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{Interpolation, Property, multires};
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn new_doc() -> SceneDocument {
    SceneDocument::create("World.kscene", 320, 180).unwrap()
}

fn id_of(doc: &SceneDocument, name: &str) -> u32 {
    doc.scene().object_named(name).unwrap_or_else(|| panic!("no {name}")).id
}

fn world(doc: &SceneDocument, name: &str) -> Mat4 {
    doc.scene().world_matrix(id_of(doc, name)).unwrap()
}

fn world_at(doc: &SceneDocument, name: &str) -> Vec3 {
    world(doc, name).transform_point3(Vec3::ZERO)
}

fn location(doc: &SceneDocument, name: &str) -> Vec3 {
    doc.scene().object_named(name).unwrap().location
}

fn rotation_degrees(doc: &SceneDocument, name: &str) -> Vec3 {
    doc.scene().object_named(name).unwrap().rotation
}

#[track_caller]
fn near(actual: Vec3, expected: [f32; 3], what: &str) {
    let expected = Vec3::from_array(expected);
    assert!((actual - expected).length() < 1e-4, "{what}: {actual} != {expected}");
}

// --- issue-parent-frame -----------------------------------------------------------------

/// Cube (no parent, at the origin) turned 90 degrees about Z by a Copy Rotation of `Turned`.
fn turned_by_a_constraint() -> SceneDocument {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Turned", "location": [0, 5, 0] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Turned"], "rotation": [0, 0, 90] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyRotation", "target": "Turned" }));
    // The constraint turns it: its X axis points along world Y.
    near(world(&doc, "Cube").transform_vector3(Vec3::X), [0.0, 1.0, 0.0], "constrained X axis");
    doc
}

#[test]
fn parent_frame_translate_ignores_the_own_constraints() {
    let mut doc = turned_by_a_constraint();
    run(&mut doc, "object.translate", json!({ "objects": ["Cube"], "offset": [1, 0, 0] }));
    // No parent: the parent frame is the identity, so location += [1, 0, 0]. (Through
    // world * local^-1 = Rz(90) the offset became Rz(-90) [1, 0, 0] = [0, -1, 0].)
    near(location(&doc, "Cube"), [1.0, 0.0, 0.0], "location");
}

#[test]
fn parent_frame_translate_turns_through_a_rotated_parent() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Pivot" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Pivot" }));
    run(&mut doc, "object.transform", json!({ "objects": ["Pivot"], "rotation": [0, 0, 90] }));
    run(&mut doc, "object.translate", json!({ "objects": ["Cube"], "offset": [1, 0, 0] }));
    // Parent frame Rz(90) (parent inverse identity): the local offset is Rz(-90) [1, 0, 0] =
    // [0, -1, 0], which the parent turns back to world [1, 0, 0].
    near(location(&doc, "Cube"), [0.0, -1.0, 0.0], "location");
    near(world_at(&doc, "Cube"), [1.0, 0.0, 0.0], "world");
}

#[test]
fn parent_frame_rotate_ignores_the_own_constraints() {
    let mut doc = turned_by_a_constraint();
    run(&mut doc, "object.rotate", json!({ "objects": ["Cube"], "axis": "x", "angle": 90 }));
    // No parent: the rotation fields become Rx(90) = [90, 0, 0] degrees. (Through Rz(90) the
    // axis became Rz(-90) X = -Y: [0, -90, 0].)
    near(rotation_degrees(&doc, "Cube"), [90.0, 0.0, 0.0], "rotation");
}

#[test]
fn parent_frame_look_at_ignores_the_own_constraints() {
    let mut doc = turned_by_a_constraint();
    run(&mut doc, "object.lookAt", json!({ "object": "Cube", "target": [0, -5, 0] }));
    // From the origin to [0, -5, 0]: the object's -Z axis (through its own fields, no parent)
    // points along world -Y. (Through Rz(90) it pointed along Rz(-90) (-Y) = -X.)
    let local = doc.scene().object_named("Cube").unwrap().local_matrix();
    near(local.transform_vector3(Vec3::NEG_Z), [0.0, -1.0, 0.0], "-Z axis");
    near(location(&doc, "Cube"), [0.0, 0.0, 0.0], "location");
}

#[test]
fn parent_frame_look_at_keeps_the_location_a_constraint_moves() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Spot", "location": [3, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Spot", "offset": true }));
    run(&mut doc, "object.lookAt", json!({ "object": "Cube", "target": [3, -5, 0] }));
    // Aimed from where it is seen ([3, 0, 0]) along -Y; its location field stays [0, 0, 0] (the
    // constraint adds the 3 m), so it is still seen at [3, 0, 0].
    near(location(&doc, "Cube"), [0.0, 0.0, 0.0], "location");
    near(world_at(&doc, "Cube"), [3.0, 0.0, 0.0], "world");
    near(world(&doc, "Cube").transform_vector3(Vec3::NEG_Z), [0.0, -1.0, 0.0], "-Z axis");
}

#[test]
fn parent_frame_camera_move_ignores_the_track_constraint() {
    let mut doc = new_doc();
    run(&mut doc, "object.transform", json!({ "objects": ["Camera"], "location": [0, -10, 0], "rotation": [0, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Camera", "kind": "trackTo", "target": "Cube" }));
    run(&mut doc, "camera.move", json!({ "preset": "pushIn", "target": "Cube", "start": 1, "duration": 10, "amount": 0.5 }));
    // A push in from [0, -10, 0] towards the cube at the origin stays on the Y axis: every
    // location key has x = 0 and z = 0 (no parent, so the keys are world places). Through
    // world * local^-1 (the Track To turn about the camera) they swung off the axis.
    let camera = id_of(&doc, "Camera");
    let channels: Vec<_> = doc
        .scene()
        .animation
        .channels
        .iter()
        .filter(|channel| channel.target == camera && channel.property == Property::Location && channel.index != 1)
        .collect();
    assert_eq!(channels.len(), 2, "x and z location channels");
    for channel in channels {
        for key in &channel.keys {
            assert!(key.value.abs() < 1e-3, "location[{}] at frame {} is {}", channel.index, key.frame, key.value);
        }
    }
}

// --- issue-camera-moving-parent -----------------------------------------------------------

#[test]
fn moving_camera_parent_follow_takes_the_motion_only_once() {
    let mut doc = new_doc();
    run(&mut doc, "object.transform", json!({ "objects": "Camera", "location": [0, -10, 0], "rotation": [90, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Camera"], "parent": "Cube" }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [4, 0, 0] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 11 }));
    run(&mut doc, "camera.move", json!({ "preset": "follow", "target": "Cube", "start": 1, "duration": 10, "smoothing": 0, "lead": 0 }));

    let mut back = SceneDocument::open("Follow.kscene", &doc.save_file(None).unwrap()).unwrap();
    for frame in [11, 6, 1] {
        run(&mut back, "frame.set", json!({ "frame": frame }));
        let offset = world_at(&back, "Camera") - world_at(&back, "Cube");
        near(offset, [0.0, -10.0, 0.0], "follow applied the parent motion twice");
    }
}

#[test]
fn moving_camera_parent_push_stays_on_axis_while_the_parent_turns() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Dolly" }));
    run(&mut doc, "object.transform", json!({ "objects": "Camera", "location": [0, -10, 0], "rotation": [90, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Camera"], "parent": "Dolly" }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Dolly", "properties": ["rotation"], "frame": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Dolly", "rotation": [0, 0, 90] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Dolly", "properties": ["rotation"], "frame": 11 }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    near(world_at(&doc, "Camera"), [10.0, 0.0, 0.0], "before the push");

    run(&mut doc, "camera.move", json!({ "preset": "pushIn", "target": [0, 0, 0], "start": 1, "duration": 10, "amount": 0.5 }));
    near(world_at(&doc, "Camera"), [0.0, -5.0, 0.0], "push turned with the parent");
    near(world(&doc, "Camera").transform_vector3(Vec3::NEG_Z), [0.0, 1.0, 0.0], "aim");
    run(&mut doc, "edit.undo", json!({}));
    near(world_at(&doc, "Camera"), [10.0, 0.0, 0.0], "undo");
    run(&mut doc, "edit.redo", json!({}));
    near(world_at(&doc, "Camera"), [0.0, -5.0, 0.0], "redo");
}

#[test]
fn moving_camera_parent_keys_are_part_of_the_bake() {
    let mut doc = new_doc();
    run(&mut doc, "object.parent", json!({ "objects": ["Camera"], "parent": "Cube" }));
    let parent = json!(format!("object:{}", id_of(&doc, "Cube")));
    let params = json!({ "preset": "orbit", "target": [0, 0, 0], "start": 1 });
    let under = doc.under("camera.move", &params).unwrap().unwrap();
    let fields = under.premises.iter().find(|p| p.id == parent).unwrap().fields.as_ref().unwrap();
    for field in ["animation", "nla"] {
        assert!(fields.iter().any(|name| name == field), "camera move missed parent {field}");
    }
}

// --- issue-reparent-keeps-world -----------------------------------------------------------

/// Cube parented to P1 at the origin, then P1 moved to [5, 0, 0]; Cube's location [1, 0, 0]:
/// Cube is seen at [6, 0, 0].
fn under_a_moved_parent() -> SceneDocument {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "P1" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "P2", "location": [0, 0, 2] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P1" }));
    run(&mut doc, "object.translate", json!({ "objects": ["P1"], "offset": [5, 0, 0] }));
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "before");
    doc
}

#[test]
fn duplicating_a_hierarchy_moves_each_copy_once() {
    for order in [["P2", "Cube", "P1"], ["P1", "Cube", "P2"]] {
        let mut doc = under_a_moved_parent();
        run(&mut doc, "object.parent", json!({ "objects": "P2", "parent": "Cube" }));
        let copies = run(&mut doc, "edit.duplicate", json!({ "objects": order, "offset": [0, 3, 0] }));
        assert_eq!(copies["objects"], json!(order.map(|name| id_of(&doc, &format!("{name}.001")))));
        let cube = doc.scene().object_named("Cube.001").unwrap();
        assert_eq!(cube.parent, Some(id_of(&doc, "P1.001")), "copy still follows the original parent");
        assert_eq!(doc.scene().object_named("P2.001").unwrap().parent, Some(cube.id));
        near(world_at(&doc, "Cube.001"), [6.0, 3.0, 0.0], "child");
        near(world_at(&doc, "P2.001"), [0.0, 3.0, 2.0], "grandchild");

        run(&mut doc, "edit.undo", json!({}));
        assert!(doc.scene().object_named("P1.001").is_none());
        run(&mut doc, "edit.redo", json!({}));
        let mut doc = doc.reopen("Family.kscene").unwrap();
        run(&mut doc, "object.translate", json!({ "objects": "P1.001", "offset": [2, 0, 0] }));
        near(world_at(&doc, "P2.001"), [2.0, 3.0, 2.0], "the whole copy moves");
        near(world_at(&doc, "P2"), [0.0, 0.0, 2.0], "the original stays");
    }

    let mut doc = under_a_moved_parent();
    run(&mut doc, "edit.duplicate", json!({ "objects": "Cube", "offset": [0, 3, 0] }));
    assert_eq!(doc.scene().object_named("Cube.001").unwrap().parent, Some(id_of(&doc, "P1")));
    near(world_at(&doc, "Cube.001"), [6.0, 3.0, 0.0], "parent outside the selection");
}

#[test]
fn duplicate_constraints_follow_the_copied_object_after_reopening() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [2, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Goal" }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Cube", "Goal"], "offset": [0, 3, 0] }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = doc.reopen("Follow.kscene").unwrap();
    run(&mut doc, "object.translate", json!({ "objects": "Goal.001", "offset": [4, 0, 0] }));
    near(world_at(&doc, "Cube.001"), [6.0, 3.0, 0.0], "copy still follows the original goal");
    near(world_at(&doc, "Cube"), [2.0, 0.0, 0.0], "original");
    run(&mut doc, "edit.duplicate", json!({ "objects": "Cube" }));
    run(&mut doc, "object.translate", json!({ "objects": "Goal", "offset": [0, 0, 1] }));
    near(world_at(&doc, "Cube.002"), [2.0, 0.0, 1.0], "unselected target");
}

#[test]
fn duplicate_constraints_keep_the_ik_goal_and_pole_with_their_rig() {
    let mut doc = new_doc();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [0, 0, 1] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Pole", "location": [1, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Rig", "bone": "Bone", "kind": "ik", "target": "Goal", "pole": "Pole", "chain": 1 }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Goal", "Rig", "Pole"] }));
    let rig = id_of(&doc, "Rig.001");
    let armature = kition_scene_model::armature::armature_of(doc.scene(), rig).unwrap();
    let targets = armature.bone("Bone").unwrap().constraints[0].kind.targets();
    assert_eq!(targets[0].object, id_of(&doc, "Goal.001"), "IK still reaches for the original goal");
    assert_eq!(targets[1].object, id_of(&doc, "Pole.001"));
    run(&mut doc, "object.transform", json!({ "objects": "Goal.001", "location": [0, 1, 0] }));
    let pose = kition_scene_model::constraints::bone_matrices(doc.scene(), rig, 0);
    near(pose["Bone"].transform_point3(Vec3::Y), [0.0, 1.0, 0.0], "copied tip");
}

#[test]
fn duplicate_constraints_leave_external_weighted_targets_alone() {
    let mut doc = new_doc();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addArmature", json!({ "name": "External" }));
    let targets = json!([{ "object": "Rig", "bone": "Bone", "weight": 0.75 }, { "object": "External", "bone": "Bone", "weight": 0.25 }]);
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "armature", "targets": targets }));
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Rig", "Cube"] }));
    let targets = doc.scene().object_named("Cube.001").unwrap().constraints[0].kind.targets();
    assert_eq!(targets[0].object, id_of(&doc, "Rig.001"), "weighted target still names the original rig");
    assert_eq!(targets[0].bone.as_deref(), Some("Bone"));
    assert_eq!(targets[1].object, id_of(&doc, "External"));
}

#[test]
fn reparent_keeps_the_world_place() {
    let mut doc = under_a_moved_parent();
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P2" }));
    // Keep Transform: the fields take the world transform [6, 0, 0], the parent inverse is
    // inverse(P2 world) = T(0, 0, -2), so the world stays [6, 0, 0]. (It became [1, 0, 0].)
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "world");
    near(location(&doc, "Cube"), [6.0, 0.0, 0.0], "location");
    assert_eq!(doc.scene().object_named("Cube").unwrap().parent, Some(id_of(&doc, "P2")));
}

#[test]
fn reparent_an_unparented_object_keeps_its_fields() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "P2", "location": [0, 0, 2] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0], "rotation": [0, 0, 200] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P2" }));
    // No old parent: the fields are untouched (200 degrees stays 200) and the world stays.
    near(location(&doc, "Cube"), [1.0, 0.0, 0.0], "location");
    near(rotation_degrees(&doc, "Cube"), [0.0, 0.0, 200.0], "rotation");
    near(world_at(&doc, "Cube"), [1.0, 0.0, 0.0], "world");
}

#[test]
fn reparent_on_delete_keeps_the_child_in_place() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "GP" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "P" }));
    run(&mut doc, "object.parent", json!({ "objects": ["P"], "parent": "GP" }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P" }));
    run(&mut doc, "object.translate", json!({ "objects": ["P"], "offset": [5, 0, 0] }));
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "before");
    run(&mut doc, "edit.delete", json!({ "objects": ["P"] }));
    // The child moves to GP keeping [6, 0, 0]. (It jumped back to [1, 0, 0].)
    assert_eq!(doc.scene().object_named("Cube").unwrap().parent, Some(id_of(&doc, "GP")));
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "world");
}

#[test]
fn deleting_nested_parents_retains_the_nearest_surviving_ancestor() {
    for removed in [["Upper", "Lower"], ["Lower", "Upper"]] {
        let mut doc = new_doc();
        for name in ["Root", "Upper", "Lower"] {
            run(&mut doc, "object.addEmpty", json!({ "name": name }));
        }
        for (child, parent) in [("Upper", "Root"), ("Lower", "Upper"), ("Cube", "Lower")] {
            run(&mut doc, "object.parent", json!({ "objects": [child], "parent": parent }));
        }
        run(&mut doc, "object.translate", json!({ "objects": ["Root"], "offset": [2, 0, 0] }));
        run(&mut doc, "object.translate", json!({ "objects": ["Lower"], "offset": [0, 3, 0] }));
        near(world_at(&doc, "Cube"), [2.0, 3.0, 0.0], "before");

        run(&mut doc, "edit.delete", json!({ "objects": removed }));
        let mut doc = doc.reopen("Hierarchy.kscene").unwrap();
        let cube = doc.scene().object_named("Cube").unwrap();
        assert_eq!(cube.parent, Some(id_of(&doc, "Root")), "batch deletion detached the surviving child");
        near(world_at(&doc, "Cube"), [2.0, 3.0, 0.0], "after reopening");
        run(&mut doc, "object.translate", json!({ "objects": ["Root"], "offset": [0, 0, 4] }));
        near(world_at(&doc, "Cube"), [2.0, 3.0, 4.0], "still follows Root");

        run(&mut doc, "edit.delete", json!({ "objects": ["Root"] }));
        assert_eq!(doc.scene().object_named("Cube").unwrap().parent, None);
        near(world_at(&doc, "Cube"), [2.0, 3.0, 4.0], "no ancestor left");
    }
}

#[test]
fn reparent_to_armature_keeps_a_parented_mesh_in_place() {
    let mut doc = under_a_moved_parent();
    run(&mut doc, "object.addArmature", json!({ "name": "Armature", "location": [0, 3, 0] }));
    run(&mut doc, "object.parentArmature", json!({ "armature": "Armature", "objects": ["Cube"], "weights": "none" }));
    // Cube was seen at [6, 0, 0]; it stays there under the armature. (It went to [1, 0, 0].)
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "world");
}

// --- issue-clear-parent-own-constraints ----------------------------------------------------

#[test]
fn clear_parent_without_a_parent_changes_nothing() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Spot", "location": [3, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Spot", "offset": true }));
    near(world_at(&doc, "Cube"), [3.0, 0.0, 0.0], "before");
    run(&mut doc, "object.clearParent", json!({ "objects": ["Cube"] }));
    // No parent: location stays [0, 0, 0] and the constraint keeps it at [3, 0, 0]. (The
    // constraint's [3, 0, 0] went into the location and the constraint added 3 more: [6, 0, 0].)
    near(location(&doc, "Cube"), [0.0, 0.0, 0.0], "location");
    near(world_at(&doc, "Cube"), [3.0, 0.0, 0.0], "world");
}

#[test]
fn clear_parent_bakes_the_parent_not_the_own_constraints() {
    let mut doc = under_a_moved_parent();
    run(&mut doc, "object.addEmpty", json!({ "name": "Spot", "location": [3, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Spot", "offset": true }));
    // Before its constraint Cube is at [6, 0, 0]; Copy Location with offset adds [3, 0, 0].
    near(world_at(&doc, "Cube"), [9.0, 0.0, 0.0], "before");
    run(&mut doc, "object.clearParent", json!({ "objects": ["Cube"] }));
    // Keep Transform: location = parent frame * local = [6, 0, 0]; the world stays [9, 0, 0].
    // (Location became [9, 0, 0] and the world [12, 0, 0].)
    near(location(&doc, "Cube"), [6.0, 0.0, 0.0], "location");
    near(world_at(&doc, "Cube"), [9.0, 0.0, 0.0], "world");
}

// --- issue-apply-constraint-once ----------------------------------------------------------

#[test]
fn apply_constraint_later_one_does_not_apply_the_earlier_again() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Spot", "location": [5, 0, 0] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0], "rotation": [0, 0, 30] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Spot", "offset": true }));
    run(
        &mut doc,
        "constraint.add",
        json!({ "object": "Cube", "kind": "limitRotation", "limit": { "x": false, "y": false, "z": true }, "min": [0, 0, 0], "max": [0, 0, 10] }),
    );
    // [1, 0, 0] + Spot's [5, 0, 0] = [6, 0, 0]; the turn limited from 30 to 10 degrees.
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "before");
    run(&mut doc, "constraint.apply", json!({ "object": "Cube", "index": 1 }));
    // Apply bakes the Limit Rotation's effect into the fields (rotation 30 -> 10); the Copy
    // Location stays on the stack and adds Spot's 5 m once: location [1, 0, 0], world [6, 0, 0].
    // (The location took the stack's [6, 0, 0] and the Copy Location added 5 again: [11, 0, 0].)
    let cube = doc.scene().object_named("Cube").unwrap();
    assert_eq!(cube.constraints.len(), 1, "only the applied constraint goes");
    near(location(&doc, "Cube"), [1.0, 0.0, 0.0], "location");
    near(rotation_degrees(&doc, "Cube"), [0.0, 0.0, 10.0], "rotation");
    near(world_at(&doc, "Cube"), [6.0, 0.0, 0.0], "world");
}

#[test]
fn apply_constraint_first_one_still_bakes() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Spot", "location": [5, 0, 0] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Cube", "kind": "copyLocation", "target": "Spot", "offset": true }));
    run(&mut doc, "constraint.apply", json!({ "object": "Cube", "index": 0 }));
    // [1, 0, 0] + [5, 0, 0] baked into the location; the stack is empty.
    near(location(&doc, "Cube"), [6.0, 0.0, 0.0], "location");
    assert!(doc.scene().object_named("Cube").unwrap().constraints.is_empty());
}

// --- issue-constraint-influence-shear ----------------------------------------------------

fn check_partial_constraint(mut settings: Value, expected: [f32; 3], what: &str) {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Parent" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [4, 0, 8] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Parent" }));
    run(&mut doc, "object.transform", json!({ "objects": ["Parent"], "scale": [3, 1, 1] }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "rotation": [0, 0, 45] }));
    let before = world(&doc, "Cube");
    assert!(before.x_axis.dot(before.y_axis).abs() > 1.0, "the parent skews the child's axes");

    settings["object"] = json!("Cube");
    settings["target"] = json!("Goal");
    settings["influence"] = json!(0.5);
    run(&mut doc, "constraint.add", settings);
    let check = |scene: &SceneDocument| {
        let after = world(scene, "Cube");
        near(after.w_axis.truncate(), expected, "halfway to the constrained location");
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            near(after.transform_vector3(axis), before.transform_vector3(axis).to_array(), what);
        }
    };
    check(&doc);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(world(&doc, "Cube"), before);
    run(&mut doc, "edit.redo", json!({}));
    check(&doc);
    check(&SceneDocument::open("World.kscene", &doc.save_file(None).unwrap()).unwrap());
}

#[test]
fn constraint_influence_copy_location() {
    check_partial_constraint(json!({ "kind": "copyLocation" }), [2.0, 0.0, 4.0], "Copy Location changed a world axis");
}

#[test]
fn constraint_influence_floor() {
    check_partial_constraint(json!({ "kind": "floor" }), [0.0, 0.0, 4.0], "Floor changed a world axis");
}

#[test]
fn constraint_influence_transform_location() {
    // Half of two local metres becomes three world metres under the parent.
    let settings = json!({ "kind": "transform", "mapTo": "location", "ownerSpace": "local", "fromMax": [4, 1, 8], "toMax": [2, 0, 0] });
    check_partial_constraint(settings, [3.0, 0.0, 0.0], "Transformation changed a world axis");
}

// --- issue-scale-selected-children --------------------------------------------------------

#[test]
fn scale_children_of_a_selected_parent_scaled_once() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "P" }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "location": [1, 0, 0] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P" }));
    run(&mut doc, "object.scale", json!({ "objects": ["P", "Cube"], "factor": 2 }));
    // P's scale 2 carries the child once: Cube's own scale stays 1, its world scale is 2 and
    // it is seen at [2, 0, 0]. (Its own scale doubled too: world scale 4.)
    near(doc.scene().object_named("P").unwrap().scale, [2.0, 2.0, 2.0], "P scale");
    near(doc.scene().object_named("Cube").unwrap().scale, [1.0, 1.0, 1.0], "Cube scale");
    near(world(&doc, "Cube").transform_vector3(Vec3::X), [2.0, 0.0, 0.0], "Cube world X axis");
    near(world_at(&doc, "Cube"), [2.0, 0.0, 0.0], "Cube world");
}

// --- issue-promo-parent-space --------------------------------------------------------------

/// Cube (2 m, at the origin) parented to Big, which is then scaled by 2: the cube is seen 4 m
/// wide at the origin, its location field [0, 0, 0].
fn under_a_scaled_parent() -> SceneDocument {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Big" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Big" }));
    run(&mut doc, "object.scale", json!({ "objects": ["Big"], "factor": 2 }));
    doc
}

#[test]
fn promo_hop_lands_on_the_world_point_under_a_scaled_parent() {
    let mut doc = under_a_scaled_parent();
    let answer = run(&mut doc, "object.hop", json!({ "objects": ["Cube"], "to": [4, 0, 0], "start": 1, "duration": 10, "impact": false }));
    assert_eq!(answer["landed"], 11.0);
    // The centre goes from [0, 0, 0] to [4, 0, 0] in the world: through the parent's scale 2 the
    // location key at the landing is [2, 0, 0]. (The world shift was keyed as the location: the
    // cube landed at [8, 0, 0].)
    let landed = doc.scene().at_frame(11.0);
    let cube = id_of(&doc, "Cube");
    near(landed.object(cube).unwrap().location, [2.0, 0.0, 0.0], "location at landing");
    near(landed.world_matrix(cube).unwrap().transform_point3(Vec3::ZERO), [4.0, 0.0, 0.0], "world at landing");
}

#[test]
fn promo_gather_measures_and_keys_in_the_world() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Hub" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Hub" }));
    run(&mut doc, "object.translate", json!({ "objects": ["Hub"], "offset": [10, 0, 0] }));
    near(world_at(&doc, "Cube"), [10.0, 0.0, 0.0], "before");
    run(&mut doc, "object.gather", json!({ "objects": ["Cube"], "center": [0, 0, 0], "radius": 2, "arc": 0, "start": 1, "duration": 10 }));
    // Seen 10 m from the centre at angle 0; one object, so its slot is angle 0 on the 2 m ring:
    // it ends at world [2, 0, 0], location [-8, 0, 0] (the parent adds 10). It starts where it
    // is. (Its location [0, 0, 0] was taken as the world place: radius 0 at the centre, and the
    // ring place [2, 0, 0] keyed as the location put it at [12, 0, 0].)
    let cube = id_of(&doc, "Cube");
    let first = doc.scene().at_frame(1.0);
    near(first.world_matrix(cube).unwrap().transform_point3(Vec3::ZERO), [10.0, 0.0, 0.0], "world at start");
    let last = doc.scene().at_frame(11.0);
    near(last.object(cube).unwrap().location, [-8.0, 0.0, 0.0], "location at the end");
    near(last.world_matrix(cube).unwrap().transform_point3(Vec3::ZERO), [2.0, 0.0, 0.0], "world at the end");
}

// --- issue-extrude-offset ------------------------------------------------------------------

#[test]
fn extrude_offset_adds_to_the_move_along_the_normal() {
    let mut doc = new_doc();
    run(&mut doc, "object.addPlane", json!({ "name": "Floor", "location": [0, 0, 5] }));
    run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Floor" }));
    let before = doc.scene().object_named("Floor").unwrap().mesh().unwrap().positions.clone();
    run(&mut doc, "mesh.extrude", json!({ "elements": { "object": "Floor", "vertices": [0, 1] }, "distance": 2, "offset": [1, 0, 0] }));
    // The plane's vertex normals are +Z: each new vertex is its source + [0, 0, 1] * 2 +
    // [1, 0, 0] = source + [1, 0, 2], as on a face. (`offset` replaced the 2 m along the normal:
    // source + [1, 0, 0].)
    let after = &doc.scene().object_named("Floor").unwrap().mesh().unwrap().positions;
    assert_eq!(after.len(), before.len() + 2);
    let made: Vec<Vec3> = after[before.len()..].to_vec();
    for source in [before[0], before[1]] {
        let wanted = source + Vec3::new(1.0, 0.0, 2.0);
        assert!(made.iter().any(|point| (*point - wanted).length() < 1e-4), "no new vertex at {wanted}: {made:?}");
    }
}

// --- issue-interpolation-tweak-frame -------------------------------------------------------

#[test]
fn interpolation_tweak_frame_maps_through_the_strip() {
    let mut doc = new_doc();
    run(&mut doc, "frame.set", json!({ "frame": 1 }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "frame.set", json!({ "frame": 11 }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 2] }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Rise" }));
    run(&mut doc, "nla.setStrip", json!({ "object": "Cube", "track": 0, "strip": 0, "start": 21, "scale": 2 }));
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 0 }));
    // Strip from scene frame 21 at scale 2 over action 1..11: scene frame 21 is action frame
    // (21 - 21) / 2 + 1 = 1, as insertKey and deleteKey map it. (Frame 21 was compared with the
    // action's frames 1 and 11 as is: no key, refused.)
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Cube", "frame": 21, "interpolation": "constant" }));
    let cube = id_of(&doc, "Cube");
    for channel in doc.scene().animation.channels.iter().filter(|channel| channel.target == cube) {
        for key in &channel.keys {
            let wanted = if (key.frame - 1.0).abs() < 1e-4 { Interpolation::Constant } else { Interpolation::Linear };
            assert_eq!(key.interpolation, wanted, "key at action frame {}", key.frame);
        }
    }
}

// --- issue-dyntopo-multires-levels -----------------------------------------------------------

#[test]
fn dyntopo_levels_never_retopologise() {
    let mut doc = new_doc();
    run(&mut doc, "object.addUvSphere", json!({ "name": "Ball", "location": [6, 0, 0] }));
    run(&mut doc, "mode.sculpt", json!({ "on": true, "object": "Cube" }));
    run(&mut doc, "sculpt.dyntopo", json!({ "enabled": true }));
    // The guard on subdividing reads the session: Ball is not sculpted, so it gets levels.
    run(&mut doc, "multires.subdivide", json!({ "object": "Ball" }));
    run(&mut doc, "modifier.set", json!({ "object": "Ball", "index": 0, "sculptLevels": 0 }));
    run(&mut doc, "mode.sculpt", json!({ "on": true, "object": "Ball" }));
    let base = doc.scene().object_named("Ball").unwrap().mesh().unwrap().clone();
    assert_eq!(multires::levels(&base), 1);
    run(&mut doc, "sculpt.stroke", json!({ "points": [[6, 0, 1.0]], "worldRadius": 0.6, "strength": 1 }));
    // Ball has a multiresolution level: the stroke sculpts its base without dynamic topology,
    // so the base keeps its 482 vertices' count and its faces, and the level stays. (With its
    // sculpt level at 0 the stroke re-cut the base under the level.)
    let after = doc.scene().object_named("Ball").unwrap().mesh().unwrap();
    assert_eq!(after.positions.len(), base.positions.len(), "base vertex count");
    assert_eq!(after.faces, base.faces, "base faces");
    assert_eq!(multires::levels(after), 1, "levels");
}

fn camera_pose_at(doc: &SceneDocument, frame: f32) -> (Vec3, Vec3) {
    let mut scene = doc.scene().clone();
    scene.go_to_frame(frame);
    let camera = scene.object_named("Camera").unwrap();
    (camera.location, camera.rotation)
}

#[test]
fn shake_impact_does_not_move_an_unkeyed_camera_early() {
    let mut doc = new_doc();
    let rest = camera_pose_at(&doc, 1.0);
    let result = run(&mut doc, "camera.shake", json!({ "frame": 20, "amplitude": 0.5, "seed": 7 }));
    let hit = camera_pose_at(&doc, 20.0);
    assert!((hit.0 - rest.0).length() > 1e-3);
    for frame in [1.0, 19.0, 19.75, 19.9999] {
        assert_eq!(camera_pose_at(&doc, frame), rest, "shake moved the camera before impact at {frame}");
    }
    assert_eq!(camera_pose_at(&doc, result["end"].as_f64().unwrap() as f32), rest);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(camera_pose_at(&doc, 20.0), rest);
    run(&mut doc, "edit.redo", json!({}));
    let opened = SceneDocument::open("Shake.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(camera_pose_at(&opened, 19.75), rest);
    assert_eq!(camera_pose_at(&opened, 20.0), hit);
}

#[test]
fn shake_impact_keys_the_requested_subframe_between_existing_keys() {
    let mut doc = new_doc();
    for frame in [1, 30] {
        run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": ["location", "rotation"], "frame": frame }));
    }
    let rest = camera_pose_at(&doc, 10.0);
    // The shake decays before the next whole frame. Missing the first sample loses it entirely.
    run(&mut doc, "camera.shake", json!({ "frame": 10.5, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    let hit = camera_pose_at(&doc, 10.5);
    assert!((hit.0 - rest.0).length() > 1e-3, "missed the fractional impact");
    near(camera_pose_at(&doc, 10.25).0, rest.0.to_array(), "before");
    near(camera_pose_at(&doc, 11.0).0, rest.0.to_array(), "after");
}

fn shot_strip(scale: f32, reversed: bool, frames: &[f32]) -> SceneDocument {
    let mut doc = new_doc();
    for frame in frames {
        run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": ["location", "rotation"], "frame": frame }));
    }
    run(&mut doc, "nla.pushDown", json!({ "object": "Camera", "name": "Shot" }));
    let strip = json!({ "object": "Camera", "track": 0, "strip": 0, "start": 101, "scale": scale, "reversed": reversed });
    run(&mut doc, "nla.setStrip", strip);
    run(&mut doc, "nla.tweak", json!({ "object": "Camera", "track": 0, "strip": 0 }));
    doc
}

#[test]
fn shake_strip_keeps_the_action_range() {
    let mut doc = shot_strip(2.0, false, &[1.0, 21.0]);
    let rest = camera_pose_at(&doc, 101.0).0;
    run(&mut doc, "camera.shake", json!({ "frame": 111, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    let camera = id_of(&doc, "Camera");
    for channel in doc.scene().animation.channels.iter().filter(|channel| channel.target == camera) {
        for key in &channel.keys {
            assert!((1.0..=21.0).contains(&key.frame), "wrote outside the shot at action frame {}", key.frame);
        }
    }
    let hit = camera_pose_at(&doc, 111.0).0;
    assert!((hit - rest).length() > 1e-3);
    run(&mut doc, "nla.tweakExit", json!({ "object": "Camera" }));
    let opened = SceneDocument::open("Shot.kscene", &doc.save_file(None).unwrap()).unwrap();
    near(camera_pose_at(&opened, 110.0).0, rest.to_array(), "before");
    near(camera_pose_at(&opened, 111.0).0, hit.to_array(), "hit");
    near(camera_pose_at(&opened, 112.0).0, rest.to_array(), "after");
}

#[test]
fn shake_strip_keeps_the_hold_distinct_on_a_slow_reversed_shot() {
    let mut doc = shot_strip(16.0, true, &[1.0, 21.0]);
    let rest = camera_pose_at(&doc, 260.5).0;
    run(&mut doc, "camera.shake", json!({ "frame": 261, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    near(camera_pose_at(&doc, 260.5).0, rest.to_array(), "shake leaked into the previous frame");
    assert!((camera_pose_at(&doc, 261.0).0 - rest).length() > 1e-3);
}

#[test]
fn shake_strip_replaces_intermediate_keys_in_reverse() {
    // Action frame 10.75 maps to scene frame 121.5, halfway between the hit and its end.
    let mut doc = shot_strip(2.0, true, &[1.0, 10.75, 21.0]);
    run(&mut doc, "camera.shake", json!({ "frame": 121, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    let hit = camera_pose_at(&doc, 121.0).0;
    let end = camera_pose_at(&doc, 122.0).0;
    assert!((hit - end).length() > 1e-3);
    near(camera_pose_at(&doc, 121.5).0, ((hit + end) * 0.5).to_array(), "old key interrupted the reversed shake");
}

/// Linear camera X keys at action frames 1 and 101, 0 and 100, played from frame 101 through a
/// strip set to `settings`, its action being edited.
fn long_shot(settings: Value) -> SceneDocument {
    let mut doc = new_doc();
    for (frame, x) in [(1, 0), (101, 100)] {
        run(&mut doc, "object.transform", json!({ "objects": "Camera", "location": [x, 0, 0], "rotation": [0, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": ["location", "rotation"], "frame": frame }));
    }
    run(&mut doc, "animation.setInterpolation", json!({ "objects": "Camera", "interpolation": "linear" }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Camera", "name": "Shot" }));
    let mut strip = json!({ "object": "Camera", "track": 0, "strip": 0, "start": 101 });
    strip.as_object_mut().unwrap().extend(settings.as_object().unwrap().clone());
    run(&mut doc, "nla.setStrip", strip);
    run(&mut doc, "nla.tweak", json!({ "object": "Camera", "track": 0, "strip": 0 }));
    doc
}

#[test]
fn shake_strip_leaves_the_rest_of_a_trimmed_action() {
    // Frames 101 to 121 play action frames 41 to 61.
    let mut doc = long_shot(json!({ "actionStart": 41, "actionEnd": 61 }));
    run(&mut doc, "camera.shake", json!({ "frame": 111, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    let hit = camera_pose_at(&doc, 111.0).0;
    assert!((hit - Vec3::new(50.0, 0.0, 0.0)).length() > 1e-3, "no shake at {hit}");
    run(&mut doc, "nla.tweakExit", json!({ "object": "Camera" }));
    let doc = doc.reopen("Shot.kscene").unwrap();
    let shot = doc.scene().animation.action("Shot").unwrap();
    let x = shot.channels.iter().find(|channel| channel.property == Property::Location && channel.index == 0).unwrap();
    let ends: Vec<(f32, f32)> = [x.keys.first().unwrap(), x.keys.last().unwrap()].map(|key| (key.frame, key.value)).to_vec();
    assert_eq!(ends, [(1.0, 0.0), (101.0, 100.0)], "the shake rewrote action frames the strip does not play");
    for frame in [20.0, 41.0, 49.0, 53.0, 61.0, 80.0] {
        let value = kition_scene_model::animation::curve_value(&x.keys, Property::Location, frame, false).unwrap();
        assert!((value - (frame - 1.0)).abs() < 1e-3, "action frame {frame} went to {value}");
    }
}

#[test]
fn shake_strip_refuses_a_frame_that_shows_no_key_of_its_own() {
    // The second repeat, frames 201 to 301, shows the keys of the first.
    let mut doc = long_shot(json!({ "repeat": 2 }));
    let before = doc.scene().clone();
    for frame in [250, 90, 320] {
        let error = doc.execute("camera.shake", json!({ "frame": frame, "amplitude": 0.5, "seed": 7 })).unwrap_err();
        assert!(error.contains("from frame 101 to 201"), "{error}");
        assert_eq!(doc.scene(), &before);
    }
    run(&mut doc, "camera.shake", json!({ "frame": 151, "amplitude": 0.5, "seed": 7 }));
    assert!((camera_pose_at(&doc, 151.0).0.x - 50.0).abs() + camera_pose_at(&doc, 151.0).0.z.abs() > 1e-3);
}

#[test]
fn shake_strip_ends_still_when_the_strip_does() {
    let mut doc = long_shot(json!({}));
    let last = camera_pose_at(&doc, 201.0);
    let shaken = run(&mut doc, "camera.shake", json!({ "frame": 195, "amplitude": 0.5, "seed": 7 }));
    assert!(shaken["end"].as_f64().unwrap() > 201.0);
    for frame in [201.0, 230.0] {
        near(camera_pose_at(&doc, frame).0, last.0.to_array(), "the last pose is held");
        near(camera_pose_at(&doc, frame).1, last.1.to_array(), "the last turn is held");
    }
}

#[test]
fn shake_impact_leaves_the_motion_before_it() {
    let mut doc = new_doc();
    for (frame, x) in [(1, 0), (11, -10), (31, 0)] {
        run(&mut doc, "object.transform", json!({ "objects": "Camera", "location": [x, 0, 0], "rotation": [0, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": ["location", "rotation"], "frame": frame }));
    }
    let before: Vec<Vec3> = (1..=31).map(|frame| camera_pose_at(&doc, frame as f32).0).collect();
    near(before[5], [-5.0, 0.0, 0.0], "half way");
    run(&mut doc, "camera.shake", json!({ "frame": 11, "amplitude": 0.5, "decay": 1000, "seed": 7 }));
    assert!((camera_pose_at(&doc, 11.0).0 - before[10]).length() > 1e-3);
    for (frame, rest) in (1..=31).zip(&before).filter(|(frame, _)| *frame != 11) {
        near(camera_pose_at(&doc, frame as f32).0, rest.to_array(), &format!("frame {frame}"));
    }
}

// --- issue-delete-hands-children-over -----------------------------------------------------

#[test]
fn deleting_a_parent_with_what_holds_its_own_parent_keeps_the_child_in_place() {
    // Root stands where Pin does, P is under Root, the cube under P: Root falls back to its own
    // place in the delete that takes P.
    for removed in [["P", "Pin"], ["Pin", "P"]] {
        let mut doc = new_doc();
        run(&mut doc, "object.addEmpty", json!({ "name": "Pin", "location": [7, 0, 0] }));
        run(&mut doc, "object.addEmpty", json!({ "name": "Root" }));
        run(&mut doc, "object.addEmpty", json!({ "name": "P" }));
        run(&mut doc, "constraint.add", json!({ "object": "Root", "kind": "copyLocation", "target": "Pin" }));
        run(&mut doc, "object.parent", json!({ "objects": ["P"], "parent": "Root" }));
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [1, 2, 0] }));
        run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "P" }));
        run(&mut doc, "object.translate", json!({ "objects": "P", "offset": [0, 3, 0] }));
        near(world_at(&doc, "Cube"), [1.0, 5.0, 0.0], "before");
        run(&mut doc, "edit.delete", json!({ "objects": removed }));
        near(world_at(&doc, "Root"), [0.0, 0.0, 0.0], "let go of the pin");
        assert_eq!(doc.scene().object_named("Cube").unwrap().parent, Some(id_of(&doc, "Root")));
        let mut doc = doc.reopen("Handed.kscene").unwrap();
        near(world_at(&doc, "Cube"), [1.0, 5.0, 0.0], "the child went with the pin");
        run(&mut doc, "object.translate", json!({ "objects": "Root", "offset": [0, 0, 4] }));
        near(world_at(&doc, "Cube"), [1.0, 5.0, 4.0], "still follows Root");
    }
}

#[test]
fn deleting_a_parent_keeps_a_keyed_or_sheared_child_in_place() {
    let mut doc = new_doc();
    for (name, parent) in [("Root", None), ("P", Some("Root")), ("Cube", Some("P"))] {
        if name != "Cube" {
            run(&mut doc, "object.addEmpty", json!({ "name": name }));
        }
        if let Some(parent) = parent {
            run(&mut doc, "object.parent", json!({ "objects": [name], "parent": parent }));
        }
    }
    // Turned under an uneven scale: the cube stands sheared, which its own fields cannot hold.
    run(&mut doc, "object.transform", json!({ "objects": "P", "location": [5, 0, 0], "scale": [3, 1, 1] }));
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "rotation": [0, 0, 45] }));
    for (frame, x) in [(1, 0), (11, 2)] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [x, 1, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": frame }));
    }
    let seen = |doc: &SceneDocument| [1.0, 6.0, 11.0].map(|frame| doc.scene().at_frame(frame).world_matrix(id_of(doc, "Cube")).unwrap());
    let before = seen(&doc);
    run(&mut doc, "edit.delete", json!({ "objects": "P" }));
    let doc = doc.reopen("Keyed.kscene").unwrap();
    assert_eq!(doc.scene().object_named("Cube").unwrap().parent, Some(id_of(&doc, "Root")));
    for (after, before) in seen(&doc).iter().zip(&before) {
        assert!(after.abs_diff_eq(*before, 1e-4), "{after} is not {before}");
    }
}

// --- what these commands rest on ----------------------------------------------------------

/// The fields and positions of `name` that `command` holds (`None`: it holds nothing of it).
/// `place`: wherever the object is.
fn holds(doc: &SceneDocument, command: &str, params: &Value, name: &str) -> Option<Vec<String>> {
    let under = doc.under(command, params).unwrap().unwrap();
    let id = if name == "scene" { json!("scene") } else { json!(format!("object:{}", id_of(doc, name))) };
    let held = under.premises.into_iter().find(|premise| premise.id == id)?;
    let positions = held.positions.unwrap_or_else(|| vec!["place".into()]);
    Some(held.fields.unwrap_or_default().into_iter().chain(positions).collect())
}

#[track_caller]
fn assert_holds(doc: &SceneDocument, command: &str, params: &Value, name: &str, fields: &[&str]) {
    let held = holds(doc, command, params, name).unwrap_or_else(|| panic!("{command} does not hold {name}"));
    for field in fields {
        assert!(held.iter().any(|held| held == field), "{command} does not hold {field} of {name}: {held:?}");
    }
}

/// The camera on a dolly that plays a strip.
fn camera_on_a_played_dolly() -> SceneDocument {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Dolly" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Camera"], "parent": "Dolly" }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Dolly", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Dolly", "name": "Roll" }));
    doc
}

#[test]
fn a_camera_move_rests_on_what_the_parents_strips_play() {
    let mut doc = camera_on_a_played_dolly();
    let push = json!({ "preset": "pushIn", "target": [0, 0, 0], "start": 1, "duration": 10, "amount": 0.5 });
    assert_holds(&doc, "camera.move", &push, "Dolly", &["animation", "nla", "nlaAction", "tweak"]);
    assert_holds(&doc, "camera.move", &push, "scene", &["actions"]);
    // A shake adds to the camera's own motion: its strips count, its parent's do not.
    let shake = json!({ "frame": 20 });
    assert!(!holds(&doc, "camera.shake", &shake, "scene").unwrap().contains(&"actions".to_owned()));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Camera", "properties": ["location", "rotation"], "frame": 1 }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Camera", "name": "Shot" }));
    assert_holds(&doc, "camera.shake", &shake, "Camera", &["animation", "nla", "nlaAction", "tweak"]);
    assert_holds(&doc, "camera.shake", &shake, "scene", &["actions"]);
}

#[test]
fn placing_a_copy_rests_on_the_parent_it_stays_under_and_the_strips_it_plays() {
    let mut doc = under_a_moved_parent();
    let copy = json!({ "objects": ["Cube"], "offset": [0, 3, 0] });
    assert_holds(&doc, "edit.duplicate", &copy, "P1", &["place"]);
    assert!(holds(&doc, "edit.duplicate", &json!({ "objects": ["Cube"] }), "P1").is_none(), "no offset, nothing to work out");
    assert!(holds(&doc, "edit.duplicate", &copy, "scene").is_none_or(|held| !held.contains(&"actions".to_owned())));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"], "frame": 1 }));
    run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Slide" }));
    assert_holds(&doc, "edit.duplicate", &copy, "scene", &["actions"]);
}

#[test]
fn deleting_named_objects_rests_on_the_children_in_every_mode() {
    let mut doc = under_a_moved_parent();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    let delete = json!({ "objects": ["P1"] });
    for mode in ["object", "armature", "edit"] {
        match mode {
            "armature" => run(&mut doc, "mode.armature", json!({ "object": "Rig" })),
            "edit" => {
                run(&mut doc, "mode.armature", json!({}));
                run(&mut doc, "mode.set", json!({ "mode": "edit", "object": "Cube" }))
            }
            _ => Value::Null,
        };
        assert_holds(&doc, "edit.delete", &delete, "Cube", &["place"]);
        assert_holds(&doc, "edit.delete", &delete, "P1", &["place"]);
        assert!(holds(&doc, "edit.delete", &delete, "Rig").is_none(), "{mode}: the rig is not deleted");
    }
}

#[test]
fn joining_meshes_rests_on_the_children_they_leave() {
    let mut doc = new_doc();
    run(&mut doc, "object.addUvSphere", json!({ "name": "Ball", "location": [4, 0, 0] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Child", "location": [4, 0, 2] }));
    run(&mut doc, "object.parent", json!({ "objects": ["Child"], "parent": "Ball" }));
    run(&mut doc, "select.objects", json!({ "objects": ["Ball", "Cube"] }));
    assert_holds(&doc, "object.join", &json!({}), "Child", &["place"]);
    run(&mut doc, "object.join", json!({}));
    near(world_at(&doc, "Child"), [4.0, 0.0, 2.0], "left in place");
}

#[test]
fn aim_under_scale_keeps_the_tracked_axis_after_apply() {
    for (axis, up, direction) in [("-z", "y", Vec3::NEG_Z), ("x", "z", Vec3::X), ("-y", "x", Vec3::NEG_Y)] {
        let mut doc = new_doc();
        run(&mut doc, "object.addEmpty", json!({ "name": "Stand" }));
        run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [4, 2, 3] }));
        run(&mut doc, "object.transform", json!({ "objects": "Stand", "rotation": [0, 0, 30], "scale": [1, 2, 1] }));
        run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Stand" }));
        run(&mut doc, "object.transform", json!({ "objects": "Stand", "scale": [3, 1, 2] }));
        let params = json!({ "object": "Cube", "kind": "trackTo", "target": "Goal", "trackAxis": axis, "upAxis": up });
        run(&mut doc, "constraint.add", params);
        let wanted = Vec3::new(4.0, 2.0, 3.0).normalize().to_array();
        near(world(&doc, "Cube").transform_vector3(direction).normalize(), wanted, "live");
        run(&mut doc, "constraint.apply", json!({ "object": "Cube", "index": 0 }));
        let doc = doc.reopen("Aim.kscene").unwrap();
        near(world(&doc, "Cube").transform_vector3(direction).normalize(), wanted, "applied");
        assert_eq!(doc.scene().object_named("Cube").unwrap().scale, Vec3::ONE);
    }
}

#[test]
fn aim_under_scale_camera_keys_take_the_offset_once() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Stand" }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Slide" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Camera"], "parent": "Stand" }));
    run(&mut doc, "object.transform", json!({ "objects": "Stand", "scale": [2, 1, 3] }));
    for (frame, x) in [(1, 2), (11, 4)] {
        run(&mut doc, "object.transform", json!({ "objects": "Slide", "location": [x, 0, 0] }));
        run(&mut doc, "animation.insertKey", json!({ "objects": "Slide", "properties": ["location"], "frame": frame }));
    }
    run(&mut doc, "constraint.add", json!({ "object": "Camera", "kind": "copyLocation", "target": "Slide", "offset": true }));
    let params = json!({ "preset": "pushIn", "position": [6, -8, 4], "target": [0, 0, 0], "amount": 0.5, "start": 1, "duration": 10 });
    run(&mut doc, "camera.move", params);
    let mut doc = doc.reopen("Push.kscene").unwrap();
    for (frame, place) in [(1, [6.0, -8.0, 4.0]), (11, [3.0, -4.0, 2.0])] {
        run(&mut doc, "frame.set", json!({ "frame": frame }));
        near(world_at(&doc, "Camera"), place, "camera");
        let forward = world(&doc, "Camera").transform_vector3(Vec3::NEG_Z).normalize();
        near(forward, (-Vec3::from_array(place)).normalize().to_array(), "aim");
        let camera = kition_scene_raster::view::camera_view(doc.scene(), id_of(&doc, "Camera")).unwrap();
        near(camera.view.transform_point3(Vec3::ZERO).normalize(), [0.0, 0.0, -1.0], "centre of the picture");
    }
}

#[test]
fn aim_under_scale_a_local_camera_offset_follows_the_keyed_turn() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Slide", "location": [2, 0, 0] }));
    let constraint = json!({ "object": "Camera", "kind": "copyLocation", "target": "Slide", "ownerSpace": "local", "offset": true });
    run(&mut doc, "constraint.add", constraint);
    let params = json!({ "preset": "pushIn", "position": [8, 0, 0], "target": [0, 0, 0], "amount": 0.5, "start": 1, "duration": 10 });
    run(&mut doc, "camera.move", params);
    for (frame, x) in [(1, 8.0), (11, 4.0)] {
        run(&mut doc, "frame.set", json!({ "frame": frame }));
        near(world_at(&doc, "Camera"), [x, 0.0, 0.0], "local offset");
    }
}

#[test]
fn aim_under_scale_bone_and_look_at() {
    let mut doc = new_doc();
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Rig" }));
    run(&mut doc, "object.transform", json!({ "objects": "Rig", "scale": [3, 1, 2] }));
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [4, 2, 3] }));
    run(&mut doc, "object.lookAt", json!({ "object": "Cube", "target": [4, 2, 3] }));
    let wanted = Vec3::new(4.0, 2.0, 3.0).normalize().to_array();
    near(world(&doc, "Cube").transform_vector3(Vec3::NEG_Z).normalize(), wanted, "look at");
    let settings = json!({ "object": "Rig", "bone": "Bone", "kind": "trackTo", "target": "Goal", "trackAxis": "y", "upAxis": "z" });
    run(&mut doc, "constraint.add", settings);
    run(&mut doc, "constraint.apply", json!({ "object": "Rig", "bone": "Bone", "index": 0 }));
    let pose = kition_scene_model::constraints::bone_matrices(doc.scene(), id_of(&doc, "Rig"), 0);
    let bone = world(&doc, "Rig") * pose["Bone"];
    near(bone.transform_vector3(Vec3::Y).normalize(), wanted, "bone");
}

#[test]
fn delete_last_parent_keeps_the_keyed_path() {
    for strip in [false, true] {
        let mut doc = new_doc();
        run(&mut doc, "object.addEmpty", json!({ "name": "Parent", "location": [2, 0, 0] }));
        run(&mut doc, "object.parent", json!({ "objects": ["Cube"], "parent": "Parent" }));
        for (frame, x) in [(1, 0), (11, 2)] {
            run(&mut doc, "frame.set", json!({ "frame": frame }));
            run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [x, 1, 0], "rotation": [0, 0, 400] }));
            run(&mut doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
        }
        if strip {
            run(&mut doc, "nla.pushDown", json!({ "object": "Cube", "name": "Walk" }));
        }
        run(&mut doc, "object.translate", json!({ "objects": "Parent", "offset": [5, -1, 2] }));
        let seen = |doc: &SceneDocument| [1.0, 6.5, 11.0].map(|frame| doc.scene().at_frame(frame).world_matrix(id_of(doc, "Cube")).unwrap());
        let before = seen(&doc);
        let walk = doc.scene().animation.action("Walk").cloned();
        run(&mut doc, "edit.delete", json!({ "objects": ["Parent"] }));
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(seen(&doc), before);
        run(&mut doc, "edit.redo", json!({}));
        let doc = doc.reopen("Walk.kscene").unwrap();
        assert_eq!(doc.scene().object_named("Cube").unwrap().parent, None);
        assert_eq!(doc.scene().animation.action("Walk"), walk.as_ref());
        near(rotation_degrees(&doc, "Cube"), [0.0, 0.0, 400.0], "rotation");
        for (after, before) in seen(&doc).iter().zip(before) {
            assert!(after.abs_diff_eq(before, 1e-4), "{after} != {before}");
        }
    }
}
