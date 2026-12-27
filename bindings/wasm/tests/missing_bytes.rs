//! A scene whose named bytes are not here (opened from a file sent without them, or before the
//! host's store hands them over): a mesh reads as empty, an image as no picture. A command that
//! would work on the empty reading is refused by name before it changes anything, by a person and
//! by an agent; what leaves the geometry alone runs; pictures and exports are refused for what
//! they draw; and once the bytes come, everything runs on the mesh the scene always named.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::diagnostics::Severity;
use kition_kit::kdm::Origin;
use kition_kit::session::{__export_changes, __snapshot, __version, KitSessionDocument};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn refused(doc: &mut SceneDocument, command: &str, params: Value) -> String {
    let version = KitSessionDocument::session(doc).version();
    let state = doc.editor_state();
    let answer = doc.execute(command, params.clone());
    let error = answer.expect_err(&format!("{command} {params} ran"));
    assert_eq!(KitSessionDocument::session(doc).version(), version, "{command} changed something");
    assert_eq!(doc.editor_state(), state, "{command} moved the editor state");
    assert!(!doc.dirty(), "{command} left an unsaved change");
    error
}

fn id(doc: &SceneDocument, name: &str) -> u32 {
    doc.scene().object_named(name).unwrap().id
}

/// The assets of `doc` named `label` in its list (`Body mesh`, `wood.png`).
fn assets(doc: &SceneDocument, label: &str) -> Vec<String> {
    let list = doc.asset_list();
    let named = list.as_array().unwrap().iter().filter(|asset| asset["name"] == label);
    named.map(|asset| asset["asset"].as_str().unwrap().to_owned()).collect()
}

/// `doc`'s scene opened where only the bytes of `held` (by their labels) are.
fn without(doc: &SceneDocument, held: &[&str]) -> SceneDocument {
    let mut peer = SceneDocument::open_with_kdm_state("Sent.kscene", &[], &__snapshot(doc).unwrap(), &[]).unwrap();
    for label in held {
        for asset in assets(doc, label) {
            peer.add_asset(&asset, &doc.asset_bytes(&asset)).unwrap();
        }
    }
    peer
}

/// A scene of two meshes, `Part` (a cube) and `Body` (a sphere).
fn scene() -> SceneDocument {
    let mut doc = SceneDocument::create("Sent.kscene", 320, 180).unwrap();
    run(&mut doc, "object.rename", json!({ "object": "Cube", "name": "Part" }));
    run(&mut doc, "object.addUvSphere", json!({ "name": "Body", "location": [3, 0, 0], "segments": 12, "rings": 8 }));
    doc
}

fn png(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[shade, 40, 90, 255].repeat(4)).unwrap();
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { char::from(TABLE[((n >> shift) & 63) as usize]) } else { '=' });
        }
    }
    out
}

#[test]
fn join_does_not_write_the_empty_reading_of_a_missing_mesh_over_it() {
    let doc = scene();
    let mut sent = without(&doc, &["Part mesh"]);
    let named = assets(&sent, "Body mesh");
    assert_eq!(named, assets(&doc, "Body mesh"));
    run(&mut sent, "select.objects", json!({ "objects": ["Body", "Part"] }));
    let error = refused(&mut sent, "object.join", json!({}));
    assert!(error.starts_with("not-allowed: the mesh of \"Body\" is not on this computer"), "{error}");
    assert!(error.contains("Send a copy"), "the refusal says how to get it: {error}");
    let agent = sent.execute_as("object.join", json!({}), &Origin::agent("agent:test")).unwrap_err();
    assert!(agent.contains("the mesh of \"Body\""), "{agent}");
    assert_eq!(assets(&sent, "Body mesh"), named, "the scene still names the mesh it lacks");
    // The bytes come: the join takes the whole mesh.
    assert!(sent.add_blobs(&doc.asset_bundle()).unwrap());
    let vertices = |doc: &SceneDocument, name: &str| doc.scene().object_named(name).unwrap().mesh().unwrap().positions.len();
    let whole = vertices(&sent, "Part") + vertices(&sent, "Body");
    run(&mut sent, "object.join", json!({}));
    assert_eq!(vertices(&sent, "Part"), whole);
}

