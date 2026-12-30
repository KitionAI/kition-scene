//! Partial coverage for wire-sized casters. Clip a projected triangle to
//! each touched texel and integrate its area. Only occupied tiles need
//! storage, and the regular depth map remains available behind the wire.

use glam::{DVec2, Vec2, Vec4};

use super::{Skin, penumbra::TILE};

#[derive(Clone, Debug, Default)]
pub(super) struct Coverage {
    stride: usize,
    tiles: Vec<Option<Box<Tile>>>,
    layers: Vec<Layer>,
    samples: Vec<Sample>,
}

/// The same as plain lists.
#[derive(Clone, Debug, Default)]
pub struct Partial {
    /// For each square of a picture the number of its texels' lists among [`Partial::cells`], or
    /// `u32::MAX` when none has any. Empty when that is so everywhere.
    pub tiles: Vec<u32>,
    /// The first sample of each texel of a square, and how many it has.
    pub cells: Vec<[u32; 2]>,
    /// The part of the light that each stops, its depth, and where in the texel it is, from the middle.
    pub samples: Vec<[f32; 4]>,
}

#[derive(Clone, Debug)]
struct Tile {
    cells: [Cell; TILE * TILE],
    nearest: f32,
    position: Vec2,
}

// A part is drawn in one pass. Its first layer separates it from every
// earlier part, so the per-texel layers need no object or part identifier.
#[derive(Clone, Copy)]
pub(super) struct Footprint {
    size: usize,
    first: usize,
    side: f64,
}

// One entry per part and texel. Two triangles sharing a diagonal
// contribute disjoint areas. Separate parts keep separate depth tests.
#[derive(Clone, Debug)]
struct Layer {
    previous: u32,
    sample: Sample,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    // One-based linked head during drawing, zero-based offset once packed.
    first: u32,
    count: u32,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    opacity: f32,
    depth: f32,
    offset: Vec2,
}

