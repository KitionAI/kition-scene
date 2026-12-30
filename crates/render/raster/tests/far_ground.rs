//! A ground that reaches from under the camera to the horizon.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{DVec3, Mat3, Vec3};
use kition_scene_model::{Camera, ObjectData, Primitive, Scene};
use kition_scene_raster::view::camera_view;
use kition_scene_raster::{RenderOptions, render_camera_with};

const HEIGHT: f64 = 1.5;

/// Every sample lies where the ray through it meets the ground, as far as the ground goes.
#[test]
fn distances_are_right_up_to_the_horizon() {
    let (width, height) = (3840u32, 600u32);
    let mut scene = Scene::empty();
    let camera = Camera { lens: 0.05, sensor: 0.036, clip_end: 10_000.0, ..Camera::default() };
    let eye = scene.add_object("Eye", ObjectData::Camera(camera));
    let object = scene.object_mut(eye).unwrap();
    (object.location, object.rotation) = (Vec3::new(3.0, -7.0, HEIGHT as f32), Vec3::new(88.0, 4.0, 25.0));
    scene.camera = Some(eye);
    (scene.render.width, scene.render.height) = (width, height);
    scene.add_object("Ground", ObjectData::mesh(Primitive::Plane { size: 4000.0 }.build().unwrap()));
    let canvas = render_camera_with(&scene, &RenderOptions { samples: 1, shadows: false, ambient_occlusion: false }).unwrap();
    let turned = Mat3::from_mat4(camera_view(&scene, eye).unwrap().fit(width, height, width, height).view.inverse()).as_dmat3();
    let across = |at: u32, of: u32| (f64::from(at) + 0.5 - f64::from(of) / 2.0) / f64::from(width) * 0.036 / 0.05;
    let (mut worst, mut seen) = (0.0f64, 0);
    for y in 0..height {
        for x in 0..width {
            let ray = turned * DVec3::new(across(x, width), -across(y, height), -1.0);
            let far = -HEIGHT / ray.z;
            if far > 0.0 && far < 1500.0 {
                let found = f64::from(canvas.depth[(y * width + x) as usize]);
                // Nearer the horizon a hair's breadth of the picture is a long way.
                worst = worst.max((HEIGHT / found - HEIGHT / far).abs());
                seen += 1;
            }
        }
    }
    assert!(seen > 100_000, "{seen}");
    assert!(worst < 4e-6, "off by {worst} of the picture's height at a metre");
}