/// Every kind of command that reads, copies or rewrites a mesh, on the object whose mesh is not here.
#[test]
fn commands_that_read_or_change_a_missing_mesh_are_refused_by_name() {
    let mut doc = scene();
    run(&mut doc, "modifier.add", json!({ "object": "Body", "kind": "subdivision", "levels": 1 }));
    run(&mut doc, "object.transform", json!({ "objects": "Body", "scale": [2, 1, 1] }));
    let mut sent = without(&doc, &["Part mesh"]);
    let body = id(&sent, "Body");
    let calls = [
        ("modifier.apply", json!({ "object": "Body", "index": 0 })),
        ("object.applyTransform", json!({ "objects": "Body" })),
        ("object.originToGeometry", json!({ "objects": "Body" })),
        ("object.convertToMesh", json!({ "objects": "Body" })),
        ("object.shadeSmooth", json!({ "objects": "Body" })),
        ("object.set", json!({ "objects": "Body", "smooth": true })),
        ("mesh.recalculateNormals", json!({ "objects": "Body" })),
        ("mesh.setGeometry", json!({ "object": "Body", "positions": [[0, 0, 0], [1, 0, 0], [0, 1, 0]], "faces": [[0, 1, 2]] })),
        ("mesh.extrude", json!({ "elements": { "object": body, "faces": [0] }, "distance": 1 })),
        ("uv.smartProject", json!({ "objects": "Body" })),
        ("uv.clear", json!({ "objects": "Body" })),
        ("edit.duplicate", json!({ "objects": ["Part", "Body"] })),
        ("mode.set", json!({ "object": "Body", "mode": "edit" })),
        ("vertexGroup.add", json!({ "object": "Body", "name": "Top" })),
        ("shapeKey.add", json!({ "object": "Body", "name": "Tall" })),
        ("object.hop", json!({ "objects": "Body", "to": [6, 0, 0] })),
    ];
    for (command, params) in calls {
        let error = refused(&mut sent, command, params);
        assert!(error.starts_with("not-allowed: the mesh of \"Body\" is not on this computer"), "{command}: {error}");
    }
    assert_eq!(assets(&sent, "Body mesh"), assets(&doc, "Body mesh"));
}

#[test]
fn what_leaves_a_missing_mesh_alone_runs_and_keeps_its_reference() {
    let mut doc = scene();
    run(&mut doc, "object.addEmpty", json!({ "name": "Rig" }));
    let mut sent = without(&doc, &["Part mesh"]);
    let named = assets(&doc, "Body mesh");
    for (command, params) in [
        ("object.rename", json!({ "object": "Body", "name": "Hull" })),
        ("object.transform", json!({ "objects": "Hull", "location": [0, 2, 0], "scale": [2, 2, 2] })),
        ("object.translate", json!({ "objects": "Hull", "offset": [1, 0, 0] })),
        ("object.parent", json!({ "objects": "Hull", "parent": "Rig" })),
        ("animation.insertKey", json!({ "objects": "Hull", "properties": ["location"] })),
        ("material.assign", json!({ "objects": "Hull", "material": "Material" })),
        ("modifier.add", json!({ "object": "Hull", "kind": "subdivision", "levels": 1 })),
        ("object.hide", json!({ "objects": "Hull" })),
        ("object.reveal", json!({ "objects": "Hull" })),
        ("object.shadeSmooth", json!({ "objects": "Part" })),
        ("edit.duplicate", json!({ "objects": "Part" })),
        ("edit.delete", json!({ "objects": "Hull" })),
        ("edit.undo", json!({})),
    ] {
        run(&mut sent, command, params);
        if command != "edit.delete" {
            assert!(assets(&sent, "Hull mesh") == named, "{command}: the scene names the mesh it lacks");
        }
    }
    sent.add_blobs(&doc.asset_bundle()).unwrap();
    assert_eq!(sent.scene().object_named("Hull").unwrap().mesh(), doc.scene().object_named("Body").unwrap().mesh());
}

