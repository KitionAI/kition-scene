//! Node groups run end to end: geometry flows through nodes, fields evaluate per domain, and
//! the modifier's output is a valid mesh.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use std::collections::BTreeMap;

use common::{INPUT, Tree};
use kition_scene_model::glam::{Mat4, Vec3, Vec4};
use kition_scene_model::{GroupSocket, Mesh, Primitive, SocketType};
use serde_json::json;

fn cube() -> Mesh {
    Primitive::Cube { size: 2.0 }.build().unwrap()
}

fn bounds(mesh: &Mesh) -> (Vec3, Vec3) {
    let bounds = mesh.bounds(Mat4::IDENTITY);
    (bounds.min, bounds.max)
}

#[test]
fn a_new_group_passes_the_mesh_through() {
    let mut tree = Tree::new();
    tree.output(INPUT, "Geometry");
    let mesh = cube();
    assert_eq!(tree.run(mesh.clone()).unwrap(), mesh);
}

#[test]
fn an_unlinked_output_is_empty_and_a_cycle_is_an_error() {
    let tree = Tree::new();
    assert!(tree.run(cube()).unwrap().positions.is_empty());
    let mut tree = Tree::new();
    let a = tree.add("transform", json!({}));
    let b = tree.add("transform", json!({}));
    tree.link(a, "Geometry", b, "Geometry");
    tree.link(b, "Geometry", a, "Geometry");
    tree.output(b, "Geometry");
    assert!(tree.run(cube()).unwrap_err().contains("cycle"));
}

#[test]
fn scatter_instance_and_realize() {
    let mut tree = Tree::new();
    let grid = tree.add("meshGrid", json!({ "Size X": 4.0, "Size Y": 4.0 }));
    let scatter = tree.add("distributePointsOnFaces", json!({ "Density": 10.0, "Seed": 0 }));
    let cube = tree.add("meshCube", json!({ "Size": [0.1, 0.1, 0.1] }));
    let instance = tree.add("instanceOnPoints", json!({}));
    let realize = tree.add("realizeInstances", json!({}));
    tree.link(grid, "Mesh", scatter, "Mesh");
    tree.link(scatter, "Points", instance, "Points");
    tree.link(cube, "Mesh", instance, "Instance");
    tree.link(instance, "Instances", realize, "Geometry");
    tree.output(realize, "Geometry");
    let mesh = tree.run(Mesh::default()).unwrap();
    let points = mesh.positions.len() / 8;
    assert_eq!(mesh.positions.len() % 8, 0);
    assert_eq!(mesh.faces.len(), points * 6);
    assert!((points as f32 - 160.0).abs() < 40.0, "{points}");
    let (low, high) = bounds(&mesh);
    assert!(low.x >= -2.05 - 1e-4 && high.x <= 2.05 + 1e-4 && (high.z - 0.05).abs() < 1e-4);
    // The same seed scatters the same way; another seed does not.
    assert_eq!(tree.run(Mesh::default()).unwrap(), mesh);
    tree.group.node_mut(scatter).unwrap().values.insert("Seed".into(), json!(1));
    assert_ne!(tree.run(Mesh::default()).unwrap(), mesh);
}

#[test]
fn random_offsets_spread_evenly() {
    let mut tree = Tree::new();
    let cube = tree.add("meshCube", json!({}));
    let subdivide = tree.add("subdivideMesh", json!({ "Level": 2 }));
    let random = tree.add("randomValue", json!({ "dataType": "floatVector", "Min_001": [-0.1, -0.1, -0.1], "Max_001": [0.1, 0.1, 0.1] }));
    let set = tree.add("setPosition", json!({}));
    tree.link(cube, "Mesh", subdivide, "Mesh");
    tree.link(subdivide, "Mesh", set, "Geometry");
    tree.link(random, "Value", set, "Offset");
    tree.output(set, "Geometry");
    let mesh = tree.run(Mesh::default()).unwrap();
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (98, 96));
    let offsets: Vec<f32> = mesh.positions.iter().flat_map(|point| (*point - (*point * 4.0).round() / 4.0).to_array()).collect();
    assert!(offsets.iter().all(|offset| offset.abs() <= 0.1 + 1e-6));
    let mean = offsets.iter().sum::<f32>() / offsets.len() as f32;
    let spread = (offsets.iter().map(|offset| (offset - mean).powi(2)).sum::<f32>() / offsets.len() as f32).sqrt();
    assert!(mean.abs() < 0.015 && (spread - 0.0577).abs() < 0.01, "{mean} {spread}");
}

