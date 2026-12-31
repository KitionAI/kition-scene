//! Drawing a prepared mesh: its vertices go to the screen once, the triangles that can show are
//! sorted into strips of the picture, and each strip is drawn by one thread. A pixel is in one
//! strip and sees the triangles in the mesh's order, so the picture does not depend on the
//! number of strips.

use std::ops::Range;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::Id;

use crate::draw::{Corner, Fragment};
use crate::layers::{Layers, Veil};
use crate::shadow::outside;
use crate::{Canvas, Prepared, Projector};
use kition_scene_model::parallel::{self, GRAIN};

/// A mesh standing before the camera.
pub(crate) struct Placed<'a> {
    prepared: &'a Prepared,
    id: Id,
    /// One colour for each flat face.
    flat: bool,
    world: Mat4,
    /// Object space to the space in front of the eye.
    before_eye: Mat4,
    normals: Mat3,
    /// Tangents turn with the object. A mirroring transform flips the bitangent's sign.
    turn: Mat3,
    mirror: f32,
    /// Where each vertex is on the screen.
    clips: Vec<Vec4>,
    tangents: &'a [[Vec4; 3]],
    /// Hair whose corners carry their place across the strand.
    strands: bool,
    eye: Vec3,
    /// Which way the camera looks, when it sees along parallel lines.
    along: Option<Vec3>,
}

impl<'a> Placed<'a> {
    /// `prepared` at `world`. With `flat_fill`, a flat face is shaded once. With `tangents`, the
    /// corners have tangents.
    pub(crate) fn new(projector: &Projector, prepared: &'a Prepared, world: Mat4, id: Id, flat_fill: bool, tangents: bool) -> Self {
        let mesh = &prepared.mesh;
        let matrix = projector.view_projection() * world;
        Self {
            prepared,
            id,
            flat: flat_fill && !mesh.smooth,
            world,
            before_eye: projector.view * world,
            normals: Mat3::from_mat4(world).inverse().transpose(),
            turn: Mat3::from_mat4(world),
            mirror: if world.determinant() < 0.0 { -1.0 } else { 1.0 },
            clips: parallel::map(&mesh.positions, GRAIN, |point| matrix * point.extend(1.0)),
            tangents: if tangents { prepared.triangle_tangents() } else { &[] },
            strands: mesh.hair_ribbons && !tangents && !flat_fill,
            eye: projector.eye(),
            along: (!projector.perspective).then(|| Mat3::from_mat4(projector.view.inverse()) * Vec3::NEG_Z),
        }
    }

    fn normal(&self, normal: Vec3) -> Vec3 {
        (self.normals * normal).normalize_or_zero()
    }

    fn face_normal(&self, face: u32) -> Vec3 {
        self.prepared.face_normals.get(face as usize).map_or(Vec3::Z, |normal| self.normal(*normal))
    }

    fn position(&self, vertex: u32) -> Option<Vec3> {
        self.prepared.mesh.positions.get(vertex as usize).map(|point| self.world.transform_point3(*point))
    }

    /// Whether a triangle of a closed mesh is turned away from the eye: the mesh's front hides it.
    fn turned_away(&self, first: u32, face: u32) -> bool {
        self.prepared.closed && self.position(first).is_some_and(|point| self.face_normal(face).dot(self.along.unwrap_or(point - self.eye)) > 0.0)
    }

