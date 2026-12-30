//! Glass: a rough dielectric that reflects and refracts through GGX microfacets (Walter et
//! al.'s model with visible-normal sampling), and the layered material that mixes it into the
//! principled surface by the material's transmission
//! (transmission applies to the dielectric part, tinted by the base colour). Directions are in the
//! shading frame, with the outgoing direction on the +Z side; incoming directions below the
//! surface are transmitted.

use std::f32::consts::PI;
use std::sync::OnceLock;

use glam::{Vec2, Vec3};

use crate::bsdf::{Sample, Surface};

/// A rough dielectric boundary. `eta` is the index of the side light goes into over the side
/// the outgoing direction is on.
#[derive(Debug, Clone, Copy)]
pub struct Dielectric {
    pub eta: f32,
    pub roughness: f32,
    /// Transmitted light is tinted by this (the base colour).
    pub tint: Vec3,
}

/// Fresnel reflectance of a dielectric for the cosine on the incident side and the relative
/// index (`eta` = transmitted over incident); 1 under total internal reflection.
pub fn fresnel(cos_incident: f32, eta: f32) -> f32 {
    let cos_i = cos_incident.clamp(-1.0, 1.0);
    let (cos_i, eta) = if cos_i < 0.0 { (-cos_i, 1.0 / eta) } else { (cos_i, eta) };
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if sin2_t >= 1.0 {
        return 1.0;
    }
    let cos_t = (1.0 - sin2_t).max(0.0).sqrt();
    let parallel = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    let perpendicular = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    0.5 * (parallel * parallel + perpendicular * perpendicular)
}

fn ggx_d(alpha: f32, cos_h: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = cos_h * cos_h * (a2 - 1.0) + 1.0;
    a2 / (PI * d * d).max(1e-20)
}

fn smith_g1(alpha: f32, cos: f32) -> f32 {
    let cos = cos.abs().max(1e-6);
    let a2 = alpha * alpha;
    2.0 * cos / (cos + (a2 + (1.0 - a2) * cos * cos).sqrt())
}

/// Heitz's sampling of visible normals for an outgoing direction in the upper hemisphere.
fn sample_visible_normal(outgoing: Vec3, alpha: f32, u: Vec2) -> Vec3 {
    let stretched = Vec3::new(alpha * outgoing.x, alpha * outgoing.y, outgoing.z).normalize_or_zero();
    let length2 = stretched.x * stretched.x + stretched.y * stretched.y;
    let t1 = if length2 > 0.0 { Vec3::new(-stretched.y, stretched.x, 0.0) / length2.sqrt() } else { Vec3::X };
    let t2 = stretched.cross(t1);
    let r = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let p1 = r * phi.cos();
    let s = 0.5 * (1.0 + stretched.z);
    let p2 = (1.0 - s) * (1.0 - p1 * p1).max(0.0).sqrt() + s * r * phi.sin();
    let n = t1 * p1 + t2 * p2 + stretched * (1.0 - p1 * p1 - p2 * p2).max(0.0).sqrt();
    Vec3::new(alpha * n.x, alpha * n.y, n.z.max(1e-6)).normalize_or_zero()
}

/// How finely [`kept`] is tabulated: over the cosine and the roughness, and over the relative
/// index, evenly in its logarithm from 1/3 to 3.
const STEPS: usize = 16;
const INDICES: usize = 13;
const WIDEST_INDEX: f32 = 3.0;

/// The share of light a rough boundary passes on, either way, when each ray meets one microfacet
/// only. The rest would meet more of them before it leaves, and none of it is lost.
fn kept(cos_out: f32, roughness: f32, eta: f32) -> f32 {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut out = Vec::with_capacity(INDICES * STEPS * STEPS);
        for n in 0..INDICES {
            let eta = WIDEST_INDEX.powf(n as f32 / (INDICES - 1) as f32 * 2.0 - 1.0);
            for r in 0..STEPS {
                for c in 0..STEPS {
                    let glass = Dielectric { eta, roughness: r as f32 / (STEPS - 1) as f32, tint: Vec3::ONE };
                    out.push(glass.passed_on((c as f32 / (STEPS - 1) as f32).max(0.02)));
                }
            }
        }
        out
    });
    let place = |value: f32, count: usize| {
        let at = value.clamp(0.0, 1.0) * (count - 1) as f32;
        (at.floor() as usize, at - at.floor())
    };
    let ((n, tn), (r, tr), (c, tc)) =
        (place((eta.max(1e-3).ln() / WIDEST_INDEX.ln() + 1.0) * 0.5, INDICES), place(roughness, STEPS), place(cos_out, STEPS));
    let mut sum = 0.0;
    for (dn, wn) in [(0, 1.0 - tn), (1, tn)] {
        for (dr, wr) in [(0, 1.0 - tr), (1, tr)] {
            for (dc, wc) in [(0, 1.0 - tc), (1, tc)] {
                let at = ((n + dn).min(INDICES - 1) * STEPS + (r + dr).min(STEPS - 1)) * STEPS + (c + dc).min(STEPS - 1);
                sum += table.get(at).copied().unwrap_or(1.0) * wn * wr * wc;
            }
        }
    }
    sum
}

