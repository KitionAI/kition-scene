//! A two-pixel emissive square in front of a camera looking down the negative Z axis.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::{Camera, ObjectData, Primitive, Scene, glam::Vec3, scene::SensorFit};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes, render_camera_with};

const OPTIONS: RenderOptions = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };

fn camera(scene: &mut Scene) -> &mut Camera {
    let ObjectData::Camera(camera) = &mut scene.object_mut(scene.camera.unwrap()).unwrap().data else { panic!() };
    camera
}

fn target() -> Scene {
    let mut scene = Scene::starter();
    scene.render.width = 144;
    scene.render.height = 72;
    scene.world.strength = 0.0;
    let marker = scene.object_named("Cube").unwrap().id;
    let cube = scene.object_mut(marker).unwrap();
    cube.hidden = true;
    cube.location = Vec3::new(4.0, 0.0, -2.0);
    let eye = scene.object_mut(scene.camera.unwrap()).unwrap();
    eye.location = Vec3::ZERO;
    eye.rotation = Vec3::ZERO;
    let material = scene.add_material("Glow");
    let glow = scene.material_mut(material).unwrap();
    glow.emission = Vec3::X;
    glow.emission_strength = 1.0;
    let id = scene.add_object("Emitter", ObjectData::Mesh(Primitive::Plane { size: 0.02 }.build().unwrap()));
    let emitter = scene.object_mut(id).unwrap();
    emitter.location.z = -2.0;
    emitter.material = Some(material);
    let cam = camera(&mut scene);
    cam.lens = 0.05;
    cam.sensor = 0.036;
    cam.dof.f_stop = 0.25;
    cam.dof.focus_distance = 4.0;
    scene
}

fn draw(scene: &Scene) -> Canvas {
    render_camera_with(scene, &OPTIONS).unwrap()
}

fn red(canvas: &Canvas, x: u32, y: u32) -> f32 {
    canvas.pixel(x, y).unwrap()[0]
}

#[test]
fn a_near_highlight_spreads_over_the_aperture_and_tracks_the_focus_plane() {
    let mut scene = target();
    let sharp = draw(&scene);
    assert_eq!(red(&sharp, 72, 36), 1.0);
    assert_eq!(red(&sharp, 76, 36), 0.0);
    camera(&mut scene).dof.enabled = true;
    let open = draw(&scene);
    // A 0.1 m aperture radius, 200 pixels per unit slope, and depths 2 and 4 give a 5 px radius.
    assert!(red(&open, 72, 36) < 0.2);
    assert!(red(&open, 76, 36) > 0.01);
    assert_eq!(red(&open, 79, 36), 0.0);
    assert_eq!(open.depth, sharp.depth);
    assert_eq!(open.object, sharp.object);
    assert_eq!(open.face, sharp.face);
    let marker = scene.object_named("Cube").unwrap().id;
    camera(&mut scene).dof.focus_object = Some(marker);
    // Its eye depth is 2 even though its Euclidean distance exceeds 4.
    assert_eq!(draw(&scene).to_rgba8(), sharp.to_rgba8());
    scene.object_mut(marker).unwrap().location.z = -4.0;
    assert_eq!(draw(&scene).to_rgba8(), open.to_rgba8());
    camera(&mut scene).dof.f_stop = 4.0;
    assert_eq!(draw(&scene).to_rgba8(), sharp.to_rgba8());
}

#[test]
fn shape_sensor_and_projection_govern_the_blur() {
    let mut scene = target();
    let lens = &mut camera(&mut scene).dof;
    lens.enabled = true;
    lens.ratio = 3.0;
    let narrow = draw(&scene);
    assert_eq!(red(&narrow, 76, 36), 0.0);
    assert!(red(&narrow, 72, 40) > 0.01);
    let lens = &mut camera(&mut scene).dof;
    lens.ratio = 1.0;
    lens.blades = 3;
    let triangle = draw(&scene);
    camera(&mut scene).dof.rotation = 60.0;
    assert_ne!(triangle.to_rgba8(), draw(&scene).to_rgba8());
    let cam = camera(&mut scene);
    cam.dof.blades = 0;
    cam.sensor_fit = SensorFit::Vertical;
    cam.sensor_height = 0.036;
    assert_eq!(red(&draw(&scene), 76, 36), 0.0);
    camera(&mut scene).orthographic = true;
    let ortho = draw(&scene);
    camera(&mut scene).dof.enabled = false;
    assert_eq!(ortho.color, draw(&scene).color);
}

#[test]
fn bright_light_spreads_before_display_mapping_and_keeps_the_depth_pass() {
    let mut scene = target();
    let id = scene.object_named("Emitter").unwrap().material.unwrap();
    scene.material_mut(id).unwrap().emission_strength = 100.0;
    camera(&mut scene).dof.enabled = true;
    let linear = render_camera_passes(&scene, &OPTIONS, &mut MeshCache::new()).unwrap();
    assert!(red(&linear, 76, 36) > 1.0);
    assert_eq!(red(&draw(&scene), 76, 36), 1.0);
    assert_eq!(linear.depth, draw(&scene).depth);
}

#[test]
fn a_sharp_highlight_is_clipped_only_for_display_at_each_sampling_rate() {
    let mut scene = target();
    let id = scene.object_named("Emitter").unwrap().material.unwrap();
    scene.material_mut(id).unwrap().emission_strength = 8.0;
    camera(&mut scene).dof.focus_distance = 2.0;
    for enabled in [false, true] {
        camera(&mut scene).dof.enabled = enabled;
        for samples in 1..=4 {
            let options = RenderOptions { samples, ..OPTIONS };
            let linear = render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap();
            let display = render_camera_with(&scene, &options).unwrap();
            assert!(red(&linear, 72, 36) >= 8.0);
            assert_eq!(red(&display, 72, 36), 1.0);
            assert_eq!(linear.depth, display.depth);
        }
    }
}

#[test]
fn a_far_highlight_cannot_overwrite_a_sharp_silhouette() {
    let mut scene = target();
    let wall = scene.add_object("Background", ObjectData::Mesh(Primitive::Plane { size: 10.0 }.build().unwrap()));
    let blue = scene.add_material("Blue");
    scene.material_mut(blue).unwrap().emission = Vec3::Z;
    scene.material_mut(blue).unwrap().emission_strength = 5.0;
    let object = scene.object_mut(wall).unwrap();
    object.material = Some(blue);
    object.location.z = -6.0;
    let sharp = draw(&scene);
    let cam = camera(&mut scene);
    cam.dof.enabled = true;
    cam.dof.focus_distance = 2.0;
    let focused = draw(&scene);
    assert_eq!(focused.pixel(72, 36), sharp.pixel(72, 36));
    assert_eq!(focused.pixel(75, 36).unwrap()[2], 1.0);
    assert_eq!(focused.depth, sharp.depth);
}
