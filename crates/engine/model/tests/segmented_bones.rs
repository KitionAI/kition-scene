#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Armature, Bone, Mesh, ObjectData, Scene, VertexGroup, armature};

fn elbow(segments: u32, angle: f32, preserve: bool) -> Vec<Vec3> {
    folded(segments, angle, preserve, 1.)
}
fn folded(segments: u32, angle: f32, preserve: bool, ease: f32) -> Vec<Vec3> {
    let bone = |name: &str, start: f32| {
        let b = Bone::new(name, Vec3::Y * start, Vec3::Y * (1. + start));
        let mut data = serde_json::to_value(b).unwrap();
        data["segments"] = segments.into();
        data["headEase"] = ease.into();
        data["tailEase"] = ease.into();
        serde_json::from_value::<Bone>(data).unwrap()
    };
    let mut child = bone("Top", 1.);
    child.parent = Some("Base".into());
    child.connected = true;
    child.pose.rotation.z = angle;
    let mut scene = Scene::empty();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![bone("Base", 0.), child] }));
    let positions = (0..=16).map(|i| Vec3::Y * (i as f32 / 8.)).collect();
    let group =
        |name: &str, lower: bool| VertexGroup { name: name.into(), weights: (0..=16).map(|i| if (i <= 8) == lower { 1. } else { 0. }).collect() };
    let mesh = Mesh { positions, groups: vec![group("Base", true), group("Top", false)], ..Mesh::default() };
    let target = scene.add_object("Strip", ObjectData::Mesh(mesh.clone()));
    armature::deform(&mesh, scene.object(target).unwrap(), &scene, rig, preserve).unwrap().positions
}

#[test]
fn segmented_bones_meet_at_a_smooth_joint() {
    for preserve in [false, true] {
        let rest = elbow(8, 0., preserve);
        let rigid = elbow(1, 90., preserve);
        let arc = elbow(8, 90., preserve);
        for (i, p) in rest.iter().enumerate() {
            assert!(p.distance(Vec3::Y * (i as f32 / 8.)) < 1e-5);
        }
        for i in [0, 8, 16] {
            assert!(arc[i].distance(rigid[i]) < 1e-5);
        }
        let tangent = |i: usize| (arc[i + 1] - arc[i]).normalize();
        assert!(tangent(7).dot(tangent(8)) > 0.85);
        assert!(arc[4].x > 0.02 && arc[12].y > 1.02);
        assert!(rigid[4].x.abs() < 1e-6);
    }
}

#[test]
fn joint_ease_zero_keeps_a_hinge_straight() {
    for preserve in [false, true] {
        let hinge = elbow(1, 110., preserve);
        let segmented = folded(10, 110., preserve, 0.);
        for (p, q) in hinge.into_iter().zip(segmented) {
            assert!(p.distance(q) < 1e-5);
        }
    }
}

fn twist(preserve: bool) -> Vec<Vec3> {
    let base = Bone::new("Shaft", Vec3::ZERO, Vec3::Y);
    let mut data = serde_json::to_value(base).unwrap();
    data["segments"] = 8.into();
    data["tailHandle"] = "Guide".into();
    let mut end = Bone::new("Guide", Vec3::Y, 2. * Vec3::Y);
    end.pose.rotation.y = 90.;
    let mut scene = Scene::empty();
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![serde_json::from_value(data).unwrap(), end] }));
    let mesh = Mesh {
        positions: vec![Vec3::X, Vec3::X + 0.5 * Vec3::Y, Vec3::X + Vec3::Y],
        groups: vec![VertexGroup { name: "Shaft".into(), weights: vec![1.; 3] }],
        ..Mesh::default()
    };
    let id = scene.add_object("Tube", ObjectData::Mesh(mesh.clone()));
    armature::deform(&mesh, scene.object(id).unwrap(), &scene, rig, preserve).unwrap().positions
}

#[test]
fn bone_twist_interpolates_the_handle_turn() {
    for preserve in [true, false] {
        let path = twist(preserve);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(path[0].distance(Vec3::X) < 1e-5);
        assert!(path[1].distance(Vec3::new(half, 0.5, -half)) < 1e-5);
        assert!(path[2].distance(Vec3::Y - Vec3::Z) < 1e-5);
    }
}
