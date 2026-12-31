//! Strands (fur, hair) are traced as round fibres: one looks as a rod of the same thickness does, and
//! many together look alike whether they are one mesh in many places or a mesh for each.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_scene_model::glam::{Mat4, Quat, Vec3, Vec4};
use kition_scene_model::placements::Placements;
use kition_scene_model::primitives::Fill;
use kition_scene_model::strands::STRAND;
use kition_scene_model::vertex_data::VertexAttribute;
use kition_scene_model::{Camera, Id, Light, LightKind, Mesh, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

const SIZE: usize = 48;

/// A sun from the upper left and a dim sky, seen from in front in a frame a metre wide.
fn stage() -> (Scene, Id) {
    let mut scene = Scene::empty();
    scene.world.strength = 0.4;
    (scene.render.width, scene.render.height) = (SIZE as u32, SIZE as u32);
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 1.0, ..Camera::default() }));
    let eye = scene.object_mut(camera).unwrap();
    (eye.location, eye.rotation) = (Vec3::new(0.0, -5.0, 0.0), Vec3::new(90.0, 0.0, 0.0));
    scene.camera = Some(camera);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(50.0, -20.0, 0.0);
    let matt = scene.add_material("Matt");
    let material = scene.material_mut(matt).unwrap();
    (material.base_color, material.roughness, material.ior) = ([0.8, 0.5, 0.3, 1.0], 1.0, 1.0);
    (scene, matt)
}

/// Strands along `paths`, each point with its radius.
fn strands(paths: &[Vec<Vec4>]) -> Mesh {
    let mut mesh = Mesh::default();
    let mut values = Vec::new();
    for path in paths {
        let first = mesh.positions.len() as u32;
        for (step, point) in path.iter().enumerate() {
            mesh.positions.push(point.truncate());
            values.push(Vec4::new(step as f32 / (path.len() - 1) as f32, 1.0, 0.5, point.w));
        }
        mesh.loose_edges.extend((1..path.len() as u32).map(|step| [first + step - 1, first + step]));
    }
    mesh.attributes.push(VertexAttribute { name: STRAND.into(), values });
    mesh
}

fn put(scene: &mut Scene, name: &str, mesh: Mesh, material: Id) -> Id {
    let id = scene.add_object(name, ObjectData::mesh(mesh));
    scene.object_mut(id).unwrap().material = Some(material);
    id
}

fn picture(scene: &Scene, samples: u32) -> Vec<Vec3> {
    let mut tracer = Tracer::new(scene, TraceOptions { samples, bounces: 2, ..Default::default() }).unwrap();
    tracer.finish();
    tracer.linear()
}

#[test]
fn a_strand_looks_as_a_rod_does() {
    let (mut scene, matt) = stage();
    let mut rod = scene.clone();
    let path = (0..=8u8).map(|step| Vec4::new(f32::from(step) / 4.0 - 1.0, 0.0, 0.0, 0.2)).collect();
    put(&mut scene, "Strand", strands(&[path]), matt);
    let mut round = Primitive::Cylinder { radius: 0.2, depth: 2.0, vertices: 96, fill: Fill::default() }.build().unwrap();
    (round.smooth, round.smooth_angle) = (true, Some(30.0));
    let round = put(&mut rod, "Rod", round, matt);
    rod.object_mut(round).unwrap().rotation = Vec3::new(0.0, 90.0, 0.0);
    let (strand, rod) = (picture(&scene, 64), picture(&rod, 64));
    let row = |picture: &[Vec3], y: usize| picture[y * SIZE..(y + 1) * SIZE].iter().sum::<Vec3>() / SIZE as f32;
    // It covers two fifths of the picture; its lit side is several times as bright as the other.
    let (up, down) = (row(&strand, 17).x, row(&strand, 30).x);
    assert!(up > 1.5 * down && down > 0.0, "{up} {down}");
    for y in 0..SIZE {
        let (found, expected) = (row(&strand, y), row(&rod, y));
        assert!((found - expected).abs().max_element() < 0.02 + 0.03 * expected.max_element(), "row {y}: {found}, not {expected}");
    }
}

#[test]
fn a_tuft_in_many_places_looks_as_a_tuft_in_each() {
    let tuft = || {
        let blade = |turn: f32| {
            let side = Quat::from_rotation_y(turn) * Vec3::Z;
            (0..=3u8).map(|step| (side * 0.2 * f32::from(step) / 3.0).extend(0.03 - 0.008 * f32::from(step))).collect::<Vec<_>>()
        };
        strands(&(0..7u8).map(|blade_at| blade(f32::from(blade_at) * 0.3 - 0.9)).collect::<Vec<_>>())
    };
    // Each with its size, how far it is turned about the way the camera looks, and where it is.
    let stands: Vec<(f32, f32, Vec3)> = (0..9u8)
        .map(|at| {
            let (x, z) = (f32::from(at % 3) - 1.0, f32::from(at / 3) - 1.0);
            (0.6 + 0.1 * f32::from(at), x + z, Vec3::new(0.3 * x, 0.1 * x, 0.3 * z - 0.05))
        })
        .collect();
    let places =
        stands.iter().map(|(size, turn, at)| Mat4::from_scale_rotation_translation(Vec3::splat(*size), Quat::from_rotation_y(*turn), *at)).collect();
    let (mut together, matt) = stage();
    let mut apart = together.clone();
    let one = put(&mut together, "Tufts", tuft(), matt);
    together.object_mut(one).unwrap().placed = Some(Arc::new(Placements { places, values: Vec::new() }));
    for (size, turn, at) in stands {
        let id = put(&mut apart, "Tuft", tuft(), matt);
        let object = apart.object_mut(id).unwrap();
        (object.location, object.rotation, object.scale) = (at, Vec3::Y * turn.to_degrees(), Vec3::splat(size));
    }
    let (together, apart) = (picture(&together, 64), picture(&apart, 64));
    let light = |picture: &[Vec3]| picture.iter().map(|pixel| pixel.x).sum::<f32>() / picture.len() as f32;
    assert!((light(&together) / light(&apart) - 1.0).abs() < 0.01, "{} {}", light(&together), light(&apart));
    let off = together.iter().zip(&apart).map(|(a, b)| (a - b).abs().max_element()).sum::<f32>() / together.len() as f32;
    assert!(off < 0.02, "{off}");
}

#[test]
fn strands_of_a_stretched_object_are_traced_as_wide_as_they_are() {
    // A strand that goes across the picture, on an object pulled up to three times its height.
    let (mut scene, matt) = stage();
    let path = (0..=4u8).map(|step| Vec4::new(f32::from(step) / 2.0 - 1.0, 0.0, 0.0, 0.1)).collect();
    let strand = put(&mut scene, "Strand", strands(&[path]), matt);
    let covered = |scene: &Scene| {
        let picture = picture(scene, 16);
        let sky = picture[SIZE / 2];
        (0..SIZE).filter(|y| (picture[y * SIZE + SIZE / 2] - sky).abs().max_element() > 0.02).count()
    };
    let round = covered(&scene);
    assert!((8..=11).contains(&round), "a fifth of the rows, and not {round}");
    scene.object_mut(strand).unwrap().scale = Vec3::new(1.0, 1.0, 3.0);
    let tall = covered(&scene);
    assert!((27..=31).contains(&tall), "three fifths of the rows, and not {tall}");
}
