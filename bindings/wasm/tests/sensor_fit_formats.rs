//! Exchange cameras preserve the authored frame at the same render aspect, not fit policy.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use kition_scene_model::{Camera, ObjectData, Scene, scene::SensorFit};
use serde_json::Value;

fn scene(width: u32, height: u32) -> Scene {
    let mut scene = Scene::empty();
    scene.render.width = width;
    scene.render.height = height;
    for orthographic in [false, true] {
        for (name, fit) in [("AUTO", SensorFit::Auto), ("HORIZONTAL", SensorFit::Horizontal), ("VERTICAL", SensorFit::Vertical)] {
            scene.add_object(
                &format!("{}_{name}", if orthographic { "ORTHO" } else { "PERSP" }),
                ObjectData::Camera(Camera {
                    lens: 0.047,
                    sensor: 0.039,
                    sensor_height: 0.021,
                    sensor_fit: fit,
                    orthographic,
                    ortho_scale: 7.0,
                    ..Camera::default()
                }),
            );
        }
    }
    scene
}

fn exports(scene: &Scene) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("glb", kition_scene_exchange::export(scene, kition_scene_exchange::Format::Glb, None).unwrap()),
        ("usda", kition_scene_usd::write(scene, None).unwrap()),
        ("usdc", kition_scene_usd::write_binary(scene, None).unwrap()),
        ("fbx", kition_scene_fbx::write(scene, None).unwrap()),
    ]
}

#[test]
fn extreme_gltf_angles_preserve_the_recorded_frame() {
    let reference: Value =
        serde_json::from_str(include_str!("../../../crates/engine/model/tests/fixtures/sensor-fit-extreme-reference.json")).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let mut scene = Scene::empty();
        scene.render.width = case["width"].as_u64().unwrap() as u32;
        scene.render.height = case["height"].as_u64().unwrap() as u32;
        let fit = match case["fit"].as_str().unwrap() {
            "AUTO" => SensorFit::Auto,
            "HORIZONTAL" => SensorFit::Horizontal,
            _ => SensorFit::Vertical,
        };
        scene.add_object("Camera", ObjectData::Camera(Camera { lens: 0.001, sensor: 0.2, sensor_height: 0.2, sensor_fit: fit, ..Camera::default() }));
        let bytes = kition_scene_exchange::export(&scene, kition_scene_exchange::Format::Gltf, None).unwrap();
        let json: Value = serde_json::from_slice(&bytes).unwrap();
        let half_height = (json["cameras"][0]["perspective"]["yfov"].as_f64().unwrap() / 2.0).tan();
        let expected_height = 1.0 / case["matrix"][1][1].as_f64().unwrap();
        assert!((half_height / expected_height - 1.0).abs() < 2e-6, "{case}");
        let mut actual = Scene::empty();
        kition_scene_exchange::place(&mut actual, kition_scene_exchange::import(&bytes, kition_scene_exchange::Format::Gltf).unwrap()).unwrap();
        let ObjectData::Camera(camera) = &actual.object_named("Camera").unwrap().data else { panic!("camera") };
        let (x, y) = camera.frame_half_size(scene.render.width as f32 / scene.render.height as f32);
        assert!((f64::from(y) / expected_height - 1.0).abs() < 2e-6);
        assert!((f64::from(x) * case["matrix"][0][0].as_f64().unwrap() - 1.0).abs() < 2e-6);
    }
}

#[test]
fn blend_import_retains_each_sensor_dimension_and_fit() {
    let read = kition_scene_blend::read(include_bytes!("../../../crates/formats/blend/tests/fixtures/sensor-fit.blend")).unwrap();
    let mut actual = Scene::empty();
    kition_scene_blend::place(&mut actual, read).unwrap();
    let expected = scene(90, 160);
    for object in expected.objects {
        let ObjectData::Camera(expected) = object.data else { panic!("camera") };
        let ObjectData::Camera(actual) = &actual.object_named(&object.name).unwrap().data else { panic!("camera") };
        assert_eq!(actual.sensor_fit, expected.sensor_fit);
        assert_eq!(actual.sensor_height, expected.sensor_height);
        assert_eq!(actual.sensor, expected.sensor);
        assert_eq!(actual.lens, expected.lens);
        assert_eq!(actual.orthographic, expected.orthographic);
        assert_eq!(actual.ortho_scale, expected.ortho_scale);
    }
}