#[test]
fn extrusion_moves_the_top_faces() {
    let mut tree = Tree::new();
    let cube = tree.add("meshCube", json!({}));
    let extrude = tree.add("extrudeMesh", json!({ "Offset Scale": 0.5, "Individual": false }));
    tree.link(cube, "Mesh", extrude, "Mesh");
    tree.output(extrude, "Mesh");
    let mesh = tree.run(Mesh::default()).unwrap();
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (8, 6));
    assert!((bounds(&mesh).1.x - 2.0 / 3.0).abs() < 1e-5);
    // Only the top face, by comparing its normal: a column rises from it.
    let normal = tree.add("normal", json!({}));
    let separate = tree.add("separateXyz", json!({}));
    let compare = tree.add("compare", json!({ "operation": "greaterThan", "B": 0.5 }));
    tree.link(normal, "Normal", separate, "Vector");
    tree.link(separate, "Z", compare, "A");
    tree.link(compare, "Result", extrude, "Selection");
    let vector = tree.add("vector", json!({ "Vector": [0.0, 0.0, 1.0] }));
    tree.link(vector, "Vector", extrude, "Offset");
    tree.group.node_mut(extrude).unwrap().values.insert("Offset Scale".into(), json!(1.0));
    let mesh = tree.run(Mesh::default()).unwrap();
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (12, 10));
    assert!((bounds(&mesh).1.z - 1.5).abs() < 1e-5);
}

#[test]
fn group_inputs_come_from_the_modifier() {
    let mut tree = Tree::new();
    tree.group.inputs.push(GroupSocket { name: "Height".into(), kind: SocketType::Float, default: json!(1.0) });
    let combine = tree.add("combineXyz", json!({}));
    let transform = tree.add("transform", json!({}));
    tree.link(INPUT, "Height", combine, "Z");
    tree.link(INPUT, "Geometry", transform, "Geometry");
    tree.link(combine, "Vector", transform, "Translation");
    tree.output(transform, "Geometry");
    assert!((bounds(&tree.run(cube()).unwrap()).1.z - 2.0).abs() < 1e-6);
    let inputs = BTreeMap::from([("Height".to_owned(), json!(3.0))]);
    assert!((bounds(&tree.run_with(cube(), &inputs).unwrap()).1.z - 4.0).abs() < 1e-6);
}

#[test]
fn fields_follow_their_domain() {
    // Lift only the vertices with a positive X, by an amount from Map Range of their index.
    let mut tree = Tree::new();
    let grid = tree.add("meshGrid", json!({ "Vertices X": 5, "Vertices Y": 2 }));
    let position = tree.add("position", json!({}));
    let separate = tree.add("separateXyz", json!({}));
    let compare = tree.add("compare", json!({ "operation": "greaterThan" }));
    let index = tree.add("index", json!({}));
    let map = tree.add("mapRange", json!({ "From Max": 9.0, "To Max": 1.0 }));
    let combine = tree.add("combineXyz", json!({}));
    let set = tree.add("setPosition", json!({}));
    tree.link(grid, "Mesh", set, "Geometry");
    tree.link(position, "Position", separate, "Vector");
    tree.link(separate, "X", compare, "A");
    tree.link(compare, "Result", set, "Selection");
    tree.link(index, "Index", map, "Value");
    tree.link(map, "Result", combine, "Z");
    tree.link(combine, "Vector", set, "Offset");
    tree.output(set, "Geometry");
    let mesh = tree.run(Mesh::default()).unwrap();
    for (at, point) in mesh.positions.iter().enumerate() {
        let expected = if point.x > 0.0 { at as f32 / 9.0 } else { 0.0 };
        assert!((point.z - expected).abs() < 1e-5, "{at}: {point}");
    }
}

#[test]
fn delete_merge_and_points() {
    // Delete the faces facing up, then turn what is left into points and back into vertices.
    let mut tree = Tree::new();
    let normal = tree.add("normal", json!({}));
    let separate = tree.add("separateXyz", json!({}));
    let compare = tree.add("compare", json!({ "operation": "greaterThan", "B": 0.5 }));
    let delete = tree.add("deleteGeometry", json!({ "domain": "face" }));
    tree.link(INPUT, "Geometry", delete, "Geometry");
    tree.link(normal, "Normal", separate, "Vector");
    tree.link(separate, "Z", compare, "A");
    tree.link(compare, "Result", delete, "Selection");
    tree.output(delete, "Geometry");
    let open = tree.run(cube()).unwrap();
    assert_eq!((open.positions.len(), open.faces.len()), (8, 5));
    let points = tree.add("meshToPoints", json!({ "mode": "faces" }));
    let vertices = tree.add("pointsToVertices", json!({}));
    tree.group.links.retain(|link| link.to != common::OUTPUT);
    tree.link(delete, "Geometry", points, "Mesh");
    tree.link(points, "Points", vertices, "Points");
    tree.output(vertices, "Mesh");
    let centres = tree.run(cube()).unwrap();
    assert_eq!((centres.positions.len(), centres.faces.len()), (5, 0));
    // Merging two copies of a cube gives one cube's vertices back.
    let mut tree = Tree::new();
    let join = tree.add("joinGeometry", json!({}));
    let merge = tree.add("mergeByDistance", json!({}));
    tree.link(INPUT, "Geometry", join, "Geometry");
    tree.link(INPUT, "Geometry", join, "Geometry");
    tree.link(join, "Geometry", merge, "Geometry");
    tree.output(merge, "Geometry");
    let merged = tree.run(cube()).unwrap();
    assert_eq!(merged.positions.len(), 8);
}

