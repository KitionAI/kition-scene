//! Random numbers and the warps that turn them into directions and points.

use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The numbers one sample of a pixel is made from, the same everywhere, so a render is
/// reproducible.
///
/// Every number (or pair) a path asks for is its own dimension: a point of the Sobol sequence,
/// taken in an order shuffled for that pixel and dimension and scrambled for it (Burley,
/// "Practical Hash-based Owen Scrambling", JCGT 2020). The samples of a pixel therefore spread
/// evenly over each choice a path makes, where independent numbers would clump, and a render
/// is less noisy for the same samples.
#[derive(Debug, Clone)]
pub struct Rng {
    /// The pixel's own scramble.
    pixel: u32,
    index: u32,
    dimension: u32,
}

/// What a stretch of a path draws numbers for ([`Rng::turn`]): each has dimensions of its own,
/// so a step that takes more numbers in one sample than in another leaves the rest in line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Finding the next surface, and what volumes on the way do.
    Travel,
    /// Where light goes next.
    Bounce,
    /// Light from surfaces that emit it.
    Emitter,
    /// Light from the world image.
    World,
    /// Wandering under a surface.
    Under,
    /// Light from one of the lights.
    Light(u32),
}

impl Rng {
    /// The numbers of a pixel's sample `index` in a render seeded with `seed`.
    pub fn for_sample(seed: u64, pixel: u64, index: u64) -> Self {
        let mixed = mix(pixel ^ mix(seed));
        Self { pixel: (mixed ^ (mixed >> 32)) as u32, index: index as u32, dimension: 0 }
    }

    /// Goes to the dimensions kept for `purpose` at step `step` of a path.
    pub fn turn(&mut self, step: u32, purpose: Purpose) {
        let place = match purpose {
            Purpose::Travel => 0,
            Purpose::Bounce => 1,
            Purpose::Emitter => 2,
            Purpose::World => 3,
            // The longest of them, so it has a half of the step's dimensions to itself.
            Purpose::Under => 1024,
            Purpose::Light(light) => 4 + light % 1020,
        };
        // Past the camera's own dimensions; 512 apart, as many as a passage through a stack of
        // see-through surfaces takes.
        self.dimension = (step.wrapping_add(1) << 20).wrapping_add(place << 9);
    }

    /// The next dimension's scramble.
    fn next_key(&mut self) -> u32 {
        let key = hash(self.pixel ^ hash(self.dimension));
        self.dimension = self.dimension.wrapping_add(1);
        key
    }

    /// The sample's place in a dimension, its lowest bit first in the order the pixel takes it.
    fn place(&self, key: u32) -> u32 {
        scramble(self.index.reverse_bits(), key).reverse_bits()
    }

    pub fn next_u32(&mut self) -> u32 {
        let key = self.next_key();
        scramble(self.place(key), hash(key ^ 0x9E37_79B9)).reverse_bits()
    }

    /// A number in [0, 1).
    pub fn uniform(&mut self) -> f32 {
        unit(self.next_u32())
    }

    /// Two numbers in [0, 1) that spread evenly over the square together.
    pub fn next2(&mut self) -> Vec2 {
        let key = self.next_key();
        let place = self.place(key);
        let x = scramble(place, hash(key ^ 0x9E37_79B9)).reverse_bits();
        let y = scramble(second_dimension(place), hash(key ^ 0x7F4A_7C15)).reverse_bits();
        Vec2::new(unit(x), unit(y))
    }
}

