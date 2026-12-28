//! Skins and morph targets: our files back into our scenes. Compared by where the posed, keyed
//! vertices end up in the world at several frames.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::armature::{Armature, Bone};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{Fill, Modifier, ModifierKind, ObjectData, Primitive, Property, Scene, ShapeKey, VertexGroup};
use serde_json::Value;

/// A two-bone rig deforming a column with a shape key, keyed on frames 1 and 21.
fn rigged() -> Scene {
    let mut scene = Scene::empty();
    let lower = Bone::new("Lower", Vec3::ZERO, Vec3::Z);
    let mut upper = Bone::new("Upper", Vec3::Z, Vec3::new(0.0, 0.2, 2.0));
    upper.roll = 22.918312;
    upper.parent = Some("Lower".into());
    upper.connected = true;
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![lower, upper] }));
    let mut column = Primitive::Cylinder { vertices: 8, radius: 0.2, depth: 2.0, fill: Fill::Ngon }.build().unwrap();
    column.uvs.clear();
    column.transform(Mat4::from_translation(Vec3::Z));
    column.groups = vec![
        VertexGroup { name: "Lower".into(), weights: column.positions.iter().map(|point| 1.0 - point.z / 2.0).collect() },
        VertexGroup { name: "Upper".into(), weights: column.positions.iter().map(|point| point.z / 2.0).collect() },
    ];
    column.shape_keys = vec![ShapeKey {
        name: "Wide".into(),
        offsets: column.positions.iter().map(|point| Vec3::new(point.x, point.y, 0.0) * 0.5).collect(),
        value: 0.0,
    }];
    let mesh = scene.add_object("Column", ObjectData::mesh(column));
    for id in [rig, mesh] {
        let object = scene.object_mut(id).unwrap();
        object.location = Vec3::new(1.0, 0.0, 0.0);
        object.rotation = Vec3::new(0.0, 0.0, 17.188734);
    }
    scene.object_mut(mesh).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    for bone in ["Lower", "Upper"] {
        for property in [Property::BoneLocation, Property::BoneRotation, Property::BoneScale] {
            scene.insert_key_at(rig, property, bone, 1.0).unwrap();
        }
    }
    scene.insert_key_at(mesh, Property::ShapeKey, "Wide", 1.0).unwrap();
    {
        let ObjectData::Armature(armature) = &mut scene.object_mut(rig).unwrap().data else { panic!() };
        let lower = armature.bone_mut("Lower").unwrap();
        lower.pose.location = Vec3::new(0.1, 0.0, 0.05);
        lower.pose.rotation = Vec3::new(0.0, 22.918312, 0.0);
        armature.bone_mut("Upper").unwrap().pose.rotation = Vec3::new(28.64789, 11.459156, -17.188734);
    }
    scene.object_mut(mesh).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
    for bone in ["Lower", "Upper"] {
        for property in [Property::BoneLocation, Property::BoneRotation, Property::BoneScale] {
            scene.insert_key_at(rig, property, bone, 21.0).unwrap();
        }
    }
    scene.insert_key_at(mesh, Property::ShapeKey, "Wide", 21.0).unwrap();
    scene.go_to_frame(1.0);
    scene.validate().unwrap();
    scene
}

/// Every mesh vertex in world space at `frame`, sorted (vertex order differs between programs).
fn posed(scene: &Scene, frame: f32) -> Vec<Vec3> {
    let at = scene.at_frame(frame);
    let mut out = Vec::new();
    for object in at.objects.iter().filter(|object| object.mesh().is_some()) {
        let world = at.world_matrix(object.id).unwrap();
        out.extend(object.evaluated_mesh(&at).unwrap().positions.iter().map(|point| world.transform_point3(*point)));
    }
    sort(out)
}

fn sort(mut points: Vec<Vec3>) -> Vec<Vec3> {
    let round = |value: f32| (value * 1000.0).round() as i64;
    points.sort_by_key(|point| (round(point.x), round(point.y), round(point.z)));
    points.dedup_by(|a, b| a.distance(*b) < 1e-4);
    points
}

fn worst(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert_eq!(a.len(), b.len(), "vertex counts");
    // Each point against its nearest (sorting by rounded coordinates can swap near neighbours).
    a.iter().map(|point| b.iter().map(|other| point.distance(*other)).fold(f32::INFINITY, f32::min)).fold(0.0, f32::max)
}

