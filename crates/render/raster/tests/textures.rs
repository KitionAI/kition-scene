//! Image textures on surfaces: where texels land, and mip levels far away.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Image, ObjectData, Primitive, Scene};
use kition_scene_raster::{RenderOptions, render_camera_with};

fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(rgba).unwrap();
    out
}

/// A plane under a camera looking straight down, its material showing `image`.
fn textured_plane(image: Vec<u8>) -> Scene {
    let mut scene = Scene::empty();
    let plane = scene.add_object("Plane", ObjectData::Mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let material = scene.add_material("Checker");
    let hash = scene.add_image(Image::new("checker.png", image).unwrap());
    scene.material_mut(material).unwrap().base_color = [1.0; 4];
    scene.material_mut(material).unwrap().base_color_texture = Some(hash);
    scene.object_mut(plane).unwrap().material = Some(material);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 2.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::new(0.0, 0.0, 5.0);
    scene.camera = Some(camera);
    scene.render.width = 64;
    scene.render.height = 64;
    scene
}

#[test]
fn texels_land_where_the_coordinates_put_them() {
    // Top row red, green; bottom row blue, white. V runs up, so the top row is at +Y.
    let image = png(2, 2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]);
    let scene = textured_plane(image);
    let canvas = render_camera_with(&scene, &RenderOptions { shadows: false, ambient_occlusion: false, samples: 1 }).unwrap();
    let rgba = canvas.to_rgba8();
    let at = |x: usize, y: usize| [rgba[(y * 64 + x) * 4], rgba[(y * 64 + x) * 4 + 1], rgba[(y * 64 + x) * 4 + 2]];
    let strongest = |pixel: [u8; 3]| (0..3).max_by_key(|channel| pixel[*channel]).unwrap();
    assert_eq!(strongest(at(16, 16)), 0, "top left is red: {:?}", at(16, 16));
    assert_eq!(strongest(at(48, 16)), 1, "top right is green: {:?}", at(48, 16));
    assert_eq!(strongest(at(16, 48)), 2, "bottom left is blue: {:?}", at(16, 48));
    let white = at(48, 48);
    assert!(white[0] > 100 && white[0].abs_diff(white[1]) < 8 && white[1].abs_diff(white[2]) < 8, "bottom right is white: {white:?}");
}

#[test]
fn far_away_a_fine_checker_averages_to_grey() {
    // 256 × 256 one-pixel checker on a plane 64 pixels wide: the mip level must average it.
    let mut rgba = Vec::with_capacity(256 * 256 * 4);
    for y in 0..256 {
        for x in 0..256 {
            let value = if (x + y) % 2 == 0 { 255 } else { 0 };
            rgba.extend([value, value, value, 255]);
        }
    }
    let scene = textured_plane(png(256, 256, &rgba));
    let canvas = render_camera_with(&scene, &RenderOptions { shadows: false, ambient_occlusion: false, samples: 1 }).unwrap();
    let bytes = canvas.to_rgba8();
    let values: Vec<u8> = (20..44).flat_map(|y| (20..44).map(move |x| (y, x))).map(|(y, x)| bytes[(y * 64 + x) * 4]).collect();
    let (low, high) = (values.iter().min().unwrap(), values.iter().max().unwrap());
    assert!(high - low < 24, "no moiré: {low}..{high}");
}

#[test]
fn specular_mask_weights_each_channel_without_tinting_the_base() {
    use kition_scene_model::{Light, LightKind};
    let mut scene = textured_plane(png(2, 1, &[32, 64, 128, 255, 128, 64, 32, 255]));
    let surface = &mut scene.materials[0];
    let mut data = serde_json::to_value(&*surface).unwrap();
    data["specularTexture"] = data["baseColorTexture"].take();
    *surface = serde_json::from_value(data).unwrap();
    surface.base_color = [0., 0., 0., 1.];
    scene.world.strength = 0.;
    let light = scene.add_object("Spot", ObjectData::Light(Light { radius: 0., power: 10., ..Light::new(LightKind::Point) }));
    scene.object_mut(light).unwrap().location = Vec3::Z * 2.;
    let options = RenderOptions { shadows: false, ambient_occlusion: false, samples: 1 };
    let canvas = render_camera_with(&scene, &options).unwrap();
    let left = canvas.pixel(16, 32).unwrap();
    let right = canvas.pixel(47, 32).unwrap();
    assert!(left[0] > 0. && left[2] > 3.5 * left[0]);
    assert!(right[2] > 0. && right[0] > 3.5 * right[2]);
    assert!((left[1] - right[1]).abs() < 1e-5);
}

