//! A glTF file's animations as named clips: each becomes an action per object it animates,
//! stashed on that object's NLA, the first playing; glTF export writes each back as an animation
//! of its own over its own frames.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place, place_imported};
use kition_scene_model::animation::Action;
use kition_scene_model::glam::{Mat4, Quat, Vec3};
use kition_scene_model::{Channel, Id, Interpolation, Property, Scene};
use serde_json::{Value, json};

/// A GLB written by hand: a JSON document and the binary chunk its accessors read.
#[derive(Default)]
struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Glb {
    fn accessor(&mut self, bytes: Vec<u8>, component: u32, count: usize, kind: &str, bounds: Option<(f32, f32)>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        self.views.push(json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len() }));
        self.bin.extend(bytes);
        let mut accessor = json!({ "bufferView": self.views.len() - 1, "componentType": component, "count": count, "type": kind });
        if let Some((min, max)) = bounds {
            accessor["min"] = json!([min]);
            accessor["max"] = json!([max]);
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn floats(&mut self, values: &[f32], width: usize, kind: &str) -> usize {
        let bytes = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        let bounds = (width == 1).then(|| (values.iter().copied().fold(f32::MAX, f32::min), values.iter().copied().fold(f32::MIN, f32::max)));
        self.accessor(bytes, 5126, values.len() / width, kind, bounds)
    }

    fn bytes(&self, mut json: Value) -> Vec<u8> {
        json["buffers"] = json!([{ "byteLength": self.bin.len() }]);
        json["bufferViews"] = json!(self.views);
        json["accessors"] = json!(self.accessors);
        let mut text = serde_json::to_vec(&json).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let mut bin = self.bin.clone();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let mut out = Vec::new();
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend(((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(0x4E4F_534Au32.to_le_bytes());
        out.extend(text);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
        out
    }
}

/// One animation: (node, path, times, flattened values, interpolation) per channel.
type Clip<'a> = (Option<&'a str>, Vec<(usize, &'a str, Vec<f32>, Vec<f32>, &'a str)>);

fn animation(glb: &mut Glb, (name, channels): Clip<'_>) -> Value {
    let mut out_channels = Vec::new();
    let mut samplers = Vec::new();
    for (node, path, times, values, interpolation) in channels {
        let input = glb.floats(&times, 1, "SCALAR");
        let (width, kind) = match path {
            "rotation" => (4, "VEC4"),
            "weights" => (1, "SCALAR"),
            _ => (3, "VEC3"),
        };
        let output = glb.floats(&values, width, kind);
        samplers.push(json!({ "input": input, "output": output, "interpolation": interpolation }));
        out_channels.push(json!({ "sampler": samplers.len() - 1, "target": { "node": node, "path": path } }));
    }
    let mut value = json!({ "channels": out_channels, "samplers": samplers });
    if let Some(name) = name {
        value["name"] = json!(name);
    }
    value
}

fn quat(axis: Vec3, degrees: f32) -> [f32; 4] {
    Quat::from_axis_angle(axis, degrees.to_radians()).to_array()
}

const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// A rig of three joints (Root at the origin, Arm and Hand a metre apart up glTF's +Y) skinning
/// a strip with a shape key `Smile`, and a separate empty `Prop`; `clips` animate them (nodes:
/// 0 Rig, 1 Root, 2 Arm, 3 Hand, 4 Body, 5 Prop).
fn rig_file(clips: Vec<Clip<'_>>) -> Vec<u8> {
    let mut glb = Glb::default();
    let positions: Vec<f32> = [0.0f32, 1.0, 2.0].iter().flat_map(|y| [0.1, *y, 0.0, -0.1, *y, 0.0]).collect();
    let position = glb.floats(&positions, 3, "VEC3");
    glb.accessors[position]["min"] = json!([-0.1, 0.0, 0.0]);
    glb.accessors[position]["max"] = json!([0.1, 2.0, 0.0]);
    let joints: Vec<u8> = (0..6u8).flat_map(|vertex| [vertex / 2, 0, 0, 0]).collect();
    let joints = glb.accessor(joints, 5121, 6, "VEC4", None);
    let weights: Vec<f32> = (0..6).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect();
    let weights = glb.floats(&weights, 4, "VEC4");
    let smile: Vec<f32> = (0..6).flat_map(|_| [0.0, 0.0, 0.1]).collect();
    let smile = glb.floats(&smile, 3, "VEC3");
    let indices: Vec<u8> = [0u16, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4].iter().flat_map(|index| index.to_le_bytes()).collect();
    let indices = glb.accessor(indices, 5123, 12, "SCALAR", None);
    let binds: Vec<f32> = [0.0f32, 1.0, 2.0].iter().flat_map(|y| Mat4::from_translation(Vec3::new(0.0, *y, 0.0)).inverse().to_cols_array()).collect();
    let binds = glb.floats(&binds, 16, "MAT4");
    let animations: Vec<Value> = clips.into_iter().map(|clip| animation(&mut glb, clip)).collect();
    let json = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 5] }],
        "nodes": [
            { "name": "Rig", "children": [1, 4] },
            { "name": "Root", "children": [2] },
            { "name": "Arm", "translation": [0.0, 1.0, 0.0], "children": [3] },
            { "name": "Hand", "translation": [0.0, 1.0, 0.0] },
            { "name": "Body", "mesh": 0, "skin": 0 },
            { "name": "Prop", "translation": [2.0, 0.0, 0.0] },
        ],
        "meshes": [{
            "name": "Body",
            "primitives": [{
                "attributes": { "POSITION": position, "JOINTS_0": joints, "WEIGHTS_0": weights },
                "indices": indices,
                "targets": [{ "POSITION": smile }],
            }],
            "weights": [0.0],
            "extras": { "targetNames": ["Smile"] },
        }],
        "skins": [{ "joints": [1, 2, 3], "inverseBindMatrices": binds }],
        "animations": animations,
    });
    glb.bytes(json)
}

