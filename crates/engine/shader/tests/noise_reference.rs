//! The Noise Texture's fractal sums at 40 points, against the values the same standard noise gave
//! elsewhere (`fixtures/noise-reference.json`): every kind, in one, two, and three dimensions,
//! with distortion, and the green and blue of the Color output (`colors`).

use glam::Vec3;
use kition_scene_shader::noise::{Domain, Fractal, noise_texture};
use serde_json::Value;

#[test]
fn noise_falls_where_the_reference_values_put_it() {
    let reference: Value = serde_json::from_str(include_str!("fixtures/noise-reference.json")).expect("the reference is JSON");
    let number = |value: &Value| value.as_f64().expect("a number") as f32;
    let list = |value: &Value| value.as_array().expect("a list").clone();
    let points: Vec<Vec3> =
        list(&reference["points"]).iter().map(|point| Vec3::new(number(&point[0]), number(&point[1]), number(&point[2]))).collect();
    let cases = list(&reference["cases"]);
    assert_eq!((points.len(), cases.len()), (40, 36));
    let mut wrong = Vec::new();
    for case in &cases {
        let kind = match case["kind"].as_str().expect("a kind") {
            "MULTIFRACTAL" => "multifractal",
            "RIDGED_MULTIFRACTAL" => "ridgedMultifractal",
            "HYBRID_MULTIFRACTAL" => "hybridMultifractal",
            "HETERO_TERRAIN" => "heteroTerrain",
            _ => "fbm",
        };
        let dimensions = case["dim"].as_str().expect("dimensions").to_lowercase();
        let fractal = Fractal {
            detail: number(&case["detail"]),
            roughness: number(&reference["roughness"]),
            lacunarity: number(&reference["lacunarity"]),
            offset: number(&reference["offset"]),
            gain: number(&reference["gain"]),
        };
        let normalize = case["normalize"].as_bool().expect("a flag");
        let distortion = number(&case["distortion"]);
        let colors = case.get("colors").map(list);
        let mut worst = 0.0f32;
        for (index, (point, expected)) in points.iter().zip(list(&case["values"])).enumerate() {
            let at = Domain::of(&dimensions, *point * number(&reference["scale"]));
            let (value, color) = noise_texture(at, kind, &fractal, distortion, normalize, colors.is_some());
            worst = worst.max((value - number(&expected)).abs());
            if let Some(expected) = colors.as_ref().and_then(|colors| colors.get(index)) {
                worst = worst.max((color.y - number(&expected[0])).abs()).max((color.z - number(&expected[1])).abs());
            }
        }
        if worst > 1e-3 {
            wrong.push(format!("{dimensions} {kind} detail {} normalize {normalize} distortion {distortion}: off by {worst}", fractal.detail));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
