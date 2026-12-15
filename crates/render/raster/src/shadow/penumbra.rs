//! Filtering for camera shadow maps. Estimate
//! the projected size of the light at nearby blockers, then filter visibility
//! over that footprint. Interpolate comparisons, never depths across an edge.

use glam::{Vec2, Vec3};

use super::Face;

// A fixed pattern in light space avoids frame-to-frame sampling noise. Keep
// the search and the final filter bounded even when a caster touches the lamp.
pub(super) const LIMIT: f32 = 16.0;
const TILE: usize = LIMIT as usize;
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

// Rotate a stratified eight-point pattern in quarter turns. The combined
// disc has 32 distinct projections on each axis, so a straight edge does
// not cross several rows of samples at once. Opposite phases are diagonal
// neighbours in a camera pixel. The pattern never depends on frame number.
const SECTOR: [Vec2; 8] = [
    Vec2::new(-0.720, 0.475),
    Vec2::new(0.860, -0.087),
    Vec2::new(0.276, -0.325),
    Vec2::new(0.534, 0.427),
    Vec2::new(-0.784, -0.369),
    Vec2::new(-0.227, 0.012),
    Vec2::new(-0.128, 0.650),
    Vec2::new(-0.177, -0.592),
];

const fn rotate(mut points: [Vec2; 8]) -> [Vec2; 8] {
    let mut remaining = points.as_mut_slice();
    while let Some((point, rest)) = remaining.split_first_mut() {
        *point = Vec2::new(-point.y, point.x);
        remaining = rest;
    }
    points
}

const DISC: [[Vec2; 8]; 4] = [SECTOR, rotate(SECTOR), rotate(rotate(rotate(SECTOR))), rotate(rotate(SECTOR))];

#[derive(Clone, Copy)]
struct Receiver<'a> {
    face: &'a Face,
    centre: Vec2,
    depth: f32,
    reference: f32,
    gradient: Vec2,
}

/// One tile plus its eight neighbours contains the entire search and filter
/// for every point in the tile. The outermost tap is at 0.88 of the radius,
/// leaving room for both texels of a linear interpolation at either edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct Footprint {
    nearest: f32,
    position: Vec2,
    opaque_max: f32,
}

impl Footprint {
    const EMPTY: Self = Self { nearest: f32::INFINITY, position: Vec2::ZERO, opaque_max: 0.0 };

    fn include(&mut self, nearest: f32, position: Vec2, opaque_max: f32) {
        if nearest < self.nearest {
            self.nearest = nearest;
            self.position = position;
        }
        self.opaque_max = self.opaque_max.max(opaque_max);
    }
}

impl Face {
    pub(super) fn prepare_footprints(&mut self) {
        let size = self.size as usize;
        let stride = size.div_ceil(TILE);
        let mut tiles = vec![Footprint::EMPTY; stride * stride];
        for (y, row) in self.depth.chunks_exact(size).enumerate() {
            let start = (y / TILE) * stride;
            let Some(group) = tiles.get_mut(start..start + stride) else { return };
            for (x, (tile, values)) in group.iter_mut().zip(row.chunks(TILE)).enumerate() {
                let first = x * TILE;
                for (i, &opaque) in values.iter().enumerate() {
                    // Translucent casters can rule out full light, but only
                    // the opaque layer can prove that the light is hidden.
                    let depth = self.near.get(y * size + first + i).map_or(opaque, |z| opaque.min(*z));
                    tile.include(depth, Vec2::new((first + i) as f32, y as f32), opaque);
                }
            }
        }
        self.footprints.reserve(tiles.len());
        for y in 0..stride {
            for x in 0..stride {
                let mut area = Footprint::EMPTY;
                for row in y.saturating_sub(1)..=(y + 1).min(stride - 1) {
                    let start = row * stride;
                    let Some(neighbours) = tiles.get(start + x.saturating_sub(1)..start + (x + 2).min(stride)) else { return };
                    for tile in neighbours {
                        area.include(tile.nearest, tile.position, tile.opaque_max);
                    }
                }
                // Outside a map is lit. This also covers a partial last tile.
                if x == 0 || y == 0 || (x + 2) * TILE > size || (y + 2) * TILE > size {
                    area.opaque_max = f32::INFINITY;
                }
                self.footprints.push(area);
            }
        }
    }

    pub(super) fn sun_disc(&self, position: Vec2, reference: f32, spread: f32, phase: Option<usize>) -> f32 {
        let receiver = Receiver { face: self, centre: position - Vec2::splat(0.5), depth: reference, reference, gradient: Vec2::ZERO };
        1.0 - receiver.disc(spread, phase)
    }

    pub(super) fn penumbra(&self, position: Vec2, normal: Vec3, depth: f32, radius: f32, phase: Option<usize>) -> f32 {
        let n = self.view.transform_vector3(normal);
        let xy = (position - Vec2::splat(self.size as f32 * 0.5)) * self.texel;
        let projected_normal = Vec2::new(n.x, -n.y);
        let denominator = xy.dot(projected_normal) - n.z;
        // Inverse depth of the receiving plane is affine in map coordinates.
        // Compare each tap at its own depth so slopes do not darken themselves.
        let gradient = if denominator.abs() > 1e-5 { projected_normal * (self.texel / denominator) } else { Vec2::ZERO };
        let receiver = Receiver { face: self, centre: position - Vec2::splat(0.5), depth, reference: depth * (1.0 - 0.5 * self.texel), gradient };
        let extent = radius / (self.texel * depth).max(1e-6);
        receiver.visibility(extent, phase)
    }
}

