//! A filtered world for the fast camera. Blur in linear light before
//! display mapping. The pyramid lives on the unturned panorama, so a
//! lookup uses exactly the same direction convention as the background.

use std::f32::consts::PI;

use glam::{Vec2, Vec3};

use super::Environment;

#[derive(Debug)]
pub(super) struct Level {
    width: usize,
    height: usize,
    texels: Vec<Vec3>,
}

impl Environment {
    /// An angular footprint proportional to the square of perceptual
    /// roughness. Interpolate levels continuously as the finish changes.
    pub(crate) fn reflection(&self, direction: Vec3, roughness: f32) -> Vec3 {
        let uv = self.uv(direction);
        let scale = (self.height as f32).min(self.width as f32 * 0.5) / PI;
        let footprint = roughness.clamp(0.0, 1.0).powi(2) * scale;
        if footprint <= 0.0 || !footprint.is_finite() {
            return lookup(self.width, self.height, &self.texels, uv);
        }
        let levels = self.reflections.get_or_init(|| self.build_levels());
        // At level one the tent spans about one input texel. Continue
        // down by powers of two, fading from the sharp image below it.
        let lod = (if footprint < 1.0 { footprint } else { 1.0 + footprint.log2() }).min(levels.len() as f32);
        let lower = lod.floor() as usize;
        let sample = |index: usize| match index.checked_sub(1).and_then(|i| levels.get(i)) {
            Some(level) => lookup(level.width, level.height, &level.texels, uv),
            None => lookup(self.width, self.height, &self.texels, uv),
        };
        let a = sample(lower);
        let blend = lod - lower as f32;
        if blend > 0.0 { a.lerp(sample(lower + 1), blend) } else { a }
    }

    fn build_levels(&self) -> Vec<Level> {
        let mut levels: Vec<Level> = Vec::new();
        loop {
            let (w, h, pixels) = match levels.last() {
                Some(level) => (level.width, level.height, &level.texels),
                None => (self.width, self.height, &self.texels),
            };
            if w == 1 && h == 1 {
                break;
            }
            levels.push(downsample(w, h, pixels));
        }
        levels
    }
}

/// Texel centres on an equirectangular map. Wrap at the meridian and
/// clamp at the poles. Dimensions are positive and capped by Environment.
pub(super) fn lookup(width: usize, height: usize, texels: &[Vec3], uv: Vec2) -> Vec3 {
    let x = uv.x * width as f32 - 0.5;
    let y = (1.0 - uv.y) * height as f32 - 0.5;
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let left = x0.rem_euclid(width as i32) as usize;
    let right = (left + 1) % width;
    let row = |ty: i32| {
        let start = ty.clamp(0, height as i32 - 1) as usize * width;
        let a = texels.get(start + left).copied().unwrap_or_default();
        let b = texels.get(start + right).copied().unwrap_or_default();
        a.lerp(b, fx)
    };
    row(y0).lerp(row(y0 + 1), fy)
}

/// A separable tent. A parallel of latitude is shorter than the equator:
/// take a wider arc in texture coordinates, and give each row its share
/// of solid angle. Rescale centres even for odd or one-pixel dimensions.
fn downsample(w: usize, h: usize, pixels: &[Vec3]) -> Level {
    let (width, height) = (w.div_ceil(2), h.div_ceil(2));
    let (dx, dy) = (w as f32 / width as f32, h as f32 / height as f32);
    let area = |y: usize| (PI * (y as f32 + 0.5) / h as f32).sin();
    let mut horizontal = Vec::with_capacity(width * h);
    for (y, row) in pixels.chunks_exact(w).enumerate() {
        let radius = (dx / area(y)).min(w as f32);
        if radius >= w as f32 {
            let mean = row.iter().copied().sum::<Vec3>() / w as f32;
            horizontal.extend(std::iter::repeat_n(mean, width));
            continue;
        }
        for x in 0..width {
            let centre = (x as f32 + 0.5) * dx - 0.5;
            let mut sum = Vec3::ZERO;
            let mut total = 0.0;
            for i in (centre - radius).ceil() as i32..=(centre + radius).floor() as i32 {
                let weight = (radius - (i as f32 - centre).abs()).max(0.0);
                let column = i.rem_euclid(w as i32) as usize;
                sum += row.get(column).copied().unwrap_or_default() * weight;
                total += weight;
            }
            horizontal.push(sum / total.max(1e-8));
        }
    }
    let mut texels = Vec::with_capacity(width * height);
    for y in 0..height {
        let centre = (y as f32 + 0.5) * dy - 0.5;
        let start = (centre - dy).ceil().max(0.0) as usize;
        let end = ((centre + dy).floor() as usize).min(h - 1);
        let mut row = vec![Vec3::ZERO; width];
        let mut total = 0.0;
        for source in start..=end {
            let weight = (dy - (source as f32 - centre).abs()).max(0.0) * area(source);
            if let Some(line) = horizontal.get(source * width..(source + 1) * width) {
                for (out, pixel) in row.iter_mut().zip(line) {
                    *out += *pixel * weight;
                }
                total += weight;
            }
        }
        texels.extend(row.into_iter().map(|pixel| pixel / total.max(1e-8)));
    }
    Level { width, height, texels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_levels_are_continuous_and_finite_at_the_poles() {
        for (w, h) in [(1, 1), (1, 5), (17, 1), (129, 65)] {
            let pixels = (0..w * h).map(|i| if i % w == 0 { Vec3::splat(3.0) } else { Vec3::ZERO }).collect();
            let env = Environment::new(w, h, pixels, 1.0, 0.0);
            for r in [0.0, 0.1, 0.4, 0.9, 1.0] {
                let a = env.reflection(Vec3::new(-1.0, 1e-6, 0.0), r);
                let b = env.reflection(Vec3::new(-1.0, -1e-6, 0.0), r);
                assert!(a.abs_diff_eq(b, 0.001));
                for n in [Vec3::Z, Vec3::NEG_Z] {
                    assert!(env.reflection(n, r).is_finite());
                }
            }
        }
    }
}
