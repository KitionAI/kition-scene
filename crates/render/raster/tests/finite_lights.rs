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
    let plate = scene.add_object("Plate", ObjectData::mesh(Primitive::Plane { size: 6.0 }.build().unwrap()));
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
        let target = scene.add_object("Sample", ObjectData::mesh(Primitive::Plane { size: 4. }.build().unwrap()));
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
    let target = scene.add_object("Cloth", ObjectData::mesh(Primitive::Plane { size: 4. }.build().unwrap()));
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

#[test]
fn area_sheen_includes_light_away_from_the_optical_axis() {
    let mut scene = Scene::empty();
    let material = scene.add_material("Velvet");
    let surface = scene.material_mut(material).unwrap();
    surface.ior = 1.;
    surface.base_color = [0., 0., 0., 1.];
    surface.sheen_color = Vec3::new(0.6, 0.3, 0.);
    surface.sheen_roughness = 0.86;
    let target = scene.add_object("Panel", ObjectData::mesh(Primitive::Plane { size: 2. }.build().unwrap()));
    scene.object_mut(target).unwrap().material = Some(material);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera::default()));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 3.;
    scene.camera = Some(camera);
    scene.world.strength = 0.;
    scene.render.width = 17;
    scene.render.height = 17;
    let light = scene.add_object("Softbox", ObjectData::Light(Light { radius: 1., power: 18., ..Light::new(LightKind::Area) }));
    let mut sample = |size: f32, height: f32, rotation: f32| {
        let lamp = scene.object_mut(light).unwrap();
        lamp.location = Vec3::Z * height;
        lamp.rotation.x = rotation;
        lamp.scale = Vec3::new(size, size, 1.);
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().pixel(8, 8).unwrap()
    };
    let narrow = sample(0.01, 2., 0.);
    let broad = sample(2., 2., 0.);
    assert!(broad[0] > 0.001 && narrow[0] < broad[0] * 0.01, "{narrow:?} -> {broad:?}");
    assert!((broad[0] - 2. * broad[1]).abs() < 1e-6 && broad[2] == 0.);
    assert_eq!(sample(2., 2., 180.)[0], 0.);
    assert_eq!(sample(2., -2., 180.)[0], 0.);
    let close = sample(2., 0.0001, 0.);
    assert!(close.iter().all(|v| v.is_finite()));
}

fn panel_peak(normals: Option<[u8; 6]>, roughness: f32, width: f32) -> f32 {
    let mut scene = Scene::empty();
    let id = scene.add_material("Glaze");
    let map = normals.map(|rgb| {
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
        }
        scene.add_image(kition_scene_model::Image::new("Tilt", data).unwrap())
    });
    let material = scene.material_mut(id).unwrap();
    material.roughness = roughness;
    material.ior = 1.5;
    material.normal_texture = map;
    material.base_color = [0., 0., 0., 1.];
    let mut mesh = Primitive::Plane { size: 2. }.build().unwrap();
    for uv in mesh.uvs.iter_mut().flatten() {
        uv.x = (uv.x - 0.5) * 64. + 0.5;
        uv.y = (uv.y - 0.5) * 64. + 0.5;
    }
    let plate = scene.add_object("Tile", ObjectData::mesh(mesh));
    scene.object_mut(plate).unwrap().material = Some(id);
    let power = 4. * std::f32::consts::PI.powi(2);
    let lamp = scene.add_object("Panel", ObjectData::Light(Light { power, radius: width, ..Light::new(LightKind::Area) }));
    scene.object_mut(lamp).unwrap().location = Vec3::Z * 2.;
    let eye = scene.add_object("Eye", ObjectData::Camera(Camera::default()));
    scene.object_mut(eye).unwrap().location = Vec3::Z * 4.;
    scene.camera = Some(eye);
    scene.world.strength = 0.;
    scene.render.width = 17;
    scene.render.height = 17;
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().pixel(8, 8).unwrap()[0]
}