/// An object that is here, whose modifier reads one that is not: the modifier cannot be applied, the
/// ones before it can.
#[test]
fn a_modifier_that_reads_a_missing_mesh_is_not_applied() {
    let mut doc = scene();
    run(&mut doc, "modifier.add", json!({ "object": "Part", "kind": "triangulate" }));
    run(&mut doc, "modifier.add", json!({ "object": "Part", "kind": "boolean", "operation": "union", "operand": "Body" }));
    let mut sent = without(&doc, &["Part mesh"]);
    for (command, params) in [("modifier.apply", json!({ "object": "Part", "index": 1 })), ("object.convertToMesh", json!({ "objects": "Part" }))] {
        let error = refused(&mut sent, command, params);
        assert!(error.contains("the mesh of \"Body\""), "{command}: {error}");
    }
    run(&mut sent, "modifier.apply", json!({ "object": "Part", "index": 0 }));
    assert_eq!(sent.scene().object_named("Part").unwrap().modifiers.len(), 1);
}

/// Another object that a node group reads through its own input, whatever the input is called: the
/// group's default counts when the modifier sets nothing.
#[test]
fn a_modifier_whose_node_group_reads_a_missing_mesh_is_not_applied() {
    let mut doc = scene();
    let body = id(&doc, "Body");
    let group = run(&mut doc, "node.newGroup", json!({ "object": "Part", "name": "Copy" }));
    run(&mut doc, "node.addInput", json!({ "group": "Copy", "name": "Source", "kind": "object", "default": body }));
    let info = run(&mut doc, "node.addNode", json!({ "group": "Copy", "kind": "objectInfo" }))["node"].clone();
    run(&mut doc, "node.link", json!({ "group": "Copy", "from": group["input"], "fromSocket": "Source", "to": info, "toSocket": "Object" }));
    run(&mut doc, "node.link", json!({ "group": "Copy", "from": info, "fromSocket": "Geometry", "to": group["output"], "toSocket": "Geometry" }));
    let mut sent = without(&doc, &["Part mesh"]);
    let error = refused(&mut sent, "modifier.apply", json!({ "object": "Part", "index": 0 }));
    assert!(error.contains("the mesh of \"Body\""), "{error}");
    // With another object set it does not read Body.
    let mut other = without(&doc, &["Part mesh"]);
    run(&mut other, "object.addCube", json!({ "name": "Near" }));
    let near = id(&other, "Near");
    run(&mut other, "modifier.set", json!({ "object": "Part", "index": 0, "inputs": { "Source": near } }));
    run(&mut other, "modifier.apply", json!({ "object": "Part", "index": 0 }));
}

/// The check reads what the command does: it finds the modifier by its place, its name or its id,
/// and takes the ones above it that are on, and that one itself, on or off.
#[test]
fn a_modifier_is_checked_as_it_is_applied() {
    let mut doc = scene();
    run(&mut doc, "modifier.add", json!({ "object": "Body", "kind": "triangulate" }));
    run(&mut doc, "modifier.add", json!({ "object": "Body", "kind": "displace", "strength": 0.2 }));
    run(&mut doc, "modifier.setImage", json!({ "object": "Body", "index": 1, "base64": base64(&png(90)), "imageName": "bumps.png" }));
    run(&mut doc, "modifier.add", json!({ "object": "Body", "kind": "triangulate" }));
    let modifiers = doc.scene().object_named("Body").unwrap().modifiers.clone();
    let agent = Origin::agent("agent:test");
    for enabled in [true, false] {
        run(&mut doc, "modifier.set", json!({ "object": "Body", "index": 1, "enabled": enabled }));
        let mut sent = without(&doc, &["Part mesh", "Body mesh"]);
        let error = refused(&mut sent, "modifier.apply", json!({ "object": "Body", "index": u32::MAX }));
        assert!(error.contains("Body has no modifier 4294967295"), "{error}");
        for params in [json!({ "object": "Body", "index": 1 }), json!({ "object": "Body", "name": modifiers[1].name })] {
            let error = refused(&mut sent, "modifier.apply", params);
            assert!(error.contains("the image \"bumps.png\""), "enabled: {enabled}: {error}");
        }
        let error = sent.execute_as("modifier.apply", json!({ "id": format!("modifier:{}", modifiers[1].key.unwrap()) }), &agent).unwrap_err();
        assert!(error.contains("the image \"bumps.png\""), "enabled: {enabled}: {error}");
        // The one under it takes it along only when it is on.
        let under = sent.execute("modifier.apply", json!({ "object": "Body", "name": modifiers[2].name }));
        assert_eq!(under.is_ok(), !enabled, "{under:?}");
        // The one above it does not read it.
        for params in [json!({ "object": "Body", "index": 0 }), json!({ "object": "Body", "name": modifiers[0].name })] {
            let mut sent = without(&doc, &["Part mesh", "Body mesh"]);
            run(&mut sent, "modifier.apply", params);
            assert_eq!(sent.scene().object_named("Body").unwrap().modifiers.len(), 2);
        }
        let mut sent = without(&doc, &["Part mesh", "Body mesh"]);
        sent.execute_as("modifier.apply", json!({ "id": format!("modifier:{}", modifiers[0].key.unwrap()) }), &agent).unwrap();
        assert_eq!(sent.scene().object_named("Body").unwrap().modifiers.len(), 2);
    }
}

