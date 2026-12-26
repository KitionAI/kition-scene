//! A command never answers OK for something it did not do (K12): a value outside its range, in a
//! unit the parameter does not take, in another form than the stored one, or a member or setting
//! the command does not take is refused before anything changes, with an error that names the
//! parameter's path, what it got and what to send. A parameter left out still takes its default.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

/// The refusal of `command` with `params`, checked to leave the scene as it was.
fn refused(doc: &mut SceneDocument, command: &str, params: Value) -> String {
    let before = doc.inspect().unwrap();
    let error = match doc.execute(command, params.clone()) {
        Ok(answer) => panic!("{command} {params} answered {answer}"),
        Err(error) => error,
    };
    assert!(error.starts_with("invalid-params: "), "{command} {params}: {error}");
    assert_eq!(doc.inspect().unwrap(), before, "{command} {params} changed the scene");
    error
}

fn says(error: &str, words: &[&str]) {
    for word in words {
        assert!(error.contains(word), "the refusal does not say {word:?}: {error}");
    }
}

fn camera(doc: &SceneDocument) -> Value {
    let inspected = doc.inspect().unwrap();
    inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Camera").unwrap()["camera"].clone()
}

fn doc() -> SceneDocument {
    SceneDocument::create("A.kscene", 640, 360).unwrap()
}

#[test]
fn a_lens_in_millimetres_is_refused_with_what_it_is_in_metres() {
    let mut doc = doc();
    let error = refused(&mut doc, "camera.set", json!({ "object": "Camera", "lens": 50 }));
    says(&error, &["`lens` got 50", "metres", "0.001", "to 5", "50 mm is 0.05 m"]);
    let error = refused(&mut doc, "object.addCamera", json!({ "lens": 35 }));
    says(&error, &["`lens` got 35", "35 mm is 0.035 m"]);
    let error = refused(&mut doc, "camera.set", json!({ "object": "Camera", "sensor": 36 }));
    says(&error, &["`sensor` got 36", "0.2", "36 mm is 0.036 m"]);
    let error = refused(&mut doc, "camera.set", json!({ "object": "Camera", "lens": 0 }));
    says(&error, &["`lens` got 0", "0.001"]);
    assert!(!error.contains(" mm is "), "0 is no length in millimetres: {error}");
    let error = refused(&mut doc, "animation.setKey", json!({ "object": "Camera", "property": "lens", "value": 50, "frame": 1 }));
    says(&error, &["`value` got 50", "50 mm is 0.05 m"]);
    // In range, it is stored as given.
    run(&mut doc, "camera.set", json!({ "object": "Camera", "lens": 0.085, "sensor": 0.036 }));
    assert_eq!(camera(&doc)["lens"].as_f64().map(|lens| (lens * 1000.0).round()), Some(85.0));
}

#[test]
fn a_camera_value_out_of_range_is_refused_not_clamped() {
    let mut doc = doc();
    for (params, words) in [
        (json!({ "dof": { "fStop": 5000 } }), &["`dof.fStop` got 5000", "1000"][..]),
        (json!({ "dof": { "ratio": 0 } }), &["`dof.ratio` got 0", "0.01"][..]),
        (json!({ "dof": { "focusDistance": 0 } }), &["`dof.focusDistance` got 0", "0.001"][..]),
        (json!({ "clipStart": 0 }), &["`clipStart` got 0", "0.0001"][..]),
        (json!({ "orthoScale": 0 }), &["`orthoScale` got 0", "0.001"][..]),
        (json!({ "clipStart": 1, "clipEnd": 1.5 }), &["`clipEnd` got 1.5", "at least 2 m"][..]),
    ] {
        let mut params = params;
        params["object"] = json!("Camera");
        let error = refused(&mut doc, "camera.set", params);
        says(&error, words);
    }
}

#[test]
fn a_timestep_in_seconds_is_refused_with_what_it_is_in_milliseconds() {
    let mut doc = doc();
    run(&mut doc, "particle.add", json!({ "object": "Cube" }));
    let error = refused(&mut doc, "particle.set", json!({ "object": "Cube", "timestep": 0.04 }));
    says(&error, &["`timestep` got 0.04", "milliseconds", "1 to 10000", "0.04 s is 40 ms"]);
    run(&mut doc, "particle.set", json!({ "object": "Cube", "timestep": 20 }));
}