#[test]
fn dielectric_lobe_has_the_ggx_peak_at_normal_incidence() {
    // At unit diffuse irradiance the peak is F0 / (4 alpha²) with alpha = roughness².
    for roughness in [0.25_f32, 0.5, 1.] {
        let expected = 0.04 / (4. * roughness.powi(4));
        let peak = panel_peak(None, roughness, 0.001);
        assert!((peak - expected).abs() < 0.005 * expected, "roughness {roughness}: {peak} vs {expected}");
    }
    let narrow = panel_peak(None, 0.08, 0.1);
    let wide = panel_peak(None, 0.08, 2.);
    assert!(wide > 0. && wide < narrow * 0.05);
}

#[test]
fn normal_variance_preserves_spread_when_opposite_slopes_average_to_vertical() {
    let sample = |a, b, z| panel_peak(Some([a, 128, z, b, 128, z]), 0.2, 0.05);
    let flat = sample(128, 128, 255);
    let low = sample(160, 95, 251);
    let high = sample(218, 37, 218);
    assert!((flat / panel_peak(None, 0.2, 0.05) - 1.).abs() < 0.05);
    assert!(high > 0. && high < low && low < flat * 0.2, "flat {flat}, low {low}, high {high}");
}

#[test]
fn shadow_crossings_behind_the_receiver_do_not_dim_it() {
    use kition_scene_model::glam::Mat4;
    use kition_scene_raster::{
        Prepared,
        shadow::{CasterAlpha, ShadowMap, caster_bounds},
    };
    use std::sync::Arc;
    let pane = Arc::new(Prepared::new(Primitive::Plane { size: 4. }.build().unwrap()));
    let lamp = Vec3::Z * 6.;
    for reverse in [false, true] {
        let mut layers = [(3., 0.25), (2., 0.5), (1., 0.8)];
        if reverse {
            layers.reverse();
        }
        let casters = layers.map(|(z, _)| (pane.clone(), Mat4::from_translation(Vec3::Z * z)));
        let alphas = layers.map(|(_, alpha)| Some(CasterAlpha { alpha, texture: None, cutoff: None }));
        for (kind, radius, taps) in [(LightKind::Point, 0., 4), (LightKind::Area, 0.6, 4), (LightKind::Sun, 0.01, 4), (LightKind::Point, 0., 2)] {
            let map = ShadowMap::build(kind, lamp, Vec3::NEG_Z, 1., radius, caster_bounds(&casters), &casters, &alphas, 256, taps).unwrap();
            for (z, expected) in [(3.5, 1.), (2.5, 0.75), (1.5, 0.375), (0.5, 0.075)] {
                let light = map.visibility(Vec3::Z * z, Vec3::Z, Vec3::Z);
                assert!((light - expected).abs() < 1e-5, "{kind:?} at {z} in reverse order {reverse}: {light}");
            }
        }
    }
}

