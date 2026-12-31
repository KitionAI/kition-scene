//! Opaque casters in a parallel light. The nearest depth at a texel does not depend on the order
//! the triangles come in or on how the picture is divided, so its rows are drawn side by side.

use std::ops::Range;

use glam::{Mat4, Vec2, Vec3, Vec4};
use kition_scene_shader::Scratch;

use super::{Face, strands, towards};
use crate::cache::Prepared;
use crate::draw::owns_sample;
use crate::meshes::{covered, sort};
use crate::nodes::Gauze;
use kition_scene_model::parallel::{self, GRAIN};

/// Rows of a depth picture `size` texels wide, from row `first`.
pub(super) struct Rows<'a> {
    size: i64,
    first: i64,
    depth: &'a mut [f32],
}

impl Face {
    /// All rows.
    pub(super) fn rows(&mut self) -> Rows<'_> {
        Rows { size: i64::from(self.size), first: 0, depth: &mut self.depth }
    }

    /// Draws triangles of a caster in a parallel light whose nodes say what it stops from point to
    /// point. Each point takes much longer to work out than to keep: they are worked out side by side
    /// and kept in the triangles' order.
    pub(super) fn draw_varying(
        &mut self,
        mesh: &Prepared,
        gauze: &Gauze,
        corner: impl Fn(u32) -> Option<(Vec4, f32)> + Sync + Send,
        light: Vec4,
        blended: bool,
        numbers: &[usize],
    ) {
        /// Triangles worked on before what they stop is kept, and by one thread at a time.
        const HELD: usize = 1 << 14;
        const TAKEN: usize = 32;
        let size = i64::from(self.size);
        let found = |_: usize, numbers: &[usize]| {
            let mut scratch = Scratch::default();
            let mut found: Vec<(u32, f32, f32)> = Vec::new();
            for &number in numbers {
                let Some(&([i, j, k], _)) = mesh.triangles.get(number) else { continue };
                let (Some(a), Some(b), Some(c), Some(patch)) = (corner(i), corner(j), corner(k), gauze.patch(number)) else { continue };
                let corners = [a, b, c].map(|(clip, depth)| {
                    let ndc = clip.truncate() / clip.w;
                    (Vec3::new((ndc.x + 1.0) * 0.5 * size as f32, (1.0 - ndc.y) * 0.5 * size as f32, depth), 1.0 / clip.w)
                });
                let [a, b, c] = corners.map(|corner| corner.0);
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                if !area.is_finite() || area.abs() < 1e-12 {
                    continue;
                }
                let columns = (a.x.min(b.x).min(c.x).floor() as i64).max(0)..(a.x.max(b.x).max(c.x).ceil() as i64).min(size);
                let rows = (a.y.min(b.y).min(c.y).floor() as i64).max(0)..(a.y.max(b.y).max(c.y).ceil() as i64).min(size);
                texels(corners, area, columns, rows, |x, y, depth, [_, second, third], inverse| {
                    let shares = Vec2::new(second, third) / inverse;
                    let stops = patch.stops(shares, |position| towards(light, position), &mut scratch);
                    if stops > 0.0 {
                        found.push(((y * size + x) as u32, depth, stops));
                    }
                });
            }
            found
        };
        for numbers in numbers.chunks(HELD) {
            for (slot, depth, stops) in parallel::runs(numbers, TAKEN, found).into_iter().flatten() {
                self.stop(slot as usize, depth, stops, blended);
            }
        }
    }

    /// Draws casters that let no light through.
    pub(super) fn draw_solid(&mut self, casters: &[Solid]) {
        /// Vertices worked on at once: a large scene is drawn a part at a time.
        const HELD: usize = 1 << 20;
        let strips = if parallel::threads() > 1 { parallel::threads() as u32 * 4 } else { 1 };
        let rows = self.size.div_ceil(strips).max(1);
        let (size, strips) = (self.size, self.size.div_ceil(rows) as usize);
        let mut casters = casters;
        while !casters.is_empty() {
            let mut room = HELD;
            let fits = |caster: &&Solid| {
                let whole = room > 0;
                room = room.saturating_sub(caster.mesh.mesh.positions.len());
                whole
            };
            let (held, rest) = casters.split_at(casters.iter().take_while(fits).count());
            casters = rest;
            let held = parallel::map(held, 1, |caster| Standing::new(caster, size));
            let counts = held.iter().map(|caster| caster.mesh.triangles.len());
            let sorted = sort(counts, rows, strips, |caster, number| held.get(caster)?.rows(number, size));
            let width = i64::from(size);
            let picture = self.depth.chunks_mut((size as usize).saturating_mul(rows as usize).max(1));
            let mut parts: Vec<_> = (0i64..).zip(picture).map(|(part, depth)| Rows { size: width, first: part * i64::from(rows), depth }).collect();
            parallel::each(&mut parts, |index, part| {
                for &(caster, number) in sorted.iter().filter_map(|run| run.get(index)).flatten() {
                    if let Some(corners) = held.get(caster as usize).and_then(|caster| caster.corners(number as usize)) {
                        part.solid(corners);
                    }
                }
            });
        }
    }
}