impl Dielectric {
    /// [`kept`], worked out for one direction.
    fn passed_on(&self, cos: f32) -> f32 {
        const SIDE: u32 = 12;
        let outgoing = Vec3::new((1.0 - cos * cos).max(0.0).sqrt(), 0.0, cos);
        let alpha = self.alpha();
        let mut sum = 0.0;
        for i in 0..SIDE {
            for j in 0..SIDE {
                let half = sample_visible_normal(outgoing, alpha, Vec2::new((i as f32 + 0.5) / SIDE as f32, (j as f32 + 0.5) / SIDE as f32));
                let reflected = fresnel(outgoing.dot(half), self.eta);
                for (share, way) in [(reflected, self.reflect(outgoing, half)), (1.0 - reflected, self.refract(outgoing, half))] {
                    sum += way.map_or(0.0, |way| share * smith_g1(alpha, way.z));
                }
            }
        }
        sum / (SIDE * SIDE) as f32
    }

    /// What makes up for the light [`kept`] leaves out (Turquin, "Practical multiple scattering
    /// compensation for microfacet models", 2019).
    fn made_up(&self, cos_out: f32) -> f32 {
        if self.roughness < 0.1 { 1.0 } else { 1.0 / kept(cos_out, self.roughness, self.eta).max(0.1) }
    }

    /// The outgoing direction mirrored in a microfacet, when that leads away from the surface.
    fn reflect(&self, outgoing: Vec3, half: Vec3) -> Option<Vec3> {
        let reflected = half * (2.0 * outgoing.dot(half)) - outgoing;
        (reflected.z > 0.0).then_some(reflected)
    }

    /// Snell: the outgoing direction bent through a microfacet into the other side.
    fn refract(&self, outgoing: Vec3, half: Vec3) -> Option<Vec3> {
        let (eta, cos_o) = (self.eta, outgoing.dot(half));
        let sin2_t = (1.0 - cos_o * cos_o).max(0.0) / (eta * eta);
        if sin2_t >= 1.0 {
            return None;
        }
        let refracted = -outgoing / eta + half * (cos_o / eta - (1.0 - sin2_t).sqrt());
        (refracted.z < 0.0).then(|| refracted.normalize_or_zero())
    }

    fn alpha(&self) -> f32 {
        (self.roughness.clamp(0.0, 1.0).powi(2)).max(1e-3)
    }

    /// The half vector of a pair, in the outgoing side's hemisphere, and the relative index
    /// used (1 for reflection).
    fn half(&self, outgoing: Vec3, incoming: Vec3) -> Option<(Vec3, f32)> {
        let reflect = incoming.z > 0.0;
        let etap = if reflect { 1.0 } else { self.eta };
        let mut half = incoming * etap + outgoing;
        if half.length_squared() < 1e-12 {
            return None;
        }
        half = half.normalize();
        if half.z < 0.0 {
            half = -half;
        }
        // Microfacets seen from behind give nothing.
        if half.dot(incoming) * incoming.z < 0.0 || half.dot(outgoing) * outgoing.z < 0.0 {
            return None;
        }
        Some((half, etap))
    }

