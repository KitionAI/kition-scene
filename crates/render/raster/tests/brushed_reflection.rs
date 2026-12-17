//! A camera sees a second plate behind its back through a planar metal mirror.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_model::node_tree::NodeGroup;
use kition_scene_model::{Camera, Id, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};
use serde_json::json;

fn plate(scene: &mut Scene, name: &str, size: f32, z: f32, roughness: f32) -> (Id, Id) {
    let material = scene.add_material(name);
    let finish = scene.material_mut(material).unwrap();
    finish.base_color = [1.0; 4];
    finish.metallic = 1.0;
    finish.roughness = roughness;
    let id = scene.add_object(name, ObjectData::Mesh(Primitive::Plane { size }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.location.z = z;
    object.material = Some(material);
    (id, material)
}

fn studio() -> Scene {
    let mut scene = Scene::empty();
    let camera = scene.add_object("Eye", ObjectData::Camera(Camera { lens: 0.05, sensor: 0.036, ..Camera::default() }));
    scene.object_mut(camera).unwrap().location.z = 5.0;
    scene.camera = Some(camera);
    scene.world.strength = 0.0;
    scene.render.width = 161;
    scene.render.height = 161;
    scene
}

fn brush(scene: &mut Scene, material: Id) {
    let (group, node, output) = (scene.take_id(), scene.take_id(), scene.take_id());
    let mut graph = NodeGroup::shader(group, "Grain", node, output);
    graph.node_mut(node).unwrap().values.insert("Anisotropic".into(), json!(0.9));
    scene.node_groups.push(graph);
    scene.material_mut(material).unwrap().shader = Some(group);
}

fn turn(scene: &mut Scene, turns: f32) {
    scene.node_groups[0].nodes[0].values.insert("Anisotropic Rotation".into(), json!(turns));
}

fn render(scene: &Scene, cache: &mut MeshCache) -> Canvas {
    let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
    render_camera_passes(scene, &options, cache).unwrap()
}

fn red(image: &Canvas, x: u32, y: u32) -> f32 {
    image.pixel(x, y).unwrap()[0]
}

#[test]
fn a_reflected_surface_keeps_its_own_uv_tangent_and_finish() {
    let mut s = studio();
    let (mirror, _) = plate(&mut s, "Mirror", 8.0, 0.0, 0.03);
    let (card, paint) = plate(&mut s, "Card", 8.0, 6.0, 0.29);
    let lamp = s.add_object("Bulb", ObjectData::Light(Light { radius: 0.0, power: 3.0, ..Light::new(LightKind::Point) }));
    s.object_mut(lamp).unwrap().location.z = 2.5;
    let mut cache = MeshCache::new();
    let plain = render(&s, &mut cache);
    brush(&mut s, paint);
    let x = render(&s, &mut cache);
    assert!(x.object.iter().all(|id| *id == mirror));
    assert!(red(&x, 96, 80) > 2.0 * red(&plain, 96, 80));
    assert!(red(&x, 96, 80) > 4.0 * red(&x, 80, 96));
    s.object_mut(card).unwrap().rotation.z = 90.0;
    let y = render(&s, &mut cache);
    assert!(red(&y, 80, 96) > 4.0 * red(&y, 96, 80));
    turn(&mut s, 0.25);
    let rotated = render(&s, &mut cache);
    assert!(red(&rotated, 96, 80) > 4.0 * red(&rotated, 80, 96));
    assert_eq!(rotated.color, render(&s, &mut MeshCache::new()).color);
}

#[test]
fn a_brushed_receiver_spreads_the_reflection_along_the_projected_grain() {
    let mut s = studio();
    let (_, metal) = plate(&mut s, "Mirror", 8.0, 0.0, 0.26);
    let (_, card) = plate(&mut s, "Emitter", 0.14, 6.0, 0.29);
    let source = s.material_mut(card).unwrap();
    source.emission = Vec3::X;
    source.emission_strength = 3.0;
    s.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    let mut cache = MeshCache::new();
    let plain = render(&s, &mut cache);
    brush(&mut s, metal);
    let x = render(&s, &mut cache);
    assert_eq!(x.depth, plain.depth);
    assert_eq!(x.object, plain.object);
    assert_eq!(x.face, plain.face);
    assert!(red(&x, 87, 80) > red(&plain, 87, 80));
    assert!(red(&x, 87, 80) > 4.0 * red(&x, 80, 87));
    turn(&mut s, 0.25);
    let y = render(&s, &mut cache);
    assert!(red(&y, 80, 87) > 4.0 * red(&y, 87, 80));
    turn(&mut s, 0.125);
    let diagonal = render(&s, &mut cache);
    assert!(red(&diagonal, 87, 73) > 4.0 * red(&diagonal, 87, 87));
    turn(&mut s, -0.125);
    let other = render(&s, &mut cache);
    assert!(red(&other, 87, 87) > 4.0 * red(&other, 87, 73));
    turn(&mut s, 0.5);
    assert_eq!(x.color, render(&s, &mut cache).color);
    s.node_groups[0].nodes[0].values.insert("Anisotropic".into(), json!(0.0));
    assert_eq!(plain.color, render(&s, &mut cache).color);
}

#[test]
fn a_diagonal_reflection_cannot_wrap_across_the_frame() {
    let mut s = studio();
    let (_, metal) = plate(&mut s, "Mirror", 8.0, 0.0, 0.26);
    brush(&mut s, metal);
    turn(&mut s, 0.125);
    let (light, paint) = plate(&mut s, "Emitter", 0.14, 6.0, 0.29);
    s.object_mut(light).unwrap().location.x = -3.86;
    let source = s.material_mut(paint).unwrap();
    source.emission = Vec3::X;
    source.emission_strength = 3.0;
    s.add_object("Dark", ObjectData::Light(Light { power: 0.0, ..Light::new(LightKind::Point) }));
    let options = RenderOptions { samples: 2, shadows: false, ambient_occlusion: false };
    let image = render_camera_passes(&s, &options, &mut MeshCache::new()).unwrap();
    assert!(red(&image, 2, 80) > 0.0);
    for row in 0..161 {
        assert_eq!(red(&image, 160, row), 0.0);
    }
}
