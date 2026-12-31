//! Surfaces that give light, sampled as the lights are: lamps, screens, and lava light a room
//! without waiting for a path to meet them by chance. Of a few points drawn by how much light
//! each triangle gives, one is kept by how much of it reaches the place that is lit (Talbot, Cline
//! and Egbert, "Importance Resampling for Global Illumination", 2005).

use glam::Vec3;
use kition_scene_shader::{Ray, RayKind};

use crate::bvh::{Hit, Triangle};
use crate::lights::brightness;
use crate::sampling::Rng;
use crate::{MaterialData, World, coverage_at, own_light, program_closure, uv_at};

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
    /// The triangle it is on.
    pub triangle: u32,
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
    let Some(data) = world.shading_of(triangle) else { return Vec3::ZERO };
    let data = &*data;
    let Some(material) = world.materials.get(data.material as usize) else { return Vec3::ZERO };
    if let Some(program) = &material.program {
        let facing = if data.geometric.dot(direction) < 0.0 { data.geometric } else { -data.geometric };
        let [n0, n1, n2] = data.normals;
        let smooth = (n0 * (1.0 - u - v) + n1 * u + n2 * v).normalize_or(facing);
        let seen = if smooth.dot(facing) < 0.0 { -smooth } else { smooth };
        return program_closure(
            world,
            program,
            triangle,
            data,
            position,
            seen,
            facing,
            direction,
            u,
            v,
            0.0,
            Ray::new(RayKind::Diffuse),
            &mut own_light,
        )
        .emission;
    }
    let mut emission = material.emission;
    if let (Some(texture), Some(uv)) = (&material.emission_texture, uv_at(data, u, v)) {
        emission *= texture.sample(uv, 0.0).truncate();
    }
    emission * coverage_at(world, &Hit { triangle, u, v, distance: 0.0 }, position, direction, Ray::new(RayKind::Diffuse))
}

/// Whether a material's surface may give light of its own. What a Shader to RGB node makes of the
/// light on a surface is not known before it is looked at: only paths that meet it find that.
pub fn gives_light(material: &MaterialData) -> bool {
    material.surface
        && match &material.program {
            Some(program) => program.emits() && !program.follows_light(),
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
            let Some(data) = world.shading_of(*index) else { continue };
            let area = 0.5 * triangle.edge1.cross(triangle.edge2).length();
            let centre = triangle.a + (triangle.edge1 + triangle.edge2) / 3.0;
            let light = brightness(emission_at(world, *index, 1.0 / 3.0, 1.0 / 3.0, centre, -data.geometric));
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
        let cos = world.shading_of(triangle).map_or(0.0, |data| data.geometric.dot(direction).abs());
        density * distance * distance / cos.max(1e-6)
    }

    /// Light reaching `point` from one point of the emitting surfaces; `sides` are the two ways
    /// the place may face and be lit from, unless light goes `through` it; `sends` is what the
    /// surface there sends on of light from a direction, against what a matt white one does.
    pub fn sample(
        &self,
        world: &World,
        point: Vec3,
        sides: [Vec3; 2],
        through: bool,
        sends: impl Fn(Vec3) -> f32,
        rng: &mut Rng,
    ) -> Option<EmitterSample> {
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
            let [flat, round] = sides;
            let lit = if through { flat.dot(direction) } else { flat.dot(direction).max(round.dot(direction)) };
            if distance2 <= 1e-10 || (lit <= 0.0 && !through) {
                continue;
            }
            let Some(data) = world.shading_of(*index) else { continue };
            let facing = data.geometric.dot(direction).abs() / distance2;
            let density = self.density.get(*index as usize).copied().unwrap_or(0.0);
            if density <= 0.0 || facing <= 0.0 {
                continue;
            }
            // How much light the pick could bring, before anything in the way is looked at.
            let target = light * facing * lit.abs().max(0.05) * sends(direction);
            if target > 0.0 {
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
        let facing = world.shading_of(index)?.geometric.dot(direction).abs() / (distance * distance);
        let emission = emission_at(world, index, u, v, place, direction);
        let contribution = emission * (facing * sum / (CANDIDATES as f32 * target));
        (contribution.max_element() > 0.0).then_some(EmitterSample {
            triangle: index,
            direction,
            distance,
            contribution,
            pdf: self.pdf(world, index, direction, distance),
        })
    }
}
