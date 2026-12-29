//! A surface point as the lobes light scatters off, in world space: one for a plain material, and
//! as many as a shader group mixes, each around its own normal. A lobe is the principled surface
//! with its glass ([`Layered`]) or light coming out on the other side, under a clear coat when it
//! has one. Light that wanders under the surface is kept apart ([`Beneath`]): the path goes in.

use std::f32::consts::PI;

use glam::{Vec2, Vec3};
use kition_scene_shader::{Closure, Lobe as Part, Principled, Sheen, normal_reflectance};

use crate::bsdf::{Rise, Sample, Surface, layer_albedo, luminance, sample_visible_normal};
use crate::glass::{Dielectric, Layered, fresnel};
use crate::sampling::{Frame, cosine_hemisphere, cosine_pdf};

/// The index of refraction of what a Subsurface Scattering node is made of: skin, wax, milk.
const SKIN_IOR: f32 = 1.4;

/// The cosine below which a bent normal is turned back towards the eye.
const LEAST_COSINE: f32 = 0.02;

/// A clear dielectric layer over a lobe: lacquer, varnish, a car's paint.
#[derive(Debug, Clone, Copy)]
pub struct Coat {
    frame: Frame,
    /// How much of the surface it covers, 0 to 1.
    amount: f32,
    roughness: f32,
    ior: f32,
    /// What light keeps after going through the coat head on.
    tint: Vec3,
}

impl Coat {
    fn alpha(&self) -> f32 {
        (self.roughness * self.roughness).max(1e-3)
    }

    /// How much the coat reflects seen at `cos`.
    fn albedo(&self, cos: f32) -> f32 {
        self.amount * layer_albedo(Vec3::splat(normal_reflectance(self.ior)), 1.0, cos.max(0.0), self.roughness, Rise::Fresnel).x
    }

    /// What the lobe under the coat keeps of its light, seen at `cos`: less what the coat
    /// reflects, and tinted over the way through, which is longer the more it slants.
    fn under(&self, cos: f32) -> Vec3 {
        let clear = 1.0 - self.albedo(cos);
        if self.tint == Vec3::ONE {
            return Vec3::splat(clear);
        }
        let slant = (1.0 - (1.0 - cos * cos).max(0.0) / (self.ior * self.ior)).max(1e-4).sqrt();
        let through = |tint: f32| tint.max(0.0).powf(1.0 / slant);
        clear * Vec3::ONE.lerp(Vec3::new(through(self.tint.x), through(self.tint.y), through(self.tint.z)), self.amount)
    }

    /// Reflection × cosine, for directions in the coat's frame.
    fn eval(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        if outgoing.z <= 0.0 || incoming.z <= 0.0 {
            return 0.0;
        }
        let half = (outgoing + incoming).normalize_or_zero();
        let alpha = self.alpha();
        let shape = Surface::ggx_d(alpha, half.z) * Surface::smith_g1(alpha, outgoing.z) * Surface::smith_g1(alpha, incoming.z);
        self.amount * fresnel(outgoing.dot(half), self.ior) * shape / (4.0 * outgoing.z)
    }

    fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        if outgoing.z <= 0.0 || incoming.z <= 0.0 {
            return 0.0;
        }
        let half = (outgoing + incoming).normalize_or_zero();
        let alpha = self.alpha();
        Surface::smith_g1(alpha, outgoing.z) * Surface::ggx_d(alpha, half.z) / (4.0 * outgoing.z)
    }

    fn sample(&self, outgoing: Vec3, u: Vec2) -> Option<Vec3> {
        let half = sample_visible_normal(outgoing, Vec2::splat(self.alpha()), u);
        let reflected = half * (2.0 * outgoing.dot(half)) - outgoing;
        (outgoing.z > 0.0 && reflected.z > 0.0).then_some(reflected)
    }
}

