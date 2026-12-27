//! UV editing, the knife, and edge slide, through commands.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn editing_cube() -> SceneDocument {
    let mut doc = SceneDocument::create("Untitled.kscene", 400, 300).unwrap();
    let mut doc = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    run(&mut doc, "select.objects", json!({ "objects": "Cube" }));
    run(&mut doc, "mode.set", json!({ "mode": "edit" }));
    doc
}

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn mesh(doc: &SceneDocument) -> Value {
    doc.inspect().unwrap()["objects"][0]["mesh"].clone()
}

#[test]
fn seams_unwrap_and_pins() {
    let mut doc = editing_cube();
    // Every edge a seam: six islands.
    let marked = run(&mut doc, "mesh.markSeam", json!({}));
    assert_eq!(marked["seams"], 12);
    let done = run(&mut doc, "uv.unwrap", json!({ "margin": 0.05 }));
    assert_eq!(done["charts"], 6);
    let layout = run(&mut doc, "uv.layout", json!({}));
    assert_eq!(layout["faces"].as_array().unwrap().len(), 6);
    assert_eq!(layout["seams"].as_array().unwrap().len(), 12);
    for uv in layout["faces"].as_array().unwrap().iter().flat_map(|face| face["uvs"].as_array().unwrap().clone()) {
        let (u, v) = (uv[0].as_f64().unwrap(), uv[1].as_f64().unwrap());
        assert!((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v));
    }
    run(&mut doc, "mesh.clearSeam", json!({}));
    assert_eq!(run(&mut doc, "uv.layout", json!({}))["seams"].as_array().unwrap().len(), 0);
    run(&mut doc, "mesh.select", json!({ "vertices": [0, 1] }));
    run(&mut doc, "uv.pin", json!({}));
    assert_eq!(run(&mut doc, "uv.layout", json!({ "all": true }))["pinned"], json!([0, 1]));
    run(&mut doc, "mesh.select", json!({ "vertices": [0] }));
    run(&mut doc, "uv.unpin", json!({}));
    assert_eq!(run(&mut doc, "uv.layout", json!({ "all": true }))["pinned"], json!([1]));
    // The file keeps seams and pins.
    run(&mut doc, "mesh.select", json!({ "vertices": [0, 1, 2, 3] }));
    run(&mut doc, "mesh.markSeam", json!({}));
    let mut reopened = SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap();
    run(&mut reopened, "select.objects", json!({ "objects": "Cube" }));
    run(&mut reopened, "mode.set", json!({ "mode": "edit" }));
    let layout = run(&mut reopened, "uv.layout", json!({ "all": true }));
    assert_eq!(layout["seams"].as_array().unwrap().len(), 4);
    assert_eq!(layout["pinned"], json!([1]));
}

#[test]
fn moving_turning_and_scaling_coordinates() {
    let mut doc = editing_cube();
    run(&mut doc, "mesh.select", json!({ "faces": [5] }));
    let before = run(&mut doc, "uv.layout", json!({}))["faces"][0]["uvs"].clone();
    run(&mut doc, "uv.translate", json!({ "offset": [0.1, -0.2] }));
    let after = run(&mut doc, "uv.layout", json!({}))["faces"][0]["uvs"].clone();
    for (old, new) in before.as_array().unwrap().iter().zip(after.as_array().unwrap()) {
        assert!((new[0].as_f64().unwrap() - old[0].as_f64().unwrap() - 0.1).abs() < 1e-5);
        assert!((new[1].as_f64().unwrap() - old[1].as_f64().unwrap() + 0.2).abs() < 1e-5);
    }
    // A half turn about the island's centre, twice, comes back.
    run(&mut doc, "uv.rotate", json!({ "angle": 180 }));
    run(&mut doc, "uv.rotate", json!({ "angle": 180 }));
    run(&mut doc, "uv.scale", json!({ "factor": 2 }));
    run(&mut doc, "uv.scale", json!({ "factor": [0.5, 0.5] }));
    let back = run(&mut doc, "uv.layout", json!({}))["faces"][0]["uvs"].clone();
    for (a, b) in after.as_array().unwrap().iter().zip(back.as_array().unwrap()) {
        assert!((a[0].as_f64().unwrap() - b[0].as_f64().unwrap()).abs() < 1e-4 && (a[1].as_f64().unwrap() - b[1].as_f64().unwrap()).abs() < 1e-4);
    }
    // Every step undoes.
    for _ in 0..5 {
        run(&mut doc, "edit.undo", json!({}));
    }
    assert_eq!(run(&mut doc, "uv.layout", json!({}))["faces"][0]["uvs"], before);
    assert!(doc.execute("uv.translate", json!({ "offset": [1] })).is_err());
}

