//! Lights in physical units: a point or spot light of P watts has intensity P / 4π
//! (W/sr) in every direction its cone allows, a sun of strength S gives irradiance S, and an
//! area light of P watts and area A is a one-sided Lambertian emitter of radiance P / (πA).
//! Point and spot lights with a radius are spheres; area lights are rectangles facing their -Z.

use std::f32::consts::PI;

use glam::{Mat4, Vec2, Vec3};
use kition_scene_model::{LightKind, ObjectData, Scene};

use crate::Rays;
use crate::sampling::{Frame, Rng, cone_pdf, uniform_cone};

/// A light of the scene.
#[derive(Debug, Clone, Copy)]
pub struct Lamp {
    pub shape: Shape,
    /// The rays that do not meet it.
    pub unseen: Rays,
    /// Whether what is in the way of its light keeps it off.
    pub shadows: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum Shape {
    /// A sphere (radius 0: a point) of the given intensity; with `soft`, a disc as large that
    /// faces every place it lights.
    Sphere { centre: Vec3, radius: f32, intensity: Vec3, spot: Option<Spot>, soft: bool },
    /// A directional light: the direction light travels, the irradiance of what faces it, and the
    /// cosine of half the angle it is seen in (1: a point), over which it is as bright everywhere.
    Sun { direction: Vec3, irradiance: Vec3, cos_half: f32 },
    /// A rectangle, or the ellipse in it: centre, half sides, the direction it emits towards, and
    /// radiance.
    Rect { centre: Vec3, half_u: Vec3, half_v: Vec3, normal: Vec3, radiance: Vec3, round: bool },
}

#[derive(Debug, Clone, Copy)]
pub struct Spot {
    /// The direction the spot points.
    pub axis: Vec3,
    pub cos_half: f32,
    /// The share of the cone the edge softens over.
    pub blend: f32,
}

impl Spot {
    /// The cone's attenuation of light leaving along `direction`.
    pub fn mask(&self, direction: Vec3) -> f32 {
        self.at(direction.dot(self.axis))
    }

    /// The least attenuation of light leaving within the angle whose sine is `sin` of `direction`.
    fn widest(&self, direction: Vec3, sin: f32) -> f32 {
        let (cos, sin) = (direction.dot(self.axis).clamp(-1.0, 1.0), sin.clamp(0.0, 1.0));
        let near = (1.0 - sin * sin).sqrt();
        self.at(if cos >= near { 1.0 } else { cos * near + (1.0 - cos * cos).sqrt() * sin })
    }

