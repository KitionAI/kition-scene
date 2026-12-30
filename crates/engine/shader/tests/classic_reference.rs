//! The classic pattern of the Noise, Voronoi and Wave textures at 16 points, against what they gave
//! when it was the only one (`fixtures/classic-reference.json`): files made then look as they did.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_shader::classic::{ClassicCells, noise_texture};
use kition_scene_shader::noise::{Domain, Fractal};
use kition_scene_shader::textures::{Wave, wave};
use kition_scene_shader::voronoi::{Dims, Found, Metric, Settings, outputs};
use serde_json::Value;

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap() as f32
}

fn vector(value: &Value) -> Vec3 {
    Vec3::new(number(&value[0]), number(&value[1]), number(&value[2]))
}

fn reference() -> (Value, Vec<Vec3>) {
    let reference: Value = serde_json::from_str(include_str!("fixtures/classic-reference.json")).unwrap();
    let points: Vec<Vec3> = reference["points"].as_array().unwrap().iter().map(vector).collect();
    assert_eq!(points.len(), 16);
    (reference, points)
}

#[test]
fn classic_noise_is_where_it_was() {
    let (reference, points) = reference();
    let cases = reference["noise"].as_array().unwrap();
    assert_eq!(cases.len(), 30);
    let sums = Fractal { detail: 2.5, roughness: 0.55, lacunarity: 2.1, offset: 0.3, gain: 1.2 };
    for case in cases {
        let (dim, kind) = (case["dim"].as_str().unwrap(), case["kind"].as_str().unwrap());
        for (point, expected) in points.iter().zip(case["colors"].as_array().unwrap()) {
            let at = Domain::of(dim, *point);
            let (value, color) = noise_texture(at, kind, &sums, number(&case["distortion"]), case["normalize"].as_bool().unwrap(), true);
            assert!((color - vector(expected)).abs().max_element() < 1e-6, "{dim} {kind} at {point}: {color}, not {expected}");
            assert_eq!(value, color.x);
        }
    }
}

#[test]
fn classic_cells_are_where_they_were() {
    let (reference, points) = reference();
    let cases = reference["voronoi"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let (dim, feature) = (case["dim"].as_str().unwrap(), case["feature"].as_str().unwrap());
        let settings = Settings {
            dims: ClassicCells(Dims::parse(dim)),
            metric: Metric::Euclidean,
            randomness: 0.9,
            detail: 1.5,
            roughness: 0.5,
            lacunarity: 2.0,
            smoothness: 0.8,
            normalize: false,
        };
        for (point, expected) in points.iter().zip(case["values"].as_array().unwrap()) {
            let off = match outputs(feature, *point, &settings) {
                Found::Edge(found) | Found::Radius(found) => (found - number(expected)).abs(),
                Found::Feature(found) => {
                    let (color, position) = (found.color - vector(&expected[1]), found.position - vector(&expected[2]));
                    (found.distance - number(&expected[0])).abs().max(color.abs().max_element()).max(position.abs().max_element())
                }
            };
            assert!(off < 1e-6, "{dim} {feature} at {point}: off by {off}");
        }
    }
}

#[test]
fn classic_waves_bend_as_they_did() {
    let (reference, points) = reference();
    let of = |distortion: f32| Wave {
        kind: "bands",
        bands: "x",
        rings: "x",
        profile: "sin",
        distortion,
        detail: 2.5,
        detail_scale: 1.4,
        detail_roughness: 0.55,
        phase: 0.0,
    };
    for (point, expected) in points.iter().zip(reference["wave"].as_array().unwrap()) {
        let found = wave(&of(3.0), *point, true);
        assert!((found - number(expected)).abs() < 1e-5, "at {point}: {found}, not {expected}");
        assert_eq!(wave(&of(0.0), *point, true), wave(&of(0.0), *point, false), "without distortion both are the same");
    }
}
