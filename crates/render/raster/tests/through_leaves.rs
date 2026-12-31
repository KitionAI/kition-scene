//! In fast renders light that falls on the far side of a leaf comes through to the viewer, and what
//! falls on the near side does not come back.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::f32::consts::PI;

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::cache::MeshCache;
use kition_scene_raster::{RenderOptions, render_camera_passes};
use serde_json::{Value, json};

/// A leaf that fills the picture, seen from above, in the light of a sun of strength 2 that comes
/// from `sun` and of a dim sky; with something close behind it or not. `nodes` are its shader from
/// the surface on, each linked into the one before.
fn seen(nodes: &[(&str, &str, &str, Value)], sun: Vec3, sky: f32, covered: bool) -> Vec3 {
    let mut scene = Scene::empty();
    (scene.render.width, scene.render.height) = (8, 8);
    (scene.world.color, scene.world.strength) = (Vec3::ONE, sky);
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 0.5, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 3.0;
    scene.camera = Some(camera);
    let light = scene.add_object("Sun", ObjectData::Light(Light { power: 2.0, ..Light::new(LightKind::Sun) }));
    // A sun shines along its own -Z.
    scene.object_mut(light).unwrap().rotation = Vec3::X * Vec3::Z.dot(sun.normalize()).acos().to_degrees();
    let leaf = scene.add_object("Leaf", ObjectData::mesh(Primitive::Plane { size: 1.0 }.build().unwrap()));
    if covered {
        let board = scene.add_object("Board", ObjectData::mesh(Primitive::Plane { size: 9.0 }.build().unwrap()));
        scene.object_mut(board).unwrap().location = Vec3::Z * -0.5;
    }
    let end = scene.take_id();
    let group = scene.take_id();
    let mut made = vec![Node { id: end, kind: "materialOutput".into(), location: [0.0; 2], values: Default::default() }];
    let mut links = Vec::new();
    let mut to: Id = end;
    for (kind, output, input, values) in nodes {
        let id = scene.take_id();
        made.push(Node { id, kind: (*kind).into(), location: [0.0; 2], values: values.as_object().unwrap().clone().into_iter().collect() });
        links.push(Link { from: id, from_socket: (*output).into(), to, to_socket: (*input).into() });
        to = id;
    }
    scene.node_groups.push(NodeGroup {
        id: group,
        name: "Leaf".into(),
        tree: Tree::Shader,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: made,
        links,
    });
    let material = scene.add_material("Leaf");
    scene.material_mut(material).unwrap().shader = Some(group);
    scene.object_mut(leaf).unwrap().material = Some(material);
    let options = RenderOptions { samples: 1, ambient_occlusion: false, shadows: true };
    let canvas = render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap();
    let [r, g, b, _] = canvas.color[4 * 8 + 4];
    Vec3::new(r, g, b)
}

const GREEN: [f32; 4] = [0.2, 0.6, 0.1, 1.0];

fn close(found: Vec3, expected: Vec3, what: &str) {
    assert!((found - expected).abs().max_element() < 0.003, "{what}: {found}, not {expected}");
}

#[test]
fn a_leaf_glows_against_the_sun() {
    let green = Vec3::new(GREEN[0], GREEN[1], GREEN[2]);
    let translucent = ("translucentBsdf", "BSDF", "Surface", json!({ "Color": GREEN }));
    let matt = ("diffuseBsdf", "BSDF", "Surface", json!({ "Color": GREEN }));
    let shown = |mut shader: (&'static str, &'static str, &'static str, Value)| {
        shader.2 = "Shader";
        [("emission", "Emission", "Surface", json!({ "Strength": 1.0 })), ("shaderToRgb", "Color", "Color", json!({})), shader]
    };
    let (behind, before) = (Vec3::new(0.0, 0.6, -0.8), Vec3::new(0.0, 0.6, 0.8));
    // Two watts a square metre at a slant of 0.8, spread evenly over the half space.
    let full = green * 2.0 * 0.8 / PI;
    for (leaf, paint) in [(&[translucent.clone()][..], &[matt.clone()][..]), (&shown(translucent.clone())[..], &shown(matt.clone())[..])] {
        close(seen(leaf, behind, 0.0, false), full, "a leaf against the sun");
        close(seen(leaf, before, 0.0, false), Vec3::ZERO, "a leaf in the sun");
        close(seen(paint, before, 0.0, false), full, "paint in the sun");
        close(seen(paint, behind, 0.0, false), Vec3::ZERO, "paint against the sun");
        close(seen(leaf, behind, 0.0, true), Vec3::ZERO, "a leaf in the shadow of a board");
        close(seen(leaf, behind, 0.5, true), green * 0.5, "the light of the sky alone");
    }
}