#[derive(Debug, Clone, Copy)]
enum Body {
    /// The principled surface with its share of glass.
    Layered(Layered),
    /// Light spread evenly over the far side, by this colour.
    Through(Vec3),
}

/// One lobe with its share of the surface.
#[derive(Debug, Clone, Copy)]
struct Lobe {
    weight: f32,
    frame: Frame,
    body: Body,
    coat: Option<Coat>,
    /// How likely [`Lobes::sample`] takes this lobe, and its coat when it does.
    chance: f32,
    coat_chance: f32,
}

impl Lobe {
    fn new(weight: f32, frame: Frame, body: Body) -> Self {
        Self { weight, frame, body, coat: None, chance: 1.0, coat_chance: 0.0 }
    }

    fn body_eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let (o, i) = (self.frame.to_local(outgoing), self.frame.to_local(incoming));
        match &self.body {
            Body::Layered(layered) => layered.eval(o, i),
            Body::Through(color) if o.z > 0.0 && i.z < 0.0 => *color * (-i.z / PI),
            Body::Through(_) => Vec3::ZERO,
        }
    }

    fn body_pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        let (o, i) = (self.frame.to_local(outgoing), self.frame.to_local(incoming));
        match &self.body {
            Body::Layered(layered) => layered.pdf(o, i),
            Body::Through(_) if o.z > 0.0 && i.z < 0.0 => cosine_pdf(-i.z),
            Body::Through(_) => 0.0,
        }
    }

    fn eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let body = self.body_eval(outgoing, incoming);
        let Some(coat) = &self.coat else { return body };
        let (o, i) = (coat.frame.to_local(outgoing), coat.frame.to_local(incoming));
        body * coat.under(o.z) + coat.eval(o, i)
    }

    fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        let body = self.body_pdf(outgoing, incoming);
        let Some(coat) = &self.coat else { return body };
        let (o, i) = (coat.frame.to_local(outgoing), coat.frame.to_local(incoming));
        body * (1.0 - self.coat_chance) + coat.pdf(o, i) * self.coat_chance
    }

    fn under(&self, outgoing: Vec3) -> Vec3 {
        self.coat.as_ref().map_or(Vec3::ONE, |coat| coat.under(coat.frame.normal.dot(outgoing)))
    }

    fn diffuse(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let part = match &self.body {
            Body::Layered(layered) => layered.diffuse(self.frame.to_local(outgoing), self.frame.to_local(incoming)),
            Body::Through(_) => self.body_eval(outgoing, incoming),
        };
        part * self.under(outgoing)
    }

    fn diffuse_color(&self, outgoing: Vec3) -> Vec3 {
        let part = match &self.body {
            Body::Layered(layered) => layered.diffuse_color(self.frame.normal.dot(outgoing).clamp(0.0, 1.0)),
            Body::Through(color) => *color,
        };
        part * self.under(outgoing)
    }

    fn glossy_color(&self, outgoing: Vec3) -> Vec3 {
        let part = match &self.body {
            Body::Layered(layered) => layered.glossy_color(self.frame.normal.dot(outgoing).clamp(0.0, 1.0)),
            Body::Through(_) => Vec3::ZERO,
        };
        let coat = self.coat.as_ref().map_or(0.0, |coat| coat.albedo(coat.frame.normal.dot(outgoing)));
        part * self.under(outgoing) + Vec3::splat(coat)
    }
}

/// Light that goes in at a point, wanders under the surface, and comes out nearby.
#[derive(Debug, Clone, Copy)]
pub struct Beneath {
    /// What the light that takes this way keeps, over its whole way when it spreads evenly.
    pub weight: Vec3,
    /// The colour the surface has under even light.
    pub color: Vec3,
    /// How far each channel goes, in metres.
    pub radius: Vec3,
    pub normal: Vec3,
    /// How rough the surface is where light goes in, and how much the inside bends it.
    pub roughness: f32,
    pub ior: f32,
    /// The share of paths that take it.
    pub chance: f32,
}

