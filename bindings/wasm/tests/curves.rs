//! Curves and texts through commands, as the agent and the editor's menus drive them: added,
//! set, edited in their edit modes (points through commands and the pointer, letters through
//! typed text and keys), converted to meshes, exported, and kept by the file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::tools::{KitTools, PointerAction, PointerButton, ToolMods, ToolPointer};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn object(doc: &SceneDocument, name: &str) -> Value {
    let inspected = doc.inspect().unwrap();
    inspected["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).cloned().unwrap_or_else(|| panic!("no {name}"))
}

fn evaluated(doc: &SceneDocument, name: &str) -> (u64, u64) {
    let found = object(doc, name);
    (found["evaluated"]["vertices"].as_u64().unwrap(), found["evaluated"]["faces"].as_u64().unwrap())
}

#[test]
fn curves_are_added_set_and_kept_by_the_file() {
    let mut doc = SceneDocument::create("Curves.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "location": [0, 0, 1] }));
    run(&mut doc, "object.addCurveCircle", json!({ "radius": 2 }));
    run(&mut doc, "object.addCurvePath", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["kind"], "curve");
    assert_eq!(evaluated(&doc, "BezierCurve"), (13, 0));
    // The bevelled circle: 576 vertices and faces.
    run(&mut doc, "curve.set", json!({ "object": "BezierCircle", "bevelDepth": 0.1 }));
    assert_eq!(evaluated(&doc, "BezierCircle"), (576, 576));
    run(&mut doc, "curve.set", json!({ "object": "BezierCircle", "dimensions": "2d", "bevelDepth": 0 }));
    assert_eq!(object(&doc, "BezierCircle")["curve"]["fillMode"], "both");
    assert!(evaluated(&doc, "BezierCircle").1 > 0, "a closed 2D curve fills");
    assert!(doc.execute("curve.set", json!({ "object": "BezierCircle", "resolution": 0 })).is_err());
    assert!(doc.execute("curve.set", json!({ "object": "Cube", "bevelDepth": 0.1 })).is_err(), "a mesh is no curve");
    // Agents can describe splines outright.
    run(
        &mut doc,
        "curve.setSplines",
        json!({ "object": "NurbsPath", "splines": [{ "kind": "poly", "points": [{ "co": [0, 0, 0] }, { "co": [1, 0, 0] }, { "co": [1, 1, 0] }] }] }),
    );
    assert_eq!(evaluated(&doc, "NurbsPath"), (3, 0));

    let bytes = doc.save_file(None).unwrap();
    let mut back = SceneDocument::open("Curves.kscene", &bytes).unwrap();
    assert_eq!(back.save_file(None).unwrap(), bytes);
    assert_eq!(evaluated(&back, "NurbsPath"), (3, 0));
    assert_eq!(object(&back, "BezierCircle")["curve"], object(&doc, "BezierCircle")["curve"]);
    // Exports bake them to meshes.
    run(&mut back, "select.objects", json!({ "objects": "BezierCircle" }));
    for format in ["obj", "stl", "glb"] {
        let exported = run(&mut back, "file.export", json!({ "format": format, "ids": ["BezierCircle"] }));
        assert!(exported["base64"].as_str().unwrap().len() > 2000, "{format} holds the filled circle");
    }
}

#[test]
fn curve_edit_mode_extrudes_subdivides_and_deletes_points() {
    let mut doc = SceneDocument::create("Edit.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    run(&mut doc, "mode.shape", json!({}));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "curveEdit");
    assert!(doc.execute("object.addCube", json!({})).is_err(), "objects wait for object mode");
    // Extrude the end point: a third point continues the spline.
    run(&mut doc, "curve.select", json!({ "points": [1] }));
    run(&mut doc, "curve.extrude", json!({}));
    let curve = object(&doc, "BezierCurve")["curve"].clone();
    assert_eq!(curve["splines"][0]["points"].as_array().unwrap().len(), 3);
    assert_eq!(doc.inspect().unwrap()["mode"]["points"], json!([2]));
    run(&mut doc, "curve.translate", json!({ "offset": [0, 1, 0] }));
    let moved = object(&doc, "BezierCurve")["curve"]["splines"][0]["points"][2]["co"].clone();
    assert!((moved[1].as_f64().unwrap() - 1.0).abs() < 1e-5, "{moved}");
    // Select all, subdivide both segments, then toggle cyclic.
    run(&mut doc, "edit.selectAll", json!({}));
    run(&mut doc, "curve.subdivide", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["points"].as_array().unwrap().len(), 5);
    run(&mut doc, "curve.toggleCyclic", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["cyclic"], true);
    run(&mut doc, "curve.select", json!({ "points": [0, 1] }));
    run(&mut doc, "curve.setHandleType", json!({ "kind": "vector" }));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["points"][0]["leftKind"], "vector");
    // Delete takes points in edit mode, not the object.
    run(&mut doc, "edit.delete", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["points"].as_array().unwrap().len(), 3);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["points"].as_array().unwrap().len(), 5);
    run(&mut doc, "mode.shape", json!({}));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "object");
}

