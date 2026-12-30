//! Gradient noise and its fractal sums, as the Noise and Wave textures use them: Perlin's
//! improved noise (quintic fade, gradients picked by an integer hash of the lattice point) in one,
//! two, and three dimensions, and the fractal sums of "Texturing and Modeling: A Procedural
//! Approach" (fBm, multifractal, ridged and hybrid multifractal, hetero terrain). The lattice
//! hash and the output scales are the ones MaterialX's noise nodes use (Bob Jenkins' lookup3), so
//! a pattern made elsewhere with the same standard noise falls in the same places here.

use glam::{Vec2, Vec3};

/// The last mix of Bob Jenkins' lookup3 hash (public domain).
fn finish(mut a: u32, mut b: u32, mut c: u32) -> u32 {
    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    (c ^ b).wrapping_sub(b.rotate_left(24))
}

/// What the hash of a lattice point with `dimensions` numbers starts from.
const fn start(dimensions: u32) -> u32 {
    0xdead_beef_u32.wrapping_add(dimensions << 2).wrapping_add(13)
}

fn lattice1(i: i32) -> u32 {
    const S: u32 = start(1);
    finish(S.wrapping_add(i as u32), S, S)
}

fn lattice2(i: i32, j: i32) -> u32 {
    const S: u32 = start(2);
    finish(S.wrapping_add(i as u32), S.wrapping_add(j as u32), S)
}

fn lattice3(i: i32, j: i32, k: i32) -> u32 {
    const S: u32 = start(3);
    finish(S.wrapping_add(i as u32), S.wrapping_add(j as u32), S.wrapping_add(k as u32))
}

/// A number from 0 to 1 for one or two numbers, by their bits.
pub fn scatter1(of: &[f32]) -> f32 {
    let base = start(of.len() as u32);
    let word = |index: usize| of.get(index).map_or(base, |value| base.wrapping_add(value.to_bits()));
    finish(word(0), word(1), base) as f32 / u32::MAX as f32
}

/// The factor and the step of the congruential generator in Jarzynski and Olano's hashes.
const FACTOR: i32 = 1_664_525;
const STEP: i32 = 1_013_904_223;

fn stepped(x: i32) -> i32 {
    x.wrapping_mul(FACTOR).wrapping_add(STEP)
}

/// The low 31 bits as a number from 0 to 1.
fn portion(x: i32) -> f32 {
    (x & i32::MAX) as f32 / i32::MAX as f32
}

/// Two numbers from 0 to 1 for a lattice point in the plane ("pcg2d").
pub fn scatter2(x: i32, y: i32) -> Vec2 {
    let (mut x, mut y) = (stepped(x), stepped(y));
    x = x.wrapping_add(y.wrapping_mul(FACTOR));
    y = y.wrapping_add(x.wrapping_mul(FACTOR));
    (x, y) = (x ^ (x >> 16), y ^ (y >> 16));
    x = x.wrapping_add(y.wrapping_mul(FACTOR));
    y = y.wrapping_add(x.wrapping_mul(FACTOR));
    Vec2::new(portion(x), portion(y))
}

/// Three numbers from 0 to 1 for a lattice point in space ("pcg3d").
pub fn scatter3(x: i32, y: i32, z: i32) -> Vec3 {
    let (mut x, mut y, mut z) = (stepped(x), stepped(y), stepped(z));
    x = x.wrapping_add(y.wrapping_mul(z));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    (x, y, z) = (x ^ (x >> 16), y ^ (y >> 16), z ^ (z >> 16));
    x = x.wrapping_add(y.wrapping_mul(z));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    Vec3::new(portion(x), portion(y), portion(z))
}

pub(crate) fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn grad3(hash: u32, x: f32, y: f32, z: f32) -> f32 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

pub(crate) fn grad2(hash: u32, x: f32, y: f32) -> f32 {
    let h = hash & 7;
    let (u, v) = if h < 4 { (x, y) } else { (y, x) };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { 2.0 * v } else { -2.0 * v })
}