impl Receiver<'_> {
    /// Share of light blocked at one texel and depth of the blocking layer
    /// relative to the receiver plane at that texel.
    #[inline]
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

    // Share the bounds and receiving plane calculation across the four
    // neighbours. Only blended maps need the second depth layer.
    #[inline]
    fn opaque_quad(&self, corner: Vec2, x: i32, y: i32, t: Vec2) -> Option<f32> {
        let size = self.face.size as i32;
        if x < 0 || y < 0 || x + 1 >= size || y + 1 >= size {
            return None;
        }
        let slot = y as usize * self.face.size as usize + x as usize;
        let next = slot + self.face.size as usize;
        let top = self.face.depth.get(slot..slot + 2)?;
        let bottom = self.face.depth.get(next..next + 2)?;
        let compare = |depth: f32, factor: f32| f32::from(factor > 0.0 && depth * factor < self.reference);
        let row = |values: &[f32], factor: f32| {
            let [left, right] = values else { return None };
            let a = compare(*left, factor);
            let b = compare(*right, factor + self.gradient.x);
            Some(a + (b - a) * t.x)
        };
        let factor = 1.0 + (corner - self.centre).dot(self.gradient);
        let a = row(top, factor)?;
        let b = row(bottom, factor + self.gradient.y)?;
        Some(a + (b - a) * t.y)
    }

    #[inline]
    fn filtered(&self, position: Vec2) -> f32 {
        let corner = position.floor();
        let t = position - corner;
        let (x, y) = (corner.x as i32, corner.y as i32);
        if self.face.near.is_empty()
            && let Some(blocked) = self.opaque_quad(corner, x, y, t)
        {
            return blocked;
        }
        let row = |y| {
            let a = self.blocker(x, y).0;
            let b = self.blocker(x + 1, y).0;
            a + (b - a) * t.x
        };
        let a = row(y);
        a + (row(y + 1) - a) * t.y
    }

    fn disc(&self, spread: f32, phase: Option<usize>) -> f32 {
        Self::integrate(phase, |offset| self.filtered(self.centre + offset * spread))
    }

    fn integrate(phase: Option<usize>, sample: impl Fn(Vec2) -> f32) -> f32 {
        let taps = match phase.and_then(|i| DISC.get(i)) {
            Some(part) => part.as_slice(),
            None => DISC.as_flattened(),
        };
        let mut blocked = 0.0;
        for &offset in taps {
            blocked += sample(offset);
        }
        blocked / taps.len() as f32
    }

    fn visibility(&self, extent: f32, phase: Option<usize>) -> f32 {
        let mut sum = 0.0;
        let mut weight = 0.0;
        let search = extent.clamp(1.0, LIMIT);
        let origin = self.centre + Vec2::splat(0.5);
        let stride = (self.face.size as usize).div_ceil(TILE);
        let last = self.face.size as usize - 1;
        let tile = (origin.y as usize).min(last) / TILE * stride + (origin.x as usize).min(last) / TILE;
        let area = self.face.footprints.get(tile);
        if let Some(area) = area {
            // Bound the plane correction over the full footprint before
            // skipping comparisons. A steep receiver may cross the light plane.
            let slope = LIMIT * (self.gradient.x.abs() + self.gradient.y.abs());
            if slope < 1.0 {
                if area.nearest * (1.0 - slope) >= self.reference {
                    return 1.0;
                }
                if area.opaque_max * (1.0 + slope) < self.reference {
                    return 0.0;
                }
            }
        }
        for offset in std::iter::once(Vec2::ZERO).chain(OUTER) {
            let p = (origin + offset * search).floor();
            let (coverage, z) = self.blocker(p.x as i32, p.y as i32);
            sum += coverage * z;
            weight += coverage;
        }
        let blocker = if weight > 0.0 {
            sum / weight
        } else {
            // A thin caster can fit between all nine search points. Recover
            // its depth on the receiver plane to choose a filter radius only.
            // Actual visibility still comes from the depth and alpha taps.
            let Some(area) = area else { return 1.0 - self.filtered(self.centre) };
            let depth = area.nearest * (1.0 + (area.position - self.centre).dot(self.gradient));
            if !(depth > 0.0 && depth < self.reference) {
                return 1.0 - self.filtered(self.centre);
            }
            depth
        };
        // Similar triangles: the light's radius times the receiver-blocker
        // separation divided by the distance from the light to the blocker.
        let spread = (extent * (self.depth - blocker) / blocker.max(1e-6)).clamp(0.0, LIMIT);
        if spread <= 0.5 {
            return 1.0 - self.filtered(self.centre);
        }
        let mean = if weight > 0.0 {
            self.disc(spread, phase)
        } else {
            // The nearest layer in the tile may be beside the disc. A
            // different surface near contact must not inherit its width.
            // Invert the spread equation at each tap, allowing one texel
            // for interpolation towards the centre.
            Self::integrate(phase, |offset| {
                let delta = offset * spread;
                let distance = (delta.abs().max_element() - 1.0).max(0.0);
                let limit = self.depth * extent / (extent + distance).max(1e-6);
                let tap = Self { reference: self.reference.min(limit), ..*self };
                tap.filtered(self.centre + delta)
            })
        };
        if spread >= 1.5 {
            return 1.0 - mean;
        }
        let centre = self.filtered(self.centre);
        1.0 - (centre + (mean - centre) * (spread - 0.5))
    }
}
