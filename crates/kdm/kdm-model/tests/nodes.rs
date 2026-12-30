//! Node groups through a KDM state: written whole, edited node by node and read back; an agent's
//! draft merged while the person edited, and the repair after it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::kdm::{ActorId, DocId, KdmError, KdmState, Origin};
use kition_kit::session::{BlobSink, KitModel, MemoryBlobs};
use kition_scene_kdm::mesh_blob::MeshCache;
use kition_scene_kdm::read::read_scene;
use kition_scene_kdm::write::{Written, stored_form, write_changes, write_scene};
use kition_scene_kdm::{SceneModel, ids, root_id, schema};
use kition_scene_model::node_tree::Tree;
use kition_scene_model::{GroupSocket, Id, Link, Modifier, ModifierKind, Node, NodeGroup, Scene, SocketType};
use serde_json::json;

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

/// The person's `live` KDM state and an agent's draft of it (a fork at its version, data model
/// 6.6): the draft takes `drafted`, the person meanwhile `meanwhile`, and the person merges the
/// draft as `KitSession::merge_changes` does: one change of the person's, the repair in it.
fn merge_draft(live: &mut KdmState, blobs: &mut MemoryBlobs, drafted: impl FnOnce(&mut Scene), meanwhile: impl FnOnce(&mut Scene)) {
    let base = live.version();
    let mut draft = live.fork(ActorId::random()).unwrap();
    let mut draft_blobs = blobs.clone();
    edit(&mut draft, &mut draft_blobs, drafted);
    edit(live, blobs, meanwhile);
    for (hash, bytes) in draft_blobs.0 {
        blobs.0.entry(hash).or_insert(bytes);
    }
    live.merge_changes_repaired(&draft.export_changes(&base).unwrap(), &Origin::agent("agent:test"), |tx, _| {
        kition_scene_kdm::repair::repair(tx).map(drop)
    })
    .unwrap();
}

fn link(from: Id, from_socket: &str, to: Id, to_socket: &str) -> Link {
    Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() }
}

/// The starter scene with a group (input, transform, output) on the cube.
fn with_group() -> (Scene, Id, [Id; 3]) {
    let mut scene = Scene::starter();
    let (group, input, output, transform) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    let mut tree = NodeGroup::new(group, "Geometry Nodes", input, output);
    tree.links.clear();
    tree.nodes.push(Node { id: transform, kind: "transform".into(), location: [0.0, 0.0], values: Default::default() });
    tree.links.push(link(input, "Geometry", transform, "Geometry"));
    tree.links.push(link(transform, "Geometry", output, "Geometry"));
    scene.node_groups.push(tree);
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(cube).unwrap().modifiers.push(Modifier {
        key: None,
        name: "GeometryNodes".into(),
        enabled: true,
        kind: ModifierKind::GeometryNodes { group: Some(group), inputs: Default::default() },
    });
    scene.validate().unwrap();
    (scene, group, [input, output, transform])
}

#[test]
fn groups_round_trip_and_ids_stay_unique() {
    let (scene, group, _) = with_group();
    let (mut kdm_state, mut blobs) = create(&scene);
    let back = read(&kdm_state, &blobs);
    assert_eq!(back.node_groups, scene.node_groups);
    assert!(back.next_id > group);
    assert!(SceneModel::load(&kdm_state, &blobs).is_ok());
    let mut added = 0;
    edit(&mut kdm_state, &mut blobs, |scene| {
        added = scene.take_id();
        scene.node_groups[0].nodes.push(Node { id: added, kind: "meshCube".into(), location: [10.0, 20.0], values: Default::default() });
    });
    let back = read(&kdm_state, &blobs);
    assert!(added >= ids::FIRST_RANGE);
    assert_eq!(back.node_groups[0].node(added).unwrap().location, [10.0, 20.0]);
    back.validate().unwrap();
}

/// The starter scene with the cube's group (`with_group`) and a second group, "Inner", with a
/// Height input and a Lift output; returns the inner group's id.
fn with_inner() -> (Scene, Id, Id) {
    let (mut scene, group, _) = with_group();
    let (inner, input, output) = (scene.take_id(), scene.take_id(), scene.take_id());
    let mut tree = NodeGroup::new(inner, "Inner", input, output);
    tree.inputs.push(GroupSocket { name: "Height".into(), kind: SocketType::Float, default: json!(0.5) });
    tree.outputs.push(GroupSocket { name: "Lift".into(), kind: SocketType::Float, default: serde_json::Value::Null });
    tree.links.push(link(input, "Height", output, "Lift"));
    scene.node_groups.push(tree);
    (scene, group, inner)
}

