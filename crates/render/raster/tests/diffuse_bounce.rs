//! A sun parallel to the floor can reach it only by way of the wall.
#![allow(clippy::unwrap_used)]

use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes, view::camera_view};

fn panel(scene: &mut Scene, name: &str, x: f32, color: Vec3) -> Id {
    let paint = scene.add_material(name);
    scene.material_mut(paint).unwrap().base_color = color.extend(1.0).into();
    let plane = scene.add_object(name, ObjectData::Mesh(Primitive::Plane { size: 6.0 }.build().unwrap()));
    let panel = scene.object_mut(plane).unwrap();
    panel.material = Some(paint);
    panel.location = Vec3::new(x, 0.0, 1.0);
    panel.rotation.y = 90.0;
    paint
}

fn corner() -> (Scene, Id, Id) {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 0.045, sensor: 0.036, ..Camera::default() }));
    scene.camera = Some(camera);
    let eye = scene.object_mut(camera).unwrap();
    eye.location = Vec3::new(5.0, 0.0, 3.0);
    eye.rotation = Vec3::new(60.0, 0.0, 90.0);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 4.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation.y = 90.0;
    scene.world.strength = 0.0;
    let floor = scene.add_object("Floor", ObjectData::Mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    let paint = panel(&mut scene, "Wall", 0.0, Vec3::X);
    scene.render.width = 160;
    scene.render.height = 96;
    scene.render.ambient_occlusion.distance = Some(1.1);
    (scene, floor, paint)
}

fn sample(scene: &Scene, image: &Canvas, distance: f32) -> Vec3 {
    let camera = camera_view(scene, scene.camera.unwrap()).unwrap().fit(160, 96, 160, 96);
    let p = camera.to_screen(camera.view_projection() * (Vec3::X * distance).extend(1.0));
    let [r, g, b, _] = image.pixel(p.x as u32, p.y as u32).unwrap();
    Vec3::new(r, g, b)
}

fn render(scene: &Scene, cache: &mut MeshCache, samples: u32) -> Canvas {
    render_camera_passes(scene, &RenderOptions { samples, shadows: true, ambient_occlusion: true }, cache).unwrap()
}

#[test]
fn wall_colour_reaches_the_floor_only_inside_the_contact_distance() {
    let (mut scene, floor, paint) = corner();
    let mut cache = MeshCache::new();
    for samples in [1, 2, 4] {
        scene.material_mut(paint).unwrap().base_color = [1.0, 0.0, 0.0, 1.0];
        let red = render(&scene, &mut cache, samples);
        scene.material_mut(paint).unwrap().base_color = [0.0, 0.0, 1.0, 1.0];
        let blue = render(&scene, &mut cache, samples);
        assert_eq!(red.depth, blue.depth);
        assert_eq!(red.object, blue.object);
        assert_eq!(red.face, blue.face);
        assert!(red.object.contains(&floor));
        let a = sample(&scene, &red, 0.26);
        let b = sample(&scene, &blue, 0.26);
        assert!(a.x > b.x + 0.005 && b.z > a.z + 0.005, "{samples}: {a:?} {b:?}");
        assert_eq!(a.y, b.y);
        assert_eq!(sample(&scene, &red, 1.6), sample(&scene, &blue, 1.6));
        assert_eq!(blue.color, render(&scene, &mut MeshCache::new(), samples).color);
    }
}

#[test]
fn black_paint_an_intervening_wall_and_an_unlit_corner_stop_the_return() {
    let (mut scene, _, paint) = corner();
    let mut cache = MeshCache::new();
    let draw = |s: &Scene, c: &mut MeshCache| sample(s, &render(s, c, 2), 0.26);
    let lit = draw(&scene, &mut cache);
    scene.material_mut(paint).unwrap().base_color = [0.0, 0.0, 0.0, 1.0];
    let black = draw(&scene, &mut cache);
    assert!(lit.x > black.x + 0.005);
    scene.material_mut(paint).unwrap().base_color = [1.0, 0.0, 0.0, 1.0];
    scene.render.ambient_occlusion.strength = 0.0;
    assert_eq!(draw(&scene, &mut cache), black);
    scene.render.ambient_occlusion.strength = 1.0;
    let sun = scene.object_named("Sun").unwrap().id;
    if let ObjectData::Light(light) = &mut scene.object_mut(sun).unwrap().data {
        light.power = 0.0;
    }
    assert!(draw(&scene, &mut cache).max_element() < 0.0001);
    if let ObjectData::Light(light) = &mut scene.object_mut(sun).unwrap().data {
        light.power = 4.0;
    }
    panel(&mut scene, "Flag", 0.06, Vec3::ZERO);
    assert_eq!(draw(&scene, &mut cache), black);
}
