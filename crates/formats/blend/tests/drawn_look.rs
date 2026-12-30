//! What a drawn look is made of, read from a small file made for this test (cut down to the blocks
//! the reader looks at): light turned into tones, two layouts of texture coordinates, a picture
//! brighter than white, an outline, and lamps with and without shadows.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::node_tree::{Node, NodeGroup};
use kition_scene_model::{ModifierKind, Scene, hdr};
use serde_json::json;

fn scene() -> Scene {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/drawn-look.blend")).unwrap();
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    scene
}

fn shader(scene: &Scene) -> &NodeGroup {
    let object = scene.object_named("Sheet").unwrap();
    scene.node_group(scene.material(object.material.unwrap()).unwrap().shader.unwrap()).unwrap()
}

fn only<'a>(group: &'a NodeGroup, kind: &str) -> &'a Node {
    let found: Vec<&Node> = group.nodes.iter().filter(|node| node.kind == kind).collect();
    assert_eq!(found.len(), 1, "{kind}: {:?}", group.nodes);
    found[0]
}

/// The node and output that feed an input of another.
fn feeding<'a>(group: &'a NodeGroup, to: &Node, socket: &str) -> (&'a str, &'a str) {
    let link =
        group.links.iter().find(|link| link.to == to.id && link.to_socket == socket).unwrap_or_else(|| panic!("{socket} of {to:?}: {group:#?}"));
    (group.node(link.from).unwrap().kind.as_str(), link.from_socket.as_str())
}

#[test]
fn the_nodes_that_turn_light_into_tones_come_in() {
    let scene = scene();
    let group = shader(&scene);
    assert_eq!(feeding(group, only(group, "shaderToRgb"), "Shader"), ("diffuseBsdf", "BSDF"));
    assert_eq!(only(group, "mapRange").values["interpolationType"], json!("smoothstep"));
    assert_eq!(feeding(group, only(group, "mixShader"), "Fac"), ("geometryInfo", "Backfacing"));
    let turn = only(group, "vectorTransform");
    assert_eq!(feeding(group, turn, "Vector"), ("geometryInfo", "Normal"));
    let settings = ["transformType", "convertFrom", "convertTo"].map(|name| turn.values.get(name).and_then(|value| value.as_str()));
    assert_eq!((settings[0], settings[2]), (Some("normal"), Some("camera")));
    assert!(matches!(settings[1], None | Some("world")), "{settings:?}");
    assert!(group.links.iter().any(|link| link.from == only(group, "cameraData").id && link.from_socket == "View Z Depth"));
}

#[test]
fn a_layout_beside_the_mesh_s_own_is_kept_when_a_material_reads_it() {
    let scene = scene();
    let mesh = scene.object_named("Sheet").unwrap().mesh().unwrap();
    assert_eq!(mesh.uvs[1], [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
    let flat: Vec<Vec2> = mesh.uv_set("flat").unwrap().concat();
    assert_eq!(flat, (0..8).map(|corner| Vec2::new(corner as f32 / 8.0, 0.5)).collect::<Vec<_>>());
    // One no material reads stays behind.
    assert!(mesh.uv_set("spare").is_none());
    let group = shader(&scene);
    let picture = only(group, "imageTexture");
    assert_eq!(feeding(group, picture, "Vector"), ("attribute", "Vector"));
    assert_eq!(only(group, "attribute").values["Name"], json!("flat"));
    assert_eq!(picture.values["interpolation"], json!("cubic"));
}

#[test]
fn a_packed_picture_brighter_than_white_keeps_its_light() {
    let scene = scene();
    let hash = only(shader(&scene), "imageTexture").values["Image"].as_str().unwrap().to_owned();
    let (width, height, pixels) = hdr::decode(&scene.image(&hash).unwrap().bytes).unwrap();
    assert_eq!((width, height), (4, 2));
    // Rows from the top: green goes up with the picture.
    for (index, found) in pixels.iter().enumerate() {
        let expected = Vec3::new((index % 4) as f32 + 0.5, if index < 4 { 4.0 } else { 0.0 }, 0.25);
        assert!(Vec3::from_array(*found).abs_diff_eq(expected, 0.02), "{found:?}, not {expected}");
    }
}

#[test]
fn an_outline_and_lamps_come_in_as_they_are_set() {
    let scene = scene();
    let ink = scene.object_named("Ink").unwrap();
    // Grown to the outside by a quarter: the outer wall is over the sheet, and turned over it faces it.
    let mesh = ink.evaluated_mesh(&scene).unwrap();
    let walls: Vec<(f32, f32)> =
        mesh.faces.iter().map(|face| (mesh.positions[face[0] as usize].z, mesh.face_normal(face).z)).map(|(z, n)| (z, n.round())).collect();
    assert_eq!(walls.len(), 2, "{walls:?}");
    assert!(walls.contains(&(0.25, -1.0)) && walls.contains(&(0.0, 1.0)), "{walls:?}");
    assert!(ink.modifiers.iter().any(|modifier| matches!(modifier.kind, ModifierKind::Solidify { rim: false, .. })));
    let casts = |name: &str| scene.object_named(name).unwrap().casts_shadow;
    assert_eq!((casts("Fill"), casts("Key")), (false, true));
    // The file is drawn with its rays off: no corner is darker for being one.
    assert!(!scene.render.ambient_occlusion.enabled);
}
