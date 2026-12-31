//! In fast renders the shadows of a sun that is seen under an angle have edges as wide as what casts
//! them is far away: over an edge the light falls off as the sun's disc goes down behind it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::cache::MeshCache;
use kition_scene_raster::{RenderOptions, render_camera_passes};

const SIZE: usize = 200;

/// The light on a floor, for each column of a picture `across` metres wide, as a share of what it is
/// without a shadow. A board `height` metres up covers all that is left of the middle.
fn over_the_edge(angle: f32, height: f32, across: f32) -> Vec<f32> {
    let draw = |board: bool| {
        let mut scene = Scene::empty();
        scene.world.color = Vec3::ZERO;
        (scene.render.width, scene.render.height) = (SIZE as u32, 8);
        scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 30.0 }.build().unwrap()));
        if board {
            // It stands beyond the frame's half, which the camera, under it, does not see.
            let id = scene.add_object("Board", ObjectData::mesh(Primitive::Plane { size: 10.0 }.build().unwrap()));
            scene.object_mut(id).unwrap().location = Vec3::new(-5.0, 0.0, height);
        }
        scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, radius: 0.0, angle, ..Light::new(LightKind::Sun) }));
        let camera = Camera { orthographic: true, ortho_scale: across, clip_start: 0.001, ..Camera::default() };
        let camera = scene.add_object("Camera", ObjectData::Camera(camera));
        scene.object_mut(camera).unwrap().location = Vec3::Z * height * 0.5;
        scene.camera = Some(camera);
        let options = RenderOptions { samples: 2, ambient_occlusion: false, shadows: true };
        render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap()
    };
    let (bare, shaded) = (draw(false), draw(true));
    (0..SIZE).map(|x| shaded.color[4 * SIZE + x][1] / bare.color[4 * SIZE + x][1]).collect()
}

#[test]
fn an_edge_is_as_soft_as_the_sun_is_wide_and_it_is_far() {
    for (angle, height) in [(1.2f32, 4.0f32), (6.0, 1.0), (6.0, 4.0), (20.0, 2.0)] {
        // The sun goes down behind the edge over this far to each side.
        let reach = height * (angle / 2.0).to_radians().tan();
        let across = 4.0 * reach;
        for (x, found) in over_the_edge(angle, height, across).into_iter().enumerate() {
            let at = (((x as f32 + 0.5) / SIZE as f32 - 0.5) * across / reach).clamp(-1.0, 1.0);
            // The part of a disc on one side of a line.
            let expected = 0.5 + (at * (1.0 - at * at).sqrt() + at.asin()) / std::f32::consts::PI;
            assert!((found - expected).abs() < 0.08, "{angle} degrees, {height} m up, {at} of the way: {found}, not {expected}");
        }
    }
}

#[test]
fn close_by_an_edge_stays_sharp() {
    // A finger's breadth over the floor the light comes back within three millimetres.
    let light = over_the_edge(6.0, 0.02, 0.1);
    assert!(light[..SIZE / 2 - 8].iter().all(|share| *share < 0.05), "{light:?}");
    assert!(light[SIZE / 2 + 8..].iter().all(|share| *share > 0.95), "{light:?}");
}

#[test]
fn a_point_has_the_edges_it_had() {
    let light = over_the_edge(0.0, 4.0, 0.4);
    let partly = light.iter().filter(|share| (0.02..0.98).contains(*share)).count();
    assert!(light[0] < 0.01 && light[SIZE - 1] > 0.99 && partly < 30, "{partly} {light:?}");
}