/// `doc` takes a change another person made with `command`, whose bytes are not here.
fn take_change(doc: &mut SceneDocument, command: &str, params: Value) {
    let mut peer = SceneDocument::open_with_kdm_state("Sent.kscene", &[], &__snapshot(doc).unwrap(), &doc.asset_bundle()).unwrap();
    let version = __version(&peer);
    run(&mut peer, command, params);
    KitSessionDocument::import_changes(doc, &__export_changes(&peer, &version).unwrap()).unwrap();
    assert_eq!(doc.missing_names(), ["Body"], "{command}");
}

fn take_mesh(doc: &mut SceneDocument) {
    take_change(doc, "mesh.setGeometry", json!({ "object": "Body", "positions": [[0, 0, 0], [1, 0, 0], [0, 1, 0]], "faces": [[0, 1, 2]] }));
}

/// A copy that a transform moves, and an operation of edit mode, are made when they begin, not by
/// the command they end with.
#[test]
fn what_is_begun_by_hand_on_a_missing_mesh_is_refused_at_its_start() {
    let doc = scene();
    let mut sent = without(&doc, &["Part mesh"]);
    let named = assets(&sent, "Body mesh");
    run(&mut sent, "select.objects", json!({ "objects": ["Body"] }));
    let objects = sent.scene().objects.len();
    let error = refused(&mut sent, "modal.begin", json!({ "kind": "move", "duplicate": true, "at": [100, 60] }));
    assert!(error.starts_with("not-allowed: the mesh of \"Body\" is not on this computer"), "{error}");
    assert_eq!(sent.scene().objects.len(), objects);
    assert_eq!(run(&mut sent, "modal.state", json!({}))["active"], false);
    // Moving the object itself reads no mesh, and one that is here is copied.
    run(&mut sent, "modal.begin", json!({ "kind": "move", "at": [100, 60] }));
    run(&mut sent, "modal.pointer", json!({ "at": [160, 60] }));
    run(&mut sent, "modal.confirm", json!({}));
    assert_eq!(assets(&sent, "Body mesh"), named);
    run(&mut sent, "select.objects", json!({ "objects": ["Part"] }));
    run(&mut sent, "modal.begin", json!({ "kind": "move", "duplicate": true, "at": [100, 60] }));
    run(&mut sent, "modal.cancel", json!({}));
    assert_eq!(sent.scene().objects.len(), objects + 1);

    let mut edited = scene();
    run(&mut edited, "mode.set", json!({ "object": "Body", "mode": "edit" }));
    take_mesh(&mut edited);
    let named = assets(&edited, "Body mesh");
    for kind in ["extrude", "inset", "bevel", "loopCut"] {
        let error = edited.execute("modal.begin", json!({ "kind": kind, "at": [100, 60] })).unwrap_err();
        assert!(error.contains("the mesh of \"Body\""), "{kind}: {error}");
        assert_eq!(run(&mut edited, "modal.state", json!({}))["active"], false, "{kind}");
    }
    assert_eq!(assets(&edited, "Body mesh"), named);
}