/// Six clips of different lengths: `wave` (2 s: Arm and Hand), `nod` (0.5 s: Root, and Arm's
/// translation stepped), `blink` (1 s: the shape key), `drift` (3 s: the Prop), one unnamed
/// (0.5 s: Hand's scale), and a second `nod` (1 s: Hand).
fn six_clips() -> Vec<u8> {
    let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
    rig_file(vec![
        (
            Some("wave"),
            vec![
                (2, "rotation", vec![0.0, 1.0, 2.0], [ID, quat(z, 90.0), ID].concat(), "LINEAR"),
                (3, "rotation", vec![0.0, 2.0], [ID, quat(z, -30.0)].concat(), "LINEAR"),
            ],
        ),
        (
            Some("nod"),
            vec![
                (1, "rotation", vec![0.0, 0.25, 0.5], [ID, quat(x, 45.0), ID].concat(), "LINEAR"),
                (2, "translation", vec![0.0, 0.25], vec![0.0, 1.0, 0.0, 0.0, 1.5, 0.0], "STEP"),
            ],
        ),
        (Some("blink"), vec![(4, "weights", vec![0.0, 0.5, 1.0], vec![0.0, 1.0, 0.0], "LINEAR")]),
        (Some("drift"), vec![(5, "translation", vec![0.0, 3.0], vec![2.0, 0.0, 0.0, 5.0, 0.0, 0.0], "LINEAR")]),
        (None, vec![(3, "scale", vec![0.0, 0.5], vec![1.0, 1.0, 1.0, 2.0, 2.0, 2.0], "LINEAR")]),
        (Some("nod"), vec![(3, "rotation", vec![0.0, 1.0], [ID, quat(y, 90.0)].concat(), "LINEAR")]),
    ])
}

fn id(scene: &Scene, name: &str) -> Id {
    scene.object_named(name).unwrap().id
}

/// Where bone `bone`'s head is in the world at `frame`.
fn head(scene: &Scene, bone: &str, frame: f32) -> Vec3 {
    let at = scene.at_frame(frame);
    let rig = id(&at, "Rig");
    let poses = kition_scene_model::constraints::bone_matrices(&at, rig, 0);
    at.world_matrix(rig).unwrap().transform_point3(poses[bone].w_axis.truncate())
}

/// A glTF (Y-up) point in the scene (Z-up).
fn scene_point(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, -z, y)
}

fn near(a: Vec3, b: Vec3, what: &str) {
    assert!(a.abs_diff_eq(b, 1e-3), "{what}: {a} is not {b}");
}