#[test]
fn deleting_faces_takes_their_face_sets_and_hidden_flags_along() {
    let mut tree = Tree::new();
    let normal = tree.add("normal", json!({}));
    let separate = tree.add("separateXyz", json!({}));
    let compare = tree.add("compare", json!({ "operation": "greaterThan", "B": 0.5 }));
    let delete = tree.add("deleteGeometry", json!({ "domain": "face" }));
    tree.link(INPUT, "Geometry", delete, "Geometry");
    tree.link(normal, "Normal", separate, "Vector");
    tree.link(separate, "Z", compare, "A");
    tree.link(compare, "Result", delete, "Selection");
    tree.output(delete, "Geometry");
    let mut mesh = cube();
    let up = (0..6u32).find(|face| mesh.face_normal(&mesh.faces[*face as usize]).z > 0.5).unwrap();
    mesh.face_sets = (1..=6).collect();
    mesh.hidden = (0..6).map(|face| face == up).collect();
    let open = tree.run(mesh).unwrap();
    open.validate().unwrap();
    let expected: Vec<u32> = (1..=6).filter(|set| *set != up + 1).collect();
    assert_eq!(open.face_sets, expected);
    assert!(!open.hidden.contains(&true), "the hidden face is the one that went: {:?}", open.hidden);
}

#[test]
fn named_attributes_become_vertex_groups() {
    let mut tree = Tree::new();
    let position = tree.add("position", json!({}));
    let separate = tree.add("separateXyz", json!({}));
    let store = tree.add("storeNamedAttribute", json!({ "Name": "height" }));
    tree.link(INPUT, "Geometry", store, "Geometry");
    tree.link(position, "Position", separate, "Vector");
    tree.link(separate, "Z", store, "Value");
    tree.output(store, "Geometry");
    let mesh = tree.run(cube()).unwrap();
    let group = kition_scene_model::vertex_data::group(&mesh, "height").unwrap();
    for (weight, point) in group.weights.iter().zip(&mesh.positions) {
        assert_eq!(*weight, point.z.clamp(0.0, 1.0));
    }
}

#[test]
fn vectors_and_numbers_beyond_a_weight_stay_attributes() {
    let mut tree = Tree::new();
    let position = tree.add("position", json!({}));
    let spot = tree.add("storeNamedAttribute", json!({ "Name": "spot", "dataType": "floatVector" }));
    let age = tree.add("storeNamedAttribute", json!({ "Name": "age", "Value": 40.0 }));
    let read = tree.add("namedAttribute", json!({ "Name": "tint", "dataType": "floatVector" }));
    let copy = tree.add("storeNamedAttribute", json!({ "Name": "copy", "dataType": "floatVector" }));
    tree.link(INPUT, "Geometry", spot, "Geometry");
    tree.link(position, "Position", spot, "Value");
    tree.link(spot, "Geometry", age, "Geometry");
    tree.link(age, "Geometry", copy, "Geometry");
    tree.link(read, "Attribute", copy, "Value");
    tree.output(copy, "Geometry");
    let mut mesh = cube();
    let tint: Vec<Vec4> = mesh.positions.iter().map(|point| (*point * 0.5).extend(1.0)).collect();
    mesh.attributes.push(kition_scene_model::VertexAttribute { name: "tint".into(), values: tint.clone() });
    let mesh = tree.run(mesh).unwrap();
    mesh.validate().unwrap();
    let named = |name: &str| kition_scene_model::vertex_data::named(&mesh, name).unwrap();
    assert_eq!(named("spot"), mesh.positions.iter().map(|point| point.extend(1.0)).collect::<Vec<Vec4>>());
    assert_eq!(named("age"), [Vec4::new(40.0, 40.0, 40.0, 1.0); 8]);
    assert_eq!((named("tint"), named("copy")), (tint.clone(), tint));
}