    /// A triangle's corners and its face.
    fn corners(&self, index: usize) -> Option<([Corner; 3], u32)> {
        let prepared = self.prepared;
        let mesh = &prepared.mesh;
        let &(triangle, face) = prepared.triangles.get(index)?;
        let flat = self.face_normal(face);
        let split = prepared.split_normals.get(index);
        let corner = |vertex: u32| -> Option<Corner> {
            let slot = vertex as usize;
            let point = *mesh.positions.get(slot)?;
            let normal =
                if mesh.smooth && split.is_none() { prepared.vertex_normals.get(slot).map_or(flat, |normal| self.normal(*normal)) } else { flat };
            Some(Corner {
                clip: *self.clips.get(slot)?,
                depth: -self.before_eye.transform_point3(point).z,
                position: self.world.transform_point3(point),
                normal,
                uv: Vec2::ZERO,
                tangent: Vec4::ZERO,
            })
        };
        let mut corners = [corner(triangle[0])?, corner(triangle[1])?, corner(triangle[2])?];
        if let Some(uvs) = prepared.triangle_uvs.get(index) {
            for (corner, uv) in corners.iter_mut().zip(uvs) {
                corner.uv = *uv;
            }
        }
        if let Some(normals) = split {
            for (corner, normal) in corners.iter_mut().zip(normals) {
                corner.normal = self.normal(*normal);
            }
        }
        if let Some(tangents) = self.tangents.get(index) {
            for (corner, tangent) in corners.iter_mut().zip(tangents) {
                corner.tangent = (self.turn * tangent.truncate()).normalize_or_zero().extend(tangent.w * self.mirror);
            }
        }
        if self.strands {
            // Each pair spans a strand at a fixed distance along it. Interpolate
            // both the transverse axis and the signed coordinate across it.
            for (corner, vertex) in corners.iter_mut().zip(triangle) {
                let first = vertex & !1;
                if let (Some(left), Some(right)) = (self.position(first), self.position(first + 1)) {
                    corner.tangent = (right - left).normalize_or_zero().extend(if vertex & 1 == 0 { -1. } else { 1. });
                }
            }
        }
        Some((corners, face))
    }

    /// The picture's rows a triangle may cover; `None` when it cannot show.
    fn rows(&self, projector: &Projector, triangle: usize) -> Option<(u32, u32)> {
        let &([i, j, k], face) = self.prepared.triangles.get(triangle)?;
        let clip = |vertex: u32| self.clips.get(vertex as usize).copied();
        let corners = [clip(i)?, clip(j)?, clip(k)?];
        let behind = corners.iter().filter(|clip| clip.z < 0.0).count();
        if behind == 3 {
            return None;
        }
        // One that crosses the near plane is cut there first: it may reach any row.
        let rows = if behind > 0 {
            (0, projector.height)
        } else {
            covered(corners.map(|clip| projector.to_screen(clip)), projector.width, projector.height)?
        };
        (!self.turned_away(i, face)).then_some(rows)
    }
}

/// The triangles of some meshes in each of `strips` strips of `rows` rows, as (mesh, triangle), in
/// their order: a list of strips for every run of triangles. The meshes have `counts` of them.
/// `reach` gives the rows a triangle of a mesh may cover, as (first, end), or `None` for one that is
/// not drawn. Many small meshes share a run: there may be hundreds of thousands of them.
pub(crate) fn sort(
    counts: impl Iterator<Item = usize>,
    rows: u32,
    strips: usize,
    reach: impl Fn(usize, usize) -> Option<(u32, u32)> + Sync + Send,
) -> Vec<Vec<Vec<(u32, u32)>>> {
    let rows = rows.max(1);
    let mut runs: Vec<Vec<(usize, Range<usize>)>> = Vec::new();
    let mut room = 0;
    for (mesh, count) in counts.enumerate() {
        let mut first = 0;
        while first < count {
            if room == 0 {
                runs.push(Vec::new());
                room = GRAIN;
            }
            let end = count.min(first + room);
            if let Some(run) = runs.last_mut() {
                run.push((mesh, first..end));
            }
            room -= end - first;
            first = end;
        }
    }
    parallel::map(&runs, 1, |run| {
        let mut sorted = Vec::new();
        for (mesh, number) in run.iter().flat_map(|(mesh, numbers)| numbers.clone().map(|number| (*mesh, number))) {
            let Some((top, bottom)) = reach(mesh, number) else { continue };
            if sorted.is_empty() {
                sorted.resize_with(strips, Vec::new);
            }
            let (from, to) = ((top / rows) as usize, (bottom.saturating_sub(1) / rows) as usize);
            for strip in sorted.iter_mut().take(to + 1).skip(from) {
                strip.push((mesh as u32, number as u32));
            }
        }
        sorted
    })
}

