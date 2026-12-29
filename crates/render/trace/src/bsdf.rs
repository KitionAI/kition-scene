//! The surface model: a dielectric-or-metal surface with a GGX microfacet specular layer over a
//! Lambertian base, as glTF's metallic-roughness model and a principled surface describe it. Directions are in the shading frame (normal along +Z).

use std::f32::consts::PI;

use glam::{Vec2, Vec3};
use kition_scene_shader::grazing_reflectance;

use crate::glass::fresnel;
use crate::sampling::{cosine_hemisphere, cosine_pdf};

/// How a surface's reflection grows from what it is head on to what it is at a grazing angle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rise {
    /// By Schlick's fifth power, as glTF's metallic-roughness model has it: a material's own
    /// fields.
    #[default]
    Schlick,
    /// By Fresnel's equations for the dielectric part: a Principled BSDF.
    Fresnel,
    /// Not at all: a Glossy BSDF reflects the same colour at every angle.
    None,
}

/// A surface point's material.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    pub sheen: kition_scene_shader::Sheen,
    pub reflectance: Vec3,
    pub base: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    /// Relative slope width along Y. X is wider by the reciprocal factor.
    pub aspect: f32,
    pub rise: Rise,
}

/// A sampled direction with the surface's response and the density it was drawn with.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub direction: Vec3,
    /// BSDF × cosine ÷ density.
    pub weight: Vec3,
    pub pdf: f32,
}

/// How far reflectance has risen from its value head on (0) to its value at a grazing angle (1) by
/// Schlick's approximation.
fn fifth_power(cos: f32) -> f32 {
    (1.0 - cos.clamp(0.0, 1.0)).powi(5)
}

/// The same by Fresnel's equations for an index of refraction of 1.5, whose shape other indices
/// share closely. The fifth power is a quarter too low around 60 degrees.
fn dielectric_rise(cos: f32) -> f32 {
    ((fresnel(cos.clamp(0.0, 1.0), 1.5) - 0.04) / 0.96).clamp(0.0, 1.0)
}

/// The mean of [`dielectric_rise`] over the hemisphere, weighted by the cosine; the fifth
/// power's is 1/21.
const MEAN_DIELECTRIC_RISE: f32 = 0.0539;

pub(crate) fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

impl Surface {
    fn alpha(&self) -> f32 {
        (self.roughness.clamp(0.0, 1.0) * self.roughness.clamp(0.0, 1.0)).max(1e-3)
    }

    fn widths(&self) -> Vec2 {
        let alpha = self.alpha();
        let aspect = self.aspect.clamp(alpha.max(0.1), 1.0);
        Vec2::new(alpha / aspect, alpha * aspect)
    }

    fn distribution(&self, half: Vec3) -> f32 {
        if self.aspect == 1.0 {
            return Self::ggx_d(self.alpha(), half.z);
        }
        let width = self.widths();
        let slope = half.truncate() / width;
        let d = slope.length_squared() + half.z * half.z;
        (PI * width.x * width.y * d * d).max(1e-20).recip()
    }

    fn masking(&self, direction: Vec3) -> f32 {
        if self.aspect == 1.0 {
            return Self::smith_g1(self.alpha(), direction.z);
        }
        let cos = direction.z.max(1e-6);
        let slope = direction.truncate() * self.widths();
        2.0 * cos / (cos + (slope.length_squared() + cos * cos).sqrt())
    }

    fn f0(&self) -> Vec3 {
        self.reflectance.lerp(self.base, self.metallic.clamp(0.0, 1.0))
    }

    fn fresnel(&self, cos: f32) -> Vec3 {
        let fifth = fifth_power(cos);
        match self.rise {
            Rise::Schlick => self.reflects(fifth, fifth),
            Rise::Fresnel => self.reflects(dielectric_rise(cos), fifth),
            Rise::None => self.f0(),
        }
    }