#[test]
fn the_knife_cuts_across_the_top() {
    let mut doc = editing_cube();
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "edit.selectAll", json!({ "action": "deselect" }));
    let cut = run(&mut doc, "mesh.knife", json!({ "points": [[-2, 0, 1], [2, 0, 1]] }));
    assert_eq!(cut["vertices"].as_array().unwrap().len(), 2);
    let after = mesh(&doc);
    assert_eq!((after["vertices"].as_u64(), after["faces"].as_u64()), (Some(10), Some(7)));
    assert!(doc.check().is_empty(), "{:?}", doc.check());
    // A line that misses the cube cuts nothing and changes nothing.
    assert!(doc.execute("mesh.knife", json!({ "points": [[5, 5, 1], [6, 5, 1]] })).is_err());
    assert_eq!(mesh(&doc)["faces"], 7);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(mesh(&doc)["faces"], 6);
    // Through the cube: the bottom is cut too.
    run(&mut doc, "mesh.knife", json!({ "points": [[-2, 0, 1], [2, 0, 1]], "through": true }));
    assert_eq!(mesh(&doc)["faces"], 10);
}

#[test]
fn edge_slide_moves_a_loop() {
    let mut doc = editing_cube();
    let cut = run(&mut doc, "mesh.loopCut", json!({ "edge": [0, 1] }));
    let ring = cut["vertices"].clone();
    run(&mut doc, "mesh.select", json!({ "vertices": ring }));
    let slid = run(&mut doc, "mesh.edgeSlide", json!({ "factor": 0.5 }));
    assert_eq!(slid["moved"], 4);
    assert!(doc.execute("mesh.edgeSlide", json!({ "factor": 3 })).is_err());
    assert!(doc.check().is_empty());
}

#[test]
fn the_knife_and_slide_tools() {
    use kition_kit::tools::{KitTools, PointerAction, PointerButton, ToolMods, ToolPointer};
    let pointer = |action, x: f64, y: f64| ToolPointer {
        action,
        x,
        y,
        mods: ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: PointerButton::default(),
        clicks: 1,
    };
    let mut doc = editing_cube();
    run(&mut doc, "view.resize", json!({ "width": 400, "height": 300 }));
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "edit.selectAll", json!({ "action": "deselect" }));
    assert!(doc.tools().iter().any(|tool| tool.id == "knife"));
    doc.select_tool("knife", 1.0).unwrap();
    // Across the whole view through its middle: the top face's two side edges.
    doc.pointer(&pointer(PointerAction::Down, 5.0, 150.0)).unwrap();
    let response = doc.pointer(&pointer(PointerAction::Move, 395.0, 150.0)).unwrap();
    assert!(response.busy && !response.overlays.is_empty());
    doc.pointer(&pointer(PointerAction::Down, 395.0, 150.0)).unwrap();
    doc.key("Enter", ToolMods::default(), 1.0).unwrap();
    assert_eq!(mesh(&doc)["faces"], 7);
    // Escape forgets an unfinished line.
    doc.pointer(&pointer(PointerAction::Down, 5.0, 100.0)).unwrap();
    doc.key("Escape", ToolMods::default(), 1.0).unwrap();
    assert_eq!(doc.inspect().unwrap()["tool"]["knifePoints"], 0);

    // Slide the loop a loop cut makes: one undo step per drag.
    let mut doc = editing_cube();
    let ring = run(&mut doc, "mesh.loopCut", json!({ "edge": [0, 1] }))["vertices"].clone();
    run(&mut doc, "mesh.select", json!({ "vertices": ring }));
    doc.select_tool("slide", 1.0).unwrap();
    let before = doc.save_file(None).unwrap();
    doc.pointer(&pointer(PointerAction::Down, 100.0, 100.0)).unwrap();
    doc.pointer(&pointer(PointerAction::Drag, 200.0, 100.0)).unwrap();
    doc.pointer(&pointer(PointerAction::Up, 200.0, 100.0)).unwrap();
    assert_ne!(doc.save_file(None).unwrap(), before);
    run(&mut doc, "edit.undo", json!({}));
    let back = doc.save_file(None).unwrap();
    assert_eq!(
        SceneDocument::open("a.kscene", &back).unwrap().inspect().unwrap()["objects"],
        SceneDocument::open("b.kscene", &before).unwrap().inspect().unwrap()["objects"]
    );
}

