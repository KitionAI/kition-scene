//! Approximate the angular extent of a lamp in the direct specular term.
//! A narrow cosine power looks locally like a Gaussian with variance 1 / power.
//! Add the projected light's second moments to that variance in the plane
//! perpendicular to the half vector. The determinant compensates the peak as
//! the lobe spreads. This is a smooth approximation, not a hard-edged reflection.

use glam::{Mat4, Vec2, Vec3};
use kition_scene_model::LightKind;

#[derive(Clone, Copy)]
pub(super) enum Emitter {
    Centre,
    Sphere { radius: f32 },
    Rectangle { u: Vec3, v: Vec3 },
}

impl Emitter {
    pub(super) fn new(kind: LightKind, radius: f32, world: Mat4) -> Self {
        if !(radius > 0.0 && radius.is_finite()) {
            return Self::Centre;
        }
        match kind {
            LightKind::Sun => Self::Centre,
            LightKind::Point | LightKind::Spot => Self::Sphere { radius },
            LightKind::Area => {
                let u = world.transform_vector3(Vec3::X * (radius * 0.5));
                let v = world.transform_vector3(Vec3::Y * (radius * 0.5));
                let extent = u.length_squared() + v.length_squared();
                if extent.is_finite() && extent > 0.0 { Self::Rectangle { u, v } } else { Self::Centre }
            }
        }
    }

    /// The shadow map takes one side length for area lights. Match the area
    /// in world space, including scales inherited from a parent.
    pub(super) fn shadow_size(self, radius: f32) -> f32 {
        match self {
            Self::Rectangle { u, v } => {
                let side = 2.0 * u.cross(v).length().sqrt();
                if side.is_finite() { side } else { radius }
            }
            _ => radius,
        }
    }

    pub(super) fn gloss(self, normal: Vec3, directions: Vec3, distance_squared: f32, power: f32, axes: Option<(Vec3, f32)>) -> f32 {
        let half = directions.normalize_or_zero();
        let alignment = normal.dot(half).max(0.0);
        let normalization = 8.0 * std::f32::consts::PI;
        let projected = distance_squared * directions.length_squared();
        if power <= 0.0 || !projected.is_finite() || projected <= 1e-12 {
            return alignment.powf(power) * (power + 8.0) / normalization;
        }
        if let Some((wide, aspect)) = axes {
            return self.brushed(normal, half, wide, aspect, power, projected);
        }
        if matches!(self, Self::Centre) {
            return alignment.powf(power) * (power + 8.0) / normalization;
        }
        let (exponent, gain) = match self {
            Self::Centre => (power, 1.0),
            Self::Sphere { radius } => {
                // A uniform disc has variance r² / 4 along either diameter.
                let variance = (radius * radius / projected).min(1.0) * 0.25;
                let gain = (1.0 + power * variance).recip();
                (power * gain, gain)
            }
            Self::Rectangle { u, v } => {
                // A uniform interval [-u,u] has variance u² / 3. Bound each
                // projected axis near the lamp before forming the covariance.
                let project = |axis: Vec3| project_axis(axis, half, power, projected);
                let a = project(u);
                let b = project(v);
                // det(I + aaᵀ + bbᵀ) on the two-dimensional tangent plane.
                let determinant = 1.0 + a.length_squared() + b.length_squared() + a.cross(b).length_squared();
                // The inverse along a direction is the variance perpendicular
                // to it divided by the determinant. At the peak only gain matters.
                let across = half.cross(normal).normalize_or_zero();
                let variance = 1.0 + across.dot(a).powi(2) + across.dot(b).powi(2);
                (power * (variance / determinant).min(1.0), determinant.sqrt().recip())
            }
        };
        let response = alignment.min(1.0).powf(exponent) * (power + 8.0) * gain / normalization;
        if response.is_finite() { response } else { 0.0 }
    }

    /// Start with an ellipse of unit determinant in the material frame. Add
    /// the projected lamp covariance there so turning either one turns the
    /// highlight. The inverse covariance sets falloff and its determinant
    /// compensates the peak, as for a round lobe.
    fn brushed(self, normal: Vec3, half: Vec3, wide: Vec3, aspect: f32, power: f32, projected: f32) -> f32 {
        let cosine = normal.dot(half).min(1.0);
        if cosine <= 0.0 {
            return 0.0;
        }
        let narrow = normal.cross(wide);
        let b = aspect * aspect;
        let (mut xx, mut yy, mut xy) = (b.recip(), b, 0.0);
        match self {
            Self::Centre => {}
            Self::Sphere { radius } => {
                let spread = power * (radius * radius / projected).min(1.0) * 0.25;
                xx += spread;
                yy += spread;
            }
            Self::Rectangle { u, v } => {
                // Rotate the axes from the normal to the half vector by the
                // shortest arc. This remains defined at the highlight centre.
                let rotate = |t: Vec3| t - (normal + half) * (t.dot(half) / (1.0 + cosine));
                let (x, y) = (rotate(wide), rotate(narrow));
                for edge in [u, v] {
                    let axis = project_axis(edge, half, power, projected);
                    let (a, b) = (axis.dot(x), axis.dot(y));
                    xx += a * a;
                    yy += b * b;
                    xy += a * b;
                }
            }
        }
        let det = (xx * yy - xy * xy).max(1.0);
        let d = Vec2::new(half.dot(wide), half.dot(narrow)).normalize_or_zero();
        let exponent = power * (yy * d.x * d.x + xx * d.y * d.y - 2.0 * xy * d.x * d.y).max(0.0) / det;
        let response = cosine.powf(exponent) * (power + 8.0) / (8.0 * std::f32::consts::PI * det.sqrt());
        if response.is_finite() { response } else { 0.0 }
    }
}

fn project_axis(axis: Vec3, half: Vec3, power: f32, projected: f32) -> Vec3 {
    let tangent = axis - half * axis.dot(half);
    tangent * (power / (3.0 * projected.max(tangent.length_squared()))).sqrt()
}
