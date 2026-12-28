//! A landscape's sky, clouds and rivers in the fast camera's picture.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::scene::Procedural;
use kition_scene_model::{AlphaMode, Camera, Id, Light, LightKind, Mesh, ObjectData, Primitive, Scene};
use kition_scene_raster::{Canvas, MeshCache, NONE, RenderOptions, render_camera_passes, render_camera_with};
use serde_json::json;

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
    let id = scene.add_object(name, ObjectData::mesh(mesh));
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

/// A sun that stands in the direction (cos `down` · sin `side`, -sin `down`, cos `down` · cos `side`).
fn sun(scene: &mut Scene, down: f32, side: f32) -> Id {
    let id = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(id).unwrap().rotation = Vec3::new(down, side, 0.0);
    id
}

/// Falling water `width` across, whose lip stands `height` above its foot and `run` behind it.
fn fall(width: f32, height: f32, run: f32) -> Mesh {
    let mut mesh = Primitive::Grid { size: 1.0, x_subdivisions: 8, y_subdivisions: 40 }.build().unwrap();
    for position in &mut mesh.positions {
        let up = position.y + 0.5;
        *position = Vec3::new(position.x * width, up * run, up * height);
    }
    mesh
}

/// The part of the pixels in a region whose green passes `test`.
fn share(canvas: &Canvas, columns: std::ops::Range<u32>, rows: std::ops::Range<u32>, test: impl Fn(f32) -> bool) -> f32 {
    let all = (columns.len() * rows.len()) as f32;
    rows.flat_map(|y| columns.clone().map(move |x| (x, y))).filter(|&(x, y)| test(at(canvas, x, y).y)).count() as f32 / all
}

/// A black surface: a picture of it shows what is in the air and the little sky that it mirrors.
fn black(scene: &mut Scene, size: f32, place: Vec3) -> Id {
    let id = put(scene, "Black", Primitive::Plane { size }.build().unwrap(), Procedural::None, [0.0, 0.0, 0.0, 1.0]);
    let object = scene.object_mut(id).unwrap();
    (object.location, object.rotation) = (place, AHEAD);
    id
}

#[test]
fn a_tall_fall_is_mostly_white_water_with_clear_channels_that_keep_their_place() {
    let mut scene = landscape(Vec3::new(0.0, -90.0, 60.0), AHEAD);
    sun(&mut scene, 50.0, 0.0);
    let id = put(&mut scene, "Fall", fall(28.0, 90.0, 0.5), Procedural::Waterfall, [0.8, 0.9, 0.95, 1.0]);
    let canvas = picture(&scene, 1, false);
    assert_eq!(canvas.object[(54 * 192 + 96) as usize], id);
    let (white, clear) = (share(&canvas, 60..132, 5..70, |g| g > 0.6), share(&canvas, 60..132, 5..70, |g| g < 0.45));
    assert!(white > 0.4, "white water: {white}");
    assert!(clear > 0.05, "clear water: {clear}");
    // What stands under a channel at the top of the picture is still a channel fifteen metres down.
    let row = |y: u32| (60..132).map(|x| (y..y + 6).map(|y| at(&canvas, x, y).y).sum::<f32>() / 6.0).collect::<Vec<_>>();
    let (high, low) = (row(10), row(55));
    let mean = |row: &[f32]| row.iter().sum::<f32>() / row.len() as f32;
    let (a, b) = (mean(&high), mean(&low));
    let along = |p: &[f32], q: &[f32], a: f32, b: f32| p.iter().zip(q).map(|(p, q)| (p - a) * (q - b)).sum::<f32>();
    let alike = along(&high, &low, a, b) / (along(&high, &high, a, a) * along(&low, &low, b, b)).sqrt();
    assert!(alike > 0.45, "the two rows are alike by {alike}");
}

