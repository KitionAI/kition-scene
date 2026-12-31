//! Filtering for camera shadow maps. Estimate
//! the projected size of the light at nearby blockers, then filter visibility
//! over that footprint. Interpolate comparisons, never depths across an edge.

use std::ops::Range;

use glam::{Vec2, Vec3};

use super::Face;

// A fixed pattern in light space avoids frame-to-frame sampling noise. Keep
// the search and the final filter bounded even when a caster touches the lamp.
/// Texels each way of the squares that share what a look can meet.
pub const TILE: usize = 16;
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

// One tap per row and column of an 8 x 8 grid in each phase. After all
// quarter turns there is one tap in each of the 32 rows and columns.
const STRIP: [Vec2; 8] = [
    Vec2::new(-0.96875, -0.21875),
    Vec2::new(-0.65625, 0.53125),
    Vec2::new(-0.40625, -0.78125),
    Vec2::new(-0.03125, 0.09375),
    Vec2::new(0.15625, -0.59375),
    Vec2::new(0.46875, 0.90625),
    Vec2::new(0.71875, 0.28125),
    Vec2::new(0.84375, -0.34375),
];
const SQUARE: [[Vec2; 8]; 4] = [STRIP, rotate(STRIP), rotate(rotate(STRIP)), rotate(rotate(rotate(STRIP)))];

/// Places in a disc: all of them, or the quarter that one of a pixel's samples takes.
pub(super) fn disc(phase: Option<usize>) -> &'static [Vec2] {
    phase.and_then(|quarter| DISC.get(quarter)).map_or(DISC.as_flattened(), |part| part.as_slice())
}

#[derive(Clone, Copy)]
pub(super) struct Receiver<'a> {
    face: &'a Face,
    centre: Vec2,
    depth: f32,
    reference: f32,
    gradient: Vec2,
    axes: Option<[Vec2; 2]>,
    partial: bool,
}

/// A tile plus enough surrounding tiles to hold the search and filter
/// for every receiver in the tile, including linear interpolation.
#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    /// The least depth, and where that is.
    pub nearest: f32,
    pub position: Vec2,
    /// The greatest depth of what lets no light through.
    pub opaque_max: f32,
    /// Something covers part of a texel, or lets part of the light through behind the nearest such thing.
    pub partial: bool,
}

impl Footprint {
    const EMPTY: Self = Self { nearest: f32::INFINITY, position: Vec2::ZERO, opaque_max: 0.0, partial: false };

    fn include(&mut self, nearest: f32, position: Vec2, opaque_max: f32) {
        if nearest < self.nearest {
            self.nearest = nearest;
            self.position = position;
        }
        self.opaque_max = self.opaque_max.max(opaque_max);
    }

    // Reduce one row in registers. Keep the first minimum in raster order
    // and convert its coordinates only once, even for a sloping surface.
    fn include_row(&mut self, x: usize, y: usize, samples: impl Iterator<Item = (f32, f32)>) {
        let mut nearest = self.nearest;
        let mut farthest = self.opaque_max;
        let mut column = x;
        for (i, (depth, opaque)) in samples.enumerate() {
            if depth < nearest {
                column = x + i;
                nearest = depth;
            }
            if opaque > farthest {
                farthest = opaque;
            }
        }
        if nearest < self.nearest {
            self.nearest = nearest;
            self.position = Vec2::new(column as f32, y as f32);
        }
        self.opaque_max = farthest;
    }
}

impl Face {
    pub(super) fn begin_footprints(&mut self) {
        self.tile_rows.resize((self.size as usize).div_ceil(TILE), 0..0);
    }

    // Use the same exclusive limits as the raster loop, including clipped
    // triangles. Extra tiles cost a scan but cannot change the depth bounds.
    pub(super) fn touch_tiles(&mut self, x: Range<usize>, y: Range<usize>) {
        let columns = x.start / TILE..x.end.div_ceil(TILE);
        if let Some(rows) = self.tile_rows.get_mut(y.start / TILE..y.end.div_ceil(TILE)) {
            for row in rows {
                row.start = if Range::is_empty(row) { columns.start } else { row.start.min(columns.start) };
                row.end = row.end.max(columns.end);
            }
        }
    }

