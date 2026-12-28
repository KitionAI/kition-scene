//! An animation in an FBX file goes to what it moves: to the shape key and the bone of its own object,
//! whatever others are called, and from the place the still file gives a node.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_fbx::node::{self, Node, Prop};
use kition_scene_model::fmodifier::{FModifier, FModifierKind};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{Armature, Bone, Mesh, Modifier, ModifierKind, ObjectData, Property, Scene, ShapeKey, VertexGroup};

const FRAMES: [f32; 3] = [1.0, 6.0, 11.0];

fn read(bytes: &[u8]) -> Scene {
    let mut scene = Scene::empty();
    kition_scene_exchange::place(&mut scene, kition_scene_fbx::read(bytes).unwrap()).unwrap();
    scene
}

/// A triangle with a shape key per name.
fn face(names: &[&str]) -> ObjectData {
    ObjectData::mesh(Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        faces: vec![vec![0, 1, 2]],
        shape_keys: names.iter().map(|name| ShapeKey { name: (*name).into(), offsets: vec![Vec3::Z * 0.1; 3], value: 0.0 }).collect(),
        ..Mesh::default()
    })
}

/// Keys a shape key of an object from `first` at frame 1 to `last` at frame 11.
fn key(scene: &mut Scene, object: u32, slot: usize, first: f32, last: f32) {
    for (frame, value) in [(1.0, first), (11.0, last)] {
        let name = {
            let key = &mut scene.object_mut(object).unwrap().mesh_mut().unwrap().shape_keys[slot];
            key.value = value;
            key.name.clone()
        };
        scene.insert_key_at(object, Property::ShapeKey, &name, frame).unwrap();
    }
}

/// The values of an object's shape keys at the frames, a row per frame.
fn values(scene: &Scene, name: &str) -> Vec<Vec<f32>> {
    let at = |frame: f32| {
        let scene = scene.at_frame(frame);
        scene.object_named(name).unwrap().mesh().unwrap().shape_keys.iter().map(|key| (key.value * 1000.0).round() / 1000.0).collect()
    };
    FRAMES.map(at).to_vec()
}

#[test]
fn shape_keys_of_one_name_play_on_their_own_objects() {
    let mut scene = Scene::empty();
    let (one, other) = (scene.add_object("One", face(&["Smile"])), scene.add_object("Other", face(&["Smile"])));
    key(&mut scene, one, 0, 0.0, 1.0);
    key(&mut scene, other, 0, 1.0, 0.5);
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
    assert_eq!(values(&back, "One"), [[0.0], [0.5], [1.0]]);
    assert_eq!(values(&back, "Other"), [[1.0], [0.75], [0.5]]);
}

/// Another program's file can leave a channel without a name, or name two of a mesh alike.
#[test]
fn shape_keys_without_a_name_of_their_own_play_too() {
    let mut scene = Scene::empty();
    let face = scene.add_object("Face", face(&["Smile", "Frown"]));
    key(&mut scene, face, 0, 0.0, 1.0);
    key(&mut scene, face, 1, 1.0, 0.5);
    let bytes = kition_scene_fbx::write(&scene, None).unwrap();
    for (named, keys) in [("", ["Smile", "Frown"]), ("Mood", ["Mood", "Mood.001"])] {
        let (mut nodes, _) = node::parse(&bytes).unwrap();
        let objects: &mut Vec<Node> = &mut nodes.iter_mut().find(|node| node.name == "Objects").unwrap().children;
        for channel in objects.iter_mut().filter(|node| node.prop(2).and_then(Prop::as_str) == Some("BlendShapeChannel")) {
            channel.props[1] = Prop::String(format!("{named}\u{0}\u{1}SubDeformer"));
        }
        let back = read(&node::write_binary(&nodes));
        let mesh = back.object_named("Face").unwrap().mesh().unwrap();
        assert_eq!(mesh.shape_keys.iter().map(|key| key.name.as_str()).collect::<Vec<_>>(), keys);
        assert_eq!(values(&back, "Face"), [[0.0, 1.0], [0.5, 0.75], [1.0, 0.5]], "{named:?}");
    }
}

/// A rig of one bone, standing away from the origin and turned, with a mesh it deforms hanging on it.
fn rig(scene: &mut Scene, name: &str, at: Vec3) -> (u32, u32) {
    let rig = scene.add_object(name, ObjectData::Armature(Armature { bones: vec![Bone::new("Bone", Vec3::ZERO, Vec3::Z)] }));
    let object = scene.object_mut(rig).unwrap();
    object.location = at;
    object.rotation = Vec3::new(0.0, 0.0, 30.0);
    let skin = ObjectData::mesh(Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        faces: vec![vec![0, 1, 2]],
        groups: vec![VertexGroup { name: "Bone".into(), weights: vec![1.0; 3] }],
        ..Mesh::default()
    });
    let skin = scene.add_object(&format!("{name} skin"), skin);
    let object = scene.object_mut(skin).unwrap();
    object.parent = Some(rig);
    object.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some(rig), preserve_volume: false, deform: Default::default() }));
    (rig, skin)
}

