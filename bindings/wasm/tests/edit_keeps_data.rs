//! Data an edit keeps (found by the independent reading of the write commands): geometry appended to a mesh (edit-mode Add, Duplicate, Join) keeps every
//! per-vertex and per-face list; Fill gives its face texture coordinates; edits that change the
//! faces carry the sculpt face sets and hidden faces; Apply Transform moves shape keys and
//! multiresolution detail with the mesh; deleting an object lets go of every reference to it;
//! removing a particle system or an action keeps the indexes that pointed past it.
//!
//! Cases `regressions/issue-append-keeps-data`, `issue-fill-uvs`, `issue-edit-face-sets`,
//! `issue-apply-transform-keys`, `issue-delete-object-references`, `issue-removed-index`,
//! `issue-action-remove-tweak`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::{Mat4, Quat, Vec3};
use kition_scene_model::{Mesh, ObjectData, multires};
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn new_doc() -> SceneDocument {
    SceneDocument::create("Keeps.kscene", 320, 180).unwrap()
}

fn mesh<'a>(doc: &'a SceneDocument, name: &str) -> &'a Mesh {
    doc.scene().object_named(name).unwrap_or_else(|| panic!("no {name}")).mesh().unwrap()
}

fn reopened(doc: &mut SceneDocument) -> SceneDocument {
    SceneDocument::open("Keeps.kscene", &doc.save_file(None).unwrap()).unwrap()
}

fn group<'a>(mesh: &'a Mesh, name: &str) -> &'a [f32] {
    &mesh.groups.iter().find(|group| group.name == name).unwrap_or_else(|| panic!("no group {name}")).weights
}

fn key<'a>(mesh: &'a Mesh, name: &str) -> &'a [Vec3] {
    &mesh.shape_keys.iter().find(|key| key.name == name).unwrap_or_else(|| panic!("no key {name}")).offsets
}

/// The cube's top vertices (z > 0).
fn top(mesh: &Mesh) -> Vec<u32> {
    (0..mesh.vertex_count()).filter(|vertex| mesh.positions[*vertex as usize].z > 0.0).collect()
}

/// Cube with a vertex group `Top` (its top vertices at 0.5) and a shape key `Tall` (top up 1).
fn cube_with_group_and_key() -> SceneDocument {
    let mut doc = new_doc();
    let tops = top(mesh(&doc, "Cube"));
    run(&mut doc, "vertexGroup.assign", json!({ "object": "Cube", "name": "Top", "weight": 0.5, "vertices": tops }));
    run(&mut doc, "shapeKey.add", json!({ "object": "Cube", "name": "Tall" }));
    run(&mut doc, "shapeKey.offset", json!({ "object": "Cube", "name": "Tall", "offset": [0, 0, 1], "vertices": tops }));
    doc
}

fn edit(doc: &mut SceneDocument, name: &str) {
    run(doc, "select.objects", json!({ "objects": [name] }));
    run(doc, "mode.set", json!({ "mode": "edit" }));
}

fn object_mode(doc: &mut SceneDocument) {
    run(doc, "mode.set", json!({ "mode": "object" }));
}

// --- issue-append-keeps-data ------------------------------------------------------------

#[test]
fn append_add_in_edit_mode_keeps_groups_and_keys() {
    let mut doc = cube_with_group_and_key();
    edit(&mut doc, "Cube");
    run(&mut doc, "object.addCube", json!({ "location": [4, 0, 0] }));
    object_mode(&mut doc);
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.positions.len(), 16);
    let weights = group(mesh, "Top");
    let offsets = key(mesh, "Tall");
    assert_eq!((weights.len(), offsets.len()), (16, 16));
    for vertex in 0..16 {
        let old = vertex < 8 && mesh.positions[vertex].z > 0.0;
        assert_eq!(weights[vertex], if old { 0.5 } else { 0.0 }, "weight of {vertex}");
        assert_eq!(offsets[vertex], if old { Vec3::Z } else { Vec3::ZERO }, "offset of {vertex}");
    }
}

#[test]
fn append_duplicate_in_edit_mode_copies_weights_keys_and_uvs() {
    let mut doc = cube_with_group_and_key();
    let before = mesh(&doc, "Cube").clone();
    let face = before.faces.iter().position(|face| before.face_normal(face).z > 0.9).unwrap();
    edit(&mut doc, "Cube");
    run(&mut doc, "mesh.select", json!({ "faces": [face] }));
    run(&mut doc, "edit.duplicate", json!({ "offset": [0, 0, 2] }));
    object_mode(&mut doc);
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.positions.len(), 12);
    assert_eq!(group(mesh, "Top")[8..], [0.5; 4], "the copies keep their weights");
    assert_eq!(key(mesh, "Tall")[8..], [Vec3::Z; 4], "the copies keep their shape offsets");
    let copy = mesh.uvs.last().unwrap();
    assert_eq!(copy, &before.uvs[face], "the copied face keeps its texture coordinates");
}

#[test]
fn duplicate_edges_keeps_a_wire_ring_after_reopening() {
    let mut doc = new_doc();
    run(&mut doc, "object.addCircle", json!({ "name": "Ring", "vertices": 6, "fill": "nothing" }));
    let original = mesh(&doc, "Ring").edges();
    assert_eq!(original.len(), 6);
    edit(&mut doc, "Ring");
    run(&mut doc, "edit.selectAll", json!({}));
    let copy = run(&mut doc, "edit.duplicate", json!({ "offset": [0, 0, 2] }));
    assert_eq!(copy["vertices"], json!([6, 7, 8, 9, 10, 11]));
    object_mode(&mut doc);

    let again = reopened(&mut doc);
    let ring = mesh(&again, "Ring");
    assert_eq!(ring.positions.len(), 12);
    assert!(ring.faces.is_empty());
    let edges = ring.edges();
    assert_eq!(edges.len(), 12, "duplicate lost the wire ring edges");
    for [a, b] in original {
        assert!(edges.contains(&[a, b]));
        assert!(edges.contains(&[a + 6, b + 6]));
        assert_eq!(ring.positions[a as usize + 6], ring.positions[a as usize] + Vec3::Z * 2.0);
    }
}