    /// The mean of [`Self::fresnel`] over the hemisphere, weighted by the cosine.
    fn fresnel_average(&self) -> Vec3 {
        match self.rise {
            Rise::Schlick => self.reflects(1.0 / 21.0, 1.0 / 21.0),
            Rise::Fresnel => self.reflects(MEAN_DIELECTRIC_RISE, 1.0 / 21.0),
            Rise::None => self.f0(),
        }
    }

    /// The dielectric part's reflectance and the metal part's, each `risen` so far.
    fn reflects(&self, risen: f32, metal_risen: f32) -> Vec3 {
        let up = |f0: Vec3, grazing: f32, risen: f32| f0 + (Vec3::splat(grazing) - f0).max(Vec3::ZERO) * risen;
        let dielectric = up(self.reflectance, grazing_reflectance(self.reflectance, 0.0), risen);
        dielectric.lerp(up(self.base, 1.0, metal_risen), self.metallic.clamp(0.0, 1.0))
    }

    /// The share of samples spent on the specular lobe.
    pub(crate) fn specular_chance(&self, cos_out: f32) -> f32 {
        let spec = luminance(self.fresnel(cos_out));
        let diffuse = luminance(self.base) * (1.0 - self.metallic.clamp(0.0, 1.0));
        (spec / (spec + diffuse).max(1e-6)).clamp(0.1, 0.9)
    }

    pub(crate) fn ggx_d(alpha: f32, cos_h: f32) -> f32 {
        let a2 = alpha * alpha;
        let d = cos_h * cos_h * (a2 - 1.0) + 1.0;
        a2 / (PI * d * d).max(1e-12)
    }

    pub(crate) fn smith_g1(alpha: f32, cos: f32) -> f32 {
        let cos = cos.max(1e-6);
        let a2 = alpha * alpha;
        2.0 * cos / (cos + (a2 + (1.0 - a2) * cos * cos).sqrt())
    }

    /// BSDF × cosine for light arriving along `incoming` and leaving along `outgoing`.
    ///
    /// The specular layer is single-scattering GGX plus the light that scatters between
    /// microfacets before leaving: Kulla and Conty's lobe for a material's own fields, a brighter
    /// single lobe for the shader nodes ([`Surface::rebounds`]). The base gets what the layer does
    /// not reflect towards the viewer (one minus its directional albedo with Fresnel).
    pub fn eval(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let (cos_o, cos_i) = (outgoing.z, incoming.z);
        if cos_o <= 0.0 || cos_i <= 0.0 {
            return Vec3::ZERO;
        }
        let diffuse = self.base * (1.0 - self.metallic.clamp(0.0, 1.0)) * self.under(cos_o) / PI;
        (self.over(cos_o) * (self.specular(outgoing, incoming) + diffuse) + self.sheen.response(cos_o, cos_i, outgoing.dot(incoming)) / PI) * cos_i
    }

    /// [`Surface::eval`] where the matt base and the fibres have a normal of their own: `matt` is
    /// the cosines of the two directions with that one, and `lit` how much light its bumps let on.
    pub fn eval_about(&self, outgoing: Vec3, incoming: Vec3, matt: [f32; 2], lit: f32) -> Vec3 {
        let [cos_o, cos_i] = matt;
        let shiny = if outgoing.z > 0.0 && incoming.z > 0.0 { self.specular(outgoing, incoming) * incoming.z } else { Vec3::ZERO };
        if cos_i <= 0.0 {
            return self.over(cos_o) * shiny;
        }
        let diffuse = self.base * (1.0 - self.metallic.clamp(0.0, 1.0)) * self.under(outgoing.z.max(0.0)) / PI;
        let fibres = self.sheen.response(cos_o, cos_i, outgoing.dot(incoming)) / PI;
        self.over(cos_o) * (shiny + diffuse * (cos_i * lit)) + fibres * (cos_i * lit)
    }

    /// The specular layer of [`Surface::eval`], for directions over the surface.
    fn specular(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let (cos_o, cos_i) = (outgoing.z, incoming.z);
        let half = (outgoing + incoming).normalize_or_zero();
        let fresnel = self.fresnel(outgoing.dot(half));
        let single = fresnel * (self.distribution(half) * self.masking(outgoing) * self.masking(incoming) / (4.0 * cos_o * cos_i));
        if self.rise == Rise::Schlick { single + self.spread(cos_o, cos_i) } else { single * (Vec3::ONE + self.rebounds(cos_o)) }
    }