/// A caster that lets no light through.
pub(super) struct Solid<'a> {
    pub(super) mesh: &'a Prepared,
    /// Its own space to the light's picture, and to the space in front of the light.
    pub(super) matrix: Mat4,
    pub(super) eye: Mat4,
    pub(super) mirrored: bool,
}

/// Such a caster in the light's picture.
struct Standing<'a> {
    mesh: &'a Prepared,
    eye: Mat4,
    mirrored: bool,
    /// Hair turned towards the light.
    turned: Option<Vec<Vec3>>,
    corners: Vec<(Vec3, f32)>,
}

impl<'a> Standing<'a> {
    fn new(&Solid { mesh, matrix, eye, mirrored }: &Solid<'a>, size: u32) -> Self {
        let size = size as f32;
        let turned = strands::facing(&mesh.mesh, eye, true);
        let corners = parallel::map(turned.as_deref().unwrap_or(&mesh.mesh.positions), GRAIN, |point| {
            let clip = matrix * point.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            let depth = -eye.transform_point3(*point).z;
            (Vec3::new((ndc.x + 1.0) * 0.5 * size, (1.0 - ndc.y) * 0.5 * size, depth), 1.0 / clip.w)
        });
        Self { mesh, eye, mirrored, turned, corners }
    }

    fn corners(&self, triangle: usize) -> Option<[(Vec3, f32); 3]> {
        let ([i, j, k], _) = self.mesh.triangles.get(triangle)?;
        Some([*self.corners.get(*i as usize)?, *self.corners.get(*j as usize)?, *self.corners.get(*k as usize)?])
    }

    /// The rows a triangle may cover. A closed mesh draws only its faces turned away from the light.
    fn rows(&self, triangle: usize, size: u32) -> Option<(u32, u32)> {
        let reached = covered(self.corners(triangle)?.map(|corner| corner.0), size, size)?;
        (!self.mesh.closed || self.away(triangle)).then_some(reached)
    }

    fn away(&self, triangle: usize) -> bool {
        let positions = self.turned.as_deref().unwrap_or(&self.mesh.mesh.positions);
        let Some((vertices, _)) = self.mesh.triangles.get(triangle) else { return false };
        let [Some(a), Some(b), Some(c)] = vertices.map(|vertex| positions.get(vertex as usize).map(|point| self.eye.transform_point3(*point))) else {
            return false;
        };
        let normal = (b - a).cross(c - a);
        if self.mirrored { -normal.z <= 0.0 } else { normal.z <= 0.0 }
    }
}

