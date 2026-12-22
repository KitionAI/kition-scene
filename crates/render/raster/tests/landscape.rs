//! A landscape's sky, clouds and rivers in the fast camera's picture.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::scene::Procedural;
use kition_scene_model::{Camera, Id, Light, LightKind, Mesh, ObjectData, Primitive, Scene};
use kition_scene_raster::{Canvas, MeshCache, NONE, RenderOptions, render_camera_passes, render_camera_with};

/// A landscape seen by a camera at `eye`, turned by `rotation`.
fn landscape(eye: Vec3, rotation: Vec3) -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera::default()));
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (eye, rotation);
    scene.camera = Some(camera);
    scene.world.color = Vec3::splat(0.2);
    scene.world.strength = 1.0;
    (scene.render.width, scene.render.height) = (192, 108);
    scene.render.landscape = true;
    scene
}

/// Looking along +Y.
const AHEAD: Vec3 = Vec3::new(90.0, 0.0, 0.0);

fn put(scene: &mut Scene, name: &str, mesh: Mesh, procedural: Procedural, color: [f32; 4]) -> Id {
    let material = scene.add_material(name);
    let finish = scene.material_mut(material).unwrap();
    (finish.procedural, finish.base_color, finish.roughness) = (procedural, color, 1.0);
    let id = scene.add_object(name, ObjectData::Mesh(mesh));
    scene.object_mut(id).unwrap().material = Some(material);
    id
}

fn picture(scene: &Scene, samples: u32, shadows: bool) -> Canvas {
    render_camera_with(scene, &RenderOptions { samples, shadows, ambient_occlusion: false }).unwrap()
}

fn at(canvas: &Canvas, x: u32, y: u32) -> Vec3 {
    let [r, g, b, _] = canvas.pixel(x, y).unwrap();
    Vec3::new(r, g, b)
}

#[test]
fn an_edge_against_the_landscape_sky_mixes_with_that_sky() {
    // The camera is rolled, so the block's sides cross the pixels at a slant.
    let mut scene = landscape(Vec3::new(0.0, -8.0, 0.0), Vec3::new(90.0, 11.0, 0.0));
    let sky = picture(&scene, 4, false);
    let block = put(&mut scene, "Block", Primitive::Cube { size: 2.0 }.build().unwrap(), Procedural::None, [0.0, 0.0, 0.0, 1.0]);
    // Nothing of the world's own colour may show at the edge.
    scene.world.color = Vec3::new(4.0, 0.0, 0.0);
    let canvas = picture(&scene, 4, false);
    let (mut rows, mut mixed) = (0, 0);
    for y in 35..73 {
        let row: Vec<_> = (0..192).filter(|x| canvas.object[(y * 192 + x) as usize] == block).collect();
        let (Some(&first), Some(&last)) = (row.first(), row.last()) else { continue };
        for (edge, outside, inside) in [(first, -1, 1), (last, 1, -1)] {
            rows += 1;
            let blue = |x: i32| at(&canvas, x as u32, y).z;
            let (far, near) = (blue(edge as i32 + 4 * outside), blue(edge as i32 + 4 * inside));
            assert!(far > near + 0.2, "row {y}: sky {far}, block {near}");
            // One pixel of the edge lies between the two: part sky, part block.
            mixed += i32::from((-1..=1).any(|step| {
                let part = (blue(edge as i32 + step) - near) / (far - near);
                (0.12..0.88).contains(&part)
            }));
            let beyond = edge as i32 + 2 * outside;
            assert!(at(&canvas, beyond as u32, y).distance(at(&sky, beyond as u32, y)) < 1e-4, "the sky beyond the edge is untouched");
        }
    }
    assert!(rows > 60, "{rows} edges");
    // At this slant about three rows in four cross their pixel well away from its sides.
    assert!(mixed * 10 > rows * 7, "{mixed} of {rows} edges are smooth");
    assert!(canvas.color.iter().all(|pixel| pixel[3] == 1.0), "the sky fills the picture");
}