    /// What the fibres leave for all that is under them, seen at `cos_out`.
    fn over(&self, cos_out: f32) -> Vec3 {
        self.sheen.leaves(self.sheen.albedo(cos_out))
    }

    /// What is left of light that meets the microfacets again and again, darkened by each meeting,
    /// over what one meeting sends back on average.
    fn kept(&self, mean: f32) -> Vec3 {
        let average = self.fresnel_average();
        average * mean / (Vec3::ONE - average * (1.0 - mean)).max(Vec3::splat(1e-3))
    }

    /// Kulla and Conty's lobe for light that meets the microfacets more than once.
    fn spread(&self, cos_o: f32, cos_i: f32) -> Vec3 {
        let mean = average_albedo(self.roughness);
        if mean >= 0.999 {
            return Vec3::ZERO;
        }
        let missed = |cos: f32| 1.0 - directional_albedo(cos, self.roughness);
        self.fresnel_average() * self.kept(mean) * (missed(cos_o) * missed(cos_i) / (PI * (1.0 - mean)))
    }

    /// How much light that meets the microfacets more than once adds to what leaves after one
    /// meeting, seen at `cos_out` (Turquin, "Practical Multiple Scattering Compensation for
    /// Microfacet Models", 2019): what a white layer would lose.
    fn rebounds(&self, cos_out: f32) -> Vec3 {
        let once = directional_albedo(cos_out, self.roughness).max(1e-3);
        self.kept(average_albedo(self.roughness)) * ((1.0 - once).max(0.0) / once)
    }

    /// The diffuse base's part of [`Surface::eval`].
    pub fn diffuse(&self, outgoing: Vec3, incoming: Vec3) -> Vec3 {
        let (cos_o, cos_i) = (outgoing.z, incoming.z);
        if cos_o <= 0.0 || cos_i <= 0.0 {
            return Vec3::ZERO;
        }
        self.diffuse_color(cos_o) / PI * cos_i
    }

    /// The diffuse base's colour seen at `cos_out`: what the specular layer over it lets
    /// through.
    pub fn diffuse_color(&self, cos_out: f32) -> Vec3 {
        self.diffuse_color_about(cos_out, cos_out)
    }

    /// [`Surface::diffuse_color`] where the matt base and the fibres are seen at `matt_out`, by a
    /// normal of their own.
    pub fn diffuse_color_about(&self, cos_out: f32, matt_out: f32) -> Vec3 {
        self.over(matt_out) * self.base * (1.0 - self.metallic.clamp(0.0, 1.0)) * self.under(cos_out.max(0.0))
    }

    /// What the dielectric part's reflection leaves for the base under it, seen at `cos_out`.
    pub fn under(&self, cos_out: f32) -> Vec3 {
        (Vec3::ONE - self.dielectric_albedo(cos_out)).clamp(Vec3::ZERO, Vec3::ONE)
    }

    /// How much the dielectric part reflects seen at `cos_out`.
    fn dielectric_albedo(&self, cos_out: f32) -> Vec3 {
        layer_albedo(self.reflectance, grazing_reflectance(self.reflectance, 0.0), cos_out, self.roughness, self.rise)
    }

    /// How much the specular layer reflects seen at `cos_out` (its colour, for the glossy
    /// passes).
    pub fn glossy_color(&self, cos_out: f32) -> Vec3 {
        let fibre = self.sheen.albedo(cos_out);
        let cos = cos_out.max(0.02);
        let white = directional_albedo(cos, self.roughness);
        let reflected = match self.rise {
            // An estimate: the reflectance at the angle the surface is seen at, for every facet.
            Rise::Schlick => self.fresnel(cos_out) * white,
            Rise::Fresnel => {
                let metal = layer_albedo(self.base, 1.0, cos, self.roughness, Rise::Schlick);
                self.dielectric_albedo(cos).lerp(metal, self.metallic.clamp(0.0, 1.0)) * (Vec3::ONE + self.rebounds(cos))
            }
            Rise::None => self.f0() * white * (Vec3::ONE + self.rebounds(cos)),
        };
        fibre + self.sheen.leaves(fibre) * reflected
    }

