//! Light under a surface: it goes in, scatters off what is inside until it meets the surface
//! again, and leaves there. The colour of a material gives what a scattering keeps by the
//! closed form of Kulla and Conty ("Revisiting Physically Based Shading at Imageworks", 2017), so
//! a thick, flat piece has the colour the material states; its radius is how far light goes
//! between two scatterings, per channel.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};

use crate::World;
use crate::bsdf::sample_visible_normal;
use crate::lobes::Beneath;
use crate::sampling::{Frame, Rng};

/// The most times light scatters inside before its way ends.
const MAX_STEPS: u32 = 1024;

/// Where light comes out again.
pub struct Exit {
    pub position: Vec3,
    /// The outward normal there, and the smooth one.
    pub geometric: Vec3,
    pub shading: Vec3,
    /// What it kept on the way.
    pub weight: Vec3,
}

/// The medium under a surface: how much of the light a scattering keeps, and how often it
/// scatters, per channel.
fn medium(beneath: &Beneath) -> (Vec3, Vec3) {
    let radius = beneath.radius;
    let reach = radius.max(Vec3::splat(radius.max_element() * 1e-3)).max(Vec3::splat(1e-6));
    let kept = |a: f32| 1.0 - (4.09712 + 4.20863 * a - (9.59217 + 41.6808 * a + 17.7126 * a * a).sqrt()).powi(2);
    let color = beneath.color.clamp(Vec3::ZERO, Vec3::splat(0.999));
    (Vec3::from_array(color.to_array().map(kept)).clamp(Vec3::ZERO, Vec3::ONE), Vec3::ONE / reach)
}

/// The way light seen along `outgoing` takes under the surface: bent in through its bumps.
fn way_in(beneath: &Beneath, outgoing: Vec3, geometric: Vec3, u: Vec2) -> Vec3 {
    let frame = Frame::new(beneath.normal);
    let eye = frame.to_local(outgoing);
    let alpha = (beneath.roughness * beneath.roughness).clamp(1e-3, 1.0);
    let half = sample_visible_normal(eye.with_z(eye.z.max(1e-3)).normalize_or(Vec3::Z), Vec2::splat(alpha), u);
    let cos = eye.dot(half).max(0.0);
    let bent = (1.0 - (1.0 - cos * cos) / (beneath.ior * beneath.ior)).max(0.0).sqrt();
    let inward = frame.to_world(half * (cos / beneath.ior - bent) - eye / beneath.ior).normalize_or(-geometric);
    if inward.dot(geometric) < 0.0 { inward } else { -geometric }
}

fn attenuation(extinction: Vec3, distance: f32) -> Vec3 {
    let e = -extinction * distance;
    Vec3::new(e.x.exp(), e.y.exp(), e.z.exp())
}

/// Follows light seen along `outgoing` back in at `position` of an object's surface (its outward
/// side `geometric`) until it comes out of the same object. What is absorbed on the way comes out
/// with a weight of zero.
#[allow(clippy::too_many_arguments)]
pub fn walk(world: &World, object: u32, beneath: &Beneath, position: Vec3, geometric: Vec3, outgoing: Vec3, time: f32, rng: &mut Rng) -> Exit {
    let (kept, extinction) = medium(beneath);
    let lost = Exit { position, geometric, shading: beneath.normal, weight: Vec3::ZERO };
    let mut direction = way_in(beneath, outgoing, geometric, rng.next2());
    let mut origin = position;
    let mut weight = Vec3::ONE;
    for step in 0..MAX_STEPS {
        // Distances are drawn for one channel, picked by what each still carries, and weighted
        // by all three, so no colour of the way is rare and bright.
        let carried = weight * kept;
        let total = carried.element_sum();
        if total <= 1e-9 {
            return lost;
        }
        let shares = carried / total;
        let pick = rng.uniform();
        let channel = if pick < shares.x {
            extinction.x
        } else if pick < shares.x + shares.y {
            extinction.y
        } else {
            extinction.z
        };
        let distance = -(-rng.uniform()).ln_1p() / channel;
        if let Some((hit, outward, [n0, n1, n2])) = way_out(world, object, origin, direction, distance, time) {
            let through = attenuation(extinction, hit.distance);
            weight *= through / shares.dot(through).max(1e-20);
            let smooth = (n0 * (1.0 - hit.u - hit.v) + n1 * hit.u + n2 * hit.v).normalize_or(outward);
            let shading = if smooth.dot(outward) > 0.0 { smooth } else { outward };
            return Exit { position: origin + direction * hit.distance, geometric: outward, shading, weight };
        }
        let through = extinction * attenuation(extinction, distance);
        weight *= kept * through / shares.dot(through).max(1e-20);
        origin += direction * distance;
        // A way that has lost light ends by as much, so none goes on with less than all of it, and
        // none with much more.
        let survive = weight.max_element();
        if step >= 8 && survive < 1.0 {
            if rng.uniform() >= survive {
                return lost;
            }
            weight /= survive;
        }
        let u = rng.next2();
        let cos = 1.0 - 2.0 * u.x;
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        direction = Vec3::new(sin * (TAU * u.y).cos(), sin * (TAU * u.y).sin(), cos);
    }
    lost
}

/// Where a way inside an object leaves it within `reach`: past other objects set into it, and past
/// its own surface met from outside, which is where the way began (that point lies on the surface
/// only as nearly as numbers allow, and the next scattering may be much nearer than that). Gives
/// the hit, the outward normal there, and the smooth normals.
fn way_out(world: &World, object: u32, mut origin: Vec3, direction: Vec3, reach: f32, time: f32) -> Option<(crate::bvh::Hit, Vec3, [Vec3; 3])> {
    let mut gone = 0.0;
    for _ in 0..8 {
        let mut hit = world.intersect(origin, direction, reach - gone, false, time)?;
        let data = world.shading.get(hit.triangle as usize)?;
        let (outward, smooth) = world.normals_at(hit.triangle, data, time);
        if data.object == object && outward.dot(direction) > 0.0 {
            hit.distance += gone;
            return Some((hit, outward, smooth));
        }
        let step = hit.distance + 1e-6 * origin.abs().max_element().max(1.0);
        gone += step;
        origin += direction * step;
        if gone >= reach {
            return None;
        }
    }
    None
}