/// A mesh with a skin goes out at the root of the file. Its keys were written as if it still hung on
/// its rig, and read as if it did not hang on the rig it comes back under, so it jumped when it played.
#[test]
fn a_skinned_mesh_moves_from_where_it_stands() {
    let mut scene = Scene::empty();
    let (rig, skin) = rig(&mut scene, "Rig", Vec3::new(3.0, 0.0, 1.0));
    for (object, to) in [(rig, Vec3::new(5.0, 1.0, 1.0)), (skin, Vec3::new(0.0, 2.0, 0.0))] {
        scene.insert_key(object, Property::Location, 1.0).unwrap();
        scene.object_mut(object).unwrap().location = to;
        scene.insert_key(object, Property::Location, 11.0).unwrap();
    }
    let bytes = kition_scene_fbx::write(&scene, None).unwrap();
    // The bones of another program's file can hang on nothing.
    let (mut loose, _) = node::parse(&bytes).unwrap();
    let objects: &mut Vec<Node> = &mut loose.iter_mut().find(|node| node.name == "Objects").unwrap().children;
    let before = objects.len();
    objects.retain(|node| node.name != "Model" || node.prop(2).and_then(Prop::as_str) != Some("Null"));
    assert_eq!(objects.len(), before - 1, "the rig is the only plain node");
    for (file, back) in [("written", read(&bytes)), ("loose bones", read(&node::write_binary(&loose)))] {
        for frame in FRAMES {
            let world = |scene: &Scene| {
                let scene = scene.at_frame(frame);
                scene.world_matrix(scene.object_named("Rig skin").unwrap().id).unwrap()
            };
            assert!(world(&back).abs_diff_eq(world(&scene), 1e-3), "{file}, frame {frame}:\n{}\n{}", world(&scene), world(&back));
        }
    }
}

fn world(scene: &Scene, name: &str, frame: f32) -> Mat4 {
    let scene = scene.at_frame(frame);
    scene.world_matrix(scene.object_named(name).unwrap().id).unwrap()
}

fn id_of(node: &Node) -> i64 {
    node.prop(0).and_then(Prop::as_i64).unwrap()
}

fn section<'a>(nodes: &'a mut [Node], name: &str) -> &'a mut Vec<Node> {
    &mut nodes.iter_mut().find(|node| node.name == name).unwrap().children
}

/// The id of the model called `name`.
fn model(nodes: &mut [Node], name: &str) -> i64 {
    let start = format!("{name}\u{0}");
    let models = section(nodes, "Objects").iter().filter(|node| node.name == "Model");
    models.filter(|node| node.prop(1).and_then(Prop::as_str).unwrap().starts_with(&start)).map(id_of).next().unwrap()
}

/// Leaves the curves of a model the keys at `kept` alone, of one for each frame.
fn thin(nodes: &mut [Node], name: &str, kept: &[usize]) {
    let model = model(nodes, name);
    let links: Vec<(i64, i64)> = section(nodes, "Connections")
        .iter()
        .map(|link| (link.prop(1).and_then(Prop::as_i64).unwrap(), link.prop(2).and_then(Prop::as_i64).unwrap()))
        .collect();
    let under = |parent: i64| links.iter().filter(move |link| link.1 == parent).map(|link| link.0);
    let curves: Vec<i64> = under(model).flat_map(under).collect();
    let mut thinned = 0;
    for curve in section(nodes, "Objects").iter_mut().filter(|node| node.name == "AnimationCurve" && curves.contains(&id_of(node))) {
        for child in &mut curve.children {
            match (child.name.as_str(), &mut child.props[0]) {
                ("KeyTime", Prop::I64Array(times)) => *times = kept.iter().map(|at| times[*at]).collect(),
                ("KeyValueFloat", Prop::F32Array(values)) => *values = kept.iter().map(|at| values[*at]).collect(),
                ("KeyAttrRefCount", Prop::I32Array(counts)) => *counts = vec![kept.len() as i32],
                _ => {}
            }
        }
        thinned += 1;
    }
    assert_eq!(thinned, 9, "a location, a rotation and a scale of {name}");
}