#[test]
fn layers_in_one_mesh_blend_in_depth_order_across_opaque_texels() {
    use kition_scene_model::{AlphaMode, glam::Vec2};
    let picture = |layers: [usize; 3]| {
        let mut scene = textured_plane(png(4, 1, &[255, 0, 0, 128, 0, 255, 0, 64, 0, 0, 255, 255, 0, 0, 0, 0]));
        scene.materials[0].alpha_mode = AlphaMode::Blend;
        let plane = scene.object_named("Plane").unwrap().id;
        let mut mesh = kition_scene_model::Mesh::default();
        for slot in layers {
            let mut sheet = Primitive::Plane { size: 2. }.build().unwrap();
            for p in &mut sheet.positions {
                p.z = 1. - slot as f32;
            }
            sheet.uvs = vec![vec![Vec2::new((slot as f32 + 0.5) / 4., 0.5); 4]];
            mesh.append(&sheet);
        }
        scene.object_mut(plane).unwrap().data = ObjectData::Mesh(mesh);
        let canvas = render_camera_with(&scene, &RenderOptions { shadows: false, ambient_occlusion: false, samples: 1 }).unwrap();
        let sample = canvas.pixel(30, 32).unwrap();
        assert!(sample[0] > 0. && sample[1] > 0. && sample[2] > 0., "all layers visible {sample:?}");
        assert!((canvas.depth[32 * 64 + 30] - 6.).abs() < 1e-5);
        assert_eq!(canvas.face[32 * 64 + 30] as usize, layers.iter().position(|v| *v == 0).unwrap());
        sample
    };
    let expected = picture([2, 1, 0]);
    for order in [[0, 1, 2], [2, 0, 1], [1, 0, 2], [0, 2, 1], [1, 2, 0]] {
        assert_eq!(picture(order), expected);
    }
}

#[test]
fn emission_map_contributes_linear_radiance_without_changing_coverage() {
    let mut scene = textured_plane(png(2, 1, &[255, 128, 0, 0, 0, 128, 255, 255]));
    let surface = &mut scene.materials[0];
    let mut data = serde_json::to_value(&*surface).unwrap();
    data["emissionTexture"] = data["baseColorTexture"].take();
    *surface = serde_json::from_value(data).unwrap();
    surface.base_color = [0., 0., 0., 1.];
    surface.alpha_mode = kition_scene_model::AlphaMode::Blend;
    surface.emission = Vec3::new(1., 0.5, 0.25);
    surface.emission_strength = 2.;
    let mut cache = kition_scene_raster::MeshCache::new();
    let opts = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    let hdr = kition_scene_raster::render_camera_passes(&scene, &opts, &mut cache).unwrap();
    let a = hdr.pixel(16, 32).unwrap();
    let b = hdr.pixel(47, 32).unwrap();
    assert!(a[0] > 1.95 && a[2] < 0.01 && b[2] > 0.48 && b[0] < 0.04, "{a:?}, {b:?}");
    assert!((a[1] - 0.21586).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-6);
    assert_eq!(a[3], 1.);
}

#[test]
fn mip_transition_blends_adjacent_footprints_in_linear_light() {
    use kition_scene_model::glam::Vec2;
    use kition_scene_raster::texture::Texture;
    let rgba = [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255];
    let tex = Texture::new(&Image::new("checker.png", png(2, 2, &rgba)).unwrap(), true).unwrap();
    let sample = |lod: f32| tex.sample(Vec2::new(0.25, 0.75), lod.exp2() / 2.).x;
    assert_eq!(sample(0.), 1.);
    assert_eq!(sample(1.), 0.5);
    let (a, b) = (sample(0.499), sample(0.501));
    assert!((a - b).abs() < 0.002, "jump from {a} to {b}");
    assert!((sample(0.5) - 0.75).abs() < 1e-5);
    assert_eq!(sample(64.), 0.5);
}

#[test]
fn mip_transition_keeps_odd_border_texels_and_the_image_average() {
    use kition_scene_model::glam::Vec2;
    use kition_scene_raster::texture::Texture;
    for (w, h) in [(3, 1), (1, 5), (7, 9), (3, 4), (8, 5)] {
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if x + 1 == w || y + 1 == h && h > 1 && w > 1 {
                    pixels[((y * w + x) * 4) as usize] = 255;
                }
                pixels[((y * w + x) * 4 + 1) as usize] = if y + 1 == h { 255 } else { 0 };
            }
        }
        let tex = Texture::new(&Image::new("edge.png", png(w, h, &pixels)).unwrap(), false).unwrap();
        let far = tex.sample(Vec2::splat(0.5), 128.);
        for (i, component) in [far.x, far.y].into_iter().enumerate() {
            let expected = pixels.iter().skip(i).step_by(4).map(|v| f32::from(*v)).sum::<f32>() / (255. * (w * h) as f32);
            assert!((component - expected).abs() < 1e-5, "{w}x{h}: {component} != {expected}");
        }
    }
}