#[test]
fn switch_capture_math_and_primitives() {
    let mut tree = Tree::new();
    let cylinder = tree.add("meshCylinder", json!({ "Vertices": 8 }));
    let sphere = tree.add("meshUvSphere", json!({ "Segments": 8, "Rings": 4 }));
    let switch = tree.add("switch", json!({ "inputType": "geometry", "Switch": true }));
    tree.link(cylinder, "Mesh", switch, "False");
    tree.link(sphere, "Mesh", switch, "True");
    let math = tree.add("math", json!({ "operation": "multiply", "Value": 2.0, "Value_001": 3.0 }));
    let combine = tree.add("combineXyz", json!({}));
    let transform = tree.add("transform", json!({}));
    tree.link(math, "Value", combine, "X");
    tree.link(switch, "Output", transform, "Geometry");
    tree.link(combine, "Vector", transform, "Translation");
    tree.output(transform, "Geometry");
    let mesh = tree.run(Mesh::default()).unwrap();
    assert_eq!(mesh.positions.len(), 8 * 3 + 2);
    assert!((bounds(&mesh).1.x - 7.0).abs() < 1e-5);
    // Capture the cylinder's Top selection before turning it into points; only top faces remain.
    let mut tree = Tree::new();
    let cylinder = tree.add("meshCylinder", json!({ "Vertices": 8 }));
    let delete = tree.add("deleteGeometry", json!({ "domain": "face" }));
    let not = tree.add("math", json!({ "operation": "subtract", "Value": 1.0 }));
    tree.link(cylinder, "Mesh", delete, "Geometry");
    tree.link(cylinder, "Top", not, "Value_001");
    tree.link(not, "Value", delete, "Selection");
    tree.output(delete, "Geometry");
    let top = tree.run(Mesh::default()).unwrap();
    assert_eq!((top.positions.len(), top.faces.len()), (8, 1));
}

#[test]
fn object_info_reads_another_object() {
    let mut tree = Tree::new();
    let info = tree.add("objectInfo", json!({ "transformSpace": "relative" }));
    tree.output(info, "Geometry");
    let (mut scene, own) = tree.scene(Mesh::default());
    let other = scene.add_object("Other", kition_scene_model::ObjectData::mesh(cube()));
    scene.object_mut(other).unwrap().location = Vec3::new(5.0, 0.0, 0.0);
    scene.node_groups[0].node_mut(info).unwrap().values.insert("Object".into(), json!(other));
    scene.object_mut(own).unwrap().modifiers.push(common::modifier());
    kition_scene_nodes::install();
    let object = scene.object(own).unwrap();
    let mesh = object.evaluated_mesh(&scene).unwrap();
    assert_eq!(mesh.positions.len(), 8);
    assert!((bounds(&mesh).0.x - 4.0).abs() < 1e-5);
    // An object reading itself gets nothing (and does not loop).
    scene.node_groups[0].node_mut(info).unwrap().values.insert("Object".into(), json!(own));
    assert!(scene.object(own).unwrap().evaluated_mesh(&scene).unwrap().positions.is_empty());
}

fn check_object_input_cache(nested: bool, override_source: bool) {
    use kition_scene_model::{ModifierKind, ObjectData, Scene};
    kition_scene_nodes::install();
    let mut tree = Tree::new();
    let mut inner = Tree::other(60, "Guide");
    let reader = if nested { &mut inner } else { &mut tree };
    let (input, output) = reader.ends();
    let info = reader.add("objectInfo", json!({ "transformSpace": "relative" }));
    reader.link(input, "Source", info, "Object");
    reader.link(info, "Geometry", output, "Geometry");
    let (mut scene, own) = tree.scene(Mesh::default());
    let guide = scene.add_object("Guide", ObjectData::mesh(cube()));
    let unused = scene.add_object("Unrelated", ObjectData::mesh(cube()));
    let mut modifier = common::modifier();
    let sockets = vec![
        GroupSocket { name: "Source".into(), kind: SocketType::Object, default: json!(if override_source { unused } else { guide }) },
        GroupSocket { name: "Object".into(), kind: SocketType::Float, default: json!(unused) },
    ];
    if nested {
        inner.group.inputs = sockets;
        let instance = tree.add("group", json!({ "group": inner.group.id, "Source": guide }));
        tree.output(instance, "Geometry");
        scene.node_groups = vec![tree.group, inner.group];
    } else {
        scene.node_groups[0].inputs = sockets;
        if override_source && let ModifierKind::GeometryNodes { inputs, .. } = &mut modifier.kind {
            inputs.insert("Source".into(), json!(guide));
        }
    }
    scene.object_mut(own).unwrap().modifiers.push(modifier);
    let key = |scene: &Scene| scene.object(own).unwrap().evaluation_key(scene);
    let left = |scene: &Scene| bounds(&scene.object(own).unwrap().evaluated_mesh(scene).unwrap()).0.x;
    assert!((left(&scene) + 1.0).abs() < 1e-5);
    let before = key(&scene);
    scene.object_mut(unused).unwrap().location.x = 8.0;
    assert_eq!(before, key(&scene), "an overridden default or numeric socket is not a dependency");
    scene.object_mut(guide).unwrap().location.x = 5.0;
    assert!((left(&scene) - 4.0).abs() < 1e-5);
    assert_ne!(before, key(&scene), "Object Info moved the mesh but left its cache key unchanged");
}