pub(crate) fn grad1(hash: u32, x: f32) -> f32 {
    let h = hash & 15;
    let g = 1.0 + (h & 7) as f32;
    if h & 8 == 0 { g * x } else { -g * x }
}

/// Output scales: signed noise from about −1 to 1.
const SCALE_1D: f32 = 0.25;
const SCALE_2D: f32 = 0.6616;
const SCALE_3D: f32 = 0.982;

/// Signed noise of a number, about −1 to 1.
pub fn snoise1(x: f32) -> f32 {
    let (cell, t) = (x.floor(), x - x.floor());
    let i = cell as i32;
    SCALE_1D * lerp(grad1(lattice1(i), t), grad1(lattice1(i.wrapping_add(1)), t - 1.0), fade(t))
}

/// Signed noise of a point in the plane, about −1 to 1.
pub fn snoise2(p: Vec2) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (i, j) = (cell.x as i32, cell.y as i32);
    let h = |a: i32, b: i32| lattice2(i.wrapping_add(a), j.wrapping_add(b));
    let (u, v) = (fade(t.x), fade(t.y));
    let bottom = lerp(grad2(h(0, 0), t.x, t.y), grad2(h(1, 0), t.x - 1.0, t.y), u);
    let top = lerp(grad2(h(0, 1), t.x, t.y - 1.0), grad2(h(1, 1), t.x - 1.0, t.y - 1.0), u);
    SCALE_2D * lerp(bottom, top, v)
}

/// Signed noise of a point in space, about −1 to 1.
pub fn snoise3(p: Vec3) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (i, j, k) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let (u, v, w) = (fade(t.x), fade(t.y), fade(t.z));
    let layer = |c: i32| {
        let row = |b: i32| {
            let corner =
                |a: i32| grad3(lattice3(i.wrapping_add(a), j.wrapping_add(b), k.wrapping_add(c)), t.x - a as f32, t.y - b as f32, t.z - c as f32);
            lerp(corner(0), corner(1), u)
        };
        lerp(row(0), row(1), v)
    };
    SCALE_3D * lerp(layer(0), layer(1), w)
}

/// Where noise is taken: a number, a point in the plane, or one in space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Domain {
    D1(f32),
    D2(Vec2),
    D3(Vec3),
}

impl Domain {
    /// The domain `dimensions` ("1d", "2d", "3d") takes from a vector.
    pub fn of(dimensions: &str, p: Vec3) -> Self {
        match dimensions {
            "1d" => Self::D1(p.x),
            "2d" => Self::D2(p.truncate()),
            _ => Self::D3(p),
        }
    }
}

/// Somewhere a fractal sum takes its octaves: a [`Domain`] in the standard pattern, or
/// [`crate::classic::Classic`].
pub trait Place: Copy {
    /// Signed noise there, about −1 to 1.
    fn snoise(self) -> f32;

    fn scaled(self, factor: f32) -> Self;

    /// The point moved by `offset` (only the components it has).
    fn moved(self, offset: Vec3) -> Self;
}

impl Place for Domain {
    fn snoise(self) -> f32 {
        match self {
            Self::D1(x) => snoise1(x),
            Self::D2(p) => snoise2(p),
            Self::D3(p) => snoise3(p),
        }
    }

    fn scaled(self, factor: f32) -> Self {
        match self {
            Self::D1(x) => Self::D1(x * factor),
            Self::D2(p) => Self::D2(p * factor),
            Self::D3(p) => Self::D3(p * factor),
        }
    }

    fn moved(self, offset: Vec3) -> Self {
        match self {
            Self::D1(x) => Self::D1(x + offset.x),
            Self::D2(p) => Self::D2(p + offset.truncate()),
            Self::D3(p) => Self::D3(p + offset),
        }
    }
}

/// The fractal sums' settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fractal {
    /// Octaves past the first; a fraction blends the last one in.
    pub detail: f32,
    /// How much each octave keeps of the one before.
    pub roughness: f32,
    /// How much finer each octave is.
    pub lacunarity: f32,
    pub offset: f32,
    pub gain: f32,
}