#[test]
fn native_camera_fields_round_trip_framing_at_the_authored_aspect() {
    for (width, height) in [(160, 90), (90, 160)] {
        let source = scene(width, height);
        for (format, bytes) in exports(&source) {
            let imported = match format {
                "glb" => kition_scene_exchange::import(&bytes, kition_scene_exchange::Format::Glb).unwrap(),
                "fbx" => kition_scene_fbx::read(&bytes).unwrap(),
                _ => kition_scene_usd::read(&bytes).unwrap(),
            };
            let mut actual = Scene::empty();
            kition_scene_exchange::place(&mut actual, imported).unwrap();
            for object in &source.objects {
                let ObjectData::Camera(expected) = &object.data else { panic!("camera") };
                let ObjectData::Camera(camera) = &actual.object_named(&object.name).unwrap().data else { panic!("camera") };
                assert_eq!(camera.orthographic, expected.orthographic, "{format}: {}", object.name);
                let aspect = width as f32 / height as f32;
                let (x, y) = camera.frame_half_size(aspect);
                let (ex, ey) = expected.frame_half_size(aspect);
                assert!((x - ex).abs() < 2e-5 && (y - ey).abs() < 2e-5, "{format}: {} {width}x{height}: ({x}, {y}) != ({ex}, {ey})", object.name);
            }
        }
    }
}

#[test]
fn expanded_fbx_gates_preserve_wide_portrait_and_landscape_frames() {
    for (width, height) in [(1600, 90), (90, 1600), (8192, 64), (64, 8192)] {
        let source = scene(width, height);
        let bytes = kition_scene_fbx::write(&source, None).unwrap();
        let imported = kition_scene_fbx::read(&bytes).unwrap();
        let mut actual = Scene::empty();
        kition_scene_exchange::place(&mut actual, imported).unwrap();
        for object in &source.objects {
            let ObjectData::Camera(expected) = &object.data else { panic!("camera") };
            let ObjectData::Camera(camera) = &actual.object_named(&object.name).unwrap().data else { panic!("camera") };
            let aspect = width as f32 / height as f32;
            let (x, y) = camera.frame_half_size(aspect);
            let (ex, ey) = expected.frame_half_size(aspect);
            assert!((x - ex).abs() < 2e-5 && (y - ey).abs() < 2e-5, "FBX: {} {width}x{height}: ({x}, {y}) != ({ex}, {ey})", object.name);
        }
    }
}

fn perspective_scene(aspect: Option<f64>) -> Scene {
    let mut perspective = serde_json::json!({ "yfov": std::f64::consts::FRAC_PI_2, "znear": 0.1, "zfar": 100.0 });
    if let Some(ratio) = aspect {
        perspective["aspectRatio"] = Value::from(ratio);
    }
    import_perspective(perspective)
}

fn import_perspective(perspective: Value) -> Scene {
    let doc = serde_json::json!({
        "asset": { "version": "2.0" },
        "cameras": [{ "type": "perspective", "perspective": perspective }],
        "nodes": [{ "camera": 0, "name": "Eye" }],
        "scenes": [{ "nodes": [0] }],
        "scene": 0
    });
    let mut scene = Scene::empty();
    let imported = kition_scene_exchange::import(&serde_json::to_vec(&doc).unwrap(), kition_scene_exchange::Format::Gltf).unwrap();
    kition_scene_exchange::place(&mut scene, imported).unwrap();
    scene
}