fn unit(bits: u32) -> f32 {
    (bits >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// The Sobol sequence's second dimension for a place, first digit in the lowest bit: its
/// generator is Pascal's triangle modulo two, which is this butterfly of shifts.
fn second_dimension(mut place: u32) -> u32 {
    place ^= (place >> 16) & 0x0000_FFFF;
    place ^= (place >> 8) & 0x00FF_00FF;
    place ^= (place >> 4) & 0x0F0F_0F0F;
    place ^= (place >> 2) & 0x3333_3333;
    place ^= (place >> 1) & 0x5555_5555;
    place
}

/// Owen's nested scramble of a number whose first digit is its lowest bit (Laine and Karras's
/// hash as Burley gives it: each bit is flipped by the ones below it alone).
fn scramble(mut value: u32, key: u32) -> u32 {
    value = value.wrapping_add(key);
    value ^= value.wrapping_mul(0x6C50_B47C);
    value ^= value.wrapping_mul(0xB82F_1E52);
    value ^= value.wrapping_mul(0xC7AF_E638);
    value ^ value.wrapping_mul(0x8D22_F6E6)
}

/// A 32-bit finaliser: spreads nearby integers far apart.
fn hash(value: u32) -> u32 {
    let mixed = mix(u64::from(value));
    (mixed ^ (mixed >> 32)) as u32
}

/// SplitMix64's finaliser: spreads nearby integers far apart.
pub fn mix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

/// An orthonormal frame around a unit normal.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub tangent: Vec3,
    pub bitangent: Vec3,
    pub normal: Vec3,
}

impl Frame {
    pub fn new(normal: Vec3) -> Self {
        let (tangent, bitangent) = normal.any_orthonormal_pair();
        Self { tangent, bitangent, normal }
    }

    pub fn to_local(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.tangent), v.dot(self.bitangent), v.dot(self.normal))
    }

    pub fn to_world(&self, v: Vec3) -> Vec3 {
        self.tangent * v.x + self.bitangent * v.y + self.normal * v.z
    }
}

/// A cosine-weighted direction on the +Z hemisphere.
pub fn cosine_hemisphere(u: Vec2) -> Vec3 {
    let radius = u.x.sqrt();
    let angle = TAU * u.y;
    Vec3::new(radius * angle.cos(), radius * angle.sin(), (1.0 - u.x).max(0.0).sqrt())
}

/// A uniform direction inside the cone around +Z whose half-angle has cosine `cos_max`.
pub fn uniform_cone(u: Vec2, cos_max: f32) -> Vec3 {
    let cos = 1.0 - u.x * (1.0 - cos_max);
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let angle = TAU * u.y;
    Vec3::new(sin * angle.cos(), sin * angle.sin(), cos)
}

/// The solid-angle density of [`uniform_cone`].
pub fn cone_pdf(cos_max: f32) -> f32 {
    1.0 / (TAU * (1.0 - cos_max)).max(1e-12)
}

/// A point on the unit disk, evenly spread (Shirley and Chiu's concentric mapping).
pub fn concentric_disk(u: Vec2) -> Vec2 {
    let offset = u * 2.0 - Vec2::ONE;
    if offset == Vec2::ZERO {
        return Vec2::ZERO;
    }
    let (radius, theta) = if offset.x.abs() > offset.y.abs() {
        (offset.x, std::f32::consts::FRAC_PI_4 * (offset.y / offset.x))
    } else {
        (offset.y, std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_4 * (offset.x / offset.y))
    };
    Vec2::new(theta.cos(), theta.sin()) * radius
}

/// The power heuristic (β = 2) weight of a strategy with density `a` against one with `b`.
pub fn power_heuristic(a: f32, b: f32) -> f32 {
    let (a2, b2) = (a * a, b * b);
    if a2 + b2 <= 0.0 { 0.0 } else { a2 / (a2 + b2) }
}

/// Cosine-weighted density.
pub fn cosine_pdf(cos: f32) -> f32 {
    cos.max(0.0) / PI
}