/// The lobes of a surface point, seen from one direction.
#[derive(Debug, Clone)]
pub struct Lobes {
    first: Lobe,
    more: Vec<Lobe>,
    /// Light can go through to the other side.
    pub transmits: bool,
    pub beneath: Option<Beneath>,
}

/// Turns a bent normal to the side of the face the point is seen from, and up from under the
/// horizon of the view, so a bump never leaves a black speck where it leans away.
pub fn seen_normal(normal: Vec3, geometric: Vec3, outgoing: Vec3) -> Vec3 {
    let normal = if normal.dot(geometric) < 0.0 { -normal } else { normal };
    let cos = normal.dot(outgoing);
    if cos >= LEAST_COSINE {
        return normal;
    }
    let turned = (normal + outgoing * (LEAST_COSINE - cos)).normalize_or_zero();
    if turned == Vec3::ZERO { geometric } else { turned }
}

/// The frame of a normal, its tangent along the wide side of a brushed finish.
pub fn frame_of(normal: Vec3, wide: Option<Vec3>) -> Frame {
    match wide {
        Some(tangent) => Frame { tangent, bitangent: normal.cross(tangent), normal },
        None => Frame::new(normal),
    }
}

impl Lobes {
    /// A plain material's one lobe.
    pub fn one(frame: Frame, layered: Layered) -> Self {
        Self { first: Lobe::new(1.0, frame, Body::Layered(layered)), more: Vec::new(), transmits: layered.share > 0.0, beneath: None }
    }

    /// A white, matt place facing `normal`: where light comes out from under a surface.
    pub fn matt(normal: Vec3) -> Self {
        let surface = Surface {
            sheen: Sheen::default(),
            reflectance: Vec3::ZERO,
            base: Vec3::ONE,
            metallic: 0.0,
            roughness: 1.0,
            aspect: 1.0,
            rise: Rise::None,
        };
        Self::one(Frame::new(normal), Layered { surface, glass: Dielectric { eta: 1.5, roughness: 0.0, tint: Vec3::ONE }, share: 0.0 })
    }

