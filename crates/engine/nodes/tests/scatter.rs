//! Many of one thing in many places: which instance goes to which point, and what a picture gets
//! instead of one mesh with all of them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use common::{Tree, modifier};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::modifiers::nodes_error;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::placements::{extent, realize};
use kition_scene_model::primitives::Fill;
use kition_scene_model::{Id, Mesh, ObjectData, Primitive, Scene};
use serde_json::json;

fn row(count: usize) -> Mesh {
    Mesh { positions: (0..count).map(|x| Vec3::new(x as f32, 0.0, 0.0)).collect(), ..Mesh::default() }
}

fn cube(size: f32) -> Mesh {
    Primitive::Cube { size }.build().unwrap()
}

/// Instances on the points of the object, chosen from two cubes by the points' numbers.
fn two_kinds() -> Tree {
    let mut tree = Tree::new();
    let choice = tree.add("joinGeometry", json!({}));
    for size in [0.1, 0.2] {
        let shape = tree.add("meshCube", json!({ "Size": [size, size, size] }));
        let one = tree.add("geometryToInstance", json!({}));
        tree.link(shape, "Mesh", one, "Geometry");
        tree.link(one, "Instances", choice, "Geometry");
    }
    let instances = tree.add("instanceOnPoints", json!({ "Pick Instance": true }));
    tree.link(common::INPUT, "Geometry", instances, "Points");
    tree.link(choice, "Geometry", instances, "Instance");
    tree.output(instances, "Instances");
    tree
}

#[test]
fn a_point_gets_the_instance_of_its_number() {
    let mesh = two_kinds().run(row(5)).unwrap();
    assert_eq!(mesh.positions.len(), 5 * 8);
    // They go round: small, large, small, large, small.
    for (x, half) in [0.05f32, 0.1, 0.05, 0.1, 0.05].into_iter().enumerate() {
        let own = mesh.positions.iter().filter(|point| (point.x - x as f32).abs() < 0.5);
        let reach: Vec<f32> = own.map(|point| point.y.abs()).collect();
        assert_eq!(reach.len(), 8);
        assert!(reach.iter().all(|y| (y - half).abs() < 1e-6), "{x}: {reach:?}");
    }
}

/// An object with `count` points that has the thing called Thing on each of them, as red as a half.
fn planted(count: usize, thing: Mesh) -> (Scene, Id, Id) {
    let mut tree = Tree::new();
    let info = tree.add("objectInfo", json!({ "As Instance": true }));
    let instances = tree.add("instanceOnPoints", json!({ "Scale": [2.0, 2.0, 2.0] }));
    let kept = tree.add("storeNamedAttribute", json!({ "Name": "warmth", "Value": 0.5, "domain": "instance" }));
    tree.link(common::INPUT, "Geometry", instances, "Points");
    tree.link(info, "Geometry", instances, "Instance");
    tree.link(instances, "Instances", kept, "Geometry");
    tree.output(kept, "Geometry");
    let (mut scene, bed) = tree.scene(row(count));
    let thing = scene.add_object("Thing", ObjectData::mesh(thing));
    let red = scene.add_material("Red");
    scene.object_mut(thing).unwrap().material = Some(red);
    for node in scene.node_groups.iter_mut().flat_map(|group| &mut group.nodes).filter(|node| node.kind == "objectInfo") {
        node.values.insert("Object".into(), json!(thing));
    }
    let object = scene.object_mut(bed).unwrap();
    object.modifiers.push(modifier());
    object.location.z = 3.0;
    (scene, bed, red)
}