#[test]
fn object_input_cache_tracks_group_defaults() {
    check_object_input_cache(false, false);
}

#[test]
fn object_input_cache_tracks_modifier_overrides() {
    check_object_input_cache(false, true);
}

#[test]
fn object_input_cache_tracks_nested_group_overrides() {
    check_object_input_cache(true, true);
}

#[test]
fn curves_reach_the_modifier_as_wires() {
    // A modifier's output is a mesh: curves become their evaluated points joined by edges.
    let mut tree = Tree::new();
    let circle = tree.add("curveCircle", json!({ "Resolution": 6 }));
    let segment = tree.add("curveBezierSegment", json!({ "Resolution": 4 }));
    let join = tree.add("joinGeometry", json!({}));
    tree.link(circle, "Curve", join, "Geometry");
    tree.link(segment, "Curve", join, "Geometry");
    tree.output(join, "Geometry");
    let mesh = tree.run(cube()).unwrap();
    assert_eq!((mesh.positions.len(), mesh.loose_edges.len(), mesh.faces.len()), (11, 10, 0));
    mesh.validate().unwrap();
}

#[test]
fn hostile_curve_settings_fail_cleanly() {
    let run = |kind: &str, values: serde_json::Value| {
        let mut tree = Tree::new();
        let line = tree.add("curveLine", json!({}));
        let node = tree.add(kind, values);
        tree.link(line, "Curve", node, "Curve");
        tree.output(node, "Curve");
        tree.run(cube())
    };
    assert!(run("resampleCurve", json!({ "Count": 2_000_000_000 })).is_err(), "a resample past the element limit is an error");
    assert!(run("resampleCurve", json!({ "mode": "length", "Length": 0.0 })).is_ok());
    let trimmed = run("trimCurve", json!({ "mode": "length", "Start_001": f64::MAX, "End_001": -1.0 })).unwrap();
    assert!(trimmed.positions.iter().all(|point| point.is_finite()));
    let mut tree = Tree::new();
    let spiral = tree.add("curveSpiral", json!({ "Resolution": 1_000_000, "Rotations": 1_000_000.0 }));
    tree.output(spiral, "Curve");
    assert!(tree.run(cube()).is_err(), "a spiral past the element limit is an error");
    let mut tree = Tree::new();
    let circle =
        tree.add("curveCircle", json!({ "mode": "points", "Point 1": [0.0, 0.0, 0.0], "Point 2": [1.0, 1.0, 1.0], "Point 3": [2.0, 2.0, 2.0] }));
    tree.output(circle, "Curve");
    assert!(tree.run(cube()).unwrap().positions.is_empty(), "three points in a line make no circle");
    let mut tree = Tree::new();
    let circle = tree.add("curveCircle", json!({ "Resolution": 100_000 }));
    let fill = tree.add("fillCurve", json!({}));
    tree.link(circle, "Curve", fill, "Curve");
    tree.output(fill, "Mesh");
    assert!(tree.run(cube()).is_err(), "a fill past its limit is an error");
}

#[test]
fn object_info_guide_weights_drive_points_and_realized_instances() {
    use kition_scene_model::{ObjectData, VertexGroup};
    kition_scene_nodes::install();
    for instance in [false, true] {
        let mut tree = Tree::new();
        let info = tree.add("objectInfo", json!({"As Instance": instance, "transformSpace":"relative"}));
        let mut source = info;
        if instance {
            source = tree.add("realizeInstances", json!({}));
            tree.link(info, "Geometry", source, "Geometry");
        }
        let curve = tree.add("meshToCurve", json!({}));
        let points = tree.add("curveToPoints", json!({"mode":"evaluated"}));
        let width = tree.add("namedAttribute", json!({"Name":"Width"}));
        let offset = tree.add("combineXyz", json!({}));
        let shift = tree.add("setPosition", json!({}));
        tree.link(source, "Geometry", curve, "Mesh");
        tree.link(curve, "Curve", points, "Curve");
        tree.link(points, "Points", shift, "Geometry");
        tree.link(width, "Attribute", offset, "X");
        tree.link(offset, "Vector", shift, "Offset");
        tree.output(shift, "Geometry");
        let (mut scene, own) = tree.scene(Mesh::default());
        let mut line = kition_scene_nodes::prims::line_points(3, Vec3::ZERO, Vec3::Y);
        line.groups.push(VertexGroup { name: "Width".into(), weights: vec![0.0, 0.5, 1.0] });
        let guide = scene.add_object("Guide", ObjectData::mesh(line));
        scene.object_mut(guide).unwrap().location = Vec3::Z;
        scene.node_groups[0].node_mut(info).unwrap().values.insert("Object".into(), json!(guide));
        scene.object_mut(own).unwrap().modifiers.push(common::modifier());
        for weight in [0.5, 0.25] {
            scene.object_mut(guide).unwrap().mesh_mut().unwrap().groups[0].weights[1] = weight;
            let result = scene.object(own).unwrap().evaluated_mesh(&scene).unwrap();
            assert_eq!(result.positions, vec![Vec3::Z, Vec3::new(weight, 1.0, 1.0), Vec3::new(1.0, 2.0, 1.0)]);
            assert_eq!(result.groups, scene.object(guide).unwrap().mesh().unwrap().groups);
            assert_eq!(scene.object(guide).unwrap().mesh().unwrap().positions[1], Vec3::Y);
        }
    }
}

