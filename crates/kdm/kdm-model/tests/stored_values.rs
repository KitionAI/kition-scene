//! What a `.kscene`'s `content.json` holds (`KitModel` M28 to M31): the schema describes every
//! value the KDM state stores, and a scene using every feature the KDM state stores, the same scene
//! after an edit, and after the post-merge repair let go of an object and an image, conform to it
//! (`kition_kdm::testing::conformance`: nothing undescribed, every type resolved, no violation).
//! The minimal file `docs/format.md` shows is what the kit stores for a scene with one empty.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;
use std::sync::Arc;

use kition_kit::kdm::comment::{self, CommentAnchor, NewComment};
use kition_kit::kdm::{ActorId, DocId, KdmState, ObjectId, Origin};
use kition_kit::session::{BlobSink, MemoryBlobs};
use kition_scene_kdm::mesh_blob::MeshCache;
use kition_scene_kdm::read::read_scene;
use kition_scene_kdm::write::{Written, stored_form, write_changes, write_scene};
use kition_scene_kdm::{held, ids, root_id, schema};
use kition_scene_model::animation::{Action, Channel, KeyingSet, KeyingSetRef};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::node_tree::Tree;
use kition_scene_model::particles::{self, ParticleSystem, hair};
use kition_scene_model::physics::ObjectPhysics;
use kition_scene_model::scene::hash_bytes;
use kition_scene_model::{
    Constraint, GroupSocket, Id, Image, ImageFormat, Link, Modifier, Node, NodeGroup, ObjectData, Primitive, Scene, SocketType,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn keep(blobs: &mut MemoryBlobs, written: Written) {
    for blob in written.assets {
        blobs.put(&blob.bytes, "application/octet-stream");
    }
}

fn create(scene: &Scene) -> (KdmState, MemoryBlobs) {
    let mut blobs = MemoryBlobs::default();
    let (kdm_state, written) =
        KdmState::create_with(schema(), DocId::new(), ActorId::random(), &Origin::system("create"), |tx| write_scene(tx, scene)).unwrap();
    keep(&mut blobs, written);
    (kdm_state, blobs)
}

fn read(kdm_state: &KdmState, blobs: &MemoryBlobs) -> Scene {
    read_scene(kdm_state, blobs, &mut MeshCache::default()).unwrap()
}

/// Runs `edit` on what `kdm_state` holds and records it, as the document's bridge does.
fn edit(kdm_state: &mut KdmState, blobs: &mut MemoryBlobs, edit: impl FnOnce(&mut Scene)) {
    let before = read(kdm_state, blobs);
    let mut after = before.clone();
    ids::allocate(kdm_state, kdm_state.actor(), &mut after);
    edit(&mut after);
    let next = after.allocator.0.map(|(next, _)| next);
    let after = stored_form(&after, &before);
    let key = ids::key_of(kdm_state.actor());
    let written = kdm_state.transact(&Origin::person("p"), |tx| write_changes(tx, &before, &after, next.map(|next| (key.as_str(), next)))).unwrap();
    keep(blobs, written);
}

/// The engine's value of `value`, as a file's JSON gives it.
fn from<T: DeserializeOwned>(value: Value) -> T {
    let text = value.to_string();
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// What `kdm_state`'s file holds: its `content.json`.
fn content(kdm_state: &KdmState) -> Value {
    serde_json::from_slice(&kdm_state.content_snapshot().unwrap()).unwrap()
}

/// The conformance report of `kdm_state`, and whether it is clean: the schema describes every value,
/// every type it names resolves, and the content holds what it describes.
fn conforms(kdm_state: &KdmState) -> (bool, String) {
    let report = kition_kit::kdm::testing::conformance(kdm_state).unwrap_or_else(|error| panic!("conformance: {error}"));
    (report.is_clean(), report.to_string())
}

fn image(name: &str, format: ImageFormat, bytes: &[u8]) -> Image {
    Image { hash: hash_bytes(bytes), name: name.into(), format, bytes: Arc::new(bytes.to_vec()) }
}

fn node(id: Id, kind: &str, values: Value) -> Node {
    Node { id, kind: kind.into(), location: [-120.5, 40.0], values: from(values) }
}

fn link(from: Id, from_socket: &str, to: Id, to_socket: &str) -> Link {
    Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() }
}

fn add(scene: &mut Scene, name: &str, data: Value) -> Id {
    scene.add_object(name, from::<ObjectData>(data))
}

/// A scene using every value the KDM state stores: every kind of object, every modifier,
/// constraint, F-curve modifier and driver variable, physics of every kind, particle systems with
/// boids and groomed hair, NLA tracks with a meta strip and a transition, tweak mode, actions,
/// keying sets, materials with every image slot and a shader group, geometry, compositing and
/// shader node groups with an interface, and the world, render and physics settings away from
/// their defaults.
fn every_feature() -> Scene {
    let mut scene = Scene::starter();
    let cube = scene.object_named("Cube").unwrap().id;
    let light = scene.object_named("Light").unwrap().id;
    let camera = scene.object_named("Camera").unwrap().id;

    // Images: a texture, a normal map, an HDR world image.
    let colour = image("Bricks", ImageFormat::Png, b"bricks-colour");
    let normal = image("Bricks normal", ImageFormat::Jpeg, b"bricks-normal");
    let sky = image("Sky", ImageFormat::Hdr, b"sky-radiance");
    let (colour, normal, sky) = (scene.add_image(colour), scene.add_image(normal), scene.add_image(sky));

    // Node groups: geometry with an interface, compositing, shader, and a shader group for the world.
    let (geometry, input, output, cube_node, transform) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    let mut group = NodeGroup::new(geometry, "Lift", input, output);
    group.inputs.push(GroupSocket { name: "Height".into(), kind: SocketType::Float, default: json!(0.5) });
    group.inputs.push(GroupSocket { name: "Instance".into(), kind: SocketType::Geometry, default: Value::Null });
    group.outputs.push(GroupSocket { name: "Lift".into(), kind: SocketType::Float, default: Value::Null });
    group.nodes.push(node(cube_node, "meshCube", json!({ "Size": [1.0, 2.0, 0.5], "Vertices X": 3 })));
    group.nodes.push(node(transform, "transform", json!({ "Translation": [0.0, 0.0, 1.0] })));
    group.links.push(link(cube_node, "Mesh", transform, "Geometry"));
    scene.node_groups.push(group);
    let (compositor, layers, composite, glare) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    let mut tree = NodeGroup::compositor(compositor, "Compositing", layers, composite);
    tree.nodes.push(node(glare, "glare", json!({ "Type": "bloom", "Tint": [0.9, 0.5, 0.25, 0.75] })));
    scene.node_groups.push(tree);
    let (shader, principled, material_output, texture) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    let mut tree = NodeGroup::shader(shader, "Surface", principled, material_output);
    tree.nodes.push(node(texture, "imageTexture", json!({ "Image": colour })));
    tree.links.push(link(texture, "Color", principled, "Base Color"));
    scene.node_groups.push(tree);
    let (fog, fog_bsdf, fog_output) = (scene.take_id(), scene.take_id(), scene.take_id());
    let mut tree = NodeGroup::shader(fog, "Fog", fog_bsdf, fog_output);
    tree.tree = Tree::Shader;
    scene.node_groups.push(tree);

    // The scene's settings.
    scene.world = from(json!({ "color": { "rgbFloat": [0.1, 0.2, 0.3] }, "strength": 1.5, "image": sky, "rotation": 42.971836, "volume": fog }));
    scene.render = from(json!({
        "width": 1280, "height": 720, "compositor": compositor, "compositing": false, "sequencer": false,
        "motionBlur": { "enabled": true, "shutter": 0.75, "position": "start" },
        "ambientOcclusion": { "enabled": false, "distance": 0.5, "strength": 2.0 },
        "colorManagement": { "view": "agx", "look": "punchy", "exposure": 0.5 }
    }));
    scene.physics =
        from(json!({ "gravity": [0.0, 0.0, -3.7], "substeps": 20, "iterations": 15, "timeScale": 0.5, "frameStart": 5, "frameEnd": 120 }));
    scene.animation.timeline = from(json!({ "start": 1, "end": 120, "fps": 30.0, "frame": 1 }));

    // Objects of every kind.
    let target = add(&mut scene, "Target", json!({ "kind": "empty", "size": 0.5 }));
    add(
        &mut scene,
        "Spot",
        json!({ "kind": "light", "lightKind": "spot", "color": { "rgbFloat": [1.0, 0.9, 0.8] }, "power": 500.0, "radius": 0.25, "spotSize": 51.5662 }),
    );
    add(&mut scene, "Sun", json!({ "kind": "light", "lightKind": "sun", "color": { "rgbFloat": [1.0, 1.0, 1.0] }, "power": 3.0 }));
    add(&mut scene, "Panel", json!({ "kind": "light", "lightKind": "area", "color": { "rgbFloat": [1.0, 1.0, 1.0] }, "power": 50.0, "radius": 2.0 }));
    add(
        &mut scene,
        "Close-up",
        json!({
            "kind": "camera", "lens": 0.085, "sensor": 0.036, "sensorHeight": 0.024, "sensorFit": "vertical", "clipStart": 0.05, "clipEnd": 500.0,
            "orthographic": false, "orthoScale": 4.0,
            "dof": { "enabled": true, "fStop": 1.8, "focusDistance": 3.0, "focusObject": target, "blades": 6, "rotation": 11.459156, "ratio": 1.5 }
        }),
    );
    add(
        &mut scene,
        "Top",
        json!({ "kind": "camera", "lens": 0.05, "sensor": 0.036, "clipStart": 0.1, "clipEnd": 100.0, "orthographic": true, "orthoScale": 12.0 }),
    );
    let shape = add(&mut scene, "Widget", json!({ "kind": "empty", "size": 1.0 }));
    let profile = add(
        &mut scene,
        "Profile",
        json!({ "kind": "curve", "splines": [{ "kind": "poly", "points": [{ "co": [0.0, 0.0, 0.0] }, { "co": [0.1, 0.1, 0.0] }], "cyclic": true }], "dimensions": "2d", "fillMode": "both" }),
    );
    let taper = add(
        &mut scene,
        "Taper",
        json!({ "kind": "curve", "splines": [{ "kind": "poly", "points": [{ "co": [0.0, 0.5, 0.0] }, { "co": [1.0, 0.1, 0.0] }] }] }),
    );
    let path = add(
        &mut scene,
        "Path",
        json!({
            "kind": "curve",
            "splines": [
                { "kind": "bezier", "points": [
                    { "co": [0.0, 0.0, 0.0], "left": [-1.0, 0.0, 0.0], "right": [1.0, 0.0, 0.0], "leftKind": "aligned", "rightKind": "free", "radius": 1.5, "tilt": 17.188734 },
                    { "co": [4.0, 0.0, 0.0], "left": [3.0, 0.0, 0.0], "right": [5.0, 0.0, 0.0], "leftKind": "vector", "rightKind": "auto" }
                ], "cyclic": false, "resolution": 16 },
                { "kind": "poly", "points": [{ "co": [0.0, 1.0, 0.0], "weight": 0.5, "radius": 2.0, "tilt": 5.729578 }, { "co": [1.0, 1.0, 0.0] }], "cyclic": true },
                { "kind": "nurbs", "points": [{ "co": [0.0, 2.0, 0.0] }, { "co": [1.0, 3.0, 0.0] }, { "co": [2.0, 2.0, 0.0] }, { "co": [3.0, 3.0, 0.0] }], "order": 3, "endpoint": true, "resolution": 8 }
            ],
            "dimensions": "3d", "fillMode": "half", "bevelDepth": 0.1, "bevelResolution": 2, "extrude": 0.05, "offset": 0.01, "fillCaps": true, "resolution": 12,
            "bevelObject": profile, "taperObject": taper, "taperRadius": "multiply"
        }),
    );
    add(
        &mut scene,
        "Title",
        json!({
            "kind": "text", "text": "Hello", "fontSize": 0.5, "extrude": 0.1, "bevelDepth": 0.01, "bevelResolution": 2, "align": "justify",
            "lineSpacing": 1.2, "characterSpacing": 1.1, "wordSpacing": 1.3, "offsetX": 0.2, "offsetY": -0.1, "shear": 0.25, "resolution": 8, "fontFamily": "Inter",
            "verticalAlign": "center", "boxWidth": 3.0, "boxHeight": 1.0, "boxX": -1.5, "boxY": 0.5, "overflow": "truncate", "followCurve": path
        }),
    );
    let cage = add(
        &mut scene,
        "Cage",
        json!({
            "kind": "lattice", "resolution": { "u": 2, "v": 2, "w": 1 },
            "points": [[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [-0.5, 0.5, 0.0], [0.6, 0.5, 0.1]], "interpolation": "linear"
        }),
    );
    let knots = json!({ "cyclic": false, "endpoint": true, "bezier": false });
    add(
        &mut scene,
        "Patch",
        json!({
            "kind": "surface", "smooth": false,
            "patches": [{
                "points": [{ "co": [0.0, 0.0, 0.0] }, { "co": [1.0, 0.0, 0.0] }, { "co": [0.0, 1.0, 0.0] }, { "co": [1.0, 1.0, 0.5], "weight": 2.0 }],
                "countU": 2, "countV": 2, "orderU": 2, "orderV": 2, "resolutionU": 4, "resolutionV": 4, "knotsU": knots, "knotsV": { "cyclic": true, "endpoint": false, "bezier": true }
            }]
        }),
    );
    let rig = add(
        &mut scene,
        "Rig",
        json!({
            "kind": "armature",
            "bones": [
                { "name": "Root", "head": [0.0, 0.0, 0.0], "tail": [0.0, 0.0, 1.0], "roll": 5.729578, "deform": false,
                  "headRadius": 0.2, "tailRadius": 0.1, "envelopeDistance": 0.5, "envelopeWeight": 2.0, "envelopeMultiply": true,
                  "shape": { "object": shape, "translation": [0.0, 0.1, 0.0], "rotation": [0.0, 0.0, 85.94367], "scale": [2.0, 2.0, 2.0], "boneSize": false, "wire": true } },
                { "name": "Arm", "head": [0.0, 0.0, 1.0], "tail": [0.0, 0.0, 2.0], "parent": "Root", "connected": true,
                  "pose": { "location": [0.0, 0.1, 0.0], "rotation": [11.459156, 0.0, 0.0], "scale": [1.0, 1.1, 1.0] },
                  "constraints": [
                      { "name": "IK", "kind": "ik", "target": { "object": target }, "pole": { "object": target }, "poleAngle": 28.64789, "chain": 2, "iterations": 100 },
                      { "name": "Spline IK", "kind": "splineIk", "target": { "object": path }, "chain": 2, "evenDivisions": true, "chainOffset": true,
                        "curveRadius": false, "yScale": "boneOriginal", "xzScale": "volumePreserve", "bulge": 0.5, "influence": 0.5, "enabled": false }
                  ] }
            ]
        }),
    );
    let sphere = scene.add_object("Sphere", ObjectData::mesh(Primitive::UvSphere { segments: 16, rings: 8, radius: 1.0 }.build().unwrap()));
    let sheet = scene.add_object("Sheet", ObjectData::mesh(Primitive::Grid { x_subdivisions: 4, y_subdivisions: 4, size: 2.0 }.build().unwrap()));
    let jelly = scene.add_object("Jelly", ObjectData::mesh(Primitive::IcoSphere { subdivisions: 1, radius: 0.5 }.build().unwrap()));

    // The cube: parented to the target, hidden, with every modifier, constraint and the rest.
    {
        let object = scene.object_mut(cube).unwrap();
        object.parent = Some(target);
        object.parent_inverse = Mat4::from_translation(Vec3::new(0.5, -0.25, 1.0));
        object.hidden = true;
        object.location = Vec3::new(1.0, 2.0, 3.0);
        object.rotation = Vec3::new(5.729578, 11.459156, 17.188734);
        object.scale = Vec3::new(1.0, 2.0, 0.5);
        object.modifiers = from::<Vec<Modifier>>(json!([
            { "name": "Mirror", "kind": "mirror", "axes": { "x": true, "y": false, "z": true }, "merge": false, "mergeThreshold": 0.01 },
            { "name": "Array", "kind": "array", "count": 3, "relativeOffset": [1.0, 0.0, 0.0], "constantOffset": [0.0, 0.5, 0.0], "merge": true, "enabled": false },
            { "name": "Subdivision", "kind": "subdivision", "levels": 2 },
            { "name": "Solidify", "kind": "solidify", "thickness": 0.05, "offset": 0.0, "rim": false },
            { "name": "Triangulate", "kind": "triangulate" },
            { "name": "Weld", "kind": "weld", "distance": 0.002 },
            { "name": "Smooth", "kind": "smooth", "factor": 0.25, "iterations": 3 },
            { "name": "Bevel", "kind": "bevel", "width": 0.05, "segments": 3, "angleLimit": 34.37747 },
            { "name": "Boolean", "kind": "boolean", "operation": "union", "operand": sphere },
            { "name": "Armature", "kind": "armature", "operand": rig, "preserveVolume": true, "vertexGroups": false, "envelopes": true,
              "vertexGroup": "Skin", "invertVertexGroup": true, "multiModifier": true },
            { "name": "Screw", "kind": "screw", "steps": 8, "angle": 171.88734, "screwOffset": 0.5, "axis": "x" },
            { "name": "Displace", "kind": "displace", "strength": 0.2, "midLevel": 0.4, "direction": "z", "noiseScale": 0.3, "image": colour, "coordinates": "uv" },
            { "name": "Decimate", "kind": "decimate", "mode": "planar", "ratio": 0.5, "iterations": 2, "angleLimit": 5.729578 },
            { "name": "Shrinkwrap", "kind": "shrinkwrap", "operand": sphere, "wrapMethod": "project", "offset": 0.01, "positive": false, "negative": true },
            { "name": "Lattice", "kind": "lattice", "operand": cage, "strength": 0.75 },
            { "name": "Wireframe", "kind": "wireframe", "thickness": 0.03, "offset": -0.5 },
            { "name": "SimpleDeform", "kind": "simpleDeform", "mode": "bend", "axis": "y", "angle": 28.64789, "factor": 0.25, "limits": { "min": 0.1, "max": 0.9 } },
            { "name": "GeometryNodes", "kind": "geometryNodes", "group": geometry, "inputs": { "Height": 0.75 } },
            { "name": "Multires", "kind": "multires", "levels": 1, "sculptLevels": 1 },
            { "name": "Cast", "kind": "cast", "factor": 0.4, "axes": { "x": true, "y": true, "z": false } }
        ]));
        object.constraints = from::<Vec<Constraint>>(json!([
            { "name": "Track To", "kind": "trackTo", "target": { "object": target }, "trackAxis": "negZ", "upAxis": "y" },
            { "name": "Damped Track", "kind": "dampedTrack", "target": { "object": rig, "bone": "Arm" }, "trackAxis": "x" },
            { "name": "Copy Location", "kind": "copyLocation", "target": { "object": target }, "axes": { "x": true, "y": false, "z": true }, "invert": { "x": false, "y": true, "z": false },
              "offset": true, "ownerSpace": "local", "targetSpace": "pose" },
            { "name": "Copy Rotation", "kind": "copyRotation", "target": { "object": target }, "axes": { "x": true, "y": true, "z": true }, "invert": { "x": false, "y": false, "z": true },
              "ownerSpace": "localWithParent", "targetSpace": "local" },
            { "name": "Limit Rotation", "kind": "limitRotation", "limit": { "x": true, "y": false, "z": false }, "min": [-28.64789, 0.0, 0.0], "max": [28.64789, 0.0, 0.0], "space": "local" },
            { "name": "Child Of", "kind": "childOf", "target": { "object": target }, "inverse": { "xAxis": [1.0, 0.0, 0.0], "yAxis": [0.0, 1.0, 0.0], "zAxis": [0.0, 0.0, 1.0], "translation": [0.0, 1.0, 0.0] },
              "location": { "x": true, "y": true, "z": false }, "rotation": { "x": false, "y": true, "z": true }, "scale": { "x": true, "y": false, "z": true } },
            { "name": "Stretch To", "kind": "stretchTo", "target": { "object": target }, "restLength": 2.0, "bulge": 1.5, "volume": "none", "keepAxis": "planeZ" },
            { "name": "Floor", "kind": "floor", "target": { "object": target }, "axis": "negY", "offset": 0.1, "useRotation": true },
            { "name": "Transformation", "kind": "transform", "target": { "object": target }, "mapFrom": "rotation", "mapTo": "scale",
              "fromMin": [0.0, 0.0, 0.0], "fromMax": [57.29578, 57.29578, 57.29578], "toMin": [1.0, 1.0, 1.0], "toMax": [2.0, 2.0, 2.0], "mapping": { "x": "z", "y": "y", "z": "x" },
              "extrapolate": true, "mix": "multiply", "ownerSpace": "local", "targetSpace": "local" },
            { "name": "Action", "kind": "action", "target": { "object": target }, "action": "Walk", "channel": "rotation", "axis": 2, "min": -57.29578, "max": 57.29578,
              "frameStart": 1.0, "frameEnd": 20.0, "mix": "beforeSplit", "targetSpace": "local" },
            { "name": "Armature", "kind": "armature", "targets": [{ "object": rig, "bone": "Arm", "weight": 0.5 }, { "object": rig, "bone": "Root" }], "preserveVolume": true }
        ]));
        object.physics = Some(from::<ObjectPhysics>(json!({
            "rigidBody": { "kind": "passive", "enabled": true, "animated": true, "mass": 2.0, "friction": 0.4, "restitution": 0.3, "linearDamping": 0.1,
                           "angularDamping": 0.2, "shape": "box", "margin": 0.02, "deactivation": true, "startDeactivated": true, "deactivateLinear": 0.3, "deactivateAngular": 22.918312 },
            "collision": { "thickness": 0.02, "friction": 0.6, "damping": 0.1 }
        })));
        object.particles = vec![from::<ParticleSystem>(json!({
            "name": "Swarm", "kind": "emitter", "physics": "boids",
            "boids": { "airSpeedMax": 5.0, "airAccMax": 0.4, "airAngularMax": 0.3, "airPersonalSpace": 2.0,
                       "rules": [{ "kind": "goal", "target": target }, { "kind": "avoid", "target": sphere }, { "kind": "separate" }, { "kind": "flock" }] },
            "seed": 3, "count": 50, "frameStart": 1.0, "frameEnd": 40.0, "lifetime": 60.0, "lifetimeRandom": 0.2, "emitFrom": "volume", "distribution": "random",
            "normalVelocity": 0.5, "objectVelocity": [0.0, 0.0, 1.0], "randomVelocity": 0.3, "gravity": 0.5, "drag": 0.1, "timestep": 20.0,
            "colliders": [sheet], "bounce": 0.6, "dieOnCollision": true, "renderAs": "object", "instanceObject": sphere,
            "size": 0.1, "sizeRandom": 0.5, "rotationRandom": 0.25, "densityGroup": "Dense"
        }))];
    }
    // The cube's animation: keys, a driver of every variable, every F-curve modifier, NLA, tweak.
    let fmodifiers = json!([
        { "kind": "generator", "mode": "factorized", "coefficients": [1.0, 0.5, 0.25], "additive": true, "muted": true },
        { "kind": "function", "function": "sinc", "amplitude": 2.0, "phaseMultiplier": 0.5, "phaseOffset": 1.0, "valueOffset": 0.1, "additive": false, "influence": 0.5 },
        { "kind": "envelope", "reference": 0.0, "min": -1.0, "max": 1.0, "points": [{ "frame": 10.0, "min": -2.0, "max": 2.0 }],
          "range": { "start": 1.0, "end": 50.0, "blendIn": 2.0, "blendOut": 3.0 } },
        { "kind": "cycles", "before": "mirror", "after": "repeatOffset", "beforeCount": 2, "afterCount": 0 },
        { "kind": "noise", "blend": "add", "scale": 5.0, "strength": 0.5, "phase": 1.0, "offset": 2.0, "depth": 2, "lacunarity": 2.0, "roughness": 0.5 },
        { "kind": "limits", "minX": 1.0, "maxY": 4.0 },
        { "kind": "stepped", "step": 2.0, "offset": 1.0, "start": 5.0, "end": 30.0 }
    ]);
    let keys = json!([
        { "frame": 1.0, "value": 0.0, "interpolation": "linear" },
        { "frame": 12.5, "value": 2.5, "interpolation": "bezier" },
        { "frame": 24.0, "value": 1.0, "interpolation": "constant" }
    ]);
    scene.animation.channels = from::<Vec<Channel>>(json!([
        { "target": cube, "property": "location", "index": 0, "keys": keys, "modifiers": fmodifiers },
        { "target": cube, "property": "scale", "index": 2, "keys": [],
          "driver": { "kind": "scripted", "expression": "a + b * 0.5",
                      "variables": [
                          { "name": "a", "kind": "singleProperty", "target": light, "property": "power", "index": 0 },
                          { "name": "b", "kind": "transform", "target": { "object": rig, "bone": "Arm" }, "channel": "rotation", "axis": 1, "space": "local" },
                          { "name": "c", "kind": "rotationDifference", "a": { "object": cube }, "b": { "object": target } },
                          { "name": "d", "kind": "distance", "a": { "object": cube } }
                      ] } },
        { "target": rig, "property": "boneRotation", "index": 1, "path": "Arm", "keys": keys },
        { "target": light, "property": "power", "index": 0, "keys": [{ "frame": 1.0, "value": 1000.0 }] },
        { "target": 1, "property": "baseColor", "index": 3, "keys": [{ "frame": 1.0, "value": 1.0 }],
          "driver": { "kind": "average", "variables": [{ "name": "x", "kind": "singleProperty", "property": "lens", "index": 0, "path": "" }] } }
    ]));
    scene.animation.actions = from::<Vec<Action>>(json!([
        { "name": "Walk", "channels": [
            { "property": "location", "index": 1, "keys": keys, "modifiers": [{ "kind": "cycles", "before": "none", "after": "repeat" }] },
            { "property": "shapeKey", "index": 0, "path": "Smile", "keys": keys }
        ] },
        { "name": "Run", "channels": [{ "property": "rotation", "index": 2, "keys": keys }] }
    ]));
    scene.animation.keying_sets.sets = from::<Vec<KeyingSet>>(json!([
        { "name": "Pose", "paths": [{ "target": rig, "property": "boneLocation", "path": "Arm" }, { "target": cube, "property": "location" }] }
    ]));
    scene.animation.keying_sets.active = Some(from::<KeyingSetRef>(json!({ "custom": "Pose" })));
    scene.object_mut(target).unwrap().nla = from(json!({
        "tracks": [
            { "name": "Base", "strips": [
                { "name": "Walk", "action": "Walk", "start": 1.0, "actionStart": 1.0, "actionEnd": 24.0, "scale": 2.0, "repeat": 1.5, "reversed": true,
                  "blendIn": 2.0, "blendOut": 3.0, "autoBlend": true, "extrapolation": "holdForward", "blend": "combine", "influence": 0.5, "muted": true },
                { "name": "Blend", "kind": "transition", "action": "", "start": 50.0, "actionStart": 1.0, "actionEnd": 10.0 },
                { "name": "Run", "action": "Run", "start": 60.0, "actionStart": 1.0, "actionEnd": 24.0 }
            ] },
            { "name": "Upper", "muted": true, "solo": true, "strips": [
                { "name": "Group", "kind": "meta", "action": "", "start": 1.0, "actionStart": 1.0, "actionEnd": 24.0, "children": [
                    { "name": "Inner", "action": "Run", "start": 1.0, "actionStart": 1.0, "actionEnd": 24.0, "extrapolation": "nothing", "blend": "subtract" }
                ] }
            ] }
        ],
        "action": { "blend": "add", "influence": 0.75, "extrapolation": "nothing" },
        "tweak": { "track": 0, "strip": 0, "action": "Walk", "upperStack": true,
                   "stash": [{ "property": "location", "index": 0, "keys": keys, "modifiers": [{ "kind": "limits", "maxX": 10.0 }] }] }
    }));

    // Physics on the other objects: a generic spring and a force field on the target, cloth, a soft body.
    scene.object_mut(target).unwrap().physics = Some(from::<ObjectPhysics>(json!({
        "rigidConstraint": {
            "kind": "genericSpring", "enabled": true, "object1": cube, "object2": sphere, "disableCollisions": false, "breakable": true, "breakingThreshold": 25.0,
            "angleLimit": { "min": -28.64789, "max": 28.64789 }, "distanceLimit": { "min": -1.0, "max": 1.0 },
            "linearLimits": [{ "min": 0.0, "max": 0.5 }, null, { "min": -0.25, "max": 0.25 }], "angularLimits": [null, { "min": -5.729578, "max": 5.729578 }, null],
            "linearSprings": [10.0, null, null], "angularSprings": [null, null, 2.5], "springDamping": 0.3,
            "linearMotor": true, "angularMotor": true, "linearTargetVelocity": 2.0, "angularTargetVelocity": 171.88734, "linearMaxImpulse": 4.0, "angularMaxImpulse": 5.0
        },
        "field": { "kind": "turbulence", "strength": 2.0, "flow": 0.5, "falloffPower": 2.0, "maxDistance": 10.0, "minDistance": 1.0, "size": 0.5, "seed": 7,
                   "linearDrag": 0.1, "quadraticDrag": 0.2 }
    })));
    let weights = json!({ "all": 0.5, "gravity": 1.0, "force": 0.25, "wind": 0.75, "vortex": 0.0, "turbulence": 1.0, "drag": 0.5 });
    scene.object_mut(sheet).unwrap().physics = Some(from::<ObjectPhysics>(json!({
        "cloth": { "effectorWeights": weights, "quality": 8, "mass": 0.5, "airDamping": 1.0, "tension": 20.0, "compression": 15.0, "shear": 5.0, "bending": 0.5,
                   "pinGroup": "Pins", "collisionDistance": 0.02, "selfCollision": true, "selfDistance": 0.01 }
    })));
    scene.object_mut(jelly).unwrap().physics = Some(from::<ObjectPhysics>(json!({
        "softBody": { "effectorWeights": weights, "mass": 1.0, "friction": 0.5, "speed": 1.0, "goal": true, "goalGroup": "Goal", "goalDefault": 0.7, "goalMin": 0.1,
                      "goalMax": 0.9, "goalStiffness": 0.5, "goalDamping": 0.4, "edges": true, "pull": 0.5, "push": 0.5, "damping": 0.3, "bending": 0.2,
                      "selfCollision": true, "ballSize": 0.5, "frameStart": 1, "frameEnd": 100 }
    })));

    // Hair, groomed, with dynamics and children, on the sphere.
    let fur = from::<ParticleSystem>(json!({
        "name": "Fur", "kind": "hair", "count": 40, "hairLength": 0.3, "segments": 4, "children": "interpolated", "childCount": 3, "childRadius": 0.05,
        "strandWidth": 0.002,
        "dynamics": { "quality": 6, "mass": 0.2, "stiffness": 0.6, "damping": 0.4, "airDamping": 0.8, "pinStiffness": 0.1, "collision": false, "collisionDistance": 0.01 }
    }));
    scene.object_mut(sphere).unwrap().particles.push(fur);
    let surface = particles::surface(&scene, sphere, false).unwrap();
    let mut groomed = hair::parents(&scene.object(sphere).unwrap().particles[0], &surface);
    for strand in &mut groomed {
        let tip = strand.len() - 1;
        strand[tip].z += 0.1;
    }
    scene.object_mut(sphere).unwrap().particles[0].groomed = groomed;

    // A material with every image slot and a shader group.
    scene.camera = Some(camera);
    let textured = scene.add_material("Textured");
    {
        let material = scene.material_mut(textured).unwrap();
        material.base_color = [0.8, 0.2, 0.1, 0.5];
        material.metallic = 0.5;
        material.roughness = 0.25;
        material.emission = Vec3::new(1.0, 0.5, 0.0);
        material.emission_strength = 2.0;
        material.base_color_texture = Some(colour.clone());
        material.metallic_roughness_texture = Some(colour.clone());
        material.normal_texture = Some(normal.clone());
        material.normal_strength = 0.5;
        material.transmission = 0.25;
        material.ior = 1.33;
        material.alpha_mode = kition_scene_model::scene::AlphaMode::Clip;
        material.alpha_cutoff = 0.4;
        material.shader = Some(shader);
    }
    scene.object_mut(sphere).unwrap().material = Some(textured);
    scene
}

/// The id of `content`'s object of `ty` named `name`.
fn record(content: &Value, ty: &str, name: &str) -> ObjectId {
    let objects = content["objects"].as_object().unwrap();
    let (id, _) =
        objects.iter().find(|(_, object)| object["$type"] == ty && object["name"] == name).unwrap_or_else(|| panic!("no {ty} named {name}"));
    ObjectId::from_string(id.as_str())
}

/// The schema describes every value a scene stores (`KitModel` M31), and a scene using every
/// feature conforms to it: each field holds its kind's value and each described value has the
/// described shape, with no `null` stored (M28(d)). Then the same after an edit, and after the
/// post-merge repair lets go of a constraint's target and a material's image that are gone.
#[test]
fn a_scene_using_every_feature_conforms_to_the_schema() {
    let scene = every_feature();
    let (mut kdm_state, mut blobs) = create(&scene);
    // Comment threads: one on two objects, one on the whole scene, with a reply and resolved.
    let stored = content(&kdm_state);
    let (cube, light) = (record(&stored, "Object", "Cube"), record(&stored, "Object", "Light"));
    let said = |body: &str, name: Option<&str>, created: &str| NewComment {
        author: "person:ann".into(),
        name: name.map(str::to_owned),
        body: body.into(),
        created: Some(created.into()),
    };
    kdm_state
        .transact(&Origin::person("person:ann"), |tx| {
            let on_objects =
                CommentAnchor { ids: vec![cube.as_str().into(), light.as_str().into()], label: Some("Cube".into()), ..CommentAnchor::default() };
            comment::add_thread(tx, &on_objects, &said("Brighter?", Some("Ann"), "2026-12-05T10:00:00Z"))?;
            let on_scene = CommentAnchor { page: Some(root_id().as_str().to_owned()), label: Some("Scene".into()), ..CommentAnchor::default() };
            let (thread, _) = comment::add_thread(tx, &on_scene, &said("Looks good.", None, "2026-12-05T10:00:00Z"))?;
            comment::reply(tx, &thread, &said("Agreed.", None, "2026-12-05T11:00:00Z"))?;
            comment::set_resolved(tx, &thread, true)?;
            Ok(())
        })
        .unwrap();
    let (clean, report) = conforms(&kdm_state);
    assert!(clean, "{report}");

    // What is stored for the values a reader would miss: a rigid body constraint's axes, a group's
    // output without a default.
    let stored = content(&kdm_state);
    let target = &stored["objects"][record(&stored, "Object", "Target").as_str()];
    assert_eq!(target["physics"]["rigidConstraint"]["linearLimits"], json!({ "x": { "min": 0, "max": 0.5 }, "z": { "min": -0.25, "max": 0.25 } }));
    assert_eq!(target["physics"]["rigidConstraint"]["angularSprings"], json!({ "z": 2.5 }));
    let lift = &stored["objects"][record(&stored, "NodeGroup", "Lift").as_str()];
    assert_eq!(lift["outputs"], json!([{ "name": "Lift", "kind": "float" }]));
    assert_eq!(lift["inputs"][1], json!({ "name": "Instance", "kind": "geometry" }));
    // And they read back as the engine holds them.
    let back = read(&kdm_state, &blobs);
    assert_eq!(back.object_named("Target").unwrap().physics, scene.object_named("Target").unwrap().physics);
    let interface =
        |scene: &Scene| scene.node_groups.iter().find(|group| group.name == "Lift").map(|group| (group.inputs.clone(), group.outputs.clone()));
    assert_eq!(interface(&back), interface(&scene));

    // An edit: the active keying set becomes a built-in one, a modifier changes, an object goes.
    edit(&mut kdm_state, &mut blobs, |scene| {
        scene.animation.keying_sets.active = Some(from::<KeyingSetRef>(json!({ "builtin": "locRotScale" })));
        let cube = scene.objects.iter_mut().find(|object| object.name == "Cube").unwrap();
        cube.modifiers.retain(|modifier| modifier.name != "Weld");
        scene.objects.retain(|object| object.name != "Top");
    });
    let (clean, report) = conforms(&kdm_state);
    assert!(clean, "after an edit: {report}");

    // The repair after a merge: the target object and the bricks image are gone (a peer deleted
    // them while a draft was made); constraints let go of the target and materials of the image.
    let stored = content(&kdm_state);
    let (target, image) = (record(&stored, "Object", "Target"), record(&stored, "Image", "Bricks"));
    kdm_state
        .transact(&Origin::system("merge"), |tx| {
            held::remove_entry(tx, &root_id(), "objects", &target)?;
            tx.delete(&target)?;
            held::remove_entry(tx, &root_id(), "images", &image)?;
            tx.delete(&image)?;
            kition_scene_kdm::repair::repair(tx).map(drop)
        })
        .unwrap();
    let stored = content(&kdm_state);
    let text = stored.to_string();
    assert!(!text.contains(":null"), "nothing is stored as null: {text}");
    let (clean, report) = conforms(&kdm_state);
    assert!(clean, "after the repair: {report}");
}

/// The JSON block of `docs/format.md`'s "A minimal file" section.
fn minimal_file_on_the_format_page() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/format.md");
    let page = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let section = page.split_once("## A minimal file").map_or("", |(_, rest)| rest);
    let block = section.split_once("```json\n").and_then(|(_, rest)| rest.split_once("\n```")).map(|(block, _)| block);
    let block = block.unwrap_or_else(|| panic!("docs/format.md: no ```json block under \"A minimal file\""));
    serde_json::from_str(block).unwrap_or_else(|error| panic!("docs/format.md: the minimal file is not JSON: {error}"))
}

/// The minimal file on the format page is literally what the kit stores for a scene with one
/// empty, its minted ids aside (the document's id and the empty's record id).
#[test]
fn the_minimal_file_on_the_format_page_is_what_the_kit_stores() {
    let mut scene = Scene::empty();
    scene.add_object("Empty", ObjectData::Empty { size: 1.0 });
    let (kdm_state, _) = create(&scene);
    let stored = content(&kdm_state);
    let page = minimal_file_on_the_format_page();
    let mut text = stored.to_string();
    if let (Some(ours), Some(theirs)) = (stored["docId"].as_str(), page["docId"].as_str()) {
        text = text.replace(ours, theirs);
    }
    let id = |content: &Value| content["objects"]["scene"]["objects"][0].as_str().map(str::to_owned);
    if let (Some(ours), Some(theirs)) = (id(&stored), id(&page)) {
        text = text.replace(&ours, &theirs);
    }
    let stored: Value = serde_json::from_str(&text).unwrap();
    let pretty = serde_json::to_string_pretty(&stored).unwrap_or_default();
    assert!(stored == page, "docs/format.md's minimal file is not what the kit stores; the kit stores:\n{pretty}");
    let (clean, report) = conforms(&kdm_state);
    assert!(clean, "the minimal file: {report}");
}