#[test]
fn a_picture_keeps_a_mesh_once_and_its_places() {
    kition_scene_nodes::install();
    let (scene, bed, red) = planted(4, cube(0.1));
    let made = realize(&scene, None, None).unwrap();
    // The object stays for whoever reads it, unseen, and what stands for it wears the thing's material.
    assert!(made.scene.object(bed).unwrap().hidden);
    let parts: Vec<_> = made.scene.objects.iter().filter(|object| made.owners.get(&object.id) == Some(&bed)).collect();
    assert_eq!(parts.len(), 1);
    let (part, placed) = (parts[0], parts[0].placed.as_ref().unwrap());
    assert_eq!((part.material, part.mesh().unwrap().faces.len()), (Some(red), 6));
    assert_eq!(placed.places.len(), 4);
    assert_eq!(placed.value("warmth", 3).map(|value| value.x), Some(0.5));
    let world = made.scene.world_matrix(part.id).unwrap();
    for (x, place) in placed.places.iter().enumerate() {
        let (scale, _, at) = (world * *place).to_scale_rotation_translation();
        assert!((at - Vec3::new(x as f32, 0.0, 3.0)).length() < 1e-6 && (scale - Vec3::splat(2.0)).length() < 1e-5, "{at} {scale}");
    }
    // The document has nothing of it.
    assert!(scene.objects.iter().all(|object| object.placed.is_none()));
    assert!(!serde_json::to_string(&made.scene).unwrap().contains("placed"));
}

#[test]
fn a_viewport_gets_a_mesh_with_as_many_as_it_can_draw() {
    kition_scene_nodes::install();
    let (scene, bed, _) = planted(100, cube(0.1));
    let faces = |most: usize| {
        let made = realize(&scene, Some(most), None).unwrap();
        let part = made.scene.objects.iter().find(|object| made.owners.get(&object.id) == Some(&bed)).unwrap().clone();
        assert!(part.placed.is_none());
        (part.mesh().unwrap().faces.len(), part.mesh().unwrap().bounds(Mat4::IDENTITY).size().x)
    };
    assert_eq!(faces(10_000).0, 600);
    // Some are left out all along the row, not its end.
    let (some, across) = faces(120);
    assert!((60..=120).contains(&some) && across > 90.0, "{some} faces {across} across");
}

#[test]
fn a_viewport_counts_what_a_face_with_many_corners_takes() {
    kition_scene_nodes::install();
    let plate = Primitive::Circle { vertices: 3000, radius: 0.4, fill: Fill::Ngon }.build().unwrap();
    assert_eq!(plate.faces.len(), 1);
    let (scene, bed, _) = planted(100, plate);
    let made = realize(&scene, Some(10_000), None).unwrap();
    let part = made.scene.objects.iter().find(|object| made.owners.get(&object.id) == Some(&bed)).unwrap();
    // Each takes a thousand triangles: ten of the hundred, and not all of them for a hundred faces.
    assert_eq!(part.mesh().unwrap().faces.len(), 10);
}

/// A material whose colour is what the instances call `name`.
fn painted_by(scene: &mut Scene, name: &str) -> Id {
    let [group, paint, output, value] = [(); 4].map(|()| scene.take_id());
    let mut graph = NodeGroup::shader(group, "Painted", paint, output);
    let values = json!({ "Name": name, "attributeType": "instancer" }).as_object().unwrap().clone().into_iter().collect();
    graph.nodes.push(Node { id: value, kind: "attribute".into(), location: [0.0; 2], values });
    graph.links.push(Link { from: value, from_socket: "Color".into(), to: paint, to_socket: "Base Color".into() });
    scene.node_groups.push(graph);
    let material = scene.add_material("Painted");
    scene.material_mut(material).unwrap().shader = Some(group);
    material
}

#[test]
fn few_instances_keep_the_values_their_material_reads() {
    kition_scene_nodes::install();
    let (mut scene, bed, _) = planted(4, cube(0.1));
    let own = painted_by(&mut scene, "warmth");
    for name in ["Object", "Thing"] {
        let id = scene.object_named(name).unwrap().id;
        scene.object_mut(id).unwrap().material = Some(own);
    }
    let made = realize(&scene, None, None).unwrap();
    let part = made.scene.objects.iter().find(|object| made.owners.get(&object.id) == Some(&bed)).unwrap();
    assert_eq!(part.placed.as_ref().unwrap().value("warmth", 2).map(|value| value.x), Some(0.5));
}