/// Another program's file has keys where the motion turns, and not at every frame: a mesh that goes
/// straight on while its rig goes out and back has none where the rig is farthest.
#[test]
fn a_skinned_mesh_stands_right_between_its_own_keys_too() {
    let mut scene = Scene::empty();
    let (rig, skin) = rig(&mut scene, "Rig", Vec3::new(3.0, 0.0, 1.0));
    for (frame, out, on) in [(1.0, 3.0, 0.0), (6.0, 8.0, 0.0), (11.0, 3.0, 2.0)] {
        for (object, x) in [(rig, out), (skin, on)] {
            scene.object_mut(object).unwrap().location.x = x;
            scene.insert_key(object, Property::Location, frame).unwrap();
        }
    }
    let (mut nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    thin(&mut nodes, "Rig", &[0, 5, 10]);
    thin(&mut nodes, "Rig skin", &[0, 10]);
    let back = read(&node::write_binary(&nodes));
    let [first, middle, last] = FRAMES.map(|frame| world(&back, "Rig skin", frame).w_axis);
    for (frame, stands) in [(1.0, first), (11.0, last)] {
        assert!(stands.abs_diff_eq(world(&scene, "Rig skin", frame).w_axis, 1e-3), "frame {frame}: {stands}");
    }
    assert!(first.distance(last) > 1.9, "the mesh moves: {first} to {last}");
    assert!(middle.abs_diff_eq((first + last) / 2.0, 1e-3), "half way it is half way: {middle}");
    assert!(world(&back, "Rig", 6.0).abs_diff_eq(world(&scene, "Rig", 6.0), 1e-3), "and the rig is out");
}

/// A value the animation holds from its first key to its last says something when the still file has
/// another: a bent bone, or a mesh that keeps its distance to its rig.
#[test]
fn a_value_held_all_along_is_kept_when_the_still_file_has_another() {
    let mut scene = Scene::empty();
    let (rig, skin) = rig(&mut scene, "Rig", Vec3::new(0.0, 0.0, 1.0));
    let bend = |scene: &mut Scene, turn: f32| {
        let ObjectData::Armature(armature) = &mut scene.object_mut(rig).unwrap().data else { panic!("a rig") };
        armature.bone_mut("Bone").unwrap().pose.rotation.x = turn;
    };
    for (frame, x) in [(1.0, 0.0), (11.0, 10.0)] {
        scene.object_mut(rig).unwrap().location.x = x;
        scene.object_mut(skin).unwrap().location.x = 2.0;
        bend(&mut scene, 40.0);
        scene.insert_key(rig, Property::Location, frame).unwrap();
        scene.insert_key(skin, Property::Location, frame).unwrap();
        scene.insert_key_at(rig, Property::BoneRotation, "Bone", frame).unwrap();
    }
    scene.object_mut(rig).unwrap().location.x = 0.0;
    scene.object_mut(skin).unwrap().location.x = 0.0;
    bend(&mut scene, 0.0);
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
    for frame in FRAMES {
        let (is, was) = (world(&back, "Rig skin", frame), world(&scene, "Rig skin", frame));
        assert!(is.abs_diff_eq(was, 1e-3), "frame {frame}:\n{was}\n{is}");
        let still = back.at_frame(frame);
        let ObjectData::Armature(armature) = &still.object_named("Rig").unwrap().data else { panic!("a rig") };
        assert!((armature.bones[0].pose.rotation.x - 40.0).abs() < 0.1, "frame {frame}: {}", armature.bones[0].pose.rotation);
    }
    // What stands as the still file has it takes no keys.
    let of = |target: u32| back.object(target).unwrap().name.clone();
    let mut played: Vec<String> =
        back.animation.channels.iter().map(|channel| format!("{} {:?} {}", of(channel.target), channel.property, channel.index)).collect();
    played.sort();
    assert_eq!(played, ["Rig BoneRotation 0", "Rig Location 0", "Rig skin Location 0", "Rig skin Location 1"]);
}

/// Two arms whose upper bones the file names alike: each lower bone stays on its own.
#[test]
fn a_bone_hangs_on_its_own_parent_when_another_has_its_name() {
    let mut scene = Scene::empty();
    let mut bones = Vec::new();
    for (side, x) in [("Left", 0.0), ("Right", 5.0)] {
        let at = Vec3::X * x;
        bones.push(Bone::new(side, at, at + Vec3::Z));
        bones.push(Bone { parent: Some(side.into()), ..Bone::new(format!("{side} hand"), at + Vec3::Z, at + Vec3::Z * 2.0) });
    }
    scene.add_object("Rig", ObjectData::Armature(Armature { bones }));
    let (mut nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    let right = model(&mut nodes, "Right");
    let bone = section(&mut nodes, "Objects").iter_mut().find(|node| node.name == "Model" && id_of(node) == right).unwrap();
    bone.props[1] = Prop::String("Left\u{0}\u{1}Model".into());
    let back = read(&node::write_binary(&nodes));
    let ObjectData::Armature(armature) = &back.object_named("Rig").unwrap().data else { panic!("a rig") };
    for (hand, x) in [("Left hand", 0.0), ("Right hand", 5.0)] {
        let parent = armature.bone(hand).unwrap().parent.clone().unwrap();
        let head = armature.bone(&parent).unwrap().head;
        assert!(head.abs_diff_eq(Vec3::X * x, 1e-3), "{hand} hangs on {parent} at {head}");
    }
}

/// A mesh's keys are taken for every object that shows it, and count against what is read of a file.
#[test]
fn keys_taken_for_every_object_that_shows_a_mesh_have_an_end() {
    let mut scene = Scene::empty();
    let shown = scene.add_object("Face 0", face(&["Smile"]));
    key(&mut scene, shown, 0, 0.0, 1.0);
    for other in 1..30 {
        scene.add_object(&format!("Face {other}"), ObjectData::Empty { size: 1.0 });
    }
    let (mut nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    let geometry = section(&mut nodes, "Objects").iter().find(|node| node.name == "Geometry").map(id_of).unwrap();
    for other in 1..30 {
        let other = model(&mut nodes, &format!("Face {other}"));
        section(&mut nodes, "Connections").push(Node::new("C", vec![Prop::String("OO".into()), Prop::I64(geometry), Prop::I64(other)]));
    }
    let bytes = node::write_binary(&nodes);
    let whole = kition_scene_fbx::read(&bytes).unwrap();
    assert_eq!((whole.animation.len(), whole.left_out.said()), (30, None), "a few keys come in for each");
    const KEYS: i32 = 100_000;
    let curve = section(&mut nodes, "Objects").iter_mut().find(|node| node.name == "AnimationCurve").unwrap();
    for child in &mut curve.children {
        match child.name.as_str() {
            "KeyTime" => child.props = vec![Prop::I64Array((0..KEYS).map(|key| i64::from(key) * 1_000_000_000).collect())],
            "KeyValueFloat" => child.props = vec![Prop::F32Array((0..KEYS).map(|key| (key % 100) as f32).collect())],
            "KeyAttrRefCount" => child.props = vec![Prop::I32Array(vec![KEYS])],
            _ => {}
        }
    }
    let cut = kition_scene_fbx::read(&node::write_binary(&nodes)).unwrap();
    assert_eq!(cut.animation.iter().map(|channel| channel.keys.len()).sum::<usize>(), 2_000_000);
    let said = cut.left_out.said().unwrap();
    assert!(
        said.starts_with("Animation left out, since the file has more keys than Scene reads: Face ") && said.ends_with(", and 5 more."),
        "{said}"
    );
}

/// Two characters name their bones alike: each plays its own.
#[test]
fn bones_of_one_name_play_on_their_own_rigs() {
    let mut scene = Scene::empty();
    let turns = [("Left", 40.0), ("Right", -70.0)];
    for (slot, (name, turn)) in turns.into_iter().enumerate() {
        let (rig, _) = rig(&mut scene, name, Vec3::new(4.0 * slot as f32, 0.0, 0.0));
        for (frame, value) in [(1.0, 0.0), (11.0, turn)] {
            let ObjectData::Armature(armature) = &mut scene.object_mut(rig).unwrap().data else { panic!("a rig") };
            armature.bone_mut("Bone").unwrap().pose.rotation = Vec3::new(value, 0.0, 0.0);
            scene.insert_key_at(rig, Property::BoneRotation, "Bone", frame).unwrap();
        }
    }
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap()).at_frame(11.0);
    for (name, turn) in turns {
        let ObjectData::Armature(armature) = &back.object_named(name).unwrap().data else { panic!("a rig") };
        let turned = armature.bones[0].pose.rotation.x;
        assert!((turned - turn).abs() < 0.1, "{name}: {turned}, not {turn}");
    }
}

#[test]
fn fbx_child_translation_moves_a_bone_that_rests_on_its_parent() {
    let mut scene = Scene::empty();
    let bones = vec![
        Bone::new("Root", Vec3::ZERO, Vec3::Y),
        Bone { parent: Some("Root".into()), ..Bone::new("Slide", Vec3::Y, Vec3::Y * 2.0) },
        Bone { parent: Some("Root".into()), connected: true, ..Bone::new("Hinge", Vec3::Y, Vec3::Y + Vec3::X) },
    ];
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones }));
    for (frame, x) in [(1.0, 0.0), (11.0, 2.0)] {
        let ObjectData::Armature(armature) = &mut scene.object_mut(rig).unwrap().data else { panic!("a rig") };
        armature.bone_mut("Slide").unwrap().pose.location.x = x;
        armature.bone_mut("Hinge").unwrap().pose.rotation.z = x * 10.0;
        scene.insert_key_at(rig, Property::BoneLocation, "Slide", frame).unwrap();
        scene.insert_key_at(rig, Property::BoneRotation, "Hinge", frame).unwrap();
    }
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
    for frame in FRAMES {
        let poses = |scene: &Scene| {
            let at = scene.at_frame(frame);
            let ObjectData::Armature(armature) = &at.object_named("Rig").unwrap().data else { panic!("a rig") };
            armature.pose_matrices()
        };
        let (before, after) = (poses(&scene), poses(&back));
        assert!(after["Slide"].abs_diff_eq(before["Slide"], 1e-4), "FBX pinned the sliding bone at frame {frame}");
        assert!(after["Hinge"].abs_diff_eq(before["Hinge"], 1e-4), "hinge at frame {frame}");
    }
    let ObjectData::Armature(armature) = &back.object_named("Rig").unwrap().data else { panic!("a rig") };
    assert_eq!(armature.bone("Slide").unwrap().parent.as_deref(), Some("Root"));
    assert!(!armature.bone("Slide").unwrap().connected);
    assert!(armature.bone("Hinge").unwrap().connected);
}