#[test]
fn duplicate_edges_keeps_a_single_face_edge_without_copying_its_faces() {
    let mut doc = new_doc();
    let [a, b] = mesh(&doc, "Cube").edges()[0];
    edit(&mut doc, "Cube");
    run(&mut doc, "mesh.select", json!({ "vertices": [a, b] }));
    run(&mut doc, "edit.duplicate", json!({ "offset": [3, 0, 0] }));
    let cube = mesh(&doc, "Cube");
    assert_eq!(cube.faces.len(), 6);
    assert_eq!(cube.loose_edges, [[8, 9]]);
}

#[test]
fn append_join_carries_groups_and_keys_by_name() {
    let mut doc = cube_with_group_and_key();
    run(&mut doc, "object.addCube", json!({ "name": "Other", "location": [4, 0, 0] }));
    let other_top = top(mesh(&doc, "Other"));
    run(&mut doc, "vertexGroup.assign", json!({ "object": "Other", "name": "Top", "weight": 1.0, "vertices": other_top }));
    run(&mut doc, "vertexGroup.assign", json!({ "object": "Other", "name": "Side", "weight": 0.25, "vertices": [0] }));
    run(&mut doc, "shapeKey.add", json!({ "object": "Other", "name": "Tall" }));
    run(&mut doc, "shapeKey.offset", json!({ "object": "Other", "name": "Tall", "offset": [0, 0, 2], "vertices": other_top }));
    run(&mut doc, "select.objects", json!({ "objects": ["Other", "Cube"] }));
    let joined = run(&mut doc, "object.join", json!({}));
    assert_eq!(joined["object"], json!(doc.scene().object_named("Cube").unwrap().id));
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.positions.len(), 16);
    let (top_weights, side, tall) = (group(mesh, "Top"), group(mesh, "Side"), key(mesh, "Tall"));
    for vertex in 0..16 {
        let up = mesh.positions[vertex].z > 0.0;
        let (weight, offset) = match (vertex < 8, up) {
            (true, true) => (0.5, Vec3::Z),
            (false, true) => (1.0, Vec3::Z * 2.0),
            _ => (0.0, Vec3::ZERO),
        };
        assert_eq!(top_weights[vertex], weight, "Top of {vertex}");
        assert_eq!(tall[vertex], offset, "Tall of {vertex}");
        assert_eq!(side[vertex], if vertex == 8 { 0.25 } else { 0.0 }, "Side of {vertex}");
    }
    // It is stored that way.
    let groups = mesh.groups.clone();
    let again = reopened(&mut doc);
    assert_eq!(groups, again.scene().object_named("Cube").unwrap().mesh().unwrap().groups);
}

/// Cube made of two loose parts (the second added in edit mode at x = 4), with a face set per
/// part (1 and 2) and the second part's faces hidden.
fn two_part_cube_with_face_sets() -> SceneDocument {
    let mut doc = new_doc();
    edit(&mut doc, "Cube");
    run(&mut doc, "object.addCube", json!({ "location": [4, 0, 0] }));
    object_mode(&mut doc);
    run(&mut doc, "mode.sculpt", json!({}));
    run(&mut doc, "sculpt.faceSetsFromLooseParts", json!({}));
    run(&mut doc, "sculpt.faceSetVisibility", json!({ "action": "hide", "faceSet": 2 }));
    run(&mut doc, "mode.sculpt", json!({ "on": false }));
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.face_sets, [1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2]);
    assert_eq!(mesh.hidden, [false, false, false, false, false, false, true, true, true, true, true, true]);
    doc
}

#[test]
fn append_add_in_edit_mode_keeps_face_sets() {
    let mut doc = two_part_cube_with_face_sets();
    edit(&mut doc, "Cube");
    run(&mut doc, "object.addCube", json!({ "location": [0, 4, 0] }));
    object_mode(&mut doc);
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.face_sets, [1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!(mesh.hidden[12..], [false; 6]);
    assert_eq!(mesh.hidden[6..12], [true; 6]);
}

// --- issue-fill-uvs ---------------------------------------------------------------------

#[test]
fn fill_uvs_a_hole_on_a_mesh_with_texture_coordinates() {
    let mut doc = new_doc();
    let before = mesh(&doc, "Cube").clone();
    assert!(before.has_uvs());
    let corners = before.faces[0].clone();
    run(&mut doc, "mesh.deleteFaces", json!({ "elements": { "object": "Cube", "faces": [0] } }));
    let filled = run(&mut doc, "mesh.fill", json!({ "elements": { "object": "Cube", "vertices": corners.clone() }, "vertices": corners }));
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.faces.len(), 6, "{filled}");
    assert!(mesh.uvs_aligned());
}

// --- issue-edit-face-sets ---------------------------------------------------------------

#[test]
fn edit_face_sets_follow_a_deleted_face() {
    let mut doc = two_part_cube_with_face_sets();
    run(&mut doc, "mesh.deleteFaces", json!({ "elements": { "object": "Cube", "faces": [0] } }));
    let mesh = mesh(&doc, "Cube");
    assert_eq!(mesh.face_sets, [1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2]);
    assert_eq!(mesh.hidden, [false, false, false, false, false, true, true, true, true, true, true]);
    let face_sets = mesh.face_sets.clone();
    let again = reopened(&mut doc);
    assert_eq!(again.scene().object_named("Cube").unwrap().mesh().unwrap().face_sets, face_sets, "stored");
}

#[test]
fn edit_face_sets_follow_subdivide_and_extrude() {
    let mut doc = two_part_cube_with_face_sets();
    let second = mesh(&doc, "Cube").faces[6..].iter().position(|_| true).unwrap() + 6;
    run(&mut doc, "mesh.subdivide", json!({ "elements": { "object": "Cube", "faces": [second] } }));
    let after = mesh(&doc, "Cube").clone();
    assert_eq!(after.face_sets.len(), after.faces.len());
    for (index, face) in after.faces.iter().enumerate() {
        let x = after.face_center(face).x;
        assert_eq!(after.face_sets[index], if x > 2.0 { 2 } else { 1 }, "face {index} at x {x}");
        assert_eq!(after.hidden[index], x > 2.0, "face {index} at x {x}");
    }
    let first_top = after.faces.iter().position(|face| after.face_normal(face).z > 0.9 && after.face_center(face).x < 2.0).unwrap();
    run(&mut doc, "mesh.extrude", json!({ "elements": { "object": "Cube", "faces": [first_top] }, "distance": 1 }));
    let after = mesh(&doc, "Cube");
    assert_eq!(after.face_sets.len(), after.faces.len());
    for (index, face) in after.faces.iter().enumerate() {
        let x = after.face_center(face).x;
        assert_eq!(after.face_sets[index], if x > 2.0 { 2 } else { 1 }, "face {index} at x {x}");
    }
}