impl Coverage {
    /// Measure one connected part. A broad surface cannot make one of
    /// its own edges a wire just by subdividing it into thin triangles.
    pub(super) fn footprint<'a>(&self, clips: impl Iterator<Item = &'a Vec4> + Clone, size: usize) -> Option<Footprint> {
        // Finish a whole part before falling back to ordinary depth samples.
        if self.layers.len() >= (size * size).min(1_048_576) {
            return None;
        }
        let project = |p: &Vec4| DVec2::new(f64::from(p.x), f64::from(p.y)) / f64::from(p.w);
        let mut centre = DVec2::ZERO;
        let mut second = DVec2::ZERO;
        let mut xy = 0.0;
        let mut count = 0;
        for p in clips.clone() {
            // A mesh spanning the light plane needs the near-plane clipper.
            if p.z < 0.0 || p.w <= 0.0 || !p.is_finite() {
                return None;
            }
            let q = project(p);
            count += 1;
            centre += q;
            second += q * q;
            xy += q.x * q.y;
        }
        // The principal direction follows the long axis at any rotation.
        if count == 0 {
            return None;
        }
        centre /= f64::from(count);
        let variance = second / f64::from(count) - centre * centre;
        let covariance = xy / f64::from(count) - centre.x * centre.y;
        let axis = 0.5 * (2.0 * covariance).atan2(variance.x - variance.y);
        let normal = DVec2::from_angle(axis).perp();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in clips {
            let distance = project(p).dot(normal);
            low = low.min(distance);
            high = high.max(distance);
        }
        // Keep full area through 2½ texels. Over the next half texel,
        // smoothly contract the integration square towards the centre.
        // Below 1/64 of a texel use the ordinary depth sample directly.
        let width = (high - low) * size as f64 * 0.5;
        let t = ((width - 2.5) * 2.0).clamp(0.0, 1.0);
        let side = 1.0 - t * t * (3.0 - 2.0 * t);
        (side >= 1.0 / 64.0).then_some(Footprint { size, first: self.layers.len(), side })
    }

    pub(super) fn draw(&mut self, footprint: Footprint, clips: [Vec4; 3], uvs: Option<[Vec2; 3]>, skin: Option<&Skin>, through_shell: bool) {
        let Footprint { size, side, .. } = footprint;
        let inset = 0.5 * (1.0 - side);
        let weight = (side * side).recip() as f32;
        let [a, b, c] = clips.map(|p| {
            let xy = DVec2::new(f64::from(p.x), -f64::from(p.y));
            let cell = (xy / f64::from(p.w) + DVec2::ONE) * (size as f64 * 0.5);
            DVec2::new(texel_edge(cell.x), texel_edge(cell.y))
        });
        let area = (b - a).perp_dot(c - a);
        if !area.is_finite() || area.abs() < 1e-12 {
            return;
        }
        let [wa, wb, wc] = clips.map(|p| f64::from(p.w).recip());
        let triangle = [a, b, c];
        // Clip to a row first. A diagonal wire then visits a few cells per
        // row instead of traversing a square covering its entire length.
        let mut row = Vec::with_capacity(5);
        let mut cell = Vec::with_capacity(7);
        let mut scratch = Vec::with_capacity(6);
        for y in span(&triangle, DVec2::Y, size) {
            slice(&triangle, DVec2::Y, y, inset, &mut row, &mut scratch);
            for x in span(&row, DVec2::X, size) {
                slice(&row, DVec2::X, x, inset, &mut cell, &mut scratch);
                let Some((fraction, point)) = centroid(&cell) else { continue };
                let u = (b - point).perp_dot(c - point) / area * wa;
                let v = (c - point).perp_dot(a - point) / area * wb;
                let w = (a - point).perp_dot(b - point) / area * wc;
                // Perspective projection has clip w equal to eye depth.
                let depth = (u + v + w).recip() as f32;
                if !depth.is_finite() || depth <= 0.0 {
                    continue;
                }
                let opacity = skin.map_or(1.0, |skin| {
                    let uv = uvs.map(|[ta, tb, tc]| (ta * u as f32 + tb * v as f32 + tc * w as f32) * depth);
                    let a = skin.at(uv);
                    if through_shell { a * (2.0 - a) } else { a }
                });
                if opacity > 0.0 {
                    let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    self.add(footprint, x, y, fraction * weight * opacity, depth, point.as_vec2() - centre);
                }
            }
        }
    }

    // A full-texel crossing is a distinct layer even for the back of
    // the same mesh. At the storage bound fall back to aggregate opacity.
    pub(super) fn crossing(&mut self, size: usize, x: usize, y: usize, depth: f32, opacity: f32) -> bool {
        if self.layers.len() >= 1_048_576 {
            return false;
        }
        let footprint = Footprint { size, first: self.layers.len(), side: 0. };
        self.add(footprint, x, y, opacity, depth, Vec2::ZERO);
        true
    }

    pub(super) fn partial(&self) -> Partial {
        let mut partial = Partial::default();
        if !self.has_layers() {
            return partial;
        }
        for tile in &self.tiles {
            partial.tiles.push(tile.as_ref().map_or(u32::MAX, |_| partial.cells.len() as u32));
            partial.cells.extend(tile.iter().flat_map(|tile| &tile.cells).map(|cell| [cell.first, cell.count]));
        }
        partial.samples.extend(self.samples.iter().map(|sample| [sample.opacity, sample.depth, sample.offset.x, sample.offset.y]));
        partial
    }

    pub(super) fn has_layers(&self) -> bool {
        !self.samples.is_empty()
    }

    fn add(&mut self, footprint: Footprint, x: usize, y: usize, opacity: f32, depth: f32, offset: Vec2) {
        if self.tiles.is_empty() {
            self.stride = footprint.size.div_ceil(TILE);
            self.tiles.resize_with(self.stride * self.stride, || None);
        }
        let Some(entry) = self.tiles.get_mut(y / TILE * self.stride + x / TILE) else { return };
        let tile =
            entry.get_or_insert_with(|| Box::new(Tile { cells: [Cell::default(); TILE * TILE], nearest: f32::INFINITY, position: Vec2::ZERO }));
        if depth < tile.nearest {
            tile.nearest = depth;
            tile.position = Vec2::new(x as f32, y as f32) + offset;
        }
        let Some(cell) = tile.cells.get_mut(y % TILE * TILE + x % TILE) else { return };
        if cell.first as usize > footprint.first
            && let Some(entry) = self.layers.get_mut(cell.first as usize - 1)
        {
            let layer = &mut entry.sample;
            // Average depth and its first moment together. This keeps a
            // tilted sheet on its own plane when two pieces share a cell.
            let weight = opacity / (layer.opacity + opacity);
            let z = layer.depth + (depth - layer.depth) * weight;
            layer.offset += (offset - layer.offset) * (weight * depth / z);
            layer.depth = z;
            layer.opacity += opacity;
        } else {
            self.layers.push(Layer { previous: cell.first, sample: Sample { opacity, depth, offset } });
            cell.first = self.layers.len() as u32;
            cell.count += 1;
        }
    }

    // Draw order interleaves thousands of filaments. Gather each texel
    // once in its original traversal order, then discard the linked lists.
    // Adjacent shadow taps can now read contiguous samples.
    pub(super) fn pack(&mut self) {
        if self.layers.is_empty() {
            return;
        }
        let layers = std::mem::take(&mut self.layers);
        self.samples.reserve(layers.len());
        for tile in self.tiles.iter_mut().flatten() {
            for cell in &mut tile.cells {
                let mut next = cell.first;
                cell.first = self.samples.len() as u32;
                while let Some(layer) = layers.get(next.wrapping_sub(1) as usize) {
                    self.samples.push(layer.sample);
                    next = layer.previous;
                }
            }
        }
    }

    pub(super) fn bounds(&self) -> impl Iterator<Item = (usize, f32, Vec2)> + '_ {
        self.tiles.iter().enumerate().filter_map(|(i, entry)| entry.as_ref().map(|tile| (i, tile.nearest, tile.position)))
    }

    pub(super) fn blocker(&self, x: usize, y: usize, factor: f32, gradient: Vec2, reference: f32, base: (f32, f32)) -> (f32, f32) {
        let Some(Some(tile)) = self.tiles.get(y / TILE * self.stride + x / TILE) else { return base };
        let Some(cell) = tile.cells.get(y % TILE * TILE + x % TILE) else { return base };
        let first = cell.first as usize;
        let Some(layers) = self.samples.get(first..first + cell.count as usize) else { return base };
        let (mut blocked, mut nearest) = base;
        for layer in layers {
            let z = layer.depth * (factor + layer.offset.dot(gradient));
            if z > 0.0 && z < reference {
                blocked += (1.0 - blocked) * layer.opacity.min(1.0);
                if nearest == 0.0 || z < nearest {
                    nearest = z;
                }
            }
        }
        (blocked, nearest)
    }
}

