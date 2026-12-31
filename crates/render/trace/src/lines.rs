//! Freestyle lines over a path-traced picture: where a surface ends against what is behind it
//! (silhouettes, and borders against the background) and where it folds sharper than the crease
//! angle.
//!
//! The lines come from the picture's geometry, not its colours: one ray through each of `SUB`²
//! points of every pixel (the same points every render, so a line never flickers) finds the first
//! surface there. Neighbouring points mark a line on the nearer side where they see different
//! objects, a surface and the background, two places of one surface that are not on one plane (it
//! passes in front of itself), or faces folded sharper than the crease angle. The marks are widened
//! to the line's thickness, and each pixel is covered by the share of its points that are inked.

use glam::Vec3;
use kition_scene_model::{Freestyle, LineArtUsage};

use crate::World;
use crate::sampling::Rng;

/// Points per pixel side.
const SUB: u32 = 2;
/// How far, as a share of its distance from the camera, a neighbour may lie off a point's plane
/// before the surface is taken to pass in front of itself there.
const STEP: f32 = 0.02;

/// What the camera sees first through one point of the picture.
#[derive(Debug, Clone, Copy)]
struct Seen {
    /// The object's index in `World::spaces`, `u32::MAX` for the background.
    object: u32,
    position: Vec3,
    /// The face's normal, turned to the camera.
    normal: Vec3,
    distance: f32,
    /// It gets lines (its usage is `include`), not only hides them.
    draws: bool,
}

const NOTHING: Seen = Seen { object: u32::MAX, position: Vec3::ZERO, normal: Vec3::ZERO, distance: f32::INFINITY, draws: false };

/// The most objects a line ray looks through (those lines exclude) before it gives up.
const MAX_EXCLUDED: u32 = 16;

/// The first surface through each point of a `width` × `height` picture, `SUB` points a side.
fn seen(world: &World, width: u32, height: u32) -> Vec<Seen> {
    let (w, h) = (width * SUB, height * SUB);
    let mut out = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            let px = (x as f32 + 0.5) / SUB as f32;
            let py = (y as f32 + 0.5) / SUB as f32;
            let (origin, direction) = world.camera_ray(px, py, None, 0.5);
            let mut rng = Rng::for_sample(0x11e5, u64::from(y) * u64::from(w) + u64::from(x), 0);
            out.push(first_seen(world, origin, direction, &mut rng));
        }
    }
    out
}

/// The first surface lines see along a camera ray: past the objects they exclude.
fn first_seen(world: &World, origin: Vec3, direction: Vec3, rng: &mut Rng) -> Seen {
    let mut from = origin;
    for _ in 0..MAX_EXCLUDED {
        let Some((hit, start, _)) = crate::nearest(world, from, direction, crate::Rays::CAMERA, kition_scene_shader::Ray::CAMERA, 0.5, rng) else {
            return NOTHING;
        };
        let Some(data) = world.shading_of(hit.triangle) else { return NOTHING };
        let position = start + direction * hit.distance;
        let usage = world.line_art.get(data.object as usize).copied().unwrap_or_default();
        let mut normal = world.strands.spot(&hit, direction).map_or_else(|| world.normals_at(hit.triangle, &data, 0.5).0, |spot| spot.normal);
        if normal.dot(direction) > 0.0 {
            normal = -normal;
        }
        if usage == LineArtUsage::Exclude {
            from = world.past(&hit, start, direction, 0.5);
            continue;
        }
        let draws = usage == LineArtUsage::Include;
        return Seen { object: data.object, position, normal, distance: (position - origin).length(), draws };
    }
    NOTHING
}

/// A point that sees something other than all four of its neighbours, which see one object, is a
/// hole (a ray through a crack between two triangles, or a speck too small to outline): it takes
/// its neighbour's place, so no dot is inked round it.
fn heal(points: &mut [Seen], w: i64, h: i64) {
    let original = points.to_vec();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let at = (y * w + x) as usize;
            let around = [at - 1, at + 1, at - w as usize, at + w as usize];
            let (Some(own), Some(first)) = (original.get(at), original.get(around[0])) else { continue };
            if own.object != first.object
                && around.iter().all(|slot| original.get(*slot).is_some_and(|seen| seen.object == first.object))
                && let Some(point) = points.get_mut(at)
            {
                *point = *first;
            }
        }
    }
}

/// Whether a line runs between points `a` and `b`, and on whose side: `Some(true)` on `a`'s,
/// `Some(false)` on `b`'s.
fn edge(a: &Seen, b: &Seen, crease_cos: f32) -> Option<bool> {
    // The line is the nearer surface's, and only an object that gets lines draws it.
    let side = |on_a: bool| (if on_a { a.draws } else { b.draws }).then_some(on_a);
    match (a.object == u32::MAX, b.object == u32::MAX) {
        (true, true) => return None,
        (false, true) => return side(true),
        (true, false) => return side(false),
        _ => {}
    }
    let nearer = a.distance <= b.distance;
    if a.object != b.object {
        return side(nearer);
    }
    // One object: it passes in front of itself where neither point lies on the other's plane.
    let off = (b.position - a.position).dot(a.normal).abs().min((a.position - b.position).dot(b.normal).abs());
    if off > STEP * a.distance.min(b.distance) {
        return side(nearer);
    }
    // A fold: the faces turn from each other by more than the crease allows.
    if a.normal.dot(b.normal) < crease_cos { side(nearer) } else { None }
}