#[test]
fn a_tall_fall_throws_up_a_cloud_that_the_sun_lights_from_its_own_side() {
    let seen = |side: f32, water: bool| {
        let mut scene = landscape(Vec3::new(0.0, -150.0, 30.0), AHEAD);
        sun(&mut scene, 20.0, side);
        black(&mut scene, 300.0, Vec3::new(0.0, 10.0, 60.0));
        let id = put(&mut scene, "Fall", fall(28.0, 90.0, 0.5), Procedural::Waterfall, [0.8, 0.9, 0.95, 1.0]);
        scene.object_mut(id).unwrap().hidden = !water;
        picture(&scene, 1, false)
    };
    let (left, right, none) = (seen(-60.0, true), seen(60.0, true), seen(60.0, false));
    // 0.5625 m to a pixel: the sheet covers 71..121, the ground lies at the bottom of the picture.
    let spray = |columns: std::ops::Range<u32>, rows: std::ops::Range<u32>| {
        let all = (columns.len() * rows.len()) as f32;
        rows.flat_map(|y| columns.clone().map(move |x| (x, y))).map(|(x, y)| at(&right, x, y).y - at(&none, x, y).y).sum::<f32>() / all
    };
    assert!(spray(45..68, 90..104) > 0.1, "cloud to the left of the foot: {}", spray(45..68, 90..104));
    assert!(spray(124..147, 90..104) > 0.1, "cloud to the right of the foot: {}", spray(124..147, 90..104));
    assert!(spray(30..68, 0..12) < 0.02, "none beside the upper half: {}", spray(30..68, 0..12));
    let turned = (45..147).flat_map(|x| (60..104).map(move |y| (x, y))).map(|(x, y)| (at(&left, x, y).y - at(&right, x, y).y).abs()).sum::<f32>();
    assert!(turned / (102.0 * 44.0) > 0.02, "the light on it follows the sun: {}", turned / (102.0 * 44.0));
}

#[test]
fn water_that_runs_further_than_it_falls_is_broken_all_over() {
    let white = |height: f32| {
        let mut scene = landscape(Vec3::new(0.0, 20.0, 60.0), Vec3::ZERO);
        sun(&mut scene, 20.0, 0.0);
        put(&mut scene, "Rapids", fall(40.0, height, 40.0), Procedural::Waterfall, [0.8, 0.9, 0.95, 1.0]);
        let canvas = picture(&scene, 1, false);
        // The least green among the pixels that are not the darkest tenth.
        let mut green: Vec<_> = (20..172).flat_map(|x| (10..98).map(move |y| (x, y))).map(|(x, y)| at(&canvas, x, y).y).collect();
        green.sort_by(f32::total_cmp);
        green[green.len() / 10]
    };
    assert!(white(6.0) > 0.35, "rapids: {}", white(6.0));
    assert!(white(6.0) > white(15.0) + 0.05, "rapids {}, a steep slide {}", white(6.0), white(15.0));
}

/// What the air adds to a black surface `distance` ahead, both it and the camera `base` above the river.
fn air(base: f32, distance: f32) -> Vec3 {
    let mut scene = landscape(Vec3::Z * base, AHEAD);
    let camera = scene.camera.unwrap();
    if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
        camera.clip_end = 10_000.0;
    }
    black(&mut scene, distance * 0.4, Vec3::new(0.0, distance, base));
    at(&picture(&scene, 1, false), 96, 54)
}

#[test]
fn the_air_thins_with_height() {
    let (low, high, peak) = (air(130.0, 1200.0).z, air(230.0, 1200.0).z, air(830.0, 1200.0).z);
    assert!(high < low * 0.75 && peak < low * 0.35, "{low} at 130 m, {high} at 230 m, {peak} at 830 m");
    // Below 60 m distance pales the land as much at any height, but for the mist in low ground.
    assert!(air(55.0, 1200.0).z >= low, "{} at 55 m", air(55.0, 1200.0).z);
}

#[test]
fn mist_settles_in_low_ground_and_the_air_close_by_is_clear() {
    assert!(air(-30.0, 500.0).z > air(30.0, 500.0).z * 1.15, "low {}, high {}", air(-30.0, 500.0), air(30.0, 500.0));
    assert!(air(30.0, 1500.0).z > air(30.0, 500.0).z * 1.3, "distance still pales the land");
    // The surface itself mirrors a little of the sky, as much at 5 m as at 35 m: the air must add no light to that.
    assert!(air(0.0, 35.0).z < air(0.0, 5.0).z + 0.005, "at 35 m {}, at 5 m {}", air(0.0, 35.0), air(0.0, 5.0));
}