/// Whoever is in a mode when the bytes of what it works on go away can leave it.
#[test]
fn a_mode_is_left_whatever_is_missing() {
    let (body, edit) = (json!({ "object": "Body" }), json!({ "object": "Body", "mode": "edit" }));
    let leaving = [
        ("mode.sculpt", &body, "mode.sculpt", json!({ "on": false })),
        ("mode.sculpt", &body, "mode.sculpt", json!({})),
        ("mode.weightPaint", &body, "mode.weightPaint", json!({ "on": false })),
        ("mode.weightPaint", &body, "mode.weightPaint", json!({ "object": "Body" })),
        ("mode.set", &edit, "mode.set", json!({ "mode": "object" })),
        ("mode.set", &edit, "mode.toggle", json!({})),
    ];
    let modes = |doc: &SceneDocument| {
        let session = doc.session();
        [session.sculpt.is_some(), session.paint.is_some(), session.particle_edit.is_some(), session.mode != kition_scene_kit::Mode::Object]
    };
    for (enter, how, leave, params) in leaving {
        let mut doc = scene();
        run(&mut doc, "select.objects", json!({ "objects": ["Body"] }));
        run(&mut doc, enter, how.clone());
        take_mesh(&mut doc);
        assert!(modes(&doc).contains(&true), "{enter}");
        run(&mut doc, leave, params);
        assert_eq!(modes(&doc), [false; 4], "{leave}");
        let error = doc.execute(enter, how.clone()).unwrap_err();
        assert!(error.contains("the mesh of \"Body\""), "{enter}: {error}");
    }
    for params in [json!({ "on": false }), json!({})] {
        let mut doc = scene();
        run(&mut doc, "particle.add", json!({ "object": "Body", "kind": "hair", "count": 40, "name": "Fur" }));
        run(&mut doc, "select.objects", json!({ "objects": ["Body"] }));
        run(&mut doc, "mode.particleEdit", json!({}));
        take_mesh(&mut doc);
        assert!(modes(&doc)[2]);
        run(&mut doc, "mode.particleEdit", params);
        assert_eq!(modes(&doc), [false; 4]);
    }
}

/// A bake works the motion out from the meshes, so it waits for them.
#[test]
fn a_simulation_of_a_missing_mesh_is_not_baked() {
    let mut doc = scene();
    run(&mut doc, "physics.rigidBody.add", json!({ "objects": "Body" }));
    let mut sent = without(&doc, &["Part mesh"]);
    for command in ["physics.bake", "physics.bakeToKeys"] {
        let error = refused(&mut sent, command, json!({}));
        assert!(error.contains("the mesh of \"Body\""), "{command}: {error}");
    }
    sent.add_blobs(&doc.asset_bundle()).unwrap();
    run(&mut sent, "physics.bake", json!({}));
}

#[test]
fn pictures_and_exports_are_refused_for_what_they_draw() {
    let doc = scene();
    let mut sent = without(&doc, &["Part mesh"]);
    let part = json!([id(&sent, "Part")]);
    for (command, params) in [
        ("file.export", json!({ "format": "glb" })),
        ("file.export", json!({ "format": "obj" })),
        ("file.export", json!({ "format": "png", "samples": 1 })),
        ("file.export", json!({ "format": "stl", "ids": [id(&sent, "Body")] })),
        ("file.render", json!({ "target": { "view": "front" } })),
        ("render.image", json!({ "samples": 1 })),
        ("render.trace.start", json!({ "samples": 1 })),
    ] {
        let error = refused(&mut sent, command, params);
        assert!(error.starts_with("not-allowed: the mesh of \"Body\" is not on this computer"), "{command}: {error}");
    }
    run(&mut sent, "file.export", json!({ "format": "glb", "ids": part }));
    // A hidden object is in no picture and no export of the scene.
    run(&mut sent, "object.hide", json!({ "objects": "Body" }));
    run(&mut sent, "file.export", json!({ "format": "glb" }));
    run(&mut sent, "file.render", json!({ "target": { "view": "front" } }));
}

