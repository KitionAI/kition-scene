//! A bake written as keyframes: the simulated motion of rigid bodies in their objects' own location
//! and rotation, and the shapes of cloth and soft bodies at the frames that need one, so it is
//! stored, read, edited and exported as any other animation is.

use std::sync::Arc;

use glam::{Mat3, Mat4, Quat, Vec3};
use kition_scene_model::physics::Baked;
use kition_scene_model::scene::{Id, matrix_euler};
use kition_scene_model::{Result, Scene};

/// How far a keyed location may be from the baked one at a frame, in metres.
pub const LOCATION_TOLERANCE: f32 = 1e-4;
/// How far each keyed rotation angle may be from the baked one at a frame, in degrees.
pub const ROTATION_TOLERANCE: f32 = 1e-2;

/// How far a vertex of a keyed shape may be from the baked one at a frame, as a share of the mesh's
/// longest side.
pub const SHAPE_TOLERANCE: f32 = 2e-3;

/// One body's keys, to be read with straight lines between them: the frame and the value in the
/// object's own fields (its parent's frame; rotations in degrees, XYZ Euler).
#[derive(Debug, Clone, PartialEq)]
pub struct BodyKeys {
    pub id: Id,
    pub location: Vec<(i32, Vec3)>,
    pub rotation: Vec<(i32, Vec3)>,
}

/// The keys that move the bodies `ids` as `baked` does over its frames. An angle goes on from the
/// frame before (a body that turns twice reaches 720 degrees), and a frame the straight line
/// between its neighbours gives within the tolerances has no key. A body the bake does not move, or
/// whose frame cannot be undone (a parent scaled to nothing), is left out.
pub fn body_keys(scene: &Scene, baked: &Arc<Baked>, ids: &[Id]) -> Result<Vec<BodyKeys>> {
    let mut at = scene.clone();
    at.physics_cache.baked = Some(Arc::clone(baked));
    at.physics_cache.current = true;
    at.go_to_frame(baked.start as f32);
    let mut runs: Vec<Run> = Vec::new();
    for id in ids {
        let object = at.object(*id)?;
        if baked.bodies.contains_key(id) {
            runs.push(Run {
                id: *id,
                parented: object.parent.is_some(),
                scale: object.scale,
                location: vec![object.location],
                rotation: vec![object.rotation],
            });
        }
    }
    // Only a parent's place changes with the frame here.
    let parents = runs.iter().any(|run| run.parented);
    for index in 0..baked.frames {
        if parents && index > 0 {
            at.go_to_frame(baked.start as f32 + index as f32);
        }
        for run in &mut runs {
            let Some(track) = baked.bodies.get(&run.id) else { continue };
            let Some((position, turn)) = track.frames.get(index).copied() else { continue };
            let frame = if run.parented { at.parent_frame(run.id)? } else { Mat4::IDENTITY };
            let own = frame.inverse() * Mat4::from_scale_rotation_translation(track.scale, turn, position);
            let Some(turn) = turn_of(Mat3::from_mat4(own), run.scale) else { continue };
            let location = own.w_axis.truncate();
            let rotation = nearest(matrix_euler(turn), run.rotation.last().copied().unwrap_or(Vec3::ZERO));
            if index == 0 {
                // Where it starts is where it is: its fields, not what a matrix rounds them to.
                let stays = |own: Vec3, field: Vec3, tolerance: f32| if (own - field).abs().max_element() <= tolerance { field } else { own };
                run.location = vec![stays(location, run.location.first().copied().unwrap_or(location), LOCATION_TOLERANCE)];
                run.rotation = vec![stays(rotation, run.rotation.first().copied().unwrap_or(rotation), ROTATION_TOLERANCE)];
            } else {
                run.location.push(location);
                run.rotation.push(rotation);
            }
        }
    }
    let keys = |samples: &[Vec3], tolerance: f32| -> Vec<(i32, Vec3)> {
        kept(samples, tolerance).into_iter().filter_map(|index| Some((baked.start + index as i32, *samples.get(index)?))).collect()
    };
    Ok(runs
        .into_iter()
        .filter(|run| run.location.len() == baked.frames)
        .map(|run| BodyKeys { id: run.id, location: keys(&run.location, LOCATION_TOLERANCE), rotation: keys(&run.rotation, ROTATION_TOLERANCE) })
        .collect())
}

