//! Things in many places, hair, walls, and what a lens and a sun have, read from a small file made
//! for this test (cut down to the blocks the reader looks at).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::color::{ColorManagement, Look, ViewTransform};
use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::NodeGroup;
use kition_scene_model::placements::realize;
use kition_scene_model::strands::STRAND;
use kition_scene_model::{Object, ObjectData, Scene};
use serde_json::{Value, json};

fn scene() -> Scene {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/many-places.blend")).unwrap();
    let mut scene = Scene::empty();
    let file = kition_scene_blend::read(&bytes).unwrap();
    assert_eq!(file.imported.left_out.said(), None);
    kition_scene_blend::place(&mut scene, file).unwrap();
    scene
}

fn named<'a>(scene: &'a Scene, name: &str) -> &'a Object {
    scene.object_named(name).unwrap()
}

/// The nodes of an object's material.
fn nodes<'a>(scene: &'a Scene, name: &str) -> &'a NodeGroup {
    let material = scene.material(named(scene, name).material.unwrap()).unwrap();
    scene.node_group(material.shader.unwrap()).unwrap()
}

#[test]
fn a_mesh_that_two_objects_have_is_one() {
    let scene = scene();
    let shared = |name: &str| match &named(&scene, name).data {
        ObjectData::Mesh(mesh) => mesh.clone(),
        _ => panic!("{name} is a mesh"),
    };
    assert!(shared("Petal").shares(&shared("Red petal")));
    assert_eq!((named(&scene, "Petal").color, named(&scene, "Red petal").color), ([1.0; 4], [0.75, 0.25, 0.125, 0.5]));
}

#[test]
fn a_node_group_puts_the_things_of_a_collection_on_points() {
    kition_scene_nodes::install();
    let scene = scene();
    let bed = named(&scene, "Bed");
    // As the file's own program places them: which one, where, and how large.
    let expected = [(3, 0.0, 1.0), (3, 30.0, 4.0), (4, 10.0, 2.0), (4, 20.0, 3.0)];
    let mesh = bed.evaluated_mesh(&scene).unwrap();
    let mut found: Vec<(usize, f32, f32)> = mesh
        .faces
        .iter()
        .map(|face| {
            let [first, second] = [face[0], face[1]].map(|corner| mesh.positions[corner as usize]);
            assert!(first.y.abs() < 1e-5 && first.z.abs() < 1e-5, "{first}");
            (face.len(), first.x, first.distance(second))
        })
        .collect();
    found.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
    assert_eq!(found, expected);
    // Few faces of the object's own material: a picture has them as one mesh too.
    let made = realize(&scene, None, None).unwrap();
    assert!(!made.owners.values().any(|owner| *owner == bed.id));
}

#[test]
fn a_node_that_names_an_object_of_two_materials_gives_all_of_it() {
    kition_scene_nodes::install();
    let scene = scene();
    let posts = named(&scene, "Posts");
    let mesh = posts.evaluated_mesh(&scene).unwrap();
    // On each post a triangle and a square, twice as large as they are drawn: the flag is.
    let mut found: Vec<(usize, f32, f32)> = mesh
        .faces
        .iter()
        .map(|face| {
            let [first, second] = [face[0], face[1]].map(|corner| mesh.positions[corner as usize]);
            (face.len(), first.x, first.distance(second))
        })
        .collect();
    found.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
    assert_eq!(found, [(3, 0.0, 2.0), (3, 10.0, 2.0), (4, 0.0, 2.0), (4, 10.0, 2.0)]);
    // In a picture each part wears its own.
    let made = realize(&scene, None, None).unwrap();
    let parts = made.scene.objects.iter().filter(|object| made.owners.get(&object.id) == Some(&posts.id));
    let mut worn: Vec<(usize, &str)> = parts
        .map(|part| {
            let mesh = part.mesh().unwrap();
            assert_eq!((mesh.faces.len(), part.placed.as_ref().unwrap().places.len()), (1, 2));
            (mesh.faces[0].len(), made.scene.material(part.material.unwrap()).unwrap().name.as_str())
        })
        .collect();
    worn.sort_unstable();
    assert_eq!(worn, [(3, "Cloth"), (4, "Edge")]);
}

