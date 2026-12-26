//! What an FBX file holds that its objects do not show is said: the materials of faces beyond the
//! first, and pictures the file only names or that cannot be read.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_fbx::node::{self, Node, Prop};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Image, Mesh, ObjectData, Scene};

/// A chair of two faces with a picture on its wood, and a table of steel.
fn file() -> Vec<Node> {
    let mut scene = Scene::empty();
    let picture = scene.add_image(Image::new("grain.png", b"\x89PNG\r\n\x1a\ngrain".to_vec()).unwrap());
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
