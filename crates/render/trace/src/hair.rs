//! How a hair scatters light (Chiang, Bitterli, Tappan and Burley, "A Practical and Controllable
//! Hair and Fur Model for Production Path Tracing", 2016, after Marschner et al., "Light Scattering
//! from Human Hair Fibers", 2003): off the outside, straight through, out again after one reflection
//! inside, and whatever comes out after more of them. Each of these spreads along the hair and
//! around it, and what goes through is absorbed on the way.

use std::f32::consts::{LN_2, PI, TAU};

use glam::{Vec2, Vec3};
use kition_scene_shader::hair::Hair;

use crate::bsdf::luminance;
use crate::glass::fresnel;

/// The ways light takes: off, through, back out, and the rest.
const WAYS: usize = 4;

/// A place on a hair, seen from one direction.
#[derive(Debug, Clone, Copy)]
pub struct Fibre {
    /// Along the hair, towards the viewer across it, and the way that makes them a right-handed
    /// frame.
    along: Vec3,
    towards: Vec3,
    side: Vec3,
    /// What of the light each way sends to the viewer, and how likely [`Fibre::sample`] takes it.
    sent: [Vec3; WAYS],
    chance: [f32; WAYS],
    /// The view's angle to the hair's cross section as each way sees it, for the scales: sine and
    /// cosine.
    leaning: [[f32; 2]; WAYS],
    /// How much each way spreads along the hair (a variance), and the way it turns around it.
    spread: [f32; WAYS],
    turn: [f32; WAYS],
    /// How much they spread around it.
    around: f32,
}

/// How far a highlight spreads along a hair so rough: the variance of the angle.
fn variance(roughness: f32) -> f32 {
    let b = roughness.clamp(0.001, 1.0);
    (0.726 * b + 0.812 * b * b + 3.7 * b.powi(20)).powi(2)
}

/// The same around it, as the scale of a logistic distribution.
fn scale(radial: f32) -> f32 {
    let b = radial.clamp(0.001, 1.0);
    (PI / 8.0).sqrt() * (0.265 * b + 1.194 * b * b + 5.372 * b.powi(22))
}

/// The logarithm of the modified Bessel function of the first kind, order 0.
fn log_bessel(x: f32) -> f32 {
    if x > 12.0 {
        return x + 0.5 * (1.0 / (8.0 * x) - (TAU * x).ln());
    }
    // Its power series: (x/2)^2k over the square of k's factorial.
    let square = 0.25 * x * x;
    let (mut sum, mut term) = (1.0f32, 1.0f32);
    for k in 1..18u8 {
        term *= square / (f32::from(k) * f32::from(k));
        sum += term;
    }
    sum.ln()
}

/// How much light that arrives at one angle leaves at another along the hair (d'Eon et al., "An
/// Energy-Conserving Hair Reflectance Model", 2011): it is mirrored, and spread by `variance`.
fn along_hair([sin_in, cos_in]: [f32; 2], [sin_out, cos_out]: [f32; 2], variance: f32) -> f32 {
    let (a, b) = (cos_in * cos_out / variance, sin_in * sin_out / variance);
    if variance <= 0.1 {
        (log_bessel(a) - b - 1.0 / variance + LN_2 + (0.5 / variance).ln()).exp()
    } else {
        (log_bessel(a) - b).exp() / ((1.0 / variance).sinh() * 2.0 * variance)
    }
}

/// How densely the logistic distribution of `scale`, kept between -π and π, has `x`.
fn logistic(x: f32, scale: f32) -> f32 {
    let e = (-x.abs() / scale).exp();
    e / (scale * (1.0 + e) * (1.0 + e)) / (whole(PI, scale) - whole(-PI, scale))
}

fn whole(x: f32, scale: f32) -> f32 {
    1.0 / (1.0 + (-x / scale).exp())
}