    fn at(&self, cos: f32) -> f32 {
        if cos <= self.cos_half {
            return 0.0;
        }
        let spread = ((1.0 - self.cos_half) * self.blend).max(1e-6);
        let t = ((cos - self.cos_half) / spread).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// A sample of light reaching a point.
#[derive(Debug, Clone, Copy)]
pub struct LightSample {
    /// Towards the light.
    pub direction: Vec3,
    pub distance: f32,
    /// Radiance (area and sphere lights) or irradiance-equivalent (delta lights), divided by
    /// `pdf` already.
    pub contribution: Vec3,
    /// Solid-angle density; zero for delta lights (point, sun), which no other strategy can find.
    pub pdf: f32,
}

/// The scene's visible lights.
pub fn collect(scene: &Scene) -> Vec<Lamp> {
    let mut out = Vec::new();
    for object in scene.objects.iter().filter(|object| !object.hidden) {
        let ObjectData::Light(light) = &object.data else { continue };
        let Ok(world) = scene.world_matrix(object.id) else { continue };
        let colour = light.color.max(Vec3::ZERO);
        // One that is off is not looked for.
        if colour.max_element() * light.power <= 0.0 {
            continue;
        }
        let centre = world.transform_point3(Vec3::ZERO);
        let axis = world.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
        let unseen = Rays::without(object.unseen);
        let mut push = |shape| out.push(Lamp { shape, unseen, shadows: object.casts_shadow });
        match light.kind {
            LightKind::Point | LightKind::Spot => {
                let spot = (light.kind == LightKind::Spot).then(|| Spot {
                    axis,
                    cos_half: (light.spot_size.to_radians().clamp(1e-3, PI) / 2.0).cos(),
                    blend: light.spot_blend.clamp(0.0, 1.0),
                });
                let intensity = colour * (light.power / (4.0 * PI));
                push(Shape::Sphere { centre, radius: light.radius.max(0.0), intensity, spot, soft: light.soft_falloff });
            }
            LightKind::Sun => {
                // Seen in half a turn, what lies along its light still gets some of it.
                let half = if light.angle.is_finite() { (light.angle / 2.0).clamp(0.0, 90.0).to_radians() } else { 0.0 };
                push(Shape::Sun { direction: axis, irradiance: colour * light.power, cos_half: if half > 1e-4 { half.cos() } else { 1.0 } });
            }
            LightKind::Area => {
                let side = light.radius.max(1e-4);
                let other = light.height.map_or(side, |height| height.max(1e-4));
                let (half_u, half_v) = (scaled(world, Vec3::X * side / 2.0), scaled(world, Vec3::Y * other / 2.0));
                let area = area(half_u, half_v, light.round);
                if area > 0.0 {
                    push(Shape::Rect { centre, half_u, half_v, normal: axis, radiance: colour * (light.power / (PI * area)), round: light.round });
                }
            }
        }
    }
    out
}

/// How many lights are all looked at from every place.
const FEW: usize = 8;

/// Which of many lights are looked at from a place: each as often as what the surface there would
/// send on of its light, before anything in the way, is a share of all of it, and the more for
/// that when it is. So a street of lamps costs little more than the nearest of them, and a lamp
/// that shines in a car's paint is looked at though others give the paint more light.
#[derive(Debug, Default)]
pub struct Picks {
    /// How often each light is looked at; empty when all of them always are.
    chances: Vec<f32>,
}

/// A place lights are picked for: where it is, the two ways it may face when no light goes
/// through it, and after how many bounces the path got there.
pub struct Place {
    pub from: Vec3,
    pub facing: Option<[Vec3; 2]>,
    pub depth: u32,
}

impl Picks {
    /// Picks for `place`, where `sends` is what the surface sends on of light from a direction,
    /// against what a matt white one does.
    pub fn choose(&mut self, lights: &[Lamp], place: &Place, sends: impl Fn(Vec3) -> f32) {
        self.chances.clear();
        if lights.len() <= FEW {
            return;
        }
        self.chances.extend(lights.iter().map(|light| light.shape.most(place.from, place.facing)));
        // What a lamp far weaker here than others is multiplied by makes no difference.
        let least = self.chances.iter().copied().fold(0.0, f32::max) * 1e-3;
        for (chance, light) in self.chances.iter_mut().zip(lights) {
            if *chance > least {
                *chance *= sends(light.shape.towards(place.from));
            }
        }
        let wanted = if place.depth == 0 { 8.0 } else { 3.0 };
        let sure = surely(&self.chances, wanted);
        if sure > 0.0 && sure.is_finite() {
            self.chances.iter_mut().for_each(|chance| *chance = (*chance / sure).clamp(0.0, 1.0));
        } else {
            self.chances.clear();
        }
    }

    /// Looks at every light.
    pub fn all(&mut self) {
        self.chances.clear();
    }

    /// How often light `number` is looked at, from never (0) to always (1).
    pub fn chance(&self, number: usize) -> f32 {
        self.chances.get(number).copied().unwrap_or(1.0)
    }

    /// Whether light `number` is looked at now, and then how often it is.
    pub fn draw(&self, number: usize, rng: &mut Rng) -> Option<f32> {
        let chance = self.chance(number);
        (chance >= 1.0 || (chance > 0.0 && rng.uniform() < chance)).then_some(chance)
    }
}

/// The amount from which on a light is always looked at, so that about `wanted` of them are each
/// time: what goes to those that always are is not taken from the others.
fn surely(amounts: &[f32], wanted: f32) -> f32 {
    let mut sure = amounts.iter().sum::<f32>() / wanted;
    for _ in 0..4 {
        let always = amounts.iter().filter(|amount| **amount >= sure).count();
        let rest: f32 = amounts.iter().filter(|amount| **amount < sure).sum();
        let next = rest / (wanted - always as f32).max(1.0);
        if always == 0 || next >= sure || next <= 0.0 {
            break;
        }
        sure = next;
    }
    sure
}

/// How bright a light of any colour is: a blue lamp shows as much noise as a white one.
pub fn brightness(light: Vec3) -> f32 {
    light.element_sum() / 3.0
}

fn scaled(world: Mat4, v: Vec3) -> Vec3 {
    world.transform_vector3(v)
}

/// The area of a rectangle of these half sides, or of the ellipse in it.
fn area(half_u: Vec3, half_v: Vec3, round: bool) -> f32 {
    half_u.length() * half_v.length() * if round { PI } else { 4.0 }
}

/// How bright a sun is that gives what faces it `irradiance` from the cone around its middle.
fn sun_radiance(irradiance: Vec3, cos_half: f32) -> Vec3 {
    irradiance / (PI * (1.0 - cos_half * cos_half)).max(1e-12)
}

/// The density over directions of an even choice on a disc of `radius` that squarely faces a
/// place `distance` from its middle, for a point of it `reach` away.
fn disc_pdf(distance: f32, reach: f32, radius: f32) -> f32 {
    reach * reach * reach / (distance * PI * radius * radius)
}

/// A place on the unit disc, as evenly spread as `u`.
fn on_disc(u: Vec2) -> Vec2 {
    let (sin, cos) = (2.0 * PI * u.y).sin_cos();
    Vec2::new(cos, sin) * u.x.max(0.0).sqrt()
}

impl Shape {
    /// The way from `point` to the middle of the light.
    fn towards(&self, point: Vec3) -> Vec3 {
        match *self {
            Shape::Sphere { centre, .. } | Shape::Rect { centre, .. } => (centre - point).normalize_or_zero(),
            Shape::Sun { direction, .. } => -direction,
        }
    }

    /// About how much light a surface at `point` gets, as a brightness, with nothing in the way:
    /// zero only when it gets none. `facing` is the ways it is lit from, if from one side alone.
    fn most(&self, point: Vec3, facing: Option<[Vec3; 2]>) -> f32 {
        let towards = |[flat, round]: [Vec3; 2], to: Vec3| flat.dot(to).max(round.dot(to));
        // The cosine there of the part of the light that is highest over the surface.
        let lit = |to: Vec3, distance: f32, reach: f32| facing.map_or(1.0, |facing| ((towards(facing, to) + reach) / distance).clamp(0.0, 1.0));
        match *self {
            Shape::Sphere { centre, radius, intensity, spot, .. } => {
                let to = centre - point;
                let distance = to.length().max(1e-6);
                let mask = spot.map_or(1.0, |spot| spot.widest(-to / distance, radius / distance));
                brightness(intensity) * mask * lit(to, distance, radius) / (distance * distance)
            }
            Shape::Sun { direction, irradiance, cos_half } => {
                let reach = (1.0 - cos_half * cos_half).max(0.0).sqrt();
                brightness(irradiance) * facing.map_or(1.0, |facing| (towards(facing, -direction) + reach).clamp(0.0, 1.0))
            }
            Shape::Rect { centre, half_u, half_v, normal, radiance, round } => {
                let to = centre - point;
                let distance = to.length().max(1e-6);
                let reach = half_u.length() + half_v.length();
                // Nearer than its own size it may be anywhere over the surface.
                let gap = distance.max(0.5 * reach);
                let given = (-to.dot(normal)).max(0.0) / distance;
                area(half_u, half_v, round) * brightness(radiance) * given * lit(to, distance, reach) / (gap * gap)
            }
        }
    }

    /// Samples light reaching `point`.
    pub fn sample(&self, point: Vec3, u: Vec2) -> Option<LightSample> {
        match *self {
            Shape::Sphere { centre, radius, intensity, spot, soft } => {
                let offset = centre - point;
                let distance2 = offset.length_squared();
                let distance = distance2.sqrt();
                if distance <= 1e-6 || (distance <= radius && !soft) {
                    return None;
                }
                let to_centre = offset / distance;
                // The cone softens each ray by the way it leaves the light.
                let mask = |direction: Vec3| spot.map_or(1.0, |spot| spot.mask(-direction));
                if radius <= 1e-5 {
                    let mask = mask(to_centre);
                    if mask <= 0.0 {
                        return None;
                    }
                    return Some(LightSample { direction: to_centre, distance, contribution: intensity * mask / distance2, pdf: 0.0 });
                }
                let radiance = intensity / (PI * radius * radius);
                if soft {
                    let at = on_disc(u) * radius;
                    let to = offset + Frame::new(to_centre).to_world(at.extend(0.0));
                    let reach = to.length();
                    let direction = to / reach;
                    let mask = mask(direction);
                    if mask <= 0.0 {
                        return None;
                    }
                    let pdf = disc_pdf(distance, reach, radius);
                    return Some(LightSample { direction, distance: reach, contribution: radiance * mask / pdf, pdf });
                }
                let sin2 = (radius * radius / distance2).min(1.0);
                let cos_max = (1.0 - sin2).max(0.0).sqrt();
                let local = uniform_cone(u, cos_max);
                let direction = Frame::new(to_centre).to_world(local).normalize_or_zero();
                // The distance to the sphere along the sampled direction.
                let b = direction.dot(offset);
                let c = distance2 - radius * radius;
                let hit = b - (b * b - c).max(0.0).sqrt();
                let pdf = cone_pdf(cos_max);
                let mask = mask(direction);
                (mask > 0.0).then(|| LightSample { direction, distance: hit.max(0.0), contribution: radiance * mask / pdf, pdf })
            }
            Shape::Sun { direction, irradiance, cos_half } if cos_half < 1.0 => {
                let direction = Frame::new(-direction).to_world(uniform_cone(u, cos_half)).normalize_or_zero();
                let pdf = cone_pdf(cos_half);
                Some(LightSample { direction, distance: f32::INFINITY, contribution: sun_radiance(irradiance, cos_half) / pdf, pdf })
            }
            Shape::Sun { direction, irradiance, .. } => {
                Some(LightSample { direction: -direction, distance: f32::INFINITY, contribution: irradiance, pdf: 0.0 })
            }
            Shape::Rect { centre, half_u, half_v, normal, radiance, round } => {
                let at = if round { on_disc(u) } else { 2.0 * u - 1.0 };
                let target = centre + half_u * at.x + half_v * at.y;
                let offset = target - point;
                let distance2 = offset.length_squared();
                let distance = distance2.sqrt();
                if distance <= 1e-6 {
                    return None;
                }
                let direction = offset / distance;
                let cos_light = (-direction).dot(normal);
                if cos_light <= 0.0 {
                    return None;
                }
                let pdf = distance2 / (area(half_u, half_v, round) * cos_light);
                Some(LightSample { direction, distance, contribution: radiance / pdf, pdf })
            }
        }
    }

    /// Where a ray from `origin` along `direction` meets the light first, with its radiance and
    /// the density [`Shape::sample`] would have drawn that direction with.
    pub fn hit(&self, origin: Vec3, direction: Vec3) -> Option<(f32, Vec3, f32)> {
        match *self {
            Shape::Sphere { centre, radius, intensity, spot, soft } => {
                if radius <= 1e-5 {
                    return None;
                }
                let offset = centre - origin;
                let mask = spot.map_or(1.0, |spot| spot.mask(-direction));
                if mask <= 0.0 {
                    return None;
                }
                let radiance = intensity * mask / (PI * radius * radius);
                if soft {
                    let distance = offset.length();
                    let toward = direction.dot(offset);
                    if distance <= 1e-6 || toward <= 1e-6 * distance {
                        return None;
                    }
                    let t = distance * distance / toward;
                    let inside = (direction * t - offset).length_squared() <= radius * radius;
                    return inside.then(|| (t, radiance, disc_pdf(distance, t, radius)));
                }
                let b = direction.dot(offset);
                let c = offset.length_squared() - radius * radius;
                let disc = b * b - c;
                if c <= 0.0 || disc < 0.0 {
                    return None;
                }
                let t = b - disc.sqrt();
                if t <= 0.0 {
                    return None;
                }
                let cos_max = (1.0 - (radius * radius / offset.length_squared()).min(1.0)).max(0.0).sqrt();
                Some((t, radiance, cone_pdf(cos_max)))
            }
            Shape::Sun { direction: way, irradiance, cos_half } => {
                let seen = cos_half < 1.0 && direction.dot(-way) >= cos_half;
                seen.then(|| (f32::INFINITY, sun_radiance(irradiance, cos_half), cone_pdf(cos_half)))
            }
            Shape::Rect { centre, half_u, half_v, normal, radiance, round } => {
                let denominator = direction.dot(normal);
                // Only the side the light faces emits.
                if denominator >= -1e-6 {
                    return None;
                }
                let t = (centre - origin).dot(normal) / denominator;
                if t <= 0.0 {
                    return None;
                }
                let point = origin + direction * t - centre;
                let (lu, lv) = (half_u.length_squared(), half_v.length_squared());
                if lu <= 0.0 || lv <= 0.0 {
                    return None;
                }
                let (x, y) = (point.dot(half_u) / lu, point.dot(half_v) / lv);
                if (round && x * x + y * y > 1.0) || x.abs() > 1.0 || y.abs() > 1.0 {
                    return None;
                }
                let area = area(half_u, half_v, round);
                let pdf = t * t / (area * -denominator);
                Some((t, radiance, pdf))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn expected(amounts: &[f32], wanted: f32) -> f32 {
        let sure = surely(amounts, wanted);
        amounts.iter().map(|amount| (amount / sure).min(1.0)).sum()
    }

    #[test]
    fn a_strong_light_leaves_the_others_their_picks() {
        // One light gives nearly all of it; the other thirty still share seven picks of eight.
        let mut amounts = vec![1.0; 31];
        amounts[4] = 1e4;
        assert!((expected(&amounts, 8.0) - 8.0).abs() < 1e-3, "{}", expected(&amounts, 8.0));
        // And where they fall off by halves, the first few are always looked at.
        let halves: Vec<f32> = (0..30).map(|index| 0.5f32.powi(index)).collect();
        let found = expected(&halves, 3.0);
        assert!((2.9..3.1).contains(&found), "{found}");
        // More picks than lights that give any: all of those, always.
        let few = [1.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert!((expected(&few, 8.0) - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_light_the_surface_mirrors_is_always_looked_at() {
        let lamp = |centre: Vec3, power: f32| Lamp {
            shape: Shape::Sphere { centre, radius: 0.0, intensity: Vec3::splat(power), spot: None, soft: false },
            unseen: Rays::NONE,
            shadows: true,
        };
        let mut lamps: Vec<Lamp> = (0..30).map(|index| lamp(Vec3::new(index as f32 - 15.0, 5.0, 1.0), 100.0)).collect();
        lamps.push(lamp(Vec3::Z * 3.0, 1.0));
        let place = Place { from: Vec3::ZERO, facing: Some([Vec3::Z; 2]), depth: 0 };
        let mut picks = Picks::default();
        picks.choose(&lamps, &place, |_| 1.0);
        let matt = picks.chance(30);
        picks.choose(&lamps, &place, |direction| if direction.z > 0.99 { 300.0 } else { 0.01 });
        assert!(matt < 0.2 && picks.chance(30) == 1.0, "{matt} {}", picks.chance(30));
        // None is left out that gives any light, and few lights are all looked at.
        assert!((0..31).all(|number| picks.chance(number) > 0.0));
        picks.choose(&lamps[..8], &place, |_| 1.0);
        assert!((0..8).all(|number| picks.chance(number) == 1.0));
    }
}