// --- issue-apply-transform-keys ---------------------------------------------------------

#[test]
fn apply_local_scale_does_not_move_the_mesh_off_its_origin() {
    // Applying scale should give the same local vertices whether the object is near or far.
    let mut doc = new_doc();
    let original = mesh(&doc, "Cube").positions.clone();
    let scale = Vec3::new(0.01, 0.02, 0.03);
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": scale.to_array() }));
    for rotation in [[31, 47, 67], [10, -25, 40], [0, 0, 32]] {
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [10000, -20000, 30000], "rotation": rotation }));
        run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "rotation": false }));
        let after = mesh(&doc, "Cube");
        assert_eq!(after.positions.len(), original.len());
        for (point, old) in after.positions.iter().zip(&original) {
            let expected = *old * scale;
            assert!(point.abs_diff_eq(expected, 1e-6), "applying scale shifted a local vertex from {expected} to {point}");
        }
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(mesh(&doc, "Cube").positions, original);
    }
}

#[test]
fn apply_local_scale_is_a_no_op_when_already_applied() {
    let mut doc = new_doc();
    run(&mut doc, "object.transform", json!({ "objects": "Cube", "location": [123, -78, 331], "rotation": [31, 47, 67] }));
    let mut doc = reopened(&mut doc);
    let before = mesh(&doc, "Cube").positions.clone();
    run(&mut doc, "object.applyTransform", json!({ "objects": "Cube", "rotation": false }));
    assert_eq!(mesh(&doc, "Cube").positions, before, "unit scale rewrote the mesh");
    assert!(!doc.dirty());
}

#[test]
fn apply_local_rotation_keeps_the_same_mesh_at_any_location() {
    // Apply rotation and leave the nonuniform scale on each object. Translation
    // is outside both transforms, so it should have no effect on the local mesh.
    for scale in [[0.01, 0.02, 0.03], [0.013, 0.034, 0.051], [1.5, 0.7, 0.1]] {
        let mut doc = new_doc();
        run(&mut doc, "object.transform", json!({ "objects": "Cube", "scale": scale, "rotation": [31, 47, 67] }));
        run(&mut doc, "edit.duplicate", json!({ "objects": "Cube", "offset": [10000, -20000, 30000] }));
        run(&mut doc, "object.applyTransform", json!({ "objects": ["Cube", "Cube.001"], "scale": false }));
        let compare = |doc: &SceneDocument| {
            let near = mesh(doc, "Cube");
            let far = mesh(doc, "Cube.001");
            assert_eq!(near.positions.len(), far.positions.len());
            for (a, b) in near.positions.iter().zip(&far.positions) {
                assert!(a.abs_diff_eq(*b, 1e-5), "applying rotation shifted a distant vertex from {a} to {b}");
            }
            let object = doc.scene().object_named("Cube.001").unwrap();
            assert_eq!(object.rotation, Vec3::ZERO);
            assert_eq!(object.location, Vec3::new(10000.0, -20000.0, 30000.0));
            assert_eq!(object.scale, Vec3::from_array(scale));
        };
        compare(&doc);
        compare(&reopened(&mut doc));
    }
}

#[test]
fn apply_transform_scales_shape_keys() {
    let mut doc = new_doc();
    let offsets = vec![[0.0, 0.0, 1.0]; 8];
    run(&mut doc, "shapeKey.add", json!({ "object": "Cube", "name": "Up", "offsets": offsets }));
    run(&mut doc, "object.transform", json!({ "objects": ["Cube"], "scale": [2, 2, 2], "rotation": [90, 0, 0] }));
    run(&mut doc, "object.applyTransform", json!({ "objects": ["Cube"] }));
    let mesh = mesh(&doc, "Cube");
    for offset in key(mesh, "Up") {
        // Rx(90) turns +Z to -Y; the scale doubles it.
        assert!((*offset - Vec3::new(0.0, -2.0, 0.0)).length() < 1e-5, "{offset}");
    }
}

fn detailed_cube() -> Mesh {
    let mut mesh = kition_scene_model::primitives::Primitive::Cube { size: 2.0 }.build().unwrap();
    multires::subdivide(&mut mesh).unwrap();
    multires::subdivide(&mut mesh).unwrap();
    for (level, offsets) in mesh.multires.iter_mut().enumerate() {
        for (index, offset) in offsets.iter_mut().enumerate() {
            let t = (index * 7 + level * 3) as f32;
            *offset = Vec3::new((t * 0.37).sin(), (t * 0.11).cos(), (t * 0.23).sin()) * 0.05;
        }
    }
    mesh
}

#[track_caller]
fn same_points(actual: &[Vec3], expected: &[Vec3], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}");
    for (index, point) in expected.iter().enumerate() {
        let nearest = actual.iter().map(|other| other.distance(*point)).fold(f32::MAX, f32::min);
        assert!(nearest < 1e-4, "{what}: point {index} {point} is {nearest} from the nearest");
    }
}

#[test]
fn apply_transform_keeps_multires_detail_where_it_was() {
    for (what, transform) in [
        ("scale and turn", Mat4::from_scale_rotation_translation(Vec3::new(2.0, 1.0, 0.5), Quat::from_rotation_z(0.7), Vec3::new(1.0, 2.0, 3.0))),
        ("mirror", Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0))),
    ] {
        let mut mesh = detailed_cube();
        let shown: Vec<Vec<Vec3>> = (1..=2).map(|level| multires::evaluate(&mesh, level).positions).collect();
        mesh.transform(transform);
        assert_eq!(multires::levels(&mesh), 2, "{what}");
        for (level, before) in shown.iter().enumerate() {
            let expected: Vec<Vec3> = before.iter().map(|point| transform.transform_point3(*point)).collect();
            let actual = multires::evaluate(&mesh, level as u32 + 1).positions;
            same_points(&actual, &expected, &format!("{what}, level {}", level + 1));
        }
    }
}

// --- issue-delete-object-references ------------------------------------------------------

