//! Finer sun maps near the camera. One map over a wide scene gives each texel decimetres, so
//! ledges, steps and foliage close to the camera lose their shadows. A camera render adds maps
//! that each cover the picture from the camera to a distance, every one half as far as the one
//! before, and a point reads the finest map it lies in.

use std::sync::Arc;

use glam::{Mat4, Vec3};

use super::{Casters, Face, ShadowMap, Through, local_bounds};
use crate::cache::Fnv;
use crate::view::Projector;
use kition_scene_model::parallel;

/// The most maps added to a sun's own.
const MOST: usize = 8;

/// Texels at a map's border left to the next one, for the filter's reach.
const BORDER: f32 = 16.0;

/// What a camera sees, as far as shadow maps need it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Viewer {
    eye: Vec3,
    forward: Vec3,
    /// Half the picture's diagonal: at one metre, or everywhere when orthographic.
    diagonal: f32,
    /// A pixel's size, likewise.
    pixel: f32,
    perspective: bool,
    /// The depth of the nearest thing in the picture.
    nearest: f32,
}

/// A map's square on the sun's plane: its middle and half its side.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Square {
    x: f32,
    y: f32,
    half: f32,
}

impl Viewer {
    /// The camera of `projector` drawing `height` pixels, with nothing nearer than `nearest`.
    pub(crate) fn new(projector: &Projector, height: u32, nearest: f32) -> Self {
        let (x, y) = (projector.projection.x_axis.x.abs().max(1e-6).recip(), projector.projection.y_axis.y.abs().max(1e-6).recip());
        Self {
            eye: projector.eye(),
            forward: -projector.view.row(2).truncate(),
            diagonal: x.hypot(y),
            pixel: 2.0 * y / height.max(1) as f32,
            perspective: projector.perspective,
            nearest: nearest.max(0.0),
        }
    }

    /// The ball around what the picture shows as far as `reach`: its middle and radius.
    fn ball(&self, reach: f32) -> (Vec3, f32) {
        let (ahead, radius) = if !self.perspective {
            (self.nearest + reach / 2.0, self.diagonal.hypot(reach / 2.0))
        } else if self.diagonal < 1.0 {
            // Through the eye and the four corners at `reach`.
            let radius = reach * (1.0 + self.diagonal * self.diagonal) / 2.0;
            (radius, radius)
        } else {
            (reach, reach * self.diagonal)
        };
        (self.eye + self.forward * ahead, radius)
    }

    /// The squares to add to a sun's map of `whole`, the finest first. Reaches are powers of two
    /// and middles whole texels from the world's origin: a moving camera then moves a map by
    /// whole texels, and the edges of shadows stay still in a film.
    fn squares(&self, whole: &Face) -> Vec<Square> {
        let size = whole.size as f32;
        // Past this distance the sun's own map is as fine as the picture.
        let enough = if self.perspective {
            whole.texel / self.pixel
        } else if whole.texel > self.pixel {
            whole.texel * size
        } else {
            0.0
        };
        let mut squares = Vec::new();
        if !(enough.is_finite() && enough > self.nearest) {
            return squares;
        }
        let origin = whole.view.transform_point3(Vec3::ZERO);
        let mut reach = enough.log2().floor().exp2();
        let mut last = whole.texel * size / 2.0;
        while squares.len() < MOST && reach > if self.perspective { self.nearest } else { self.diagonal / 2.0 } {
            let (middle, radius) = self.ball(reach);
            reach /= 2.0;
            // A lens that zooms changes the radius: keep it to steps.
            let half = ((radius.log2() * 2.0).ceil() / 2.0).exp2();
            if half > last * 0.75 {
                continue;
            }
            last = half;
            let texel = 2.0 * half / size;
            let middle = whole.view.transform_point3(middle);
            let still = |at: f32, origin: f32| ((at - origin) / texel).round() * texel + origin;
            squares.push(Square { x: still(middle.x, origin.x), y: still(middle.y, origin.y), half });
        }
        squares.reverse();
        squares
    }