    /// The lobes of a shader group's surface at a point seen along `outgoing`, on the side
    /// `geometric` faces; `entering` when that is the outside. `normal` is for lobes without one
    /// of their own. Weights are for the part of the surface that is there.
    pub fn of(closure: &Closure, normal: Vec3, geometric: Vec3, outgoing: Vec3, entering: bool) -> Self {
        let coverage = closure.coverage();
        let there = if coverage > 0.0 { 1.0 / coverage } else { 1.0 };
        let mut lobes: Vec<Lobe> = Vec::new();
        let mut beneath: Option<Beneath> = None;
        let mut transmits = false;
        let turned = |own: Vec3| seen_normal(if own == Vec3::ZERO { normal } else { own }, geometric, outgoing);
        let eta = |ior: f32| {
            let ior = if ior.is_finite() && ior > 0.0 { ior } else { 1.5 };
            if entering { ior } else { 1.0 / ior }
        };
        let matt = |color: Vec3| Surface {
            sheen: Sheen::default(),
            reflectance: Vec3::ZERO,
            base: color.clamp(Vec3::ZERO, Vec3::ONE),
            metallic: 0.0,
            roughness: 1.0,
            aspect: 1.0,
            rise: Rise::None,
        };
        let solid = |surface: Surface| Layered { surface, glass: Dielectric { eta: 1.5, roughness: 0.0, tint: Vec3::ONE }, share: 0.0 };
        for (weight, part) in &closure.lobes {
            let weight = weight * there;
            if !(weight > 0.0 && weight.is_finite()) {
                continue;
            }
            match part {
                Part::Principled(p) => {
                    let lobe = principled(p, weight, turned(p.normal), eta(p.ior), &turned);
                    let under = p.subsurface * (1.0 - p.metallic) * (1.0 - p.transmission);
                    let radius = p.subsurface_radius.max(Vec3::ZERO) * p.subsurface_scale.max(0.0);
                    if under > 0.0 && radius.max_element() > 1e-6 {
                        // The light the reflection lets in wanders; the rest of the lobe stays.
                        let cos = lobe.frame.normal.dot(outgoing).clamp(0.0, 1.0);
                        if let Body::Layered(layered) = &lobe.body {
                            let let_in =
                                lobe.under(outgoing) * layered.surface.under(cos) * layered.surface.sheen.leaves(layered.surface.sheen.albedo(cos));
                            let way = Beneath {
                                weight: let_in * weight * under,
                                color: p.base,
                                radius,
                                normal: lobe.frame.normal,
                                roughness: p.roughness,
                                ior: p.ior,
                                chance: 0.0,
                            };
                            go_under(&mut beneath, way);
                            let mut skin = lobe;
                            skin.weight = weight * under;
                            skin.body = Body::Layered(solid(Surface { base: Vec3::ZERO, metallic: 0.0, ..layered.surface }));
                            lobes.push(skin);
                        }
                    }
                    let rest = if under > 0.0 && radius.max_element() > 1e-6 { 1.0 - under } else { 1.0 };
                    if rest > 0.0 {
                        lobes.push(Lobe { weight: weight * rest, ..lobe });
                    }
                    transmits |= p.transmission * (1.0 - p.metallic) > 0.0;
                }
                Part::Diffuse { color, normal, .. } => {
                    lobes.push(Lobe::new(weight, Frame::new(turned(*normal)), Body::Layered(solid(matt(*color)))));
                }
                Part::Glossy { color, roughness, anisotropy, rotation, normal, tangent } => {
                    let normal = turned(*normal);
                    let axes = kition_scene_shader::Brush::new(*anisotropy, *rotation, *tangent).and_then(|b| b.axes(normal, Vec3::ZERO, *roughness));
                    let (wide, aspect) = axes.map_or((None, 1.0), |(t, a)| (Some(t), a));
                    let surface = Surface { metallic: 1.0, roughness: *roughness, aspect, rise: Rise::None, ..matt(*color) };
                    lobes.push(Lobe::new(weight, frame_of(normal, wide), Body::Layered(solid(surface))));
                }
                Part::Glass { color, roughness, ior, normal } => {
                    let glass = Dielectric { eta: eta(*ior), roughness: *roughness, tint: color.clamp(Vec3::ZERO, Vec3::ONE) };
                    lobes.push(Lobe::new(
                        weight,
                        Frame::new(turned(*normal)),
                        Body::Layered(Layered { surface: matt(Vec3::ZERO), glass, share: 1.0 }),
                    ));
                    transmits = true;
                }
                Part::Translucent { color, normal } => {
                    lobes.push(Lobe::new(weight, Frame::new(turned(*normal)), Body::Through(color.clamp(Vec3::ZERO, Vec3::ONE))));
                    transmits = true;
                }
                Part::Subsurface { color, radius, normal } => {
                    let radius = radius.max(Vec3::ZERO);
                    if radius.max_element() > 1e-6 {
                        let way = Beneath {
                            weight: Vec3::splat(weight),
                            color: *color,
                            radius,
                            normal: turned(*normal),
                            roughness: 1.0,
                            ior: SKIN_IOR,
                            chance: 0.0,
                        };
                        go_under(&mut beneath, way);
                    } else {
                        lobes.push(Lobe::new(weight, Frame::new(turned(*normal)), Body::Layered(solid(matt(*color)))));
                    }
                }
                Part::Sheen { color, roughness, normal } => {
                    let surface = Surface { sheen: Sheen::scattered(*color, *roughness), ..matt(Vec3::ZERO) };
                    lobes.push(Lobe::new(weight, Frame::new(turned(*normal)), Body::Layered(solid(surface))));
                }
            }
        }
        let mut all = lobes.into_iter();
        // A surface with nothing to scatter light off is black.
        let first = all.next().unwrap_or_else(|| Lobe::new(1.0, Frame::new(turned(Vec3::ZERO)), Body::Layered(solid(matt(Vec3::ZERO)))));
        let mut out = Self { first, more: all.collect(), transmits, beneath };
        out.share_out(outgoing);
        out
    }