#[test]
fn the_move_tool_drags_a_curve_point_in_one_step() {
    let mut doc = SceneDocument::create("Drag.kscene", 1280, 720).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addCurveBezier", json!({}));
    run(&mut doc, "view.resize", json!({ "width": 640, "height": 480 }));
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "view.frameAll", json!({}));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "curve.select", json!({ "points": [0] }));
    let before = object(&doc, "BezierCurve")["curve"]["splines"][0]["points"][0]["co"].clone();
    doc.select_tool("move", 1.0).unwrap();
    let event = |action, x: f64, y: f64| ToolPointer {
        action,
        x,
        y,
        mods: ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: PointerButton::default(),
        clicks: 1,
    };
    doc.pointer(&event(PointerAction::Down, 300.0, 240.0)).unwrap();
    doc.pointer(&event(PointerAction::Drag, 340.0, 200.0)).unwrap();
    doc.pointer(&event(PointerAction::Up, 340.0, 200.0)).unwrap();
    let after = object(&doc, "BezierCurve")["curve"]["splines"][0]["points"][0]["co"].clone();
    assert_ne!(before, after);
    assert!(after[0].as_f64().unwrap() > before[0].as_f64().unwrap(), "{before} → {after}");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"]["splines"][0]["points"][0]["co"], before);
    // A click with the select tool picks the nearest point.
    doc.select_tool("select", 1.0).unwrap();
    run(&mut doc, "curve.select", json!({ "points": [] }));
    doc.pointer(&event(PointerAction::Down, 2.0, 2.0)).unwrap();
    doc.pointer(&event(PointerAction::Up, 638.0, 478.0)).unwrap();
    assert_eq!(doc.inspect().unwrap()["mode"]["points"], json!([0, 1]), "a box takes every point inside");
}

#[test]
fn convert_curve_sources_keeps_the_bevel_profile() {
    for names in [["Profile", "Path"], ["Path", "Profile"]] {
        let mut doc = SceneDocument::create("Profile.kscene", 640, 480).unwrap();
        run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
        run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
        run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile" }));
        let before = doc.scene().object_named("Path").unwrap().evaluated_mesh(doc.scene()).unwrap();
        assert!(!before.faces.is_empty());

        run(&mut doc, "object.convertToMesh", json!({ "objects": names }));
        let mesh = doc.scene().object_named("Path").unwrap().mesh().unwrap();
        assert_eq!(mesh.faces.len(), before.faces.len(), "the converted tube lost its bevel");
        assert!(mesh.positions == before.positions);
        assert!(doc.scene().object_named("Profile").unwrap().mesh().is_some());
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(object(&doc, "Profile")["kind"], "curve");
        assert_eq!(object(&doc, "Path")["kind"], "curve");
    }
}

