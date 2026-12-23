//! A sun's shadows near the camera in a scene much larger than what the camera is close to.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::view::camera_view;
use kition_scene_raster::{Canvas, RenderOptions, render_camera_with};

/// A block from `min` to `max`.
fn block(scene: &mut Scene, name: &str, min: Vec3, max: Vec3) {
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Cube { size: 1.0 }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.location = (min + max) / 2.0;
    object.scale = max - min;
}

/// An empty scene with a dim world, a camera at `eye` turned by `turn` degrees, and a sun of
/// strength 3 turned by `sun`.
fn stage(eye: Vec3, turn: Vec3, sun: Vec3) -> Scene {
    let mut scene = Scene::starter();
    let old: Vec<_> = scene.objects.iter().map(|object| object.id).collect();
    scene.remove_objects(&old).unwrap();
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { clip_end: 2000.0, ..Camera::default() }));
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (eye, turn);
    scene.camera = Some(camera);
    let light = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(light).unwrap().rotation = sun;
    scene.render.width = 480;
    scene.render.height = 270;
    scene.world.color = Vec3::splat(0.2);
    scene.world.strength = 1.0;
    scene
}

/// A wall facing the camera 8 m away with a ledge that stands out 30 cm. The sun comes over the
/// camera at 45°, so the ledge shades the 30 cm of wall beneath it.
fn ledge() -> Scene {
    let mut scene = stage(Vec3::new(0.0, -8.0, 1.5), Vec3::new(90.0, 0.0, 0.0), Vec3::new(45.0, 0.0, 0.0));
    block(&mut scene, "Wall", Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.4, 4.0));
    block(&mut scene, "Ledge", Vec3::new(-6.0, -0.3, 2.0), Vec3::new(6.0, 0.0, 2.2));
    scene
}

/// Two blocks out of the picture, a kilometre apart. Their shadows reach nothing else.
fn widen(scene: &mut Scene) {
    for (name, x) in [("West", -500.0), ("East", 500.0)] {
        block(scene, name, Vec3::new(x - 10.0, 290.0, 0.0), Vec3::new(x + 10.0, 310.0, 20.0));
    }
}

fn draw(scene: &Scene) -> Canvas {
    render_camera_with(scene, &RenderOptions { samples: 1, shadows: true, ambient_occlusion: false }).unwrap()
}

fn brightness(scene: &Scene, canvas: &Canvas, point: Vec3) -> f32 {
    let (width, height) = (scene.render.width, scene.render.height);
    let projector = camera_view(scene, scene.camera.unwrap()).unwrap().fit(width, height, width, height);
    let at = projector.to_screen(projector.view_projection() * point.extend(1.0));
    let pixel = canvas.pixel(at.x as u32, at.y as u32).unwrap();
    pixel[0] + pixel[1] + pixel[2]
}

fn difference(a: &Canvas, b: &Canvas) -> f32 {
    let sum: f32 = a.color.iter().zip(&b.color).flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b[i]).abs())).sum();
    sum / (a.color.len() * 3) as f32
}

#[test]
fn a_ledge_near_the_camera_keeps_its_shadow_in_a_scene_a_kilometre_wide() {
    let mut scene = ledge();
    let (under, open) = (Vec3::new(0.0, 0.0, 1.85), Vec3::new(0.0, 0.0, 1.2));
    let small = draw(&scene);
    assert!(brightness(&scene, &small, under) < brightness(&scene, &small, open) * 0.5);
    widen(&mut scene);
    let wide = draw(&scene);
    let (shaded, lit) = (brightness(&scene, &wide, under), brightness(&scene, &wide, open));
    assert!(shaded < lit * 0.5, "under the ledge {shaded}, open wall {lit}");
    let change = difference(&small, &wide);
    assert!(change < 0.003, "blocks out of the picture changed it by {change}");
}

#[test]
fn an_orthographic_camera_keeps_the_same_shadow() {
    let mut scene = ledge();
    let camera = scene.camera.unwrap();
    scene.object_mut(camera).unwrap().data =
        ObjectData::Camera(Camera { clip_end: 2000.0, orthographic: true, ortho_scale: 6.0, ..Camera::default() });
    let small = draw(&scene);
    widen(&mut scene);
    let wide = draw(&scene);
    let (shaded, lit) = (brightness(&scene, &wide, Vec3::new(0.0, 0.0, 1.85)), brightness(&scene, &wide, Vec3::new(0.0, 0.0, 1.2)));
    assert!(shaded < lit * 0.5, "under the ledge {shaded}, open wall {lit}");
    let change = difference(&small, &wide);
    assert!(change < 0.003, "blocks out of the picture changed it by {change}");
}

#[test]
fn a_long_kerb_keeps_its_shadow_from_near_to_far() {
    // The kerb runs away from the camera; the sun crosses it at 45°, so its shadow is a band
    // 1 m wide beside it at every distance.
    let mut scene = stage(Vec3::new(1.2, 0.0, 4.0), Vec3::new(80.0, 0.0, 0.0), Vec3::new(0.0, -45.0, 0.0));
    block(&mut scene, "Road", Vec3::new(-20.0, -100.0, -1.0), Vec3::new(20.0, 500.0, 0.0));
    block(&mut scene, "Kerb", Vec3::new(0.0, -100.0, 0.0), Vec3::new(0.2, 500.0, 1.0));
    let canvas = draw(&scene);
    for step in 0..=64 {
        let y = 12.0 * (1.03f32).powi(step);
        let side = |x: f32| brightness(&scene, &canvas, Vec3::new(x, y, 0.0));
        let (shaded, lit) = (side(0.7), side(1.8));
        assert!(shaded < lit * 0.5, "{y:.1} m away: beside the kerb {shaded}, open road {lit}");
    }
}