// Faces 4 and 5 are the starter cube's bottom and top. Together they use all eight vertices.
#[test]
fn named_uv_faces_keep_the_four_sides_unchanged() {
    let mut doc = editing_cube();
    let layout = |doc: &mut SceneDocument| run(doc, "uv.layout", json!({"all": true}))["faces"].clone();
    let before = layout(&mut doc);
    for (command, mut params) in [
        ("uv.translate", json!({"offset": [0.25, 0.5]})),
        ("uv.rotate", json!({"angle": 90, "pivot": [0.5, 0.5]})),
        ("uv.scale", json!({"factor": [2, 0.5]})),
    ] {
        params["elements"] = json!({"object": "Cube", "faces": [4, 5]});
        let result = run(&mut doc, command, params);
        assert_eq!(result["corners"], 8, "{command} moved more than the named faces");
        let after = layout(&mut doc);
        for face in 0..4 {
            assert_eq!(after[face]["uvs"], before[face]["uvs"]);
        }
        for face in [4, 5] {
            assert_ne!(after[face]["uvs"], before[face]["uvs"]);
        }
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(layout(&mut doc), before);
        run(&mut doc, "edit.redo", json!({}));
        assert_eq!(layout(&mut doc), after);
        let mut reopened = doc.reopen("UV.kscene").unwrap();
        run(&mut reopened, "mode.set", json!({"mode": "edit"}));
        let saved = layout(&mut reopened);
        for face in 0..6 {
            assert_eq!(saved[face]["uvs"], after[face]["uvs"]);
        }
        run(&mut doc, "edit.undo", json!({}));
    }
}

#[test]
fn named_uv_faces_relax_only_the_island_with_a_moved_pin() {
    let mut doc = editing_cube();
    run(&mut doc, "mesh.markSeam", json!({}));
    run(&mut doc, "uv.pin", json!({"elements": {"object": "Cube", "vertices": [0]}}));
    run(&mut doc, "uv.liveUnwrap", json!({"on": true}));
    let before = run(&mut doc, "uv.layout", json!({"all": true}));
    let params = json!({"elements": {"object": "Cube", "faces": [4, 5]}, "offset": [0.25, 0.5]});
    let result = run(&mut doc, "uv.translate", params);
    // Vertex 0 belongs to three islands, but only the bottom pin moved.
    assert_eq!(result["charts"], 1, "relaxed an unselected side sharing the pin");
    assert_eq!(result["corners"], 8);
    let after = run(&mut doc, "uv.layout", json!({"all": true}));
    for face in 0..4 {
        assert_eq!(after["faces"][face]["uvs"], before["faces"][face]["uvs"]);
    }
    assert_ne!(after["faces"][4]["uvs"], before["faces"][4]["uvs"]);
}

#[test]
fn named_uv_faces_reject_a_drag_for_a_different_face_selection() {
    let mut doc = editing_cube();
    let before = run(&mut doc, "uv.layout", json!({}));
    assert_eq!(before["faces"].as_array().unwrap().len(), 6);
    let mut params = json!({"source": before["source"], "offset": [0.2, 0.3], "elements": {"object": "Cube", "faces": [4, 5]}});
    assert!(doc.execute("uv.translate", params.clone()).is_err(), "accepted a drag for all six faces");
    assert_eq!(run(&mut doc, "uv.layout", json!({})), before);
    params["elements"]["faces"] = json!([0, 1, 2, 3, 4, 5]);
    assert_eq!(run(&mut doc, "uv.translate", params)["corners"], 24);
}

