//! Motion blur of what moves in the fast camera. The measure is what the shutter sees: the average
//! of many sharp pictures, in linear light, of the moments it is open for.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::{AlphaMode, Id, Image, Mesh, ObjectData, Primitive, Property, Scene, ShapeKey, ShutterPosition, glam::Vec3};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions, render_camera_passes};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 120;
const MOMENTS: u32 = 32;

fn glowing(scene: &mut Scene, name: &str, mesh: Mesh, location: Vec3, light: Vec3) -> Id {
    let material = scene.add_material(name);
    let glow = scene.material_mut(material).unwrap();
    glow.emission = light;
    glow.emission_strength = 1.0;
    let id = scene.add_object(name, ObjectData::mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    object.location = location;
    object.material = Some(material);
    id
}

fn plane(size: f32) -> Mesh {
    Primitive::Plane { size }.build().unwrap()
}

/// Looking down -Z at a grey wall 4 m away, at frame 2. A metre there is about 111 pixels.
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
    glowing(&mut scene, "Wall", plane(20.0), Vec3::new(0.0, 0.0, -4.0), Vec3::splat(0.3));
    scene.go_to_frame(2.0);
    scene
}

fn square(scene: &mut Scene, name: &str, size: f32, location: Vec3, light: Vec3) -> Id {
    glowing(scene, name, plane(size), location, light)
}

/// Keys `property` half of `by` before what it is at frame 1 and half after at frame 3.
fn pass(scene: &mut Scene, id: Id, property: Property, by: Vec3) {
    let object = scene.object(id).unwrap();
    let middle = if property == Property::Rotation { object.rotation } else { object.location };
    for (frame, part) in [(1.0, -0.5), (3.0, 0.5), (2.0, 0.0)] {
        let object = scene.object_mut(id).unwrap();
        *(if property == Property::Rotation { &mut object.rotation } else { &mut object.location }) = middle + by * part;
        scene.insert_key(id, property, frame).unwrap();
    }
    scene.go_to_frame(2.0);
}

fn draw(scene: &Scene) -> Canvas {
    let options = RenderOptions { samples: 2, shadows: false, ambient_occlusion: false };
    render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap()
}

/// The sharp picture, the blurred one, and the average of the shutter's moments.
fn pictures(scene: &Scene) -> (Canvas, Canvas, Vec<Vec3>) {
    let mut scene = scene.clone();
    scene.render.motion_blur.enabled = false;
    let sharp = draw(&scene);
    let mut average = vec![Vec3::ZERO; sharp.color.len()];
    let mut open = scene.render.motion_blur;
    open.enabled = true;
    let (start, end) = open.interval(2.0).unwrap();
    for moment in 0..MOMENTS {
        let there = scene.at_frame(start + (end - start) * (moment as f32 + 0.5) / MOMENTS as f32);
        for (sum, pixel) in average.iter_mut().zip(draw(&there).color) {
            *sum += light(pixel) / MOMENTS as f32;
        }
    }
    scene.render.motion_blur.enabled = true;
    let blurred = draw(&scene);
    assert_eq!((&sharp.depth, &sharp.object, &sharp.face), (&blurred.depth, &blurred.object, &blurred.face));
    assert!(sharp.color.iter().zip(&blurred.color).all(|(before, after)| before[3] == after[3]));
    (sharp, blurred, average)
}

fn light([red, green, blue, _]: [f32; 4]) -> Vec3 {
    Vec3::new(red, green, blue)
}

/// How far `canvas` is from `average`: over all pixels together, and the farthest one.
fn away(canvas: &Canvas, average: &[Vec3]) -> (f32, f32) {
    canvas.color.iter().zip(average).fold((0.0, 0.0), |(sum, most), (pixel, average)| {
        let away = (light(*pixel) - *average).abs().max_element();
        (sum + away, away.max(most))
    })
}

/// The blurred picture is at most `share` of the sharp one's way from what the shutter sees, and no
/// pixel is farther from it than `most`.
fn close(name: &str, scene: &Scene, share: f32, most: f32) -> (Canvas, Canvas) {
    let (sharp, blurred, average) = pictures(scene);
    let (before, after) = (away(&sharp, &average), away(&blurred, &average));
    let worst = (0..average.len()).max_by(|a, b| {
        let away = |slot: usize| (light(blurred.color[slot]) - average[slot]).abs().max_element();
        away(*a).total_cmp(&away(*b))
    });
    let worst = worst.map(|slot| (slot as u32 % WIDTH, slot as u32 / WIDTH)).unwrap();
    println!("{name}: {:.3} of the sharp picture's {:.0}, at most {:.3} of {:.3}, at {worst:?}", after.0 / before.0, before.0, after.1, before.1);
    assert!(before.0 > 100.0, "{name}: the scene moves: {before:?}");
    assert!(after.0 <= before.0 * share && after.1 <= most, "{name}: {after:?} of {before:?}");
    (sharp, blurred)
}