fn group_node(id: Id, used: Id) -> Node {
    Node { id, kind: "group".into(), location: [0.0, 0.0], values: [("group".to_owned(), json!(used))].into() }
}

#[test]
fn group_outputs_group_nodes_and_zones_round_trip() {
    let (mut scene, group, inner) = with_inner();
    let (node, zone_in, zone_out) = (scene.take_id(), scene.take_id(), scene.take_id());
    let tree = scene.node_group_mut(group).unwrap();
    tree.nodes.push(group_node(node, inner));
    tree.nodes.push(Node {
        id: zone_out,
        kind: "repeatOutput".into(),
        location: [0.0, 0.0],
        values: [("items".to_owned(), json!([{ "name": "Geometry", "kind": "geometry" }, { "name": "Count", "kind": "int" }]))].into(),
    });
    tree.nodes.push(Node {
        id: zone_in,
        kind: "repeatInput".into(),
        location: [0.0, 0.0],
        values: [("output".to_owned(), json!(zone_out)), ("Iterations".to_owned(), json!(3))].into(),
    });
    let first = tree.nodes.iter().find(|node| node.kind == "transform").unwrap().id;
    tree.links.push(link(node, "Lift", first, "Translation"));
    tree.links.push(link(zone_in, "Count", zone_out, "Count"));
    scene.validate().unwrap();
    let (kdm_state, blobs) = create(&scene);
    assert!(kition_scene_kdm::SCHEMA.contains("\"outputs\""));
    let back = read(&kdm_state, &blobs);
    assert_eq!(back.node_groups, scene.node_groups);
    back.validate().unwrap();
}

/// Links a merge puts together that do not fit go. The agent links the transform into a second
/// transform while the person links the second into the first (each inserts its own link record
/// into the group's links, rule D6): together a cycle, and two links into the transform's
/// geometry; one of them goes. Then a link the draft puts into the output's single input
/// replaces the one there.
#[test]
fn links_a_merge_closes_into_a_cycle_resolve() {
    let (scene, group, [input, output, transform]) = with_group();
    let second = 9_000;
    let mut start = scene.clone();
    start.node_groups[0].nodes.push(Node { id: second, kind: "transform".into(), location: [0.0, 0.0], values: Default::default() });
    let (mut a, mut blobs_a) = create(&start);
    merge_draft(
        &mut a,
        &mut blobs_a,
        |scene| scene.node_groups[0].links.push(link(transform, "Geometry", second, "Geometry")),
        |scene| {
            let tree = &mut scene.node_groups[0];
            tree.links.retain(|link| link.to != transform);
            tree.links.push(link(second, "Geometry", transform, "Geometry"));
        },
    );
    let merged = read(&a, &blobs_a);
    let tree = merged.node(group);
    assert!(!tree.links.iter().any(|link| kition_scene_kdm::nodes::reaches(&tree.links, link.to, link.from)), "no cycle");
    assert_eq!(tree.links.iter().filter(|link| link.to == transform || link.to == second).count(), 1, "one of the two links went");
    assert_eq!(kition_scene_kdm::nodes::fitting_links(tree, &merged.node_groups), tree.links);
    merged.validate().unwrap();
    // A link into the output's one input, drafted: one stays.
    let (mut b, mut blobs_b) = create(&scene);
    merge_draft(
        &mut b,
        &mut blobs_b,
        |scene| {
            let tree = &mut scene.node_groups[0];
            tree.links.retain(|link| link.to != output);
            tree.links.push(link(input, "Geometry", output, "Geometry"));
        },
        |_| {},
    );
    let scene = read(&b, &blobs_b);
    assert_eq!(scene.node(group).links.iter().filter(|link| link.to == output).count(), 1);
    scene.validate().unwrap();
}

/// An Object Info node the agent's draft adds, reading the light, lets go of it when the person
/// deleted the light meanwhile: the draft writes only its own node (rule D8 lets it merge), and
/// the repair clears the setting. (The other half of the old concurrent test, deleting the group
/// the draft adds the node to, cannot arise any more: the merge refuses a draft that places an
/// object in one the document deleted, rule D8.)
#[test]
fn an_object_info_node_lets_go_of_an_object_deleted_meanwhile() {
    let (scene, group, _) = with_group();
    let (mut a, mut blobs_a) = create(&scene);
    let mut info = 0;
    merge_draft(
        &mut a,
        &mut blobs_a,
        |scene| {
            info = scene.take_id();
            let light = scene.object_named("Light").unwrap().id;
            scene.node_groups[0].nodes.push(Node {
                id: info,
                kind: "objectInfo".into(),
                location: [0.0, 0.0],
                values: [("Object".to_owned(), json!(light))].into(),
            });
        },
        |scene| {
            let light = scene.object_named("Light").unwrap().id;
            scene.remove_objects(&[light]).unwrap();
        },
    );
    let scene = read(&a, &blobs_a);
    assert!(scene.object_named("Light").is_none());
    assert!(scene.node(group).node(info).unwrap().values.is_empty());
    scene.validate().unwrap();
}