/// Fills the world with a volume that scatters `density` of the light a metre, times the scene's seconds when it `grows`.
fn fill(scene: &mut Scene, density: f32, grows: bool) {
    let ids = [(); 5].map(|()| scene.take_id());
    let node = |id, kind: &str, values: serde_json::Value| Node {
        id,
        kind: kind.into(),
        location: [0.0, 0.0],
        values: serde_json::from_value(values).unwrap(),
    };
    let link = |from, socket: &str, to, end: &str| Link { from, from_socket: socket.into(), to, to_socket: end.into() };
    let mut nodes =
        vec![node(ids[1], "materialOutput", json!({})), node(ids[2], "volumeScatter", json!({ "Color": [1.0, 1.0, 1.0, 1.0], "Density": density }))];
    let mut links = vec![link(ids[2], "Volume", ids[1], "Volume")];
    if grows {
        nodes.push(node(ids[3], "sceneTime", json!({})));
        nodes.push(node(ids[4], "math", json!({ "operation": "multiply", "Value_001": density })));
        links.push(link(ids[3], "Seconds", ids[4], "Value"));
        links.push(link(ids[4], "Value", ids[2], "Density"));
    }
    let group = NodeGroup { id: ids[0], name: "Air".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links };
    group.validate(&scene.node_groups).unwrap();
    scene.node_groups.push(group);
    scene.world.volume = Some(ids[0]);
}

#[test]
fn the_volume_of_the_world_sets_how_thick_the_air_is() {
    // A black wall 1,200 m ahead, 30 m above the river: all it shows is the air before it.
    let wall = |volume: Option<(f32, bool)>, frame: f32| {
        let mut scene = landscape(Vec3::Z * 30.0, AHEAD);
        let camera = scene.camera.unwrap();
        if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
            camera.clip_end = 10_000.0;
        }
        black(&mut scene, 480.0, Vec3::new(0.0, 1200.0, 30.0));
        if let Some((density, grows)) = volume {
            fill(&mut scene, density, grows);
        }
        scene.animation.timeline.fps = 24.0;
        scene.go_to_frame(frame);
        at(&picture(&scene, 1, false), 96, 54).z
    };
    let plain = wall(None, 1.0);
    let (none, thin, thick) = (wall(Some((0.0, false)), 1.0), wall(Some((0.0003, false)), 1.0), wall(Some((0.003, false)), 1.0));
    assert!(
        none < plain * 0.1 && thin > none * 1.5 && thin < plain * 0.55 && thick > plain * 1.05,
        "{none}, {thin}, {plain} without a volume, {thick}"
    );
    // The volume follows the scene's time, as the surfaces do.
    let (early, late) = (wall(Some((0.0003, true)), 1.0), wall(Some((0.0003, true)), 48.0));
    assert!(late > early * 1.5, "{early} at the start, {late} after two seconds");
}

/// The middle of a picture with a sheet 30 m ahead that covers `alpha` of what lies behind it: a wall far away, a tall fall or the sky.
fn veiled(behind: &str, sheet: Option<(Procedural, f32)>, samples: u32) -> Vec3 {
    let mut scene = landscape(Vec3::Z * 12.0, AHEAD);
    let camera = scene.camera.unwrap();
    if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
        camera.clip_end = 10_000.0;
    }
    match behind {
        "wall" => _ = black(&mut scene, 900.0, Vec3::new(0.0, 1200.0, 12.0)),
        "fall" => {
            let id = put(&mut scene, "Fall", fall(40.0, 60.0, 4.0), Procedural::Waterfall, [0.8, 0.9, 1.0, 1.0]);
            scene.object_mut(id).unwrap().location = Vec3::new(0.0, 90.0, 0.0);
        }
        // A cloud of the scene's own, out of the picture, so that the sky is clear with a sheet of cloud and without.
        _ => {
            let id = put(&mut scene, "Cloud", Primitive::Plane { size: 1.0 }.build().unwrap(), Procedural::Cloud, [1.0; 4]);
            scene.object_mut(id).unwrap().location = Vec3::new(0.0, -50.0, 12.0);
        }
    }
    if let Some((procedural, alpha)) = sheet {
        let id = put(&mut scene, "Sheet", Primitive::Plane { size: 24.0 }.build().unwrap(), procedural, [0.8, 0.7, 0.6, alpha]);
        let object = scene.object_mut(id).unwrap();
        (object.location, object.rotation) = (Vec3::new(0.0, 30.0, 12.0), AHEAD);
        let material = object.material.unwrap();
        scene.material_mut(material).unwrap().alpha_mode = if alpha < 1.0 { AlphaMode::Blend } else { AlphaMode::Opaque };
    }
    at(&picture(&scene, samples, false), 96, 54)
}