#[test]
fn an_object_someone_works_on_stays_as_it_is() {
    kition_scene_nodes::install();
    let (scene, bed, _) = planted(4, cube(0.1));
    assert!(realize(&scene, Some(1000), None).is_some());
    assert!(realize(&scene, Some(1000), Some(bed)).is_none());
}

#[test]
fn few_faces_with_the_objects_own_material_stay_one_mesh() {
    kition_scene_nodes::install();
    let (mut scene, bed, red) = planted(4, cube(0.1));
    scene.object_mut(bed).unwrap().material = Some(red);
    assert!(realize(&scene, None, None).is_none());
    // Many are worth keeping apart whatever they wear.
    let (mut scene, bed, red) = planted(40_000, cube(0.1));
    scene.object_mut(bed).unwrap().material = Some(red);
    let made = realize(&scene, None, None).unwrap();
    assert_eq!(made.scene.objects.iter().find_map(|object| object.placed.as_ref()).unwrap().places.len(), 40_000);
}

#[test]
fn how_much_there_is_of_an_instancer_is_told_without_its_mesh() {
    kition_scene_nodes::install();
    // The things that stand somewhere, the ground they stand on, and wires and loose points beside them.
    let mut tree = Tree::new();
    let all = tree.add("joinGeometry", json!({}));
    let info = tree.add("objectInfo", json!({ "As Instance": true }));
    let cube = tree.add("meshCube", json!({ "Size": [0.2, 0.3, 0.4] }));
    let pair = tree.add("instanceOnPoints", json!({ "Scale": [0.5, 0.5, 2.0] }));
    tree.link(cube, "Mesh", pair, "Points");
    tree.link(info, "Geometry", pair, "Instance");
    // Instances of what is made of instances itself.
    let many = tree.add("instanceOnPoints", json!({ "Rotation": [0.3, 0.2, 1.0] }));
    tree.link(common::INPUT, "Geometry", many, "Points");
    tree.link(pair, "Instances", many, "Instance");
    let wire = tree.add("curveLine", json!({ "End": [0.0, 0.0, 9.0] }));
    tree.link(wire, "Curve", all, "Geometry");
    tree.link(common::INPUT, "Geometry", all, "Geometry");
    tree.link(many, "Instances", all, "Geometry");
    tree.output(all, "Geometry");
    let (mut scene, bed) = tree.scene(row(5));
    let thing = scene.add_object("Thing", ObjectData::mesh(self::cube(0.1)));
    for node in scene.node_groups.iter_mut().flat_map(|group| &mut group.nodes).filter(|node| node.kind == "objectInfo") {
        node.values.insert("Object".into(), json!(thing));
    }
    assert!(extent(&scene, scene.object(bed).unwrap()).is_none());
    scene.object_mut(bed).unwrap().modifiers.push(modifier());
    let object = scene.object(bed).unwrap();
    let (told, mesh) = (extent(&scene, object).unwrap(), object.evaluated_mesh(&scene).unwrap());
    assert_eq!((told.vertices, told.faces), (mesh.positions.len(), mesh.faces.len()));
    assert_eq!(told.faces, 5 * 8 * 6);
    let bounds = mesh.bounds(Mat4::IDENTITY);
    assert!((told.bounds.min - bounds.min).length() < 1e-5 && (told.bounds.max - bounds.max).length() < 1e-5, "{told:?}, not {bounds:?}");
}