#[test]
fn skins_and_shape_keys_round_trip() {
    let scene = rigged();
    assert!(worst(&posed(&scene, 1.0), &posed(&scene, 21.0)) > 0.3, "the pose and the shape key move the column");
    for format in [Format::Glb, Format::Gltf] {
        let bytes = export(&scene, format, None).unwrap();
        let imported = import(&bytes, format).unwrap();
        let mut back = Scene::empty();
        place(&mut back, imported).unwrap();
        back.validate().unwrap();
        let rig = back.objects.iter().find(|object| matches!(object.data, ObjectData::Armature(_))).unwrap();
        let ObjectData::Armature(armature) = &rig.data else { panic!() };
        assert_eq!(armature.bones.iter().map(|bone| bone.name.as_str()).collect::<Vec<_>>(), ["Lower", "Upper"]);
        assert_eq!(armature.bones[1].parent.as_deref(), Some("Lower"));
        let column = back.object_named("Column").unwrap();
        assert!(
            matches!(column.modifiers.first().map(|modifier| &modifier.kind), Some(ModifierKind::Armature { object: Some(id), .. }) if *id == rig.id)
        );
        let mesh = column.mesh().unwrap();
        assert_eq!(mesh.shape_keys.iter().map(|key| key.name.as_str()).collect::<Vec<_>>(), ["Wide"]);
        for vertex in 0..mesh.positions.len() {
            let sum: f32 = mesh.groups.iter().map(|group| group.weights[vertex]).sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights sum to 1: {sum}");
        }
        for frame in [1.0, 6.0, 11.0, 21.0] {
            let difference = worst(&posed(&scene, frame), &posed(&back, frame));
            // Pose keys come back sampled per frame and linear between, so in-between frames
            // match the curve at the samples.
            assert!(difference < 2e-3, "{format:?} frame {frame}: {difference}");
        }
    }
}

#[test]
fn coincident_vertices_keep_distinct_skin_weights_and_shape_offsets() {
    // Two panels touch at the origin in the rest pose. Their tips can move apart
    // because of a shape key, different bones, or different weights on the same bones.
    for difference in ["shape", "joint", "weight", "none"] {
        let mut scene = rigged();
        let id = scene.object_named("Column").unwrap().id;
        let mesh = scene.object_mut(id).unwrap().mesh_mut().unwrap();
        mesh.positions = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO, -Vec3::X, -Vec3::Y];
        mesh.faces = vec![vec![0, 1, 2], vec![3, 4, 5]];
        let mut lower = vec![1.0; 6];
        let mut offsets = vec![Vec3::ZERO; 6];
        match difference {
            "shape" => offsets[3] = Vec3::Z,
            "joint" => lower[3] = 0.0,
            "weight" => {
                lower[0] = 0.75;
                lower[3] = 0.6;
            }
            _ => {}
        }
        mesh.groups[1].weights = lower.iter().map(|weight| 1.0 - weight).collect();
        mesh.groups[0].weights = lower;
        mesh.shape_keys[0].offsets = offsets;
        scene.validate().unwrap();

        for format in [Format::Gltf, Format::Glb] {
            let bytes = export(&scene, format, None).unwrap();
            let mut back = Scene::empty();
            place(&mut back, import(&bytes, format).unwrap()).unwrap();
            back.validate().unwrap();
            let mesh = back.object_named("Column").unwrap().mesh().unwrap();
            let count = if difference == "none" { 5 } else { 6 };
            assert_eq!(mesh.vertex_count(), count, "wrong weld for coincident tips: {format:?} {difference}");
            assert_eq!(mesh.faces.len(), 2);
            for frame in [1.0, 11.0, 21.0] {
                let error = worst(&posed(&scene, frame), &posed(&back, frame));
                assert!(error < 2e-3, "{format:?} {difference} at frame {frame}: {error}");
            }
        }
    }
}

#[test]
fn hostile_skins_are_refused() {
    let bytes = export(&rigged(), Format::Gltf, None).unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    let mut bad_joint = json.clone();
    bad_joint["skins"][0]["joints"][0] = serde_json::json!(999);
    assert!(import(&serde_json::to_vec(&bad_joint).unwrap(), Format::Gltf).is_err());
    let mut bad_binds = json.clone();
    let accessor = bad_binds["skins"][0]["inverseBindMatrices"].as_u64().unwrap() as usize;
    bad_binds["accessors"][accessor]["count"] = serde_json::json!(1);
    assert!(import(&serde_json::to_vec(&bad_binds).unwrap(), Format::Gltf).is_err());
    let mut cycle = json;
    cycle["nodes"][0]["children"] = serde_json::json!([0]);
    assert!(import(&serde_json::to_vec(&cycle).unwrap(), Format::Gltf).is_err());
}

