//! The Gradient, Checker, and Wave textures, and images as an Image Texture reads them.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::Arc;

use glam::{Vec2, Vec3, Vec4};
use kition_scene_model::node_tree::{self, Node, NodeGroup};
use kition_scene_model::{ImageFormat, Scene, parallel};

use crate::classic::Classic;
use crate::noise::{Domain, Fractal, Place, fbm};

/// The Gradient Texture's value at `p`.
pub fn gradient(kind: &str, p: Vec3) -> f32 {
    match kind {
        "quadratic" => p.x.max(0.0).powi(2),
        "easing" => {
            let r = p.x.clamp(0.0, 1.0);
            r * r * (3.0 - 2.0 * r)
        }
        "diagonal" => (p.x + p.y) * 0.5,
        "radial" => p.y.atan2(p.x) / (2.0 * PI) + 0.5,
        "quadraticSphere" => (0.999_999 - p.length()).max(0.0).powi(2),
        "spherical" => (0.999_999 - p.length()).max(0.0),
        _ => p.x,
    }
}

/// The Brick Texture's wall: rows of bricks with mortar between them.
#[derive(Debug, Clone, Copy)]
pub struct Wall {
    pub width: f32,
    pub height: f32,
    pub mortar: f32,
    /// How much of the mortar, from its edge, runs over into the brick.
    pub smooth: f32,
    /// Every `0` rows the bricks are moved along by `1` of their width.
    pub offset: (i32, f32),
    /// Every `0` rows they are `1` times as wide.
    pub squash: (i32, f32),
}

impl Wall {
    /// What is at `p` (already scaled): a number of its own for the brick there, from 0 to 1, and how
    /// much of it is mortar.
    pub fn at(&self, p: Vec3) -> (f32, f32) {
        let row = (p.y / self.height).floor() as i32;
        let every = |rows: i32| rows > 0 && row % rows == 0;
        let width = self.width * if every(self.squash.0) { self.squash.1 } else { 1.0 };
        let along = p.x + if every(self.offset.0) { width * self.offset.1 } else { 0.0 };
        let brick = (along / width).floor() as i32;
        let (x, y) = (along - width * brick as f32, p.y - self.height * row as f32);
        let inside = x.min(y).min((width - x).min(self.height - y));
        let mortar = if inside >= self.mortar {
            0.0
        } else if self.smooth <= 0.0 {
            1.0
        } else {
            let t = ((1.0 - inside / self.mortar) / self.smooth).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        (whole_noise(((row as u32) << 16).wrapping_add(brick as u32 & 0xffff)), mortar)
    }
}

/// The well-known noise of whole numbers, from 0 to 1.
fn whole_noise(n: u32) -> f32 {
    let n = n.wrapping_add(1013) & 0x7fff_ffff;
    let n = (n >> 13) ^ n;
    let mixed = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(60_493).wrapping_add(19_990_303)).wrapping_add(1_376_312_589);
    (mixed & 0x7fff_ffff) as f32 / 2_147_483_648.0
}

/// The Checker Texture: whether `p` (already scaled) is in a square of the first colour.
pub fn checker(p: Vec3) -> bool {
    let q = (p + Vec3::splat(0.000_001)) * 0.999_999;
    let odd = |value: f32| (value.floor() as i64).rem_euclid(2) == 1;
    (odd(q.x) == odd(q.y)) == odd(q.z)
}

/// The Wave Texture's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave<'a> {
    pub kind: &'a str,
    pub bands: &'a str,
    pub rings: &'a str,
    pub profile: &'a str,
    pub distortion: f32,
    pub detail: f32,
    pub detail_scale: f32,
    pub detail_roughness: f32,
    pub phase: f32,
}

/// The Wave Texture's value at `p` (already scaled), its distortion in the classic pattern or the
/// standard one.
pub fn wave(w: &Wave<'_>, p: Vec3, classic: bool) -> f32 {
    if classic { waves(w, p, |p| Classic(Domain::D3(p))) } else { waves(w, p, Domain::D3) }
}