#[test]
fn gltf_perspective_without_aspect_uses_the_output_frame() {
    let mut scene = perspective_scene(None);
    for (width, height) in [(90, 160), (160, 90), (120, 120), (240, 100)] {
        scene.render.width = width;
        scene.render.height = height;
        let ObjectData::Camera(camera) = &scene.object_named("Eye").unwrap().data else { panic!("camera") };
        let aspect = width as f32 / height as f32;
        let (x, y) = camera.frame_half_size(aspect);
        assert!((y - 1.0).abs() < 1e-6, "vertical half-frame at {width}x{height} was {y}");
        assert!((x - aspect).abs() < 1e-6);
        let bytes = kition_scene_exchange::export(&scene, kition_scene_exchange::Format::Gltf, None).unwrap();
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        let perspective = &written["cameras"][0]["perspective"];
        assert!((perspective["yfov"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((perspective["aspectRatio"].as_f64().unwrap() - f64::from(aspect)).abs() < 1e-6);
    }
}

#[test]
fn gltf_perspective_with_an_authored_aspect_keeps_auto_fit() {
    for aspect in [0.75, 1.5] {
        let scene = perspective_scene(Some(aspect));
        let ObjectData::Camera(camera) = &scene.object_named("Eye").unwrap().data else { panic!("camera") };
        assert_eq!(camera.sensor_fit, SensorFit::Auto);
        let (x, y) = camera.frame_half_size(aspect as f32);
        assert!((y - 1.0).abs() < 1e-6);
        assert!((f64::from(x) - aspect).abs() < 1e-6);
    }
}

#[test]
fn gltf_camera_clip_planes_survive_a_round_trip() {
    for (near, far, expected) in [(1500.0, None, 3000.0), (1000.0, None, 2000.0), (1.0, None, 1000.0), (1500.0, Some(1600.0), 1600.0)] {
        let mut perspective = serde_json::json!({ "yfov": 0.7, "znear": near });
        if let Some(distance) = far {
            perspective["zfar"] = Value::from(distance);
        }
        let scene = import_perspective(perspective);
        let bytes = kition_scene_exchange::export(&scene, kition_scene_exchange::Format::Gltf, None).unwrap();
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        let camera = &written["cameras"][0]["perspective"];
        let end = camera["zfar"].as_f64().unwrap();
        assert_eq!(camera["znear"], near);
        assert!(end > near, "exported zfar {end} is not beyond znear {near}");
        assert_eq!(end, expected);
    }
}

/// A lens beyond what a camera takes would be cut to it by the first key, and the frame would change.
#[test]
fn gltf_perspective_with_a_narrow_or_wide_angle_has_a_lens_a_camera_takes() {
    use kition_scene_model::Property;
    use kition_scene_model::scene::{LENS_RANGE, SENSOR_RANGE};
    for (yfov, aspect) in [(0.0044, None), (0.0044, Some(1.5)), (0.0044, Some(0.5)), (3.06, None), (3.1, Some(1.0))] {
        let mut perspective = serde_json::json!({ "yfov": yfov, "znear": 0.1, "zfar": 100.0 });
        if let Some(aspect) = aspect {
            perspective["aspectRatio"] = Value::from(aspect);
        }
        let mut scene = import_perspective(perspective);
        let id = scene.object_named("Eye").unwrap().id;
        let frame = |scene: &Scene| {
            let ObjectData::Camera(camera) = &scene.object(id).unwrap().data else { panic!("camera") };
            assert!((LENS_RANGE.0..=LENS_RANGE.1).contains(&camera.lens), "{yfov}, {aspect:?}: a lens of {} m", camera.lens);
            assert!((SENSOR_RANGE.0..=SENSOR_RANGE.1).contains(&camera.sensor) && (SENSOR_RANGE.0..=SENSOR_RANGE.1).contains(&camera.sensor_height));
            f64::from(camera.frame_half_size(aspect.unwrap_or(1.0)).1)
        };
        let expected = (yfov / 2.0_f64).tan();
        assert!((frame(&scene) / expected - 1.0).abs() < 1e-5, "{yfov}, {aspect:?}: {} for {expected}", frame(&scene));
        scene.insert_key(id, Property::Lens, 1.0).unwrap();
        let played = scene.at_frame(5.0);
        assert!((frame(&played) / expected - 1.0).abs() < 1e-5, "{yfov}, {aspect:?}: a key of the lens changed the frame");
    }
}

#[test]
fn gltf_camera_clip_planes_keep_a_far_near_plane() {
    let scene = import_perspective(serde_json::json!({ "yfov": 0.7, "znear": 2e38 }));
    let ObjectData::Camera(camera) = &scene.object_named("Eye").unwrap().data else { panic!("camera") };
    assert_eq!(camera.clip_start, 2e38);
    assert!(camera.clip_end > camera.clip_start && camera.clip_end.is_finite());
}
