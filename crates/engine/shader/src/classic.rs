//! The classic pattern of the Noise, Voronoi and Wave textures: the spots and cells that Scene's
//! own first hash put them at. A texture that a file holds without saying its pattern was made with
//! this one and keeps it; new ones take the standard pattern ([`crate::noise`], [`crate::voronoi`]).
//! Only the lattice's hash, the output's scales and the offsets between a texture's noises are of
//! its own: the sums, the features and the waves are the same.

use glam::{Vec2, Vec3};

use crate::noise::{Domain, Fractal, Place, fade, fractal, grad1, grad2, grad3, lerp};
use crate::voronoi::{Cells, Dims};

/// A 32-bit integer mix (Wellons' lowbias32).
const fn mix32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// The hash of a lattice point.
fn hash3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    mix32((x as u32).wrapping_add(mix32((y as u32).wrapping_add(mix32((z as u32).wrapping_add(mix32(seed)))))))
}

/// Three numbers from 0 to 1 for a lattice point.
fn unit3([x, y, z]: [i32; 3], seed: u32) -> Vec3 {
    let unit = |seed: u32| (hash3(x, y, z, seed) >> 8) as f32 / (1u32 << 24) as f32;
    Vec3::new(unit(seed), unit(seed.wrapping_add(1)), unit(seed.wrapping_add(2)))
}

/// Output scales: signed noise from about −1 to 1.
const SCALE_1D: f32 = 0.188;
const SCALE_2D: f32 = 0.66;
const SCALE_3D: f32 = 0.982;

fn snoise1(x: f32) -> f32 {
    let (cell, t) = (x.floor(), x - x.floor());
    let i = cell as i32;
    SCALE_1D * lerp(grad1(hash3(i, 0, 0, 11), t), grad1(hash3(i.wrapping_add(1), 0, 0, 11), t - 1.0), fade(t))
}

fn snoise2(p: Vec2) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (i, j) = (cell.x as i32, cell.y as i32);
    let h = |a: i32, b: i32| hash3(i.wrapping_add(a), j.wrapping_add(b), 0, 12);
    let (u, v) = (fade(t.x), fade(t.y));
    let bottom = lerp(grad2(h(0, 0), t.x, t.y), grad2(h(1, 0), t.x - 1.0, t.y), u);
    let top = lerp(grad2(h(0, 1), t.x, t.y - 1.0), grad2(h(1, 1), t.x - 1.0, t.y - 1.0), u);
    SCALE_2D * lerp(bottom, top, v)
}

fn snoise3(p: Vec3) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (i, j, k) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let (u, v, w) = (fade(t.x), fade(t.y), fade(t.z));
    // `hash3(x, y, z, 13)`, with the parts neighbouring corners share worked out once.
    const SEED: u32 = mix32(13);
    let layer = |c: i32| {
        let depth = mix32((k.wrapping_add(c) as u32).wrapping_add(SEED));
        let row = |b: i32| {
            let along = mix32((j.wrapping_add(b) as u32).wrapping_add(depth));
            let corner = |a: i32| grad3(mix32((i.wrapping_add(a) as u32).wrapping_add(along)), t.x - a as f32, t.y - b as f32, t.z - c as f32);
            lerp(corner(0), corner(1), u)
        };
        lerp(row(0), row(1), v)
    };
    SCALE_3D * lerp(layer(0), layer(1), w)
}

/// Where noise of the classic pattern is taken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Classic(pub Domain);

impl Place for Classic {
    fn snoise(self) -> f32 {
        match self.0 {
            Domain::D1(x) => snoise1(x),
            Domain::D2(p) => snoise2(p),
            Domain::D3(p) => snoise3(p),
        }
    }

    fn scaled(self, factor: f32) -> Self {
        Self(self.0.scaled(factor))
    }

    fn moved(self, offset: Vec3) -> Self {
        Self(self.0.moved(offset))
    }
}

/// Offsets that move the Color output's green and blue (and distortion's three axes) to
/// unrelated noise.
const OFFSETS: [Vec3; 5] = [
    Vec3::new(13.5, 51.25, 7.75),
    Vec3::new(91.5, 3.25, 40.75),
    Vec3::new(27.25, 70.5, 88.5),
    Vec3::new(64.75, 19.5, 5.25),
    Vec3::new(8.5, 36.75, 59.25),
];

/// [`crate::noise::noise_texture`] in the classic pattern.
pub fn noise_texture(p: Domain, kind: &str, f: &Fractal, distortion: f32, normalize: bool, colored: bool) -> (f32, Vec3) {
    let [x, y, z, green, blue] = OFFSETS;
    let p = Classic(p);
    let far = |offset: Vec3| p.moved(offset).snoise();
    let bent = if distortion != 0.0 { p.moved(Vec3::new(far(x), far(y), far(z)) * distortion) } else { p };
    let value = fractal(kind, bent, f, normalize);
    if !colored {
        return (value, Vec3::splat(value));
    }
    let other = |offset: Vec3| fractal(kind, bent.moved(offset), f, normalize);
    (value, Vec3::new(value, other(green), other(blue)))
}

/// The cells of the classic pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassicCells(pub Dims);

impl Cells for ClassicCells {
    fn dims(self) -> Dims {
        self.0
    }

    fn place(self, cell: [i32; 3]) -> Vec3 {
        self.0.flatten(unit3(cell, 101))
    }

    fn color(self, cell: [i32; 3]) -> Vec3 {
        unit3(cell, 202)
    }
}