    /// The density [`Surface::sample`] draws `incoming` with.
    pub fn pdf(&self, outgoing: Vec3, incoming: Vec3) -> f32 {
        if outgoing.z <= 0.0 || incoming.z <= 0.0 {
            return 0.0;
        }
        let half = (outgoing + incoming).normalize_or_zero();
        // Visible-normal sampling: D_v(h) / (4 o·h) = G1(o) D(h) / (4 cos_o).
        let specular = self.masking(outgoing) * self.distribution(half) / (4.0 * outgoing.z);
        let chance = self.specular_chance(outgoing.z);
        chance * specular + (1.0 - chance) * cosine_pdf(incoming.z)
    }

    /// Draws a direction for light to arrive from.
    pub fn sample(&self, outgoing: Vec3, choice: f32, u: Vec2) -> Option<Sample> {
        if outgoing.z <= 0.0 {
            return None;
        }
        let incoming = if choice < self.specular_chance(outgoing.z) {
            let half = sample_visible_normal(outgoing, self.widths(), u);
            let reflected = half * (2.0 * outgoing.dot(half)) - outgoing;
            if reflected.z <= 0.0 {
                return None;
            }
            reflected
        } else {
            cosine_hemisphere(u)
        };
        let pdf = self.pdf(outgoing, incoming);
        if pdf <= 1e-8 {
            return None;
        }
        Some(Sample { direction: incoming, weight: self.eval(outgoing, incoming) / pdf, pdf })
    }
}

const TABLE: usize = 32;

/// The specular layer's directional albedo with a white Fresnel term (single scattering),
/// tabulated over the cosine of the outgoing angle and roughness by integrating the lobe once:
/// with visible-normal samples, each sample's weight is G1 of the reflected direction.
fn directional_albedo(cos_out: f32, roughness: f32) -> f32 {
    static TABLE_DATA: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let table = TABLE_DATA.get_or_init(|| tabulate(|_, _, incoming, alpha| Surface::smith_g1(alpha, incoming.z)));
    lookup(table, cos_out, roughness)
}

/// The cosine-weighted average of [`directional_albedo`] over the hemisphere, tabulated over
/// roughness.
fn average_albedo(roughness: f32) -> f32 {
    static TABLE_DATA: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let table = TABLE_DATA.get_or_init(|| {
        let average = |roughness: f32| {
            let steps = 32;
            let at = |step: u32| (step as f32 + 0.5) / steps as f32;
            (0..steps).map(|step| 2.0 * at(step) * directional_albedo(at(step), roughness) / steps as f32).sum()
        };
        (0..TABLE).map(|row| average(row as f32 / (TABLE - 1) as f32)).collect()
    });
    let place = roughness.clamp(0.0, 1.0) * (TABLE - 1) as f32;
    let row = place.floor() as usize;
    let at = |row: usize| table.get(row.min(TABLE - 1)).copied().unwrap_or(1.0);
    at(row) + (at(row + 1) - at(row)) * (place - row as f32)
}