/// Makes `object` play `action` (its keys replace the object's own), as `action.assign` does.
fn play(scene: &mut Scene, object: Id, action: &str) {
    let action = scene.animation.action(action).cloned().unwrap();
    scene.animation.channels.retain(|channel| channel.target != object);
    for channel in action.channels {
        scene.animation.channels.push(Channel {
            target: object,
            property: channel.property,
            index: channel.index,
            path: channel.path,
            keys: channel.keys,
            driver: None,
            modifiers: Vec::new(),
        });
    }
}

fn imported(bytes: &[u8]) -> (Scene, kition_scene_exchange::Placed) {
    let mut scene = Scene::empty();
    let placed = place_imported(&mut scene, import(bytes, Format::Glb).unwrap()).unwrap();
    scene.validate().unwrap();
    (scene, placed)
}

fn gltf_json(bytes: &[u8]) -> Value {
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + length]).unwrap()
}

/// Each animation's name and its last input time.
fn clips_of(json: &Value) -> Vec<(String, f64)> {
    json["animations"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|animation| {
                    let end = animation["samplers"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|sampler| json["accessors"][sampler["input"].as_u64().unwrap() as usize]["max"][0].as_f64().unwrap())
                        .fold(f64::MIN, f64::max);
                    (animation["name"].as_str().unwrap().to_string(), end)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn ranges(scene: &Scene) -> Vec<(String, (f32, f32))> {
    scene.animation.actions.iter().map(|action| (action.name.clone(), action.range().unwrap())).collect()
}

#[test]
fn every_animation_becomes_an_action_and_only_the_first_plays() {
    let (scene, placed) = imported(&six_clips());
    // Named after the clips (unnamed: Animation; a repeated name made unique), one per object.
    assert_eq!(
        ranges(&scene),
        [
            ("wave".to_string(), (0.0, 48.0)),
            ("nod".into(), (0.0, 12.0)),
            ("blink".into(), (0.0, 24.0)),
            ("drift".into(), (0.0, 72.0)),
            ("Animation".into(), (0.0, 12.0)),
            ("nod.001".into(), (0.0, 24.0)),
        ]
    );
    let (rig, body, prop) = (id(&scene, "Rig"), id(&scene, "Body"), id(&scene, "Prop"));
    let owners: Vec<(&str, Id, bool)> = placed.actions.iter().map(|action| (action.name.as_str(), action.object, action.playing)).collect();
    assert_eq!(
        owners,
        [
            ("wave", rig, true),
            ("nod", rig, false),
            ("blink", body, false),
            ("drift", prop, false),
            ("Animation", rig, false),
            ("nod.001", rig, false)
        ]
    );
    // Each object stashes its clips as muted tracks named after them.
    let tracks = |object: Id| -> Vec<(String, bool, String)> {
        scene.object(object).unwrap().nla.tracks.iter().map(|track| (track.name.clone(), track.muted, track.strips[0].action.clone())).collect()
    };
    assert_eq!(
        tracks(rig),
        [
            ("wave".into(), true, "wave".into()),
            ("nod".into(), true, "nod".into()),
            ("Animation".into(), true, "Animation".into()),
            ("nod.001".into(), true, "nod.001".into())
        ]
    );
    assert_eq!(tracks(body), [("blink".to_string(), true, "blink".to_string())]);
    // Only the first clip plays: the rig's own keys are wave's, nothing else is keyed.
    let wave = scene.animation.action("wave").unwrap();
    assert!(scene.animation.channels.iter().all(|channel| channel.target == rig));
    assert_eq!(scene.animation.channels.len(), wave.channels.len());
    for channel in &scene.animation.channels {
        let theirs =
            wave.channels.iter().find(|other| other.property == channel.property && other.index == channel.index && other.path == channel.path);
        assert_eq!(theirs.map(|other| &other.keys), Some(&channel.keys));
    }
    // The timeline is the clip that plays.
    assert_eq!((scene.animation.timeline.start, scene.animation.timeline.end), (0, 48));
    // Wave: the arm turns a quarter turn about glTF's Z and back.
    near(head(&scene, "Hand", 0.0), scene_point(0.0, 2.0, 0.0), "wave at 0");
    near(head(&scene, "Hand", 12.0), scene_point(-std::f32::consts::FRAC_1_SQRT_2, 1.0 + std::f32::consts::FRAC_1_SQRT_2, 0.0), "wave at 12");
    near(head(&scene, "Hand", 24.0), scene_point(-1.0, 1.0, 0.0), "wave at 24");
    near(head(&scene, "Hand", 48.0), scene_point(0.0, 2.0, 0.0), "wave at 48");
    assert!(scene.object(body).unwrap().mesh().unwrap().shape_keys[0].value.abs() < 1e-6);
    assert_eq!(scene.object(prop).unwrap().location, Vec3::new(2.0, 0.0, 0.0));
}

#[test]
fn a_clip_holds_at_rest_what_it_leaves_alone_and_keeps_its_steps() {
    let (mut scene, _) = imported(&six_clips());
    let rig = id(&scene, "Rig");
    // Wave turned the arm; nod does not touch the arm's turn, so the arm is back at rest.
    scene.go_to_frame(24.0);
    play(&mut scene, rig, "nod");
    near(head(&scene, "Hand", 0.0), scene_point(0.0, 2.0, 0.0), "nod at 0");
    // Before the step the arm is a metre long; from it, 1.5 m.
    let before = 37.5f32.to_radians();
    near(head(&scene, "Hand", 5.0), scene_point(0.0, 2.0 * before.cos(), 2.0 * before.sin()), "nod at 5");
    let at = 45f32.to_radians();
    near(head(&scene, "Hand", 6.0), scene_point(0.0, 2.5 * at.cos(), 2.5 * at.sin()), "nod at 6");
    // The shape key clip and the object clip play on their objects.
    let (body, prop) = (id(&scene, "Body"), id(&scene, "Prop"));
    play(&mut scene, body, "blink");
    play(&mut scene, prop, "drift");
    let at = scene.at_frame(6.0);
    assert!((at.object(body).unwrap().mesh().unwrap().shape_keys[0].value - 0.5).abs() < 1e-4);
    let at = scene.at_frame(36.0);
    near(at.object(prop).unwrap().location, Vec3::new(3.5, 0.0, 0.0), "drift at 36");
}

/// Every action of `a` keys the same values as `b`'s of the same name, frame by frame.
fn same_actions(a: &Scene, b: &Scene) {
    let names = |scene: &Scene| scene.animation.actions.iter().map(|action| action.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(a), names(b));
    for action in &a.animation.actions {
        let other: &Action = b.animation.action(&action.name).unwrap();
        let ((first, last), (other_first, other_last)) = (action.range().unwrap(), other.range().unwrap());
        assert!(
            (first - other_first).abs() < 1e-3 && (last - other_last).abs() < 1e-3,
            "{}: {first}–{last} against {other_first}–{other_last}",
            action.name
        );
        for channel in &action.channels {
            let mut frame = first;
            while frame <= last {
                let mine = action.value(channel.property, channel.index, &channel.path, frame).unwrap();
                let theirs = other.value(channel.property, channel.index, &channel.path, frame);
                assert!(
                    theirs.is_some_and(|theirs| (mine - theirs).abs() < 2e-3),
                    "{} {:?}[{}] {} at {frame}: {mine} against {theirs:?}",
                    action.name,
                    channel.property,
                    channel.index,
                    channel.path
                );
                frame += 0.5;
            }
        }
    }
}

#[test]
fn clips_go_out_as_animations_of_their_own_and_come_back_the_same() {
    let (scene, _) = imported(&six_clips());
    let bytes = export(&scene, Format::Glb, None).unwrap();
    let json = gltf_json(&bytes);
    // One animation per clip, by name and over its own seconds; the keys that play are wave's,
    // so no `Animation` of them besides.
    let clips = clips_of(&json);
    let expected = [("wave", 2.0), ("nod", 0.5), ("blink", 1.0), ("drift", 3.0), ("Animation", 0.5), ("nod.001", 1.0)];
    assert_eq!(clips.len(), expected.len(), "{clips:?}");
    for ((name, end), (want, want_end)) in clips.iter().zip(expected) {
        assert_eq!(name, want);
        assert!((end - want_end).abs() < 1e-4, "{name} ends at {end}");
    }
    assert_eq!(json["skins"][0]["joints"].as_array().unwrap().len(), 3);
    // Read back: the same actions keying the same values, the same clip playing.
    let (back, placed) = imported(&bytes);
    same_actions(&scene, &back);
    assert!(placed.actions.iter().any(|action| action.name == "wave" && action.playing));
    for frame in [0.0, 6.0, 12.0, 24.0, 36.0, 48.0] {
        near(head(&back, "Hand", frame), head(&scene, "Hand", frame), &format!("hand at {frame}"));
    }
    // And out again: the same animations.
    let again = clips_of(&gltf_json(&export(&back, Format::Glb, None).unwrap()));
    assert_eq!(again.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), expected.map(|(name, _)| name));
}

#[test]
fn edited_own_keys_go_out_beside_the_clips() {
    let (mut scene, _) = imported(&six_clips());
    let rig = id(&scene, "Rig");
    // The rig's own keys no longer are wave's: they go out as `Animation`, the stashed wave too.
    for channel in scene.animation.channels.iter_mut().filter(|channel| channel.target == rig) {
        for key in &mut channel.keys {
            key.value += 0.1;
        }
    }
    let names: Vec<String> = clips_of(&gltf_json(&export(&scene, Format::Glb, None).unwrap())).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["Animation", "wave", "nod", "blink", "drift", "Animation.001", "nod.001"]);
}

#[test]
fn one_animation_plays_on_the_timeline_and_keeps_its_name() {
    let bytes = rig_file(vec![(Some("Spin"), vec![(5, "rotation", vec![0.0, 1.0], [ID, quat(Vec3::Y, 90.0)].concat(), "LINEAR")])]);
    let (scene, placed) = imported(&bytes);
    let prop = id(&scene, "Prop");
    // Its keys play, as before; it is also an action.
    assert!(scene.animation.channels.iter().any(|channel| channel.target == prop && channel.property == Property::Rotation));
    let turned = scene.at_frame(24.0);
    let turned = turned.object(prop).unwrap().rotation;
    assert!((turned.z - 90.0).abs() < 1e-4f32.to_degrees(), "{turned}");
    assert_eq!(placed.actions.len(), 1);
    assert_eq!((placed.actions[0].name.as_str(), placed.actions[0].playing), ("Spin", true));
    let clips = clips_of(&gltf_json(&export(&scene, Format::Glb, None).unwrap()));
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].0, "Spin");
    assert!((clips[0].1 - 1.0).abs() < 1e-4);
}