/// The one armature of `scene` at `frame`.
fn posed(scene: &Scene, frame: f32) -> Armature {
    let scene = scene.at_frame(frame);
    let ObjectData::Armature(armature) = &scene.object_named("Rig").unwrap().data else { panic!("a rig") };
    armature.clone()
}

/// A rig of a root and an arm on its tail, `length` up, with the arm keyed at the first and last frame.
fn arm(length: f32, joined: bool, property: Property, last: impl Fn(&mut Armature)) -> Scene {
    let mut scene = Scene::empty();
    let tail = Vec3::Y * length;
    let bones =
        vec![Bone::new("Root", Vec3::ZERO, tail), Bone { parent: Some("Root".into()), connected: joined, ..Bone::new("Arm", tail, tail + Vec3::Y) }];
    let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones }));
    for frame in [1.0, 11.0] {
        let ObjectData::Armature(armature) = &mut scene.object_mut(rig).unwrap().data else { panic!("a rig") };
        if frame > 1.0 {
            last(armature);
        }
        scene.insert_key_at(rig, property, "Arm", frame).unwrap();
        scene.insert_key_at(rig, Property::BoneLocation, "Root", frame).unwrap();
    }
    scene
}

/// A place far out is stored with fewer digits, so an arm that only turns seems to slip a little on a
/// parent that goes there. It stays joined, and takes no keys for the slip.
#[test]
fn fbx_bone_distance_noise_keeps_the_joint() {
    for length in [0.7, 1.1, 1.3] {
        let scene = arm(length, true, Property::BoneRotation, |rig| {
            rig.bone_mut("Root").unwrap().pose.location = Vec3::new(20.0, 100.0, -7.0);
            rig.bone_mut("Arm").unwrap().pose.rotation.z = 40.0;
        });
        let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
        for frame in FRAMES {
            let (before, after) = (posed(&scene, frame), posed(&back, frame));
            assert!(after.bone("Arm").unwrap().connected, "an arm at {length} came off");
            assert!(after.pose_matrices()["Arm"].abs_diff_eq(before.pose_matrices()["Arm"], 1e-3), "{length} at frame {frame}");
        }
        let slips = |channel: &&kition_scene_model::Channel| channel.path == "Arm" && channel.property == Property::BoneLocation;
        assert_eq!(back.animation.channels.iter().filter(slips).count(), 0);
    }
}