#[test]
fn named_uv_faces_take_a_live_pin_along_with_their_island() {
    let mut doc = editing_cube();
    // Two triangles that are one island, with a pin on a corner of both.
    let square = json!({
        "positions": [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]],
        "faces": [[0, 1, 2], [0, 2, 3]],
        "faceUvs": [[[0, 0], [1, 0], [1, 1]], [[0, 0], [1, 1], [0, 1]]],
    });
    run(&mut doc, "mesh.setGeometry", square);
    run(&mut doc, "uv.pin", json!({ "elements": { "object": "Cube", "vertices": [0] } }));
    run(&mut doc, "uv.liveUnwrap", json!({ "on": true }));
    let before = run(&mut doc, "uv.layout", json!({ "all": true }));
    let moved = run(&mut doc, "uv.translate", json!({ "elements": { "object": "Cube", "faces": [0] }, "offset": [0.25, 0] }));
    assert_eq!(moved["charts"], 1);
    let after = run(&mut doc, "uv.layout", json!({ "all": true }));
    let corners = |layout: &Value| -> Vec<[f64; 2]> {
        let faces = layout["faces"].as_array().unwrap().iter();
        faces.flat_map(|face| face["uvs"].as_array().unwrap()).map(|uv| [uv[0].as_f64().unwrap(), uv[1].as_f64().unwrap()]).collect()
    };
    // One pin holds the island's place, so the whole island goes along with it.
    let expected: Vec<[f64; 2]> = corners(&before).into_iter().map(|[u, v]| [u + 0.25, v]).collect();
    assert_eq!(corners(&after), expected);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(corners(&run(&mut doc, "uv.layout", json!({ "all": true }))), corners(&before));
}

#[test]
fn named_uv_faces_are_another_live_drag_than_their_vertices() {
    let mut doc = editing_cube();
    run(&mut doc, "mesh.select", json!({ "faces": [4] }));
    run(&mut doc, "uv.liveUnwrap", json!({ "on": true }));
    let drag = run(&mut doc, "uv.preview", json!({ "offset": [0.2, 0.3] }));
    let params = json!({ "source": drag["source"], "offset": [0.2, 0.3] });
    let mut named = params.clone();
    named["elements"] = json!({ "object": "Cube", "faces": [4] });
    let before = run(&mut doc, "uv.layout", json!({ "all": true }))["faces"].clone();
    assert!(doc.execute("uv.translate", named).is_err(), "the preview moved the corners of the sides too");
    assert_eq!(run(&mut doc, "uv.layout", json!({ "all": true }))["faces"], before);
    run(&mut doc, "uv.translate", params);
    let after = run(&mut doc, "uv.layout", json!({ "all": true }))["faces"].clone();
    for (face, shown) in after.as_array().unwrap().iter().zip(drag["faces"].as_array().unwrap()) {
        assert_eq!(face["uvs"], shown["uvs"], "what the drag showed is what it does");
    }
}

#[test]
fn uv_scope_unwrap_respects_explicit_vertices_on_another_mesh() {
    use kition_kit::session::KitSessionDocument;

    let mut doc = SceneDocument::create("Named.kscene", 400, 300).unwrap();
    run(&mut doc, "object.addCube", json!({"name":"Other","location":[4,0,0]}));
    run(&mut doc, "mode.set", json!({"mode":"edit","object":"Other"}));
    run(&mut doc, "mesh.select", json!({"vertices":[0]}));
    run(&mut doc, "mesh.markSeam", json!({"elements":{"object":"Cube"}}));
    let editor = run(&mut doc, "uv.layout", json!({"all":true}));
    let before = doc.save_file(None).unwrap();
    for vertices in [json!([]), json!([0]), json!([0, 1])] {
        for method in ["angleBased", "conformal", "minimumStretch"] {
            let request = json!({"method":method,"elements":{"object":"Cube","vertices":vertices}});
            assert!(doc.execute("uv.unwrap", request).is_err(), "unwrapped the whole cube for {vertices} with {method}");
            assert_eq!(doc.save_file(None).unwrap(), before);
            assert_eq!(run(&mut doc, "uv.layout", json!({"all":true})), editor);
        }
    }
    let agent = kition_kit::kdm::Origin::agent("agent:unwrap");
    let cube = format!("object:{}", doc.scene().object_named("Cube").unwrap().id);
    assert!(doc.execute_as("uv.unwrap", json!({"id":cube,"vertices":[0,1]}), &agent).is_err());
    assert_eq!(doc.save_file(None).unwrap(), before);
    let one = run(&mut doc, "uv.unwrap", json!({"elements":{"object":"Cube","vertices":[0,1,2,3]}}));
    assert_eq!(one["faces"], 1);
    let all = doc.execute_as("uv.unwrap", json!({"id":cube}), &agent).unwrap();
    assert_eq!(all["faces"], 6);
    assert_eq!(run(&mut doc, "uv.layout", json!({"all":true}))["faces"], editor["faces"]);
}