#[test]
fn loft_sections_keep_pieces_separate_and_scale_each_profile_locally() {
    use kition_scene_model::VertexGroup;
    let mut tree = Tree::new();
    let loft = tree.add("loft", json!({"Profile Scale":[0.5,1.0,1.0],"Scale":[1.0,1.0,2.0],"Smooth":true}));
    tree.link(INPUT, "Geometry", loft, "Mesh");
    let mut input = Mesh {
        positions: vec![
            Vec3::ZERO,
            Vec3::X * 4.,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(4., 0., 1.),
            Vec3::new(0., 1., 1.),
            Vec3::X * 8.,
            Vec3::X * 10.,
            Vec3::new(8., 0., 1.),
            Vec3::new(10., 0., 1.),
            Vec3::new(9., 0., 2.),
        ],
        ..Mesh::default()
    };
    for (name, active) in [("New Piece", vec![6]), ("New Section", vec![3, 8, 10]), ("Cyclic", vec![0]), ("Flip Faces", vec![6])] {
        let field = tree.add("namedAttribute", json!({"Name":name}));
        tree.link(field, "Attribute", loft, name);
        let mut weights = vec![0.; 11];
        for at in active {
            weights[at] = 1.;
        }
        input.groups.push(VertexGroup { name: name.into(), weights });
    }
    tree.output(loft, "Mesh");
    let mesh = tree.run(input.clone()).unwrap();
    assert_eq!(
        mesh.faces,
        vec![vec![2, 1, 0], vec![0, 1, 4, 3], vec![1, 2, 5, 4], vec![2, 0, 3, 5], vec![3, 4, 5], vec![8, 9, 7, 6], vec![10, 9, 8]]
    );
    assert_eq!(mesh.positions[0], Vec3::new(1., 0., -0.5));
    assert_eq!(mesh.positions[6], Vec3::new(8.5, 0., -1.));
    assert_eq!(mesh.positions[10], Vec3::new(9., 0., 3.));
    assert!(mesh.smooth && mesh.uvs.is_empty() && mesh.loose_edges.is_empty());
    for group in &input.groups {
        assert!(mesh.groups.contains(group));
    }
    // Moving the first break gives incompatible closed profiles.
    input.groups[1].weights[3] = 0.;
    input.groups[1].weights[4] = 1.;
    assert!(tree.run(input).is_err());
}

#[test]
fn loft_sections_join_tips_without_degenerate_quads() {
    use kition_scene_model::VertexGroup;
    let mut tree = Tree::new();
    let loft = tree.add("loft", json!({}));
    let split = tree.add("namedAttribute", json!({"Name":"ring"}));
    tree.link(INPUT, "Geometry", loft, "Mesh");
    tree.link(split, "Attribute", loft, "New Section");
    tree.output(loft, "Mesh");
    let mesh = Mesh {
        positions: vec![-Vec3::Z, Vec3::X, Vec3::Y, -Vec3::X, Vec3::Z],
        groups: vec![VertexGroup { name: "ring".into(), weights: vec![0., 1., 0., 0., 1.] }],
        ..Mesh::default()
    };
    let result = tree.run(mesh.clone()).unwrap();
    assert_eq!(result.faces.len(), 6);
    assert_eq!(result.faces[0], [0, 2, 1]);
    assert_eq!(result.faces[5], [3, 1, 4]);
    assert!(result.faces.iter().all(|f| f.len() == 3));
    let mut bad = mesh;
    bad.groups[0].weights[2] = 1.;
    assert!(tree.run(bad).is_err());
    assert!(tree.run(Mesh::default()).unwrap().faces.is_empty());
}