/// The part of [`directional_albedo`] that a reflectance rising by `rise` adds between its value
/// head on and its value at a grazing angle, tabulated the same way.
fn risen_albedo(cos_out: f32, roughness: f32, rise: Rise) -> f32 {
    static TABLES: [std::sync::OnceLock<Vec<f32>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let [fifth, dielectric] = &TABLES;
    let (table, curve): (_, fn(f32) -> f32) = match rise {
        Rise::Schlick => (fifth, fifth_power),
        Rise::Fresnel => (dielectric, dielectric_rise),
        Rise::None => return 0.0,
    };
    let table = table.get_or_init(|| tabulate(|outgoing, half, incoming, alpha| curve(outgoing.dot(half)) * Surface::smith_g1(alpha, incoming.z)));
    lookup(table, cos_out, roughness)
}

/// The directional albedo of a specular layer that reflects `f0` head on and `grazing` at a
/// grazing angle: the share of light the layer reflects, which the base under it does not get.
pub fn layer_albedo(f0: Vec3, grazing: f32, cos_out: f32, roughness: f32, rise: Rise) -> Vec3 {
    let white = directional_albedo(cos_out, roughness);
    let risen = risen_albedo(cos_out, roughness, rise);
    f0 * (white - risen).max(0.0) + Vec3::splat(grazing.max(0.0) * risen)
}

fn tabulate(weight: impl Fn(Vec3, Vec3, Vec3, f32) -> f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(TABLE * TABLE);
    let side = 16u32;
    for r in 0..TABLE {
        let roughness = r as f32 / (TABLE - 1) as f32;
        let alpha = (roughness * roughness).max(1e-3);
        for c in 0..TABLE {
            let cos = (c as f32 / (TABLE - 1) as f32).max(0.02);
            let outgoing = Vec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
            let mut sum = 0.0;
            for i in 0..side {
                for j in 0..side {
                    let u = Vec2::new((i as f32 + 0.5) / side as f32, (j as f32 + 0.5) / side as f32);
                    let half = sample_visible_normal(outgoing, Vec2::splat(alpha), u);
                    let incoming = half * (2.0 * outgoing.dot(half)) - outgoing;
                    if incoming.z > 0.0 {
                        sum += weight(outgoing, half, incoming, alpha);
                    }
                }
            }
            out.push(sum / (side * side) as f32);
        }
    }
    out
}

fn lookup(table: &[f32], cos_out: f32, roughness: f32) -> f32 {
    let at = |r: usize, c: usize| table.get(r.min(TABLE - 1) * TABLE + c.min(TABLE - 1)).copied().unwrap_or(1.0);
    let (fr, fc) = (roughness.clamp(0.0, 1.0) * (TABLE - 1) as f32, cos_out.clamp(0.0, 1.0) * (TABLE - 1) as f32);
    let (r0, c0) = (fr.floor() as usize, fc.floor() as usize);
    let (tr, tc) = (fr - r0 as f32, fc - c0 as f32);
    let top = at(r0, c0) * (1.0 - tc) + at(r0, c0 + 1) * tc;
    let bottom = at(r0 + 1, c0) * (1.0 - tc) + at(r0 + 1, c0 + 1) * tc;
    top * (1.0 - tr) + bottom * tr
}

/// Heitz's sampling of the GGX distribution of visible normals.
pub(crate) fn sample_visible_normal(outgoing: Vec3, alpha: Vec2, u: Vec2) -> Vec3 {
    let stretched = Vec3::new(alpha.x * outgoing.x, alpha.y * outgoing.y, outgoing.z).normalize_or_zero();
    let length2 = stretched.x * stretched.x + stretched.y * stretched.y;
    let t1 = if length2 > 0.0 { Vec3::new(-stretched.y, stretched.x, 0.0) / length2.sqrt() } else { Vec3::X };
    let t2 = stretched.cross(t1);
    let r = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let p1 = r * phi.cos();
    let s = 0.5 * (1.0 + stretched.z);
    let p2 = (1.0 - s) * (1.0 - p1 * p1).max(0.0).sqrt() + s * r * phi.sin();
    let n = t1 * p1 + t2 * p2 + stretched * (1.0 - p1 * p1 - p2 * p2).max(0.0).sqrt();
    Vec3::new(alpha.x * n.x, alpha.y * n.y, n.z.max(1e-6)).normalize_or_zero()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampling::Rng;

    /// Estimates the albedo (reflected share of uniform light) for a direction.
    fn albedo(surface: &Surface, outgoing: Vec3, count: u32) -> Vec3 {
        let mut rng = Rng::for_sample(7, 1, 0);
        let mut sum = Vec3::ZERO;
        for _ in 0..count {
            if let Some(sample) = surface.sample(outgoing, rng.uniform(), rng.next2()) {
                sum += sample.weight;
            }
        }
        sum / count as f32
    }

    #[test]
    fn a_white_surface_never_reflects_more_than_it_gets() {
        for roughness in [0.05, 0.3, 0.5, 1.0] {
            for metallic in [0.0, 1.0] {
                let surface = Surface {
                    sheen: Default::default(),
                    reflectance: Vec3::splat(0.04),
                    base: Vec3::ONE,
                    metallic,
                    roughness,
                    aspect: 1.0,
                    rise: Rise::Schlick,
                };
                for cos in [0.2f32, 0.6, 1.0] {
                    let outgoing = Vec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
                    let a = albedo(&surface, outgoing, 40_000);
                    assert!(a.max_element() <= 1.02, "roughness {roughness} metallic {metallic} cos {cos}: {a}");
                    assert!(a.min_element() >= 0.6, "roughness {roughness} metallic {metallic} cos {cos}: {a}");
                }
            }
        }
    }

    #[test]
    fn sampling_density_matches_eval() {
        // E[eval / pdf] over the sampler equals the sampler's own weight average.
        let surface = Surface {
            sheen: Default::default(),
            reflectance: Vec3::splat(0.04),
            base: Vec3::splat(0.5),
            metallic: 0.3,
            roughness: 0.4,
            aspect: 1.0,
            rise: Rise::Schlick,
        };
        let outgoing = Vec3::new(0.3, 0.1, 0.95).normalize();
        let mut rng = Rng::for_sample(3, 2, 1);
        for _ in 0..1000 {
            if let Some(sample) = surface.sample(outgoing, rng.uniform(), rng.next2()) {
                let direct = surface.eval(outgoing, sample.direction) / surface.pdf(outgoing, sample.direction);
                assert!((direct - sample.weight).abs().max_element() < 1e-3);
            }
        }
    }

    #[test]
    fn brushed_sampling_agrees_with_hemisphere_quadrature() {
        // Integrate density and second moments independently of the sampler.
        // Count rejected lower-hemisphere reflections as zero in both integrals.
        let metal = Surface {
            sheen: Default::default(),
            reflectance: Vec3::splat(0.04),
            base: Vec3::splat(0.75),
            metallic: 1.0,
            roughness: 0.52,
            aspect: 0.48,
            rise: Rise::Schlick,
        };
        let moment = |v: Vec3| Vec3::new(1.0, v.x * v.x, v.y * v.y);
        for outgoing in [Vec3::Z, Vec3::new(0.65, -0.62, 0.44).normalize()] {
            let mut integral = Vec3::ZERO;
            let mut sampled = Vec3::ZERO;
            let mut energy = Vec3::ZERO;
            let mut evaluated = Vec3::ZERO;
            let side = 240;
            for row in 0..side {
                for col in 0..side {
                    let u = (Vec2::new(row as f32, col as f32) + 0.5) / side as f32;
                    let phi = 2.0 * PI * u.y;
                    let r = (1.0 - u.x * u.x).sqrt();
                    let direction = Vec3::new(r * phi.cos(), r * phi.sin(), u.x);
                    integral += moment(direction) * (2.0 * PI * metal.pdf(outgoing, direction));
                    evaluated += metal.eval(outgoing, direction) * (2.0 * PI);
                    // Stratify the diffuse and specular branches separately.
                    let spec = metal.specular_chance(outgoing.z);
                    for (choice, weight) in [(0.0, spec), (0.99, 1.0 - spec)] {
                        if let Some(sample) = metal.sample(outgoing, choice, u) {
                            sampled += moment(sample.direction) * weight;
                            energy += sample.weight * weight;
                        }
                    }
                }
            }
            let n = (side * side) as f32;
            assert!((integral / n).abs_diff_eq(sampled / n, 0.004), "{integral} {sampled}");
            assert!((evaluated / n).abs_diff_eq(energy / n, 0.004), "{evaluated} {energy}");
            assert!((energy / n).max_element() < 1.0);
            if outgoing == Vec3::Z {
                assert!(sampled.y > 3.0 * sampled.z);
            }
        }
    }
}