    /// The maps to add to a sun's map of `whole`, with nothing drawn in them.
    pub(super) fn nearer(&self, whole: &Face) -> Vec<Face> {
        self.squares(whole).into_iter().map(|square| whole.over(square)).collect()
    }
}

impl Face {
    /// An empty map over `square`, with the depths of the sun's own map.
    fn over(&self, square: Square) -> Self {
        let Square { x, y, half } = square;
        let far = self.texel * self.size as f32 * 2.0;
        let projection = Mat4::orthographic_rh(x - half, x + half, y - half, y + half, 0.0, far);
        Self::new(self.view, projection, self.size, true, 2.0 * half / self.size as f32)
    }

    /// How far to trust this map at `point`: 1 inside, falling to 0 where a filter that reaches
    /// `border` texels would go over the border.
    pub(super) fn trust(&self, point: Vec3, border: f32) -> f32 {
        let at = self.view_projection.transform_point3(point).truncate().abs();
        let size = self.size as f32;
        let inside = (1.0 - at.max_element()) * 0.5 * size;
        ((inside - border) / (size / 16.0)).clamp(0.0, 1.0)
    }
}

impl ShadowMap {
    /// This sun's map with finer ones for `viewer` before it. `kept` holds the last picture's
    /// (each with its key, which begins with `key`) and receives this one's.
    pub(crate) fn nearer(&self, viewer: &Viewer, casters: &Casters, through: Through, key: u64, kept: &mut Vec<(u64, Arc<Face>)>) -> Option<Self> {
        let whole = self.faces.last()?;
        let previous = std::mem::take(kept);
        let squares: Vec<_> = viewer
            .squares(whole)
            .into_iter()
            .map(|square| {
                let mut own = Fnv::new();
                own.long(key);
                for value in [square.x, square.y, square.half] {
                    own.word(value.to_bits());
                }
                let own = own.finish();
                (own, square, previous.iter().find(|(stored, _)| *stored == own).map(|(_, face)| Arc::clone(face)))
            })
            .collect();
        let bounds = if squares.iter().any(|(_, _, face)| face.is_none()) { local_bounds(casters) } else { Vec::new() };
        *kept = parallel::map(&squares, 1, |(own, square, face)| {
            let face = face.clone().unwrap_or_else(|| {
                let mut face = whole.over(*square);
                face.draw(casters, through, &bounds);
                face.coverage.pack();
                Arc::new(face)
            });
            (*own, face)
        });
        if kept.is_empty() {
            return None;
        }
        let faces = kept.iter().map(|(_, face)| Arc::clone(face)).chain([Arc::clone(whole)]).collect();
        Some(Self { faces, ..self.clone() })
    }

    /// The light that reaches a point by the finest of a sun's maps, blended into the next one
    /// towards the border.
    pub(super) fn nested(&self, point: Vec3, normal: Vec3, to_light: Vec3, phase: Option<usize>) -> f32 {
        let mut lit = 0.0;
        let mut left = 1.0;
        for (index, face) in self.faces.iter().enumerate() {
            let share = if index + 1 == self.faces.len() { left } else { left * face.trust(point, BORDER) };
            if share > 0.0 {
                lit += share * face.visibility(point, normal, to_light, self, phase).unwrap_or(1.0);
                left -= share;
            }
            if left <= 1e-4 {
                break;
            }
        }
        lit
    }
}

#[cfg(test)]
mod tests {
    use super::super::sun_bounds;
    use super::*;
    use crate::cache::Prepared;
    use kition_scene_model::{LightKind, Primitive};

    const SUN: Vec3 = Vec3::new(0.5, 0.3, -0.8);

    fn projector(eye: Vec3, perspective: bool) -> Projector {
        let projection =
            if perspective { Mat4::perspective_rh(0.6, 16.0 / 9.0, 0.1, 2000.0) } else { Mat4::orthographic_rh(-8.0, 8.0, -4.5, 4.5, 0.1, 2000.0) };
        Projector { view: Mat4::look_at_rh(eye, eye + Vec3::Y, Vec3::Z), projection, width: 960, height: 540, frame: None, perspective }
    }