#[test]
fn a_scene_with_no_actions_goes_out_as_one_animation() {
    let mut scene = Scene::starter();
    let cube = id(&scene, "Cube");
    scene.insert_key(cube, Property::Location, 1.0).unwrap();
    scene.object_mut(cube).unwrap().location = Vec3::new(3.0, 0.0, 1.0);
    scene.insert_key(cube, Property::Location, 11.0).unwrap();
    let clips = clips_of(&gltf_json(&export(&scene, Format::Glb, None).unwrap()));
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].0, "Animation");
    assert!((clips[0].1 - 11.0 / 24.0).abs() < 1e-4);
    // Read back, it is one clip (an action) that plays.
    let mut back = Scene::empty();
    place(&mut back, import(&export(&scene, Format::Glb, None).unwrap(), Format::Glb).unwrap()).unwrap();
    assert_eq!(back.animation.actions.len(), 1);
}

#[test]
fn hostile_clip_data_is_refused() {
    let bytes = six_clips();
    let mut json = gltf_json(&bytes);
    // A channel naming a sampler the clip does not have is refused.
    json["animations"][1]["channels"][0]["sampler"] = 7.into();
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut text = serde_json::to_vec(&json).unwrap();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let rest = &bytes[20 + length..];
    let mut broken = Vec::new();
    broken.extend(b"glTF");
    broken.extend(2u32.to_le_bytes());
    broken.extend(((20 + text.len() + rest.len()) as u32).to_le_bytes());
    broken.extend((text.len() as u32).to_le_bytes());
    broken.extend(0x4E4F_534Au32.to_le_bytes());
    broken.extend(text);
    broken.extend(rest);
    assert!(import(&broken, Format::Glb).is_err());
}

