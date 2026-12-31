//! Fast renders draw strands (fur, hair, grass) as ribbons turned to the camera: they cover what
//! rods as thick would, are lit like them, and cast their shadow.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec3, Vec4};
use kition_scene_model::strands::STRAND;
use kition_scene_model::vertex_data::VertexAttribute;
use kition_scene_model::{Camera, Fill, Id, Light, LightKind, Mesh, ObjectData, Primitive, Scene};
use kition_scene_raster::cache::MeshCache;
use kition_scene_raster::{Canvas, RenderOptions, render_camera_passes};

const SIZE: u32 = 128;

/// A floor in the sun, seen from in front and above.
fn stage() -> (Scene, Id) {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 0.05, ..Camera::default() }));
    let eye = scene.object_mut(camera).unwrap();
    (eye.location, eye.rotation) = (Vec3::new(0.0, -5.0, 3.0), Vec3::new(65.0, 0.0, 0.0));
    scene.camera = Some(camera);
    (scene.render.width, scene.render.height) = (SIZE, SIZE);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(35.0, 30.0, 0.0);
    scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    let matt = scene.add_material("Matt");
    let material = scene.material_mut(matt).unwrap();
    (material.base_color, material.roughness, material.ior) = ([0.8, 0.3, 0.2, 1.0], 1.0, 1.0);
    (scene, matt)
}

/// Upright stakes a metre high at these places along X, as strands or as cylinders.
fn stakes(along: &[f32], radius: f32, strands: bool) -> (Scene, Vec<Id>) {
    let (mut scene, matt) = stage();
    let mut meshes = Vec::new();
    if strands {
        let mut mesh = Mesh::default();
        let mut values = Vec::new();
        for x in along {
            let first = mesh.positions.len() as u32;
            mesh.positions.extend((0..=4u8).map(|step| Vec3::new(*x, 0.0, f32::from(step) / 4.0)));
            values.extend((0..=4u8).map(|step| Vec4::new(f32::from(step) / 4.0, 1.0, 0.5, radius)));
            mesh.loose_edges.extend((0..4).map(|step| [first + step, first + step + 1]));
        }
        mesh.attributes.push(VertexAttribute { name: STRAND.into(), values });
        meshes.push((mesh, Vec3::ZERO));
    } else {
        for x in along {
            let mut mesh = Primitive::Cylinder { vertices: 48, radius, depth: 1.0, fill: Fill::Ngon }.build().unwrap();
            (mesh.smooth, mesh.smooth_angle) = (true, Some(30.0));
            meshes.push((mesh, Vec3::new(*x, 0.0, 0.5)));
        }
    }
    let mut ids = Vec::new();
    for (mesh, at) in meshes {
        let id = scene.add_object("Stake", ObjectData::mesh(mesh));
        let object = scene.object_mut(id).unwrap();
        (object.location, object.material) = (at, Some(matt));
        ids.push(id);
    }
    (scene, ids)
}

fn draw(scene: &Scene) -> Canvas {
    render_camera_passes(scene, &RenderOptions { samples: 2, ambient_occlusion: false, shadows: true }, &mut MeshCache::new()).unwrap()
}

/// How many pixels show one of these objects, and how bright those are on the average.
fn covered(canvas: &Canvas, ids: &[Id]) -> (f32, f32) {
    let shown: Vec<f32> = canvas.color.iter().zip(&canvas.object).filter(|(_, object)| ids.contains(object)).map(|(color, _)| color[0]).collect();
    (shown.len() as f32, shown.iter().sum::<f32>() / shown.len().max(1) as f32)
}

#[test]
fn strands_cover_and_shade_what_rods_as_thick_do() {
    let along = [-1.0, -0.4, 0.1, 0.8];
    let ((strands, stakes_of_one), (rods, stakes_of_four)) = (stakes(&along, 0.05, true), stakes(&along, 0.05, false));
    let (strands, rods) = (draw(&strands), draw(&rods));
    let ((many, bright), (rod_many, rod_bright)) = (covered(&strands, &stakes_of_one), covered(&rods, &stakes_of_four));
    assert!(rod_many > 200.0, "{rod_many}");
    assert!((many / rod_many - 1.0).abs() < 0.12, "{many} pixels, not {rod_many}");
    assert!((bright / rod_bright - 1.0).abs() < 0.25, "{bright}, not {rod_bright}");
    // The floor is dark where a stake keeps the sun from it, and as much of it is.
    let bare = draw(&stage().0);
    let floor = |canvas: &Canvas, ids: &[Id]| {
        let dark = |(at, color): &(usize, &[f32; 4])| !ids.contains(&canvas.object[*at]) && color[1] < 0.6 * bare.color[*at][1];
        canvas.color.iter().enumerate().filter(dark).count() as f32
    };
    let (dark, rod_dark) = (floor(&strands, &stakes_of_one), floor(&rods, &stakes_of_four));
    assert!(rod_dark > 100.0 && (dark / rod_dark - 1.0).abs() < 0.2, "{dark} dark pixels, not {rod_dark}");
}

#[test]
fn a_scene_of_strands_alone_has_them_in_the_picture() {
    let (mut scene, ids) = stakes(&[0.0], 0.1, true);
    let floor = scene.object_named("Floor").unwrap().id;
    scene.objects.retain(|object| object.id != floor);
    assert!(covered(&draw(&scene), &ids).0 > 100.0);
}