// Clip positions arrive in single precision. A grid edge can land just
// inside its cell after division in double precision, leaving a sliver of
// light in a solid contact shadow. Match the raster grid at exact edges
// only, preserving the extra precision of all other clip intersections.
fn texel_edge(position: f64) -> f64 {
    let raster = f64::from(position as f32);
    if raster.fract() == 0.0 { raster } else { position }
}

fn span(points: &[DVec2], axis: DVec2, size: usize) -> std::ops::Range<usize> {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for point in points {
        let coordinate = point.dot(axis);
        low = low.min(coordinate);
        high = high.max(coordinate);
    }
    low.floor() as usize..(high.ceil() as usize).min(size)
}

fn slice(points: &[DVec2], axis: DVec2, index: usize, inset: f64, output: &mut Vec<DVec2>, scratch: &mut Vec<DVec2>) {
    let clip = |input: &[DVec2], normal: DVec2, limit: f64, out: &mut Vec<DVec2>| {
        out.clear();
        if let Some(mut last) = input.last().copied() {
            let mut a = last.dot(normal) - limit;
            for &p in input {
                let b = p.dot(normal) - limit;
                if (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0) {
                    out.push(last.lerp(p, a / (a - b)));
                }
                if b >= 0.0 {
                    out.push(p);
                }
                last = p;
                a = b;
            }
        }
    };
    clip(points, axis, index as f64 + inset, scratch);
    clip(scratch, -axis, inset - (index as f64 + 1.0), output);
}

fn centroid(points: &[DVec2]) -> Option<(f32, DVec2)> {
    let (&origin, rest) = points.split_first()?;
    let mut twice_area = 0.0;
    let mut moment = DVec2::ZERO;
    for edge in rest.windows(2) {
        let &[a, b] = edge else { continue };
        let cross = (a - origin).perp_dot(b - origin).abs();
        twice_area += cross;
        moment += (origin + a + b) * cross;
    }
    (twice_area > 1e-12).then(|| ((twice_area * 0.5) as f32, moment / (3.0 * twice_area)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_layers_keep_depth_and_transmission_after_packing() {
        let mut coverage = Coverage::default();
        let columns = [1, TILE - 1, TILE, TILE + 3];
        let mut reference = Vec::new();
        for i in 0..173 {
            let part = Footprint { size: TILE * 2, first: coverage.layers.len(), side: 1. };
            let z = 1. + ((i * 13) % 19) as f32 * 0.01;
            let offset = Vec2::new(((i * 7) % 11) as f32 * 0.08 - 0.4, 0.25);
            for (k, x) in columns.into_iter().enumerate() {
                let opacity = (k + 1) as f32 * 0.001;
                coverage.add(part, x, 0, opacity, z, offset);
                reference.push((x, z, offset, opacity));
            }
        }
        coverage.pack();
        for gradient in [Vec2::ZERO, Vec2::new(-0.09, 0.03), Vec2::new(0.2, -0.05)] {
            for limit in [0.7, 1., 1.01, 1.11, 1.2, 1.5] {
                for x in columns.into_iter().chain([0, 2, TILE + 1]) {
                    let base = (0.04, 0.0);
                    let mut expected = base;
                    for &(column, z, offset, opacity) in reference.iter().rev() {
                        let depth = z * (1. + offset.dot(gradient));
                        if x == column && depth < limit {
                            expected.0 += (1. - expected.0) * opacity;
                            if expected.1 == 0. || depth < expected.1 {
                                expected.1 = depth;
                            }
                        }
                    }
                    assert_eq!(coverage.blocker(x, 0, 1., gradient, limit, base), expected);
                }
            }
        }
    }
}
