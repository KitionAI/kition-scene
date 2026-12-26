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
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Plane { size }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.rotation.y = 90.0;
    object.location.x = x;
    object.material = Some(material);
    (id, material)
}

fn setup() -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 0.05, sensor: 0.036, ..Camera::default() }));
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
fn landscape_reflects_animated_detail_outside_the_camera() {
    use kition_scene_model::scene::Procedural;
    let mut scene = setup();
    let (plate, _) = card(&mut scene, "Mirror", 0., 8., Vec3::ZERO);
    let (_, source) = card(&mut scene, "Source", 6., 16., Vec3::splat(0.2));
    let mut cache = MeshCache::new();
    let plain = picture(&scene, &mut cache);
    scene.render.landscape = true;
    let still = picture(&scene, &mut cache);
    scene.material_mut(source).unwrap().procedural = Procedural::River;
    scene.go_to_frame(1.);
    let first = picture(&scene, &mut cache);
    assert!(first.object.iter().all(|id| *id == plate));
    assert_eq!(first.depth, still.depth);
    assert_ne!(first.color, still.color);
    scene.go_to_frame(16.);
    assert_ne!(first.color, picture(&scene, &mut cache).color);
    scene.go_to_frame(1.);
    assert_eq!(first.color, picture(&scene, &mut cache).color);
    assert_eq!(first.color, picture(&scene, &mut MeshCache::new()).color);
    scene.render.landscape = false;
    assert_eq!(plain.color, picture(&scene, &mut cache).color);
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

#[test]
fn roughness_spreads_an_off_camera_strip_beyond_its_sharp_outline() {
    let mut scene = setup();
    let (_, silver) = card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let (strip, _) = card(&mut scene, "Strip", 6.0, 0.25, Vec3::X * 4.0);
    scene.object_mut(strip).unwrap().scale.x = 12.0;
    let mut cache = MeshCache::new();
    let sharp = picture(&scene, &mut cache);
    scene.material_mut(silver).unwrap().roughness = 0.26;
    let satin = picture(&scene, &mut cache);
    let red = |image: &Canvas, x| image.pixel(x, 45).unwrap()[0];
    assert_eq!(sharp.depth, satin.depth);
    assert_eq!(sharp.object, satin.object);
    assert!(red(&satin, 80) < red(&sharp, 80));
    for x in [75, 85] {
        assert!(red(&satin, x) > red(&sharp, x) + 0.03, "the reflection must spread to column {x}");
    }
    assert!(red(&satin, 80) > red(&satin, 85));
    assert!(red(&satin, 85) > red(&satin, 90));
    assert_eq!(satin.color, picture(&scene, &mut cache).color);

    // Moving and masking a source must never leave a trail in a warm render.
    scene.object_mut(strip).unwrap().location.y = 0.9;
    let moved = picture(&scene, &mut cache);
    assert_eq!(moved.color, picture(&scene, &mut MeshCache::new()).color);
    assert!(red(&moved, 80) < 0.2);
}

#[test]
fn reflection_filter_stops_at_the_receiving_object_and_leaves_emission_sharp() {
    let mut scene = setup();
    for (name, y) in [("Left", -1.0), ("Right", 1.0)] {
        let (id, material) = card(&mut scene, name, 0.0, 2.0, Vec3::ZERO);
        scene.object_mut(id).unwrap().location.y = y;
        scene.material_mut(material).unwrap().roughness = 0.28;
    }
    let mut cache = MeshCache::new();
    let empty = picture(&scene, &mut cache);
    let (strip, _) = card(&mut scene, "Light", 6.0, 0.3, Vec3::X * 4.0);
    scene.object_mut(strip).unwrap().location.y = -0.24;
    let lit = picture(&scene, &mut cache);
    assert!(lit.pixel(78, 45).unwrap()[0] > 0.2);
    assert_eq!(lit.pixel(81, 45), empty.pixel(81, 45));
    let (bar, paint) = card(&mut scene, "Front", 0.8, 0.06, Vec3::Y * 3.0);
    // A foreground overlay covers the receiver without joining the reflected scene.
    scene.material_mut(paint).unwrap().alpha_mode = AlphaMode::Blend;
    let front = picture(&scene, &mut cache);
    for x in 70..90 {
        let green = front.pixel(x, 45).unwrap()[1];
        if front.object[45 * 161 + x as usize] == bar {
            assert!(green >= 3.0);
        } else {
            assert_eq!(green, lit.pixel(x, 45).unwrap()[1]);
        }
    }
}

#[test]
fn changing_sample_density_keeps_the_reflected_edge_soft_and_the_mask_current() {
    let mut scene = setup();
    let (_, metal) = card(&mut scene, "Satin", 0.0, 8.0, Vec3::ZERO);
    scene.material_mut(metal).unwrap().roughness = 0.26;
    let (strip, paint) = card(&mut scene, "Strip", 6.0, 0.25, Vec3::X * 4.0);
    scene.object_mut(strip).unwrap().scale.x = 12.0;
    let mut cache = MeshCache::new();
    for samples in [2, 3, 4] {
        let options = RenderOptions { samples, shadows: false, ambient_occlusion: false };
        let draw = |s: &Scene, c: &mut MeshCache| render_camera_passes(s, &options, c).unwrap();
        scene.material_mut(paint).unwrap().alpha_mode = AlphaMode::Opaque;
        let image = draw(&scene, &mut cache);
        for x in [75, 85] {
            assert!(image.pixel(x, 45).unwrap()[0] > 0.13, "column {x} at {samples} samples");
        }
        let surface = scene.material_mut(paint).unwrap();
        surface.alpha_mode = AlphaMode::Clip;
        surface.alpha_cutoff = 0.5;
        surface.base_color[3] = 0.0;
        let masked = draw(&scene, &mut cache);
        assert_eq!(masked.color, draw(&scene, &mut MeshCache::new()).color);
        assert!(masked.pixel(80, 45).unwrap()[0] < 0.2);
    }
}

#[test]
fn satin_strip_tracks_the_mirror_projection_at_every_sample_density() {
    let mut scene = setup();
    let (_, silver) = card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    scene.material_mut(silver).unwrap().roughness = 0.26;
    let (strip, _) = card(&mut scene, "Band", 6.0, 0.267, Vec3::X * 2.0);
    scene.object_mut(strip).unwrap().scale.x = 12.0;
    let mut cache = MeshCache::new();
    for samples in 1..=4 {
        let options = RenderOptions { samples, shadows: false, ambient_occlusion: false };
        for offset in [-0.41, -0.14, 0.0, 0.32, 0.61] {
            // The virtual strip is 5 + 6 metres from the eye.
            scene.object_mut(strip).unwrap().location.y = offset * 11.0 * 36.0 / (161.0 * 50.0);
            let image = render_camera_passes(&scene, &options, &mut cache).unwrap();
            let mut energy = 0.0;
            let mut moment = 0.0;
            for y in 39..52 {
                for x in 60..101 {
                    let [r, g, _, _] = image.pixel(x, y).unwrap();
                    let red = (r - g).max(0.0);
                    energy += red;
                    moment += red * (x as f32 - 80.0);
                }
            }
            assert!(energy > 1.0);
            let actual = moment / energy;
            assert!((actual - offset).abs() < 0.25, "{samples} samples, expected {offset}, got {actual}");
        }
    }
}

#[test]
fn camera_samples_keep_the_nearest_surface_identity_at_a_silhouette() {
    let mut scene = setup();
    let (plate, _) = card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let (front, _) = card(&mut scene, "Front", 1.0, 1.0, Vec3::ZERO);
    scene.object_mut(front).unwrap().location.y = -0.5;
    card(&mut scene, "Strip", 6.0, 0.3, Vec3::X);
    let mut cache = MeshCache::new();
    for samples in 2..=4 {
        let options = RenderOptions { samples, shadows: false, ambient_occlusion: false };
        let image = render_camera_passes(&scene, &options, &mut cache).unwrap();
        // The left half of the centre pixel is on the front plate.
        for (x, id, depth) in [(80, front, 4.0), (81, plate, 5.0)] {
            let slot = 45 * 161 + x;
            assert!((image.depth[slot] - depth).abs() < 0.001);
            assert_eq!(image.object[slot], id);
            assert_eq!(image.face[slot], 0);
        }
    }
}

// Bright greens: the landscape lifts dark ones, and a mean is then no longer the mean of two pictures.
const CYAN: Vec3 = Vec3::new(0.0, 1.0, 1.0);
const YELLOW: Vec3 = Vec3::new(1.0, 1.0, 0.0);

/// Lets half of what is behind the card through.
fn veil(scene: &mut Scene, material: Id) {
    let finish = scene.material_mut(material).unwrap();
    finish.alpha_mode = AlphaMode::Blend;
    finish.base_color[3] = 0.5;
}

fn close(found: [f32; 4], expected: [f32; 3]) {
    assert!(found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.02), "{found:?}, not {expected:?}");
}

