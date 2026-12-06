//! Freestyle lines over path-traced renders: drawn at the cube's silhouette and folds, in their
//! colour, not over its faces; nothing at a thickness of 0; the same picture rendered whole or in
//! shards.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::Scene;
use kition_scene_trace::{TraceOptions, Tracer};

const W: u32 = 96;
const H: u32 = 54;

fn starter(edit: impl FnOnce(&mut Scene)) -> Scene {
    let mut scene = Scene::starter();
    scene.render.width = W;
    scene.render.height = H;
    edit(&mut scene);
    scene
}

fn picture(scene: &Scene) -> Vec<u8> {
    let mut tracer = Tracer::new(scene, TraceOptions { samples: 4, seed: 3, ..TraceOptions::default() }).unwrap();
    tracer.finish();
    tracer.image()
}

fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 3] {
    let at = ((y * W + x) * 4) as usize;
    [image[at], image[at + 1], image[at + 2]]
}

fn lines(thickness: f32, color: [f32; 3]) -> impl FnOnce(&mut Scene) {
    move |scene: &mut Scene| {
        scene.render.freestyle.enabled = true;
        scene.render.freestyle.thickness = thickness;
        scene.render.freestyle.color = color;
    }
}

#[test]
fn lines_outline_the_cube_and_leave_its_faces() {
    let plain = picture(&starter(|_| {}));
    let inked = picture(&starter(lines(1.5, [0.0; 3])));
    let changed: Vec<(u32, u32)> =
        (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|(x, y)| pixel(&plain, *x, *y) != pixel(&inked, *x, *y)).collect();
    // A cube's outline and its two inner folds: a few hundred pixels, not the whole cube.
    assert!(changed.len() > 60 && changed.len() < 1200, "{} pixels changed", changed.len());
    for (x, y) in &changed {
        let (a, b) = (pixel(&plain, *x, *y), pixel(&inked, *x, *y));
        assert!(b.iter().map(|c| u32::from(*c)).sum::<u32>() <= a.iter().map(|c| u32::from(*c)).sum::<u32>(), "black ink darkens ({x}, {y})");
    }
    // The middle of the picture is inside a face of the cube, away from its edges.
    assert_eq!(pixel(&plain, W / 2, H / 2 + 6), pixel(&inked, W / 2, H / 2 + 6));
    // The lines take their colour.
    let red = picture(&starter(lines(1.5, [1.0, 0.0, 0.0])));
    let (x, y) = changed[changed.len() / 2];
    let [r, g, b] = pixel(&red, x, y);
    assert!(r > g && r > b, "a red line: {r} {g} {b}");
    // No thickness, no lines: the plain picture.
    assert_eq!(picture(&starter(lines(0.0, [0.0; 3]))), plain);
}

#[test]
fn thicker_lines_cover_more() {
    let count = |thickness: f32| {
        let plain = picture(&starter(|_| {}));
        let inked = picture(&starter(lines(thickness, [0.0; 3])));
        plain.chunks(4).zip(inked.chunks(4)).filter(|(a, b)| a != b).count()
    };
    let (thin, thick) = (count(1.0), count(4.0));
    assert!(thick > thin * 2, "1 px: {thin} pixels, 4 px: {thick}");
}

#[test]
fn shards_and_a_whole_render_draw_the_same_lines() {
    let scene = starter(lines(2.0, [0.0; 3]));
    let options = TraceOptions { samples: 3, ..TraceOptions::default() };
    let mut whole = Tracer::new(&scene, options).unwrap();
    whole.finish();
    let mut collector = Tracer::collector(&scene, options).unwrap();
    for index in 0..3 {
        let mut shard = Tracer::shard(&scene, options, index, 3).unwrap();
        shard.finish();
        collector.merge(&shard.sums()).unwrap();
    }
    assert!(collector.progress().done);
    assert_eq!(collector.image(), whole.image());
    assert_ne!(whole.image(), picture(&starter(|_| {})), "the lines are drawn");
}
