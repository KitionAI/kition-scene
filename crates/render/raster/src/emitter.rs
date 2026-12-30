//! Approximate the angular extent of a lamp in the direct specular term.
//! A narrow cosine power looks locally like a Gaussian with variance 1 / power.
//! Add the projected light's second moments to that variance in the plane
//! perpendicular to the half vector. The determinant compensates the peak as
//! the lobe spreads. This is a smooth approximation, not a hard-edged reflection.

use glam::{Mat4, Vec2, Vec3};
use kition_scene_model::LightKind;

/// What a lamp shines from: a place without a size, a ball around it, or a panel by its half axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Emitter {
    Centre,
    Sphere { radius: f32 },
    Rectangle { u: Vec3, v: Vec3 },
}

impl Emitter {
    /// `height` is an area light's other side, when it is not square.
    pub(super) fn new(kind: LightKind, radius: f32, height: Option<f32>, world: Mat4) -> Self {
        if !(radius > 0.0 && radius.is_finite()) {
            return Self::Centre;
        }
        match kind {
            LightKind::Sun => Self::Centre,
            LightKind::Point | LightKind::Spot => Self::Sphere { radius },
            LightKind::Area => {
                let u = world.transform_vector3(Vec3::X * (radius * 0.5));
                let v = world.transform_vector3(Vec3::Y * (height.unwrap_or(radius) * 0.5));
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

    /// Project the visible solid angle of a rectangle onto the receiving
    /// hemisphere. Return a multiplier for the centre's incident power, which
    /// already contains the lamp cosine and the inverse squared distance.
    pub(super) fn diffuse(self, normal: Vec3, light: Vec3, distance_squared: f32) -> f32 {
        let centre = normal.dot(light);
        let Self::Rectangle { u, v } = self else { return centre.max(0.) };
        let r = distance_squared.sqrt();
        let height = centre * r;
        let span = normal.dot(u).abs() + normal.dot(v).abs();
        if height + span <= 0. {
            return 0.;
        }
        let projected = light.dot(u.cross(v)).abs();
        let axis = light * r;
        // A vanishing solid angle makes the edge sum ill-conditioned. Two
        // Gauss points per axis also suffice for small, fully visible lamps.
        if projected < 1e-5 * distance_squared || (height >= span && u.length_squared() + v.length_squared() < 0.012 * distance_squared) {
            let a = (u + v) / 3_f32.sqrt();
            let b = (u - v) / 3_f32.sqrt();
            let mut sum = 0.;
            for d in [axis + a, axis - a, axis + b, axis - b] {
                let ratio = distance_squared / d.length_squared().max(1e-6);
                sum += normal.dot(d).max(0.) * ratio * ratio;
            }
            return sum / (4. * r);
        }
        // Each directed edge contributes half its spherical arc angle
        // about its pole. Clipping adds the arc along the horizon, too.
        let mut total = 0.;
        let mut first = None;
        let mut last = None;
        let edge = |p: Vec3, q: Vec3| {
            let pole = p.cross(q);
            let length = pole.length();
            if length > 0. { normal.dot(pole) * (length.atan2(p.dot(q)) / length) } else { 0. }
        };
        let mut add = |p: Vec3| {
            if let Some(prev) = last {
                total += edge(prev, p);
            } else {
                first = Some(p);
            }
            last = Some(p);
        };
        let mut previous = axis - u + v;
        let mut side = normal.dot(previous);
        for corner in [axis - u - v, axis + u - v, axis + u + v, axis - u + v] {
            let next = normal.dot(corner);
            if (side > 0.) != (next > 0.) {
                add(previous.lerp(corner, side / (side - next)));
            }
            if next > 0. {
                add(corner);
            }
            previous = corner;
            side = next;
        }
        if let (Some(a), Some(b)) = (last, first) {
            total += edge(a, b);
        }
        let value = total.abs() * distance_squared / (8. * projected);
        if value.is_finite() { value } else { 0. }
    }

    /// Isotropic dielectric reflection, expressed relative to a unit Lambertian.
    /// Integrate the lamp approximately by adding its projected spread to the
    /// squared GGX slope parameter. Keep both axes for long thin panels.
    pub(super) fn dielectric(self, normal: Vec3, eye: Vec3, light: Vec3, distance_squared: f32, roughness: f32) -> f32 {
        let view = normal.dot(eye).clamp(0., 1.);
        let incoming = normal.dot(light).clamp(0., 1.);
        let sum = light + eye;
        let half = sum.normalize_or_zero();
        let cosine = normal.dot(half).clamp(0., 1.);
        let alpha2 = roughness.clamp(0.03, 1.).powi(4);
        let projected = distance_squared * sum.length_squared();
        let (width, across) = match self {
            Self::Centre => (alpha2, alpha2),
            Self::Sphere { radius } => {
                let spread = alpha2 + (radius * radius / projected.max(1e-12)).min(1.) * 0.5;
                (spread, spread)
            }
            Self::Rectangle { u, v } => {
                let a = project_axis(u, half, 2., projected);
                let b = project_axis(v, half, 2., projected);
                let det = alpha2 * (alpha2 + a.length_squared() + b.length_squared()) + a.cross(b).length_squared();
                let perpendicular = half.cross(normal).normalize_or_zero();
                let minor = alpha2 + perpendicular.dot(a).powi(2) + perpendicular.dot(b).powi(2);
                (det.sqrt(), det / minor)
            }
        };
        let cos2 = cosine * cosine;
        let slope = cos2 + (1. - cos2) / across;
        // Height-correlated Smith visibility. The incident power already
        // contains 1 / pi, which cancels the distribution's normalization.
        let smith = |c: f32| (alpha2 + (1. - alpha2) * c * c).sqrt();
        let visibility = 0.5 / (incoming * smith(view) + view * smith(incoming)).max(1e-6);
        let result = visibility / (width * slope * slope);
        if result.is_finite() { result } else { 0. }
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
