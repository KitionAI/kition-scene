//! A polished plate and a light seen along the optical axis. No indirect
//! lighting, shadows, clipping at white or depth of field in this measurement.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};

fn plate(kind: LightKind, radius: f32, angle: f32, scale: Vec3, height: f32) -> Canvas {
    let mut scene = Scene::empty();
    let material = scene.add_material("Polished");
    let metal = scene.material_mut(material).unwrap();
    metal.metallic = 1.0;
    metal.roughness = 0.135;
    let plate = scene.add_object("Plate", ObjectData::Mesh(Primitive::Plane { size: 6.0 }.build().unwrap()));
    scene.object_mut(plate).unwrap().material = Some(material);
    let light = scene.add_object("Strip", ObjectData::Light(Light { radius, power: 10.0, spot_size: 90.0, ..Light::new(kind) }));
    let lamp = scene.object_mut(light).unwrap();
    lamp.location = Vec3::Z * height;
    lamp.rotation.z = angle;
    lamp.scale = scale;
    let camera = scene.add_object("Lens", ObjectData::Camera(Camera { lens: 0.05, sensor: 0.036, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 5.0;
    scene.camera = Some(camera);
    scene.world.strength = 0.0;
    scene.render.width = 181;
    scene.render.height = 181;
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap()
}

fn red(image: &Canvas, dx: u32, dy: u32) -> f32 {
    image.pixel(90 + dx, 90 + dy).unwrap()[0]
}

#[test]
fn a_strip_turns_its_highlight_without_changing_the_plate() {
    let strip = |angle| plate(LightKind::Area, 1.0, angle, Vec3::new(2.8, 0.32, 1.0), 4.0);
    let horizontal = strip(0.0);
    let vertical = strip(90.0);
    let peak = red(&horizontal, 0, 0);
    assert!(peak > 0.0);
    assert!(red(&horizontal, 18, 0) > peak * 0.2);
    assert!(red(&horizontal, 0, 18) < peak * 0.02);
    assert!(red(&vertical, 18, 0) < peak * 0.02);
    assert!(red(&vertical, 0, 18) > peak * 0.2);
    assert!((red(&vertical, 0, 0) - peak).abs() < peak * 0.001);
    assert_eq!(horizontal.depth, vertical.depth);
    assert_eq!(horizontal.color, strip(0.0).color);
}

#[test]
fn larger_spheres_trade_peak_intensity_for_width_at_fixed_power() {
    for kind in [LightKind::Point, LightKind::Spot] {
        let small = plate(kind, 0.0, 0.0, Vec3::ONE, 4.0);
        let large = plate(kind, 1.0, 0.0, Vec3::ONE, 4.0);
        let centre = red(&large, 0, 0);
        assert!(centre > 0.0 && centre < red(&small, 0, 0) * 0.5);
        assert!(red(&large, 15, 0) > centre * 0.2);
        assert!(red(&large, 15, 0) > red(&small, 15, 0));
        assert!((red(&large, 15, 0) - red(&large, 0, 15)).abs() < centre * 0.001);
    }
}

#[test]
fn a_sun_or_zero_size_ignores_the_shape_and_near_emitters_stay_finite() {
    let scale = Vec3::new(3.0, 0.25, 1.0);
    for kind in [LightKind::Area, LightKind::Sun] {
        let a = plate(kind, 0.0, 0.0, Vec3::ONE, 4.0);
        let b = plate(kind, 0.0, 0.0, scale, 4.0);
        assert_eq!(a.color, b.color);
    }
    for kind in [LightKind::Area, LightKind::Point, LightKind::Spot] {
        let near = plate(kind, 4.0, 30.0, scale, 0.0001);
        assert!(near.color.iter().flatten().all(|c| c.is_finite() && *c >= 0.0));
    }
}

#[test]
fn area_light_power_is_distributed_over_the_projected_hemisphere() {
    // The integral of cosine over a hemisphere is π, versus 4π for a point source.
    let point = red(&plate(LightKind::Point, 0.0, 0.0, Vec3::ONE, 4.0), 0, 0);
    let area = red(&plate(LightKind::Area, 0.001, 0.0, Vec3::ONE, 4.0), 0, 0);
    assert!(point > 0.0);
    assert!((area / point - 4.0).abs() < 0.01);
}

#[test]
fn surface_reflectance_matches_the_dielectric_index() {
    let highlight = |ior| {
        let mut scene = Scene::empty();
        let material = scene.add_material("Dark");
        let surface = scene.material_mut(material).unwrap();
        surface.base_color = [0., 0., 0., 1.];
        surface.ior = ior;
        let target = scene.add_object("Sample", ObjectData::Mesh(Primitive::Plane { size: 4. }.build().unwrap()));
        scene.object_mut(target).unwrap().material = Some(material);
        let light = scene.add_object("Source", ObjectData::Light(Light { radius: 0., power: 10., ..Light::new(LightKind::Point) }));
        scene.object_mut(light).unwrap().location = Vec3::Z * 2.;
        let camera = scene.add_object("Lens", ObjectData::Camera(Camera::default()));
        scene.object_mut(camera).unwrap().location = Vec3::Z * 3.;
        scene.camera = Some(camera);
        scene.world.strength = 0.;
        scene.render.width = 33;
        scene.render.height = 33;
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().pixel(16, 16).unwrap()[0]
    };
    let peak = highlight(1.5);
    assert!(peak > 0.);
    assert!(highlight(1.) < peak * 0.001);
    assert!((highlight(2.) / peak - 25. / 9.).abs() < 0.01);
}

#[test]
fn fibre_sheen_scatter_is_coloured_and_needs_light() {
    let mut scene = Scene::empty();
    let material = scene.add_material("Cloth");
    let surface = scene.material_mut(material).unwrap();
    surface.ior = 1.;
    surface.base_color = [0., 0., 0., 1.];
    let mut data = serde_json::to_value(&*surface).unwrap();
    data["sheenColor"] = serde_json::json!({"rgbFloat":[0.2,0.1,0.]});
    data["sheenRoughness"] = serde_json::json!(0.8);
    *surface = serde_json::from_value(data).unwrap();
    let target = scene.add_object("Cloth", ObjectData::Mesh(Primitive::Plane { size: 4. }.build().unwrap()));
    scene.object_mut(target).unwrap().material = Some(material);
    let camera = scene.add_object("Lens", ObjectData::Camera(Camera::default()));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 3.;
    scene.camera = Some(camera);
    scene.world.strength = 0.;
    scene.render.width = 33;
    scene.render.height = 33;
    let light = scene.add_object("Light", ObjectData::Light(Light { radius: 0., power: 10., ..Light::new(LightKind::Point) }));
    let mut sample = |position| {
        scene.object_mut(light).unwrap().location = position;
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().pixel(16, 16).unwrap()
    };
    let behind = sample(-Vec3::Z);
    let side = sample(Vec3::new(2., 0., 1.));
    assert_eq!(behind[0], 0.);
    assert!(side[0] > side[1] && side[1] > side[2]);
    assert!((side[0] / side[1] - 2.).abs() < 1e-4);
}