    /// Widens every shiny lobe to microfacet slopes of at least `slope`, for light that is on its
    /// way to a surface which spreads it out anyway ([`blur_after`]).
    pub fn soften(&mut self, slope: f32, outgoing: Vec3) {
        let least = slope.clamp(0.0, 1.0).sqrt();
        let mut changed = false;
        let mut widen = |roughness: &mut f32| {
            if *roughness < least {
                *roughness = least;
                changed = true;
            }
        };
        for lobe in std::iter::once(&mut self.first).chain(&mut self.more) {
            if let Some(coat) = &mut lobe.coat {
                widen(&mut coat.roughness);
            }
            if let Body::Layered(layered) = &mut lobe.body {
                widen(&mut layered.surface.roughness);
                if layered.share > 0.0 {
                    widen(&mut layered.glass.roughness);
                }
            }
        }
        if changed {
            self.share_out(outgoing);
        }
    }

    fn all(&self) -> impl Iterator<Item = &Lobe> {
        std::iter::once(&self.first).chain(&self.more)
    }

    /// Settles how often each lobe is sampled: by the light it sends towards the viewer.
    fn share_out(&mut self, outgoing: Vec3) {
        let mut total = 0.0;
        let single = self.more.is_empty();
        for lobe in std::iter::once(&mut self.first).chain(&mut self.more) {
            if let Some(coat) = &lobe.coat {
                let top = coat.albedo(coat.frame.normal.dot(outgoing));
                let rest = luminance(lobe.diffuse_color(outgoing) + lobe.glossy_color(outgoing)) - top;
                lobe.coat_chance = (top / (top + rest.max(0.0)).max(1e-6)).clamp(0.1, 0.9);
            }
            if !single {
                lobe.chance = (luminance(lobe.diffuse_color(outgoing) + lobe.glossy_color(outgoing)) * lobe.weight).max(1e-4);
            }
            total += lobe.chance;
        }
        for lobe in std::iter::once(&mut self.first).chain(&mut self.more) {
            lobe.chance /= total;
        }
        let kept = self.diffuse_color(outgoing) + self.glossy_color(outgoing);
        if let Some(beneath) = &mut self.beneath {
            let inside = luminance(beneath.weight * beneath.color);
            let outside = luminance(kept);
            beneath.chance = (inside / (inside + outside).max(1e-6)).clamp(0.1, 0.95);
        }
    }

