//! Camera samples of a flat metal plate and a narrow luminous strip in the world.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::{AlphaMode, Camera, Image, ObjectData, Primitive, Scene, glam::Vec3, hdr};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};

fn plate(size: f32) -> Scene {
    let mut scene = Scene::empty();
    let metal = scene.add_material("Silver");
    let finish = scene.material_mut(metal).unwrap();
    finish.base_color = [0.85, 0.85, 0.85, 1.0];
    finish.metallic = 1.0;
    finish.roughness = 0.03;
    let plane = scene.add_object("Plate", ObjectData::mesh(Primitive::Plane { size }.build().unwrap()));
    let surface = scene.object_mut(plane).unwrap();
    surface.rotation.y = 90.0;
    surface.material = Some(metal);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { lens: 0.05, sensor: 0.036, ..Camera::default() }));
    let eye = scene.object_mut(camera).unwrap();
    eye.location = Vec3::X * 5.0;
    eye.rotation = Vec3::new(90.0, 0.0, 90.0);
    scene.camera = Some(camera);
    scene.world.strength = 1.0;
    scene.render.width = 240;
    scene.render.height = 132;
    scene
}

fn world(scene: &mut Scene, flat: bool) {
    let rgb: Vec<[f32; 3]> = (0..256 * 128)
        .map(|i| {
            [if flat {
                0.5
            } else if (127..=128).contains(&(i % 256)) {
                1.0
            } else {
                0.0
            }; 3]
        })
        .collect();
    let hash = scene.add_image(Image::new("Strip.hdr", hdr::encode(256, 128, &rgb)).unwrap());
    scene.world.image = Some(hash);
}

fn picture(scene: &Scene, cache: &mut MeshCache) -> Canvas {
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    render_camera_passes(scene, &options, cache).unwrap()
}

fn profile(canvas: &Canvas) -> (f32, usize) {
    let row = (0..canvas.width).map(|x| canvas.pixel(x, 66).unwrap()[0]);
    let peak = row.clone().fold(0.0_f32, f32::max);
    (peak, row.filter(|p| *p >= peak * 0.5).count())
}

#[test]
fn a_panel_broadens_as_the_surface_gets_rougher() {
    let mut scene = plate(1.9);
    world(&mut scene, false);
    let mut cache = MeshCache::new();
    let silver = scene.object_named("Plate").unwrap().material.unwrap();
    let sharp = picture(&scene, &mut cache);
    scene.material_mut(silver).unwrap().roughness = 0.32;
    let soft = picture(&scene, &mut cache);
    let (peak, width) = profile(&sharp);
    let (dim, broad) = profile(&soft);
    assert!(peak > 0.5 && dim > 0.0 && dim < peak, "{peak} {dim}");
    assert!(width > 1 && broad > width * 2, "{width} {broad}");
    assert_eq!(sharp.pixel(2, 2), soft.pixel(2, 2));
    scene.world.rotation = 180.0;
    let turned = picture(&scene, &mut cache);
    assert!(turned.pixel(120, 66).unwrap()[0] < dim * 0.25);
    assert_eq!(turned.color, picture(&scene, &mut MeshCache::new()).color);
}

#[test]
fn a_plate_has_no_cracks_or_double_coverage() {
    let mut scene = plate(8.0);
    world(&mut scene, true);
    let mut cache = MeshCache::new();
    let silver = scene.object_named("Plate").unwrap().material.unwrap();
    for roughness in [0.03, 0.3, 0.62, 1.0] {
        scene.material_mut(silver).unwrap().roughness = roughness;
        let image = picture(&scene, &mut cache);
        assert!(image.depth.iter().all(|d| d.is_finite() && (*d - 5.0).abs() < 0.001));
        assert!(image.color.iter().all(|p| (p[0] - 0.425).abs() < 0.003));
    }
    let sheet = scene.material_mut(silver).unwrap();
    sheet.alpha_mode = AlphaMode::Blend;
    sheet.base_color = [0.0, 0.0, 0.0, 0.25];
    let glass = picture(&scene, &mut cache);
    assert!(glass.color.iter().all(|p| (p[0] - 0.375).abs() < 0.003));
}

#[test]
fn cached_shadows_follow_lights_and_casters() {
    let mut scene = Scene::starter();
    scene.render.width = 96;
    scene.render.height = 54;
    let floor = scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 12.0 }.build().unwrap()));
    scene.object_mut(floor).unwrap().location.z = -1.1;
    let lamp = scene.object_named("Light").unwrap().id;
    let cube = scene.object_named("Cube").unwrap().id;
    let options = RenderOptions { samples: 1, shadows: true, ambient_occlusion: false };
    let mut cache = MeshCache::new();
    for change in 0..4 {
        match change {
            1 => {
                if let ObjectData::Light(light) = &mut scene.object_mut(lamp).unwrap().data {
                    light.color = Vec3::new(0.7, 0.1, 0.25);
                    light.power *= 0.6;
                }
            }
            2 => scene.object_mut(lamp).unwrap().location.x *= -1.0,
            3 => scene.object_mut(cube).unwrap().location.x += 0.6,
            _ => {}
        }
        let cached = render_camera_passes(&scene, &options, &mut cache).unwrap();
        let cold = render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap();
        assert_eq!(cached.color, cold.color);
    }
}