/// Groups the draft and the person put into each other at once (each adds a Group node to a
/// different group, so the merge applies) would each use itself: the repair breaks the loop.
#[test]
fn groups_put_into_each_other_by_a_merge_resolve() {
    let (scene, group, inner) = with_inner();
    let (mut a, mut blobs_a) = create(&scene);
    let (mut in_outer, mut in_inner) = (0, 0);
    merge_draft(
        &mut a,
        &mut blobs_a,
        |scene| {
            in_outer = scene.take_id();
            scene.node_group_mut(group).unwrap().nodes.push(group_node(in_outer, inner));
        },
        |scene| {
            in_inner = scene.take_id();
            let tree = scene.node_group_mut(inner).unwrap();
            tree.nodes.push(group_node(in_inner, group));
            let output = tree.nodes.iter().find(|node| node.kind == "groupOutput").unwrap().id;
            tree.links.retain(|link| link.to != output || link.to_socket != "Geometry");
            tree.links.push(link(in_inner, "Geometry", output, "Geometry"));
        },
    );
    let scene = read(&a, &blobs_a);
    scene.validate().unwrap();
    // The cube's group comes first in key order: its use stays, Inner's lets go (and its link
    // from the Group node's geometry goes with the socket).
    assert_eq!(scene.node(group).node(in_outer).unwrap().values.get("group"), Some(&json!(inner)));
    assert!(!scene.node(inner).node(in_inner).unwrap().values.contains_key("group"));
    assert!(!scene.node(inner).links.iter().any(|link| link.from == in_inner));
}

/// A node listed twice in its group (a state only a file written by another program can hold:
/// a merge takes one item both sides inserted at one place as one insertion and refuses it at two
/// places, rule D6) keeps its first place when the repair runs.
#[test]
fn repair_keeps_the_first_place_of_a_node_listed_twice() {
    let (scene, group, _) = with_group();
    let (mut kdm_state, blobs) = create(&scene);
    let root = root_id();
    let record = kdm_state.list(&root, "nodeGroups").unwrap()[0].clone();
    let listed = kdm_state.list(&record, "nodes").unwrap();
    let first = listed[0].clone();
    kdm_state.transact(&Origin::system("import"), |tx| tx.list_insert(&record, "nodes", listed.len(), &first)).unwrap();
    assert_eq!(kdm_state.list(&record, "nodes").unwrap().len(), listed.len() + 1, "the control: the state holds the node twice");
    kdm_state.transact(&Origin::system("repair"), |tx| Ok(kition_scene_kdm::repair::repair(tx).unwrap())).unwrap();
    assert_eq!(kdm_state.list(&record, "nodes").unwrap(), listed);
    assert_eq!(read(&kdm_state, &blobs).node(group), scene.node(group));
}

trait GroupOf {
    fn node(&self, group: Id) -> &NodeGroup;
}

impl GroupOf for Scene {
    fn node(&self, group: Id) -> &NodeGroup {
        self.node_group(group).unwrap()
    }
}

// The socket names deliberately tell us nothing about which values are references.
fn add_reference_inputs(scene: &mut Scene, outer: Id, inner: Id, target: Id, kind: SocketType, label: &str) {
    let source = GroupSocket { name: "Source".into(), kind, default: json!(target) };
    let number = GroupSocket { name: label.into(), kind: SocketType::Int, default: json!(0) };
    for group in [outer, inner] {
        scene.node_group_mut(group).unwrap().inputs.extend([source.clone(), number.clone()]);
    }
    let mut instance = group_node(scene.take_id(), inner);
    instance.values.insert("Source".into(), json!(target));
    instance.values.insert(label.into(), json!(target));
    scene.node_group_mut(outer).unwrap().nodes.push(instance);
    let cube = scene.object_named("Cube").unwrap().id;
    let ModifierKind::GeometryNodes { inputs, .. } = &mut scene.object_mut(cube).unwrap().modifiers[0].kind else { panic!() };
    inputs.insert("Source".into(), json!(target));
    inputs.insert(label.into(), json!(target));
}

