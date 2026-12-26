//! Motion blur in the fast camera: a camera that moves while the shutter is open blurs what it
//! passes, with the landscape off, and the colours stay as they are without it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::{Id, ObjectData, Primitive, Property, Scene, glam::Vec3};
use kition_scene_raster::{Canvas, RenderOptions, render_camera_with};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 60;

fn glowing(scene: &mut Scene, name: &str, size: f32, z: f32, light: Vec3) -> Id {
    let material = scene.add_material(name);
    let glow = scene.material_mut(material).unwrap();
    glow.emission = light;
    glow.emission_strength = 1.0;
    let id = scene.add_object(name, ObjectData::mesh(Primitive::Plane { size }.build().unwrap()));
    let object = scene.object_mut(id).unwrap();
    object.location.z = z;
    object.material = Some(material);
    id
}

/// Looking down -Z at a grey wall 4 m away with a red square on it, at frame 2.
fn wall() -> Scene {
    let mut scene = Scene::starter();
    scene.render.width = WIDTH;
    scene.render.height = HEIGHT;
    scene.world.strength = 0.0;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(cube).unwrap().hidden = true;
    // A light without power: with none at all the picture is lit as in a studio.
    let light = scene.object_named("Light").unwrap().id;
    let ObjectData::Light(light) = &mut scene.object_mut(light).unwrap().data else { panic!() };
    light.power = 0.0;
    let eye = scene.object_mut(scene.camera.unwrap()).unwrap();
    eye.location = Vec3::ZERO;
    eye.rotation = Vec3::ZERO;
    glowing(&mut scene, "Wall", 20.0, -4.0, Vec3::splat(0.4));
    glowing(&mut scene, "Square", 0.1, -3.99, Vec3::new(0.9, 0.1, 0.1));
    scene.go_to_frame(2.0);
    scene
}

/// Moves an object a metre along X from frame 1 to frame 3; at frame 2 it is where it was.
fn slide(scene: &mut Scene, id: Id) {
    let middle = scene.object(id).unwrap().location;
    for (frame, x) in [(1.0, -0.5), (3.0, 0.5)] {
        scene.object_mut(id).unwrap().location = middle + Vec3::X * x;
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    scene.go_to_frame(2.0);
}

fn draw(scene: &Scene) -> Canvas {
    render_camera_with(scene, &RenderOptions { samples: 2, shadows: false, ambient_occlusion: false }).unwrap()
}

fn pictures(mut scene: Scene) -> (Canvas, Canvas) {
    let sharp = draw(&scene);
    scene.render.motion_blur.enabled = true;
    (sharp, draw(&scene))
}

#[test]
fn a_moving_camera_blurs_along_its_way_and_keeps_the_colours() {
    let mut scene = wall();
    let camera = scene.camera.unwrap();
    slide(&mut scene, camera);
    assert!(!scene.render.landscape);
    let (sharp, blurred) = pictures(scene);
    let at = |canvas: &Canvas, x: u32, y: u32| canvas.pixel(x, y).unwrap();
    let (mut mixed, mut same) = (0, 0);
    for y in 0..HEIGHT {
        for x in 8..WIDTH - 8 {
            let (before, after) = (at(&sharp, x, y), at(&blurred, x, y));
            let differs = (0..4).any(|part| (before[part] - after[part]).abs() > 1e-4);
            // The camera moves along X: only what stands to the left and right can come in.
            if (x - 8..=x + 8).all(|near| at(&sharp, near, y) == before) {
                assert!(!differs, "({x}, {y}) has no edge beside it: {before:?} became {after:?}");
                same += 1;
            } else if differs {
                mixed += 1;
            }
        }
    }
    assert!(mixed > 100, "{mixed} pixels beside the square's edges are blurred");
    assert!(same > 30_000, "{same} pixels away from them stay");
}

#[test]
fn a_still_camera_draws_the_same_picture() {
    let (sharp, blurred) = pictures(wall());
    assert_eq!(sharp.color, blurred.color);
    // Before a still camera only what an object passes is blurred: the rest is the same picture.
    let mut scene = wall();
    let square = scene.object_named("Square").unwrap().id;
    slide(&mut scene, square);
    let (sharp, blurred) = pictures(scene);
    let differs = |x: u32, y: u32| sharp.pixel(x, y).unwrap() != blurred.pixel(x, y).unwrap();
    // The square is 22 pixels wide, and goes 83 while the shutter is open.
    let passed = WIDTH / 2 - 56..WIDTH / 2 + 56;
    let changed = (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter(|(x, y)| differs(*x, *y)).collect::<Vec<_>>();
    assert!(changed.len() > 1_500, "{}", changed.len());
    assert!(changed.iter().all(|(x, y)| passed.contains(x) && (18..42).contains(y)), "{changed:?}");
}
