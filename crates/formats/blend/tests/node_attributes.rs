//! The attributes a file's materials read, from a small file made for this test (cut down to the
//! blocks the reader looks at): sheets of two squares side by side, six vertices each.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::Scene;
use kition_scene_model::glam::Vec4;
use kition_scene_model::vertex_data::VertexAttribute;
use serde_json::json;

/// The attributes of an object's mesh, and the name its material's Attribute node asks for.
fn read(object: &str) -> (Vec<VertexAttribute>, serde_json::Value) {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/node-attributes.blend")).unwrap();
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    let object = scene.object_named(object).unwrap();
    let group = scene.node_group(scene.material(object.material.unwrap()).unwrap().shader.unwrap()).unwrap();
    let node = group.nodes.iter().find(|node| node.kind == "attribute").unwrap();
    assert!(group.links.iter().any(|link| link.from == node.id && link.to_socket == "Base Color"));
    (object.mesh().unwrap().attributes.clone(), node.values["Name"].clone())
}

#[test]
fn a_colour_kept_per_vertex_comes_in_as_it_is() {
    let (attributes, name) = read("Tinted");
    assert_eq!(name, json!("tint"));
    // The one no material reads stays behind.
    assert_eq!(attributes.iter().map(|attribute| attribute.name.as_str()).collect::<Vec<_>>(), ["tint"]);
    let expected: Vec<Vec4> = (0..6).map(|index| Vec4::new(index as f32 / 8.0, 0.5, 1.0 - index as f32 / 8.0, 0.75)).collect();
    assert_eq!(attributes[0].values, expected);
}

#[test]
fn a_colour_painted_on_corners_is_their_mean_at_each_vertex() {
    let (attributes, name) = read("Painted");
    assert_eq!(name, json!("paint"));
    let (red, blue) = (Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 0.0, 1.0, 1.0));
    let both = (red + blue) * 0.5;
    assert_eq!(attributes[0].values, [red, both, blue, red, both, blue]);
}

#[test]
fn a_number_kept_per_face_is_the_mean_of_the_faces_around_a_vertex() {
    let (attributes, _) = read("Aged");
    let number = |value: f32| Vec4::new(value, value, value, 1.0);
    assert_eq!(attributes[0].values, [2.0, 3.0, 4.0, 2.0, 3.0, 4.0].map(number));
}