#[test]
fn a_see_through_sheet_stands_in_the_air_of_its_own_distance() {
    for behind in ["wall", "fall", "sky"] {
        for procedural in [Procedural::None, Procedural::Cloud] {
            for samples in [1, 2] {
                let (bare, solid) = (veiled(behind, None, samples), veiled(behind, Some((procedural, 1.0)), samples));
                assert!(bare.distance(solid) > 0.1, "{behind}: {bare} and {solid}");
                // The sheet hides what is behind it by its coverage, and nothing about the picture turns over at a half.
                for alpha in [0.2, 0.49, 0.51, 0.8, 0.99] {
                    let (seen, mixed) = (veiled(behind, Some((procedural, alpha)), samples), bare.lerp(solid, alpha));
                    assert!(seen.distance(mixed) < 0.01, "{behind}, {procedural:?}, {alpha}: {seen} for {mixed}");
                }
            }
        }
    }
}

#[test]
fn foliage_stands_in_clumps_that_the_sun_lights_from_its_own_side() {
    let seen = |side: f32| {
        let mut scene = landscape(Vec3::new(0.0, -30.0, 0.0), AHEAD);
        sun(&mut scene, 30.0, side);
        let id = put(&mut scene, "Hedge", Primitive::Plane { size: 30.0 }.build().unwrap(), Procedural::Foliage, [0.1, 0.3, 0.1, 1.0]);
        scene.object_mut(id).unwrap().rotation = AHEAD;
        picture(&scene, 1, false)
    };
    let (left, right) = (seen(-60.0), seen(60.0));
    let mean = |canvas: &Canvas| canvas.color.iter().map(|pixel| pixel[1]).sum::<f32>() / canvas.color.len() as f32;
    // The hedge is flat, so as a whole it is as bright either way.
    assert!((mean(&left) / mean(&right) - 1.0).abs() < 0.12, "{} and {}", mean(&left), mean(&right));
    assert!(difference(&left, &right) > 0.15 * mean(&left), "{} of {}", difference(&left, &right), mean(&left));
}

#[test]
fn outlines_fade_with_distance() {
    let beside = |scale: f32| {
        let mut scene = landscape(Vec3::ZERO, AHEAD);
        let camera = scene.camera.unwrap();
        if let ObjectData::Camera(camera) = &mut scene.object_mut(camera).unwrap().data {
            camera.clip_end = 10_000.0;
        }
        for (name, size, distance, color) in [("Bank", 40.0, 40.0, 0.8), ("Post", 2.0, 38.0, 0.1)] {
            let id = put(&mut scene, name, Primitive::Plane { size: size * scale }.build().unwrap(), Procedural::None, [color, color, color, 1.0]);
            let object = scene.object_mut(id).unwrap();
            (object.location, object.rotation) = (Vec3::Y * distance * scale, AHEAD);
        }
        let canvas = picture(&scene, 1, false);
        let bank = canvas.object[54 * 192 + 150];
        let edge = (96..192).find(|x| canvas.object[(54 * 192 + x) as usize] == bank).unwrap();
        at(&canvas, edge, 54).y / at(&canvas, edge + 8, 54).y
    };
    assert!(beside(1.0) < 0.97, "close by, the land beside a post is darker: {}", beside(1.0));
    assert!((beside(15.0) - 1.0).abs() < 0.005, "six hundred metres away it is not: {}", beside(15.0));
}

/// The most neighbouring pixels of `rows` differ by, as a share of the brighter one, where all six pixels
/// around the pair are of `id`: away from its silhouette.
fn steepest(canvas: &Canvas, id: Id, rows: std::ops::Range<u32>) -> f32 {
    let mut most = 0f32;
    for y in rows {
        for x in 2..189 {
            if (x - 2..x + 4).all(|x| canvas.object[(y * 192 + x) as usize] == id) {
                let (left, right) = (at(canvas, x, y), at(canvas, x + 1, y));
                most = most.max((left - right).abs().max_element() / left.max(right).max_element());
            }
        }
    }
    most
}