fn draw_logistic(u: f32, scale: f32) -> f32 {
    let (low, high) = (whole(-PI, scale), whole(PI, scale));
    let x = -scale * (1.0 / (low + (high - low) * u).clamp(1e-7, 1.0 - 1e-7) - 1.0).ln();
    x.clamp(-PI, PI)
}

/// An angle between -π and π.
fn wrapped(angle: f32) -> f32 {
    angle - TAU * (angle / TAU).round()
}

impl Fibre {
    /// `hair` at a point whose normal, across it, is `normal`, seen along `outgoing`.
    pub fn new(hair: &Hair, normal: Vec3, outgoing: Vec3) -> Self {
        let along = hair.along;
        let sin = outgoing.dot(along).clamp(-1.0, 1.0);
        let cos = (1.0 - sin * sin).max(0.0).sqrt().max(1e-4);
        // What is left of a way along the hair is the error of taking that away, and lies anywhere.
        let across = |way: Vec3| {
            let left = way - along * way.dot(along);
            let turned = (left.length_squared() > 1e-10).then(|| left.normalize())?;
            (turned - along * turned.dot(along)).try_normalize()
        };
        let towards = across(outgoing).unwrap_or_else(|| along.any_orthonormal_vector());
        let normal = across(normal).unwrap_or(towards);
        // How far from its middle the hair is met, as a share of its radius.
        let offset = along.dot(normal.cross(towards)).clamp(-1.0, 1.0);
        let ior = hair.ior.clamp(1.0, 1e3);
        let outside = offset.asin();
        let first = if ior == 1.0 { 0.0 } else { fresnel(cos * (1.0 - offset * offset).max(0.0).sqrt(), ior) };
        // Bent into the hair: along it, and in the cross section.
        let sin_inside = sin / ior;
        let cos_inside = (1.0 - sin_inside * sin_inside).max(0.0).sqrt().max(1e-4);
        let bent = (offset * cos / (ior * ior - sin * sin).max(1e-6).sqrt()).clamp(-1.0, 1.0);
        let inside = bent.asin();
        let kept = (-hair.absorption * (2.0 * (1.0 - bent * bent).max(0.0).sqrt() / cos_inside)).exp();
        let through = kept * (1.0 - first) * (1.0 - first);
        let back = through * kept * first;
        let rest = back * kept * first / (Vec3::ONE - kept * first).max(Vec3::splat(1e-6));
        let sent = [Vec3::splat(first), through, back, rest];
        let total: f32 = sent.iter().map(|part| luminance(*part)).sum();
        let chance = sent.map(|part| if total > 0.0 { luminance(part) / total } else { 0.25 });
        let leaning = [2.0, -1.0, -4.0, 0.0].map(|times: f32| {
            let (by_sin, by_cos) = (times * hair.tilt).sin_cos();
            [sin * by_cos + cos * by_sin, (cos * by_cos - sin * by_sin).abs()]
        });
        let wide = variance(hair.roughness);
        let sharp = variance(hair.roughness * (1.0 - hair.coat)).max(1e-5);
        let turn = [0.0f32, 1.0, 2.0, 3.0].map(|times| 2.0 * times * inside - 2.0 * outside + times * PI);
        let spread = [sharp, (0.25 * wide).max(1e-5), 4.0 * wide, 4.0 * wide];
        Self { along, towards, side: along.cross(towards), sent, chance, leaning, spread, turn, around: scale(hair.radial) }
    }

    /// What all ways together send to the viewer of light from all around.
    pub fn color(&self) -> Vec3 {
        self.sent.iter().sum()
    }

    /// How densely light from `incoming` takes each way.
    fn shares(&self, incoming: Vec3) -> [f32; WAYS] {
        let sin = incoming.dot(self.along).clamp(-1.0, 1.0);
        let angle = [sin, (1.0 - sin * sin).max(0.0).sqrt()];
        let turned = incoming.dot(self.side).atan2(incoming.dot(self.towards));
        let [a, b, c, d] = self.leaning;
        let [va, vb, vc, vd] = self.spread;
        let [ta, tb, tc, _] = self.turn;
        let around = |turn: f32| logistic(wrapped(turned - turn), self.around);
        [
            along_hair(angle, a, va) * around(ta),
            along_hair(angle, b, vb) * around(tb),
            along_hair(angle, c, vc) * around(tc),
            along_hair(angle, d, vd) / TAU,
        ]
    }

