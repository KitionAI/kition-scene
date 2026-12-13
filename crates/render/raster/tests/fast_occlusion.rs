//! An alpha cutout must agree in the depth and colour draws.
#![allow(clippy::unwrap_used)]
use kition_scene_model::{AlphaMode, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{RenderOptions, render_camera_with};

#[test]
fn a_cut_out_cube_does_not_block_the_sky_above_the_floor() {
    let mut scene = Scene::starter();
    scene.render.width = 192;
    scene.render.height = 108;
    scene.render.ambient_occlusion.enabled = true;
    scene.world.color = Vec3::splat(0.6);
    scene.world.strength = 1.0;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(cube).unwrap().location.z = 1.0;
    let id = scene.object(cube).unwrap().material.unwrap();
    let material = scene.material_mut(id).unwrap();
    material.alpha_mode = AlphaMode::Clip;
    material.alpha_cutoff = 0.5;
    material.base_color = [1.0, 0.0, 0.0, 0.0];
    scene.add_object("Floor", ObjectData::Mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    let options = RenderOptions { samples: 2, shadows: false, ambient_occlusion: true };
    let drawn = render_camera_with(&scene, &options).unwrap();
    scene.object_mut(cube).unwrap().hidden = true;
    let absent = render_camera_with(&scene, &options).unwrap();
    assert_eq!(drawn.depth, absent.depth);
    assert_eq!(drawn.to_rgba8(), absent.to_rgba8());
    scene.object_mut(cube).unwrap().hidden = false;
    scene.material_mut(id).unwrap().base_color = [1.0, 0.0, 0.0, 1.0];
    let solid = render_camera_with(&scene, &options).unwrap();
    assert_ne!(solid.depth, absent.depth);
    assert_ne!(solid.to_rgba8(), absent.to_rgba8());
}

#[test]
fn the_depth_draw_preserves_colour_and_picking_when_the_sky_is_unoccluded() {
    let mut scene = Scene::starter();
    scene.render.width = 130;
    scene.render.height = 78;
    scene.render.ambient_occlusion.enabled = true;
    scene.render.ambient_occlusion.strength = 0.0;
    scene.add_object("Floor", ObjectData::Mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    for samples in [1, 2] {
        let draw = |ambient_occlusion| render_camera_with(&scene, &RenderOptions { samples, shadows: false, ambient_occlusion }).unwrap();
        let before = draw(false);
        let after = draw(true);
        assert_eq!(after.depth, before.depth);
        assert_eq!(after.object, before.object);
        assert_eq!(after.face, before.face);
        assert_eq!(after.color, before.color);
    }
}