/// An object that keys, a strip or a driver show from frame 20 is in the pictures from there on.
#[test]
fn a_picture_is_refused_for_the_frames_that_show_what_is_missing() {
    for by in ["keys", "strip", "driver"] {
        let mut doc = scene();
        run(&mut doc, "render.set", json!({ "width": 32, "height": 18 }));
        if by == "driver" {
            run(&mut doc, "driver.add", json!({ "object": "Body", "property": "hidden", "expression": "1 if frame < 20 else 0" }));
        } else {
            run(&mut doc, "object.hide", json!({ "objects": "Body" }));
            run(&mut doc, "animation.insertKey", json!({ "objects": "Body", "properties": ["hidden"], "frame": 1 }));
            run(&mut doc, "object.reveal", json!({ "objects": "Body" }));
            run(&mut doc, "animation.insertKey", json!({ "objects": "Body", "properties": ["hidden"], "frame": 20 }));
        }
        if by == "strip" {
            run(&mut doc, "nla.pushDown", json!({ "object": "Body", "name": "Appear" }));
        }
        let mut sent = without(&doc, &["Part mesh"]);
        let at = |frame: u32| json!({ "target": { "view": "front", "time": f64::from(frame - 1) / 24.0 } });
        for (command, params) in [
            ("file.export", json!({ "format": "png", "samples": 1, "frame": 1 })),
            ("render.image", json!({ "samples": 1, "frame": 19 })),
            ("render.animation", json!({ "start": 1, "end": 21, "step": 9 })),
            ("file.render", json!({ "target": { "view": "front" } })),
            ("file.render", at(19)),
            ("file.export", json!({ "format": "glb" })),
        ] {
            sent.execute(command, params.clone()).unwrap_or_else(|error| panic!("{by}: {command} {params}: {error}"));
        }
        for (command, params) in [
            ("file.export", json!({ "format": "png", "samples": 1, "frame": 20 })),
            ("render.image", json!({ "samples": 1, "frame": 25 })),
            ("render.trace.start", json!({ "samples": 1, "frame": 20 })),
            ("render.animation", json!({ "start": 1, "end": 21, "step": 10 })),
            ("file.export", json!({ "format": "mp4", "start": 18, "end": 21 })),
            ("file.render", at(20)),
            ("file.render", json!({ "target": { "view": "front", "range": { "start": 0, "duration": 2 } } })),
        ] {
            let error = refused(&mut sent, command, params);
            assert!(error.starts_with("not-allowed: the mesh of \"Body\" is not on this computer"), "{by}: {command}: {error}");
        }
        // A range the render refuses itself is refused for that.
        let error = refused(&mut sent, "render.animation", json!({ "start": 1, "end": 100_000 }));
        assert!(error.contains("too long"), "{by}: {error}");
    }
}

/// A hidden object that is named goes into the files that hold it whole, and stays out of the others.
#[test]
fn a_named_hidden_object_is_missed_only_where_it_is_written() {
    let mut doc = scene();
    run(&mut doc, "object.hide", json!({ "objects": "Body" }));
    let mut sent = without(&doc, &["Part mesh"]);
    let both = json!([id(&sent, "Part"), id(&sent, "Body")]);
    for format in ["glb", "obj", "stl"] {
        run(&mut sent, "file.export", json!({ "format": format, "ids": both }));
    }
    for format in ["fbx", "usda"] {
        let error = refused(&mut sent, "file.export", json!({ "format": format, "ids": both }));
        assert!(error.contains("the mesh of \"Body\""), "{format}: {error}");
    }
}

