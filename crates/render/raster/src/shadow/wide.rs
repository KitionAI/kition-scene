//! The shadows of a sun that has a width. What stops its light within the cone from a place to the
//! sun's disc makes a soft edge as wide as it is far away: contact stays sharp, a tree's crown
//! blurs. First look how far away what stops the light is, then filter over the edge that makes.

use glam::{Vec2, Vec3, Vec4};

use super::penumbra::{Receiver, disc};
use super::{Casters, Face, ShadowMap, world_bounds};

/// How many texels a look goes to each side at most, where a coarser map can take over, and on the
/// coarsest one.
const REACH: f32 = 24.0;
const MOST: f32 = 64.0;

/// How wide a sun is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wide {
    /// The tangent of half the angle it is seen under.
    pub tangent: f32,
    /// The depth, as its maps have it, of the nearest thing that casts a shadow.
    pub nearest: f32,
}

impl Wide {
    /// A sun seen under `angle` degrees that shines on `casters`; `None` for one that is a point.
    /// `depth_row` gives a place's depth.
    pub(crate) fn of(angle: f32, depth_row: Vec4, casters: &Casters) -> Option<Self> {
        let tangent = (angle.clamp(0.0, 120.0) / 2.0).to_radians().tan();
        if tangent.is_nan() || tangent <= 1e-5 {
            return None;
        }
        let nearest = world_bounds(casters).into_iter().filter(|bounds| !bounds.is_empty()).fold(f32::INFINITY, |nearest, bounds| {
            // The corner of the box that is nearest to the sun.
            let row = depth_row.truncate();
            let corner = Vec3::select(row.cmpge(Vec3::ZERO), bounds.min, bounds.max);
            nearest.min(depth_row.dot(corner.extend(1.0)))
        });
        nearest.is_finite().then_some(Self { tangent, nearest })
    }
}

/// A place as one map has it.
struct Look<'a> {
    face: &'a Face,
    /// In texels, from the middle of the first.
    centre: Vec2,
    /// How deep it is, and how deep what stops its light is at most.
    depth: f32,
    reference: f32,
    /// How much nearer to the sun the cone's side comes over a texel.
    rise: f32,
    /// The filter for sharp edges, in texels.
    least: f32,
}

impl<'a> Look<'a> {
    fn new(face: &'a Face, point: Vec3, normal: Vec3, to_light: Vec3, wide: Wide, least: f32) -> Option<Self> {
        let depth = face.depth_row.dot(point.extend(1.0));
        if face.depth.is_empty() || depth <= 0.0 {
            return None;
        }
        let shift = normal * face.texel * 1.5;
        let at = face.view_projection.transform_point3(point + shift);
        if at.x.abs() > 1.0 || at.y.abs() > 1.0 {
            return None;
        }
        let depth = depth + face.depth_row.truncate().dot(shift);
        let cosine = normal.dot(to_light).clamp(0.05, 1.0);
        let slope = (1.0 - cosine * cosine).sqrt() / cosine;
        Some(Self {
            face,
            centre: Vec2::new(at.x + 1.0, 1.0 - at.y) * 0.5 * face.size as f32 - 0.5,
            depth,
            reference: depth - face.texel * (1.0 + 2.0 * slope.min(8.0)),
            rise: face.texel / wide.tangent,
            least,
        })
    }

    /// What stops light `away` texels to the side is in the cone when it is nearer to the sun than this.
    fn within(&self, away: f32) -> f32 {
        self.reference.min(self.depth - (away - self.least).max(0.0) * self.rise)
    }

    /// How far over the place what stops its light is, on the average of `radius` texels around;
    /// 0 where nothing does.
    fn height(&self, radius: f32, phase: Option<usize>) -> f32 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for offset in std::iter::once(&Vec2::ZERO).chain(disc(phase)) {
            let offset = *offset * radius;
            let texel = (self.centre + 0.5 + offset).floor();
            let (stopped, depth) = Receiver::flat(self.face, self.centre, self.within(offset.length())).blocker(texel.x as i32, texel.y as i32);
            sum += stopped * depth;
            weight += stopped;
        }
        if weight > 0.0 { (self.depth - sum / weight).max(0.0) } else { 0.0 }
    }

    /// How much of the light comes through a filter of `radius` texels.
    fn lit(&self, radius: f32, phase: Option<usize>) -> f32 {
        let taps = disc(phase);
        let stopped = taps.iter().map(|offset| {
            let offset = *offset * radius;
            Receiver::flat(self.face, self.centre, self.within(offset.length())).filtered(self.centre + offset)
        });
        1.0 - stopped.sum::<f32>() / taps.len() as f32
    }
}

impl ShadowMap {
    /// How much of the light of a sun with a width reaches a point.
    pub(super) fn widened(&self, wide: Wide, point: Vec3, normal: Vec3, to_light: Vec3, phase: Option<usize>) -> f32 {
        let Some(whole) = self.faces.last() else { return 1.0 };
        // The widest edge that something above can make here.
        let widest = wide.tangent * (whole.depth_row.dot(point.extend(1.0)) - wide.nearest);
        if widest <= 0.0 {
            return 1.0;
        }
        let least = self.softness.clamp(0.75, 6.0) * self.taps as f32 * 0.5;
        let look = |face| Look::new(face, point, normal, to_light, wide, least);
        let last = self.faces.len() - 1;
        let most = |index: usize| if index == last { MOST } else { REACH };
        let searched = self
            .faces
            .iter()
            .enumerate()
            .find(|(index, face)| *index == last || (widest <= REACH * face.texel && face.trust(point, REACH + 2.0) > 0.0));
        let Some((index, face)) = searched else { return 1.0 };
        let height = look(face).map_or(0.0, |look| look.height((widest / face.texel).clamp(1.0, most(index)), phase));
        let edge = wide.tangent * height;
        let (mut lit, mut left) = (0.0, 1.0);
        for (index, face) in self.faces.iter().enumerate() {
            let radius = edge / face.texel;
            let share = if index == last { left } else { left * face.trust(point, REACH + 2.0) * ((REACH - radius) / (REACH / 4.0)).clamp(0.0, 1.0) };
            if share > 0.0 {
                lit += share * look(face).map_or(1.0, |look| look.lit(radius.clamp(least, most(index)), phase));
                left -= share;
            }
            if left <= 1e-4 {
                break;
            }
        }
        lit
    }
}