#[test]
fn convert_curve_sources_keeps_text_on_its_path() {
    for names in [["Path", "Text"], ["Text", "Path"]] {
        let mut doc = SceneDocument::create("Letters.kscene", 640, 480).unwrap();
        run(&mut doc, "object.addCurveCircle", json!({ "name": "Path", "radius": 3 }));
        run(&mut doc, "object.addText", json!({}));
        run(&mut doc, "text.set", json!({ "object": "Text", "followCurve": "Path" }));
        let before = doc.scene().object_named("Text").unwrap().evaluated_mesh(doc.scene()).unwrap();
        assert!(!before.positions.is_empty());

        run(&mut doc, "object.convertToMesh", json!({ "objects": names }));
        let mesh = doc.scene().object_named("Text").unwrap().mesh().unwrap();
        assert!(mesh.positions == before.positions, "the converted letters lost their path");
        assert!(doc.scene().object_named("Path").unwrap().mesh().is_some());
    }
}

fn conversion_input(doc: &SceneDocument, params: Value, name: &str) -> kition_kit::Premise {
    let under = doc.under("object.convertToMesh", &params).unwrap().unwrap();
    let id = json!(format!("object:{}", doc.scene().object_named(name).unwrap().id));
    let source = under.premises.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("the conversion did not hold {name}"));
    assert_eq!(under.premises.len(), 2, "only the converted object and its source");
    source.clone()
}

#[test]
fn convert_guard_holds_the_bevel_profile_and_its_scale() {
    let mut doc = SceneDocument::create("Profile.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile" }));
    let params = json!({ "objects": "Path" });
    let source = conversion_input(&doc, params.clone(), "Profile");
    assert_eq!(source.fields.unwrap(), ["data"]);
    assert_eq!(source.positions.unwrap(), ["scale"]);

    let before = doc.scene().object_named("Path").unwrap().evaluated_mesh(doc.scene()).unwrap();
    run(&mut doc, "object.transform", json!({ "objects": "Profile", "scale": [2, 2, 2] }));
    run(&mut doc, "object.convertToMesh", params);
    assert!(doc.scene().object_named("Path").unwrap().mesh().unwrap().positions != before.positions);
}

#[test]
fn convert_guard_reads_only_the_taper_data() {
    let mut doc = SceneDocument::create("Taper.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Taper" }));
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelDepth": 0.1, "taperObject": "Taper" }));
    run(&mut doc, "select.objects", json!({ "objects": "Path" }));
    let source = conversion_input(&doc, json!({}), "Taper");
    assert_eq!(source.fields.unwrap(), ["data"]);
    assert!(source.positions.unwrap().is_empty());
}

#[test]
fn convert_guard_holds_the_text_path_even_when_it_is_also_converted() {
    let mut doc = SceneDocument::create("Letters.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Path", "radius": 3 }));
    run(&mut doc, "object.addText", json!({}));
    run(&mut doc, "text.set", json!({ "object": "Text", "followCurve": "Path" }));
    let path = conversion_input(&doc, json!({ "objects": "Text" }), "Path");
    assert_eq!(path.fields.unwrap(), ["data"]);
    assert_eq!(path.positions.unwrap(), ["scale"]);

    let both = conversion_input(&doc, json!({ "objects": ["Path", "Text"] }), "Path");
    assert_eq!(both.fields.unwrap(), ["data", "modifiers", "name"]);
    assert_eq!(both.positions.unwrap(), ["scale"]);
}

#[test]
fn convert_release_keeps_the_remaining_curve_writable() {
    let mut doc = SceneDocument::create("Profile.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Taper" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile", "taperObject": "Taper" }));
    let before = object(&doc, "Path")["curve"].clone();
    run(&mut doc, "object.convertToMesh", json!({ "objects": "Profile" }));
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "Path")["curve"], before);
    run(&mut doc, "edit.redo", json!({}));
    let mut back = SceneDocument::open("Profile.kscene", &doc.save_file(None).unwrap()).unwrap();
    let mut read = object(&back, "Path")["curve"].clone();
    assert_eq!(read["taperObject"], before["taperObject"]);
    read["object"] = json!("Path");
    back.execute("curve.set", read).expect("cannot write back the curve after converting its profile");
    run(&mut back, "object.convertToMesh", json!({ "objects": "Taper" }));
    assert!(back.scene().object_named("Path").unwrap().shape_sources().is_empty());
}