/// fBm: octaves summed, from 0 to 1 around 0.5 when `normalize` (else signed).
pub fn fbm(p: impl Place, f: &Fractal, normalize: bool) -> f32 {
    let detail = f.detail.clamp(0.0, 15.0);
    let (mut scale, mut amplitude, mut most, mut sum) = (1.0f32, 1.0f32, 0.0f32, 0.0f32);
    for _ in 0..=detail.floor() as u32 {
        sum += p.scaled(scale).snoise() * amplitude;
        most += amplitude;
        amplitude *= f.roughness.clamp(0.0, 1.0);
        scale *= f.lacunarity;
    }
    let rest = detail - detail.floor();
    let finish = |sum: f32, most: f32| if normalize { 0.5 * sum / most.max(1e-12) + 0.5 } else { sum };
    if rest > 0.0 {
        let last = sum + p.scaled(scale).snoise() * amplitude;
        lerp(finish(sum, most), finish(last, most + amplitude), rest)
    } else {
        finish(sum, most)
    }
}

/// Multifractal: octaves multiplied.
pub fn multifractal(p: impl Place, f: &Fractal) -> f32 {
    let detail = f.detail.clamp(0.0, 15.0);
    let (mut value, mut power, mut scale) = (1.0f32, 1.0f32, 1.0f32);
    for _ in 0..=detail.floor() as u32 {
        value *= power * p.scaled(scale).snoise() + 1.0;
        power *= f.roughness;
        scale *= f.lacunarity;
    }
    let rest = detail - detail.floor();
    if rest > 0.0 {
        value *= rest * power * p.scaled(scale).snoise() + 1.0;
    }
    value
}

/// Hetero terrain: octaves scaled by the height so far.
pub fn hetero_terrain(p: impl Place, f: &Fractal) -> f32 {
    let detail = f.detail.clamp(0.0, 15.0);
    let mut value = f.offset + p.snoise();
    let (mut power, mut scale) = (f.roughness, f.lacunarity);
    for _ in 1..=detail.floor() as u32 {
        value += (p.scaled(scale).snoise() + f.offset) * power * value;
        power *= f.roughness;
        scale *= f.lacunarity;
    }
    let rest = detail - detail.floor();
    if rest > 0.0 {
        value += rest * (p.scaled(scale).snoise() + f.offset) * power * value;
    }
    value
}

/// Hybrid multifractal: octaves weighted by the ones before.
pub fn hybrid_multifractal(p: impl Place, f: &Fractal) -> f32 {
    let detail = f.detail.clamp(0.0, 15.0);
    let (mut value, mut weight, mut power, mut scale) = (0.0f32, 1.0f32, 1.0f32, 1.0f32);
    let octaves = detail.floor() as u32;
    for _ in 0..=octaves {
        if weight <= 0.001 {
            break;
        }
        weight = weight.min(1.0);
        let signal = (p.scaled(scale).snoise() + f.offset) * power;
        power *= f.roughness;
        value += weight * signal;
        weight *= f.gain * signal;
        scale *= f.lacunarity;
    }
    let rest = detail - detail.floor();
    if rest > 0.0 && weight > 0.001 {
        weight = weight.min(1.0);
        value += rest * weight * (p.scaled(scale).snoise() + f.offset) * power;
    }
    value
}

/// Ridged multifractal: sharp ridges where the noise crosses zero.
pub fn ridged_multifractal(p: impl Place, f: &Fractal) -> f32 {
    let detail = f.detail.clamp(0.0, 15.0);
    let mut signal = (f.offset - p.snoise().abs()).powi(2);
    let mut value = signal;
    let (mut power, mut scale) = (f.roughness, f.lacunarity);
    for _ in 1..=detail.floor() as u32 {
        let weight = (signal * f.gain).clamp(0.0, 1.0);
        signal = (f.offset - p.scaled(scale).snoise().abs()).powi(2) * weight;
        value += signal * power;
        power *= f.roughness;
        scale *= f.lacunarity;
    }
    value
}