    /// BSDF × |cosine| for light arriving along `incoming` and leaving along `outgoing`.
    pub fn eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        if outgoing.z <= 0.0 || incoming.z == 0.0 {
            return Vec3::ZERO;
        }
        let Some((half, etap)) = self.half(outgoing, incoming) else { return Vec3::ZERO };
        let alpha = self.alpha();
        let d = ggx_d(alpha, half.z);
        let g = smith_g1(alpha, outgoing.z) * smith_g1(alpha, incoming.z);
        let f = fresnel(outgoing.dot(half), self.eta);
        let made_up = self.made_up(outgoing.z);
        if incoming.z > 0.0 {
            Vec3::splat(made_up * d * g * f / (4.0 * outgoing.z * incoming.z.abs())) * incoming.z.abs()
        } else {
            let denominator = (incoming.dot(half) + outgoing.dot(half) / etap).powi(2) * outgoing.z * incoming.z.abs();
            if denominator <= 1e-20 {
                return Vec3::ZERO;
            }
            // Radiance is compressed into the denser side: divide by the relative index squared.
            let value = d * g * (1.0 - f) * (incoming.dot(half) * outgoing.dot(half) / denominator).abs() / (etap * etap);
            self.tint * made_up * value * incoming.z.abs()
        }
    }

    /// The density [`Dielectric::sample`] draws `incoming` with.
    pub fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        if outgoing.z <= 0.0 || incoming.z == 0.0 {
            return 0.0;
        }
        let Some((half, etap)) = self.half(outgoing, incoming) else { return 0.0 };
        let alpha = self.alpha();
        let visible = smith_g1(alpha, outgoing.z) / outgoing.z * ggx_d(alpha, half.z) * outgoing.dot(half).abs();
        let f = fresnel(outgoing.dot(half), self.eta);
        if incoming.z > 0.0 {
            visible / (4.0 * outgoing.dot(half).abs()) * f
        } else {
            let jacobian = incoming.dot(half).abs() / (incoming.dot(half) + outgoing.dot(half) / etap).powi(2);
            visible * jacobian * (1.0 - f)
        }
    }

    /// Draws an incoming direction: reflected or refracted by Fresnel.
    pub fn sample(&self, outgoing: Vec3, choice: f32, u: Vec2) -> Option<Vec3> {
        if outgoing.z <= 0.0 {
            return None;
        }
        let half = sample_visible_normal(outgoing, self.alpha(), u);
        if choice < fresnel(outgoing.dot(half), self.eta) { self.reflect(outgoing, half) } else { self.refract(outgoing, half) }
    }
}

/// A principled surface with a share of glass.
#[derive(Debug, Clone, Copy)]
pub struct Layered {
    pub surface: Surface,
    pub glass: Dielectric,
    /// How much of the surface is glass (transmission × the dielectric share), 0 to 1.
    pub share: f32,
}