#[test]
fn a_scene_with_clouds_of_its_own_has_a_clear_sky() {
    let mut scene = landscape(Vec3::ZERO, Vec3::new(110.0, 0.0, 0.0));
    let painted = picture(&scene, 1, false);
    scene.go_to_frame(200.0);
    assert_ne!(painted.color, picture(&scene, 1, false).color, "painted clouds drift");
    // The cloud stands behind the camera.
    let cloud = put(&mut scene, "Cloud", Primitive::Cube { size: 40.0 }.build().unwrap(), Procedural::Cloud, [1.0; 4]);
    scene.object_mut(cloud).unwrap().location = Vec3::new(0.0, -900.0, 200.0);
    let clear = picture(&scene, 1, false);
    assert!(clear.object.iter().all(|id| *id == NONE));
    scene.go_to_frame(1.0);
    assert_eq!(clear.color, picture(&scene, 1, false).color, "nothing moves in a clear sky");
    // It deepens evenly from the horizon up, with no patches along a row.
    for y in 1..108 {
        assert!(at(&clear, 96, y).y >= at(&clear, 96, y - 1).y - 1e-4, "row {y}");
        assert!(at(&clear, 90, y).distance(at(&clear, 102, y)) < 0.01, "row {y}");
    }
    scene.object_mut(cloud).unwrap().hidden = true;
    assert_eq!(painted.color, picture(&scene, 1, false).color, "without it the painted clouds are back");
}

#[test]
fn a_cloud_keeps_its_colour_however_far_away_it_is() {
    let seen = |procedural, distance: f32| {
        let mut scene = landscape(Vec3::ZERO, Vec3::new(105.0, 0.0, 0.0));
        let ahead = Vec3::new(0.0, 15f32.to_radians().cos(), 15f32.to_radians().sin());
        let id = put(&mut scene, "Bank", Primitive::Plane { size: 1.0 }.build().unwrap(), procedural, [0.8, 0.8, 0.8, 1.0]);
        let object = scene.object_mut(id).unwrap();
        (object.location, object.rotation, object.scale) = (ahead * distance, Vec3::new(105.0, 0.0, 0.0), Vec3::splat(distance * 0.3));
        let camera = scene.camera.unwrap();
        if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
            camera.clip_end = 10_000.0;
        }
        let canvas = picture(&scene, 1, false);
        assert_eq!(canvas.object[54 * 192 + 96], id);
        at(&canvas, 96, 54)
    };
    assert!(seen(Procedural::None, 300.0).distance(seen(Procedural::None, 3000.0)) > 0.1, "land pales with distance");
    assert!(seen(Procedural::Cloud, 300.0).distance(seen(Procedural::Cloud, 3000.0)) < 1e-3, "a cloud does not");
}

#[test]
fn a_cloud_has_no_dark_line_beside_what_stands_before_it() {
    let beside = |procedural| {
        let mut scene = landscape(Vec3::ZERO, Vec3::new(105.0, 0.0, 0.0));
        let up = Vec3::new(105.0, 0.0, 0.0);
        let ahead = Vec3::new(0.0, 15f32.to_radians().cos(), 15f32.to_radians().sin());
        let bank = put(&mut scene, "Bank", Primitive::Plane { size: 40.0 }.build().unwrap(), procedural, [0.8, 0.8, 0.8, 1.0]);
        let object = scene.object_mut(bank).unwrap();
        (object.location, object.rotation) = (ahead * 40.0, up);
        let post = put(&mut scene, "Post", Primitive::Plane { size: 2.0 }.build().unwrap(), Procedural::None, [0.1, 0.1, 0.1, 1.0]);
        let object = scene.object_mut(post).unwrap();
        (object.location, object.rotation) = (ahead * 38.0, up);
        let canvas = picture(&scene, 1, false);
        let edge = (96..192).find(|x| canvas.object[(54 * 192 + x) as usize] == bank).unwrap();
        at(&canvas, edge, 54).y / at(&canvas, edge + 8, 54).y
    };
    assert!(beside(Procedural::None) < 0.97, "on land the ground beside a post is darker: {}", beside(Procedural::None));
    assert!((beside(Procedural::Cloud) - 1.0).abs() < 0.01, "a cloud is not: {}", beside(Procedural::Cloud));
}