fn modifier_objects(doc: &SceneDocument, name: &str) -> Vec<Option<u32>> {
    use kition_scene_model::modifiers::ModifierKind;
    doc.scene()
        .object_named(name)
        .unwrap()
        .modifiers
        .iter()
        .map(|modifier| match &modifier.kind {
            ModifierKind::Boolean { object, .. }
            | ModifierKind::Armature { object, .. }
            | ModifierKind::Shrinkwrap { object, .. }
            | ModifierKind::Lattice { object, .. } => *object,
            other => panic!("unexpected modifier {other:?}"),
        })
        .collect()
}

#[test]
fn duplicate_links_keep_modifier_operands_with_their_owner() {
    let mut doc = new_doc();
    run(&mut doc, "object.addCube", json!({ "name": "Tool", "location": [0.5, 0, 0] }));
    run(&mut doc, "object.addLattice", json!({ "resolution": { "u": 2, "v": 2, "w": 2 }, "scale": [3, 3, 3] }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "boolean", "operand": "Tool" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "shrinkwrap", "operand": "Tool" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "lattice", "operand": "Lattice" }));
    let original = modifier_objects(&doc, "Cube");
    run(&mut doc, "edit.duplicate", json!({ "objects": ["Tool", "Cube", "Lattice"], "offset": [4, 0, 0] }));
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    let mut doc = reopened(&mut doc);
    let tool = Some(doc.scene().object_named("Tool.001").unwrap().id);
    let lattice = Some(doc.scene().object_named("Lattice.001").unwrap().id);
    assert_eq!(modifier_objects(&doc, "Cube.001"), [tool, tool, lattice], "copy still uses the original operands");
    assert_eq!(modifier_objects(&doc, "Cube"), original);
    run(&mut doc, "edit.duplicate", json!({ "objects": "Cube" }));
    assert_eq!(modifier_objects(&doc, "Cube.002"), original, "unselected operands stay connected");
    run(&mut doc, "edit.delete", json!({ "objects": ["Tool", "Lattice"] }));
    assert_eq!(modifier_objects(&doc, "Cube.002"), [None, None, None]);
    assert_eq!(modifier_objects(&doc, "Cube.001"), [tool, tool, lattice]);
}

#[test]
fn delete_object_references_in_modifiers_let_go() {
    let mut doc = new_doc();
    run(&mut doc, "object.addCube", json!({ "name": "Tool", "location": [0.5, 0, 0] }));
    run(&mut doc, "object.addLattice", json!({ "resolution": { "u": 2, "v": 2, "w": 2 }, "scale": [3, 3, 3] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "boolean", "operand": "Tool" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "shrinkwrap", "operand": "Tool" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "lattice", "operand": "Lattice" }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "armature", "operand": "Rig" }));
    assert!(modifier_objects(&doc, "Cube").iter().all(Option::is_some));
    run(&mut doc, "edit.delete", json!({ "objects": ["Tool", "Lattice", "Rig"] }));
    assert_eq!(modifier_objects(&doc, "Cube"), [None, None, None, None], "the modifiers name no object, as after clearing their field");
    let again = reopened(&mut doc);
    assert_eq!(modifier_objects(&again, "Cube"), [None, None, None, None]);
}

/// A constraint whose target is deleted stays on its owner with no target, as clearing its target
/// field leaves it, also after saving and reopening.
#[test]
fn delete_object_references_in_constraints_let_go() {
    let mut doc = new_doc();
    run(&mut doc, "object.addEmpty", json!({ "name": "Goal", "location": [3, 4, 0] }));
    run(&mut doc, "constraint.add", json!({ "object": "Light", "kind": "trackTo", "target": "Goal" }));
    let constraints = |doc: &SceneDocument| -> Vec<Value> {
        let inspected = doc.inspect().unwrap();
        let light = inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Light").unwrap().clone();
        light["constraints"].as_array().cloned().unwrap_or_default()
    };
    let goal = doc.inspect().unwrap()["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Goal").unwrap()["id"].clone();
    assert_eq!(constraints(&doc)[0]["target"], json!({ "object": goal }), "the control: the light tracks the goal");
    run(&mut doc, "edit.delete", json!({ "objects": ["Goal"] }));
    let again = reopened(&mut doc);
    for doc in [&doc, &again] {
        let kept = constraints(doc);
        assert_eq!(kept.len(), 1, "the constraint stays: {kept:?}");
        assert!(kept[0].get("target").is_none_or(Value::is_null), "and names no object: {kept:?}");
    }
}

#[test]
fn delete_object_references_in_curves_and_texts_let_go() {
    use kition_scene_model::{Curve, Scene, Text};
    let mut scene = Scene::empty();
    let profile = scene.add_object("Profile", ObjectData::Curve(Curve::default()));
    let path = scene.add_object("Path", ObjectData::Curve(Curve { bevel_object: Some(profile), taper_object: Some(profile), ..Curve::default() }));
    let text = scene.add_object("Text", ObjectData::Text(Text { follow_curve: Some(profile), ..Text::default() }));
    scene.validate().unwrap();
    scene.remove_objects(&[profile]).unwrap();
    let ObjectData::Curve(curve) = &scene.object(path).unwrap().data else { panic!() };
    assert_eq!((curve.bevel_object, curve.taper_object), (None, None));
    let ObjectData::Text(text) = &scene.object(text).unwrap().data else { panic!() };
    assert_eq!(text.follow_curve, None);
}

/// An Object Info node reading the light lets go of it when the light is deleted by command, as
/// the repair after a merged draft lets go of an object the person deleted meanwhile
/// (`kition_scene_kdm::nodes::repair`); undo brings the light and the node's setting back, and
/// the file keeps the setting cleared (case `regressions/issue-object-info-deleted-object`).
#[test]
fn object_info_lets_go_of_a_deleted_object() {
    let mut doc = new_doc();
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube", "name": "Reads" }));
    let group = made["group"].as_u64().unwrap();
    let light = u64::from(doc.scene().object_named("Light").unwrap().id);
    let info =
        run(&mut doc, "node.addNode", json!({ "group": group, "kind": "objectInfo", "values": { "Object": light } }))["node"].as_u64().unwrap();
    let setting = |doc: &SceneDocument| -> Option<Value> {
        let tree = doc.scene().node_groups.iter().find(|tree| u64::from(tree.id) == group).unwrap();
        tree.nodes.iter().find(|node| u64::from(node.id) == info).unwrap().values.get("Object").cloned()
    };
    assert_eq!(setting(&doc), Some(json!(light)), "the control: the node reads the light");
    run(&mut doc, "edit.delete", json!({ "objects": ["Light"] }));
    assert!(doc.scene().object_named("Light").is_none());
    assert_eq!(setting(&doc), None, "the node names no object");
    assert_eq!(setting(&reopened(&mut doc)), None, "nor does the saved file");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(u64::from(doc.scene().object_named("Light").unwrap().id), light, "the light is back");
    assert_eq!(setting(&doc), Some(json!(light)), "and the node reads it again");
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(setting(&doc), None);
}

