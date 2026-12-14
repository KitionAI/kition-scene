//! Reflections use the scene even where the camera cannot see the source.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::{AlphaMode, Camera, Id, Light, LightKind, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};

fn card(scene: &mut Scene, name: &str, x: f32, size: f32, emission: Vec3) -> (Id, Id) {
    let material = scene.add_material(name);
    let finish = scene.material_mut(material).unwrap();
    finish.base_color = [1.0; 4];
    finish.metallic = 1.0;
    finish.roughness = 0.03;
    finish.emission = emission;
    finish.emission_strength = 1.0;
    let id = scene.add_object(name, ObjectData::Mesh(Primitive::Plane { size }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.rotation.y = 90.0;
    object.location.x = x;
    object.material = Some(material);
    (id, material)
}

fn setup() -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 50.0, sensor: 36.0, ..Camera::default() }));
    let eye = scene.object_mut(camera).unwrap();
    eye.location = Vec3::X * 5.0;
    eye.rotation = Vec3::new(90.0, 0.0, 90.0);
    scene.camera = Some(camera);
    scene.world.color = Vec3::splat(0.1);
    scene.world.strength = 1.0;
    scene.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    scene.render.width = 161;
    scene.render.height = 91;
    scene
}

fn picture(scene: &Scene, cache: &mut MeshCache) -> Canvas {
    render_camera_passes(scene, &RenderOptions { samples: 1, shadows: false, ambient_occlusion: false }, cache).unwrap()
}

#[test]
fn moving_an_off_camera_source_only_changes_radiance() {
    let mut scene = setup();
    let (plate, _) = card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let mut cache = MeshCache::new();
    let plain = picture(&scene, &mut cache);
    let (red, _) = card(&mut scene, "Red", 6.0, 1.0, Vec3::X * 2.0);
    let centred = picture(&scene, &mut cache);
    assert_eq!(centred.depth, plain.depth);
    assert_eq!(centred.object, plain.object);
    assert_eq!(centred.face, plain.face);
    assert!(centred.object.iter().all(|id| *id == plate));
    let [r, g, b, _] = centred.pixel(80, 45).unwrap();
    assert!(r > 1.9 && g < 0.2 && b < 0.2, "{r} {g} {b}");
    assert_eq!(centred.pixel(10, 45), plain.pixel(10, 45));
    scene.object_mut(red).unwrap().location.y = 1.5;
    let moved = picture(&scene, &mut cache);
    assert_eq!(moved.pixel(80, 45), plain.pixel(80, 45));
    assert!(moved.color.iter().any(|p| p[0] > 1.9));
    assert_eq!(moved.color, picture(&scene, &mut MeshCache::new()).color);
    scene.object_mut(red).unwrap().hidden = true;
    assert_eq!(picture(&scene, &mut cache).color, plain.color);
}

#[test]
fn nearest_opaque_card_wins_and_rough_metal_returns_to_the_world() {
    let mut scene = setup();
    let (_, silver) = card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let mut cache = MeshCache::new();
    let centre = |s: &Scene, c: &mut MeshCache| picture(s, c).pixel(80, 45).unwrap();
    let plain = centre(&scene, &mut cache);
    card(&mut scene, "Red", 8.0, 2.0, Vec3::X);
    let (_, blue) = card(&mut scene, "Blue", 6.0, 2.0, Vec3::Z);
    let front = centre(&scene, &mut cache);
    assert!(front[2] > 0.95 && front[0] < 0.2);
    let m = scene.material_mut(blue).unwrap();
    m.alpha_mode = AlphaMode::Clip;
    m.base_color[3] = 0.0;
    m.alpha_cutoff = 0.5;
    let sharp = centre(&scene, &mut cache);
    assert!(sharp[0] > 0.95 && sharp[2] < 0.2);
    scene.material_mut(silver).unwrap().roughness = 0.24;
    let soft = centre(&scene, &mut cache);
    assert!(soft[0] > plain[0] && soft[0] < sharp[0]);
    scene.material_mut(silver).unwrap().roughness = 0.8;
    assert_eq!(centre(&scene, &mut cache), plain);
}