#[test]
fn an_image_that_is_not_here_is_named_where_it_is_drawn() {
    let mut doc = scene();
    run(&mut doc, "material.setTexture", json!({ "material": "Material", "base64": base64(&png(200)), "name": "wood.png" }));
    run(&mut doc, "modifier.add", json!({ "object": "Body", "kind": "displace", "strength": 0.2 }));
    run(&mut doc, "modifier.setImage", json!({ "object": "Body", "index": 0, "base64": base64(&png(90)), "imageName": "bumps.png" }));
    let mut sent = without(&doc, &["Part mesh", "Body mesh"]);
    let error = refused(&mut sent, "file.render", json!({ "target": { "view": "front" } }));
    assert!(error.contains("the image \"wood.png\"") && error.contains("the image \"bumps.png\""), "{error}");
    let part = json!([id(&sent, "Part")]);
    let error = refused(&mut sent, "file.export", json!({ "format": "glb", "ids": part }));
    assert!(error.contains("the image \"wood.png\"") && !error.contains("bumps"), "{error}");
    // An OBJ holds no images, and a plain edit of the mesh reads none.
    run(&mut sent, "file.export", json!({ "format": "obj", "ids": part }));
    let error = refused(&mut sent, "modifier.apply", json!({ "object": "Body", "index": 0 }));
    assert!(error.contains("the image \"bumps.png\""), "{error}");
    run(&mut sent, "object.shadeSmooth", json!({ "objects": "Body" }));
}

#[test]
fn groomed_hair_that_is_not_here_is_not_regrown_over() {
    let mut doc = scene();
    run(&mut doc, "particle.add", json!({ "object": "Body", "kind": "hair", "count": 40, "name": "Fur" }));
    run(&mut doc, "select.objects", json!({ "objects": ["Body"] }));
    run(&mut doc, "view.front", json!({}));
    run(&mut doc, "view.frameSelected", json!({}));
    run(&mut doc, "mode.particleEdit", json!({}));
    run(&mut doc, "particleEdit.stroke", json!({ "kind": "cut", "radius": 2000, "strength": 1, "points": [[160, 90]] }));
    run(&mut doc, "mode.particleEdit", json!({ "on": false }));
    let groom = assets(&doc, "Body hair");
    assert_eq!(groom.len(), 1, "{}", doc.asset_list());
    let mut sent = without(&doc, &["Part mesh", "Body mesh"]);
    for (command, params) in [
        ("particle.set", json!({ "object": "Body", "system": "Fur", "count": 80 })),
        ("mode.particleEdit", json!({ "object": "Body" })),
        ("particle.convert", json!({ "object": "Body", "system": "Fur" })),
        ("file.render", json!({ "target": { "view": "front" } })),
    ] {
        let error = refused(&mut sent, command, params);
        assert!(error.contains("the hair of \"Body\""), "{command}: {error}");
    }
    run(&mut sent, "object.shadeSmooth", json!({ "objects": "Body" }));
    assert_eq!(assets(&sent, "Body hair"), groom, "the scene still names the groom it lacks");
}

/// `scene_check` says what is not here, once for each object and image, and not that the mesh is
/// empty.
#[test]
fn the_check_names_what_is_not_here() {
    let mut doc = scene();
    run(&mut doc, "material.setTexture", json!({ "material": "Material", "base64": base64(&png(200)), "name": "wood.png" }));
    let mut sent = without(&doc, &["Part mesh"]);
    let found = sent.check();
    let missing: Vec<_> = found.iter().filter(|diagnostic| diagnostic.code == "scene.missingAsset").collect();
    assert_eq!(missing.len(), 2, "{found:?}");
    assert!(missing.iter().all(|diagnostic| diagnostic.severity == Severity::Error && diagnostic.message.contains("Send a copy")));
    assert!(missing[0].message.starts_with("Body's mesh is not on this computer"), "{}", missing[0].message);
    let target = missing[0].target.object_id.clone();
    assert_eq!(serde_json::to_value(target).unwrap(), json!(format!("object:{}", id(&sent, "Body"))));
    assert!(missing[1].message.starts_with("The image wood.png is not on this computer"), "{}", missing[1].message);
    assert!(found.iter().all(|diagnostic| diagnostic.code != "scene.emptyMesh"), "{found:?}");
    // The editor's notice names the same.
    assert_eq!(sent.missing_names(), ["Body", "wood.png"]);
    sent.add_blobs(&doc.asset_bundle()).unwrap();
    assert!(sent.check().iter().all(|diagnostic| diagnostic.code != "scene.missingAsset"));
    assert!(sent.missing_names().is_empty());
}
