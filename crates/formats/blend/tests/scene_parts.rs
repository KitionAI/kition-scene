//! What a scene is put together from, read from a small file made for this test (cut down to the
//! blocks the reader looks at): a collection that an empty stands for, hair, a thickness with a
//! lining, corner normals, lights and a sky made of nodes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::f32::consts::FRAC_1_SQRT_2;

use kition_scene_model::color::Look;
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{Bounds, Light, LightKind, Mesh, ModifierKind, Object, ObjectData, Scene, Unseen};

fn scene() -> Scene {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/scene-parts.blend")).unwrap();
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    scene
}

fn mesh(object: &Object) -> &Mesh {
    object.mesh().unwrap()
}

fn light<'a>(scene: &'a Scene, name: &str) -> &'a Light {
    let ObjectData::Light(light) = &scene.object_named(name).unwrap().data else { panic!("{name} is a light") };
    light
}

#[test]
fn what_an_empty_stands_for_is_put_there() {
    let scene = scene();
    // The collection's own cube is in the file for the empty alone.
    let own = scene.object_named("Crate").unwrap();
    assert!(own.hidden);
    let stand = scene.object_named("Stand").unwrap().id;
    let shown: Vec<&Object> = scene.objects.iter().filter(|object| object.parent == Some(stand)).collect();
    assert_eq!(shown.len(), 1);
    assert!(!shown[0].hidden && shown[0].material == own.material);
    assert_eq!(mesh(shown[0]).positions, mesh(own).positions);
    // The cube's corner (1, 0, 0), a quarter turn about its place at (1, 0, 2), from the collection's
    // origin at (1, 0, 0), twice as large, at the empty's (0, 5, 0).
    let at = scene.world_matrix(shown[0].id).unwrap().transform_point3(Vec3::X);
    assert!((at - Vec3::new(0.0, 7.0, 4.0)).length() < 1e-5, "{at}");
}

#[test]
fn hair_is_thin_tubes_as_thick_as_its_points() {
    let scene = scene();
    let tuft = scene.object_named("Tuft").unwrap();
    assert_eq!(scene.material(tuft.material.unwrap()).unwrap().name, "Hair");
    let mesh = mesh(tuft);
    // Two strands apart, from their roots to their tips.
    let Bounds { min: low, max: high } = mesh.bounds(Mat4::IDENTITY);
    assert!((high.z - 1.0).abs() < 0.03 && low.z.abs() < 0.03, "{low} to {high}");
    let strand = |from: f32, to: f32| mesh.positions.iter().filter(move |p| p.x > from && p.x < to).copied();
    assert_eq!(strand(-0.5, 0.5).count() * 2, mesh.positions.len());
    assert_eq!(strand(0.5, 1.5).count() * 2, mesh.positions.len());
    // The root ring reaches a little further than the radius, as its sides cut the circle; the
    // tip is a point.
    let reach =
        |z: f32, y: f32| strand(-0.5, 0.5).filter(|p| (p.z - z).abs() < 0.01).map(|p| Vec3::new(p.x, p.y - y, 0.0).length()).fold(0.0, f32::max);
    assert!((0.02..0.026).contains(&reach(0.0, 0.0)), "{}", reach(0.0, 0.0));
}

#[test]
fn a_shell_wears_another_material_inside_and_on_its_rim() {
    let scene = scene();
    let named = |object: &Object| scene.material(object.material.unwrap()).unwrap().name.clone();
    let shell = scene.object_named("Shell").unwrap();
    let parts: Vec<&Object> = std::iter::once(shell).chain(scene.objects.iter().filter(|object| object.parent == Some(shell.id))).collect();
    let mut sides: Vec<(String, [bool; 3], usize)> = parts
        .iter()
        .map(|object| {
            let ModifierKind::Solidify { outer, inner, rim, .. } = object.modifiers[0].kind else { panic!("a thickness") };
            (named(object), [outer, inner, rim], object.evaluated_mesh(&scene).unwrap().faces.len())
        })
        .collect();
    sides.sort();
    let expected = [("Hem", [false, false, true], 4), ("Lining", [false, true, false], 1), ("Outside", [true, false, false], 1)];
    assert_eq!(sides, expected.map(|(name, sides, faces)| (name.to_owned(), sides, faces)));
}

#[test]
fn corners_keep_the_normals_the_file_gives_them() {
    let scene = scene();
    let close = |name: &str, expected: [[f32; 3]; 8]| {
        let mesh = mesh(scene.object_named(name).unwrap());
        assert!(mesh.has_own_normals());
        let found: Vec<Vec3> = mesh.corner_normals().into_iter().flatten().collect();
        assert_eq!(found.len(), 8);
        for (found, expected) in found.into_iter().zip(expected.map(Vec3::from)) {
            assert!((found - expected).length() < 2e-3, "{name}: {found}, not {expected}");
        }
    };
    // An edge marked sharp splits a smooth mesh.
    let (left, right) = ([-FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2], [FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2]);
    close("Ridge", [left, left, left, left, right, right, right, right]);
    // Normals given corner by corner.
    close(
        "Leaning",
        [
            [-0.6617, 0.147_01, 0.735_22],
            [-0.507_12, 0.168_99, 0.845_14],
            [-0.282_19, 0.188_12, 0.940_73],
            [0.0, 0.196_16, 0.980_57],
            [0.2822, 0.188_17, 0.940_72],
            [0.507_13, 0.169, 0.845_14],
            [0.6617, 0.147_01, 0.735_22],
            [0.762, 0.126_96, 0.635_01],
        ],
    );
}

#[test]
fn lights_keep_their_shape_and_what_sees_them() {
    let scene = scene();
    let beam = light(&scene, "Beam");
    assert_eq!((beam.kind, beam.spot_blend, beam.radius, beam.soft_falloff), (LightKind::Spot, 0.5, 0.25, true));
    assert!(!light(&scene, "Bulb").soft_falloff);
    let disc = light(&scene, "Disc");
    assert_eq!((disc.kind, disc.radius, disc.height, disc.round), (LightKind::Area, 2.0, Some(0.5), true));
    let unseen = Unseen { by_camera: true, by_glossy: true, ..Unseen::default() };
    assert_eq!(scene.object_named("Disc").unwrap().unseen, unseen);
}

#[test]
fn a_sky_made_of_nodes_and_the_look_come_in() {
    let scene = scene();
    let sky = scene.node_group(scene.world.surface.unwrap()).unwrap();
    let kinds = ["textureCoordinate", "separateXyz", "colorRamp"];
    assert!(kinds.iter().all(|kind| sky.nodes.iter().any(|node| node.kind == *kind)), "{:?}", sky.nodes);
    assert_eq!(scene.world.strength, 1.0, "the nodes have the strength in them");
    assert_eq!(scene.render.color_management.look, Look::MediumHighContrast);
}