#[test]
fn gltf_joint_sets_keep_every_influence_and_distinct_tips() {
    let mut scene = Scene::empty();
    let bones = (0..10).map(|i| Bone::new(format!("B{i}"), Vec3::ZERO, Vec3::Z)).collect();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones }));
    let mut mesh = kition_scene_model::Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO, -Vec3::X, -Vec3::Y],
        faces: vec![vec![0, 1, 2], vec![3, 4, 5]],
        ..Default::default()
    };
    for i in 0..10 {
        let mut weights = vec![0.0; 6];
        if i < 4 {
            weights.fill(1.0);
        } else {
            weights[2] = 0.5;
            if i == 4 {
                weights[0] = 0.5;
            } else if i == 5 {
                weights[3] = 0.5;
            }
        }
        mesh.groups.push(VertexGroup { name: format!("B{i}"), weights });
    }
    let id = scene.add_object("Tips", ObjectData::mesh(mesh));
    scene.object_mut(id).unwrap().modifiers.push(Modifier::new(ModifierKind::Armature {
        object: Some(rig),
        preserve_volume: false,
        deform: Default::default(),
    }));
    for format in [Format::Gltf, Format::Glb] {
        let bytes = export(&scene, format, None).unwrap();
        if matches!(format, Format::Gltf) {
            let json: Value = serde_json::from_slice(&bytes).unwrap();
            let attributes = &json["meshes"][0]["primitives"][0]["attributes"];
            let count = |attribute: &str| json["accessors"][attributes[attribute].as_u64().unwrap() as usize]["count"].clone();
            for set in 0..3 {
                assert_eq!(count(&format!("JOINTS_{set}")), count("POSITION"));
                assert_eq!(count(&format!("WEIGHTS_{set}")), count("POSITION"));
            }
            assert!(attributes.get("JOINTS_3").is_none());
        }
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        back.validate().unwrap();
        let mesh = back.object_named("Tips").unwrap().mesh().unwrap();
        assert_eq!(mesh.positions.len(), 6);
        assert_eq!(mesh.groups.len(), 10);
        let tip = |face: usize| mesh.faces[face].iter().map(|&index| index as usize).find(|&i| mesh.positions[i] == Vec3::ZERO).unwrap();
        let (first, second) = (tip(0), tip(1));
        let weight = |bone: &str, vertex: usize| mesh.groups.iter().find(|group| group.name == bone).unwrap().weights[vertex];
        assert!((weight("B4", first) - 1.0 / 9.0).abs() < 1e-6);
        assert!((weight("B5", second) - 1.0 / 9.0).abs() < 1e-6);
        assert_eq!(weight("B5", first), 0.0);
        assert_eq!(weight("B4", second), 0.0);
        let top = mesh.positions.iter().position(|point| point.abs_diff_eq(Vec3::Y, 1e-5)).unwrap();
        assert!((weight("B9", top) - 1.0 / 14.0).abs() < 1e-6);
        for vertex in 0..6 {
            let sum: f32 = mesh.groups.iter().map(|group| group.weights[vertex]).sum();
            assert!((sum - 1.0).abs() < 1e-6);
        }
    }
}

/// A file with joints and no weights to them, or the other way round, opens without that set.
#[test]
fn gltf_joint_sets_without_their_other_half_are_left_out() {
    let bytes = export(&rigged(), Format::Gltf, None).unwrap();
    let groups = |bytes: &[u8]| {
        let mut back = Scene::empty();
        place(&mut back, import(bytes, Format::Gltf).unwrap()).unwrap();
        back.objects.iter().filter_map(|object| object.mesh()).flat_map(|mesh| mesh.groups.clone()).collect::<Vec<_>>()
    };
    let whole = groups(&bytes);
    assert!(!whole.is_empty());
    for name in ["JOINTS", "WEIGHTS"] {
        let mut json: Value = serde_json::from_slice(&bytes).unwrap();
        let attributes = &mut json["meshes"][0]["primitives"][0]["attributes"];
        attributes[format!("{name}_1")] = attributes[format!("{name}_0")].clone();
        assert_eq!(groups(&serde_json::to_vec(&json).unwrap()), whole, "{name}_1 alone");
        // A whole set after it is read: here the first one, under the next number.
        let attributes = json["meshes"][0]["primitives"][0]["attributes"].as_object_mut().unwrap();
        for half in ["JOINTS", "WEIGHTS"] {
            let taken = attributes.remove(&format!("{half}_0")).unwrap();
            attributes.insert(format!("{half}_2"), taken);
        }
        assert_eq!(groups(&serde_json::to_vec(&json).unwrap()), whole, "a set after {name}_1 alone");
    }
}