fn text_with_path() -> SceneDocument {
    let mut doc = SceneDocument::create("Path.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Path" }));
    run(&mut doc, "object.addText", json!({ "name": "Label", "followCurve": "Path" }));
    doc
}

#[test]
fn convert_release_keeps_the_remaining_text_writable() {
    let mut doc = text_with_path();
    run(&mut doc, "object.convertToMesh", json!({ "objects": "Path" }));
    let mut read = object(&doc, "Label")["text"].clone();
    read["object"] = json!("Label");
    doc.execute("text.set", read).expect("cannot write back the text after converting its path");
    assert!(doc.scene().object_named("Label").unwrap().shape_sources().is_empty());
}

#[test]
fn convert_release_guards_the_remaining_text() {
    let doc = text_with_path();
    let label = conversion_input(&doc, json!({ "objects": "Path" }), "Label");
    assert_eq!(label.fields.unwrap(), ["data", "text"]);
    assert!(label.positions.unwrap().is_empty());
}

#[test]
fn texts_are_typed_into_and_converted() {
    let mut doc = SceneDocument::create("Text.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addText", json!({}));
    assert_eq!(object(&doc, "Text")["text"]["text"], "Text");
    run(&mut doc, "text.set", json!({ "extrude": 0.1, "align": "center" }));
    let (vertices, faces) = evaluated(&doc, "Text");
    assert!(vertices > 900 && faces > 0, "{vertices} {faces}");
    // Text edit mode takes typed text and editing keys.
    run(&mut doc, "mode.shape", json!({}));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "textEdit");
    assert!(doc.state(0.0, 0.0, ToolMods::default(), 1.0).wants_text);
    KitTools::text(&mut doc, "!", 1.0).unwrap();
    doc.key("Enter", ToolMods::default(), 1.0).unwrap();
    KitTools::text(&mut doc, "Hi", 1.0).unwrap();
    assert_eq!(object(&doc, "Text")["text"]["text"], "Text!\nHi");
    doc.key("ArrowUp", ToolMods::default(), 1.0).unwrap();
    doc.key("Backspace", ToolMods::default(), 1.0).unwrap();
    assert_eq!(object(&doc, "Text")["text"]["text"], "Txt!\nHi");
    run(&mut doc, "text.caret", json!({ "place": "end" }));
    run(&mut doc, "text.delete", json!({ "count": 3 }));
    assert_eq!(object(&doc, "Text")["text"]["text"], "Txt!");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "Text")["text"]["text"], "Txt!\nHi");
    doc.key("Escape", ToolMods::default(), 1.0).unwrap();
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "object");
    assert!(!doc.state(0.0, 0.0, ToolMods::default(), 1.0).wants_text);
    // An agent types without the edit mode.
    run(&mut doc, "text.insert", json!({ "object": "Text", "text": "!" }));
    assert_eq!(object(&doc, "Text")["text"]["text"], "Txt!\nHi!");

    let bytes = doc.save_file(None).unwrap();
    let back = SceneDocument::open("Text.kscene", &bytes).unwrap();
    assert_eq!(object(&back, "Text")["text"], object(&doc, "Text")["text"]);

    // Convert to mesh keeps the shape.
    let before = evaluated(&doc, "Text");
    run(&mut doc, "select.objects", json!({ "objects": "Text" }));
    run(&mut doc, "object.convertToMesh", json!({}));
    let converted = object(&doc, "Text");
    assert_eq!(converted["kind"], "mesh");
    assert_eq!(converted["mesh"]["vertices"].as_u64().unwrap(), before.0);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "Text")["kind"], "text");
}

