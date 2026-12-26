//! The fast camera reconstructs edges in scene-linear light, before display clipping.
use kition_scene_model::{Camera, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{MeshCache, RenderOptions, render_camera_passes, render_camera_with};

#[test]
fn pixel_filter_integrates_neighbouring_samples_and_preserves_flat_fields() {
    let mut scene = Scene::empty();
    let id = scene.add_object("Emitter", ObjectData::mesh(Primitive::Plane { size: 2. }.build().unwrap()));
    let mat = scene.add_material("White");
    let surface = scene.material_mut(mat).unwrap();
    surface.base_color = [0., 0., 0., 1.];
    surface.emission = Vec3::ONE;
    surface.emission_strength = 2.;
    let object = scene.object_mut(id).unwrap();
    object.material = Some(mat);
    object.location.x = -1.;
    scene.world.strength = 0.;
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 2., ..Camera::default() }));
    scene.object_mut(camera).unwrap().location = Vec3::Z * 2.;
    scene.camera = Some(camera);
    scene.render.width = 32;
    scene.render.height = 32;
    let mut data = serde_json::to_value(scene.render).unwrap();
    data["filterScale"] = 1.5.into();
    scene.render = serde_json::from_value(data).unwrap();
    let opts = RenderOptions { samples: 4, shadows: false, ambient_occlusion: false };
    let hdr = render_camera_passes(&scene, &opts, &mut MeshCache::new()).unwrap();
    let shown = render_camera_with(&scene, &opts).unwrap();
    let value = |x| hdr.pixel(x, 16).unwrap()[0];
    assert!((value(0) - 2.).abs() < 1e-5 && value(31) == 0.);
    assert!(value(16) > 0. && value(16) < 1., "edge {}", value(16));
    assert!((value(15) + value(16) - 2.).abs() < 1e-5);
    assert!((shown.pixel(16, 16).unwrap()[0] - value(16)).abs() < 1e-5);
}