#[test]
fn mixed_steps_hold_the_prop_while_it_scales() {
    let (scene, _) = imported(&rig_file(vec![(
        Some("Prop step"),
        vec![
            (5, "translation", vec![0.0, 1.0], vec![2.0, 0.0, 0.0, 8.0, 0.0, 0.0], "STEP"),
            (5, "scale", vec![0.0, 1.0], vec![1.0, 1.0, 1.0, 3.0, 3.0, 3.0], "LINEAR"),
        ],
    )]));
    let check = |scene: &Scene| {
        let prop = id(scene, "Prop");
        for frame in [0.0, 12.0, 23.5, 24.0] {
            let at = scene.at_frame(frame);
            let object = at.object(prop).unwrap();
            near(object.location, Vec3::X * if frame < 24.0 { 2.0 } else { 8.0 }, "stepped position");
            near(object.scale, Vec3::splat(1.0 + frame / 12.0), "linear scale");
        }
    };
    check(&scene);
    let (back, _) = imported(&export(&scene, Format::Glb, None).unwrap());
    check(&back);
    same_actions(&scene, &back);
}

#[test]
fn mixed_steps_keep_an_arm_joint_in_place_as_it_turns() {
    let (scene, _) = imported(&rig_file(vec![(
        Some("Joint step"),
        vec![
            (2, "translation", vec![0.0, 1.0], vec![0.0, 1.0, 0.0, 0.0, 1.5, 0.0], "STEP"),
            (2, "rotation", vec![0.0, 1.0], [ID, quat(Vec3::Z, 90.0)].concat(), "LINEAR"),
        ],
    )]));
    let check = |scene: &Scene| {
        for frame in [0.0, 12.0, 23.5, 24.0] {
            let y = if frame < 24.0 { 1.0 } else { 1.5 };
            let angle = std::f32::consts::FRAC_PI_2 * frame / 24.0;
            near(head(scene, "Arm", frame), scene_point(0.0, y, 0.0), "arm held");
            near(head(scene, "Hand", frame), scene_point(-angle.sin(), y + angle.cos(), 0.0), "hand still turns");
        }
    };
    check(&scene);
    let (back, _) = imported(&export(&scene, Format::Glb, None).unwrap());
    check(&back);
}