#[test]
fn extrude_profile_keeps_the_width_of_a_bevelled_line() {
    let mut doc = SceneDocument::create("Line.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    let line = json!({"kind":"poly", "points":[{"co":[-1,0,0],"radius":0.25},{"co":[0,0,0],"radius":0.25}]});
    run(&mut doc, "curve.setSplines", json!({"splines":[line]}));
    run(&mut doc, "curve.set", json!({"bevelDepth":0.4}));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "curve.select", json!({"points":[1]}));
    run(&mut doc, "curve.extrude", json!({}));
    let mesh = doc.scene().object_named("BezierCurve").unwrap().evaluated_mesh(doc.scene()).unwrap();
    let radius = mesh.positions.iter().filter(|v| (v.x - 1.0).abs() < 1e-5).map(|v| v.y.hypot(v.z)).fold(0.0_f32, f32::max);
    assert!((radius - 0.1).abs() < 1e-5, "the extruded tube ends at radius {radius}");
}

#[test]
fn extrude_profile_copies_each_end_of_bezier_and_nurbs_splines() {
    let mut doc = SceneDocument::create("Ends.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    let bezier = json!({"kind":"bezier","points":[{"co":[0,0,0],"radius":0.5,"tilt":20},{"co":[1,0,0],"radius":2,"tilt":-45}]});
    let nurbs = json!({"kind":"nurbs","order":2,"points":[{"co":[0,1,0],"weight":3,"radius":2},{"co":[1,1,0],"weight":4,"tilt":30}]});
    run(&mut doc, "curve.setSplines", json!({"splines":[bezier,nurbs]}));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "curve.select", json!({"points":[0,1,2,3]}));
    let result = run(&mut doc, "curve.extrude", json!({"offset":[0,0,1]}));
    assert_eq!(result["points"], json!([0, 3, 4, 7]));
    let splines = |doc: &SceneDocument| object(doc, "BezierCurve")["curve"]["splines"].clone();
    let after = splines(&doc);
    for spline in after.as_array().unwrap() {
        let points = &spline["points"];
        for (new, source) in [(0, 1), (3, 2)] {
            for field in ["radius", "tilt", "weight"] {
                assert_eq!(points[new][field], points[source][field], "extrusion reset {field} at point {new}");
            }
        }
    }
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(splines(&doc)[0]["points"].as_array().unwrap().len(), 2);
    run(&mut doc, "edit.redo", json!({}));
    let reopened = SceneDocument::open("Ends.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(splines(&reopened), after);
}

fn two_splines(cyclic: bool) -> SceneDocument {
    let mut doc = SceneDocument::create("Segments.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    run(
        &mut doc,
        "curve.setSplines",
        json!({ "splines": [
            { "kind": "bezier", "points": [{ "co": [0, 0, 0] }, { "co": [2, 0, 0] }] },
            { "kind": "poly", "cyclic": cyclic, "points": [{ "co": [0, 2, 0] }, { "co": [2, 2, 0] }, { "co": [2, 6, 0] }] }
        ] }),
    );
    run(&mut doc, "mode.shape", json!({}));
    doc
}

#[test]
fn subdivide_across_splines_keeps_the_selected_segment() {
    let mut doc = two_splines(false);
    let before = object(&doc, "BezierCurve")["curve"].clone();
    // Select the Bezier span and only the vertical segment of the polyline.
    run(&mut doc, "curve.select", json!({ "points": [0, 1, 3, 4] }));
    assert_eq!(run(&mut doc, "curve.subdivide", json!({}))["added"], 2);
    let curve = object(&doc, "BezierCurve")["curve"].clone();
    let points = &curve["splines"][1]["points"];
    assert_eq!(points[2]["co"], json!([2.0, 4.0, 0.0]), "the vertical segment must get the midpoint");
    assert_eq!(points[1], before["splines"][1]["points"][1]);
    assert_eq!(curve["splines"][0]["points"].as_array().unwrap().len(), 3);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"], before);
    run(&mut doc, "edit.redo", json!({}));
    assert_eq!(object(&doc, "BezierCurve")["curve"], curve);
    let back = SceneDocument::open("Segments.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(object(&back, "BezierCurve")["curve"], curve);
}

#[test]
fn subdivide_across_splines_includes_the_closing_segment() {
    let mut doc = two_splines(true);
    run(&mut doc, "edit.selectAll", json!({}));
    let result = run(&mut doc, "curve.subdivide", json!({}));
    assert_eq!(result["added"], 4, "split the Bezier span and all three sides of the triangle");
    let curve = object(&doc, "BezierCurve")["curve"].clone();
    assert_eq!(curve["splines"][1]["points"][5]["co"], json!([1.0, 4.0, 0.0]));
}

fn check_split_shape(doc: &mut SceneDocument, name: &str) {
    let sample = |doc: &SceneDocument| {
        let mut curve: kition_scene_model::Curve = serde_json::from_value(object(doc, name)["curve"].clone()).unwrap();
        curve.recalculate_handles();
        curve.evaluated_splines().remove(0).0
    };
    let before = sample(doc);
    run(doc, "mode.shape", json!({}));
    run(doc, "curve.select", json!({ "points": [0, 1] }));
    assert_eq!(run(doc, "curve.subdivide", json!({}))["added"], 1);
    let after = sample(doc);
    // The first span now has two sets of twelve samples. The others still have one each.
    assert_eq!(after.len(), before.len() + 12);
    for (i, point) in before.iter().enumerate() {
        let j = if i < 12 { i * 2 } else { i + 12 };
        assert!(point.distance(after[j]) < 1e-5, "{name} changed at sample {i}: {point:?} became {:?}", after[j]);
    }
}

#[test]
fn subdivide_bezier_keeps_the_circle_and_its_neighbouring_spans() {
    let mut doc = SceneDocument::create("Circle.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveCircle", json!({}));
    check_split_shape(&mut doc, "BezierCircle");
}

#[test]
fn subdivide_bezier_keeps_a_vector_handle_opposite_a_free_handle() {
    let mut doc = SceneDocument::create("Arch.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    let points = json!([{ "co": [0, 0, 0], "rightKind": "vector" }, { "co": [3, 0, 0], "left": [3, 4, 0] }]);
    run(&mut doc, "curve.setSplines", json!({ "splines": [{ "kind": "bezier", "points": points }] }));
    check_split_shape(&mut doc, "BezierCurve");
}

#[test]
fn subdivide_bezier_keeps_straight_vector_handles_editable() {
    let mut doc = SceneDocument::create("Line.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    let points = json!([{ "co": [0, 0, 0], "rightKind": "vector" }, { "co": [3, 0, 0], "leftKind": "vector" }]);
    run(&mut doc, "curve.setSplines", json!({ "splines": [{ "kind": "bezier", "points": points }] }));
    check_split_shape(&mut doc, "BezierCurve");
    let curve = object(&doc, "BezierCurve")["curve"].clone();
    assert_eq!(curve["splines"][0]["points"][0]["rightKind"], "vector");
    assert_eq!(curve["splines"][0]["points"][2]["leftKind"], "vector");
}

#[test]
fn subdivide_bezier_keeps_an_aligned_handle_beside_a_vector_one_at_an_end() {
    let first =
        json!([{ "co": [0, 0, 0], "leftKind": "vector", "right": [1, 0, 0], "rightKind": "aligned" }, { "co": [3, 0, 0], "left": [3, 4, 0] }]);
    let last = json!([{ "co": [0, 0, 0], "right": [0, 4, 0] }, { "co": [3, 0, 0], "left": [2, 0, 0], "leftKind": "aligned", "rightKind": "vector" }]);
    for (points, middle, end, side, handle) in
        [(first, [1.875, 1.5, 0.0], 0, "right", [0.5, 0.0, 0.0]), (last, [1.125, 1.5, 0.0], 2, "left", [2.5, 0.0, 0.0])]
    {
        let mut doc = SceneDocument::create("End.kscene", 1280, 720).unwrap();
        run(&mut doc, "object.addCurveBezier", json!({}));
        run(&mut doc, "curve.setSplines", json!({ "splines": [{ "kind": "bezier", "points": points }] }));
        check_split_shape(&mut doc, "BezierCurve");
        let split = object(&doc, "BezierCurve")["curve"]["splines"][0]["points"].clone();
        assert_eq!(split[1]["co"], json!(middle));
        assert_eq!(split[end][side], json!(handle), "the handle turned to the new point");
    }
}

#[test]
fn subdivide_splits_the_one_segment_of_a_closed_pair_once() {
    let mut doc = SceneDocument::create("Pair.kscene", 1280, 720).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({}));
    let pair = json!([{ "kind": "poly", "cyclic": true, "points": [{ "co": [0, 0, 0] }, { "co": [2, 0, 0] }] }]);
    run(&mut doc, "curve.setSplines", json!({ "splines": pair }));
    run(&mut doc, "mode.shape", json!({}));
    run(&mut doc, "edit.selectAll", json!({}));
    assert_eq!(run(&mut doc, "curve.subdivide", json!({}))["added"], 1);
    let points = object(&doc, "BezierCurve")["curve"]["splines"][0]["points"].clone();
    let places: Vec<Value> = points.as_array().unwrap().iter().map(|point| point["co"].clone()).collect();
    assert_eq!(places, [json!([0.0, 0.0, 0.0]), json!([1.0, 0.0, 0.0]), json!([2.0, 0.0, 0.0])]);
}

#[test]
fn convert_guard_holds_the_animation_that_scales_the_bevel_profile() {
    let mut doc = SceneDocument::create("Profile.kscene", 640, 480).unwrap();
    run(&mut doc, "object.addCurveBezier", json!({ "name": "Path" }));
    run(&mut doc, "object.addCurveCircle", json!({ "name": "Profile", "radius": 0.1 }));
    run(&mut doc, "curve.set", json!({ "object": "Path", "bevelObject": "Profile" }));
    run(&mut doc, "animation.insertKey", json!({ "objects": "Profile", "properties": ["scale"], "frame": 1 }));
    let fields = |doc: &SceneDocument, id: Value| {
        let under = doc.under("object.convertToMesh", &json!({ "objects": "Path" })).unwrap().unwrap();
        under.premises.into_iter().find(|premise| premise.id == id).and_then(|premise| premise.fields).unwrap_or_default()
    };
    let profile = json!(format!("object:{}", doc.scene().object_named("Profile").unwrap().id));
    assert!(fields(&doc, profile.clone()).iter().any(|field| field == "animation"), "the size comes from its keys");
    run(&mut doc, "nla.pushDown", json!({ "object": "Profile", "name": "Grow" }));
    let held = fields(&doc, profile);
    assert!(held.iter().any(|field| field == "nla") && held.iter().any(|field| field == "nlaAction"), "{held:?}");
    assert!(fields(&doc, json!("scene")).iter().any(|field| field == "actions"), "and from the action its strip plays");
}

#[test]
fn spline_ik_conversion_keeps_the_whole_batch_until_the_path_is_released() {
    let mut doc = SceneDocument::create("Rig.kscene", 320, 180).unwrap();
    run(&mut doc, "object.addCurvePath", json!({ "name": "Path", "location": [0, 5, 0] }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "object.addText", json!({ "name": "Label" }));
    run(&mut doc, "constraint.add", json!({ "object": "Rig", "bone": "Bone", "kind": "splineIk", "target": "Path", "chain": 1 }));
    let before = doc.save_file(None).unwrap();
    let batch = json!({ "objects": ["Label", "Path"] });
    let error = doc.execute("object.convertToMesh", batch.clone()).unwrap_err();
    assert!(error.contains("Spline IK") && error.contains("Path") && error.contains("Bone"), "{error}");
    assert_eq!(doc.save_file(None).unwrap(), before);
    run(&mut doc, "constraint.remove", json!({ "object": "Rig", "bone": "Bone", "index": 0 }));
    run(&mut doc, "object.convertToMesh", batch);
    for name in ["Label", "Path"] {
        assert!(doc.scene().object_named(name).unwrap().mesh().is_some());
    }
}
