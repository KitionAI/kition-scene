//! Partial coverage for wire-sized casters. Clip a projected triangle to
//! each touched texel and integrate its area. Only occupied tiles need
//! storage, and the regular depth map remains available behind the wire.

use glam::{DVec2, Vec2, Vec4};

use super::{CasterAlpha, penumbra::TILE};

#[derive(Clone, Debug, Default)]
pub(super) struct Coverage {
    stride: usize,
    tiles: Vec<Option<Box<Tile>>>,
    layers: Vec<Layer>,
}

#[derive(Clone, Debug)]
struct Tile {
    heads: [u32; TILE * TILE],
    nearest: f32,
    position: Vec2,
}

// One entry per caster and texel. Two triangles sharing a diagonal
// contribute disjoint areas. Separate casters keep separate depth tests.
#[derive(Clone, Debug)]
struct Layer {
    caster: usize,
    previous: u32,
    opacity: f32,
    depth: f32,
    offset: Vec2,
}

impl Coverage {
    /// Test the whole projected mesh, so changing its triangulation cannot
    /// turn on fractional coverage for individual edges of a broad surface.
    pub(super) fn narrow(&self, clips: &[Vec4], size: usize) -> bool {
        // Bound the extra storage on dense scenes. Finish a whole caster
        // before falling back to ordinary depth samples for subsequent ones.
        if clips.is_empty() || self.layers.len() >= size * size / 8 {
            return false;
        }
        let project = |p: &Vec4| DVec2::new(f64::from(p.x), f64::from(p.y)) / f64::from(p.w);
        let mut centre = DVec2::ZERO;
        let mut second = DVec2::ZERO;
        let mut xy = 0.0;
        for p in clips {
            // A mesh spanning the light plane needs the near-plane clipper.
            if p.z < 0.0 || p.w <= 0.0 || !p.is_finite() {
                return false;
            }
            let q = project(p);
            centre += q;
            second += q * q;
            xy += q.x * q.y;
        }
        // The principal direction follows the long axis at any rotation.
        centre /= clips.len() as f64;
        let variance = second / clips.len() as f64 - centre * centre;
        let covariance = xy / clips.len() as f64 - centre.x * centre.y;
        let axis = 0.5 * (2.0 * covariance).atan2(variance.x - variance.y);
        let normal = DVec2::from_angle(axis).perp();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in clips {
            let distance = project(p).dot(normal);
            low = low.min(distance);
            high = high.max(distance);
        }
        // Around one texel even a tiny displacement can change the sampled
        // width by a factor of two. Include silhouettes up to 1¾ texels.
        (high - low) * size as f64 * 0.5 <= 1.75
    }

    pub(super) fn draw(
        &mut self,
        size: usize,
        caster: usize,
        clips: [Vec4; 3],
        uvs: Option<[Vec2; 3]>,
        alpha: Option<&CasterAlpha>,
        through_shell: bool,
    ) {
        let [a, b, c] = clips.map(|p| {
            let xy = DVec2::new(f64::from(p.x), -f64::from(p.y));
            (xy / f64::from(p.w) + DVec2::ONE) * (size as f64 * 0.5)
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
            slice(&triangle, DVec2::Y, y, &mut row, &mut scratch);
            for x in span(&row, DVec2::X, size) {
                slice(&row, DVec2::X, x, &mut cell, &mut scratch);
                let Some((fraction, point)) = centroid(&cell) else { continue };
                let u = (b - point).perp_dot(c - point) / area * wa;
                let v = (c - point).perp_dot(a - point) / area * wb;
                let w = (a - point).perp_dot(b - point) / area * wc;
                // Perspective projection has clip w equal to eye depth.
                let depth = (u + v + w).recip() as f32;
                if !depth.is_finite() || depth <= 0.0 {
                    continue;
                }
                let opacity = alpha.map_or(1.0, |material| {
                    let uv = uvs.map(|[ta, tb, tc]| (ta * u as f32 + tb * v as f32 + tc * w as f32) * depth);
                    let a = material.at(uv);
                    if through_shell { a * (2.0 - a) } else { a }
                });
                if opacity > 0.0 {
                    let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    self.add(size, caster, x, y, fraction * opacity, depth, point.as_vec2() - centre);
                }
            }
        }
    }

    fn add(&mut self, size: usize, caster: usize, x: usize, y: usize, opacity: f32, depth: f32, offset: Vec2) {
        if self.tiles.is_empty() {
            self.stride = size.div_ceil(TILE);
            self.tiles.resize_with(self.stride * self.stride, || None);
        }
        let Some(entry) = self.tiles.get_mut(y / TILE * self.stride + x / TILE) else { return };
        let tile = entry.get_or_insert_with(|| Box::new(Tile { heads: [0; TILE * TILE], nearest: f32::INFINITY, position: Vec2::ZERO }));
        if depth < tile.nearest {
            tile.nearest = depth;
            tile.position = Vec2::new(x as f32, y as f32) + offset;
        }
        let Some(head) = tile.heads.get_mut(y % TILE * TILE + x % TILE) else { return };
        if let Some(layer) = self.layers.get_mut(head.wrapping_sub(1) as usize)
            && layer.caster == caster
        {
            // Average depth and its first moment together. This keeps a
            // tilted sheet on its own plane when two pieces share a cell.
            let weight = opacity / (layer.opacity + opacity);
            let z = layer.depth + (depth - layer.depth) * weight;
            layer.offset += (offset - layer.offset) * (weight * depth / z);
            layer.depth = z;
            layer.opacity += opacity;
        } else {
            self.layers.push(Layer { caster, previous: *head, opacity, depth, offset });
            *head = self.layers.len() as u32;
        }
    }

    pub(super) fn bounds(&self) -> impl Iterator<Item = (usize, f32, Vec2)> + '_ {
        self.tiles.iter().enumerate().filter_map(|(i, entry)| entry.as_ref().map(|tile| (i, tile.nearest, tile.position)))
    }

    pub(super) fn blocker(&self, x: usize, y: usize, factor: f32, gradient: Vec2, reference: f32, base: (f32, f32)) -> (f32, f32) {
        let Some(Some(tile)) = self.tiles.get(y / TILE * self.stride + x / TILE) else { return base };
        let Some(&head) = tile.heads.get(y % TILE * TILE + x % TILE) else { return base };
        let (mut blocked, mut nearest) = base;
        let mut next = head;
        while let Some(layer) = self.layers.get(next.wrapping_sub(1) as usize) {
            let z = layer.depth * (factor + layer.offset.dot(gradient));
            if z > 0.0 && z < reference {
                blocked += (1.0 - blocked) * layer.opacity.min(1.0);
                if nearest == 0.0 || z < nearest {
                    nearest = z;
                }
            }
            next = layer.previous;
        }
        (blocked, nearest)
    }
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

fn slice(points: &[DVec2], axis: DVec2, index: usize, output: &mut Vec<DVec2>, scratch: &mut Vec<DVec2>) {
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
    clip(points, axis, index as f64, scratch);
    clip(scratch, -axis, -(index as f64 + 1.0), output);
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