#[test]
fn a_cloud_throws_no_shadow_on_the_land() {
    let mut scene = landscape(Vec3::new(0.0, -10.0, 4.0), Vec3::new(70.0, 0.0, 0.0));
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(10.0, 0.0, 0.0);
    put(&mut scene, "Land", Primitive::Plane { size: 40.0 }.build().unwrap(), Procedural::None, [0.5, 0.5, 0.5, 1.0]);
    let cover = put(&mut scene, "Cover", Primitive::Cube { size: 1.0 }.build().unwrap(), Procedural::Cloud, [1.0; 4]);
    let object = scene.object_mut(cover).unwrap();
    (object.location, object.scale) = (Vec3::new(0.0, 0.0, 60.0), Vec3::new(80.0, 80.0, 2.0));
    let under = at(&picture(&scene, 1, true), 96, 70);
    scene.object_mut(cover).unwrap().casts_shadow = false;
    assert_eq!(under, at(&picture(&scene, 1, true), 96, 70));
    // The same slab of anything else does.
    let object = scene.object_mut(cover).unwrap();
    object.casts_shadow = true;
    let material = object.material.unwrap();
    scene.material_mut(material).unwrap().procedural = Procedural::None;
    assert!(at(&picture(&scene, 1, true), 96, 70).y < under.y * 0.7);
}

/// A river 24 m wide and 48 m long, running along Y. Its texture coordinates are metres across from
/// the middle and metres up the river, times `unit`.
fn river(unit: f32) -> Mesh {
    let mut mesh = Primitive::Plane { size: 1.0 }.build().unwrap();
    for position in &mut mesh.positions {
        *position *= Vec3::new(24.0, 48.0, 1.0);
    }
    mesh.uvs = mesh.faces.iter().map(|face| face.iter().map(|&corner| mesh.positions[corner as usize].truncate() * unit).collect()).collect();
    mesh
}

/// The river from above, both turned about Z by `turn` degrees.
fn from_above(mesh: Mesh, turn: f32) -> Canvas {
    let mut scene = landscape(Vec3::Z * 60.0, Vec3::new(0.0, 0.0, turn));
    let id = put(&mut scene, "River", mesh, Procedural::River, [0.1, 0.3, 0.4, 1.0]);
    scene.object_mut(id).unwrap().rotation.z = turn;
    let canvas = picture(&scene, 1, false);
    assert_eq!(canvas.object[54 * 192 + 96], id);
    canvas
}

fn difference(a: &Canvas, b: &Canvas) -> f32 {
    let sum: f32 = a.color.iter().zip(&b.color).map(|(a, b)| (a[1] - b[1]).abs()).sum();
    sum / a.color.len() as f32
}

#[test]
fn a_river_with_texture_coordinates_in_metres_flows_along_them() {
    let north = from_above(river(1.0), 0.0);
    let east = from_above(river(1.0), 90.0);
    assert!(difference(&north, &east) < 0.004, "the current turns with the river: {}", difference(&north, &east));
    // Ordinary coordinates, which run from 0 to 1 over the mesh, say nothing about the course.
    let north = from_above(river(1.0 / 48.0), 0.0);
    let east = from_above(river(1.0 / 48.0), 90.0);
    assert!(difference(&north, &east) > 0.01, "without a course it flows along Y: {}", difference(&north, &east));
}

#[test]
fn a_large_scene_is_still_reflected() {
    // A mirror ahead, and behind the camera a red wall of more than half a million triangles.
    let mut scene = landscape(Vec3::ZERO, AHEAD);
    scene.render.landscape = false;
    scene.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    let mirror = put(&mut scene, "Mirror", Primitive::Plane { size: 8.0 }.build().unwrap(), Procedural::None, [1.0; 4]);
    let object = scene.object_mut(mirror).unwrap();
    (object.location, object.rotation) = (Vec3::Y * 5.0, AHEAD);
    let silver = object.material.unwrap();
    let finish = scene.material_mut(silver).unwrap();
    (finish.metallic, finish.roughness) = (1.0, 0.03);
    let wall = put(
        &mut scene,
        "Wall",
        Primitive::Grid { size: 30.0, x_subdivisions: 520, y_subdivisions: 520 }.build().unwrap(),
        Procedural::None,
        [0.0, 0.0, 0.0, 1.0],
    );
    let object = scene.object_mut(wall).unwrap();
    (object.location, object.rotation) = (Vec3::Y * -5.0, AHEAD);
    let red = object.material.unwrap();
    let finish = scene.material_mut(red).unwrap();
    (finish.emission, finish.emission_strength) = (Vec3::X * 2.0, 1.0);
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    let seen = at(&render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap(), 96, 54);
    assert!(seen.x > 1.5 && seen.y < 0.3, "{seen}");
}