#[test]
fn mixed_steps_ignore_the_mesh_weights_when_sampling_its_position() {
    let (scene, _) = imported(&rig_file(vec![(
        Some("Body step"),
        vec![
            (4, "translation", vec![0.0, 1.0], vec![0.0, 0.0, 0.0, 4.0, 0.0, 0.0], "STEP"),
            (4, "weights", vec![0.0, 0.25, 1.0], vec![0.0, 1.0, 0.0], "LINEAR"),
        ],
    )]));
    let at = scene.at_frame(15.0);
    let body = at.object_named("Body").unwrap();
    near(body.location, Vec3::ZERO, "body held");
    assert!((body.mesh().unwrap().shape_keys[0].value - 0.5).abs() < 1e-4);
    near(scene.at_frame(24.0).object_named("Body").unwrap().location, Vec3::X * 4.0, "body steps");
}

#[test]
fn mixed_steps_export_each_path_with_its_own_sampler() {
    let mut scene = Scene::starter();
    let cube = id(&scene, "Cube");
    for frame in [0.0, 24.0] {
        let object = scene.object_mut(cube).unwrap();
        object.location.x = frame / 12.0;
        object.rotation.z = frame * 3.0;
        object.scale = Vec3::splat(1.0 + frame / 24.0);
        for property in [Property::Location, Property::Rotation, Property::Scale] {
            scene.insert_key(cube, property, frame).unwrap();
        }
    }
    for channel in &mut scene.animation.channels {
        for key in &mut channel.keys {
            key.interpolation = if channel.property == Property::Location { Interpolation::Linear } else { Interpolation::Constant };
        }
    }
    let json = gltf_json(&export(&scene, Format::Glb, Some(&[cube])).unwrap());
    let animation = &json["animations"][0];
    for (path, mode) in [("rotation", "STEP"), ("scale", "STEP"), ("translation", "LINEAR")] {
        let channel = animation["channels"].as_array().unwrap().iter().find(|c| c["target"]["path"] == path).unwrap();
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        assert_eq!(sampler["interpolation"], mode, "{path}");
        assert_eq!(json["accessors"][sampler["input"].as_u64().unwrap() as usize]["count"], 2, "{path} only needs its two keys");
    }
}