impl Layered {
    pub fn eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let mut value = Vec3::ZERO;
        if self.share < 1.0 {
            value += self.surface.eval(outgoing, incoming) * (1.0 - self.share);
        }
        if self.share > 0.0 {
            value += self.glass.eval(outgoing, incoming) * self.share;
        }
        value
    }

    /// [`Layered::eval`] where the matt parts have a normal of their own ([`Surface::eval_about`]).
    pub fn eval_about(&self, outgoing: Vec3, incoming: Vec3, matt: [f32; 2], lit: f32) -> Vec3 {
        let mut value = Vec3::ZERO;
        if self.share < 1.0 {
            value += self.surface.eval_about(outgoing, incoming, matt, lit) * (1.0 - self.share);
        }
        if self.share > 0.0 {
            value += self.glass.eval(outgoing, incoming) * self.share;
        }
        value
    }

    /// The diffuse part of [`Layered::eval`] (the glass and the specular layer are glossy).
    pub fn diffuse(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        if self.share >= 1.0 { Vec3::ZERO } else { self.surface.diffuse(outgoing, incoming) * (1.0 - self.share) }
    }

    /// The diffuse colour (for the diffuse passes), seen at `cos_out`, and at `matt_out` by the
    /// normal of the matt parts.
    pub fn diffuse_color(&self, cos_out: f32, matt_out: f32) -> Vec3 {
        self.surface.diffuse_color_about(cos_out, matt_out) * (1.0 - self.share).max(0.0)
    }

    /// The glossy colour seen at `cos_out` (for the glossy passes): the specular layer's, and
    /// the glass's tint where there is glass.
    pub fn glossy_color(&self, cos_out: f32) -> Vec3 {
        self.surface.glossy_color(cos_out) * (1.0 - self.share).max(0.0) + self.glass.tint * self.share.clamp(0.0, 1.0)
    }

    pub fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        let mut pdf = 0.0;
        if self.share < 1.0 {
            pdf += self.surface.pdf(outgoing, incoming) * (1.0 - self.share);
        }
        if self.share > 0.0 {
            pdf += self.glass.pdf(outgoing, incoming) * self.share;
        }
        pdf
    }

    /// How often [`Layered::sample`] draws from the matt base, seen at `cos_out`.
    pub fn matt_chance(&self, cos_out: f32) -> f32 {
        (1.0 - self.share).max(0.0) * (1.0 - self.surface.specular_chance(cos_out))
    }

    /// Whether [`Layered::sample`] draws from the matt base with these numbers.
    pub fn draws_matt(&self, cos_out: f32, choice: f32, second: f32) -> bool {
        choice >= self.share && second >= self.surface.specular_chance(cos_out)
    }

    /// Draws a direction from one layer, chosen by its share; the weight is the whole surface's.
    pub fn sample(&self, outgoing: Vec3, choice: f32, u: Vec2, second: f32) -> Option<Sample> {
        let incoming =
            if choice < self.share { self.glass.sample(outgoing, second, u)? } else { self.surface.sample(outgoing, second, u)?.direction };
        let pdf = self.pdf(outgoing, incoming);
        if pdf <= 1e-8 {
            return None;
        }
        Some(Sample { direction: incoming, weight: self.eval(outgoing, incoming) / pdf, pdf })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampling::Rng;

    #[test]
    fn fresnel_matches_known_values() {
        // Normal incidence on glass: ((1.5 − 1) / (1.5 + 1))² = 0.04.
        assert!((fresnel(1.0, 1.5) - 0.04).abs() < 1e-5);
        // Grazing reflects everything; leaving glass past the critical angle reflects totally.
        assert!(fresnel(0.0, 1.5) > 0.99);
        assert_eq!(fresnel(0.3, 1.0 / 1.5), 1.0);
    }

    #[test]
    fn white_glass_neither_gains_nor_loses_much_energy() {
        // Reflected plus transmitted, with the 1/η² radiance scaling undone, is close to 1; single
        // scattering loses the light that bounces between microfacets, more the rougher it is.
        for (roughness, floor) in [(0.05f32, 0.95f32), (0.3, 0.85), (0.6, 0.65)] {
            for eta in [1.5f32, 1.0 / 1.5] {
                let glass = Dielectric { eta, roughness, tint: Vec3::ONE };
                for cos in [0.3f32, 0.7, 1.0] {
                    let outgoing = Vec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
                    let mut rng = Rng::for_sample(5, 1, 2);
                    let mut sum = 0.0;
                    let count = 40_000;
                    for _ in 0..count {
                        let Some(incoming) = glass.sample(outgoing, rng.uniform(), rng.next2()) else { continue };
                        let pdf = glass.pdf(outgoing, incoming);
                        if pdf > 0.0 {
                            let scale = if incoming.z < 0.0 { eta * eta } else { 1.0 };
                            sum += glass.eval(outgoing, incoming).x / pdf * scale;
                        }
                    }
                    let total = sum / count as f32;
                    assert!((floor..=1.03).contains(&total), "roughness {roughness} eta {eta} cos {cos}: {total}");
                }
            }
        }
    }

    /// White glass in even light cannot be seen, however rough it is.
    #[test]
    fn rough_white_glass_passes_all_the_light_on() {
        for roughness in [0.15f32, 0.45, 0.75, 1.0] {
            for eta in [1.33f32, 1.5, 2.2, 1.0 / 1.33, 1.0 / 1.5, 1.0 / 2.2] {
                let glass = Dielectric { eta, roughness, tint: Vec3::ONE };
                for cos in [0.15f32, 0.5, 0.95] {
                    let outgoing = Vec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
                    let mut rng = Rng::for_sample(3, 8, 5);
                    let mut sum = 0.0;
                    for _ in 0..20_000 {
                        let Some(incoming) = glass.sample(outgoing, rng.uniform(), rng.next2()) else { continue };
                        let scale = if incoming.z < 0.0 { eta * eta } else { 1.0 };
                        sum += glass.eval(outgoing, incoming).x / glass.pdf(outgoing, incoming).max(1e-9) * scale;
                    }
                    let total = sum / 20_000.0;
                    assert!((total - 1.0).abs() < 0.04, "roughness {roughness} eta {eta} cos {cos}: {total}");
                }
            }
        }
    }

    #[test]
    fn sampling_density_matches_eval_on_both_sides() {
        let layered = Layered {
            surface: Surface {
                sheen: Default::default(),
                reflectance: Vec3::splat(0.04),
                base: Vec3::splat(0.5),
                metallic: 0.0,
                roughness: 0.4,
                aspect: 1.0,
                rise: crate::bsdf::Rise::Fresnel,
            },
            glass: Dielectric { eta: 1.45, roughness: 0.3, tint: Vec3::splat(0.9) },
            share: 0.7,
        };
        let outgoing = Vec3::new(0.3, -0.2, 0.9).normalize();
        let mut rng = Rng::for_sample(9, 4, 1);
        let mut below = 0;
        for _ in 0..2000 {
            let Some(sample) = layered.sample(outgoing, rng.uniform(), rng.next2(), rng.uniform()) else { continue };
            if sample.direction.z < 0.0 {
                below += 1;
            }
            let direct = layered.eval(outgoing, sample.direction) / layered.pdf(outgoing, sample.direction);
            assert!((direct - sample.weight).abs().max_element() < 1e-3 * direct.max_element().max(1.0));
        }
        assert!(below > 500, "{below}");
    }
}