/// How far from its pixel's centre, in pixels, a camera sample falls for one uniform number,
/// spread as a Blackman–Harris window `width` pixels wide: samples kept by the pixel they are
/// for and spread like the filter make the filtered picture (Ernst et al., "Filter Importance
/// Sampling", 2006).
pub fn window_offset(u: f32, width: f32) -> f32 {
    const STEPS: usize = 256;
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    // Where the window's area reaches each share, over −0.5 to 0.5.
    let table = TABLE.get_or_init(|| {
        let area = |x: f32| {
            let t = TAU * x;
            0.35875 * x + (0.48829 * t.sin() + 0.14128 / 2.0 * (2.0 * t).sin() + 0.01168 / 3.0 * (3.0 * t).sin()) / TAU
        };
        let (low, high) = (area(-0.5), area(0.5));
        (0..=STEPS)
            .map(|step| {
                let wanted = low + (high - low) * step as f32 / STEPS as f32;
                let (mut a, mut b) = (-0.5f32, 0.5f32);
                for _ in 0..24 {
                    let middle = 0.5 * (a + b);
                    if area(middle) < wanted { a = middle } else { b = middle }
                }
                0.5 * (a + b)
            })
            .collect()
    });
    let at = u.clamp(0.0, 1.0) * STEPS as f32;
    let first = (at as usize).min(STEPS - 1);
    let (a, b) = (table.get(first).copied().unwrap_or(0.0), table.get(first + 1).copied().unwrap_or(0.0));
    (a + (b - a) * (at - first as f32)) * width
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A power of two samples of a pixel put exactly one in every cell of each grid that has as
    /// many cells, whatever its shape.
    #[test]
    fn a_pixels_samples_fill_every_grid_evenly() {
        for (pixel, dimension) in [(0u64, 0u32), (7, 3), (123_456, 9)] {
            let points: Vec<Vec2> = (0..64)
                .map(|index| {
                    let mut rng = Rng::for_sample(11, pixel, index);
                    for _ in 0..dimension {
                        rng.uniform();
                    }
                    rng.next2()
                })
                .collect();
            for split in 0..=6u32 {
                let (columns, rows) = (1u32 << split, 1u32 << (6 - split));
                let mut cells = vec![0u32; 64];
                for p in &points {
                    let cell = (p.y * rows as f32) as usize * columns as usize + (p.x * columns as f32) as usize;
                    cells[cell] += 1;
                }
                assert!(cells.iter().all(|count| *count == 1), "pixel {pixel}: {columns} by {rows}: {cells:?}");
            }
        }
    }

    #[test]
    fn numbers_of_different_pixels_and_dimensions_do_not_follow_each_other() {
        let count = 4096u64;
        let correlation = |pairs: &dyn Fn(u64) -> (f32, f32)| {
            let sum: f32 = (0..count)
                .map(|i| {
                    let (a, b) = pairs(i);
                    (a - 0.5) * (b - 0.5)
                })
                .sum();
            12.0 * sum / count as f32
        };
        let first = |pixel: u64, skip: u32| {
            let mut rng = Rng::for_sample(3, pixel, 5);
            for _ in 0..skip {
                rng.uniform();
            }
            rng.uniform()
        };
        assert!(correlation(&|i| (first(i, 0), first(i + 1, 0))).abs() < 0.06);
        assert!(correlation(&|i| (first(i, 0), first(i, 1))).abs() < 0.06);
        let within = |i: u64| {
            let mut rng = Rng::for_sample(3, 17, i);
            (rng.uniform(), rng.uniform())
        };
        assert!(correlation(&within).abs() < 0.06);
    }

    #[test]
    fn the_window_is_symmetric_and_stays_within_its_width() {
        let mut spread = 0.0;
        for step in 0..1000 {
            let u = (step as f32 + 0.5) / 1000.0;
            let x = window_offset(u, 1.5);
            assert!(x.abs() <= 0.7501 && (x + window_offset(1.0 - u, 1.5)).abs() < 2e-3, "{u}: {x}");
            spread += x * x / 1000.0;
        }
        // The window's own variance, integrated: 0.0239 of its width squared.
        let n = 20_000;
        let (mut area, mut second) = (0.0f64, 0.0f64);
        for i in 0..n {
            let x = (f64::from(i) + 0.5) / f64::from(n) - 0.5;
            let t = std::f64::consts::TAU * x;
            let w = 0.35875 + 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() + 0.01168 * (3.0 * t).cos();
            area += w;
            second += w * x * x;
        }
        assert!((f64::from(spread) - 2.25 * second / area).abs() < 1e-3, "{spread} {}", 2.25 * second / area);
    }
}