    pub(super) fn prepare_footprints(&mut self) {
        let rows = std::mem::take(&mut self.tile_rows);
        if self.depth.is_empty() {
            return;
        }
        let size = self.size as usize;
        let stride = size.div_ceil(TILE);
        // An untouched tile has no blocker and cannot prove full shadow.
        let clear = Footprint { opaque_max: f32::INFINITY, ..Footprint::EMPTY };
        let mut tiles = vec![clear; stride * stride];
        for (band, (span, group)) in rows.into_iter().zip(tiles.chunks_exact_mut(stride)).enumerate() {
            if span.is_empty() {
                continue;
            }
            let x = span.start * TILE;
            let end = (span.end * TILE).min(size);
            let Some(active) = group.get_mut(span) else { return };
            active.fill(Footprint::EMPTY);
            for y in band * TILE..((band + 1) * TILE).min(size) {
                let base = y * size;
                let Some(row) = self.depth.get(base + x..base + end) else { return };
                for (i, (tile, values)) in active.iter_mut().zip(row.chunks(TILE)).enumerate() {
                    let first = x + i * TILE;
                    let offset = base + first;
                    // A blended caster can rule out full light. Only the
                    // opaque layer can prove that the light is hidden.
                    if let Some(blended) = self.near.get(offset..offset + values.len()) {
                        tile.include_row(first, y, values.iter().zip(blended).map(|(&z, &b)| (z.min(b), z)));
                    } else {
                        tile.include_row(first, y, values.iter().map(|&z| (z, z)));
                    }
                }
            }
        }
        self.coverage.pack();
        for (index, depth, position) in self.coverage.bounds() {
            if let Some(tile) = tiles.get_mut(index) {
                tile.include(depth, position, 0.0);
                tile.partial = true;
            }
        }
        let reach = self.filter_radius.div_ceil(TILE);
        self.footprints.reserve(tiles.len());
        for y in 0..stride {
            for x in 0..stride {
                let mut area = Footprint::EMPTY;
                for row in y.saturating_sub(reach)..=(y + reach).min(stride - 1) {
                    let start = row * stride;
                    let Some(neighbours) = tiles.get(start + x.saturating_sub(reach)..start + (x + reach + 1).min(stride)) else { return };
                    for tile in neighbours {
                        area.include(tile.nearest, tile.position, tile.opaque_max);
                        area.partial |= tile.partial;
                    }
                }
                // Outside a map is lit. This also covers a partial last tile.
                if x < reach || y < reach || (x + reach + 1) * TILE > size || (y + reach + 1) * TILE > size {
                    area.opaque_max = f32::INFINITY;
                }
                self.footprints.push(area);
            }
        }
    }

    pub(super) fn sun_disc(&self, position: Vec2, reference: f32, spread: f32, phase: Option<usize>) -> f32 {
        1.0 - Receiver::flat(self, position - Vec2::splat(0.5), reference).mean(spread, phase)
    }

    pub(super) fn penumbra(&self, position: Vec2, normal: Vec3, depth: f32, map: &super::ShadowMap, phase: Option<usize>) -> f32 {
        let n = self.view.transform_vector3(normal);
        let xy = (position - Vec2::splat(self.size as f32 * 0.5)) * self.texel;
        let projected_normal = Vec2::new(n.x, -n.y);
        let denominator = xy.dot(projected_normal) - n.z;
        // Inverse depth of the receiving plane is affine in map coordinates.
        // Compare each tap at its own depth so slopes do not darken themselves.
        let gradient = if denominator.abs() > 1e-5 { projected_normal * (self.texel / denominator) } else { Vec2::ZERO };
        // Differentiate the cube-face projection (x / -z, y / z) at the
        // receiver. A tilted emitter can project to a skewed parallelogram.
        // Normalise by its enclosing half-width to preserve the tile bound.
        let mut radius = map.source_radius;
        let axes = map.rectangle.and_then(|basis| {
            let [u, v] = basis.map(|axis| {
                let a = self.view.transform_vector3(axis);
                Vec2::new(a.x, -a.y) + xy * a.z
            });
            let bound = (u.abs() + v.abs()).max_element();
            if !bound.is_finite() || bound <= 1e-8 {
                return None;
            }
            radius = bound;
            Some([u / bound, v / bound])
        });
        let receiver = Receiver {
            axes,
            face: self,
            partial: false,
            centre: position - Vec2::splat(0.5),
            depth,
            reference: depth * (1.0 - 0.5 * self.texel),
            gradient,
        };
        let extent = radius / (self.texel * depth).max(1e-6);
        receiver.visibility(extent, phase)
    }
}

impl<'a> Receiver<'a> {
    /// What faces the light, at `centre` (in texels, from the middle of the first): what is nearer
    /// than `reference` stops its light.
    pub(super) fn flat(face: &'a Face, centre: Vec2, reference: f32) -> Self {
        Self { face, partial: face.coverage.has_layers(), centre, depth: reference, reference, gradient: Vec2::ZERO, axes: None }
    }