#[test]
fn what_is_wrong_with_an_instancer_is_told_without_its_mesh() {
    kition_scene_nodes::install();
    let of = |scale: f32| {
        let mut tree = Tree::new();
        let cube = tree.add("meshCube", json!({ "Size": [8.0, 8.0, 8.0] }));
        let instances = tree.add("instanceOnPoints", json!({ "Scale": [scale, scale, scale] }));
        tree.link(common::INPUT, "Geometry", instances, "Points");
        tree.link(cube, "Mesh", instances, "Instance");
        tree.output(instances, "Instances");
        let (mut scene, bed) = tree.scene(row(5));
        scene.object_mut(bed).unwrap().modifiers.push(modifier());
        (nodes_error(scene.object(bed).unwrap(), &scene), extent(&scene, scene.object(bed).unwrap()).is_some(), tree.run(row(5)).err())
    };
    let (told, measured, made) = of(1.0);
    assert_eq!((told, measured, made), (None, true, None));
    // Every place is a number, and no corner of what stands there is.
    let (told, measured, made) = of(3e38);
    assert!(!measured);
    let made = made.unwrap();
    assert!(told.as_ref().is_some_and(|told| told.ends_with(&made)), "{told:?}, not {made}");
}

/// Two of what `socket` of `from` gives, on the object's points, and two of those, and so on.
fn doubled(tree: &mut Tree, mut from: Id, mut socket: &'static str, times: usize) -> Id {
    for _ in 0..times {
        let twice = tree.add("instanceOnPoints", json!({}));
        tree.link(common::INPUT, "Geometry", twice, "Points");
        tree.link(from, socket, twice, "Instance");
        (from, socket) = (twice, "Instances");
    }
    from
}

/// Links what a node gives somewhere, and says which node ends the group and by which socket.
type End = fn(&mut Tree, Id) -> (Id, &'static str);

#[test]
fn instances_of_instances_that_are_too_many_are_refused_at_once() {
    kition_scene_nodes::install();
    let ends: [End; 5] = [
        |_, all| (all, "Instances"),
        |tree, all| {
            let real = tree.add("realizeInstances", json!({}));
            tree.link(all, "Instances", real, "Geometry");
            (real, "Geometry")
        },
        |tree, all| {
            let cut = tree.add("meshBoolean", json!({ "operation": "difference" }));
            tree.link(common::INPUT, "Geometry", cut, "Mesh 1");
            tree.link(all, "Instances", cut, "Mesh 2");
            (cut, "Mesh")
        },
        |tree, all| {
            let near = tree.add("geometryProximity", json!({}));
            tree.link(all, "Instances", near, "Target");
            let moved = tree.add("setPosition", json!({}));
            tree.link(common::INPUT, "Geometry", moved, "Geometry");
            tree.link(near, "Position", moved, "Position");
            (moved, "Geometry")
        },
        |tree, all| {
            let met = tree.add("raycast", json!({}));
            tree.link(all, "Instances", met, "Target Geometry");
            let moved = tree.add("setPosition", json!({}));
            tree.link(common::INPUT, "Geometry", moved, "Geometry");
            tree.link(met, "Hit Position", moved, "Position");
            (moved, "Geometry")
        },
    ];
    for (number, end) in ends.into_iter().enumerate() {
        let mut tree = Tree::new();
        let cube = tree.add("meshCube", json!({ "Size": [0.1, 0.1, 0.1] }));
        let all = doubled(&mut tree, cube, "Mesh", 50);
        let (last, socket) = end(&mut tree, all);
        tree.output(last, socket);
        let error = tree.run(row(2)).unwrap_err();
        assert!(error.contains("would have more than"), "{number}: {error}");
        let (mut scene, bed) = tree.scene(row(2));
        scene.object_mut(bed).unwrap().modifiers.push(modifier());
        assert!(nodes_error(scene.object(bed).unwrap(), &scene).unwrap().ends_with(&error), "{number}");
        assert!(extent(&scene, scene.object(bed).unwrap()).is_none() && realize(&scene, None, None).is_none(), "{number}");
    }
    // Two of two of two.
    let mut tree = Tree::new();
    let cube = tree.add("meshCube", json!({ "Size": [0.1, 0.1, 0.1] }));
    let all = doubled(&mut tree, cube, "Mesh", 3);
    tree.output(all, "Instances");
    assert_eq!(tree.run(row(2)).unwrap().faces.len(), 8 * 6);
}
