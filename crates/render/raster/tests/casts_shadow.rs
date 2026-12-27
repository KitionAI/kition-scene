//! An object set to cast no shadow is still drawn and still shaded by others.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::view::camera_view;
use kition_scene_raster::{RenderOptions, render_camera_with};

/// A block from `min` to `max`.
fn block(scene: &mut Scene, name: &str, min: Vec3, max: Vec3) -> Id {
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Cube { size: 1.0 }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.location = (min + max) / 2.0;
    object.scale = max - min;
    id
}

/// Two shelves on a wall 8 m away, lit from above the camera at 45°: each shades the wall for
/// as far down as it stands out, and the upper one, which stands out further, shades the lower.
struct Shelves {
    scene: Scene,
    upper: Id,
}

const UNDER_UPPER: Vec3 = Vec3::new(0.0, 0.0, 2.5);
const ON_LOWER: Vec3 = Vec3::new(0.0, -0.3, 1.9);
const UNDER_LOWER: Vec3 = Vec3::new(0.0, 0.0, 1.7);
const OPEN: Vec3 = Vec3::new(0.0, 0.0, 0.9);

fn shelves() -> Shelves {
    let mut scene = Scene::starter();
    let old: Vec<_> = scene.objects.iter().map(|object| object.id).collect();
    scene.remove_objects(&old).unwrap();
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera::default()));
    let object = scene.object_mut(camera).unwrap();
    (object.location, object.rotation) = (Vec3::new(0.0, -8.0, 1.5), Vec3::new(90.0, 0.0, 0.0));
    scene.camera = Some(camera);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(45.0, 0.0, 0.0);
    (scene.render.width, scene.render.height) = (480, 270);
    scene.world.color = Vec3::splat(0.2);
    scene.world.strength = 1.0;
    block(&mut scene, "Wall", Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.4, 4.0));
    let upper = block(&mut scene, "Upper shelf", Vec3::new(-6.0, -1.5, 2.8), Vec3::new(6.0, 0.0, 3.0));
    block(&mut scene, "Lower shelf", Vec3::new(-6.0, -0.3, 1.8), Vec3::new(6.0, 0.0, 2.0));
    Shelves { scene, upper }
}

/// The light at each point of the picture.
fn seen(scene: &Scene, points: [Vec3; 4]) -> [f32; 4] {
    let canvas = render_camera_with(scene, &RenderOptions { samples: 1, shadows: true, ambient_occlusion: false }).unwrap();
    let (width, height) = (scene.render.width, scene.render.height);
    let projector = camera_view(scene, scene.camera.unwrap()).unwrap().fit(width, height, width, height);
    points.map(|point| {
        let at = projector.to_screen(projector.view_projection() * point.extend(1.0));
        let pixel = canvas.pixel(at.x as u32, at.y as u32).unwrap();
        pixel[0] + pixel[1] + pixel[2]
    })
}

#[test]
fn an_object_that_casts_no_shadow_leaves_what_is_behind_it_lit() {
    let Shelves { mut scene, upper } = shelves();
    let [under_upper, on_lower, _, open] = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    assert!(under_upper < open * 0.5, "beneath the shelf {under_upper}, open wall {open}");
    assert!(on_lower < open * 0.5, "the lower shelf's front {on_lower}, open wall {open}");

    scene.object_mut(upper).unwrap().casts_shadow = false;
    let [under_upper, on_lower, under_lower, open] = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    assert!((under_upper - open).abs() < open * 0.05, "beneath the shelf {under_upper}, open wall {open}");
    assert!((on_lower - open).abs() < open * 0.05, "the lower shelf's front {on_lower}, open wall {open}");
    assert!(under_lower < open * 0.5, "the lower shelf still shades the wall: {under_lower}, open wall {open}");
}

#[test]
fn an_object_that_casts_no_shadow_is_drawn_and_shaded_by_others() {
    let Shelves { mut scene, .. } = shelves();
    let lower = scene.object_named("Lower shelf").unwrap().id;
    let red = scene.add_material("Red");
    scene.material_mut(red).unwrap().base_color = [0.8, 0.0, 0.0, 1.0];
    scene.object_mut(lower).unwrap().material = Some(red);
    let before = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    scene.object_mut(lower).unwrap().casts_shadow = false;
    let after = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    assert_eq!(before[1], after[1], "its front stays in the upper shelf's shadow");
    scene.object_mut(lower).unwrap().hidden = true;
    let without = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    assert_ne!(after, without, "it is still in the picture");
}

#[test]
fn a_scene_where_nothing_casts_a_shadow_is_lit_everywhere() {
    let Shelves { mut scene, .. } = shelves();
    for object in &mut scene.objects {
        object.casts_shadow = false;
    }
    let [under_upper, on_lower, under_lower, open] = seen(&scene, [UNDER_UPPER, ON_LOWER, UNDER_LOWER, OPEN]);
    for lit in [under_upper, on_lower, under_lower] {
        assert!((lit - open).abs() < open * 0.05, "{lit}, open wall {open}");
    }
}

/// A wire has no surface to throw a shadow with: one a kilometre away leaves the shadow maps over the
/// shelves as they are, and so does its flight.
#[test]
fn a_wire_far_away_leaves_the_shadow_maps_where_the_surfaces_are() {
    use kition_scene_model::Mesh;
    use kition_scene_raster::{MeshCache, Overlays, viewport_meshes, viewport_shadow_plans};

    let Shelves { mut scene, .. } = shelves();
    let mut cache = MeshCache::default();
    let mut plans = |scene: &Scene| {
        let drawn = viewport_meshes(scene, &Overlays::default(), &mut cache);
        (drawn.len(), format!("{:?}", viewport_shadow_plans(scene, &drawn)))
    };
    let (count, alone) = plans(&scene);
    assert!(alone.contains("FacePlan"), "{alone}");
    let wire = Mesh { positions: vec![Vec3::ZERO, Vec3::X], loose_edges: vec![[0, 1]], ..Mesh::default() };
    let wire = scene.add_object("Wire", ObjectData::mesh(wire));
    for far in [1000.0, 1200.0] {
        scene.object_mut(wire).unwrap().location.x = far;
        assert_eq!(plans(&scene), (count + 1, alone.clone()));
    }
}