#[test]
fn a_modifier_setting_in_another_form_or_of_another_kind_is_refused() {
    let mut doc = doc();
    // A list where {x, y, z} is stored.
    let error = refused(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "mirror", "axes": [false, true, false] }));
    says(&error, &["`axes` got [false,true,false]", "{x, y, z}"]);
    // A setting of another kind of modifier.
    let error = refused(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "mirror", "count": 5 }));
    says(&error, &["`count`", "mirror", "`axes`"]);
    // A list where {min, max} is stored, and a member it does not have.
    let error = refused(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "simpleDeform", "limits": [0.1, 0.9] }));
    says(&error, &["`limits` got [0.1,0.9]", "{max, min}"]);
    let error = refused(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "simpleDeform", "limits": { "min": 0.1, "max": 0.9, "lo": 3 } }));
    says(&error, &["limits", "lo"]);
    // The stored forms are taken.
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "mirror", "axes": { "x": false, "y": true, "z": false } }));
    run(&mut doc, "modifier.add", json!({ "object": "Cube", "kind": "simpleDeform", "limits": { "min": 0.1, "max": 0.9 } }));
    let error = refused(&mut doc, "modifier.set", json!({ "object": "Cube", "index": 1, "limits": [0.9, 0.1] }));
    says(&error, &["`limits` got [0.9,0.1]", "{max, min}"]);
}

#[test]
fn a_spline_member_the_curve_does_not_take_is_refused() {
    let mut doc = doc();
    run(&mut doc, "object.addCurveCircle", json!({}));
    let curve = |splines: Value| json!({ "object": "BezierCircle", "splines": splines });
    let point = json!({ "co": [0, 0, 0] });
    let error = refused(&mut doc, "curve.set", curve(json!([{ "kind": "poly", "cyclical": true, "points": [point, { "co": [1, 0, 0] }] }])));
    says(&error, &["`splines[0]` has no member `cyclical`", "cyclic"]);
    let error =
        refused(&mut doc, "curve.set", curve(json!([{ "kind": "poly", "points": [{ "co": [0, 0, 0], "radious": 3 }, { "co": [1, 0, 0] }] }])));
    says(&error, &["`splines[0].points[0]` has no member `radious`", "radius"]);
    let error = refused(&mut doc, "curve.set", curve(json!([{ "kind": 3, "points": [point, { "co": [1, 0, 0] }] }])));
    says(&error, &["`splines[0].kind`"]);
    let error = refused(&mut doc, "curve.set", curve(json!([{ "kind": "poly", "cyclic": "yes", "points": [point, { "co": [1, 0, 0] }] }])));
    says(&error, &["`splines[0].cyclic`"]);
    run(&mut doc, "curve.set", curve(json!([{ "kind": "poly", "cyclic": true, "points": [{ "co": [0, 0, 0], "radius": 2 }, { "co": [1, 0, 0] }] }])));
}

#[test]
fn camera_near_only_checks_the_stored_far_plane_before_changing_other_settings() {
    let mut doc = doc();
    run(&mut doc, "camera.set", json!({ "object": "Camera", "clipEnd": 8 }));
    let error = refused(&mut doc, "camera.set", json!({ "object": "Camera", "clipStart": 5, "lens": 0.1 }));
    says(&error, &["`clipStart` got 5", "`clipEnd`", "8 m", "at most 4 m"]);

    run(&mut doc, "camera.set", json!({ "object": "Camera", "clipStart": 4 }));
    assert_eq!(camera(&doc)["clipStart"].as_f64(), Some(4.0));
    assert_eq!(camera(&doc)["clipEnd"].as_f64(), Some(8.0));
    run(&mut doc, "camera.set", json!({ "object": "Camera", "clipStart": 6, "clipEnd": 12 }));
    let back = SceneDocument::open("A.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(camera(&back)["clipStart"].as_f64(), Some(6.0));
    assert_eq!(camera(&back)["clipEnd"].as_f64(), Some(12.0));
}

#[test]
fn camera_near_only_cannot_invert_an_orthographic_interval() {
    let mut doc = doc();
    run(&mut doc, "camera.set", json!({ "object": "Camera", "orthographic": true, "clipEnd": 8 }));
    let error = refused(&mut doc, "camera.set", json!({ "object": "Camera", "clipStart": 9 }));
    says(&error, &["`clipStart` got 9", "at most 4 m"]);
}
