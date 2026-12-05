//! An edge-avoiding À-trous wavelet filter: noise is averaged away across pixels that share a
//! surface (similar normal and colour), never across edges. Light is filtered without the
//! surface colour (demodulated), so textures stay sharp.

use glam::Vec3;

const KERNEL: [f32; 3] = [3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];
/// How far from its neighbourhood's median (a share of it) a pixel is an outlier.
const OUTLIER: f32 = 0.5;

fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Denoises a `width` × `height` picture.
pub fn atrous(colour: &[Vec3], albedo: &[Vec3], normal: &[Vec3], width: u32, height: u32) -> Vec<Vec3> {
    let (w, h) = (width as i64, height as i64);
    let base = |slot: usize| albedo.get(slot).copied().unwrap_or(Vec3::ONE).max(Vec3::splat(0.02));
    let mut light: Vec<Vec3> = colour.iter().enumerate().map(|(slot, c)| *c / base(slot)).collect();
    let mut sigma_colour = 0.6f32;
    for level in 0..4 {
        let step = 1i64 << level;
        // Speckles are single pixels: only the finest level looks for them. At coarser levels a
        // neighbourhood spans more than a thin shadow, whose median is the surface around it.
        let reference = if level == 0 { local_medians(&light, w, h, step) } else { Vec::new() };
        let mut next = light.clone();
        for y in 0..h {
            for x in 0..w {
                let centre = (y * w + x) as usize;
                let (Some(c0), Some(n0), Some(a0)) = (light.get(centre), normal.get(centre), albedo.get(centre)) else { continue };
                // Colours are compared with the pixel's own, except for a pixel far darker or
                // brighter than its neighbourhood's median (a sample's outlier): that is one noise
                // speckle to average away, not an edge to keep, so it is compared with the median.
                // A straight edge's median is the pixel's own side, so edges stay as they were.
                let own = luminance(*c0);
                let median = reference.get(centre).copied().unwrap_or(own);
                let r0 = if (own - median).abs() > OUTLIER * median.max(0.05) { median } else { own };
                let mut sum = Vec3::ZERO;
                let mut weights = 0.0f32;
                for dy in -2i64..=2 {
                    for dx in -2i64..=2 {
                        let (sx, sy) = (x + dx * step, y + dy * step);
                        if sx < 0 || sy < 0 || sx >= w || sy >= h {
                            continue;
                        }
                        let slot = (sy * w + sx) as usize;
                        let (Some(c), Some(n), Some(a)) = (light.get(slot), normal.get(slot), albedo.get(slot)) else { continue };
                        let kernel = KERNEL.get(dx.unsigned_abs() as usize).copied().unwrap_or(0.0)
                            * KERNEL.get(dy.unsigned_abs() as usize).copied().unwrap_or(0.0);
                        let wn = n0.dot(*n).max(0.0).powi(32);
                        let wa = (-(*a0 - *a).length_squared() / 0.02).exp();
                        let wc = (-(r0 - luminance(*c)).abs() / (sigma_colour * r0.max(0.05))).exp();
                        let weight = kernel * wn * wa * wc;
                        sum += *c * weight;
                        weights += weight;
                    }
                }
                if let Some(slot) = next.get_mut(centre) {
                    *slot = if weights > 0.0 { sum / weights } else { *c0 };
                }
            }
        }
        light = next;
        sigma_colour *= 0.6;
    }
    light.iter().enumerate().map(|(slot, l)| *l * base(slot)).collect()
}