/// The rows of a picture a triangle covers samples of, as (first, end). `None` when it covers
/// none: most triangles of a distant mesh lie between the samples.
pub(crate) fn covered([a, b, c]: [Vec3; 3], width: u32, height: u32) -> Option<(u32, u32)> {
    // Room for the edge rule's rounding.
    const SLACK: f32 = 0.01;
    let samples = |low: f32, high: f32, size: u32| {
        let first = (low - 0.5 - SLACK).ceil().max(0.0);
        let end = ((high - 0.5 + SLACK).floor() + 1.0).min(size as f32);
        (first < end).then_some((first as u32, end as u32))
    };
    samples(a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x), width)?;
    samples(a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y), height)
}

/// Draws a mesh over the whole picture.
pub(crate) fn draw_mesh(canvas: &mut Canvas, projector: &Projector, placed: &Placed, shade: &mut dyn FnMut(Fragment, u32) -> [f32; 4]) {
    for (index, (triangle, face)) in placed.prepared.triangles.iter().enumerate() {
        if placed.turned_away(triangle[0], *face) {
            continue;
        }
        let Some((corners, face)) = placed.corners(index) else { continue };
        let triangle = u32::try_from(index).unwrap_or(u32::MAX);
        canvas.triangle(projector, corners, placed.id, face, placed.flat, &mut |fragment| shade(Fragment { triangle, ..fragment }, face));
    }
}

/// A mesh to draw.
pub(crate) struct Turn<'a> {
    pub(crate) prepared: &'a Prepared,
    pub(crate) world: Mat4,
    pub(crate) id: Id,
    /// A flat face is shaded once.
    pub(crate) flat_fill: bool,
    /// The corners have tangents.
    pub(crate) tangents: bool,
    /// Which of the picture's meshes it is.
    pub(crate) index: usize,
    pub(crate) see_through: bool,
}

impl<'a> Turn<'a> {
    /// The mesh before the camera, unless all of it lies beside the picture.
    fn placed(&self, projector: &Projector) -> Option<(Placed<'a>, usize, bool)> {
        if outside(projector.view_projection() * self.world, self.prepared.bounds) {
            return None;
        }
        let placed = Placed::new(projector, self.prepared, self.world, self.id, self.flat_fill, self.tangents);
        Some((placed, self.index, self.see_through))
    }
}

/// How many vertices are placed at once: a large scene is drawn a part at a time.
const PLACED: usize = 1 << 20;

/// What one strip keeps from mesh to mesh.
pub(crate) struct Lane<S> {
    /// What covers its pixels in part.
    pub(crate) layers: Layers,
    pub(crate) state: S,
}

/// The strips a picture is drawn in.
pub(crate) struct Lanes<S> {
    /// Rows in a strip.
    pub(crate) rows: u32,
    pub(crate) lanes: Vec<Lane<S>>,
}

impl<S: Send> Lanes<S> {
    /// Strips for a picture of `width` by `height` whose pixels have `samples` rows of samples
    /// each: several for each thread, as some take longer than others. `state` makes what the
    /// strip that begins at a row and has so many keeps.
    pub(crate) fn new(width: u32, height: u32, samples: u32, whole: bool, state: impl Fn(u32, u32) -> S) -> Self {
        let threads = if whole { 1 } else { parallel::threads() as u32 };
        let count = if threads > 1 { threads.saturating_mul(8) } else { 1 };
        let rows = height.div_ceil(count).next_multiple_of(samples.max(1)).max(1);
        let count = height.div_ceil(rows).max(1);
        let lanes = (0..count)
            .map(|index| {
                let first = index * rows;
                let own = rows.min(height.saturating_sub(first));
                Lane { layers: Layers::new(own as usize * width as usize, count as usize), state: state(first, own) }
            })
            .collect();
        Self { rows, lanes }
    }