fn waves<P: Place>(w: &Wave<'_>, p: Vec3, place: impl Fn(Vec3) -> P) -> f32 {
    // Scaled so one unit of the texture's scale is about one band.
    let p = (p + Vec3::splat(0.000_001)) * 0.999_999;
    let mut n = if w.kind == "rings" {
        let q = match w.rings {
            "y" => Vec3::new(p.x, 0.0, p.z),
            "z" => Vec3::new(p.x, p.y, 0.0),
            "spherical" => p,
            _ => Vec3::new(0.0, p.y, p.z),
        };
        q.length() * 20.0
    } else {
        match w.bands {
            "y" => p.y * 20.0,
            "z" => p.z * 20.0,
            "diagonal" => (p.x + p.y + p.z) * 10.0,
            _ => p.x * 20.0,
        }
    };
    n += w.phase;
    if w.distortion != 0.0 {
        let fractal = Fractal { detail: w.detail, roughness: w.detail_roughness, lacunarity: 2.0, offset: 0.0, gain: 1.0 };
        n += w.distortion * (fbm(place(p * w.detail_scale), &fractal, true) * 2.0 - 1.0);
    }
    match w.profile {
        "saw" => {
            let n = n / (2.0 * PI);
            n - n.floor()
        }
        "tri" => {
            let n = n / (2.0 * PI);
            ((n + 0.5) - (n + 0.5).floor() - 0.5).abs() * 2.0
        }
        _ => 0.5 + 0.5 * (n - PI / 2.0).sin(),
    }
}

/// HSV or HSL to RGB, and back.
pub fn from_model(mode: &str, [a, b, c]: [f32; 3]) -> [f32; 3] {
    match mode {
        "hsv" => kition_scene_compositor::color::hsv_to_rgb([a, b, c]),
        "hsl" => hsl_to_rgb([a, b, c]),
        _ => [a, b, c],
    }
}

pub fn to_model(mode: &str, rgb: [f32; 3]) -> [f32; 3] {
    match mode {
        "hsv" => kition_scene_compositor::color::rgb_to_hsv(rgb),
        "hsl" => rgb_to_hsl(rgb),
        _ => rgb,
    }
}

fn rgb_to_hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let l = (high + low) * 0.5;
    if high == low {
        return [0.0, 0.0, l];
    }
    let d = high - low;
    let s = if l > 0.5 { d / (2.0 - high - low) } else { d / (high + low) };
    let h = if high == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if high == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn hsl_to_rgb([h, s, l]: [f32; 3]) -> [f32; 3] {
    let channel = |n: f32| {
        let k = (n + h * 12.0).rem_euclid(12.0);
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

/// An image read as linear RGBA (colour images from sRGB), rows from the top.
#[derive(Debug)]
pub struct Picture {
    width: usize,
    height: usize,
    texels: Texels,
}

#[derive(Debug)]
enum Texels {
    /// As a PNG or a JPEG gives them, with the light each value of a colour stands for.
    Bytes(Vec<[u8; 4]>, Box<[f32; 256]>),
    Light(Vec<[f32; 3]>),
}

impl Texels {
    #[inline]
    fn at(&self, index: usize) -> Vec4 {
        match self {
            Self::Bytes(texels, light) => {
                let [r, g, b, a] = texels.get(index).copied().unwrap_or_default();
                let of = |byte: u8| light.get(usize::from(byte)).copied().unwrap_or(0.0);
                Vec4::new(of(r), of(g), of(b), f32::from(a) / 255.0)
            }
            Self::Light(texels) => texels.get(index).map_or(Vec4::ZERO, |[r, g, b]| Vec4::new(*r, *g, *b, 1.0)),
        }
    }
}

/// How an image is read past its edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extension {
    Repeat,
    Extend,
    Clip,
    Mirror,
}

impl Extension {
    pub fn parse(text: &str) -> Self {
        match text {
            "extend" => Self::Extend,
            "clip" => Self::Clip,
            "mirror" => Self::Mirror,
            _ => Self::Repeat,
        }
    }
}

/// How an image is read between its texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Closest,
    /// Four texels each way by the weights of a cubic B-spline: smooth however far it is enlarged,
    /// and a little soft.
    Cubic,
}