/// The median luminance of each pixel and its eight neighbours `step` pixels away (those inside
/// the picture).
fn local_medians(light: &[Vec3], w: i64, h: i64, step: i64) -> Vec<f32> {
    let mut medians = Vec::with_capacity(light.len());
    let mut values: Vec<f32> = Vec::with_capacity(9);
    for y in 0..h {
        for x in 0..w {
            values.clear();
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (sx, sy) = (x + dx * step, y + dy * step);
                    if sx < 0 || sy < 0 || sx >= w || sy >= h {
                        continue;
                    }
                    if let Some(c) = light.get((sy * w + sx) as usize) {
                        values.push(luminance(*c));
                    }
                }
            }
            values.sort_by(f32::total_cmp);
            medians.push(values.get(values.len() / 2).copied().unwrap_or(0.0));
        }
    }
    medians
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lone dark pixel on an even surface is noise: the filter fills it in from its neighbours.
    #[test]
    fn a_lone_dark_speckle_is_averaged_away() {
        let (width, height) = (32u32, 32u32);
        let count = (width * height) as usize;
        let mut colour = vec![Vec3::splat(0.6); count];
        let speckle = (16 * width + 16) as usize;
        colour[speckle] = Vec3::splat(0.02);
        let albedo = vec![Vec3::splat(0.8); count];
        let normal = vec![Vec3::Z; count];
        let out = atrous(&colour, &albedo, &normal, width, height);
        assert!(luminance(out[speckle]) > 0.45, "the speckle stays dark: {}", luminance(out[speckle]));
    }

    /// A shadow's edge on one surface (the same normal and colour) stays sharp.
    #[test]
    fn a_shadow_edge_on_one_surface_stays_sharp() {
        let (width, height) = (32u32, 32u32);
        let count = (width * height) as usize;
        let lit = |slot: usize| (slot as u32 % width) < width / 2;
        let colour: Vec<Vec3> = (0..count).map(|slot| if lit(slot) { Vec3::splat(0.9) } else { Vec3::splat(0.15) }).collect();
        let albedo = vec![Vec3::splat(0.8); count];
        let normal = vec![Vec3::Z; count];
        let out = atrous(&colour, &albedo, &normal, width, height);
        let (a, b) = ((16 * width + 15) as usize, (16 * width + 16) as usize);
        assert!(luminance(out[a]) > 0.8 && luminance(out[b]) < 0.25, "{} {}", luminance(out[a]), luminance(out[b]));
    }

    /// A thin shadow on one surface (a sill's, three pixels high) is not a speckle: it stays.
    #[test]
    fn a_thin_shadow_on_one_surface_stays() {
        let (width, height) = (48u32, 48u32);
        let count = (width * height) as usize;
        let band = |slot: usize| (23..26).contains(&(slot as u32 / width));
        let colour: Vec<Vec3> = (0..count).map(|slot| if band(slot) { Vec3::splat(0.12) } else { Vec3::splat(0.8) }).collect();
        let albedo = vec![Vec3::splat(0.8); count];
        let normal = vec![Vec3::Z; count];
        let out = atrous(&colour, &albedo, &normal, width, height);
        let middle = (24 * width + 24) as usize;
        assert!(luminance(out[middle]) < 0.25, "the band's middle: {}", luminance(out[middle]));
    }

    /// Where the surface turns (another normal), light is not averaged across.
    #[test]
    fn an_edge_between_surfaces_stays_sharp() {
        let (width, height) = (32u32, 32u32);
        let count = (width * height) as usize;
        let left = |slot: usize| (slot as u32 % width) < width / 2;
        let colour: Vec<Vec3> = (0..count).map(|slot| if left(slot) { Vec3::splat(0.9) } else { Vec3::splat(0.1) }).collect();
        let albedo = vec![Vec3::splat(0.8); count];
        let normal: Vec<Vec3> = (0..count).map(|slot| if left(slot) { Vec3::Z } else { Vec3::X }).collect();
        let out = atrous(&colour, &albedo, &normal, width, height);
        let (a, b) = ((16 * width + 15) as usize, (16 * width + 16) as usize);
        assert!(luminance(out[a]) > 0.85 && luminance(out[b]) < 0.15, "{} {}", luminance(out[a]), luminance(out[b]));
    }
}
