//! An object set to cast no shadow is still seen and lit, and light reaches what is behind it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kition_scene_model::glam::Vec3;
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_trace::{TraceOptions, Tracer};

fn block(scene: &mut Scene, name: &str, min: Vec3, max: Vec3) -> Id {
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Cube { size: 1.0 }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.location = (min + max) / 2.0;
    object.scale = max - min;
    id
}

/// A floor seen from straight above, with a plate over its left half and the sun 45° from the
/// left: the plate's shadow falls to the right of it.
fn plate_over_a_floor() -> (Scene, Id) {
    let mut scene = Scene::empty();
    block(&mut scene, "Floor", Vec3::new(-10.0, -10.0, -0.2), Vec3::new(10.0, 10.0, 0.0));
    let plate = block(&mut scene, "Plate", Vec3::new(-3.0, -10.0, 2.0), Vec3::new(-1.0, 10.0, 2.1));
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 8.0, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::new(0.0, 0.0, 10.0);
    scene.camera = Some(camera);
    let sun = scene.add_object("Sun", ObjectData::Light(Light { power: 3.0, ..Light::new(LightKind::Sun) }));
    scene.object_mut(sun).unwrap().rotation = Vec3::new(0.0, -45.0, 0.0);
    scene.world.strength = 0.0;
    (scene.render.width, scene.render.height) = (64, 32);
    (scene, plate)
}

/// The light at `x` metres from the middle of the picture, which is 8 m wide.
fn seen(scene: &Scene, xs: [f32; 3]) -> [f32; 3] {
    let mut tracer = Tracer::new(scene, TraceOptions { samples: 16, bounces: 0, ..Default::default() }).unwrap();
    tracer.finish();
    let picture = tracer.linear();
    xs.map(|x| picture[16 * 64 + (32.0 + x * 8.0) as usize].element_sum())
}

#[test]
fn light_passes_an_object_that_casts_no_shadow() {
    let (mut scene, plate) = plate_over_a_floor();
    let [on_plate, behind, open] = seen(&scene, [-2.0, 0.0, 3.0]);
    assert!(on_plate > 0.1 && open > 0.1, "plate {on_plate}, open floor {open}");
    assert!(behind < open * 0.1, "behind the plate {behind}, open floor {open}");

    scene.object_mut(plate).unwrap().casts_shadow = false;
    let [still_on_plate, behind, open] = seen(&scene, [-2.0, 0.0, 3.0]);
    assert!((behind - open).abs() < open * 0.05, "behind the plate {behind}, open floor {open}");
    assert!((still_on_plate - on_plate).abs() < on_plate * 0.05, "the plate itself {still_on_plate}, before {on_plate}");
}