impl Interpolation {
    pub fn parse(text: &str) -> Self {
        match text {
            "closest" => Self::Closest,
            "cubic" => Self::Cubic,
            _ => Self::Linear,
        }
    }
}

/// The weights of a uniform cubic B-spline's four texels at `t` between the middle two.
fn spline(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [(1.0 - 3.0 * t + 3.0 * t2 - t3) / 6.0, (4.0 - 6.0 * t2 + 3.0 * t3) / 6.0, (1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3) / 6.0, t3 / 6.0]
}

fn srgb(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// A picture's texels as they are kept.
#[derive(Debug, Clone, Copy)]
pub enum Kept<'a> {
    /// RGBA bytes; the colours are sRGB's when `srgb`.
    Bytes {
        texels: &'a [[u8; 4]],
        srgb: bool,
    },
    Light(&'a [[f32; 3]]),
}

/// How a picture is laid on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    Flat,
    /// It shows everything around, and is looked up by a direction.
    Globe,
    /// It is thrown on from the six sides of a box, each surface from the side it faces.
    Box,
}

impl Projection {
    pub fn parse(text: &str) -> Self {
        match text {
            "equirectangular" => Self::Globe,
            "box" => Self::Box,
            _ => Self::Flat,
        }
    }
}

/// Where `point` is in the pictures thrown on it along X, Y and Z, and how much of each a surface
/// facing `normal` shows. Without `blend` that is the one it faces most. With 1 each counts as the
/// normal's share along it; in between, the more of the way from one to the next is blended.
pub fn on_box(point: Vec3, normal: Vec3, blend: f32) -> [(Vec2, f32); 3] {
    let away = |along: f32, value: f32| if along < 0.0 { 1.0 - value } else { value };
    let places =
        [Vec2::new(away(normal.x, point.y), point.z), Vec2::new(away(-normal.y, point.x), point.z), Vec2::new(away(-normal.z, point.y), point.x)];
    let shares = box_shares(normal.abs() / normal.abs().element_sum().max(1e-20), blend);
    let [x, y, z] = places;
    [(x, shares.x), (y, shares.y), (z, shares.z)]
}

/// How much each of three sides shows where a normal's `parts` along them add to one.
fn box_shares(parts: Vec3, blend: f32) -> Vec3 {
    let blend = blend.clamp(0.0, 1.0);
    // The least part of two at which the smaller still shows.
    let least = 0.5 * (1.0 - blend);
    let (most, few) = (parts.max_element(), parts.min_element());
    let middle = 1.0 - most - few;
    let first = |part: f32| part == most;
    if blend <= 0.0 || middle <= least * (most + middle) {
        // One side alone, the first when several are alike.
        return if first(parts.x) {
            Vec3::X
        } else if first(parts.y) {
            Vec3::Y
        } else {
            Vec3::Z
        };
    }
    let out = if few * (1.0 + least) <= least {
        // Between two: the third does not show.
        let pair = |part: f32| if part == few { 0.0 } else { (part / (most + middle) - least) / blend };
        Vec3::new(pair(parts.x), pair(parts.y), pair(parts.z))
    } else {
        (parts * (1.0 + least) - least) / blend
    };
    out.max(Vec3::ZERO) / out.max(Vec3::ZERO).element_sum().max(1e-20)
}

/// Where a direction is in a picture of everything around, `rows` texels high: from -X at its left
/// side over Y, X and -Y back to there, and from straight down at its bottom to straight up.
pub fn on_globe(direction: Vec3, rows: usize) -> Vec2 {
    let ahead = direction.normalize_or_zero();
    let half = 0.5 / rows.max(1) as f32;
    let up = 0.5 + ahead.z.clamp(-1.0, 1.0).asin() / std::f32::consts::PI;
    // The sides of the picture meet, its top and bottom do not.
    Vec2::new((0.5 - ahead.y.atan2(ahead.x) / std::f32::consts::TAU).rem_euclid(1.0), up.clamp(half, 1.0 - half))
}