/// The fractal sum `kind` names.
pub fn fractal(kind: &str, p: impl Place, f: &Fractal, normalize: bool) -> f32 {
    match kind {
        "multifractal" => multifractal(p, f),
        "ridgedMultifractal" => ridged_multifractal(p, f),
        "hybridMultifractal" => hybrid_multifractal(p, f),
        "heteroTerrain" => hetero_terrain(p, f),
        _ => fbm(p, f, normalize),
    }
}

/// How far apart the noises are that make a distortion's axes and the Color output's green and
/// blue, measured from reference values: the axes take the first ones, one each, and the two
/// colours those that follow.
const APART: [Vec3; 5] = [
    Vec3::new(186.031_28, 114.955_956, 154.447_51),
    Vec3::new(199.84, 162.292_6, 154.048_23),
    Vec3::new(111.633_84, 157.369_38, 199.088_1),
    Vec3::new(165.445_28, 162.768_22, 193.408_42),
    Vec3::new(155.580_92, 177.154_63, 138.140_03),
];

/// The same for the noise of a number.
const APART_1D: [Vec3; 3] = [Vec3::new(158.242_58, 0.0, 0.0), Vec3::new(114.836_05, 0.0, 0.0), Vec3::new(188.488_7, 0.0, 0.0)];

/// The Noise Texture: its factor and colour at `p` (already scaled). The colour's green and blue
/// are two more noises: without `colored` they are left at the factor.
pub fn noise_texture(p: Domain, kind: &str, f: &Fractal, distortion: f32, normalize: bool, colored: bool) -> (f32, Vec3) {
    let apart: &[Vec3] = if matches!(p, Domain::D1(_)) { &APART_1D } else { &APART };
    let axes = match p {
        Domain::D1(_) => 1,
        Domain::D2(_) => 2,
        Domain::D3(_) => 3,
    };
    let far = |index: usize| p.moved(apart.get(index).copied().unwrap_or(Vec3::ZERO)).snoise();
    let bent = if distortion != 0.0 { p.moved(Vec3::new(far(0), far(1), if axes > 2 { far(2) } else { 0.0 }) * distortion) } else { p };
    let value = fractal(kind, bent, f, normalize);
    if !colored {
        return (value, Vec3::splat(value));
    }
    let other = |index: usize| fractal(kind, bent.moved(apart.get(index).copied().unwrap_or(Vec3::ZERO)), f, normalize);
    (value, Vec3::new(value, other(axes), other(axes + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_zero_on_the_lattice_and_continuous() {
        assert_eq!(snoise3(Vec3::new(3.0, -2.0, 5.0)), 0.0);
        assert_eq!(snoise2(Vec2::new(-4.0, 1.0)), 0.0);
        let p = Vec3::new(0.3, 1.7, -2.2);
        let step = Vec3::splat(1e-4);
        assert!((snoise3(p) - snoise3(p + step)).abs() < 1e-3);
        let values: Vec<f32> = (0..2000).map(|index| snoise3(Vec3::new(index as f32 * 0.37, index as f32 * 0.13, 0.5))).collect();
        assert!(values.iter().all(|value| value.abs() <= 1.2));
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!(mean.abs() < 0.05, "{mean}");
    }

    #[test]
    fn normalized_fbm_sits_around_a_half() {
        let f = Fractal { detail: 2.5, roughness: 0.5, lacunarity: 2.0, offset: 0.0, gain: 1.0 };
        let values: Vec<f32> = (0..2000).map(|index| fbm(Domain::D3(Vec3::new(index as f32 * 0.31, 0.7, index as f32 * 0.11)), &f, true)).collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!((mean - 0.5).abs() < 0.03, "{mean}");
        assert!(values.iter().all(|value| (-0.1..=1.1).contains(value)));
    }
}
