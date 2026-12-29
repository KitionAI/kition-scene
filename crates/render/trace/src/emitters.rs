//! Surfaces that give light, sampled as the lights are: lamps, screens, and lava light a room
//! without waiting for a path to meet them by chance. Of a few points drawn by how much light
//! each triangle gives, one is kept by how much of it reaches the place that is lit (Talbot, Cline
//! and Egbert, "Importance Resampling for Global Illumination", 2005).

use glam::Vec3;

use crate::bsdf::luminance;
use crate::bvh::Triangle;
use crate::sampling::Rng;
use crate::{MaterialData, World, coverage_at, program_closure, uv_at};

/// How many points are drawn for the one that is kept.
const CANDIDATES: usize = 8;

/// A triangle that gives light.
#[derive(Debug, Clone, Copy)]
struct Emitter {
    index: u32,
    triangle: Triangle,
    /// How much light it gives per area, as a brightness.
    light: f32,
    /// The share of the picks up to and with it.
    upto: f32,
}

/// The triangles that give light, by how much.
#[derive(Debug, Default)]
pub struct Emitters {
    list: Vec<Emitter>,
    /// How densely points of each still triangle of the world are drawn, per square metre; empty
    /// when nothing gives light.
    density: Vec<f32>,
}

/// A point that gives light, seen from the place it lights.
pub struct EmitterSample {
    pub direction: Vec3,
    pub distance: f32,
    /// The light arriving, already divided by how likely the point was.
    pub contribution: Vec3,
    /// The solid-angle density points towards it are drawn with, to share the work with bounces.
    pub pdf: f32,
}

/// The light a triangle's surface gives at a point of it, towards the side `direction` comes from
/// (times how much of the surface is there).
fn emission_at(world: &World, triangle: u32, u: f32, v: f32, position: Vec3, direction: Vec3) -> Vec3 {
    let Some(data) = world.shading.get(triangle as usize) else { return Vec3::ZERO };
    let Some(material) = world.materials.get(data.material as usize) else { return Vec3::ZERO };
    if let Some(program) = &material.program {
        let facing = if data.geometric.dot(direction) < 0.0 { data.geometric } else { -data.geometric };
        let [n0, n1, n2] = data.normals;
        let smooth = (n0 * (1.0 - u - v) + n1 * u + n2 * v).normalize_or(facing);
        let seen = if smooth.dot(facing) < 0.0 { -smooth } else { smooth };
        return program_closure(world, program, data, position, seen, facing, direction, u, v, 0.0).emission;
    }
    let mut emission = material.emission;
    if let (Some(texture), Some(uv)) = (&material.emission_texture, uv_at(data, u, v)) {
        emission *= texture.sample(uv, 0.0).truncate();
    }
    emission * coverage_at(world, triangle, u, v, position, direction, 0.0)
}

/// Whether a material's surface may give light.
pub fn gives_light(material: &MaterialData) -> bool {
    material.surface
        && match &material.program {
            Some(program) => program.emits(),
            None => material.emission.max_element() > 0.0,
        }
}

impl Emitters {
    /// The emitters among `candidates`: still triangles of the world, by their number, whose
    /// material may give light.
    pub fn of(world: &World, candidates: &[(u32, Triangle)]) -> Self {
        let mut total = 0.0f64;
        let mut found = Vec::new();
        for (index, triangle) in candidates {
            let Some(data) = world.shading.get(*index as usize) else { continue };
            let area = 0.5 * triangle.edge1.cross(triangle.edge2).length();
            let centre = triangle.a + (triangle.edge1 + triangle.edge2) / 3.0;
            let light = luminance(emission_at(world, *index, 1.0 / 3.0, 1.0 / 3.0, centre, -data.geometric));
            if area > 0.0 && light > 0.0 && light.is_finite() {
                total += f64::from(area * light);
                found.push((*index, *triangle, light, total));
            }
        }
        if found.is_empty() || total <= 0.0 {
            return Self::default();
        }
        let mut density = vec![0.0; world.still as usize];
        for (index, _, light, _) in &found {
            if let Some(slot) = density.get_mut(*index as usize) {
                *slot = (f64::from(*light) / total) as f32;
            }
        }
        let list = found.into_iter().map(|(index, triangle, light, upto)| Emitter { index, triangle, light, upto: (upto / total) as f32 }).collect();
        Self { list, density }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The density [`Emitters::sample`] draws a point of `triangle` with, as solid angle from
    /// `distance` away along `direction`; zero for a triangle it never draws.
    pub fn pdf(&self, world: &World, triangle: u32, direction: Vec3, distance: f32) -> f32 {
        let density = self.density.get(triangle as usize).copied().unwrap_or(0.0);
        if density <= 0.0 {
            return 0.0;
        }
        let cos = world.shading.get(triangle as usize).map_or(0.0, |data| data.geometric.dot(direction).abs());
        density * distance * distance / cos.max(1e-6)
    }

    /// Light reaching `point` from one point of the emitting surfaces; `normal` is the side the
    /// place is lit from, unless light goes `through` it.
    pub fn sample(&self, world: &World, point: Vec3, normal: Vec3, through: bool, rng: &mut Rng) -> Option<EmitterSample> {
        let mut drawn = [(0u32, Vec3::ZERO, 0.0f32, 0.0f32, 0.0f32); CANDIDATES];
        let mut upto = [0.0f32; CANDIDATES];
        let mut sum = 0.0;
        for (number, (slot, end)) in drawn.iter_mut().zip(&mut upto).enumerate() {
            // One pick from each eighth of the light, so the picks spread over the emitters.
            let pick = (number as f32 + rng.uniform()) / CANDIDATES as f32;
            let at = self.list.partition_point(|emitter| emitter.upto <= pick).min(self.list.len() - 1);
            let u = rng.next2();
            *end = sum;
            let Some(Emitter { index, triangle, light, .. }) = self.list.get(at) else { continue };
            let root = u.x.sqrt();
            let (a, b) = (root * (1.0 - u.y), root * u.y);
            let place = triangle.a + triangle.edge1 * a + triangle.edge2 * b;
            let offset = place - point;
            let distance2 = offset.length_squared();
            let direction = offset / distance2.sqrt().max(1e-9);
            let lit = normal.dot(direction);
            if distance2 <= 1e-10 || (lit <= 0.0 && !through) {
                continue;
            }
            let Some(data) = world.shading.get(*index as usize) else { continue };
            let facing = data.geometric.dot(direction).abs() / distance2;
            // How much light the pick could bring, before anything in the way or the surface's
            // own gloss is looked at.
            let target = light * facing * lit.abs().max(0.05);
            let density = self.density.get(*index as usize).copied().unwrap_or(0.0);
            if density > 0.0 && target > 0.0 {
                sum += target / density;
                *end = sum;
                *slot = (*index, place, a, b, target);
            }
        }
        if sum <= 0.0 || !sum.is_finite() {
            return None;
        }
        let wanted = rng.uniform() * sum;
        let kept = upto.iter().position(|end| *end > wanted)?;
        let (index, place, u, v, target) = *drawn.get(kept)?;
        let offset = place - point;
        let distance = offset.length();
        let direction = offset / distance;
        let facing = world.shading.get(index as usize)?.geometric.dot(direction).abs() / (distance * distance);
        let emission = emission_at(world, index, u, v, place, direction);
        let contribution = emission * (facing * sum / (CANDIDATES as f32 * target));
        (contribution.max_element() > 0.0).then_some(EmitterSample {
            direction,
            distance,
            contribution,
            pdf: self.pdf(world, index, direction, distance),
        })
    }
}