impl Picture {
    /// Its width and height.
    pub fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    /// Its texels, row by row from the top.
    pub fn kept(&self) -> Kept<'_> {
        match &self.texels {
            // Half of white is less than half of the light.
            Texels::Bytes(texels, light) => Kept::Bytes { texels, srgb: light.get(128).is_some_and(|half| *half < 0.4) },
            Texels::Light(texels) => Kept::Light(texels),
        }
    }

    /// Decodes a scene image; `srgb` for colour images (high dynamic range images are linear).
    pub fn decode(scene: &Scene, hash: &str, srgb_colors: bool) -> Option<Self> {
        let image = scene.image(hash)?;
        if image.format == ImageFormat::Hdr {
            let (width, height, pixels) = kition_scene_model::hdr::decode(&image.bytes)?;
            return Some(Self { width, height, texels: Texels::Light(pixels) });
        }
        let (width, height, rgba) = kition_scene_model::pixels::decode_rgba8(image)?;
        let mut light = Box::new([0.0; 256]);
        for (byte, light) in (0..=u8::MAX).zip(light.iter_mut()) {
            *light = if srgb_colors { srgb(byte) } else { f32::from(byte) / 255.0 };
        }
        Some(Self { width, height, texels: Texels::Bytes(rgba.as_chunks().0.to_vec(), light) })
    }

    fn texel(&self, x: i64, y: i64, extension: Extension) -> Vec4 {
        let (w, h) = (self.width as i64, self.height as i64);
        let place = |value: i64, size: i64| -> Option<i64> {
            match extension {
                Extension::Repeat => Some(value.rem_euclid(size)),
                Extension::Extend => Some(value.clamp(0, size - 1)),
                Extension::Clip => (0..size).contains(&value).then_some(value),
                Extension::Mirror => {
                    let period = value.rem_euclid(2 * size);
                    Some(if period < size { period } else { 2 * size - 1 - period })
                }
            }
        };
        match (place(x, w), place(y, h)) {
            (Some(x), Some(y)) => self.texels.at((y * w + x) as usize),
            _ => Vec4::ZERO,
        }
    }

    /// The colour at `uv` (V up).
    pub fn sample(&self, uv: Vec2, extension: Extension, interpolation: Interpolation) -> Vec4 {
        if self.width == 0 || self.height == 0 || !uv.is_finite() {
            return Vec4::ZERO;
        }
        let x = uv.x * self.width as f32;
        let y = (1.0 - uv.y) * self.height as f32;
        if interpolation == Interpolation::Closest {
            return self.texel(x.floor() as i64, y.floor() as i64, extension);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        if interpolation == Interpolation::Cubic {
            let across = spline(fx);
            let mut sum = Vec4::ZERO;
            // Away from the edges the texels are where they are.
            let (w, h) = (self.width as i64, self.height as i64);
            if x0 >= 1 && y0 >= 1 && x0 + 2 < w && y0 + 2 < h {
                for (row, down) in (y0 - 1..).zip(spline(fy)) {
                    let first = (row * w + x0 - 1) as usize;
                    for (index, weight) in (first..).zip(across) {
                        sum += self.texels.at(index) * (weight * down);
                    }
                }
                return sum;
            }
            for (row, down) in (-1..).zip(spline(fy)) {
                for (column, weight) in (-1..).zip(across) {
                    sum += self.texel(x0 + column, y0 + row, extension) * (weight * down);
                }
            }
            return sum;
        }
        let top = self.texel(x0, y0, extension).lerp(self.texel(x0 + 1, y0, extension), fx);
        let bottom = self.texel(x0, y0 + 1, extension).lerp(self.texel(x0 + 1, y0 + 1, extension), fx);
        top.lerp(bottom, fy)
    }
}