#[test]
fn simulation_steps_use_whole_frames_but_scene_time_outside_the_zone_keeps_subframes() {
    kition_scene_nodes::install();
    let mut tree = Tree::new();
    let output = tree.add("simulationOutput", json!({}));
    let input = tree.add("simulationInput", json!({ "output": output }));
    let time = tree.add("sceneTime", json!({}));
    let skip = tree.add("compare", json!({ "operation": "greaterThan", "B": 3.5 }));
    tree.link(time, "Frame", skip, "A");
    tree.link(skip, "Result", output, "Skip");

    // Inside, accumulate the frame number in Y and the number of steps in Z.
    let step = tree.add("combineXyz", json!({ "Z": 1.0 }));
    let move_inside = tree.add("setPosition", json!({}));
    tree.link(time, "Frame", step, "Y");
    tree.link(INPUT, "Geometry", input, "Geometry");
    tree.link(input, "Geometry", move_inside, "Geometry");
    tree.link(step, "Vector", move_inside, "Offset");
    tree.link(move_inside, "Geometry", output, "Geometry");

    // Outside, move continuously along X using the very same Scene Time node.
    let offset = tree.add("combineXyz", json!({}));
    let move_outside = tree.add("setPosition", json!({}));
    tree.link(time, "Frame", offset, "X");
    tree.link(output, "Geometry", move_outside, "Geometry");
    tree.link(offset, "Vector", move_outside, "Offset");
    tree.output(move_outside, "Geometry");

    let (mut scene, id) = tree.scene(kition_scene_nodes::prims::line_points(2, Vec3::ZERO, Vec3::X));
    scene.animation.timeline.start = 1;
    scene.object_mut(id).unwrap().modifiers.push(common::modifier());
    for (frame, sum, steps) in [(0.75, 0.0, 0.0), (3.0, 6.0, 3.0), (3.75, 6.0, 3.0), (4.0, 6.0, 3.0), (2.5, 3.0, 2.0)] {
        scene.go_to_frame(frame);
        let mesh = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
        assert_eq!(mesh.positions[0], Vec3::new(frame, sum, steps), "wrong simulation state at frame {frame}");
    }
}

/// An object that a Switch passes on is read like one the socket names itself, and what the socket held
/// before the link is not.
#[test]
fn object_input_cache_follows_a_switch() {
    use kition_scene_model::ObjectData;
    kition_scene_nodes::install();
    let mut tree = Tree::new();
    let switch = tree.add("switch", json!({ "inputType": "object", "Switch": true }));
    let info = tree.add("objectInfo", json!({ "transformSpace": "relative" }));
    tree.link(switch, "Output", info, "Object");
    tree.output(info, "Geometry");
    let (mut scene, own) = tree.scene(Mesh::default());
    let guide = scene.add_object("Guide", ObjectData::mesh(cube()));
    let before_link = scene.add_object("Before", ObjectData::mesh(cube()));
    scene.node_groups[0].node_mut(switch).unwrap().values.insert("True".into(), json!(guide));
    scene.node_groups[0].node_mut(info).unwrap().values.insert("Object".into(), json!(before_link));
    scene.object_mut(own).unwrap().modifiers.push(common::modifier());
    let key = |scene: &kition_scene_model::Scene| scene.object(own).unwrap().evaluation_key(scene);
    let left = |scene: &kition_scene_model::Scene| bounds(&scene.object(own).unwrap().evaluated_mesh(scene).unwrap()).0.x;
    let before = key(&scene);
    assert!((left(&scene) + 1.0).abs() < 1e-5);
    scene.object_mut(before_link).unwrap().location.x = 8.0;
    assert_eq!(key(&scene), before, "nothing reads the object under the link");
    scene.object_mut(guide).unwrap().location.x = 5.0;
    assert!((left(&scene) - 4.0).abs() < 1e-5);
    assert_ne!(key(&scene), before, "the picture would keep the mesh of before the move");
}

/// An object input that leads to nothing, or a node nothing leads on from, is no dependency.
#[test]
fn object_input_cache_leaves_out_what_leads_nowhere() {
    use kition_scene_model::ObjectData;
    kition_scene_nodes::install();
    let mut tree = Tree::new();
    let loose = tree.add("objectInfo", json!({}));
    tree.add("sceneTime", json!({}));
    tree.link(INPUT, "Source", loose, "Object");
    tree.output(INPUT, "Geometry");
    tree.group.inputs = vec![
        GroupSocket { name: "Source".into(), kind: SocketType::Object, default: json!(null) },
        GroupSocket { name: "Unused".into(), kind: SocketType::Object, default: json!(null) },
    ];
    let (mut scene, own) = tree.scene(cube());
    let guide = scene.add_object("Guide", ObjectData::mesh(cube()));
    let mut modifier = common::modifier();
    if let kition_scene_model::ModifierKind::GeometryNodes { inputs, .. } = &mut modifier.kind {
        inputs.extend([("Source".into(), json!(guide)), ("Unused".into(), json!(guide))]);
    }
    scene.object_mut(own).unwrap().modifiers.push(modifier);
    let key = |scene: &kition_scene_model::Scene| scene.object(own).unwrap().evaluation_key(scene);
    let before = key(&scene);
    scene.object_mut(guide).unwrap().location.x = 5.0;
    scene.go_to_frame(7.0);
    assert_eq!(key(&scene), before, "a guide the mesh does not show made it anew at every frame");
}