#[test]
fn hair_stays_strands_with_what_each_has_along_it() {
    let scene = scene();
    let mesh = named(&scene, "Lock").mesh().unwrap();
    assert!(mesh.faces.is_empty() && !mesh.loose_edges.is_empty());
    let strand = &mesh.attributes.iter().find(|attribute| attribute.name == STRAND).unwrap().values;
    assert_eq!(strand.len(), mesh.positions.len());
    let ends = |x: f32| {
        let own: Vec<usize> = (0..mesh.positions.len()).filter(|index| (mesh.positions[*index].x - x).abs() < 0.1).collect();
        let at = |index: usize| (mesh.positions[index], strand[index]);
        (at(own[0]), at(own[own.len() - 1]))
    };
    for x in [0.0, 1.0] {
        let ((root, first), (tip, last)) = ends(x);
        assert!(root.distance(Vec3::new(x, 0.0, 0.0)) < 1e-5 && tip.distance(Vec3::new(x, 0.0, 2.0)) < 1e-5, "{root} {tip}");
        // How far along, how long, and how thick.
        assert_eq!([first.x, last.x], [0.0, 1.0]);
        assert!((first.y - 2.0).abs() < 1e-3 && (last.y - 2.0).abs() < 1e-3, "{first}");
        assert!((first.w - 0.03125).abs() < 1e-6 && (last.w - 0.03125 / 3.0).abs() < 1e-6, "{first} {last}");
        assert_eq!(first.z, last.z);
    }
    assert_ne!(ends(0.0).0.1.z, ends(1.0).0.1.z);
    let hair = nodes(&scene, "Lock").nodes.iter().find(|node| node.kind == "principledHairBsdf").unwrap();
    assert_eq!((&hair.values["parametrization"], &hair.values["Melanin"]), (&json!("melanin"), &json!(0.75)));
}

#[test]
fn walls_and_what_ray_sees_them_come_in() {
    let scene = scene();
    let wall = nodes(&scene, "Wall");
    let value = |kind: &str, socket: &str| -> Vec<Value> {
        wall.nodes.iter().filter(|node| node.kind == kind).filter_map(|node| node.values.get(socket).cloned()).collect()
    };
    let bricks = ["Offset", "Offset Rows", "Squash", "Squash Rows", "Mortar Size"].map(|socket| value("brickTexture", socket)[0].clone());
    assert_eq!(bricks, [json!(0.25), json!(3), json!(0.75), json!(4), json!(0.0625)]);
    let mut projections = value("imageTexture", "projection");
    projections.sort_by_key(Value::to_string);
    assert_eq!(projections, [json!("box"), json!("equirectangular")]);
    assert!(value("imageTexture", "Blend").contains(&json!(0.375)));
    let path = wall.nodes.iter().find(|node| node.kind == "lightPath").unwrap().id;
    assert!(wall.links.iter().any(|link| link.from == path && link.from_socket == "Is Camera Ray"));
}

#[test]
fn a_lens_has_its_depth_and_a_sun_its_width() {
    let scene = scene();
    let ObjectData::Camera(camera) = &named(&scene, "Camera").data else { panic!("a camera") };
    let dof = &camera.dof;
    assert_eq!((dof.enabled, dof.f_stop, dof.focus_distance, dof.blades, dof.ratio), (true, 2.0, 3.0, 6, 1.5));
    assert!((dof.rotation - 0.5f32.to_degrees()).abs() < 1e-4);
    let ObjectData::Light(sun) = &named(&scene, "Sun").data else { panic!("a light") };
    assert!((sun.angle - 0.0625f32.to_degrees()).abs() < 1e-4, "{}", sun.angle);
}

#[test]
fn the_view_of_a_render_comes_in_with_its_look() {
    let expected = ColorManagement { view: ViewTransform::Raw, look: Look::HighContrast, exposure: 0.5 };
    assert_eq!(scene().render.color_management, expected);
}