/// The image an Image Texture node shows, by its hash, and whether its colours are sRGB.
pub(crate) fn shown(node: &Node) -> Option<(&str, bool)> {
    let kind = node_tree::node_kind(&node.kind).filter(|_| node.kind == "imageTexture")?;
    let hash = node.values.get("Image")?.as_str().filter(|hash| !hash.is_empty())?;
    Some((hash, node_tree::setting(node, kind, "colorSpace") != "nonColor"))
}

/// Decoded images by hash and colour space, kept between programs.
#[derive(Debug, Default)]
pub struct Pictures {
    entries: HashMap<(String, bool), Option<Arc<Picture>>>,
}

impl Pictures {
    /// Decodes the pictures the image textures of `groups` show, side by side, for [`Pictures::get`].
    pub fn gather<'a>(&mut self, scene: &Scene, groups: impl Iterator<Item = &'a NodeGroup>) {
        let shown = groups.flat_map(|group| &group.nodes).filter_map(shown);
        let mut wanted: Vec<(String, bool)> =
            shown.map(|(hash, srgb)| (hash.to_owned(), srgb)).filter(|one| !self.entries.contains_key(one)).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let pictures = parallel::map(&wanted, 1, |(hash, srgb)| Picture::decode(scene, hash, *srgb).map(Arc::new));
        self.entries.extend(wanted.into_iter().zip(pictures));
    }

    pub fn get(&mut self, scene: &Scene, hash: &str, srgb_colors: bool) -> Option<Arc<Picture>> {
        self.entries.entry((hash.to_owned(), srgb_colors)).or_insert_with(|| Picture::decode(scene, hash, srgb_colors).map(Arc::new)).clone()
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn hsl_round_trips() {
        for rgb in [[0.2, 0.5, 0.9], [0.9, 0.1, 0.3], [0.4, 0.4, 0.4], [1.0, 0.8, 0.0]] {
            let back = hsl_to_rgb(rgb_to_hsl(rgb));
            for (a, b) in rgb.iter().zip(back) {
                assert!((a - b).abs() < 1e-5, "{rgb:?} {back:?}");
            }
        }
    }

    #[test]
    fn a_cubic_picture_is_smooth_and_alike_at_its_edges() {
        let lit = |x: usize, y: usize| {
            let mut texels = vec![[0.0; 3]; 64];
            texels[y * 8 + x] = [1.0; 3];
            Picture { width: 8, height: 8, texels: Texels::Light(texels) }
        };
        let at = |picture: &Picture, x: f32, y: f32| picture.sample(Vec2::new(x / 8.0, 1.0 - y / 8.0), Extension::Repeat, Interpolation::Cubic).x;
        let middle = lit(3, 4);
        // In the middle of a texel two thirds of it each way, a texel further a sixth, two further nothing.
        for (away, share) in [(0.0, 2.0 / 3.0), (1.0, 1.0 / 6.0), (0.5, 23.0 / 48.0), (2.0, 0.0)] {
            assert!((at(&middle, 3.5 + away, 4.5) - share * 2.0 / 3.0).abs() < 1e-5, "{away}");
        }
        // Over the edges, where texels are looked for on the other side, the same spot.
        let corner = lit(0, 7);
        for (x, y) in [(0.1, 0.2), (-0.7, 0.4), (1.3, -1.6), (-1.2, -0.9)] {
            assert!((at(&middle, 3.5 + x, 4.5 + y) - at(&corner, 0.5 + x, 7.5 + y)).abs() < 1e-5, "{x} {y}");
        }
    }

    #[test]
    fn pictures_extend_clip_and_mirror() {
        let picture = Picture { width: 2, height: 1, texels: Texels::Light(vec![[0.0; 3], [1.0; 3]]) };
        let at = |u: f32, extension| picture.sample(Vec2::new(u, 0.5), extension, Interpolation::Closest).x;
        assert_eq!(at(1.2, Extension::Repeat), 0.0);
        assert_eq!(at(1.2, Extension::Extend), 1.0);
        assert_eq!(at(1.2, Extension::Clip), 0.0);
        assert_eq!(at(1.2, Extension::Mirror), 1.0);
        assert_eq!(at(1.7, Extension::Mirror), 0.0);
    }
}
