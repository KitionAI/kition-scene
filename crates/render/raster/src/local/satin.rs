//! Filter only the signed change from world to local incident light. Draw
//! one receiver at a time so foreground silhouettes, paint and direct light
//! never become part of the reflection filter.

use glam::{Vec3, Vec4};
use kition_scene_model::AlphaMode;

use crate::{Canvas, Fragment, Projector, Surface};

const MAX_RADIUS: f32 = 16.0;
const MAX_PIXELS: usize = 2_097_152;

struct Pixel {
    slot: usize,
    mask: u16,
    depth: f32,
    normal: Vec3,
    delta: Vec3,
}

pub(crate) struct Filter {
    samples: usize,
    width: usize,
    count: usize,
    focal: f32,
    depth: Vec4,
    radius: f32,
    overflow: bool,
    changed: bool,
    // Zero is an empty slot. Only touched slots need clearing between meshes.
    lookup: Vec<u32>,
    pixels: Vec<Pixel>,
    horizontal: Vec<Vec3>,
}

impl Filter {
    pub(crate) fn new(projector: &Projector, samples: u32) -> Self {
        let width = (projector.width / samples) as usize;
        let count = width.saturating_mul((projector.height / samples) as usize);
        let focal = if projector.perspective { projector.projection.x_axis.x * 0.5 } else { 1.0 } * width as f32;
        Self {
            samples: samples as usize,
            width,
            count,
            focal,
            depth: -projector.view.row(2),
            radius: 0.0,
            overflow: false,
            changed: false,
            lookup: Vec::new(),
            pixels: Vec::new(),
            horizontal: Vec::new(),
        }
    }

    pub(crate) fn begin(&mut self, surface: &Surface) {
        // A varying finish needs its own ray at each sample. A homogeneous
        // receiver can share one broad reflection across a pixel.
        self.radius = 0.0;
        self.overflow = false;
        self.changed = false;
        if surface.metallic <= super::MIN_METAL
            || surface.roughness >= super::MAX_ROUGHNESS
            || surface.alpha_mode != AlphaMode::Opaque
            || surface.base_texture.is_some()
            || surface.normal_texture.is_some()
            || surface.metallic_roughness_texture.is_some()
            || self.count > 16_777_216
        {
            return;
        }
        // Approximate a reflection cone at mid-depth. Keep the narrow mirror
        // region sharp and bound work independently of the camera lens.
        let radius = self.focal * (surface.roughness.powi(2) - 0.07_f32.powi(2)) * 0.46;
        if radius > 0.0 {
            self.radius = radius.min(MAX_RADIUS);
        }
    }

    fn address(&self, fragment: Fragment) -> (usize, u16) {
        let (x, y, n) = (fragment.x as usize, fragment.y as usize, self.samples);
        ((y / n) * self.width + x / n, 1 << ((y % n) * n + x % n))
    }

    /// Reuse only the low-frequency term on the same smooth patch. If another
    /// triangle wins a previously drawn subpixel, its own ray takes precedence.
    pub(super) fn share(&mut self, fragment: Fragment, normal: Vec3) -> bool {
        if self.radius < 1.5 || self.samples == 1 {
            return false;
        }
        let (slot, bit) = self.address(fragment);
        let Some(index) = self.lookup.get(slot).and_then(|id| id.checked_sub(1)) else { return false };
        let Some(pixel) = self.pixels.get_mut(index as usize) else { return false };
        let depth = self.depth.dot(fragment.position.extend(1.0));
        if pixel.mask & bit != 0 || pixel.normal.dot(normal) < 0.9998 || (pixel.depth - depth).abs() > 0.005 * depth {
            return false;
        }
        pixel.mask |= bit;
        true
    }