    /// Share of light blocked at one texel and depth of the blocking layer
    /// relative to the receiver plane at that texel.
    #[inline]
    pub(super) fn blocker(&self, x: i32, y: i32) -> (f32, f32) {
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
        let base = if let Some(&z) = self.face.near.get(slot)
            && z * factor < self.reference
        {
            (1.0 - self.face.pass.get(slot).copied().unwrap_or(1.0), z * factor)
        } else {
            (0.0, 0.0)
        };
        if self.partial { self.face.coverage.blocker(x as usize, y as usize, factor, self.gradient, self.reference, base) } else { base }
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
    pub(super) fn filtered(&self, position: Vec2) -> f32 {
        let corner = position.floor();
        let t = position - corner;
        let (x, y) = (corner.x as i32, corner.y as i32);
        if !self.partial
            && self.face.near.is_empty()
            && let Some(blocked) = self.opaque_quad(corner, x, y, t)
        {
            return blocked;
        }
        Self::bilinear(x, y, t, |x, y| self.blocker(x, y).0)
    }

    #[inline]
    fn bilinear(x: i32, y: i32, t: Vec2, tap: impl Fn(i32, i32) -> f32) -> f32 {
        let row = |y| {
            let a = tap(x, y);
            let b = tap(x + 1, y);
            a + (b - a) * t.x
        };
        let a = row(y);
        a + (row(y + 1) - a) * t.y
    }

    fn mean(&self, spread: f32, phase: Option<usize>) -> f32 {
        self.integrate(phase, |offset| self.filtered(self.centre + offset * spread))
    }

    fn project(&self, offset: Vec2) -> Vec2 {
        self.axes.map_or(offset, |[u, v]| u * offset.x + v * offset.y)
    }

    fn integrate(&self, phase: Option<usize>, sample: impl Fn(Vec2) -> f32) -> f32 {
        let pattern = if self.axes.is_some() { &SQUARE } else { &DISC };
        let taps = match phase.and_then(|i| pattern.get(i)) {
            Some(part) => part.as_slice(),
            None => pattern.as_flattened(),
        };
        let mut blocked = 0.0;
        for &offset in taps {
            blocked += sample(self.project(offset));
        }
        blocked / taps.len() as f32
    }

    fn visibility(mut self, extent: f32, phase: Option<usize>) -> f32 {
        let mut sum = 0.0;
        let mut weight = 0.0;
        let radius = self.face.filter_radius as f32;
        let search = extent.clamp(1.0, radius);
        let origin = self.centre + Vec2::splat(0.5);
        let stride = (self.face.size as usize).div_ceil(TILE);
        let last = self.face.size as usize - 1;
        let tile = (origin.y as usize).min(last) / TILE * stride + (origin.x as usize).min(last) / TILE;
        let area = self.face.footprints.get(tile);
        if let Some(area) = area {
            self.partial = area.partial;
            // Bound the plane correction over the full footprint before
            // skipping comparisons. A steep receiver may cross the light plane.
            let slope = radius * (self.gradient.x.abs() + self.gradient.y.abs());
            if slope < 1.0 {
                if area.nearest * (1.0 - slope) >= self.reference {
                    return 1.0;
                }
                if area.opaque_max * (1.0 + slope) < self.reference {
                    return 0.0;
                }
            }
        }
        // Crossfade over one grid cell so a receding receiver does not
        // jump between the fixed grid and the small moving pattern.
        let wide = if self.axes.is_some() && radius > TILE as f32 { (3.0 * search / radius - 1.0).clamp(0., 1.) } else { 0. };
        if wide > 0. {
            // Keep the coarse probes fixed in light space. A moving search
            // pattern can switch abruptly between two occluder depths.
            // The tent weights go to zero before a probe leaves the window.
            let step = radius / 3.0;
            let grid = self.centre / step;
            let base = grid.floor();
            for y in -2..=3 {
                for x in -2..=3 {
                    let node = base + Vec2::new(x as f32, y as f32);
                    let p = (node * step).round();
                    let (coverage, z) = self.blocker(p.x as i32, p.y as i32);
                    if coverage <= 0. {
                        continue;
                    }
                    // A near-contact blocker influences a smaller region.
                    // Spread each coarse sample over at least one grid cell.
                    let width = (extent * (self.depth - z) / z.max(1e-6) + step).clamp(step, search.max(step));
                    let axis = (Vec2::ONE - (node - grid).abs() * (step / width)).max(Vec2::ZERO);
                    let w = wide * coverage * axis.x * axis.y * (radius / width);
                    sum += w * z;
                    weight += w;
                }
            }
        }
        if wide < 1. {
            for offset in std::iter::once(Vec2::ZERO).chain(OUTER) {
                let p = (origin + self.project(offset) * search).floor();
                let (coverage, z) = self.blocker(p.x as i32, p.y as i32);
                sum += (1. - wide) * coverage * z;
                weight += (1. - wide) * coverage;
            }
        }
        let blocker = if weight > 0.0 {
            sum / weight
        } else {
            // A thin caster can fit between the search points. Recover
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
        let limit = if self.axes.is_some() { radius - 1.0 } else { radius };
        let spread = (extent * (self.depth - blocker) / blocker.max(1e-6)).clamp(0.0, limit);
        if spread <= 0.5 {
            return 1.0 - self.filtered(self.centre);
        }
        let mean = if self.axes.is_some() {
            // A broad search can include several heights. Check each tap's
            // own reach before interpolating, with a one-texel transition
            // at the edge of the light cone. A nearby low ledge must not
            // inherit the width of an overhead blocker.
            self.integrate(phase, |offset| {
                let delta = offset * spread;
                let position = self.centre + delta;
                let corner = position.floor();
                let distance = delta.abs().max_element();
                Self::bilinear(corner.x as i32, corner.y as i32, position - corner, |x, y| {
                    let (coverage, z) = self.blocker(x, y);
                    let reach = extent * (self.depth - z) / z.max(1e-6);
                    coverage * (reach + 1.5 - distance).clamp(0., 1.)
                })
            })
        } else if weight > 0.0 {
            self.mean(spread, phase)
        } else {
            // The nearest layer in the tile may be beside the filter. A
            // different surface near contact must not inherit its width.
            // Invert the spread equation at each tap, allowing one texel
            // for interpolation towards the centre.
            self.integrate(phase, |offset| {
                let delta = offset * spread;
                let distance = (delta.abs().max_element() - 1.0).max(0.0);
                let limit = self.depth * extent / (extent + distance).max(1e-6);
                let tap = Self { reference: self.reference.min(limit), ..self };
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

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    #[test]
    fn narrow_strip_bounds_match_a_full_scan_including_partial_tiles() {
        let size = TILE * 8 + 3;
        let stride = size.div_ceil(TILE);
        for blended in [false, true] {
            let mut face = Face::new(Mat4::IDENTITY, Mat4::IDENTITY, size as u32, false, 1.0);
            face.depth = vec![f32::INFINITY; size * size];
            face.begin_footprints();
            let corner = |x, y, z| (Vec3::new(x, y, z), 1.0);
            let a = corner(16.0, 16.0, 4.0);
            let b = corner(80.0, 80.0, 4.0);
            face.raster([a, corner(80.0, 16.0, 4.0), b], None, &|_| 1.0);
            face.raster([a, b, corner(16.0, 80.0, 4.0)], None, &|_| 1.0);
            if blended {
                face.near = vec![f32::INFINITY; size * size];
                face.pass = vec![1.0; size * size];
            }
            for offset in [32.0, 128.0] {
                let strip = [corner(offset, offset, 2.0), corner(offset + 3.0, offset, 2.0), corner(offset, offset + 24.0, 2.0)];
                face.raster(strip, blended.then_some((None, true)), &|_| 0.5);
            }
            face.prepare_footprints();
            assert_eq!(face.footprints.len(), stride * stride);
            assert_eq!(face.footprints[2 * stride + 2].opaque_max, 4.0);
            assert_eq!(face.footprints.last().unwrap().nearest, 2.0);
            for (index, tile) in face.footprints.iter().enumerate() {
                let (x, y) = (index % stride, index / stride);
                let mut expected = Footprint::EMPTY;
                for row in y.saturating_sub(1)..=y + 1 {
                    for col in x.saturating_sub(1)..=x + 1 {
                        for v in row * TILE..((row + 1) * TILE).min(size) {
                            for u in col * TILE..((col + 1) * TILE).min(size) {
                                let i = v * size + u;
                                let opaque = face.depth[i];
                                let depth = face.near.get(i).map_or(opaque, |z| z.min(opaque));
                                expected.include(depth, Vec2::new(u as f32, v as f32), opaque);
                            }
                        }
                    }
                }
                if x == 0 || y == 0 || (x + 2) * TILE > size || (y + 2) * TILE > size {
                    expected.opaque_max = f32::INFINITY;
                }
                assert_eq!((tile.nearest, tile.position, tile.opaque_max), (expected.nearest, expected.position, expected.opaque_max));
            }
        }
    }
}
