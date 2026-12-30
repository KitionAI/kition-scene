//! The Voronoi Texture at 30 points against the values the same texture gave elsewhere
//! (`fixtures/voronoi-reference.json`): each feature, in one, two, and three dimensions.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_shader::voronoi::{Dims, Metric, Settings, edge_distance, sphere_radius, texture};
use serde_json::Value;

#[test]
fn cells_fall_where_the_reference_values_put_them() {
    let reference: Value = serde_json::from_str(include_str!("fixtures/voronoi-reference.json")).unwrap();
    let number = |value: &Value| value.as_f64().unwrap() as f32;
    let vector = |value: &Value| Vec3::new(number(&value[0]), number(&value[1]), number(&value[2]));
    let points: Vec<Vec3> = reference["points"].as_array().unwrap().iter().map(vector).collect();
    let cases = reference["cases"].as_array().unwrap();
    assert_eq!((points.len(), cases.len()), (30, 30));
    let mut wrong = Vec::new();
    for case in cases {
        let dims = [Dims::D1, Dims::D2, Dims::D3][case["dim"].as_u64().unwrap() as usize - 1];
        let settings = Settings {
            dims,
            metric: Metric::parse(&case["metric"].as_str().unwrap().to_lowercase(), 0.5),
            randomness: number(&case["randomness"]),
            detail: number(&case["detail"]),
            roughness: number(&reference["roughness"]),
            lacunarity: number(&reference["lacunarity"]),
            smoothness: number(&reference["smoothness"]),
            normalize: case["normalize"].as_bool().unwrap(),
        };
        let feature = case["feature"].as_str().unwrap();
        let mut worst = 0.0f32;
        for (index, point) in points.iter().enumerate() {
            let found = match feature {
                "DISTANCE_TO_EDGE" => (edge_distance(dims, *point, settings.randomness), None),
                "N_SPHERE_RADIUS" => (sphere_radius(dims, *point, settings.randomness), None),
                _ => {
                    let kind = [("F1", "f1"), ("F2", "f2"), ("SMOOTH_F1", "smoothF1")].iter().find(|(name, _)| *name == feature).unwrap().1;
                    let found = texture(kind, *point, &settings);
                    (found.distance, Some(found.color))
                }
            };
            worst = worst.max((found.0 - number(&case["distance"][index])).abs());
            if let (Some(color), Some(expected)) = (found.1, case.get("colors")) {
                worst = worst.max((color - vector(&expected[index])).abs().max_element());
            }
        }
        if worst > 2e-3 {
            wrong.push(format!("{dims:?} {feature} {} detail {}: off by {worst}", case["metric"], settings.detail));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