    pub(super) fn store(&mut self, fragment: Fragment, normal: Vec3, delta: Vec3) -> bool {
        if self.radius == 0.0 {
            return false;
        }
        self.changed |= delta != Vec3::ZERO;
        let (slot, bit) = self.address(fragment);
        if self.lookup.is_empty() {
            self.lookup.resize(self.count, 0);
        }
        let Some(id) = self.lookup.get_mut(slot) else { return false };
        if let Some(index) = id.checked_sub(1) {
            let Some(pixel) = self.pixels.get_mut(index as usize) else { return false };
            if pixel.mask & bit != 0 || pixel.normal.dot(normal) < 0.9998 {
                pixel.mask &= !bit;
                return false;
            }
            let depth = self.depth.dot(fragment.position.extend(1.0));
            if (pixel.depth - depth).abs() > 0.005 * depth {
                return false;
            }
            pixel.mask |= bit;
            pixel.delta += (delta - pixel.delta) / pixel.mask.count_ones() as f32;
            return true;
        }
        if self.pixels.len() >= MAX_PIXELS {
            // Resolve the whole receiver without the spatial filter. Never
            // leave a sharp line where the scratch budget ran out.
            self.overflow = true;
            return false;
        }
        let depth = self.depth.dot(fragment.position.extend(1.0));
        self.pixels.push(Pixel { slot, mask: bit, depth, normal, delta });
        *id = self.pixels.len() as u32;
        true
    }

    fn gather(&self, index: usize, centre: &Pixel, horizontal: bool) -> Vec3 {
        let value = |i: usize, p: &Pixel| {
            if horizontal { p.delta } else { self.horizontal.get(i).copied().unwrap_or(p.delta) }
        };
        let mut total = value(index, centre);
        let mut weight = 1.0;
        let stride = if horizontal { 1 } else { self.width };
        let column = centre.slot % self.width;
        // Walk contiguous surface runs. End at a gap, a crease or a jump in
        // eye depth instead of reaching across it to another part of the mesh.
        for forward in [false, true] {
            let reach = self.radius.ceil() as usize;
            let edge = if forward { self.width - 1 - column } else { column };
            let limit = if horizontal { reach.min(edge) } else { reach };
            for offset in 1..=limit {
                let step = offset * stride;
                let slot = if forward { centre.slot.checked_add(step) } else { centre.slot.checked_sub(step) };
                let Some(id) = slot.and_then(|s| self.lookup.get(s)).and_then(|id| id.checked_sub(1)) else { break };
                let Some(p) = self.pixels.get(id as usize) else { break };
                if p.mask == 0 || p.normal.dot(centre.normal) < 0.97 || (p.depth - centre.depth).abs() > 0.02 * centre.depth * offset as f32 {
                    break;
                }
                let w = 1.0 - offset as f32 / (1.0 + self.radius);
                total += value(id as usize, p) * w;
                weight += w;
            }
        }
        total / weight
    }

    pub(crate) fn finish(&mut self, canvas: &mut Canvas) {
        if self.pixels.is_empty() {
            return;
        }
        if self.changed {
            self.resolve(canvas);
        }
        for p in self.pixels.drain(..) {
            if let Some(id) = self.lookup.get_mut(p.slot) {
                *id = 0;
            }
        }
    }

    fn resolve(&mut self, canvas: &mut Canvas) {
        if !self.overflow {
            self.horizontal.clear();
            for (i, p) in self.pixels.iter().enumerate() {
                let line = self.gather(i, p, true);
                self.horizontal.push(line);
            }
        }
        let n = self.samples;
        for (i, p) in self.pixels.iter().enumerate() {
            if p.mask == 0 {
                continue;
            }
            let filtered = if self.overflow { p.delta } else { self.gather(i, p, false) };
            let start = (p.slot / self.width * canvas.width as usize + p.slot % self.width) * n;
            let mut bits = p.mask;
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let slot = start + (bit / n) * canvas.width as usize + bit % n;
                if let Some([r, g, b, _]) = canvas.color.get_mut(slot) {
                    *r = (*r + filtered.x).max(0.0);
                    *g = (*g + filtered.y).max(0.0);
                    *b = (*b + filtered.z).max(0.0);
                }
            }
        }
    }
}
