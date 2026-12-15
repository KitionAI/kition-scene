//! Scenes several tests share, built with the kit's own commands from a new scene and opened from
//! the package they save as (`SceneDocument::save_package`), as a person opens a file.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn build(name: &str, steps: &[(&str, Value)]) -> SceneDocument {
    let mut doc = SceneDocument::create(name, 640, 480).unwrap();
    for (command, params) in steps {
        doc.execute(command, params.clone()).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
    SceneDocument::open(name, &doc.save_package().unwrap()).unwrap()
}

/// The cube subdivided, given a multiresolution level and sculpted (inflated), a rigid body of
/// mass 2; a passive rigid body `Anchor` at x 5; no gravity, frames 1 to 12.
pub fn sculpted_rigid_cube() -> SceneDocument {
    build(
        "Sculpted.kscene",
        &[
            ("select.objects", json!({ "objects": "Cube" })),
            ("modifier.add", json!({ "object": "Cube", "kind": "subdivision", "levels": 1 })),
            ("modifier.apply", json!({ "object": "Cube", "index": 0 })),
            ("multires.subdivide", json!({})),
            ("mode.sculpt", json!({})),
            ("sculpt.stroke", json!({ "kind": "inflate", "points": [[0, 0, 0.7]], "worldRadius": 1, "strength": 0.5 })),
            ("mode.set", json!({ "mode": "object" })),
            ("physics.rigidBody.add", json!({ "objects": "Cube", "mass": 2 })),
            ("object.addCube", json!({ "name": "Anchor", "size": 1, "location": [5, 0, 0] })),
            ("physics.rigidBody.add", json!({ "objects": "Anchor", "kind": "passive" })),
            ("physics.world.set", json!({ "gravity": [0, 0, 0], "frameEnd": 12 })),
            ("select.objects", json!({ "objects": "Cube" })),
        ],
    )
}

/// A 200 x 320 render; the camera at lens 43 mm and sensor 32 mm; an orthographic camera `Ortho`
/// looking at the origin; six particles `Flight` emitted from the cube at frame 1 (a system to
/// turn into boids); an empty `Target`.
pub fn framed_emitter() -> SceneDocument {
    build(
        "Framed.kscene",
        &[
            ("render.set", json!({ "width": 200, "height": 320 })),
            ("camera.set", json!({ "object": "Camera", "lens": 0.043, "sensor": 0.032, "clipStart": 0.2, "clipEnd": 120 })),
            ("object.addCamera", json!({ "name": "Ortho", "location": [4, -6, 3] })),
            ("camera.set", json!({ "object": "Ortho", "orthographic": true, "orthoScale": 7 })),
            ("object.lookAt", json!({ "object": "Ortho", "target": [0, 0, 0] })),
            (
                "particle.add",
                json!({ "object": "Cube", "kind": "emitter", "name": "Flight", "count": 6, "frameStart": 1, "frameEnd": 1, "lifetime": 60,
                    "seed": 7, "normalVelocity": 1, "objectVelocity": [0.2, -0.1, 0.3], "gravity": 0 }),
            ),
            ("object.addEmpty", json!({ "name": "Target", "location": [4, 1, 2] })),
            ("select.objects", json!({ "objects": "Cube" })),
            ("frame.set", json!({ "frame": 12 })),
        ],
    )
}

/// The cube's geometry made by a node group `Curves` (one Bezier segment); a physics world of
/// frames 1 to 12; a cloth `Cloth` (a 2 x 2 grid), a soft body `Soft` (a cube) and a wind field
/// `Wind`.
pub fn curves_and_bodies() -> SceneDocument {
    let mut doc = SceneDocument::create("Bodies.kscene", 640, 480).unwrap();
    let mut run = |command: &str, params: Value| doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
    let group = run("node.newGroup", json!({ "object": "Cube", "name": "ReleasedCurves" }));
    let curve = run(
        "node.addNode",
        json!({ "group": "ReleasedCurves", "kind": "curveBezierSegment", "values": {
            "Resolution": 8, "Start": [-1, 0, 0], "Start Handle": [-0.6, 1, 0], "End Handle": [0.5, 1, 0.4], "End": [1, 0, 0.4] } }),
    );
    run(
        "node.link",
        json!({ "group": "ReleasedCurves", "from": curve["node"], "fromSocket": "Curve", "to": group["output"], "toSocket": "Geometry" }),
    );
    run("physics.world.set", json!({ "gravity": [0, 0, -9.81], "frameStart": 1, "frameEnd": 12, "substeps": 2, "iterations": 10 }));
    run("object.addGrid", json!({ "name": "Cloth", "xSubdivisions": 2, "ySubdivisions": 2, "size": 2, "location": [3, 0, 3] }));
    run("physics.cloth.add", json!({ "objects": "Cloth", "mass": 0.3, "airDamping": 1, "quality": 5 }));
    run("object.addCube", json!({ "name": "Soft", "size": 1, "location": [0, 3, 3] }));
    run("physics.softBody.add", json!({ "objects": "Soft", "mass": 0.5, "friction": 0.2, "goal": false, "frameStart": 1, "frameEnd": 12 }));
    run("physics.field.new", json!({ "name": "Wind", "kind": "wind", "strength": 2, "flow": 0 }));
    run("select.objects", json!({ "objects": "Cube" }));
    run("frame.set", json!({ "frame": 7 }));
    SceneDocument::open("Bodies.kscene", &doc.save_package().unwrap()).unwrap()
}

/// The cube moving along x from 0 to 10 over frames 1 to 11 (linear), pushed down into the action
/// `Move`, played by two strips on one track, from frames 1 and 21.
pub fn two_strips() -> SceneDocument {
    build(
        "Strips.kscene",
        &[
            ("frame.set", json!({ "frame": 1 })),
            ("animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] })),
            ("frame.set", json!({ "frame": 11 })),
            ("object.transform", json!({ "objects": "Cube", "location": [10, 0, 0] })),
            ("animation.insertKey", json!({ "objects": "Cube", "properties": ["location"] })),
            ("animation.setInterpolation", json!({ "objects": "Cube", "interpolation": "linear" })),
            ("nla.pushDown", json!({ "object": "Cube", "name": "Move" })),
            ("nla.addStrip", json!({ "object": "Cube", "action": "Move", "track": 0, "start": 21 })),
            ("frame.set", json!({ "frame": 1 })),
        ],
    )
}