#[test]
fn mixed_steps_keep_a_fractional_jump_while_a_curve_is_baked() {
    let mut scene = Scene::starter();
    let cube = id(&scene, "Cube");
    for frame in [0.0, 4.5] {
        let object = scene.object_mut(cube).unwrap();
        object.location.x = frame;
        object.scale.x = 1.0 + frame;
        scene.insert_key(cube, Property::Location, frame).unwrap();
        scene.insert_key(cube, Property::Scale, frame).unwrap();
    }
    for channel in &mut scene.animation.channels {
        if channel.property == Property::Location && channel.index == 0 {
            channel.keys[0].interpolation = Interpolation::Constant;
        }
    }
    let (back, _) = imported(&export(&scene, Format::Glb, Some(&[cube])).unwrap());
    for frame in [0.0, 1.0, 4.0, 4.25, 4.5, 5.0] {
        let at = back.at_frame(frame);
        let object = at.object_named("Cube").unwrap();
        assert!((object.location.x - if frame < 4.5 { 0.0 } else { 4.5 }).abs() < 1e-4, "{frame}: {}", object.location.x);
        // Between samples the baked channel follows the straight line to the next key.
        let scale = |frame| scene.at_frame(frame).object(cube).unwrap().scale;
        let expected = if frame == 4.25 { scale(4.0).lerp(scale(4.5), 0.5) } else { scale(frame) };
        near(object.scale, expected, "baked scale");
    }
}

#[test]
fn mixed_steps_only_the_child_is_selected_and_the_parent_turns_smoothly() {
    let mut scene = Scene::starter();
    let (parent, child) = (id(&scene, "Light"), id(&scene, "Cube"));
    scene.object_mut(parent).unwrap().location = Vec3::ZERO;
    scene.object_mut(child).unwrap().parent = Some(parent);
    for (frame, x, scale, turn) in [(0.0, 2.0, 1.0, 0.0), (24.0, 4.0, 2.0, 90.0)] {
        scene.object_mut(parent).unwrap().rotation = Vec3::Z * turn;
        scene.object_mut(parent).unwrap().scale = Vec3::splat(scale);
        scene.object_mut(child).unwrap().location = Vec3::X * x;
        scene.insert_key(parent, Property::Rotation, frame).unwrap();
        scene.insert_key(parent, Property::Scale, frame).unwrap();
        scene.insert_key(child, Property::Location, frame).unwrap();
    }
    for channel in &mut scene.animation.channels {
        channel.keys[0].interpolation = if channel.target == parent { Interpolation::Linear } else { Interpolation::Constant };
    }
    scene.go_to_frame(0.0);
    let (back, _) = imported(&export(&scene, Format::Glb, Some(&[child])).unwrap());
    let cube = id(&back, "Cube");
    assert_eq!(back.object(cube).unwrap().parent, Some(id(&back, "Light")));
    for frame in [0.0, 0.5, 12.0, 23.5, 24.0] {
        let t = frame / 24.0;
        let (sin, cos) = (std::f32::consts::FRAC_PI_2 * t).sin_cos();
        let x = if frame < 24.0 { 2.0 } else { 4.0 };
        let at = back.at_frame(frame);
        near(at.object(cube).unwrap().location, Vec3::X * x, "local position");
        near(at.world_matrix(cube).unwrap().w_axis.truncate(), Vec3::new(cos, sin, 0.0) * x * (1.0 + t), "world position");
    }
}

#[test]
fn mixed_steps_a_joint_keeps_moving_with_an_intermediate_node() {
    // The non-joint Scale and the Arm joint are folded into a single bone pose.
    let mut glb = Glb::default();
    let clip = animation(
        &mut glb,
        (
            Some("Reach"),
            vec![
                (2, "scale", vec![0.0, 1.0], vec![1.0, 1.0, 1.0, 2.0, 2.0, 2.0], "LINEAR"),
                (3, "translation", vec![0.0, 0.5], vec![0.0, 1.0, 0.0, 0.0, 2.0, 0.0], "STEP"),
            ],
        ),
    );
    let (scene, _) = imported(&glb.bytes(json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "Rig", "children": [1] },
            { "name": "Root", "children": [2] },
            { "name": "Scale", "children": [3] },
            { "name": "Arm", "translation": [0.0, 1.0, 0.0] },
        ],
        "skins": [{ "joints": [1, 3] }], "animations": [clip],
    })));
    for frame in [12.0, 12.5, 18.0, 24.0] {
        near(head(&scene, "Arm", frame), scene_point(0.0, 2.0 * (1.0 + frame / 24.0), 0.0), "scale after the step");
    }
}