    /// BSDF × |cosine| for light arriving along `incoming` and leaving along `outgoing`.
    pub fn eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        self.all().fold(Vec3::ZERO, |sum, lobe| sum + lobe.eval(outgoing, incoming) * lobe.weight)
    }

    /// The density [`Lobes::sample`] draws `incoming` with.
    pub fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        self.all().map(|lobe| lobe.pdf(outgoing, incoming) * lobe.chance).sum()
    }

    /// The diffuse part of [`Lobes::eval`].
    pub fn diffuse(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        self.all().fold(Vec3::ZERO, |sum, lobe| sum + lobe.diffuse(outgoing, incoming) * lobe.weight)
    }

    /// The diffuse colour seen along `outgoing` (for the diffuse passes).
    pub fn diffuse_color(&self, outgoing: Vec3) -> Vec3 {
        self.all().fold(Vec3::ZERO, |sum, lobe| sum + lobe.diffuse_color(outgoing) * lobe.weight)
    }

    /// The glossy colour seen along `outgoing` (for the glossy passes).
    pub fn glossy_color(&self, outgoing: Vec3) -> Vec3 {
        self.all().fold(Vec3::ZERO, |sum, lobe| sum + lobe.glossy_color(outgoing) * lobe.weight)
    }

    /// Whether the point is seen from the front of its shading.
    pub fn faces(&self, outgoing: Vec3) -> bool {
        self.all().any(|lobe| lobe.frame.normal.dot(outgoing) > 0.0)
    }

    /// Draws a direction from one lobe; the weight is the whole surface's.
    pub fn sample(&self, outgoing: Vec3, choice: f32, u: Vec2, second: f32) -> Option<Sample> {
        // The lobe `choice` lands in; what is left of the number picks inside it.
        let (mut left, mut picked) = (choice, &self.first);
        for lobe in self.all() {
            picked = lobe;
            if left < lobe.chance {
                break;
            }
            left -= lobe.chance;
        }
        let mut inner = (left / picked.chance).clamp(0.0, 1.0 - f32::EPSILON);
        let direction = 'drawn: {
            if let Some(coat) = &picked.coat {
                if inner < picked.coat_chance {
                    break 'drawn coat.frame.to_world(coat.sample(coat.frame.to_local(outgoing), u)?);
                }
                inner = ((inner - picked.coat_chance) / (1.0 - picked.coat_chance)).clamp(0.0, 1.0 - f32::EPSILON);
            }
            let local = picked.frame.to_local(outgoing);
            let drawn = match &picked.body {
                Body::Layered(layered) => layered.sample(local, inner, u, second)?.direction,
                Body::Through(_) if local.z > 0.0 => -cosine_hemisphere(u),
                Body::Through(_) => return None,
            };
            picked.frame.to_world(drawn)
        }
        .normalize_or_zero();
        let pdf = self.pdf(outgoing, direction);
        if pdf <= 1e-8 {
            return None;
        }
        Some(Sample { direction, weight: self.eval(outgoing, direction) / pdf, pdf })
    }
}

/// How wide the lobes of the surfaces a path meets next are at least, after bounces of which the
/// widest was drawn with the density `least` (Kaplanyan and Dachsbacher, "Path Space
/// Regularization for Holistic and Robust Light Transport", 2013). Light that reaches a matt wall
/// by way of a mirror or a lens is spread out by the wall: seen from there a sharp lobe and a
/// somewhat wider one look alike, but only the wider one can be joined to the lights, and the
/// sharp one leaves specks. A path that has only met sharp lobes keeps them.
pub fn blur_after(least: f32) -> f32 {
    if least < 1.0 { 0.5 * (1.0 - least * least) } else { 0.0 }
}

/// The principled surface as a lobe of `weight`.
fn principled(p: &Principled, weight: f32, normal: Vec3, eta: f32, turned: &dyn Fn(Vec3) -> Vec3) -> Lobe {
    let axes =
        kition_scene_shader::Brush::new(p.anisotropic, p.anisotropic_rotation, p.tangent).and_then(|b| b.axes(normal, Vec3::ZERO, p.roughness));
    let (wide, aspect) = axes.map_or((None, 1.0), |(t, a)| (Some(t), a));
    let base = p.base.clamp(Vec3::ZERO, Vec3::ONE);
    let surface = Surface {
        sheen: Sheen::scattered(p.sheen_tint * p.sheen, p.sheen_roughness),
        reflectance: p.f0(),
        base,
        metallic: p.metallic,
        roughness: p.roughness,
        aspect,
        rise: Rise::Fresnel,
    };
    let glass = Dielectric { eta, roughness: p.roughness, tint: base };
    let share = (p.transmission * (1.0 - p.metallic)).clamp(0.0, 1.0);
    let mut lobe = Lobe::new(weight, frame_of(normal, wide), Body::Layered(Layered { surface, glass, share }));
    if p.coat > 0.0 {
        let ior = if p.coat_ior.is_finite() { p.coat_ior.max(1.0) } else { 1.5 };
        let tint = p.coat_tint.clamp(Vec3::ZERO, Vec3::ONE);
        lobe.coat = Some(Coat { frame: Frame::new(turned(p.coat_normal)), amount: p.coat.min(1.0), roughness: p.coat_roughness, ior, tint });
    }
    lobe
}