#[test]
fn a_landscape_reflects_what_is_behind_a_blended_card_through_it() {
    let mut scene = setup();
    scene.render.landscape = true;
    card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let mut cache = MeshCache::new();
    let centre = |s: &Scene, c: &mut MeshCache| picture(s, c).pixel(80, 45).unwrap();
    card(&mut scene, "Cyan", 8.0, 2.0, CYAN);
    let behind = centre(&scene, &mut cache);
    let (yellow, finish) = card(&mut scene, "Yellow", 6.0, 2.0, YELLOW);
    let solid = centre(&scene, &mut cache);
    veil(&mut scene, finish);
    close(centre(&scene, &mut cache), std::array::from_fn(|c| (solid[c] + behind[c]) * 0.5));
    // Behind the solid card it is hidden, and nothing of it stays in a warm render.
    scene.object_mut(yellow).unwrap().location.x = 9.0;
    assert_eq!(centre(&scene, &mut cache), behind);
    assert_eq!(centre(&scene, &mut MeshCache::new()), behind);
}

#[test]
fn a_landscape_reflects_blended_cards_over_each_other_and_over_the_sky() {
    let mut scene = setup();
    scene.render.landscape = true;
    card(&mut scene, "Plate", 0.0, 8.0, Vec3::ZERO);
    let mut cache = MeshCache::new();
    let centre = |s: &Scene, c: &mut MeshCache| picture(s, c).pixel(80, 45).unwrap();
    let sky = centre(&scene, &mut cache);
    let (_, far) = card(&mut scene, "Cyan", 8.0, 2.0, CYAN);
    let cyan = centre(&scene, &mut cache);
    let (_, near) = card(&mut scene, "Yellow", 6.0, 2.0, YELLOW);
    let yellow = centre(&scene, &mut cache);
    veil(&mut scene, far);
    veil(&mut scene, near);
    close(centre(&scene, &mut cache), std::array::from_fn(|c| yellow[c] * 0.5 + cyan[c] * 0.25 + sky[c] * 0.25));
}
