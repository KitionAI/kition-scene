//! A thin square card projects a shadow onto a matte plane. Measure two
//! points just outside the geometric shadow and turn only the rectangular lamp.
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene, glam::Vec3};
use kition_scene_raster::{MeshCache, RenderOptions, render_camera_passes};

#[test]
fn penumbra_follows_the_long_axis_even_when_a_cached_lamp_turns() {
    let mut scene = Scene::empty();
    let floor = scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 3. }.build().unwrap()));
    let matte = scene.add_material("Matte");
    scene.material_mut(matte).unwrap().roughness = 1.;
    scene.object_mut(floor).unwrap().material = Some(matte);
    let card = scene.add_object("Card", ObjectData::mesh(Primitive::Plane { size: 0.38 }.build().unwrap()));
    scene.object_mut(card).unwrap().location.z = 0.4;
    let light = scene.add_object("Strip", ObjectData::Light(Light { radius: 1., power: 60., ..Light::new(LightKind::Area) }));
    let lamp = scene.object_mut(light).unwrap();
    lamp.location.z = 4.;
    lamp.scale = Vec3::new(1.4, 0.12, 1.);
    let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 1.3, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location.z = 5.;
    scene.camera = Some(camera);
    scene.world.strength = 0.;
    scene.render.width = 161;
    scene.render.height = 161;
    let options = RenderOptions { samples: 2, shadows: true, ambient_occlusion: false };
    let mut cache = MeshCache::new();
    let mut read = |angle| {
        scene.object_mut(light).unwrap().rotation.z = angle;
        let image = render_camera_passes(&scene, &options, &mut cache).unwrap();
        (image.pixel(110, 80).unwrap()[0], image.pixel(80, 110).unwrap()[0])
    };
    let (x, y) = read(0.);
    let (turned_x, turned_y) = read(90.);
    assert!(x < 0.85 * y && y > 0., "horizontal {x}, {y}");
    assert!(turned_y < 0.85 * turned_x && turned_x > 0., "vertical {turned_x}, {turned_y}");
    assert_eq!(read(0.), (x, y));
}