#[test]
fn hair_shadow_direction_is_independent_of_the_camera() {
    use kition_scene_model::{
        glam::Mat4,
        particles::{self, Cache, Kind, ParticleSystem, View},
    };
    use kition_scene_raster::{
        Prepared,
        shadow::{ShadowMap, caster_bounds},
    };
    use std::sync::Arc;
    let mut scene = Scene::empty();
    let id = scene.add_object("Emitter", ObjectData::mesh(Primitive::Plane { size: 2. }.build().unwrap()));
    let mut system = ParticleSystem::new("Strand", Kind::Hair);
    system.count = 1;
    system.segments = 2;
    system.strand_width = 0.24;
    system.tip_width = 0.24;
    system.close_tip = false;
    system.groomed = vec![vec![Vec3::Z, Vec3::Z * 2., Vec3::Z * 3.]];
    scene.object_mut(id).unwrap().particles.push(system);
    let lamp = Vec3::new(0., -4., 2.);
    let mut cache = Cache::new();
    for eye in [Vec3::X * 3., Vec3::Y * 3., Vec3::new(3., 4., 0.)] {
        let view = View { eye: Some(eye), ..View::default() };
        let realized = particles::realize(&scene, view, &mut cache).unwrap();
        let mesh = realized.scene.objects.last().unwrap().mesh().unwrap();
        let casters = [(Arc::new(Prepared::new(mesh.clone())), Mat4::IDENTITY)];
        for kind in [LightKind::Area, LightKind::Point, LightKind::Sun] {
            let map = ShadowMap::build(kind, lamp, Vec3::Y, 1., 0.05, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
            let p = Vec3::new(0., 0.4, 2.);
            assert!(map.visibility(p, Vec3::NEG_Y, Vec3::NEG_Y) < 0.01, "{kind:?} from {eye}");
            assert!(map.visibility(p + Vec3::X * 0.35, Vec3::NEG_Y, Vec3::NEG_Y) > 0.99);
        }
    }
}

#[test]
fn diffuse_fibre_albedo_integrates_over_projected_directions() {
    let mut scene = Scene::empty();
    let id = scene.add_material("Cloth");
    let surface = scene.material_mut(id).unwrap();
    surface.sheen_color = Vec3::new(0.8, 0.5, 0.2);
    for roughness in [0.4, 0.68, 1.] {
        surface.sheen_roughness = roughness;
        let fibre = kition_scene_shader::Sheen::new(surface);
        let diffuse = fibre.diffuse_albedo();
        let average = (0..128).map(|i| fibre.albedo(((i as f32 + 0.5) / 128.).sqrt())).sum::<Vec3>() / 128.;
        assert!((diffuse - average).abs().max_element() < 0.01, "{roughness}: {diffuse} vs {average}");
        assert!(diffuse.min_element() > 0. && diffuse.x > diffuse.y && diffuse.y > diffuse.z);
    }
}

fn side_panel(height: f32, rotation: f32, width: f32) -> f32 {
    let mut scene = Scene::empty();
    let id = scene.add_material("Chalk");
    let m = scene.material_mut(id).unwrap();
    m.ior = 1.;
    m.base_color = [1.; 4];
    let target = scene.add_object("Receiver", ObjectData::mesh(Primitive::Plane { size: 2. }.build().unwrap()));
    scene.object_mut(target).unwrap().material = Some(id);
    let power = 4. * std::f32::consts::PI.powi(2);
    let source = scene.add_object("Panel", ObjectData::Light(Light { radius: 1., power, ..Light::new(LightKind::Area) }));
    let lamp = scene.object_mut(source).unwrap();
    lamp.location = Vec3::new(2., 0., height);
    lamp.rotation.y = rotation;
    lamp.scale.x = width;
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera::default()));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 3.;
    scene.camera = Some(camera);
    scene.world.strength = 0.;
    scene.render.width = 17;
    scene.render.height = 17;
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    render_camera_passes(&scene, &options, &mut MeshCache::new()).unwrap().pixel(8, 8).unwrap()[0]
}

// Independent midpoint integration of the two projected cosines divided by distance squared.
fn diffuse_reference(height: f32, width: f32) -> f32 {
    const N: usize = 128;
    let mut sum = 0_f64;
    for i in 0..N {
        let z = f64::from(height) + f64::from(width) * ((i as f64 + 0.5) / N as f64 - 0.5);
        for j in 0..N {
            let y = (j as f64 + 0.5) / N as f64 - 0.5;
            sum += 8. * z.max(0.) / (4. + z * z + y * y).powi(2);
        }
    }
    (sum / (N * N) as f64) as f32
}

#[test]
fn panel_horizon_matches_visible_projected_area() {
    for (height, width) in [(-0.75, 2.), (-0.25, 2.), (0., 2.), (0.25, 2.), (1.5, 2.), (0., 0.5)] {
        let expected = diffuse_reference(height, width);
        let measured = side_panel(height, 90., width);
        assert!((measured - expected).abs() < 0.0001, "centre {height}, width {width}: {measured} vs {expected}");
    }
    assert_eq!(side_panel(-1.1, 90., 2.), 0.);
    assert_eq!(side_panel(0., -90., 2.), 0.);
}
