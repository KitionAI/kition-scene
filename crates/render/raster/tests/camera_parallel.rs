//! Regression: a camera render draws on every core the machine has, and the picture is the same
//! bits however many threads draw it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup};
use kition_scene_model::{AlphaMode, Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};
use serde_json::json;

/// A floor under rows of balls in the sun, seen across them.
fn balls(subdivisions: u32) -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera::default()));
    let eye = scene.object_mut(camera).unwrap();
    (eye.location, eye.rotation) = (Vec3::new(0.0, -9.0, 3.4), Vec3::new(72.0, 0.0, 0.0));
    scene.camera = Some(camera);
    scene.world.color = Vec3::splat(0.4);
    scene.world.strength = 1.0;
    (scene.render.width, scene.render.height) = (240, 134);
    let sun = scene.add_object("Sun", ObjectData::Light(Light::new(LightKind::Sun)));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(38.0, 21.0, 0.0);
    let plain = scene.add_material("Plain");
    let spotted = spotted(&mut scene);
    let floor = scene.add_object("Floor", ObjectData::Mesh(Primitive::Grid { size: 30.0, x_subdivisions: 40, y_subdivisions: 40 }.build().unwrap()));
    scene.object_mut(floor).unwrap().material = Some(spotted);
    for i in 0..12 {
        let mut mesh = Primitive::IcoSphere { subdivisions, radius: 0.8 }.build().unwrap();
        mesh.smooth = i % 3 != 0;
        let ball = scene.add_object("Ball", ObjectData::Mesh(mesh));
        let object = scene.object_mut(ball).unwrap();
        object.location = Vec3::new((i % 4) as f32 * 1.9 - 2.9, (i / 4) as f32 * 2.1 - 3.0, 0.7);
        object.material = Some(if i % 2 == 0 { spotted } else { plain });
    }
    scene
}

/// A material whose nodes give its colour from noise.
fn spotted(scene: &mut Scene) -> Id {
    let material = scene.add_material("Spotted");
    let (group, first, output, noise) = (scene.take_id(), scene.take_id(), scene.take_id(), scene.take_id());
    scene.node_groups.push(NodeGroup::shader(group, "Spotted", first, output));
    scene.material_mut(material).unwrap().shader = Some(group);
    let values = json!({"Scale": 6.0, "Detail": 4.0}).as_object().unwrap().clone().into_iter().collect();
    let nodes = &mut scene.node_groups[0];
    nodes.nodes.push(Node { id: noise, kind: "noiseTexture".into(), location: [0.0, 0.0], values });
    nodes.links.push(Link { from: noise, from_socket: "Color".into(), to: first, to_socket: "Base Color".into() });
    material
}

/// Balls with mirrors, glass sheets that cross each other and a cut-out among them.
fn finishes() -> Scene {
    let mut scene = balls(3);
    let metal = scene.add_material("Metal");
    let finish = scene.material_mut(metal).unwrap();
    (finish.metallic, finish.roughness) = (1.0, 0.2);
    let glass = scene.add_material("Glass");
    let finish = scene.material_mut(glass).unwrap();
    (finish.base_color, finish.alpha_mode) = ([0.2, 0.5, 0.9, 0.4], AlphaMode::Blend);
    let balls: Vec<Id> = scene.objects.iter().filter(|object| object.name.starts_with("Ball")).map(|object| object.id).collect();
    for (place, id) in balls.into_iter().enumerate() {
        match place % 4 {
            1 => scene.object_mut(id).unwrap().material = Some(metal),
            2 => scene.object_mut(id).unwrap().material = Some(glass),
            _ => {}
        }
    }
    for turn in [35.0, -50.0] {
        let sheet = scene.add_object("Sheet", ObjectData::Mesh(Primitive::Plane { size: 5.0 }.build().unwrap()));
        let object = scene.object_mut(sheet).unwrap();
        (object.location, object.rotation) = (Vec3::new(0.0, -3.5, 1.0), Vec3::new(90.0, 0.0, turn));
        object.material = Some(glass);
    }
    scene
}

fn options(samples: u32) -> RenderOptions {
    RenderOptions { samples, shadows: true, ambient_occlusion: true }
}

/// The picture drawn by `threads` threads.
fn drawn(scene: &Scene, samples: u32, threads: usize) -> Canvas {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    pool.install(|| render_camera_passes(scene, &options(samples), &mut MeshCache::new()).unwrap())
}

/// The seconds a processor has spent on the thread that asks.
#[cfg(unix)]
fn worked() -> f64 {
    let spent = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    spent.tv_sec as f64 + spent.tv_nsec as f64 * 1e-9
}

/// The part of a picture's work that its busiest thread did, 1 when one thread drew it all.
#[cfg(unix)]
fn busiest(scene: &Scene, samples: u32, threads: usize) -> f64 {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    let before = pool.broadcast(|_| worked());
    pool.install(|| render_camera_passes(scene, &options(samples), &mut MeshCache::new()).unwrap());
    let work: Vec<f64> = pool.broadcast(|_| worked()).iter().zip(&before).map(|(after, before)| after - before).collect();
    work.iter().copied().fold(0.0, f64::max) / work.iter().sum::<f64>()
}

fn bits(canvas: &Canvas) -> Vec<[u32; 4]> {
    canvas.color.iter().map(|pixel| pixel.map(f32::to_bits)).collect()
}

fn assert_same(scene: &Scene, samples: u32, what: &str) {
    let one = drawn(scene, samples, 1);
    assert!(one.object.iter().any(|id| *id != kition_scene_raster::NONE), "{what}: something is drawn");
    for threads in [2, 5, 16] {
        let many = drawn(scene, samples, threads);
        let differ = bits(&one).iter().zip(bits(&many)).filter(|(a, b)| **a != *b).count();
        assert_eq!(differ, 0, "{what}: pixels that differ with {threads} threads");
        assert_eq!(one.depth, many.depth, "{what}: depth with {threads} threads");
        assert_eq!(one.object, many.object, "{what}: objects with {threads} threads");
        assert_eq!(one.face, many.face, "{what}: faces with {threads} threads");
    }
}

#[test]
fn a_camera_render_is_the_same_bits_on_any_number_of_threads() {
    assert_same(&balls(3), 2, "balls");
    assert_same(&finishes(), 2, "mirrors and glass");
    assert_same(&finishes(), 3, "mirrors and glass, nine samples");
    let mut outdoors = finishes();
    outdoors.render.landscape = true;
    assert_same(&outdoors, 2, "a landscape");
    let mut lens = balls(2);
    lens.render.filter_scale = 1.5;
    assert_same(&lens, 1, "a wide pixel filter");
}

/// The work is counted by the processor time of each thread, not by the clock: what else runs on the
/// machine slows a picture down but does not move its work to another thread. A picture whose busiest
/// thread does less than 0.6 of the work takes less than 0.6 of the time on cores of its own.
#[cfg(unix)]
#[test]
fn a_camera_render_uses_the_cores_it_is_given() {
    let mut scene = balls(6);
    (scene.render.width, scene.render.height) = (480, 270);
    // The most even of three: on a busy machine a thread that has to wait leaves its work to the others.
    let share = (0..3).map(|_| busiest(&scene, 2, 4)).fold(f64::MAX, f64::min);
    assert!(share < 0.6, "one of 4 threads did {share:.2} of the work");
}