fn check_reference_inputs(scene: &Scene, outer: Id, inner: Id, target: Id, label: &str) {
    for group in [outer, inner] {
        let source = scene.node(group).inputs.iter().find(|socket| socket.name == "Source").unwrap();
        assert!(source.default.is_null(), "stale {label} default in group {group}");
    }
    let instance = scene.node(outer).nodes.iter().find(|node| node.kind == "group").unwrap();
    assert_eq!(instance.values["group"], inner);
    assert!(!instance.values.contains_key("Source"));
    assert_eq!(instance.values[label], target);
    let ModifierKind::GeometryNodes { inputs, .. } = &scene.object_named("Cube").unwrap().modifiers[0].kind else { panic!() };
    assert!(!inputs.contains_key("Source"));
    assert_eq!(inputs[label], target);
    scene.validate().unwrap();
}

#[test]
fn named_node_references_follow_object_deletion() {
    let (mut scene, outer, inner) = with_inner();
    let light = scene.object_named("Light").unwrap().id;
    add_reference_inputs(&mut scene, outer, inner, light, SocketType::Object, "Object");
    scene.remove_objects(&[light]).unwrap();
    check_reference_inputs(&scene, outer, inner, light, "Object");
    let (stored, blobs) = create(&scene);
    check_reference_inputs(&read(&stored, &blobs), outer, inner, light, "Object");
}

#[test]
fn named_node_references_follow_material_deletion() {
    let (mut scene, outer, inner) = with_inner();
    let paint = scene.add_material("Paint");
    add_reference_inputs(&mut scene, outer, inner, paint, SocketType::Material, "Material");
    scene.remove_material(paint).unwrap();
    check_reference_inputs(&scene, outer, inner, paint, "Material");
    let (stored, blobs) = create(&scene);
    check_reference_inputs(&read(&stored, &blobs), outer, inner, paint, "Material");
}

#[test]
fn named_node_references_follow_draft_repair() {
    let (scene, outer, inner) = with_inner();
    let light = scene.object_named("Light").unwrap().id;
    let (mut live, mut blobs) = create(&scene);
    merge_draft(
        &mut live,
        &mut blobs,
        |s| add_reference_inputs(s, outer, inner, light, SocketType::Object, "Object"),
        |s| s.remove_objects(&[light]).unwrap(),
    );
    check_reference_inputs(&read(&live, &blobs), outer, inner, light, "Object");
}

/// The values of the first Group node in `group`, and the inputs of the cube's modifier.
fn set_values(scene: &Scene, group: Id) -> [std::collections::BTreeMap<String, serde_json::Value>; 2] {
    let instance = scene.node(group).nodes.iter().find(|node| node.kind == "group").unwrap();
    let ModifierKind::GeometryNodes { inputs, .. } = &scene.object_named("Cube").unwrap().modifiers[0].kind else { panic!() };
    [instance.values.clone(), inputs.clone()]
}

fn set_height(scene: &mut Scene, outer: Id) {
    let instance = scene.node_group_mut(outer).unwrap().nodes.iter_mut().find(|node| node.kind == "group").unwrap();
    instance.values.insert("Height".into(), json!(9.0));
    let cube = scene.object_named("Cube").unwrap().id;
    let ModifierKind::GeometryNodes { inputs, .. } = &mut scene.object_mut(cube).unwrap().modifiers[0].kind else { panic!() };
    inputs.insert("Height".into(), json!(9.0));
}

/// The cube's modifier runs Inner too, and Outer has a Group node of it.
fn with_instances() -> (Scene, Id, Id) {
    let (mut scene, outer, inner) = with_inner();
    let node = group_node(scene.take_id(), inner);
    scene.node_group_mut(outer).unwrap().nodes.push(node);
    let cube = scene.object_named("Cube").unwrap().id;
    let ModifierKind::GeometryNodes { group, .. } = &mut scene.object_mut(cube).unwrap().modifiers[0].kind else { panic!() };
    *group = Some(inner);
    (scene, outer, inner)
}

#[test]
fn stray_group_values_go_when_the_input_went_meanwhile() {
    let (scene, outer, inner) = with_instances();
    let (mut live, mut blobs) = create(&scene);
    merge_draft(
        &mut live,
        &mut blobs,
        |scene| set_height(scene, outer),
        |scene| {
            let tree = scene.node_group_mut(inner).unwrap();
            tree.inputs.clear();
            tree.links.clear();
        },
    );
    let merged = read(&live, &blobs);
    let [instance, modifier] = set_values(&merged, outer);
    assert_eq!(instance, [("group".to_owned(), json!(inner))].into(), "a new Height would start at 9");
    assert!(modifier.is_empty(), "{modifier:?}");
    merged.validate().unwrap();
}