/// How much of each pixel the lines cover (0 to 1), row by row.
pub(crate) fn coverage(world: &World, width: u32, height: u32, style: &Freestyle) -> Vec<f32> {
    let (w, h) = ((width * SUB) as i64, (height * SUB) as i64);
    let mut points = seen(world, width, height);
    heal(&mut points, w, h);
    // Normals more than 180° − the crease angle apart meet in a crease.
    let crease_cos = (180.0 - style.crease_angle).to_radians().cos();
    let mut marked = vec![false; points.len()];
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) as usize;
            let Some(a) = points.get(at) else { continue };
            for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                if nx >= w || ny >= h {
                    continue;
                }
                let there = (ny * w + nx) as usize;
                let Some(b) = points.get(there) else { continue };
                if let Some(on_a) = edge(a, b, crease_cos)
                    && let Some(mark) = marked.get_mut(if on_a { at } else { there })
                {
                    *mark = true;
                }
            }
        }
    }
    // A mark is one point wide; widen it to the thickness (in points) with a disc.
    let reach = ((style.thickness * SUB as f32 - 1.0) * 0.5).max(0.0);
    let span = reach.ceil() as i64;
    let disc: Vec<(i64, i64)> = (-span..=span)
        .flat_map(|dy| (-span..=span).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| ((dx * dx + dy * dy) as f32) <= reach * reach + 0.25)
        .collect();
    let mut inked = vec![false; marked.len()];
    if style.thickness > 0.0 {
        for y in 0..h {
            for x in 0..w {
                if !marked.get((y * w + x) as usize).copied().unwrap_or(false) {
                    continue;
                }
                for (dx, dy) in &disc {
                    let (sx, sy) = (x + dx, y + dy);
                    if sx >= 0
                        && sy >= 0
                        && sx < w
                        && sy < h
                        && let Some(ink) = inked.get_mut((sy * w + sx) as usize)
                    {
                        *ink = true;
                    }
                }
            }
        }
    }
    let share = 1.0 / (SUB * SUB) as f32;
    let mut out = vec![0.0f32; width as usize * height as usize];
    for (index, ink) in inked.iter().enumerate() {
        if !*ink {
            continue;
        }
        let (x, y) = (index as i64 % w, index as i64 / w);
        let pixel = (y / SUB as i64) * width as i64 + x / SUB as i64;
        if let Some(cover) = out.get_mut(pixel as usize) {
            *cover += share;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(object: u32, position: Vec3, normal: Vec3) -> Seen {
        Seen { object, position, normal, distance: position.length(), draws: true }
    }

    #[test]
    fn an_object_that_only_occludes_draws_no_line_but_hides_one() {
        let crease = (180.0f32 - 134.43).to_radians().cos();
        let cloud = Seen { draws: false, ..at(1, Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y) };
        let wall = at(2, Vec3::new(0.0, 9.0, 0.0), Vec3::NEG_Y);
        assert_eq!(edge(&cloud, &wall, crease), None, "the cloud is in front: its edge is not drawn");
        assert_eq!(edge(&cloud, &NOTHING, crease), None);
        let tower = at(3, Vec3::new(0.0, 3.0, 0.0), Vec3::NEG_Y);
        assert_eq!(edge(&tower, &cloud, crease), Some(true), "in front of the cloud, the tower's edge is");
    }

    #[test]
    fn a_one_point_hole_is_healed() {
        let wall = at(2, Vec3::new(0.0, 9.0, 0.0), Vec3::NEG_Y);
        let mut points = vec![wall; 9];
        points[4] = NOTHING;
        heal(&mut points, 3, 3);
        assert_eq!(points[4].object, 2);
        // Two points across are a gap, kept.
        let mut gap = vec![wall; 16];
        gap[5] = NOTHING;
        gap[6] = NOTHING;
        heal(&mut gap, 4, 4);
        assert_eq!((gap[5].object, gap[6].object), (u32::MAX, u32::MAX));
    }

    #[test]
    fn lines_belong_to_the_nearer_surface() {
        let crease = (180.0f32 - 134.43).to_radians().cos();
        let near = at(1, Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y);
        let far = at(2, Vec3::new(0.0, 9.0, 0.0), Vec3::NEG_Y);
        assert_eq!(edge(&near, &far, crease), Some(true));
        assert_eq!(edge(&far, &near, crease), Some(false));
        assert_eq!(edge(&NOTHING, &near, crease), Some(false));
        assert_eq!(edge(&NOTHING, &NOTHING, crease), None);
    }

    #[test]
    fn a_flat_floor_seen_at_a_grazing_angle_has_no_line() {
        let crease = (180.0f32 - 134.43).to_radians().cos();
        // Two points of one floor far apart in depth, as neighbouring pixels near the horizon are.
        let a = at(1, Vec3::new(0.0, 50.0, -1.0), Vec3::Z);
        let b = at(1, Vec3::new(0.0, 58.0, -1.0), Vec3::Z);
        assert_eq!(edge(&a, &b, crease), None);
    }

    #[test]
    fn a_fold_is_a_crease_by_its_angle() {
        let crease = (180.0f32 - 134.43).to_radians().cos();
        let top = at(1, Vec3::new(0.0, 5.0, 1.0), Vec3::Z);
        let side = at(1, Vec3::new(0.0, 5.0, 0.99), Vec3::NEG_Y);
        assert!(edge(&top, &side, crease).is_some(), "a box's 90° edge");
        let bent = at(1, Vec3::new(0.0, 5.0, 0.99), (Vec3::Z + Vec3::NEG_Y * 0.3).normalize());
        assert_eq!(edge(&top, &bent, crease), None, "a 17° bend is smooth");
    }
}