    /// BSDF × cosine for light arriving along `incoming`.
    pub fn eval(&self, incoming: Vec3) -> Vec3 {
        self.shares(incoming).iter().zip(&self.sent).map(|(share, sent)| *sent * *share).sum()
    }

    pub fn pdf(&self, incoming: Vec3) -> f32 {
        self.shares(incoming).iter().zip(&self.chance).map(|(share, chance)| share * chance).sum()
    }

    /// Draws a direction light comes from.
    pub fn sample(&self, choice: f32, u: Vec2, second: f32) -> Vec3 {
        let mut left = choice;
        let mut way = (0.25f32, [0.0f32, 1.0], 0.0f32, true);
        for (number, (((chance, leaning), spread), turn)) in self.chance.iter().zip(self.leaning).zip(self.spread).zip(self.turn).enumerate() {
            way = (spread, leaning, turn, number + 1 < WAYS);
            if left < *chance {
                break;
            }
            left -= chance;
        }
        let (variance, [sin_out, cos_out], turn, bound) = way;
        // The angle along the hair, by the inverse of the spread around the mirrored view.
        let cos = 1.0 + variance * (u.x.max(1e-5) + (1.0 - u.x) * (-2.0 / variance).exp()).ln();
        let away = (1.0 - cos * cos).max(0.0).sqrt() * (TAU * u.y).cos();
        let sin = (away * cos_out - cos * sin_out).clamp(-1.0, 1.0);
        let turned = if bound { turn + draw_logistic(second, self.around) } else { TAU * second };
        let (across, ahead) = turned.sin_cos();
        self.along * sin + (self.towards * ahead + self.side * across) * (1.0 - sin * sin).max(0.0).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hair(absorption: Vec3, roughness: f32, radial: f32) -> Hair {
        Hair { absorption, roughness, radial, coat: 0.0, ior: 1.55, tilt: 0.035, along: Vec3::X }
    }

    /// The normal at a place `offset` of a hair along X that is seen from Z, and the view leaning by
    /// `angle` along it.
    fn seen(offset: f32, angle: f32) -> (Vec3, Vec3) {
        (Vec3::new(0.0, offset, (1.0 - offset * offset).sqrt()), Vec3::new(angle.sin(), 0.0, angle.cos()))
    }

    fn directions() -> impl Iterator<Item = (Vec3, f32)> {
        let (up, round) = (200u16, 400u16);
        let each = 2.0 * TAU / (f32::from(up) * f32::from(round));
        (0..up).flat_map(move |i| {
            let sin = (f32::from(i) + 0.5) / f32::from(up) * 2.0 - 1.0;
            (0..round).map(move |j| {
                let (y, z) = (TAU * f32::from(j) / f32::from(round)).sin_cos();
                let cos = (1.0 - sin * sin).sqrt();
                (Vec3::new(sin, cos * y, cos * z), each)
            })
        })
    }

    #[test]
    fn a_clear_hair_sends_on_all_the_light_it_gets() {
        for (roughness, radial, offset, angle) in [(0.3, 0.3, 0.0, 0.0), (0.2, 0.6, 0.7, 0.5), (0.7, 0.3, -0.9, -0.9)] {
            let (normal, outgoing) = seen(offset, angle);
            let fibre = Fibre::new(&hair(Vec3::ZERO, roughness, radial), normal, outgoing);
            let sent = directions().map(|(from, each)| fibre.eval(from) * each).sum::<Vec3>();
            assert!((sent - Vec3::ONE).abs().max_element() < 0.02, "{roughness} {radial} {offset}: {sent}");
            let whole: f32 = directions().map(|(from, each)| fibre.pdf(from) * each).sum();
            assert!((whole - 1.0).abs() < 0.02, "{whole}");
        }
    }

    #[test]
    fn hairs_at_the_ends_of_what_can_be_set_send_no_more_than_they_get() {
        let limits = |ior: f32, roughness: f32, coat: f32, along: Vec3| Hair { ior, coat, along, ..hair(Vec3::ZERO, roughness, 0.3) };
        // Nearly along the hair, and exactly; the normal likewise.
        let slanted = Vec3::new(0.3, 0.8, -0.52).normalize();
        for along in [Vec3::X, Vec3::Z, slanted] {
            let up = along.any_orthonormal_vector();
            for lean in [0.0f32, 1e-7, 1e-5, 1e-3, 0.5] {
                let outgoing = (along * lean.cos() + up * lean.sin()).normalize();
                for normal in [up, (along + up * 1e-6).normalize(), along] {
                    for (ior, roughness, coat) in [(1.0, 0.3, 0.0), (1.55, 0.0, 0.0), (1.55, 0.3, 1.0), (1000.0, 1.0, 0.0)] {
                        let fibre = Fibre::new(&limits(ior, roughness, coat, along), normal, outgoing);
                        let told = format!("{along} {lean} {normal} {ior} {roughness} {coat}");
                        assert!((fibre.color() - Vec3::ONE).abs().max_element() < 1e-3, "{told}: {}", fibre.color());
                        let axes = [fibre.towards, fibre.side].map(|axis| (axis.length() - 1.0).abs().max(axis.dot(along).abs()));
                        assert!(axes[0].max(axes[1]) < 1e-5 && fibre.towards.dot(fibre.side).abs() < 1e-5, "{told}: {axes:?}");
                        let mut rng = crate::sampling::Rng::for_sample(4, 5, 6);
                        for _ in 0..50 {
                            let from = fibre.sample(rng.uniform(), rng.next2(), rng.uniform());
                            let (light, dense) = (fibre.eval(from), fibre.pdf(from));
                            // What a drawn direction is worth: the light it brings by how often it comes.
                            assert!((from.length() - 1.0).abs() < 1e-3 && light.is_finite() && dense.is_finite(), "{told}: {from} {light} {dense}");
                            assert!(dense <= 0.0 || (light / dense).max_element() < 1.01, "{told}: {light} {dense}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn directions_are_drawn_as_densely_as_it_says() {
        let (normal, outgoing) = seen(0.4, 0.3);
        let fibre = Fibre::new(&hair(Vec3::new(0.2, 0.5, 1.5), 0.35, 0.4), normal, outgoing);
        // The light from above the hair's middle, by drawing and by adding up.
        let above = |from: Vec3| from.dot(Vec3::new(0.3, 0.5, 0.8)) > 0.4;
        let part: f32 = directions().filter(|(from, _)| above(*from)).map(|(from, each)| fibre.pdf(from) * each).sum();
        let mut rng = crate::sampling::Rng::for_sample(1, 2, 3);
        let many = 200_000u32;
        let mut met = 0u32;
        for _ in 0..many {
            let from = fibre.sample(rng.uniform(), rng.next2(), rng.uniform());
            assert!((from.length() - 1.0).abs() < 1e-3);
            met += u32::from(above(from));
        }
        let drawn = met as f32 / many as f32;
        assert!((drawn - part).abs() < 0.01, "{drawn} drawn, {part} said");
    }

    #[test]
    fn a_dark_hair_keeps_its_highlight_and_leans_it_to_the_root() {
        let (normal, outgoing) = seen(0.0, 0.0);
        let dark = Fibre::new(&hair(Vec3::splat(50.0), 0.2, 0.3), normal, outgoing);
        let lit = |angle: f32| dark.eval(Vec3::new(angle.sin(), 0.0, angle.cos())).x;
        assert!(lit(0.0) > 0.0 && dark.color().max_element() < 0.1);
        assert!(lit(-0.07) > lit(0.07), "X goes to the tip");
    }
}