#[test]
fn stray_group_values_go_when_the_group_went_meanwhile() {
    let (scene, outer, inner) = with_instances();
    let light = scene.object_named("Light").unwrap().id;
    let mut scene = scene;
    scene.node_group_mut(inner).unwrap().inputs.push(GroupSocket { name: "Source".into(), kind: SocketType::Object, default: json!(null) });
    let (mut live, mut blobs) = create(&scene);
    let cube = scene.object_named("Cube").unwrap().id;
    merge_draft(
        &mut live,
        &mut blobs,
        |scene| {
            let mut node = group_node(scene.take_id(), inner);
            node.values.extend([("Source".into(), json!(light)), ("Height".into(), json!(9.0))]);
            scene.node_group_mut(outer).unwrap().nodes.push(node);
        },
        |scene| {
            // As node.removeGroup leaves it.
            scene.node_groups.retain(|group| group.id != inner);
            for node in &mut scene.node_group_mut(outer).unwrap().nodes {
                if node.kind == "group" {
                    node.values.clear();
                }
            }
            let ModifierKind::GeometryNodes { group, inputs } = &mut scene.object_mut(cube).unwrap().modifiers[0].kind else { panic!() };
            (*group, *inputs) = (None, Default::default());
            scene.remove_objects(&[light]).unwrap();
        },
    );
    let merged = read(&live, &blobs);
    for node in merged.node(outer).nodes.iter().filter(|node| node.kind == "group") {
        assert!(node.values.is_empty(), "node {} kept {:?}", node.id, node.values);
    }
    merged.validate().unwrap();
}

/// A procedural texture whose record does not say its pattern was made before there were two of them:
/// it keeps the classic one, whatever else of it changes. New ones are of the standard pattern.
#[test]
fn textures_without_a_pattern_keep_the_classic_one() {
    let texture = |id: Id, kind: &str| Node { id, kind: kind.into(), location: [0.0, 0.0], values: [("Scale".to_owned(), json!(3))].into() };
    let mut scene = Scene::empty();
    let [group, noise, voronoi, wave, checker] = [(); 5].map(|()| scene.take_id());
    scene.node_groups.push(NodeGroup {
        id: group,
        name: "Look".into(),
        tree: Tree::Shader,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: vec![
            texture(noise, "noiseTexture"),
            texture(voronoi, "voronoiTexture"),
            texture(wave, "waveTexture"),
            texture(checker, "checkerTexture"),
        ],
        links: Vec::new(),
    });
    let (mut kdm_state, mut blobs) = create(&scene);
    assert_eq!(read(&kdm_state, &blobs).node_groups, scene.node_groups, "new textures are read back as they are");
    let records = kdm_state.objects_of_type("Node");
    let stored = |kdm_state: &KdmState| -> Vec<Option<serde_json::Value>> {
        records
            .iter()
            .map(|id| kdm_state.map_entries(id, "values").unwrap().into_iter().find(|(name, _)| name == "pattern").map(|(_, value)| value))
            .collect()
    };
    assert_eq!(stored(&kdm_state).iter().flatten().collect::<Vec<_>>(), [&json!("standard"); 3], "their records say so");

    // As a file from before has them.
    kdm_state
        .transact(&Origin::person("p"), |tx| {
            for id in &records {
                tx.map_delete(id, "values", "pattern")?;
            }
            Ok::<_, KdmError>(())
        })
        .unwrap();
    let patterns = |scene: &Scene| -> Vec<Option<serde_json::Value>> {
        [noise, voronoi, wave, checker].map(|id| scene.node_groups[0].node(id).unwrap().values.get("pattern").cloned()).into()
    };
    let classic = Some(json!("classic"));
    assert_eq!(patterns(&read(&kdm_state, &blobs)), [classic.clone(), classic.clone(), classic.clone(), None]);
    edit(&mut kdm_state, &mut blobs, |scene| {
        let group = scene.node_group_mut(group).unwrap();
        group.node_mut(noise).unwrap().values.insert("Scale".into(), json!(4));
        group.node_mut(wave).unwrap().values.remove("pattern");
    });
    let after = read(&kdm_state, &blobs);
    assert_eq!(patterns(&after), [classic.clone(), classic, None, None], "one is now of the standard pattern");
    assert_eq!(after.node_groups[0].node(noise).unwrap().values["Scale"], json!(4));
}