/// A Set Material node lets go of a material deleted by command (`material.delete`), as the
/// repair after a merged draft lets go of one the person deleted meanwhile; undo brings the
/// material and the node's setting back, and the file keeps the setting cleared (case
/// `regressions/issue-set-material-deleted-material`).
#[test]
fn set_material_lets_go_of_a_deleted_material() {
    let mut doc = new_doc();
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Cube", "name": "Paints" }));
    let group = made["group"].as_u64().unwrap();
    let material = run(&mut doc, "material.new", json!({ "name": "Paint", "assign": false }))["material"].as_u64().unwrap();
    let node =
        run(&mut doc, "node.addNode", json!({ "group": group, "kind": "setMaterial", "values": { "Material": material } }))["node"].as_u64().unwrap();
    let setting = |doc: &SceneDocument| -> Option<Value> {
        let tree = doc.scene().node_groups.iter().find(|tree| u64::from(tree.id) == group).unwrap();
        tree.nodes.iter().find(|found| u64::from(found.id) == node).unwrap().values.get("Material").cloned()
    };
    assert_eq!(setting(&doc), Some(json!(material)), "the control: the node sets the material");
    run(&mut doc, "material.delete", json!({ "material": material }));
    assert!(doc.scene().materials.iter().all(|found| u64::from(found.id) != material));
    assert_eq!(setting(&doc), None, "the node names no material");
    assert_eq!(setting(&reopened(&mut doc)), None, "nor does the saved file");
    run(&mut doc, "edit.undo", json!({}));
    assert!(doc.scene().materials.iter().any(|found| u64::from(found.id) == material), "the material is back");
    assert_eq!(setting(&doc), Some(json!(material)), "and the node sets it again");
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(setting(&doc), None);
}

#[test]
fn delete_object_references_dangling_ones_are_refused() {
    use kition_scene_model::{Curve, Modifier, ModifierKind, Scene};
    let mut scene = Scene::empty();
    let cube = scene.add_object("Cube", ObjectData::mesh(Mesh::default()));
    let curve = scene.add_object("Curve", ObjectData::Curve(Curve::default()));
    let missing = scene.next_id + 5;
    scene.validate().unwrap();
    let mut broken = scene.clone();
    broken.object_mut(cube).unwrap().modifiers.push(Modifier::new(ModifierKind::Lattice { object: Some(missing), strength: 1.0 }));
    assert!(broken.validate().is_err(), "a modifier naming a missing object");
    let mut broken = scene.clone();
    if let ObjectData::Curve(data) = &mut broken.object_mut(curve).unwrap().data {
        data.bevel_object = Some(missing);
    }
    assert!(broken.validate().is_err(), "a curve beveled by a missing object");
}

// --- issue-removed-index ----------------------------------------------------------------

#[test]
fn removed_index_particle_edit_keeps_its_system() {
    let mut doc = new_doc();
    for name in ["A", "B", "C"] {
        run(&mut doc, "particle.add", json!({ "object": "Cube", "kind": "hair", "name": name, "count": 20 }));
    }
    run(&mut doc, "mode.particleEdit", json!({ "object": "Cube", "system": "B" }));
    let edited = |doc: &SceneDocument| doc.session().particle_edit.as_ref().map(|session| session.system);
    assert_eq!(edited(&doc), Some(1));
    run(&mut doc, "particle.remove", json!({ "object": "Cube", "system": "A" }));
    let systems: Vec<String> = doc.scene().object_named("Cube").unwrap().particles.iter().map(|system| system.name.clone()).collect();
    assert_eq!(systems, ["B", "C"]);
    assert_eq!(edited(&doc), Some(0), "Particle Edit still grooms B");
    // Removing the groomed system ends Particle Edit.
    run(&mut doc, "particle.remove", json!({ "object": "Cube", "system": "B" }));
    assert_eq!(edited(&doc), None, "B is gone: Particle Edit ends rather than grooming C");
}