/// Adds a way under the surface; several are taken together, each by its weight.
fn go_under(beneath: &mut Option<Beneath>, way: Beneath) {
    let ior = if way.ior.is_finite() { way.ior.clamp(1.01, 3.8) } else { SKIN_IOR };
    let way = Beneath { color: way.color.clamp(Vec3::ZERO, Vec3::ONE), ior, ..way };
    *beneath = Some(match *beneath {
        None => way,
        Some(other) => {
            let share = luminance(way.weight) / (luminance(way.weight) + luminance(other.weight)).max(1e-9);
            Beneath {
                weight: way.weight + other.weight,
                color: other.color.lerp(way.color, share),
                radius: other.radius.lerp(way.radius, share),
                normal: other.normal.lerp(way.normal, share).normalize_or(way.normal),
                roughness: other.roughness + (way.roughness - other.roughness) * share,
                ior: other.ior + (way.ior - other.ior) * share,
                chance: 0.0,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampling::Rng;

    fn polished() -> Lobes {
        let surface = Surface {
            sheen: Sheen::default(),
            reflectance: Vec3::splat(0.04),
            base: Vec3::ONE,
            metallic: 1.0,
            roughness: 0.05,
            aspect: 1.0,
            rise: Rise::Schlick,
        };
        Lobes::one(Frame::new(Vec3::Z), Layered { surface, glass: Dielectric { eta: 1.5, roughness: 0.0, tint: Vec3::ONE }, share: 0.0 })
    }

    #[test]
    fn only_a_path_that_was_spread_out_is_blurred() {
        assert_eq!(blur_after(f32::INFINITY), 0.0);
        assert_eq!(blur_after(40.0), 0.0);
        assert_eq!(blur_after(1.0), 0.0);
        // Straight up off a matt wall, and close to its horizon.
        assert!(blur_after(1.0 / PI) > 0.4);
        assert!(blur_after(0.0) <= 0.5);
    }

    #[test]
    fn a_softened_mirror_reflects_as_much_over_a_wider_angle() {
        let outgoing = Vec3::new(0.5, 0.0, 0.75).normalize();
        let beside = Vec3::new(-0.5, 0.45, 0.75).normalize();
        let reflected = |lobes: &Lobes| {
            let mut rng = Rng::for_sample(2, 7, 1);
            let drawn = |rng: &mut Rng| lobes.sample(outgoing, rng.uniform(), rng.next2(), rng.uniform()).map_or(0.0, |sample| sample.weight.x);
            (0..20_000).map(|_| drawn(&mut rng)).sum::<f32>() / 20_000.0
        };
        let sharp = polished();
        let mut soft = polished();
        soft.soften(blur_after(1.0 / PI), outgoing);
        assert!(sharp.eval(outgoing, beside).x < 0.01, "{}", sharp.eval(outgoing, beside).x);
        assert!(soft.eval(outgoing, beside).x > 0.1, "{}", soft.eval(outgoing, beside).x);
        let (before, after) = (reflected(&sharp), reflected(&soft));
        assert!((before - after).abs() < 0.05, "{before} {after}");
    }

    #[test]
    fn a_matt_surface_is_left_alone() {
        let mut wall = Lobes::matt(Vec3::Z);
        let (outgoing, incoming) = (Vec3::new(0.3, 0.1, 0.9).normalize(), Vec3::new(-0.2, 0.5, 0.6).normalize());
        let before = wall.eval(outgoing, incoming);
        wall.soften(0.5, outgoing);
        assert_eq!(wall.eval(outgoing, incoming), before);
    }
}