const RED: Vec3 = Vec3::new(0.9, 0.1, 0.1);
const BLUE: Vec3 = Vec3::new(0.1, 0.2, 0.9);

#[test]
fn a_sliding_object_is_spread_over_its_way() {
    for position in [ShutterPosition::Center, ShutterPosition::Start, ShutterPosition::End] {
        let mut scene = wall();
        scene.render.motion_blur.position = position;
        let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.9), RED);
        pass(&mut scene, id, Property::Location, Vec3::new(1.0, 0.3, 0.0));
        close(&format!("{position:?}"), &scene, 0.06, 0.08);
    }
}

#[test]
fn what_it_uncovers_is_like_what_is_beside_it() {
    let mut scene = wall();
    for stripe in -8..=8 {
        let location = Vec3::new(stripe as f32 * 0.24, 0.0, -3.99);
        let id = square(&mut scene, "Stripe", 0.12, location, Vec3::new(0.1, 0.5, 0.2));
        scene.object_mut(id).unwrap().scale.y = 30.0;
    }
    let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.9), RED);
    pass(&mut scene, id, Property::Location, Vec3::new(1.0, 0.0, 0.0));
    close("stripes", &scene, 0.14, 0.1);
}

#[test]
fn a_turning_object_is_spread_along_its_turn() {
    let mut scene = wall();
    let id = square(&mut scene, "Bar", 0.9, Vec3::new(0.0, 0.0, -3.9), RED);
    scene.object_mut(id).unwrap().scale.y = 0.12;
    pass(&mut scene, id, Property::Rotation, Vec3::Z * 80.0);
    close("turn", &scene, 0.12, 0.2);
}

#[test]
fn an_object_that_changes_its_shape_is_spread_as_its_surface_goes() {
    let mut scene = wall();
    let mut mesh = plane(0.5);
    // Its right side goes out and back, its left side stays.
    let offsets = mesh.positions.iter().map(|at| if at.x > 0.0 { Vec3::X } else { Vec3::ZERO }).collect();
    mesh.shape_keys.push(ShapeKey { name: "Wide".into(), offsets, value: 0.5 });
    let id = glowing(&mut scene, "Sheet", mesh, Vec3::new(-0.4, 0.0, -3.9), RED);
    for (frame, value) in [(1.0, 0.0), (3.0, 1.0), (2.0, 0.5)] {
        let ObjectData::Mesh(mesh) = &mut scene.object_mut(id).unwrap().data else { panic!() };
        mesh.shape_keys[0].value = value;
        scene.insert_key_at(id, Property::ShapeKey, "Wide", frame).unwrap();
    }
    scene.go_to_frame(2.0);
    close("shape", &scene, 0.07, 0.05);
}

#[test]
fn objects_that_cross_are_each_spread_their_own_way() {
    let mut scene = wall();
    let far = square(&mut scene, "Far", 0.4, Vec3::new(0.1, 0.0, -3.9), BLUE);
    let near = square(&mut scene, "Near", 0.3, Vec3::new(-0.1, 0.05, -3.5), RED);
    pass(&mut scene, far, Property::Location, Vec3::X);
    pass(&mut scene, near, Property::Location, Vec3::new(0.0, 0.7, 0.0));
    close("cross", &scene, 0.11, 0.22);
}

/// A floor comes nearer than the board that stands on it, and goes on behind it: there it is farther.
#[test]
fn a_floor_stays_behind_what_stands_on_it() {
    let mut scene = wall();
    let floor = square(&mut scene, "Floor", 1.0, Vec3::new(0.0, -0.15, -2.4), RED);
    let object = scene.object_mut(floor).unwrap();
    object.rotation.x = -90.0;
    object.scale = Vec3::new(4.0, 2.4, 1.0);
    let board = square(&mut scene, "Board", 0.4, Vec3::new(0.0, 0.05, -1.9), BLUE);
    pass(&mut scene, floor, Property::Location, Vec3::X * 0.4);
    pass(&mut scene, board, Property::Location, Vec3::X * 0.4);
    close("floor", &scene, 0.06, 0.05);
}

#[test]
fn a_see_through_object_is_spread_too() {
    let mut scene = wall();
    let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.0), RED);
    let material = scene.object(id).unwrap().material.unwrap();
    let material = scene.material_mut(material).unwrap();
    material.alpha_mode = AlphaMode::Blend;
    material.base_color[3] = 0.7;
    pass(&mut scene, id, Property::Location, Vec3::X * 0.7);
    // An edge pixel the square half covers may count as the wall, and keep its colour.
    close("see-through", &scene, 0.07, 0.12);
}

