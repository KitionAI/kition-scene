//! Clip only triangles that cross the light's near plane. Clipping the sides
//! first keeps even an intersection close to the eye inside the depth map.

use glam::{Mat4, Vec2, Vec4};
use kition_scene_model::Bounds;

use super::{Face, Skin};

/// Whether a whole mesh lies beside what `matrix` shows: a single separating plane is enough.
/// Test in object space, including the overlap between adjacent cube faces.
pub(crate) fn outside(matrix: Mat4, bounds: Bounds) -> bool {
    let (x, y, w) = (matrix.row(0), matrix.row(1), matrix.row(3));
    let centre = bounds.center().extend(1.0);
    let half = bounds.size() * 0.5;
    [w - x, w + x, w - y, w + y].into_iter().any(|plane| {
        let radius = plane.truncate().abs().dot(half);
        let margin = plane.abs().dot(centre.abs()) + radius;
        plane.dot(centre) + radius < -margin * (8.0 * f32::EPSILON)
    })
}

#[derive(Clone, Copy)]
struct Corner {
    clip: Vec4,
    depth: f32,
    uv: Vec2,
}

impl Corner {
    // Always start at the inside end so adjoining triangles give identical
    // positions for a shared edge, regardless of winding.
    fn intersection(self, other: Self, inside: f32, outside: f32) -> Self {
        let t = inside / (inside - outside);
        Self { clip: self.clip.lerp(other.clip, t), depth: self.depth + (other.depth - self.depth) * t, uv: self.uv.lerp(other.uv, t) }
    }
}

impl Face {
    pub(super) fn clipped(&mut self, vertices: [(Vec4, f32); 3], uvs: Option<[Vec2; 3]>, skin: Option<&Skin>, blended: bool) {
        let mut polygon = Vec::with_capacity(8);
        let mut next = Vec::with_capacity(8);
        for ((clip, depth), uv) in vertices.into_iter().zip(uvs.unwrap_or_default()) {
            polygon.push(Corner { clip, depth, uv });
        }
        for plane in [Vec4::W + Vec4::X, Vec4::W - Vec4::X, Vec4::W + Vec4::Y, Vec4::W - Vec4::Y, Vec4::Z] {
            let Some(mut previous) = polygon.last().copied() else { return };
            let mut a = plane.dot(previous.clip);
            next.clear();
            for &current in &polygon {
                let b = plane.dot(current.clip);
                if a >= 0.0 && b < 0.0 {
                    next.push(previous.intersection(current, a, b));
                } else if a < 0.0 && b >= 0.0 {
                    next.push(current.intersection(previous, b, a));
                }
                if b >= 0.0 {
                    next.push(current);
                }
                previous = current;
                a = b;
            }
            std::mem::swap(&mut polygon, &mut next);
        }
        let Some((&first, rest)) = polygon.split_first() else { return };
        for edge in rest.windows(2) {
            let &[a, b] = edge else { continue };
            let corners = [first, a, b];
            if corners.iter().any(|v| v.clip.w <= 0.0) {
                continue;
            }
            let points = corners.map(|v| (v.clip, v.depth));
            self.project(points, uvs.map(|_| corners.map(|v| v.uv)), skin, blended);
        }
    }
}