/// The shapes that carry cloth or soft body `id` through `baked`, to be read with straight lines
/// between them: the frame, and every vertex in the object's own space. A frame the line between its
/// neighbours gives within the tolerance, for every vertex, has no shape; one that never moves has
/// one. Empty for an object the bake does not shape.
pub fn shape_frames(baked: &Baked, id: Id) -> Vec<(i32, Vec<Vec3>)> {
    let Some(frames) = baked.cloths.get(&id) else { return Vec::new() };
    let side = frames.first().map_or(0.0, |points| {
        let (low, high) = points.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), point| (low.min(*point), high.max(*point)));
        (high - low).max_element().max(0.0)
    });
    let samples: Vec<&[Vec3]> = frames.iter().map(Vec::as_slice).collect();
    kept_shapes(&samples, side * SHAPE_TOLERANCE)
        .into_iter()
        .filter_map(|index| Some((baked.start.checked_add(i32::try_from(index).ok()?)?, frames.get(index)?.clone())))
        .collect()
}

/// A body's own fields at each frame.
struct Run {
    id: Id,
    parented: bool,
    scale: Vec3,
    location: Vec<Vec3>,
    rotation: Vec<Vec3>,
}

/// The turn in `own`, a turn after the object's own `scale`; `None` when a scale of nothing hides it.
fn turn_of(own: Mat3, scale: Vec3) -> Option<Mat3> {
    if scale.abs().min_element() < 1e-9 || !own.is_finite() {
        return None;
    }
    let turn = Mat3::from_cols(own.x_axis / scale.x, own.y_axis / scale.y, own.z_axis / scale.z);
    let turn = Quat::from_mat3(&turn).normalize();
    turn.is_finite().then(|| Mat3::from_quat(turn))
}

/// The angles of the same turn as `angles` nearest `previous`: whole turns added, and the other
/// three angles that give one turn, so a curve through them does not jump.
fn nearest(angles: Vec3, previous: Vec3) -> Vec3 {
    let near = |angles: Vec3| angles + 360.0 * ((previous - angles) / 360.0).round();
    let (one, other) = (near(angles), near(Vec3::new(angles.x + 180.0, 180.0 - angles.y, angles.z + 180.0)));
    let far = |angles: Vec3| (angles - previous).abs().element_sum();
    if far(other) < far(one) { other } else { one }
}

/// The samples to keep so that straight lines between them come within `tolerance` of every other
/// one, on each axis: from each kept sample to the farthest one the lines to all between allow. One
/// sample for a body that stays where it is.
fn kept(samples: &[Vec3], tolerance: f32) -> Vec<usize> {
    let samples: Vec<&[Vec3]> = samples.iter().map(std::slice::from_ref).collect();
    kept_shapes(&samples, tolerance)
}