fn keyed(doc: &mut SceneDocument, name: &str, top: f32) {
    run(doc, "frame.set", json!({ "frame": 1 }));
    run(doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, 0] }));
    run(doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(doc, "frame.set", json!({ "frame": 11 }));
    run(doc, "object.transform", json!({ "objects": "Cube", "location": [0, 0, top] }));
    run(doc, "animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] }));
    run(doc, "nla.pushDown", json!({ "object": "Cube", "name": name }));
}

#[test]
fn removed_index_action_before_the_tweaked_strip() {
    let mut doc = new_doc();
    keyed(&mut doc, "Rise", 2.0);
    keyed(&mut doc, "Fall", -2.0);
    run(&mut doc, "nla.addStrip", json!({ "object": "Cube", "action": "Fall", "track": 0, "start": 30 }));
    let strips = |doc: &SceneDocument| -> Vec<String> {
        doc.scene().object_named("Cube").unwrap().nla.tracks[0].strips.iter().map(|strip| strip.action.clone()).collect()
    };
    assert_eq!(strips(&doc), ["Rise", "Fall"]);
    run(&mut doc, "nla.tweak", json!({ "object": "Cube", "track": 0, "strip": 1 }));
    run(&mut doc, "action.remove", json!({ "name": "Rise" }));
    assert_eq!(strips(&doc), ["Fall"]);
    let tweak = doc.scene().object_named("Cube").unwrap().nla.tweak.clone().unwrap();
    assert_eq!((tweak.track, tweak.strip, tweak.action.as_str()), (0, 0, "Fall"), "still tweaking the Fall strip");
}

#[test]
fn extrude_then_drag_an_independent_uv_island_and_reopen() {
    let mut doc = new_doc();
    let panel = json!({
        "object":"Cube",
        "positions":[[0,0,0],[1,0,0],[0,1,0],[0,0,0],[1,0,0],[0,1,0]],
        "faces":[[0,1,2],[5,4,3]],
        "faceUvs":[[[0,0],[1,0],[0,1]],[[1,1],[2,0],[1,0]]]
    });
    run(&mut doc, "mesh.setGeometry", panel);
    let original = mesh(&doc, "Cube").clone();
    run(&mut doc, "mesh.extrude", json!({"elements":{"object":"Cube","faces":[0]},"distance":0.5}));
    let extruded = mesh(&doc, "Cube").clone();
    assert_eq!(extruded.faces.len(), 5);
    assert_eq!(&extruded.uvs[..2], &original.uvs);
    // Two vertices now name an edge of a wall, never a request to unwrap every panel.
    let edge = json!({"elements":{"object":"Cube","vertices":[0,1]}});
    assert!(doc.execute("uv.unwrap", edge).is_err());
    assert_eq!(mesh(&doc, "Cube"), &extruded);
    let drag = json!({"elements":{"object":"Cube","faces":[1]},"offset":[0.25,0.5]});
    assert_eq!(run(&mut doc, "uv.translate", drag)["corners"], 3);
    let moved = mesh(&doc, "Cube").clone();
    for i in [0, 2, 3, 4] {
        assert_eq!(moved.uvs[i], extruded.uvs[i]);
    }
    assert_eq!(moved.uvs[1][0].to_array(), [1.25, 1.5]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &extruded);
    run(&mut doc, "edit.redo", json!({}));
    let mut loaded = reopened(&mut doc);
    assert_eq!(mesh(&loaded, "Cube"), &moved);
    run(&mut loaded, "mesh.deleteFaces", json!({"elements":{"object":"Cube","faces":[0,2,3,4]}}));
    assert_eq!(mesh(&loaded, "Cube").uvs, [moved.uvs[1].clone()]);
    run(&mut loaded, "edit.undo", json!({}));
    assert_eq!(mesh(&loaded, "Cube"), &moved);
}

#[test]
fn inset_then_extrude_keeps_the_other_uv_island_through_history_and_reopen() {
    let mut doc = new_doc();
    let panel = json!({
        "object":"Cube",
        "positions":[[0,0,0],[1,0,0],[0,1,0],[0,0,0],[1,0,0],[0,1,0]],
        "faces":[[0,1,2],[5,4,3]],
        "faceUvs":[[[0,0],[1,0],[0,1]],[[2,1],[3,0],[2,0]]]
    });
    run(&mut doc, "mesh.setGeometry", panel);
    let original = mesh(&doc, "Cube").clone();
    let face = json!({"object":"Cube","faces":[0]});
    run(&mut doc, "mesh.inset", json!({"elements":face,"thickness":0.125,"depth":0.25}));
    let inset = mesh(&doc, "Cube").clone();
    assert_eq!(inset.uvs[1], original.uvs[1], "inset replaced the back UV island");
    assert_eq!(inset.faces.len(), 5);
    run(&mut doc, "mesh.extrude", json!({"elements":face,"distance":0.5}));
    let extruded = mesh(&doc, "Cube").clone();
    assert_eq!(&extruded.uvs[..5], &inset.uvs);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &inset);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &original);
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &extruded);
}

fn cut_back_panel() -> (SceneDocument, Mesh, Mesh) {
    let mut doc = new_doc();
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object":"Cube",
            "positions":[[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0,0,0],[1,0,0],[1,1,0],[0,1,0]],
            "faces":[[0,1,2,3],[7,6,5,4]],
            "faceUvs":[[[0,0],[1,0],[1,1],[0,1]],[[2,1],[3,1],[3,0],[2,0]]]
        }),
    );
    let original = mesh(&doc, "Cube").clone();
    run(&mut doc, "mesh.loopCut", json!({"elements":{"object":"Cube","faces":[1]},"edge":[4,5],"factor":0.25}));
    let cut = mesh(&doc, "Cube").clone();
    (doc, original, cut)
}

#[test]
fn loop_cut_then_extrude_keeps_the_cut_panel_on_its_own_island() {
    let (mut doc, original, cut) = cut_back_panel();
    assert_eq!(cut.uvs[0], original.uvs[0]);
    assert_eq!(cut.uvs.len(), 3);
    assert!(cut.uvs[1..].iter().flatten().all(|uv| uv.x >= 2.0), "the cut borrowed the front panel's UVs");
    run(&mut doc, "mesh.extrude", json!({"elements":{"object":"Cube","faces":[1,2]},"distance":0.5}));
    let raised = mesh(&doc, "Cube").clone();
    assert_eq!(&raised.uvs[..3], &cut.uvs);
    assert_eq!(raised.uvs.len(), 9);
    assert!(raised.uvs[3..].iter().flatten().all(|uv| uv.x >= 2.0));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &cut);
    run(&mut doc, "edit.redo", json!({}));
    let reopened = SceneDocument::open("Cut.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(mesh(&reopened, "Cube"), &raised);
}

#[test]
fn dissolve_loop_cut_keeps_the_back_panel_through_history_and_reopen() {
    let (mut doc, original, cut) = cut_back_panel();
    run(&mut doc, "mesh.dissolveEdges", json!({"elements":{"object":"Cube","vertices":[8,9]}}));
    let joined = mesh(&doc, "Cube").clone();
    assert_eq!(joined.positions, original.positions);
    assert_eq!(joined.uvs[0], original.uvs[0]);
    assert_eq!(joined.faces[1].len(), 4);
    for (&v, uv) in joined.faces[1].iter().zip(&joined.uvs[1]) {
        assert_eq!(*uv, original.uvs[1][7 - v as usize]);
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &cut);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &joined);
}

#[test]
fn edit_cut_slide_then_merge_preserves_both_islands_through_history() {
    let (mut doc, original, cut) = cut_back_panel();
    let selection = json!({"object":"Cube","vertices":[8,9]});
    run(&mut doc, "mesh.edgeSlide", json!({"elements":selection,"factor":0.5}));
    let slid = mesh(&doc, "Cube").clone();
    run(&mut doc, "mesh.merge", json!({"elements":selection}));
    let merged = mesh(&doc, "Cube").clone();
    assert_eq!(merged.positions.len(), 9);
    for state in [&slid, &merged] {
        assert_eq!(state.uvs[0], original.uvs[0]);
        for i in [1, 2] {
            for (&v, uv) in state.faces[i].iter().zip(&state.uvs[i]) {
                let point = state.positions[v as usize];
                assert_eq!([uv.x, uv.y], [point.x + 2., point.y]);
            }
        }
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &slid);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &cut);
    run(&mut doc, "edit.redo", json!({}));
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &merged);
}

