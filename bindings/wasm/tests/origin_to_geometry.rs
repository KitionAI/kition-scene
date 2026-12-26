//! Origin to Geometry keeps the mesh and the object's children where they are in the world and
//! moves only the origin, to the centre of the mesh's bounds (case
//! `regressions/issue-origin-to-geometry`, found by the independent reading of the write commands: the mesh
//! was moved by its centre instead of back by it, so the geometry and every child jumped by twice
//! the centre).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glam::Vec3;
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

fn world_points(doc: &SceneDocument, name: &str) -> Vec<Vec3> {
    let scene = doc.scene();
    let object = scene.object_named(name).unwrap();
    let world = scene.world_matrix(object.id).unwrap();
    object.mesh().unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect()
}

fn world_origin(doc: &SceneDocument, name: &str) -> Vec3 {
    let scene = doc.scene();
    scene.world_matrix(scene.object_named(name).unwrap().id).unwrap().transform_point3(Vec3::ZERO)
}

#[test]
fn origin_to_geometry_moves_the_origin_and_nothing_in_the_world() {
    let mut doc = SceneDocument::create("Scene.kscene", 320, 180).unwrap();
    // A 1 m cube whose geometry sits 2 m along x from its origin, the object at [0, 0, 1] turned
    // 90 degrees about z; a child 1 m above it.
    let shifted: Vec<[f32; 3]> = (0..8)
        .map(|n| [2.0 + if n & 1 == 0 { -0.5 } else { 0.5 }, if n & 2 == 0 { -0.5 } else { 0.5 }, if n & 4 == 0 { -0.5 } else { 0.5 }])
        .collect();
    let faces = json!([[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]);
    doc.execute("object.addCube", json!({ "name": "Box", "location": [0, 0, 1], "rotation": [0, 0, 90] })).unwrap();
    doc.execute("mesh.setGeometry", json!({ "object": "Box", "positions": shifted, "faces": faces })).unwrap();
    doc.execute("object.addEmpty", json!({ "name": "Tag", "location": [0, 0, 2] })).unwrap();
    doc.execute("object.parent", json!({ "objects": ["Tag"], "parent": "Box" })).unwrap();
    let (points, tag) = (world_points(&doc, "Box"), world_origin(&doc, "Tag"));

    doc.execute("object.originToGeometry", json!({ "objects": ["Box"] })).unwrap();

    let close = |a: Vec3, b: Vec3| a.distance(b) < 1e-4;
    assert!(world_points(&doc, "Box").iter().zip(&points).all(|(now, was)| close(*now, *was)), "the mesh stays where it was in the world");
    assert!(close(world_origin(&doc, "Tag"), tag), "the child stays where it was: {} vs {tag}", world_origin(&doc, "Tag"));
    // The geometry's centre, local [2, 0, 0], turned 90 degrees about z and lifted 1 m.
    assert!(close(world_origin(&doc, "Box"), Vec3::new(0.0, 2.0, 1.0)), "the origin is at the geometry's centre: {}", world_origin(&doc, "Box"));
    let scene = doc.scene();
    let mesh = scene.object_named("Box").unwrap().mesh().unwrap();
    let centre = mesh.positions.iter().fold(Vec3::ZERO, |sum, point| sum + *point) / mesh.positions.len() as f32;
    assert!(close(centre, Vec3::ZERO), "the geometry is centred on the origin: {centre}");
}

/// The points at a frame, with the animation playing.
fn points_at(doc: &SceneDocument, frame: f32) -> Vec<Vec3> {
    let scene = doc.scene().at_frame(frame);
    let object = scene.object_named("Box").unwrap();
    let world = scene.world_matrix(object.id).unwrap();
    object.mesh().unwrap().positions.iter().map(|point| world.transform_point3(*point)).collect()
}

/// A 1 m cube whose geometry sits `offset` from its origin.
fn off_centre(offset: [f32; 3]) -> SceneDocument {
    let mut doc = SceneDocument::create("Scene.kscene", 320, 180).unwrap();
    let positions: Vec<[f32; 3]> = (0..8).map(|n| [0, 1, 2].map(|axis| offset[axis] + if (n >> axis) & 1 == 0 { -0.5 } else { 0.5 })).collect();
    let faces = json!([[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]);
    doc.execute("object.addCube", json!({ "name": "Box" })).unwrap();
    doc.execute("mesh.setGeometry", json!({ "object": "Box", "positions": positions, "faces": faces })).unwrap();
    doc
}

/// Keys `property` of the box from `first` at frame 1 to `last` at frame 21, and shows frame 1.
fn key(doc: &mut SceneDocument, property: &str, first: [f32; 3], last: [f32; 3]) {
    for (frame, value) in [(21, last), (1, first)] {
        doc.execute("frame.set", json!({ "frame": frame })).unwrap();
        doc.execute("object.transform", json!({ "objects": "Box", property: value })).unwrap();
        doc.execute("animation.insertKey", json!({ "objects": "Box", "properties": [property], "frame": frame })).unwrap();
    }
}

/// The new origin was written over the keyed location, which the next frame played again: the mesh,
/// moved back for it, jumped. A turn or a growth, from nothing too, goes on about the new origin.
#[test]
fn an_animation_the_new_origin_would_move_refuses_it() {
    for (property, first, last) in
        [("location", [0.0, 0.0, 0.0], [3.0, 0.0, 0.0]), ("rotation", [0.0, 0.0, 0.0], [0.0, 0.0, 90.0]), ("scale", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0])]
    {
        let mut doc = off_centre([2.0, 0.0, 0.0]);
        key(&mut doc, property, first, last);
        let before = [1.0, 11.0, 21.0].map(|frame| points_at(&doc, frame));
        let error = doc.execute("object.originToGeometry", json!({ "objects": ["Box"] })).unwrap_err();
        assert!(error.starts_with(&format!("not-allowed: Box's {property} is animated")), "{error}");
        assert_eq!([1.0, 11.0, 21.0].map(|frame| points_at(&doc, frame)), before, "{property}: nothing changed");
        // A mesh that is on its origin already has nowhere to go: no animation stands in the way.
        let mut doc = off_centre([0.0; 3]);
        key(&mut doc, property, first, last);
        doc.execute("object.originToGeometry", json!({ "objects": ["Box"] })).unwrap();
    }
}

#[test]
fn an_animation_the_new_origin_does_not_meet_plays_on() {
    // The height alone is animated, and the origin moves sideways, by a way that is not a round number.
    let mut doc = off_centre([200.0, 100.0, 0.0]);
    doc.execute("object.transform", json!({ "objects": "Box", "rotation": [0, 0, 30] })).unwrap();
    doc.execute("driver.add", json!({ "object": "Box", "property": "location", "index": 2, "expression": "frame / 10" })).unwrap();
    let before = [1.0, 11.0, 21.0].map(|frame| points_at(&doc, frame));
    doc.execute("object.originToGeometry", json!({ "objects": ["Box"] })).unwrap();
    for (frame, before) in [1.0, 11.0, 21.0].into_iter().zip(before) {
        assert!(points_at(&doc, frame).iter().zip(&before).all(|(now, was)| now.distance(*was) < 1e-3), "frame {frame}");
    }
    assert!(world_origin(&doc, "Box").distance(Vec3::ZERO) > 200.0, "the origin moved");
}

/// The object may stand at the very value the animation is tried with: a box twice its size from the
/// origin, growing from 1.3, was given a new origin at its first frame and was left behind at its last.
#[test]
fn an_animation_the_new_origin_would_move_refuses_it_whatever_the_object_stands_at() {
    for (property, index, rest, value) in [
        ("scale", 0, [1.0; 3], 1.3),
        ("scale", 0, [1.0; 3], 0.7),
        ("scale", 0, [1.0; 3], 2.1),
        ("rotation", 2, [0.0; 3], 61.0),
        ("rotation", 2, [0.0; 3], 19.0),
        ("rotation", 2, [0.0; 3], -52.0),
    ] {
        let mut doc = off_centre([2.0, 0.0, 0.0]);
        let mut stands: [f64; 3] = rest;
        stands[index] = value;
        doc.execute("object.transform", json!({ "objects": "Box", property: stands })).unwrap();
        let expression = format!("(frame - 1) / 10 + {value}");
        doc.execute("driver.add", json!({ "object": "Box", "property": property, "index": index, "expression": expression })).unwrap();
        let before = [1.0, 11.0, 21.0].map(|frame| points_at(&doc, frame));
        let error = doc.execute("object.originToGeometry", json!({ "objects": ["Box"] })).unwrap_err();
        assert!(error.starts_with(&format!("not-allowed: Box's {property} is animated")), "{value}: {error}");
        assert_eq!([1.0, 11.0, 21.0].map(|frame| points_at(&doc, frame)), before, "{property} {value}: nothing changed");
    }
}