/// A net of 4 by 4 fields, every other one a hole.
#[test]
fn the_holes_of_a_moving_object_stay_open() {
    let mut scene = wall();
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    let fields: Vec<u8> = (0..16).flat_map(|field| [255, 255, 255, if (field % 4 + field / 4) % 2 == 0 { 255 } else { 0 }]).collect();
    encoder.write_header().unwrap().write_image_data(&fields).unwrap();
    let net = scene.add_image(Image::new("net.png", file).unwrap());
    let id = square(&mut scene, "Net", 0.8, Vec3::new(0.0, 0.0, -3.9), RED);
    let material = scene.object(id).unwrap().material.unwrap();
    let material = scene.material_mut(material).unwrap();
    material.base_color_texture = Some(net);
    material.alpha_mode = AlphaMode::Clip;
    pass(&mut scene, id, Property::Location, Vec3::new(0.3, 0.0, 0.0));
    close("net", &scene, 0.08, 0.05);
}

#[test]
fn what_stands_in_front_stays_sharp() {
    let mut scene = wall();
    let pillar = square(&mut scene, "Pillar", 0.15, Vec3::new(0.05, 0.0, -3.0), BLUE);
    scene.object_mut(pillar).unwrap().scale.y = 20.0;
    let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.9), RED);
    pass(&mut scene, id, Property::Location, Vec3::X);
    let (sharp, blurred) = close("pillar", &scene, 0.08, 0.16);
    let inside = |slot: &usize| (slot - 1..=slot + 1).all(|near| sharp.object[near] == pillar);
    let slots: Vec<usize> = (1..sharp.object.len() - 1).filter(inside).collect();
    assert!(slots.len() > 1_000);
    assert!(slots.iter().all(|slot| sharp.color[*slot] == blurred.color[*slot]));
}

/// Where an object was, nothing of its outline stays, beside a thing in front of it or at the
/// picture's edge.
#[test]
fn an_object_leaves_no_outline_where_it_was() {
    let mut scene = wall();
    let pillar = square(&mut scene, "Pillar", 0.08, Vec3::new(-0.05, 0.0, -3.0), BLUE);
    scene.object_mut(pillar).unwrap().scale.y = 20.0;
    let id = square(&mut scene, "Square", 0.35, Vec3::new(0.0, 0.1, -3.8), RED);
    pass(&mut scene, id, Property::Location, Vec3::new(1.0, -0.4, 0.0));
    let edge = square(&mut scene, "Edge", 0.3, Vec3::new(-1.3, 0.0, -3.8), RED);
    pass(&mut scene, edge, Property::Location, Vec3::new(0.6, 0.1, 0.0));
    // An edge pixel of the pillar keeps the square's colour in the part the square covered.
    close("outline", &scene, 0.07, 0.26);
}

#[test]
fn an_object_the_camera_goes_along_with_stays_sharp() {
    let mut scene = wall();
    let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.0), RED);
    let camera = scene.camera.unwrap();
    pass(&mut scene, id, Property::Location, Vec3::X);
    pass(&mut scene, camera, Property::Location, Vec3::X);
    let (sharp, blurred, _) = pictures(&scene);
    let mut inside = 0;
    for (slot, object) in sharp.object.iter().enumerate() {
        if *object == id {
            assert_eq!(sharp.color[slot], blurred.color[slot], "pixel {slot}");
            inside += 1;
        }
    }
    assert!(inside > 1_000, "{inside}");
}

#[test]
fn the_picture_stays_when_nothing_moves() {
    let mut scene = wall();
    let id = square(&mut scene, "Square", 0.4, Vec3::new(0.0, 0.0, -3.9), RED);
    let same = |scene: &Scene| {
        let mut scene = scene.clone();
        let sharp = draw(&scene);
        scene.render.motion_blur.enabled = true;
        assert_eq!(sharp.color, draw(&scene).color);
    };
    same(&scene);
    // Keyed to one place, and put elsewhere by hand since.
    pass(&mut scene, id, Property::Location, Vec3::ZERO);
    same(&scene);
    scene.object_mut(id).unwrap().location.x = 0.5;
    same(&scene);
}

#[test]
fn fractional_shutter_follows_the_rendered_frame() {
    let mut scene = wall();
    let id = square(&mut scene, "Slide", 0.5, Vec3::new(0.0, 0.0, -3.0), Vec3::ONE);
    pass(&mut scene, id, Property::Location, Vec3::X);
    scene.render.motion_blur.enabled = true;
    let mut far = scene.at_frame(20.0).at_frame(2.5);
    let blurred = draw(&far);
    assert_eq!(blurred.color, draw(&scene.at_frame(2.5)).color);
    far.render.motion_blur.enabled = false;
    assert_ne!(blurred.color, draw(&far).color);
}