#[test]
fn panel_edit_bisect_after_loop_cut_reopens_with_separate_uv_islands() {
    let (mut doc, _, before) = cut_back_panel();
    run(&mut doc, "mesh.bisect", json!({"elements":{"object":"Cube"},"point":[0,0.5,0],"normal":[0,1,0]}));
    let bisected = mesh(&doc, "Cube").clone();
    assert_eq!(bisected.faces.len(), 6);
    for (index, face) in bisected.faces.iter().enumerate() {
        for (&v, uv) in face.iter().zip(&bisected.uvs[index]) {
            let xyz = bisected.positions[v as usize];
            let offset = if index < 2 { 0.0 } else { 2.0 };
            assert_eq!([uv.x, uv.y], [xyz.x + offset, xyz.y]);
        }
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &bisected);
}

#[test]
fn panel_edit_separate_one_arm_after_cutting_and_reopening_a_notched_face() {
    let mut doc = new_doc();
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object":"Cube",
            "positions":[[0,0,0],[3,0,0],[3,3,0],[2,3,0],[2,1,0],[1,1,0],[1,3,0],[0,3,0]],
            "faces":[[0,1,2,3,4,5,6,7]],
            "faceUvs":[[[0,0],[3,0],[3,3],[2,3],[2,1],[1,1],[1,3],[0,3]]]
        }),
    );
    let original = mesh(&doc, "Cube").clone();
    run(&mut doc, "mesh.bisect", json!({"elements":{"object":"Cube"},"point":[0,2,0],"normal":[0,1,0],"clearInner":true}));
    let result = mesh(&doc, "Cube").clone();
    assert_eq!(result.faces.len(), 2);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &original);
    run(&mut doc, "edit.redo", json!({}));
    let mut loaded = reopened(&mut doc);
    assert_eq!(mesh(&loaded, "Cube"), &result);
    run(&mut loaded, "mesh.separate", json!({"name":"Arm","elements":{"object":"Cube","faces":[0]}}));
    for name in ["Cube", "Arm"] {
        let part = mesh(&loaded, name);
        assert_eq!(part.faces.len(), 1);
        assert_eq!(part.uvs[0].len(), 4);
        assert_eq!(part.positions.len(), 4);
        part.validate().unwrap();
    }
}

#[test]
fn panel_edit_symmetry_leaves_a_single_cap_after_bisect_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "mode.set", json!({"mode":"edit"}));
    run(
        &mut doc,
        "mesh.bisect",
        json!({
            "elements":{"object":"Cube"},"point":[0,0,0],"normal":[1,0,0],"clearInner":true,"fill":true
        }),
    );
    let half = mesh(&doc, "Cube").clone();
    assert_eq!(half.faces.len(), 6);
    let mirror = json!({"elements":{"object":"Cube"},"axis":"x","direction":"positive"});
    run(&mut doc, "mesh.symmetrize", mirror.clone());
    let whole = mesh(&doc, "Cube").clone();
    assert_eq!(whole.faces.len(), 11);
    assert_eq!(whole.faces.iter().filter(|face| face.iter().all(|&v| whole.positions[v as usize].x == 0.0)).count(), 1);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &half);
    run(&mut doc, "edit.redo", json!({}));
    let mut saved = reopened(&mut doc);
    assert_eq!(mesh(&saved, "Cube"), &whole);
    run(&mut saved, "mesh.symmetrize", mirror);
    assert_eq!(mesh(&saved, "Cube"), &whole);
}

#[test]
fn panel_edit_loose_vertices_survive_cut_adjustment_history_and_reopen() {
    let mut doc = new_doc();
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object":"Cube","positions":[[-1,3,0],[-2,-1,0],[2,-1,0],[0,4,0],[2,1,0],[-2,1,0],[1,5,0]],
            "faces":[[1,2,4,5]],"faceUvs":[[[0,0],[1,0],[1,1],[0,1]]]
        }),
    );
    run(&mut doc, "vertexGroup.assign", json!({"object":"Cube","name":"Guide","weight":0.75,"vertices":[6]}));
    edit(&mut doc, "Cube");
    let before = mesh(&doc, "Cube").clone();
    let result = run(&mut doc, "mesh.bisect", json!({"point":[0,0,0],"normal":[1,0,0]}));
    assert_eq!(mesh(&doc, "Cube").positions.len(), 9);
    assert_eq!(result["cut"], 3);
    run(&mut doc, "operation.set", json!({"params":{"clearInner":true}}));
    let half = mesh(&doc, "Cube").clone();
    assert_eq!(half.positions.len(), 6);
    assert_eq!(half.faces.len(), 1);
    assert!(!half.positions.contains(&Vec3::new(-1.0, 3.0, 0.0)));
    assert!(half.positions.contains(&Vec3::new(0.0, 4.0, 0.0)));
    let guide = half.positions.iter().position(|&p| p == Vec3::new(1.0, 5.0, 0.0)).unwrap();
    assert_eq!(group(&half, "Guide")[guide], 0.75);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &half);
    run(&mut doc, "mesh.symmetrize", json!({"axis":"x","direction":"positive"}));
    let whole = mesh(&doc, "Cube").clone();
    assert_eq!(whole.positions.len(), 9);
    assert_eq!(whole.faces.len(), 2);
    assert_eq!(whole.uvs.len(), 2);
    let copy = whole.positions.iter().position(|&p| p == Vec3::new(-1.0, 5.0, 0.0)).unwrap();
    assert_eq!(group(&whole, "Guide")[copy], 0.75);
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &whole);
}

