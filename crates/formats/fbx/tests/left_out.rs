//! What an FBX file holds that its objects do not show is said: the materials of faces and lines beyond
//! the first, and pictures the file only names or that cannot be read.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_fbx::node::{self, Node, Prop};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Image, Mesh, ObjectData, Scene};

/// A picture of two by two brown pixels.
#[rustfmt::skip]
const GRAIN: [u8; 79] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02,
    0x08, 0x02, 0x00, 0x00, 0x00, 0xfd, 0xd4, 0x9a, 0x73, 0x00, 0x00, 0x00, 0x16, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xe8, 0x8e, 0xd2, 0x5e,
    0x90, 0x67, 0xc3, 0x50, 0xe5, 0xa3, 0x34, 0x31, 0xc9, 0x04, 0x00, 0x20, 0xb7, 0x04, 0x6a, 0x1d, 0xe9, 0x9c, 0x24, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A chair of two faces with a picture on its wood, and a table of steel.
fn file() -> Vec<Node> {
    let mut scene = Scene::empty();
    let grain = Image::new("grain.png", GRAIN.to_vec()).unwrap();
    assert!(kition_scene_model::pixels::decode_rgba8(&grain).is_some_and(|(width, height, _)| (width, height) == (2, 2)), "a whole picture");
    let picture = scene.add_image(grain);
    let positions = vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y];
    for (name, material, faces) in [("Chair", "Wood", vec![vec![0, 1, 2], vec![0, 2, 3]]), ("Table", "Steel", vec![vec![0, 1, 2, 3]])] {
        let object = scene.add_object(name, ObjectData::mesh(Mesh { positions: positions.clone(), faces, ..Mesh::default() }));
        let id = scene.add_material(material);
        if material == "Wood" {
            scene.material_mut(id).unwrap().base_color_texture = Some(picture.clone());
        }
        scene.object_mut(object).unwrap().material = Some(id);
    }
    node::parse(&kition_scene_fbx::write(&scene, None).unwrap()).unwrap().0
}

fn section<'a>(nodes: &'a mut [Node], name: &str) -> &'a mut Vec<Node> {
    &mut nodes.iter_mut().find(|node| node.name == name).unwrap().children
}

fn id(nodes: &mut [Node], kind: &str, name: &str) -> i64 {
    let start = format!("{name}\u{0}");
    let node = section(nodes, "Objects").iter().find(|node| node.name == kind && node.prop(1).and_then(Prop::as_str).unwrap().starts_with(&start));
    node.unwrap().prop(0).and_then(Prop::as_i64).unwrap()
}

fn said(nodes: &[Node]) -> Option<String> {
    kition_scene_fbx::read(&node::write_binary(nodes)).unwrap().left_out.said()
}

#[test]
fn the_materials_of_faces_beyond_the_first_are_said() {
    let mut nodes = file();
    let (steel, chair) = (id(&mut nodes, "Material", "Steel"), id(&mut nodes, "Model", "Chair"));
    section(&mut nodes, "Connections").push(Node::new("C", vec![Prop::String("OO".into()), Prop::I64(steel), Prop::I64(chair)]));
    assert_eq!(said(&nodes), None, "the chair has the second material, and no face of it");
    for geometry in section(&mut nodes, "Objects").iter_mut().filter(|node| node.name == "Geometry") {
        let corners = geometry.child("PolygonVertexIndex").and_then(|node| node.prop(0)).and_then(Prop::as_i64s).unwrap();
        if corners.len() != 6 {
            continue;
        }
        let element = geometry.children.iter_mut().find(|node| node.name == "LayerElementMaterial").unwrap();
        for child in &mut element.children {
            match child.name.as_str() {
                "MappingInformationType" => child.props = vec![Prop::String("ByPolygon".into())],
                "Materials" => child.props = vec![Prop::I32Array(vec![0, 1])],
                _ => {}
            }
        }
    }
    assert_eq!(
        said(&nodes).unwrap(),
        "An object here has one material, so all its faces show the same: Chair shows Wood, not Steel. To keep them, give the faces of each material \
         an object of their own in the file."
    );
}

/// A line is a polygon of two corners. Its material counts for the edge it comes in as, not for a
/// face, and a polygon whose corners repeat comes in as neither.
#[test]
fn the_material_of_a_line_is_said() {
    // The chair's corners, the last of a polygon as its complement, and the material of each polygon.
    let chair = |corners: &[i32], slots: &[i32]| {
        let mut nodes = file();
        let (steel, chair) = (id(&mut nodes, "Material", "Steel"), id(&mut nodes, "Model", "Chair"));
        section(&mut nodes, "Connections").push(Node::new("C", vec![Prop::String("OO".into()), Prop::I64(steel), Prop::I64(chair)]));
        let is_chair = |node: &&mut Node| node.name == "Geometry" && node.prop(1).and_then(Prop::as_str).unwrap().starts_with("Chair");
        let geometry = section(&mut nodes, "Objects").iter_mut().find(is_chair).unwrap();
        for child in &mut geometry.children {
            match child.name.as_str() {
                "PolygonVertexIndex" => child.props = vec![Prop::I32Array(corners.to_vec())],
                "LayerElementMaterial" => {
                    for child in &mut child.children {
                        match child.name.as_str() {
                            "MappingInformationType" => child.props = vec![Prop::String("ByPolygon".into())],
                            "Materials" => child.props = vec![Prop::I32Array(slots.to_vec())],
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        said(&nodes)
    };
    let sentence = |so: &str, parts: &str| {
        Some(format!(
            "An object here has one material, so {so}: Chair shows Wood, not Steel. To keep them, give the {parts} of each material an object of \
             their own in the file."
        ))
    };
    assert_eq!(chair(&[0, 1, !2, 0, !3], &[0, 1]), sentence("its edges without a face show that of its faces", "edges"));
    assert_eq!(chair(&[0, 1, !2, 0, 2, !3, 0, !3], &[0, 1, 1]), sentence("all its faces and edges show the same", "faces and edges"));
    assert_eq!(chair(&[0, !1, 2, !3], &[0, 1]), sentence("all its edges show the same", "edges"));
    assert_eq!(chair(&[0, 1, !2, 0, !3], &[0, 0]), None);
    assert_eq!(chair(&[0, 1, !2, 3, !3], &[0, 1]), None, "a line without a length");
    assert_eq!(chair(&[0, 1, !2, 0, 3, !3], &[0, 1]), None, "a face without an area");
}

#[test]
fn a_picture_the_file_does_not_hold_is_said() {
    for (content, why) in
        [(None, "it is not in the file"), (Some(Vec::new()), "it is not in the file"), (Some(b"GIF89a".to_vec()), "it is not a PNG or JPEG picture")]
    {
        let mut nodes = file();
        let video = section(&mut nodes, "Objects").iter_mut().find(|node| node.name == "Video").unwrap();
        video.children.retain(|child| child.name != "Content");
        video.children.extend(content.map(|bytes| Node::new("Content", vec![Prop::Raw(bytes)])));
        assert_eq!(said(&nodes).unwrap(), format!("Pictures left out, so what they cover shows its plain colour: grain.png ({why})."));
    }
}
