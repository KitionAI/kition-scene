//! Contact-hardening for perspective shadow maps in camera renders. Estimate
//! the projected size of the light at nearby blockers, then filter visibility
//! over that footprint. Interpolate comparisons, never depths across an edge.

use glam::{Vec2, Vec3};

use super::Face;

// A fixed pattern in light space avoids frame-to-frame sampling noise. Keep
// the search and the final filter bounded even when a caster touches the lamp.
pub(super) const LIMIT: f32 = 16.0;
const OUTER: [Vec2; 8] = [
    Vec2::new(0.88, 0.0),
    Vec2::new(-0.88, 0.0),
    Vec2::new(0.0, 0.88),
    Vec2::new(0.0, -0.88),
    Vec2::new(0.62, 0.62),
    Vec2::new(-0.62, 0.62),
    Vec2::new(0.62, -0.62),
    Vec2::new(-0.62, -0.62),
];
const INNER: [Vec2; 4] = [Vec2::new(0.39, 0.16), Vec2::new(-0.16, 0.39), Vec2::new(-0.39, -0.16), Vec2::new(0.16, -0.39)];

struct Receiver<'a> {
    face: &'a Face,
    centre: Vec2,
    depth: f32,
    reference: f32,
    gradient: Vec2,
}

impl Face {
    pub(super) fn penumbra(&self, position: Vec2, normal: Vec3, depth: f32, radius: f32) -> f32 {
        let n = self.view.transform_vector3(normal);
        let xy = (position - Vec2::splat(self.size as f32 * 0.5)) * self.texel;
        let projected_normal = Vec2::new(n.x, -n.y);
        let denominator = xy.dot(projected_normal) - n.z;
        // Inverse depth of the receiving plane is affine in map coordinates.
        // Compare each tap at its own depth so slopes do not darken themselves.
        let gradient = if denominator.abs() > 1e-5 { projected_normal * (self.texel / denominator) } else { Vec2::ZERO };
        let receiver = Receiver { face: self, centre: position - Vec2::splat(0.5), depth, reference: depth * (1.0 - 0.5 * self.texel), gradient };
        let extent = radius / (self.texel * depth).max(1e-6);
        receiver.visibility(extent)
    }
}

impl Receiver<'_> {
    /// Share of light blocked at one texel and depth of the blocking layer
    /// relative to the receiver plane at that texel.
    fn blocker(&self, x: i32, y: i32) -> (f32, f32) {
        let size = self.face.size as i32;
        if x < 0 || y < 0 || x >= size || y >= size {
            return (0.0, 0.0);
        }
        let slot = y as usize * self.face.size as usize + x as usize;
        let offset = Vec2::new(x as f32, y as f32) - self.centre;
        let factor = 1.0 + offset.dot(self.gradient);
        if factor <= 0.0 {
            return (0.0, 0.0);
        }
        if let Some(&z) = self.face.depth.get(slot)
            && z * factor < self.reference
        {
            return (1.0, z * factor);
        }
        if let Some(&z) = self.face.near.get(slot)
            && z * factor < self.reference
        {
            return (1.0 - self.face.pass.get(slot).copied().unwrap_or(1.0), z * factor);
        }
        (0.0, 0.0)
    }

    fn filtered(&self, position: Vec2) -> f32 {
        let corner = position.floor();
        let t = position - corner;
        let (x, y) = (corner.x as i32, corner.y as i32);
        let row = |y| {
            let a = self.blocker(x, y).0;
            let b = self.blocker(x + 1, y).0;
            a + (b - a) * t.x
        };
        let a = row(y);
        a + (row(y + 1) - a) * t.y
    }

    fn visibility(&self, extent: f32) -> f32 {
        let mut sum = 0.0;
        let mut weight = 0.0;
        let search = extent.clamp(1.0, LIMIT);
        for offset in std::iter::once(Vec2::ZERO).chain(OUTER) {
            let p = (self.centre + offset * search).round();
            let (coverage, z) = self.blocker(p.x as i32, p.y as i32);
            sum += coverage * z;
            weight += coverage;
        }
        if weight <= 0.0 {
            return 1.0 - self.filtered(self.centre);
        }
        let blocker = sum / weight;
        // Similar triangles: the light's radius times the receiver-blocker
        // separation divided by the distance from the light to the blocker.
        let spread = (extent * (self.depth - blocker) / blocker.max(1e-6)).clamp(0.0, LIMIT);
        let centre = self.filtered(self.centre);
        if spread <= 0.5 {
            return 1.0 - centre;
        }
        let mut blocked = 0.0;
        for offset in INNER.into_iter().chain(OUTER) {
            blocked += self.filtered(self.centre + offset * spread);
        }
        let mean = blocked / (INNER.len() + OUTER.len()) as f32;
        1.0 - (centre + (mean - centre) * (spread - 0.5).min(1.0))
    }
}
