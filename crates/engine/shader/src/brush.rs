//! The two principal directions of a single reflective lobe. A brush direction
//! is an axis, so turning it halfway round gives the same distribution.

use glam::Vec3;

use crate::Space;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    tangent: Vec3,
    cos: f32,
    sin: f32,
    aspect: f32,
}

impl Brush {
    pub(crate) fn new(amount: f32, turns: f32, tangent: Vec3) -> Option<Self> {
        if amount == 0.0 || !amount.is_finite() || !turns.is_finite() || !tangent.is_finite() {
            return None;
        }
        // Negative Glossy anisotropy exchanges the two axes. Work in turns
        // before multiplying by tau so large finite inputs cannot overflow.
        let angle = turns.rem_euclid(0.5) + if amount < 0.0 { 0.25 } else { 0.0 };
        let (sin, cos) = (angle * std::f32::consts::TAU).sin_cos();
        let aspect = (1.0 - 0.9 * amount.abs().min(1.0)).sqrt();
        Some(Self { tangent, cos, sin, aspect })
    }

    /// The broad axis and the factor for the narrow slope. Divide the other
    /// slope by the same factor to preserve the product of the two widths.
    pub fn axes(self, normal: Vec3, fallback: Vec3, roughness: f32) -> Option<(Vec3, f32)> {
        let tangent = if self.tangent == Vec3::ZERO { fallback } else { self.tangent };
        let along = (tangent - normal * normal.dot(tangent)).try_normalize()?;
        let wide = along * self.cos + normal.cross(along) * self.sin;
        let aspect = self.aspect.max(roughness * roughness);
        (aspect < 1.0).then_some((wide, aspect))
    }
}

impl Space {
    /// Use UVs where available. Otherwise follow a lathed part around its own
    /// Z axis, even when the object moves, turns or has a non-uniform scale.
    pub fn surface_tangent(&self, position: Vec3, normal: Vec3, uv_tangent: Vec3) -> Vec3 {
        let projected = |t: Vec3| (t - normal * normal.dot(t)).try_normalize();
        if let Some(along) = projected(uv_tangent) {
            return along;
        }
        let around = Vec3::Z.cross(self.object(position));
        let world = |axis| self.object_to_world.transform_vector3(axis);
        projected(world(around)).or_else(|| projected(world(Vec3::X))).or_else(|| projected(world(Vec3::Y))).unwrap_or(Vec3::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Quat};

    #[test]
    fn brushed_turning_follows_the_object_and_uvs_take_precedence() {
        let transform = Mat4::from_scale_rotation_translation(Vec3::new(2.0, 0.5, 1.0), Quat::from_rotation_x(1.0), Vec3::new(4.0, 1.0, 3.0));
        let space = Space::new(transform, -Vec3::ONE, Vec3::ONE);
        let normal = transform.transform_vector3(Vec3::Z);
        let p = transform.transform_point3(Vec3::X);
        let expected = transform.transform_vector3(Vec3::Y).normalize();
        assert!(space.surface_tangent(p, normal, Vec3::ZERO).abs_diff_eq(expected, 1e-5));
        assert!(space.surface_tangent(p, normal, Vec3::X).abs_diff_eq(Vec3::X, 1e-5));
        let brush = Brush::new(0.9, 0.25, Vec3::ZERO).unwrap();
        assert!(brush.axes(normal, Vec3::X, 0.3).unwrap().0.abs_diff_eq(expected, 1e-5));
        assert!(brush.axes(Vec3::Z, Vec3::Z, 0.3).is_none());
        assert!(Brush::new(f32::NAN, 0.0, Vec3::X).is_none());
        assert!(Brush::new(0.5, f32::MAX, Vec3::X).unwrap().axes(Vec3::Z, Vec3::ZERO, 0.2).unwrap().0.is_finite());
    }
}
