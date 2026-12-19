//! A crease made by a pose can relax without rounding the unposed surface.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Quat, Vec3};
use kition_scene_model::vertex_data::{ShapeKey, VertexGroup};
use kition_scene_model::{Mesh, Modifier, ModifierKind, Object, ObjectData, Primitive, Scene};

fn smooth(group: Option<&str>, invert: bool) -> Modifier {
    Modifier::new(ModifierKind::Smooth {
        factor: 0.5,
        iterations: 3,
        preserve_volume: true,
        vertex_group: group.map(str::to_owned),
        invert_vertex_group: invert,
    })
}

fn cube() -> Mesh {
    Primitive::Cube { size: 2.0 }.build().unwrap()
}

#[test]
fn corrective_detail_rotates_with_the_surface() {
    let rest = cube();
    let object = Object::new(1, "Hinge", ObjectData::Mesh(rest.clone()));
    let scene = Scene::empty();
    let correction = smooth(None, false);
    assert_eq!(correction.apply(&rest, &object, &scene), rest);
    let mut moved = rest.clone();
    for point in &mut moved.positions {
        *point = Quat::from_rotation_y(2.1) * *point + Vec3::new(4.0, -3.0, 6.0);
    }
    let result = correction.apply(&moved, &object, &scene);
    for (actual, expected) in result.positions.iter().zip(&moved.positions) {
        assert!(actual.abs_diff_eq(*expected, 0.00001), "{actual:?} vs {expected:?}");
    }
}

#[test]
fn corrective_shape_keys_and_mask_are_evaluated_in_order() {
    let mut rest = cube();
    let start = rest.positions[0];
    let mut offsets = vec![Vec3::ZERO; rest.positions.len()];
    offsets[0] = -0.4 * start;
    rest.shape_keys.push(ShapeKey { name: "Dent".into(), offsets, value: 1.0 });
    let mut weights = vec![0.0; rest.positions.len()];
    weights[0] = 0.25;
    weights[1] = 1.0;
    rest.groups.push(VertexGroup { name: "Joint".into(), weights: weights.clone() });
    let scene = Scene::empty();
    let mut object = Object::new(1, "Joint", ObjectData::Mesh(rest.clone()));
    let input = object.evaluated_mesh(&scene).unwrap();
    object.modifiers.push(smooth(None, false));
    let full = object.evaluated_mesh(&scene).unwrap();
    assert!(full.positions[0].distance(start) < input.positions[0].distance(start));
    for invert in [false, true] {
        object.modifiers[0] = smooth(Some("Joint"), invert);
        let part = object.evaluated_mesh(&scene).unwrap();
        for (i, &weight) in weights.iter().enumerate() {
            let amount = if invert { 1.0 - weight } else { weight };
            assert!(part.positions[i].abs_diff_eq(input.positions[i].lerp(full.positions[i], amount), 1e-6));
            if amount == 0.0 {
                assert_eq!(part.positions[i], input.positions[i]);
            }
        }
    }
    object.modifiers[0] = smooth(Some("Removed"), false);
    assert_eq!(object.evaluated_mesh(&scene).unwrap(), input);
    assert_eq!(object.mesh(), Some(&rest));
}

#[test]
fn corrective_collapses_and_different_connectivity_are_safe() {
    let rest = cube();
    let object = Object::new(1, "Fold", ObjectData::Mesh(rest.clone()));
    let scene = Scene::empty();
    let correction = smooth(None, false);
    let mut mesh = rest.clone();
    mesh.positions.fill(Vec3::X);
    assert_eq!(correction.apply(&mesh, &object, &scene), mesh);
    mesh = rest;
    let [a, b] = mesh.edges()[0].map(|i| i as usize);
    mesh.positions[b] = mesh.positions[a] + Vec3::splat(0.0001);
    let result = correction.apply(&mesh, &object, &scene);
    for i in [a, b] {
        assert!(result.positions[i].distance(mesh.positions[i]) < 0.00005);
    }
    mesh.faces[0].reverse();
    assert_eq!(correction.apply(&mesh, &object, &scene), mesh);
}

#[test]
fn corrective_options_default_to_the_original_smooth() {
    let kind = ModifierKind::default_of("smooth").unwrap();
    let rest = cube();
    let obj = Object::new(1, "Cube", ObjectData::Mesh(rest.clone()));
    let result = Modifier::new(kind).apply(&rest, &obj, &Scene::empty());
    // Each cube corner has three neighbours. Averaging with their mean takes it two thirds of the way out from the centre.
    for (p, q) in rest.positions.iter().zip(result.positions) {
        assert!(q.abs_diff_eq(*p * (2.0 / 3.0), 1e-6));
    }
}

#[test]
fn corrective_after_skinning_follows_pose_and_painted_weights() {
    use kition_scene_model::{Armature, Bone};
    let mut scene = Scene::empty();
    let mut joint = Bone::new("Bend", Vec3::ZERO, Vec3::Y);
    joint.pose.location = Vec3::Y * 0.5;
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![joint] }));
    let mut mesh = cube();
    let mut weights = vec![0.0; mesh.positions.len()];
    weights[0] = 1.0;
    mesh.groups.push(VertexGroup { name: "Bend".into(), weights });
    let id = scene.add_object("Skin", ObjectData::Mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    object.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some(rig), preserve_volume: true, deform: Default::default() }));
    let posed = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
    scene.object_mut(id).unwrap().modifiers.push(smooth(Some("Bend"), false));
    let object = scene.object(id).unwrap();
    let key = object.evaluation_key(&scene);
    let corrected = object.evaluated_mesh(&scene).unwrap();
    assert_ne!(posed.positions[0], corrected.positions[0]);
    assert_eq!(posed.positions[1..], corrected.positions[1..]);
    scene.object_mut(id).unwrap().mesh_mut().unwrap().groups[0].weights[0] = 0.5;
    assert_ne!(scene.object(id).unwrap().evaluation_key(&scene), key);
}
