//! Camera fit against the recorded frames in `tests/fixtures/sensor-fit-reference.json`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use kition_scene_model::{Camera, scene::SensorFit};
use serde_json::Value;

const REFERENCE: &str = include_str!("fixtures/sensor-fit-reference.json");

#[test]
fn fitted_frames_match_the_reference_in_both_projections_and_every_aspect() {
    let reference: Value = serde_json::from_str(REFERENCE).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let camera = Camera {
            lens: 0.047,
            sensor: 0.039,
            sensor_height: 0.021,
            sensor_fit: match case["fit"].as_str().unwrap() {
                "AUTO" => SensorFit::Auto,
                "HORIZONTAL" => SensorFit::Horizontal,
                "VERTICAL" => SensorFit::Vertical,
                other => panic!("unknown reference fit {other}"),
            },
            orthographic: case["kind"] == "ORTHO",
            ortho_scale: 7.0,
            ..Camera::default()
        };
        let aspect = case["width"].as_f64().unwrap() as f32 / case["height"].as_f64().unwrap() as f32;
        let (x, y) = camera.frame_half_size(aspect);
        assert!((x - 1.0 / case["matrix"][0][0].as_f64().unwrap() as f32).abs() < 1e-6, "{case}");
        assert!((y - 1.0 / case["matrix"][1][1].as_f64().unwrap() as f32).abs() < 1e-6, "{case}");
        for (point, projected) in reference["points"].as_array().unwrap().iter().zip(case["projected"].as_array().unwrap()) {
            let distance = if camera.orthographic { 1.0 } else { -point[2].as_f64().unwrap() as f32 };
            let u = (point[0].as_f64().unwrap() as f32 / distance / x + 1.0) * 0.5;
            let v = (point[1].as_f64().unwrap() as f32 / distance / y + 1.0) * 0.5;
            assert!((u - projected[0].as_f64().unwrap() as f32).abs() < 1e-6);
            assert!((v - projected[1].as_f64().unwrap() as f32).abs() < 1e-6);
        }
        let mut other = camera.clone();
        if camera.sensor_fit == SensorFit::Vertical {
            other.sensor = 0.091;
        } else {
            other.sensor_height = 0.091;
        }
        assert_eq!(camera.frame_half_size(aspect), other.frame_half_size(aspect), "the unused sensor dimension has no effect");
    }
}