    /// Draws meshes one after another, each strip on one thread. A see-through mesh leaves what
    /// covers a pixel in part in the strips' layers. `shade` is told which mesh a fragment is of.
    pub(crate) fn draw<'a>(
        &mut self,
        canvas: &mut Canvas,
        projector: &Projector,
        meshes: impl IntoIterator<Item = Turn<'a>>,
        shade: impl Fn(&mut S, usize, Fragment) -> [f32; 4] + Sync + Send,
    ) {
        let mut meshes = meshes.into_iter().peekable();
        while meshes.peek().is_some() {
            let mut turns = Vec::new();
            let mut room = PLACED;
            for turn in meshes.by_ref() {
                let vertices = turn.prepared.mesh.positions.len();
                turns.push(turn);
                if vertices >= room {
                    break;
                }
                room -= vertices;
            }
            let held: Vec<_> = parallel::map(&turns, 1, |turn| turn.placed(projector)).into_iter().flatten().collect();
            let counts = held.iter().map(|(placed, ..)| placed.prepared.triangles.len());
            let sorted = sort(counts, self.rows, self.lanes.len(), |mesh, number| held.get(mesh)?.0.rows(projector, number));
            let mut strips: Vec<_> = canvas.strips(self.rows).into_iter().zip(&mut self.lanes).collect();
            // The strips go from mesh to mesh on their own: one that has little of one mesh does
            // not wait for another that has much of it.
            parallel::each(&mut strips, |strip_index, (strip, lane)| {
                let Lane { layers, state } = &mut **lane;
                for &(mesh, number) in sorted.iter().filter_map(|run| run.get(strip_index)).flatten() {
                    let Some((placed, index, see_through)) = held.get(mesh as usize) else { continue };
                    let Some((corners, face)) = placed.corners(number as usize) else { continue };
                    let layers = see_through.then_some(&mut *layers);
                    strip.triangle(projector, corners, placed.id, face, placed.flat, layers, &mut |fragment| {
                        shade(state, *index, Fragment { triangle: number, ..fragment })
                    });
                }
            });
        }
    }

    /// Lays each strip's layers over its pixels, in `veil` when the picture keeps them apart, and
    /// gives whether see-through meshes are to be drawn again for samples left.
    pub(crate) fn resolve(
        &mut self,
        canvas: &mut Canvas,
        veil: Option<&mut Canvas>,
        air: &(dyn Fn(usize, f32, u32, [f32; 3]) -> [f32; 3] + Sync),
    ) -> Result<bool, String> {
        let mut apart = veil.map_or_else(Vec::new, |veil| veil.strips(self.rows)).into_iter();
        let mut strips: Vec<_> = canvas
            .strips(self.rows)
            .into_iter()
            .zip(&mut self.lanes)
            .map(|(strip, lane)| (strip, apart.next(), &mut lane.layers, Ok(false)))
            .collect();
        parallel::each(&mut strips, |_, (strip, apart, layers, left)| {
            *left = layers.resolve(strip, apart.as_mut().map(|strip| Veil { strip, air }));
        });
        strips.into_iter().try_fold(false, |any, (.., left)| Ok(left? || any))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_covers_the_rows_whose_samples_it_reaches() {
        let at = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        // Between the samples at 3.5 and 4.5, across and down.
        assert_eq!(covered([at(3.6, 1.0), at(4.4, 1.0), at(4.0, 6.0)], 10, 10), None);
        assert_eq!(covered([at(1.0, 3.6), at(1.0, 4.4), at(6.0, 4.0)], 10, 10), None);
        assert_eq!(covered([at(1.0, 3.6), at(6.0, 4.4), at(3.0, 5.6)], 10, 10), Some((4, 6)));
        // Parts beyond the picture do not count.
        assert_eq!(covered([at(-5.0, -9.0), at(50.0, -9.0), at(3.0, 90.0)], 10, 10), Some((0, 10)));
        assert_eq!(covered([at(-5.0, 1.0), at(-1.0, 1.0), at(-3.0, 9.0)], 10, 10), None);
        assert_eq!(covered([at(f32::NAN, 1.0), at(1.0, f32::NAN), at(3.0, 9.0)], 10, 0), None);
    }
}