/// [`kept`] for samples of many points, each of which the lines must come near.
fn kept_shapes(samples: &[&[Vec3]], tolerance: f32) -> Vec<usize> {
    let Some(first) = samples.first() else { return Vec::new() };
    let mut kept = vec![0];
    let stays = |sample: &&[Vec3]| sample.iter().zip(*first).all(|(point, first)| (*point - *first).abs().max_element() <= tolerance);
    if samples.iter().all(stays) {
        return kept;
    }
    // The slopes each point's line may have.
    let open = vec![(Vec3::NEG_INFINITY, Vec3::INFINITY); first.len()];
    let (mut anchor, mut from) = (0, *first);
    let mut slopes = open.clone();
    let mut before = *first;
    for (index, sample) in samples.iter().enumerate().skip(1) {
        let span = (index - anchor) as f32;
        let leaves = sample.iter().zip(from).zip(&slopes).any(|((point, from), (low, high))| {
            let slope = (*point - *from) / span;
            slope.cmplt(*low).any() || slope.cmpgt(*high).any()
        });
        if leaves {
            (anchor, from) = (index - 1, before);
            kept.push(anchor);
            slopes.clone_from(&open);
        }
        let span = (index - anchor) as f32;
        for ((point, from), (low, high)) in sample.iter().zip(from).zip(&mut slopes) {
            *low = low.max((*point - Vec3::splat(tolerance) - *from) / span);
            *high = high.min((*point + Vec3::splat(tolerance) - *from) / span);
        }
        before = sample;
    }
    kept.push(samples.len() - 1);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_scene_model::scene::euler_matrix;

    #[test]
    fn a_kept_line_stays_within_the_tolerance_of_every_sample() {
        // A fall, a bounce and a rest.
        let samples: Vec<Vec3> = (0..120)
            .map(|frame| {
                let t = frame as f32 / 24.0;
                let height = if t < 1.0 { 5.0 * (1.0 - t * t) } else { (2.0 * (t - 1.0) - 2.0 * (t - 1.0).powi(2)).max(0.0) };
                Vec3::new(0.3 * t.min(2.0), 0.0, height)
            })
            .collect();
        let chosen = kept(&samples, 1e-3);
        assert!(chosen.len() > 4 && chosen.len() < samples.len(), "{chosen:?}");
        assert_eq!((chosen.first(), chosen.last()), (Some(&0), Some(&119)));
        for (from, to) in chosen.iter().zip(chosen.iter().skip(1)) {
            for index in *from..=*to {
                let line = samples[*from].lerp(samples[*to], (index - from) as f32 / (to - from) as f32);
                assert!((line - samples[index]).abs().max_element() <= 1.01e-3, "{index}: {line} for {}", samples[index]);
            }
        }
        assert_eq!(kept(&[Vec3::ONE; 50], 1e-3), [0], "nothing moves: one key");
        assert!(kept(&[], 1e-3).is_empty());
    }

    #[test]
    fn kept_shapes_carry_every_vertex_at_every_frame() {
        // A sheet of which one corner falls and lands, and the others stay.
        let frames: Vec<Vec<Vec3>> = (0..60)
            .map(|frame| {
                let t = frame as f32 / 24.0;
                let fallen = (4.9 * t * t).min(1.5);
                vec![Vec3::ZERO, Vec3::X * 2.0, Vec3::new(2.0, 2.0, -fallen), Vec3::Y * 2.0]
            })
            .collect();
        let baked =
            Baked { key: 0, start: 5, frames: 60, bodies: Default::default(), cloths: [(7, frames.clone())].into(), hair: Default::default() };
        let shapes = shape_frames(&baked, 7);
        assert_eq!((shapes.first().map(|shape| shape.0), shapes.last().map(|shape| shape.0)), (Some(5), Some(64)));
        assert!(shapes.len() > 3 && shapes.len() < 20, "a frame the lines give has no shape: {}", shapes.len());
        for ((from, first), (to, last)) in shapes.iter().zip(shapes.iter().skip(1)) {
            for frame in *from..=*to {
                let part = (frame - from) as f32 / (to - from) as f32;
                for (vertex, wanted) in frames[(frame - 5) as usize].iter().enumerate() {
                    let line = first[vertex].lerp(last[vertex], part);
                    assert!((line - *wanted).abs().max_element() <= 2.0 * SHAPE_TOLERANCE * 1.01, "vertex {vertex} at {frame}: {line} for {wanted}");
                }
            }
        }
        assert!(shape_frames(&baked, 8).is_empty(), "an object the bake does not shape");
    }

    #[test]
    fn angles_go_on_from_the_frame_before() {
        assert_eq!(nearest(Vec3::new(-170.0, 0.0, 0.0), Vec3::new(175.0, 0.0, 0.0)), Vec3::new(190.0, 0.0, 0.0));
        // Past the pole the same turn has other angles near those before.
        let before = Vec3::new(0.0, 88.0, 0.0);
        let turned = matrix_euler(euler_matrix(Vec3::new(0.0, 92.0, 0.0)));
        let gone_on = nearest(turned, before);
        assert!((gone_on - Vec3::new(0.0, 92.0, 0.0)).abs().max_element() < 0.01, "{turned} read as {gone_on}");
        assert!(euler_matrix(gone_on).abs_diff_eq(euler_matrix(turned), 1e-5), "the same turn");
    }
}