#[test]
fn a_smooth_surface_has_no_outline_of_its_own() {
    // A ball that gives the same light everywhere: a step across it is none of its shading.
    let ball = |landscape: bool| {
        let mut scene = self::landscape(Vec3::new(0.0, -3.0, 0.0), AHEAD);
        scene.render.landscape = landscape;
        let mut mesh = Primitive::UvSphere { segments: 96, rings: 64, radius: 0.6 }.build().unwrap();
        mesh.smooth = true;
        let id = put(&mut scene, "Ball", mesh, Procedural::None, [0.0, 0.0, 0.0, 1.0]);
        let material = scene.object(id).unwrap().material.unwrap();
        let finish = scene.material_mut(material).unwrap();
        (finish.emission, finish.emission_strength) = (Vec3::splat(0.4), 1.0);
        (picture(&scene, 2, false), id)
    };
    let (plain, id) = ball(false);
    let (seen, other) = ball(true);
    assert_eq!(id, other);
    assert!(steepest(&plain, id, 20..88) < 0.02, "without the landscape: {}", steepest(&plain, id, 20..88));
    // A step of a twelfth stood here, where the ball's own slope was taken for a thing before another.
    assert!(steepest(&seen, id, 20..88) < 0.02, "with it: {}", steepest(&seen, id, 20..88));
}

#[test]
fn a_plain_seen_at_a_slant_keeps_its_light() {
    // The ground runs away from the camera: no line of it stands before the next.
    let ground = |tilt: f32| {
        let mut scene = landscape(Vec3::new(0.0, 0.0, 2.0), Vec3::new(tilt, 0.0, 0.0));
        let id = put(&mut scene, "Ground", Primitive::Plane { size: 200.0 }.build().unwrap(), Procedural::None, [0.0, 0.0, 0.0, 1.0]);
        let material = scene.object(id).unwrap().material.unwrap();
        let finish = scene.material_mut(material).unwrap();
        (finish.emission, finish.emission_strength) = (Vec3::splat(0.4), 1.0);
        let canvas = picture(&scene, 1, false);
        assert_eq!(canvas.object[54 * 192 + 96], id);
        at(&canvas, 96, 54).y
    };
    // Straight down, and 60 degrees up from it.
    assert!((ground(60.0) / ground(0.0) - 1.0).abs() < 0.03, "{} at a slant, {} from above", ground(60.0), ground(0.0));
}

#[test]
fn a_high_camera_sees_the_same_colours() {
    let seen = |height: f32| {
        let mut scene = landscape(Vec3::Z * height, AHEAD);
        let id = black(&mut scene, 30.0, Vec3::new(0.0, 20.0, height));
        let material = scene.object(id).unwrap().material.unwrap();
        let finish = scene.material_mut(material).unwrap();
        (finish.emission, finish.emission_strength) = (Vec3::splat(0.4), 1.0);
        at(&picture(&scene, 1, false), 96, 54).y
    };
    assert!((seen(100.0) / seen(0.0) - 1.0).abs() < 0.1, "{} from above, {} on the ground", seen(100.0), seen(0.0));
}

/// The water and the clouds are where they are at the frame that is drawn, not at the playhead's.
#[test]
fn a_landscape_moves_with_the_fraction_of_a_frame() {
    let mut scene = landscape(Vec3::new(0.0, 0.0, 2.0), Vec3::new(70.0, 0.0, 0.0));
    scene.animation.timeline.fps = 1.0;
    put(&mut scene, "River", Primitive::Plane { size: 80.0 }.build().unwrap(), Procedural::River, [0.1, 0.2, 0.3, 1.0]);
    let drawn = picture(&scene.at_frame(2.5), 1, false);
    assert_eq!(drawn.color, picture(&scene.at_frame(20.0).at_frame(2.5), 1, false).color, "the playhead was elsewhere");
    assert_ne!(drawn.color, picture(&scene.at_frame(2.0), 1, false).color, "half a frame on");
}