/// The file's root is twice as large at rest, and with it every way its child goes.
#[test]
fn fbx_bone_distance_grows_with_the_parent() {
    let scene = arm(1.0, false, Property::BoneLocation, |rig| rig.bone_mut("Arm").unwrap().pose.location.x = 1.0);
    let (mut nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    let root = model(&mut nodes, "Root");
    let model = section(&mut nodes, "Objects").iter_mut().find(|node| node.name == "Model" && id_of(node) == root).unwrap();
    let mut resized = 0;
    for property in model.children.iter_mut().filter(|node| node.name == "Properties70").flat_map(|node| &mut node.children) {
        if property.prop(0).and_then(Prop::as_str) == Some("Lcl Scaling") {
            for value in &mut property.props[4..] {
                *value = Prop::F64(2.0);
            }
            resized += 1;
        }
    }
    assert_eq!(resized, 1);
    // The root keeps that size: nothing keys it.
    section(&mut nodes, "Connections").retain(|link| link.prop(2).and_then(Prop::as_i64) != Some(root) || link.prop(3).is_none());
    let back = read(&node::write_binary(&nodes));
    for (frame, x) in [(1.0, 0.0), (6.0, 1.0), (11.0, 2.0)] {
        let head = posed(&back, frame).pose_matrices()["Arm"].w_axis.truncate();
        assert!(head.abs_diff_eq(Vec3::new(x, 2.0, 0.0), 1e-4), "frame {frame}: {head}");
    }
}

/// Keys that hold their value until the next one: each starts at its own frame, the last one too.
#[test]
fn fbx_bone_distance_holds_from_its_own_key() {
    let scene = arm(1.0, false, Property::BoneLocation, |rig| rig.bone_mut("Arm").unwrap().pose.location.x = 2.0);
    let (mut nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    thin(&mut nodes, "Arm", &[0, 2, 10]);
    for child in section(&mut nodes, "Objects").iter_mut().filter(|node| node.name == "AnimationCurve").flat_map(|node| &mut node.children) {
        if child.name == "KeyAttrFlags" {
            child.props[0] = Prop::I32Array(vec![0x2]);
        }
    }
    let back = read(&node::write_binary(&nodes));
    // At frame 3 the smooth motion that was written had come 0.208 far.
    for (frame, x) in [(1.0, 0.0), (2.0, 0.0), (3.0, 0.208), (10.0, 0.208), (11.0, 2.0), (12.0, 2.0)] {
        let head = posed(&back, frame).pose_matrices()["Arm"].w_axis.truncate();
        assert!(head.abs_diff_eq(Vec3::new(x, 1.0, 0.0), 1e-4), "frame {frame}: {head}");
    }
}

/// A time in the file is a whole number with an end: two frames past it became one.
#[test]
fn fbx_time_past_the_end_is_refused() {
    let mut scene = Scene::empty();
    scene.animation.timeline.fps = 0.001;
    let face = scene.add_object("Face", face(&[]));
    for (frame, x) in [(200_001.0, 0.0), (200_002.0, 1.0)] {
        scene.object_mut(face).unwrap().location.x = x;
        scene.insert_key(face, Property::Location, frame).unwrap();
    }
    let error = kition_scene_fbx::write(&scene, None).unwrap_err().to_string();
    assert!(error.contains("frame 200001") && error.contains("0.001 frames a second"), "{error}");
    scene.animation.timeline.fps = 1.0;
    let bytes = kition_scene_fbx::write(&scene, None).unwrap();
    // Read at the same rate: 24 frames a second has no frame that far out.
    let mut back = Scene::empty();
    back.animation.timeline.fps = 1.0;
    kition_scene_exchange::place(&mut back, kition_scene_fbx::read(&bytes).unwrap()).unwrap();
    let keys = |scene: &Scene| scene.animation.channels.iter().map(|channel| channel.keys.len()).max();
    assert_eq!(keys(&back), Some(2), "a second a frame is in reach");
}

/// An animation too long to write is said, not left out of the file.
#[test]
fn an_animation_with_too_many_frames_is_refused() {
    let mut scene = Scene::empty();
    let face = scene.add_object("Face", face(&[]));
    for (frame, x) in [(1.0, 0.0), (100_002.0, 1.0)] {
        scene.object_mut(face).unwrap().location.x = x;
        scene.insert_key(face, Property::Location, frame).unwrap();
    }
    let error = kition_scene_fbx::write(&scene, None).unwrap_err().to_string();
    assert!(error.contains("100,000 frames") && error.contains("frame 1 to 100002"), "{error}");
    // Frames 1 to 100,001 are one too many.
    scene.animation.channels.iter_mut().filter_map(|channel| channel.keys.last_mut()).for_each(|key| key.frame = 100_001.0);
    let error = kition_scene_fbx::write(&scene, None).unwrap_err().to_string();
    assert!(error.contains("frame 1 to 100001"), "{error}");
}

/// The keys of an object that is not written do not count.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_the_chosen_object_alone() {
    let mut scene = Scene::empty();
    let (chosen, other) = (scene.add_object("Chosen", face(&[])), scene.add_object("Other", face(&[])));
    for (id, frame) in [(chosen, 1.0), (chosen, 10.0), (other, 1.0), (other, 200_000.0)] {
        scene.object_mut(id).unwrap().location.x = frame;
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    assert!(kition_scene_fbx::write(&scene, None).is_err());
    let back = read(&kition_scene_fbx::write(&scene, Some(&[chosen])).unwrap());
    let last = back.animation.channels.iter().filter_map(|channel| channel.keys.last()).map(|key| key.frame).fold(0.0, f32::max);
    assert!((last - 10.0).abs() < 1e-3, "{last}");
}

/// Nor do its layers, which are not baked then, and a scene moved by a driver alone has no range.
#[test]
fn an_animation_with_too_many_frames_in_layers_elsewhere_leaves_the_chosen_object_alone() {
    let mut scene = Scene::empty();
    let (chosen, other) = (scene.add_object("Chosen", face(&[])), scene.add_object("Other", face(&[])));
    for (id, frame) in [(chosen, 1.0), (chosen, 10.0), (other, 1.0), (other, 200_000.0)] {
        scene.object_mut(id).unwrap().location.x = frame;
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    for channel in &mut scene.animation.channels {
        channel.modifiers.push(FModifier::new(FModifierKind::new("cycles").unwrap()));
    }
    assert!(kition_scene_fbx::write(&scene, None).is_err());
    let back = read(&kition_scene_fbx::write(&scene, Some(&[chosen])).unwrap());
    assert!(!back.animation.channels.is_empty());
    for channel in &mut scene.animation.channels {
        channel.keys.clear();
        channel.modifiers.clear();
    }
    kition_scene_fbx::write(&scene, None).unwrap();
}

/// The file says when the scene plays and when its animation does, from the same zero.
#[test]
fn fbx_time_of_the_scene_and_of_its_animation_agree() {
    let mut scene = Scene::empty();
    let timeline = &mut scene.animation.timeline;
    (timeline.start, timeline.end, timeline.fps) = (-2, 2, 0.5);
    let face = scene.add_object("Face", face(&[]));
    for (frame, x) in [(-2.0, 0.0), (2.0, 1.0)] {
        scene.object_mut(face).unwrap().location.x = x;
        scene.insert_key(face, Property::Location, frame).unwrap();
    }
    let (nodes, _) = node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap();
    let time = |parent: &Node, name: &str| -> f64 {
        let properties = parent.children.iter().filter(|node| node.name == "Properties70").flat_map(|node| &node.children);
        let mut found =
            properties.filter(|node| node.prop(0).and_then(Prop::as_str) == Some(name)).map(|node| node.prop(4).and_then(Prop::as_i64).unwrap());
        found.next_back().unwrap() as f64 / 46_186_158_000.0
    };
    let settings = nodes.iter().find(|node| node.name == "GlobalSettings").unwrap();
    let objects = nodes.iter().find(|node| node.name == "Objects").unwrap();
    let stack = objects.children.iter().find(|node| node.name == "AnimationStack").unwrap();
    assert_eq!([time(settings, "TimeSpanStart"), time(settings, "TimeSpanStop")], [-6.0, 2.0]);
    assert_eq!([time(stack, "LocalStart"), time(stack, "LocalStop")], [-6.0, 2.0]);
}

#[test]
fn fbx_still_range_falls_back_only_when_needed() {
    for (start, end, seconds) in [(-200_002, 2, [0.0, 0.0]), (1, 200_002, [0.0, 0.0]), (-1, 3, [-2000.0, 2000.0])] {
        let mut scene = Scene::empty();
        let timeline = &mut scene.animation.timeline;
        (timeline.start, timeline.end, timeline.fps) = (start, end, 0.001);
        let id = scene.add_object("Face", face(&[]));
        let bytes = kition_scene_fbx::write(&scene, None).unwrap();
        let back = read(&bytes);
        assert_eq!(back.object_named("Face").unwrap().mesh().unwrap().faces.len(), 1);
        assert!(back.animation.channels.is_empty());
        let (nodes, _) = node::parse(&bytes).unwrap();
        let settings = nodes.iter().find(|node| node.name == "GlobalSettings").unwrap();
        let times = ["TimeSpanStart", "TimeSpanStop"].map(|name| {
            let mut props = settings.children.iter().filter(|node| node.name == "Properties70").flat_map(|node| &node.children);
            let value = props.find(|node| node.prop(0).and_then(Prop::as_str) == Some(name)).unwrap();
            value.prop(4).and_then(Prop::as_i64).unwrap() as f64 / 46_186_158_000.0
        });
        assert!((times[0] - seconds[0]).abs() < 0.001 && (times[1] - seconds[1]).abs() < 0.001);
        if end == 200_002 {
            scene.insert_key(id, Property::Location, 1.0).unwrap();
            assert!(kition_scene_fbx::write(&scene, None).is_err());
        }
    }
}

/// A goal that moves from X 0 to X 10 in ten frames, and two that only follow it by a constraint: an
/// object, and a bone. A third has its constraint turned off.
#[test]
fn what_only_follows_by_a_constraint_moves() {
    use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, TrackAxis};
    let mut scene = Scene::empty();
    let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
    for (frame, x) in [(1.0, 0.0), (11.0, 10.0)] {
        scene.object_mut(goal).unwrap().location = Vec3::new(x, 3.0, 0.0);
        scene.insert_key(goal, Property::Location, frame).unwrap();
    }
    scene.go_to_frame(1.0);
    let follow = || Constraint::new(ConstraintKind::DampedTrack { target: Some(Target { object: goal, bone: None }), track_axis: TrackAxis::Y });
    let mut bone = Bone::new("Bone", Vec3::ZERO, Vec3::Z);
    bone.constraints.push(follow());
    scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![bone] }));
    let (led, still) = (scene.add_object("Led", face(&[])), scene.add_object("Still", face(&[])));
    scene.object_mut(led).unwrap().constraints.push(follow());
    scene.object_mut(still).unwrap().constraints.push(Constraint { enabled: false, ..follow() });
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
    let ahead = |scene: &Scene, name: &str, frame: f32| {
        let at = scene.at_frame(frame);
        let object = at.object_named(name).unwrap();
        let world = at.world_matrix(object.id).unwrap();
        let bone = kition_scene_model::constraints::bone_matrices(&at, object.id, 0).get("Bone").copied().unwrap_or(Mat4::IDENTITY);
        (world * bone).transform_vector3(Vec3::Y).normalize()
    };
    for name in ["Led", "Rig", "Still"] {
        for frame in FRAMES {
            let (ours, theirs) = (ahead(&scene, name, frame), ahead(&back, name, frame));
            assert!(ours.abs_diff_eq(theirs, 2e-3), "{name} at {frame}: {ours} and {theirs}");
        }
        assert_eq!(ahead(&back, name, 1.0).distance(ahead(&back, name, 11.0)) > 0.1, name != "Still", "{name}");
    }
    let still = back.object_named("Still").unwrap().id;
    assert!(!back.animation.channels.iter().any(|channel| channel.target == still));
}

