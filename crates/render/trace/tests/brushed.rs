//! Compare the two axes of a highlight without relying on a stored image.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_model::node_tree::NodeGroup;
use kition_scene_model::{Camera, Light, LightKind, ObjectData, Primitive, Scene};
use kition_scene_raster::{MeshCache, RenderOptions, render_camera_passes};
use kition_scene_trace::{TraceOptions, Tracer};
use serde_json::json;

fn plate(glossy: bool, strength: f32, rotation: f32, tangent: Vec3) -> Scene {
    let mut s = Scene::empty();
    let id = s.add_material("Aluminium");
    let (group, bsdf, output) = (s.take_id(), s.take_id(), s.take_id());
    let mut graph = NodeGroup::shader(group, "Brushed", bsdf, output);
    let node = graph.node_mut(bsdf).unwrap();
    let (amount, angle) = if glossy {
        node.kind = "glossyBsdf".into();
        ("Anisotropy", "Rotation")
    } else {
        node.values.insert("Metallic".into(), json!(1.0));
        ("Anisotropic", "Anisotropic Rotation")
    };
    node.values.insert(amount.into(), json!(strength));
    node.values.insert(angle.into(), json!(rotation));
    node.values.insert("Roughness".into(), json!(0.29));
    node.values.insert("Tangent".into(), json!(tangent.to_array()));
    s.node_groups.push(graph);
    let m = s.material_mut(id).unwrap();
    m.shader = Some(group);
    m.roughness = 0.29;
    m.metallic = 1.0;
    let plate = s.add_object("Plate", ObjectData::mesh(Primitive::Plane { size: 6.0 }.build().unwrap()));
    s.object_mut(plate).unwrap().material = Some(id);
    let light = s.add_object("Lamp", ObjectData::Light(Light { radius: 0.0, power: 10.0, ..Light::new(LightKind::Point) }));
    s.object_mut(light).unwrap().location = Vec3::Z * 4.0;
    let camera = s.add_object("Camera", ObjectData::Camera(Camera { lens: 0.05, sensor: 0.036, ..Camera::default() }));
    s.object_mut(camera).unwrap().location = Vec3::Z * 5.0;
    s.camera = Some(camera);
    s.world.strength = 0.0;
    s.render.width = 65;
    s.render.height = 65;
    s
}

fn axes(scene: &Scene, traced: bool) -> (f32, f32) {
    let (a, b) = (40, 32);
    if traced {
        let mut tracer = Tracer::new(scene, TraceOptions { samples: 8, bounces: 1, ..Default::default() }).unwrap();
        tracer.finish();
        let rgb = tracer.linear();
        (rgb[(a + 65 * b) as usize].x, rgb[(b + 65 * a) as usize].x)
    } else {
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        let image = render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap();
        (image.pixel(a, b).unwrap()[0], image.pixel(b, a).unwrap()[0])
    }
}

#[test]
fn a_quarter_turn_exchanges_the_axes_of_the_highlight() {
    for traced in [false, true] {
        for glossy in [false, true] {
            let render = |amount, turns, axis| axes(&plate(glossy, amount, turns, axis), traced);
            let (x, y) = render(0.0, 0.25, Vec3::X);
            assert!(x > 0.0 && (x - y).abs() < 0.25 * x, "traced={traced} glossy={glossy} {x} {y}");
            for axis in [Vec3::X, Vec3::NEG_X] {
                let (x, y) = render(0.9, 0.0, axis);
                assert!(x > 2.0 * y && y >= 0.0, "traced={traced} glossy={glossy} {x} {y}");
                let (x, y) = render(0.9, 0.25, axis);
                assert!(y > 2.0 * x && x >= 0.0, "traced={traced} glossy={glossy} {x} {y}");
            }
            if glossy {
                let (x, y) = render(-0.9, 0.0, Vec3::X);
                assert!(y > 2.0 * x && x >= 0.0);
            }
        }
    }
}

#[test]
fn a_plate_with_uvs_turns_under_a_fixed_softbox() {
    let mut scene = plate(false, 0.9, 0.0, Vec3::ZERO);
    let lamp = scene.objects.iter_mut().find(|o| o.name == "Lamp").unwrap();
    lamp.data = ObjectData::Light(Light { radius: 0.4, power: 10.0, ..Light::new(LightKind::Area) });
    let (x, y) = axes(&scene, false);
    assert!(x > 2.0 * y, "{x} {y}");
    let part = scene.objects.iter_mut().find(|o| o.name == "Plate").unwrap();
    part.rotation.z = 90.0;
    let (x, y) = axes(&scene, false);
    assert!(y > 2.0 * x, "{x} {y}");
}

#[test]
fn the_fast_camera_uses_only_the_connected_direction_and_preserves_plain_materials() {
    let mut s = plate(false, 0.0, 0.3, Vec3::X);
    let draw = |scene: &Scene| {
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap().color
    };
    let off = draw(&s);
    let extra = s.take_id();
    let mut disconnected = s.node_groups[0].nodes[0].clone();
    disconnected.id = extra;
    disconnected.values.insert("Anisotropic".into(), json!(1.0));
    s.node_groups[0].nodes.push(disconnected);
    assert_eq!(off, draw(&s));
    s.materials[0].shader = None;
    assert_eq!(off, draw(&s));
}