#[test]
fn panel_edit_bevel_keeps_a_weighted_guide_through_history_and_reopen() {
    for command in ["mesh.bevel", "mesh.bevelVertices", "modifier.apply"] {
        let mut doc = new_doc();
        let cube = mesh(&doc, "Cube");
        let mut positions: Vec<_> = cube.positions.iter().map(|p| p.to_array()).collect();
        positions.push([3.0, 4.0, 5.0]);
        let geometry = json!({"object":"Cube","positions":positions,"faces":cube.faces});
        run(&mut doc, "mesh.setGeometry", geometry);
        run(&mut doc, "vertexGroup.assign", json!({"object":"Cube","name":"Guide","weight":0.75,"vertices":[8]}));
        let params = match command {
            "modifier.apply" => {
                run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"bevel","segments":2,"width":0.125}));
                json!({"object":"Cube","index":0})
            }
            "mesh.bevel" => json!({"elements":{"object":"Cube","vertices":[6,7]},"width":0.125,"segments":2}),
            _ => json!({"elements":{"object":"Cube","vertices":[7]},"width":0.125}),
        };
        let before = mesh(&doc, "Cube").clone();
        run(&mut doc, command, params);
        let after = mesh(&doc, "Cube").clone();
        assert!(after.faces.len() > before.faces.len(), "{command} did not bevel the cube");
        let guide = after.positions.iter().position(|&p| p == Vec3::new(3.0, 4.0, 5.0)).unwrap();
        assert_eq!(group(&after, "Guide")[guide], 0.75);
        assert_eq!(group(&after, "Guide").iter().filter(|&&w| w != 0.0).count(), 1);
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(mesh(&doc, "Cube"), &before);
        run(&mut doc, "edit.redo", json!({}));
        assert_eq!(mesh(&doc, "Cube"), &after);
        assert_eq!(mesh(&reopened(&mut doc), "Cube"), &after);
    }
}

#[test]
fn mirror_modifiers_keep_the_posed_shape_and_guides_through_history_and_reopen() {
    let mut doc = new_doc();
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object":"Cube","positions":[[0,0,0],[1,0,0],[0,1,0],[2,3,0],[0,0,1]],
            "faces":[[0,1,2]],"faceUvs":[[[0,0],[1,0],[0,1]]]
        }),
    );
    run(&mut doc, "vertexGroup.assign", json!({"object":"Cube","name":"Guide","vertices":[1,3],"weight":0.75}));
    run(&mut doc, "shapeKey.add", json!({"object":"Cube","name":"Reach","offsets":[[0,0,0],[1,0,0],[0,2,0],[1,2,3],[0,0,1]]}));
    run(&mut doc, "shapeKey.set", json!({"object":"Cube","name":"Reach","value":0.5}));
    run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"mirror"}));
    run(&mut doc, "modifier.add", json!({"object":"Cube","kind":"mirror","axes":{"x":false,"y":true,"z":false}}));
    let before = mesh(&doc, "Cube").clone();
    let preview = |doc: &SceneDocument| doc.scene().object_named("Cube").unwrap().evaluated_mesh(doc.scene()).unwrap();
    let live = preview(&doc);
    run(&mut doc, "modifier.apply", json!({"object":"Cube","index":1}));
    let after = mesh(&doc, "Cube").clone();
    assert!(doc.scene().object_named("Cube").unwrap().modifiers.is_empty());
    assert_eq!(after.positions.len(), 10);
    assert_eq!((after.faces.len(), after.uvs.len()), (4, 4));
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            let guide = after.positions.iter().position(|&p| p == Vec3::new(x * 2.0, y * 3.0, 0.0)).unwrap();
            assert_eq!(group(&after, "Guide")[guide], 0.75);
            assert_eq!(key(&after, "Reach")[guide], Vec3::new(x, y * 2.0, 3.0));
        }
    }
    assert_eq!(preview(&doc).positions, live.positions);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &before);
    assert_eq!(doc.scene().object_named("Cube").unwrap().modifiers.len(), 2);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &after);
    let saved = reopened(&mut doc);
    assert_eq!(mesh(&saved, "Cube"), &after);
    assert_eq!(preview(&saved).positions, live.positions);
}

#[test]
fn panel_edit_spin_only_sweeps_the_chosen_uv_layer_and_its_group() {
    for angle in [90, -360] {
        let mut doc = new_doc();
        let panel = [[1, 0, 0], [2, 0, 0], [2, 0, 1], [1, 0, 1]];
        run(
            &mut doc,
            "mesh.setGeometry",
            json!({
                "object":"Cube","positions":([panel,panel].concat()),"faces":[[0,1,2,3],[4,5,6,7]],
                "faceUvs":[[[0,0],[1,0],[1,1],[0,1]],[[3,0],[4,0],[4,1],[3,1]]]
            }),
        );
        run(&mut doc, "vertexGroup.assign", json!({"object":"Cube","name":"Back","vertices":[4,5,6,7],"weight":0.75}));
        let before = mesh(&doc, "Cube").clone();
        run(&mut doc, "mesh.spin", json!({"elements":{"object":"Cube","vertices":[4,5]},"steps":4,"angle":angle}));
        let swept = mesh(&doc, "Cube").clone();
        assert_eq!(swept.faces.len(), 6);
        assert_eq!(&swept.uvs[..2], &before.uvs);
        assert!(swept.uvs[2..].iter().flatten().all(|uv| (3.0..=4.0).contains(&uv.x)));
        assert!(group(&swept, "Back")[4..].iter().all(|&weight| weight == 0.75));
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(mesh(&doc, "Cube"), &before);
        run(&mut doc, "edit.redo", json!({}));
        assert_eq!(mesh(&doc, "Cube"), &swept);
        assert_eq!(mesh(&reopened(&mut doc), "Cube"), &swept);
    }
}

#[test]
fn panel_edit_spin_keeps_the_join_oriented_through_history_and_reopen() {
    let mut doc = new_doc();
    run(
        &mut doc,
        "mesh.setGeometry",
        json!({
            "object":"Cube","positions":[[1,0,0],[2,0,0],[2,0,1],[1,0,1]], "faces":[[0,1,2,3]],
            "faceUvs":[[[3,0],[4,0],[4,1],[3,1]]]
        }),
    );
    let before = mesh(&doc, "Cube").clone();
    run(&mut doc, "mesh.spin", json!({"elements":{"object":"Cube","vertices":[0,1]},"steps":3,"angle":90}));
    let after = mesh(&doc, "Cube").clone();
    assert_eq!(after.faces.len(), 4);
    assert!(kition_scene_model::mesh::face_edges(&after.faces[1]).any(|edge| edge == (1, 0)));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(mesh(&doc, "Cube"), &after);
    assert_eq!(mesh(&reopened(&mut doc), "Cube"), &after);
}
