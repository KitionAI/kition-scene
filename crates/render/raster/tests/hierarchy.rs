//! The hierarchy rays are walked through, over more triangles than one thread builds alone.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glam::Vec3;
use kition_scene_raster::bvh::{Bvh, Triangle};

/// `count` small triangles strewn through a box, some of them in the same place.
fn strewn(count: usize) -> Vec<Triangle> {
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let mut triangles: Vec<Triangle> = Vec::with_capacity(count);
    for index in 0..count {
        if index % 97 == 5 {
            triangles.push(triangles[index - 1]);
            continue;
        }
        let at = Vec3::new(next(), next(), next() * next()) * 40.0;
        let mut corner = || at + Vec3::new(next(), next(), next()) * 0.6;
        triangles.push(Triangle::new(corner(), corner(), corner()));
    }
    triangles
}

fn alone<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(work)
}

#[test]
fn a_big_hierarchy_finds_what_is_nearest_and_is_the_same_on_any_number_of_threads() {
    let triangles = strewn(150_000);
    let many = Bvh::build(triangles.clone());
    let one = alone(|| Bvh::build(triangles.clone()));
    let mut struck = 0;
    for ray in 0..4000u32 {
        let angle = ray as f32 * 0.37;
        let origin = Vec3::new(-5.0, (ray % 63) as f32 * 0.6, (ray / 63) as f32 * 0.6);
        let direction = Vec3::new(1.0, angle.sin() * 0.3, angle.cos() * 0.3).normalize();
        let found = |tree: &Bvh| {
            tree.intersect(origin, direction, 0.0, f32::INFINITY, false)
                .map(|hit| (hit.distance.to_bits(), hit.triangle, hit.u.to_bits(), hit.v.to_bits()))
        };
        assert_eq!(found(&many), found(&one), "ray {ray}");
        if ray % 40 == 0 {
            let nearest = triangles
                .iter()
                .filter_map(|triangle| triangle.intersect(origin, direction, 0.0, f32::INFINITY))
                .map(|(distance, ..)| distance)
                .reduce(f32::min);
            assert_eq!(found(&many).map(|hit| hit.0), nearest.map(f32::to_bits), "ray {ray}");
            struck += usize::from(nearest.is_some());
        }
    }
    assert!(struck > 50, "only {struck} rays struck something");
}