/// A baked cloth moves without its object moving. What reads it is drawn anew; the key a bake starts
/// from stays, or playing would make the bake out of date.
#[test]
fn object_input_cache_follows_a_baked_cloth() {
    use kition_scene_model::ObjectData;
    use kition_scene_model::physics::{Baked, PhysicsCache};
    kition_scene_nodes::install();
    let mut tree = Tree::new();
    let info = tree.add("objectInfo", json!({ "transformSpace": "relative" }));
    tree.output(info, "Geometry");
    let (mut scene, own) = tree.scene(Mesh::default());
    let cloth = scene.add_object("Cloth", ObjectData::mesh(cube()));
    scene.node_groups[0].node_mut(info).unwrap().values.insert("Object".into(), json!(cloth));
    scene.object_mut(own).unwrap().modifiers.push(common::modifier());
    let rest = cube().positions;
    let fallen: Vec<Vec3> = rest.iter().map(|point| *point - Vec3::Z).collect();
    let baked = Baked { start: 1, frames: 2, cloths: BTreeMap::from([(cloth, vec![rest, fallen])]), ..Baked::default() };
    scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
    let at = |scene: &mut kition_scene_model::Scene, frame: f32| {
        scene.physics_cache.frame = Some(frame);
        let object = scene.object(own).unwrap();
        (bounds(&object.evaluated_mesh(scene).unwrap()).0.z, object.evaluation_key(scene), object.rest_key(scene))
    };
    let (first, second) = (at(&mut scene, 1.0), at(&mut scene, 2.0));
    assert!((first.0 + 1.0).abs() < 1e-5 && (second.0 + 2.0).abs() < 1e-5, "{first:?} {second:?}");
    assert_ne!(first.1, second.1, "the guide's cloth fell, and the mesh with it");
    assert_eq!(first.2, second.2);
}

/// A simulation in a group gets what the groups around it give it at each of its steps, not at the
/// frame that is shown.
#[test]
fn simulation_steps_get_the_enclosing_groups_time_at_their_own_frame() {
    kition_scene_nodes::install();
    // The simulation: one up per step, held once Now is past 3.5.
    let mut inner = Tree::other(60, "Rise");
    let (inside, outside) = inner.ends();
    inner.group.inputs = vec![GroupSocket { name: "Now".into(), kind: SocketType::Float, default: json!(0.0) }];
    let output = inner.add("simulationOutput", json!({}));
    let input = inner.add("simulationInput", json!({ "output": output }));
    let skip = inner.add("compare", json!({ "operation": "greaterThan", "B": 3.5 }));
    let rise = inner.add("setPosition", json!({ "Offset": [0.0, 0.0, 1.0] }));
    inner.link(inside, "Now", skip, "A");
    inner.link(skip, "Result", output, "Skip");
    inner.link(inside, "Geometry", input, "Geometry");
    inner.link(input, "Geometry", rise, "Geometry");
    inner.link(rise, "Geometry", output, "Geometry");
    inner.link(output, "Geometry", outside, "Geometry");
    // A group between, which only passes the time on.
    let mut middle = Tree::other(70, "Middle");
    let (entry, exit) = middle.ends();
    middle.group.inputs = vec![GroupSocket { name: "Clock".into(), kind: SocketType::Float, default: json!(0.0) }];
    let run = middle.add("group", json!({ "group": inner.group.id }));
    middle.link(entry, "Geometry", run, "Geometry");
    middle.link(entry, "Clock", run, "Now");
    middle.link(run, "Geometry", exit, "Geometry");
    for (group, socket) in [(inner.group.id, "Now"), (middle.group.id, "Clock")] {
        let mut tree = Tree::new();
        let time = tree.add("sceneTime", json!({}));
        let run = tree.add("group", json!({ "group": group }));
        tree.link(INPUT, "Geometry", run, "Geometry");
        tree.link(time, "Frame", run, socket);
        tree.output(run, "Geometry");
        let (mut scene, id) = tree.scene(kition_scene_nodes::prims::line_points(2, Vec3::ZERO, Vec3::X));
        scene.node_groups.extend([inner.group.clone(), middle.group.clone()]);
        scene.animation.timeline.start = 1;
        scene.object_mut(id).unwrap().modifiers.push(common::modifier());
        for (frame, steps) in [(3.0, 3.0), (3.75, 3.0), (6.0, 3.0), (2.5, 2.0)] {
            scene.go_to_frame(frame);
            let mesh = scene.object(id).unwrap().evaluated_mesh(&scene).unwrap();
            assert_eq!(mesh.positions[0].z, steps, "wrong simulation state at frame {frame} through {socket}");
        }
    }
}