/// The same after a goal that has no keys and moves in a simulation, and for a bone that is aimed at a
/// goal standing still while its armature moves.
#[test]
fn what_only_follows_by_a_constraint_moves_after_a_simulated_body_and_in_a_moving_armature() {
    use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, TrackAxis};
    use kition_scene_model::glam::Quat;
    use kition_scene_model::physics::{Baked, BodyTrack, PhysicsCache};
    for simulated in [true, false] {
        let mut scene = Scene::empty();
        let goal = scene.add_object("Goal", ObjectData::Empty { size: 1.0 });
        scene.object_mut(goal).unwrap().location = Vec3::new(0.0, 3.0, 0.0);
        let follow = || Constraint::new(ConstraintKind::DampedTrack { target: Some(Target { object: goal, bone: None }), track_axis: TrackAxis::Y });
        let mut bone = Bone::new("Bone", Vec3::ZERO, Vec3::Z);
        bone.constraints.push(follow());
        let rig = scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![bone] }));
        let led = scene.add_object("Led", face(&[]));
        scene.object_mut(led).unwrap().constraints.push(follow());
        if simulated {
            let frames: Vec<_> = (0..11).map(|step| (Vec3::new(step as f32, 3.0, 0.0), Quat::IDENTITY)).collect();
            let baked = Baked {
                start: 1,
                frames: frames.len(),
                bodies: [(goal, BodyTrack { scale: Vec3::ONE, frames })].into_iter().collect(),
                ..Baked::default()
            };
            scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
        } else {
            for (frame, x) in [(1.0, 0.0), (11.0, 10.0)] {
                scene.object_mut(rig).unwrap().location.x = x;
                scene.insert_key(rig, Property::Location, frame).unwrap();
            }
        }
        scene.go_to_frame(1.0);
        let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
        let turn = |scene: &Scene, name: &str, frame: f32| {
            let at = scene.at_frame(frame);
            let object = at.object_named(name).unwrap();
            let bone = kition_scene_model::constraints::bone_matrices(&at, object.id, 0).get("Bone").copied().unwrap_or(Mat4::IDENTITY);
            (at.world_matrix(object.id).unwrap() * bone).transform_vector3(Vec3::Y).normalize()
        };
        for (name, moves) in [("Led", simulated), ("Rig", true)] {
            for frame in FRAMES {
                let (ours, theirs) = (turn(&scene, name, frame), turn(&back, name, frame));
                assert!(ours.abs_diff_eq(theirs, 2e-3), "{name} at {frame}, simulated {simulated}: {ours} and {theirs}");
            }
            assert_eq!(turn(&back, name, 1.0).distance(turn(&back, name, 11.0)) > 0.1, moves, "{name}, simulated {simulated}");
        }
    }
}