impl Rows<'_> {
    /// Draws an opaque triangle in a parallel light.
    fn solid(&mut self, corners: [(Vec3, f32); 3]) {
        let [(a, _), (b, _), (c, _)] = corners;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if !area.is_finite() || area.abs() < 1e-12 {
            return;
        }
        let size = self.size;
        let columns = (a.x.min(b.x).min(c.x).floor() as i64).max(0)..(a.x.max(b.x).max(c.x).ceil() as i64).min(size);
        let rows = (a.y.min(b.y).min(c.y).floor() as i64).max(0)..(a.y.max(b.y).max(c.y).ceil() as i64).min(size);
        if !columns.is_empty() && !rows.is_empty() {
            self.triangle(corners, area, columns, rows, true);
        }
    }

    /// Draws the part of an opaque triangle that lies in these rows. `columns` and `rows` are the
    /// texels of the picture it may cover.
    pub(super) fn triangle(&mut self, corners: [(Vec3, f32); 3], area: f32, columns: Range<i64>, rows: Range<i64>, orthographic: bool) {
        let end = self.first + self.depth.len() as i64 / self.size.max(1);
        let rows = rows.start.max(self.first)..rows.end.min(end);
        // A few texels are quicker one by one.
        if orthographic && columns.end - columns.start > 6 {
            return self.fill(corners.map(|corner| corner.0), area, columns, rows);
        }
        let (size, first) = (self.size, self.first);
        texels(corners, area, columns, rows, |x, y, depth, _, _| {
            if let Some(stored) = self.depth.get_mut(((y - first) * size + x) as usize)
                && depth < *stored
            {
                *stored = depth;
            }
        });
    }

    /// An opaque triangle in a parallel light. Its depth is a plane, so each row is one run of texels
    /// between two edges: only the texels at its ends need the edge rule.
    fn fill(&mut self, [a, b, c]: [Vec3; 3], area: f32, columns: Range<i64>, rows: Range<i64>) {
        let inverse_area = 1.0 / area;
        let steps = [(b.y - c.y) * inverse_area, (c.y - a.y) * inverse_area, (a.y - b.y) * inverse_area];
        let (rise_b, rise_c) = (b.z - a.z, c.z - a.z);
        let slope = steps[1] * rise_b + steps[2] * rise_c;
        let px = columns.start as f32 + 0.5;
        let width = (columns.end - columns.start) as f32;
        for y in rows {
            let py = y as f32 + 0.5;
            let starts = [
                ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inverse_area,
                ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inverse_area,
                ((a.x - px) * (b.y - py) - (a.y - py) * (b.x - px)) * inverse_area,
            ];
            // Where the three weights are all above `limit`.
            let run = |limit: f32| {
                starts.iter().zip(&steps).fold((0.0f32, width), |(low, high), (&start, &step)| {
                    let at = (limit - start) / step;
                    match step.partial_cmp(&0.0) {
                        Some(std::cmp::Ordering::Greater) => (low.max(at), high),
                        Some(std::cmp::Ordering::Less) => (low, high.min(at)),
                        _ if start < limit => (width, 0.0),
                        _ => (low, high),
                    }
                })
            };
            let (outer, inner) = (run(-0.002), run(0.002));
            let (first, last) = ((outer.0.floor() - 1.0).max(0.0) as i64, (outer.1.ceil() + 1.0).min(width) as i64);
            let (from, to) = ((inner.0.ceil() + 1.0).min(width) as i64, (inner.1.floor() - 1.0).max(0.0) as i64);
            let (from, to) = if from < to { (from, to) } else { (last, last) };
            let depth_at = |k: i64| a.z + (starts[1] + k as f32 * steps[1]) * rise_b + (starts[2] + k as f32 * steps[2]) * rise_c;
            let row = (y - self.first) * self.size + columns.start;
            let slots = |range: Range<i64>| (row + range.start) as usize..(row + range.end) as usize;
            if from < to
                && let Some(texels) = self.depth.get_mut(slots(from..to))
            {
                let start = depth_at(from);
                for (k, stored) in (0u32..).zip(texels) {
                    *stored = stored.min(start + k as f32 * slope);
                }
            }
            for k in (first..from.min(last)).chain(to..last) {
                let along = k as f32;
                let weights = [starts[0] + along * steps[0], starts[1] + along * steps[1], starts[2] + along * steps[2]];
                if owns_sample([a, b, c], area, Vec2::new(px + k as f32, py), weights)
                    && let Some(stored) = self.depth.get_mut((row + k) as usize)
                {
                    *stored = stored.min(depth_at(k));
                }
            }
        }
    }
}

/// Calls `draw` for each texel of `columns` and `rows` whose sample a triangle owns, with its
/// place, its depth, and the corners' shares over w and their sum.
#[inline]
pub(super) fn texels(
    [(a, wa), (b, wb), (c, wc)]: [(Vec3, f32); 3],
    area: f32,
    columns: Range<i64>,
    rows: Range<i64>,
    mut draw: impl FnMut(i64, i64, f32, [f32; 3], f32),
) {
    let inverse_area = 1.0 / area;
    let (step0, step1) = ((b.y - c.y) * inverse_area, (c.y - a.y) * inverse_area);
    // Depth over w and 1 / w are linear across the picture.
    let (da, db, dc) = (a.z * wa, b.z * wb, c.z * wc);
    for y in rows {
        let py = y as f32 + 0.5;
        let px = columns.start as f32 + 0.5;
        let mut w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inverse_area;
        let mut w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inverse_area;
        for x in columns.clone() {
            let (u0, u1) = (w0, w1);
            w0 += step0;
            w1 += step1;
            let u2 = 1.0 - u0 - u1;
            if !owns_sample([a, b, c], area, Vec2::new(x as f32 + 0.5, py), [u0, u1, u2]) {
                continue;
            }
            let shares = [u0 * wa, u1 * wb, u2 * wc];
            let inverse = shares[0] + shares[1] + shares[2];
            if inverse <= 0.0 {
                continue;
            }
            draw(x, y, (u0 * da + u1 * db + u2 * dc) / inverse, shares, inverse);
        }
    }
}