    /// A tile-roofed kilometre: blocks at its corners and a long bar beside the camera.
    fn casters() -> Vec<(Arc<Prepared>, Mat4)> {
        let cube = Arc::new(Prepared::new(Primitive::Cube { size: 1.0 }.build().unwrap()));
        let block = |x: f32, y: f32, size: Vec3| (cube.clone(), Mat4::from_translation(Vec3::new(x, y, size.z / 2.0)) * Mat4::from_scale(size));
        vec![block(-500.0, -500.0, Vec3::splat(4.0)), block(500.0, 500.0, Vec3::splat(4.0)), block(0.0, 100.0, Vec3::new(1.0, 400.0, 1.0))]
    }

    fn sun(casters: &Casters) -> ShadowMap {
        let direction = SUN.normalize();
        ShadowMap::build(LightKind::Sun, Vec3::ZERO, direction, 1.0, 0.0, sun_bounds(casters, direction), casters, &[], 1024, 4).unwrap()
    }

    fn nearer(map: &ShadowMap, casters: &Casters, viewer: &Viewer, kept: &mut Vec<(u64, Arc<Face>)>) -> ShadowMap {
        map.nearer(viewer, casters, Through::default(), 7, kept).unwrap()
    }

    #[test]
    fn a_moving_camera_moves_a_map_by_whole_texels() {
        let casters = casters();
        let map = sun(&casters);
        let whole = map.faces.last().unwrap();
        for perspective in [true, false] {
            let at = |eye| Viewer::new(&projector(eye, perspective), 540, 1.0).squares(whole);
            let first = at(Vec3::new(1.0, -20.0, 2.0));
            let second = at(Vec3::new(1.37, -19.2, 2.11));
            assert!(!first.is_empty());
            assert_eq!(first.len(), second.len());
            for (a, b) in first.iter().zip(&second) {
                assert_eq!(a.half, b.half);
                let texel = 2.0 * a.half / whole.size as f32;
                for moved in [(a.x - b.x) / texel, (a.y - b.y) / texel] {
                    assert!((moved - moved.round()).abs() < 0.02, "moved by {moved} texels");
                }
            }
        }
    }

    #[test]
    fn shadows_have_no_seam_where_one_map_hands_over_to_the_next() {
        let casters = casters();
        let map = sun(&casters);
        let viewer = Viewer::new(&projector(Vec3::new(2.0, -90.0, 2.0), true), 540, 1.0);
        let map = nearer(&map, &casters, &viewer, &mut Vec::new());
        assert!(map.faces.len() > 3);
        let to_sun = -SUN.normalize();
        // The bar is 1 m high, so its shadow reaches 0.625 m past its side at x = 0.5.
        for step in 0..1500 {
            let y = -88.0 + step as f32 * 0.02;
            let shaded = map.visibility(Vec3::new(0.7, y, 0.0), Vec3::Z, to_sun);
            let open = map.visibility(Vec3::new(1.6, y, 0.0), Vec3::Z, to_sun);
            assert!(shaded < 0.02 && open > 0.98, "at {y}: {shaded} beside the bar, {open} in the open");
        }
    }

    #[test]
    fn maps_are_kept_while_the_camera_stands_and_none_are_added_to_a_fine_one() {
        let casters = casters();
        let map = sun(&casters);
        let viewer = Viewer::new(&projector(Vec3::new(2.0, -90.0, 2.0), true), 540, 1.0);
        let mut kept = Vec::new();
        nearer(&map, &casters, &viewer, &mut kept);
        let first: Vec<_> = kept.iter().map(|(_, face)| Arc::clone(face)).collect();
        nearer(&map, &casters, &viewer, &mut kept);
        assert!(first.iter().zip(&kept).all(|(a, (_, b))| Arc::ptr_eq(a, b)));
        // Seen from ten kilometres a pixel is wider than a texel of the sun's own map.
        let far = Viewer::new(&projector(Vec3::new(0.0, -10_000.0, 2.0), true), 540, 9_000.0);
        assert!(far.squares(map.faces.last().unwrap()).is_empty());
    }
}
