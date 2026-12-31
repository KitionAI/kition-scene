//! Filter a single local lighting contribution at a time. Draw
//! one receiver at a time so foreground silhouettes, paint and direct light
//! never become part of the reflection filter.

use glam::{Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::{AlphaMode, parallel};

use crate::{Canvas, Fragment, Projector, Surface};

const MAX_RADIUS: f32 = 16.0;
pub(super) const MAX_PIXELS: usize = 2_097_152;

/// Factor a projected ellipse into a horizontal tent followed by a tilted
/// tent. Their two outer products sum to the desired covariance, including
/// the cross term. Two axis-aligned widths alone lose the grain at 45°.
#[derive(Clone, Copy)]
struct Kernel {
    horizontal: f32,
    second: Vec2,
}

impl Kernel {
    fn round(radius: f32) -> Self {
        Self { horizontal: radius, second: Vec2::Y * radius }
    }

    fn brushed(radius: f32, aspect: f32, direction: Vec2) -> Self {
        let Some(axis) = direction.try_normalize() else { return Self::round(radius) };
        let wide = (radius / aspect).min(MAX_RADIUS);
        let narrow = radius * aspect;
        let difference = wide * wide - narrow * narrow;
        let vertical = (narrow * narrow + difference * axis.y * axis.y).sqrt();
        if vertical <= 1e-6 {
            return Self::round(radius);
        }
        Self { horizontal: wide * narrow / vertical, second: Vec2::new(difference * axis.x * axis.y / vertical, vertical) }
    }
}

struct Pixel {
    slot: usize,
    mask: u16,
    depth: f32,
    normal: Vec3,
    delta: Vec3,
}

/// World-space steps for one pixel at unit eye depth.
#[derive(Clone, Copy)]
struct Footprint {
    eye: Vec3,
    right: Vec3,
    down: Vec3,
}

pub(crate) struct Filter {
    samples: usize,
    width: usize,
    count: usize,
    focal: f32,
    depth: Vec4,
    clip: Mat4,
    footprint: Option<Footprint>,
    radius: f32,
    overflow: bool,
    changed: bool,
    /// The pixels this filter holds: the whole picture's, or one strip's.
    held: std::ops::Range<usize>,
    // Zero is an empty slot. Only touched slots need clearing between meshes.
    lookup: Vec<u32>,
    pixels: Vec<Pixel>,
    horizontal: Vec<Vec3>,
    // Only brushed receivers need additional storage.
    kernels: Vec<Kernel>,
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
            clip: projector.view_projection(),
            footprint: projector.perspective.then(|| {
                let basis = projector.view.inverse();
                let height = (projector.height / samples) as f32;
                Footprint {
                    eye: projector.eye(),
                    right: basis.x_axis.truncate() / focal,
                    down: basis.y_axis.truncate() * (-2.0 / (height * projector.projection.y_axis.y)),
                }
            }),
            radius: 0.0,
            overflow: false,
            changed: false,
            held: 0..count,
            lookup: Vec::new(),
            pixels: Vec::new(),
            horizontal: Vec::new(),
            kernels: Vec::new(),
        }
    }

    /// An empty filter for `rows` rows of the picture from row `first`, counted in samples.
    pub(super) fn strip(&self, first: u32, rows: u32) -> Self {
        let row = |sample: u32| (sample as usize / self.samples).saturating_mul(self.width).min(self.count);
        Self {
            held: row(first)..row(first.saturating_add(rows)),
            lookup: Vec::new(),
            pixels: Vec::new(),
            horizontal: Vec::new(),
            kernels: Vec::new(),
            ..*self
        }
    }

    /// Takes over what a strip stored for the mesh begun in both.
    pub(super) fn join(&mut self, strip: &mut Self) {
        self.changed |= std::mem::take(&mut strip.changed);
        self.overflow |= std::mem::take(&mut strip.overflow);
        if strip.pixels.is_empty() {
            return;
        }
        if self.lookup.is_empty() {
            self.lookup.resize(self.count, 0);
        }
        if !strip.kernels.is_empty() {
            self.kernels.resize(self.pixels.len(), Kernel::round(self.radius));
            self.kernels.append(&mut strip.kernels);
        }
        for pixel in strip.pixels.drain(..) {
            if let Some(id) = pixel.slot.checked_sub(strip.held.start).and_then(|slot| strip.lookup.get_mut(slot)) {
                *id = 0;
            }
            if let Some(id) = self.lookup.get_mut(pixel.slot) {
                *id = self.pixels.len() as u32 + 1;
            }
            self.pixels.push(pixel);
        }
    }

    /// The place of a pixel of the picture among those held.
    fn place(&self, slot: usize) -> Option<usize> {
        slot.checked_sub(self.held.start)
    }

    /// Readies the filter for a mesh over which light is evened out this far, or not at all.
    pub(super) fn begin(&mut self, radius: f32) {
        self.radius = radius;
        self.kernels.clear();
        self.overflow = false;
        self.changed = false;
    }

    /// A varying finish needs its own ray at each sample. A homogeneous
    /// receiver can share one broad reflection across a pixel.
    fn homogeneous(&self, surface: &Surface) -> bool {
        surface.alpha_mode == AlphaMode::Opaque
            && surface.graph.is_none()
            && surface.base_texture.is_none()
            && surface.specular_texture.is_none()
            && surface.emission_texture.is_none()
            && surface.normal_texture.is_none()
            && surface.metallic_roughness_texture.is_none()
            && self.count <= 16_777_216
    }

    /// How far the light that comes back from close by is evened out over a surface.
    pub(super) fn diffuse(&self, surface: &Surface) -> f32 {
        if self.homogeneous(surface) && surface.metallic < 1.0 && surface.base.max_element() > 0.0 { 4.0 } else { 0.0 }
    }

    pub(super) fn active(&self) -> bool {
        self.radius > 0.0 && !self.overflow
    }

    /// How far a reflection is evened out over a surface.
    pub(super) fn reflected(&self, surface: &Surface) -> f32 {
        if !self.homogeneous(surface) || surface.metallic <= super::MIN_METAL || surface.roughness >= super::MAX_ROUGHNESS {
            return 0.0;
        }
        // Approximate a reflection cone at mid-depth. Keep the narrow mirror
        // region sharp and bound work independently of the camera lens.
        let radius = self.focal * (surface.roughness.powi(2) - 0.07_f32.powi(2)) * 0.46;
        if radius > 0.0 { radius.min(MAX_RADIUS) } else { 0.0 }
    }

    /// Stratify the shared ray over a fixed four by four tile. Each column
    /// visits every horizontal quarter, and each row every vertical quarter.
    /// Reproject onto the tangent plane so the first covered camera sample
    /// does not decide which side of a moving reflection wins.
    pub(super) fn ray(&self, fragment: Fragment, normal: Vec3, direction: Vec3) -> (Vec3, Vec3) {
        let original = (fragment.position, direction);
        let Some(step) = &self.footprint else { return original };
        if self.radius < 1.5 || direction.dot(normal) < 0.1 {
            return original;
        }
        let n = self.samples as u32;
        let (x, y) = (fragment.x / n, fragment.y / n);
        let shift = |phase: u32, sample: u32| ((phase & 3) as f32 + 0.5) * 0.25 - ((sample % n) as f32 + 0.5) / n as f32;
        let dx = shift((y & 3) + 2 * (x & 1), fragment.x);
        let dy = shift((x & 3) + 2 * (y & 1), fragment.y);
        let depth = self.depth.dot(fragment.position.extend(1.0));
        let offset = (step.right * dx + step.down * dy) * depth;
        let ray = fragment.position - step.eye + offset;
        let correction = normal.dot(offset) / normal.dot(ray);
        if !correction.is_finite() || correction.abs() > 0.02 {
            return original;
        }
        let position = fragment.position + (offset - ray * correction);
        let reflected = ray.normalize_or_zero().reflect(normal);
        if position.is_finite() && reflected.dot(normal) > 0.0 { (position, reflected) } else { original }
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
        let Some(index) = self.place(slot).and_then(|place| self.lookup.get(place)).and_then(|id| id.checked_sub(1)) else { return false };
        let Some(pixel) = self.pixels.get_mut(index as usize) else { return false };
        let depth = self.depth.dot(fragment.position.extend(1.0));
        if pixel.mask & bit != 0 || pixel.normal.dot(normal) < 0.9998 || (pixel.depth - depth).abs() > 0.005 * depth {
            return false;
        }
        pixel.mask |= bit;
        true
    }

    pub(super) fn store(&mut self, fragment: Fragment, normal: Vec3, delta: Vec3, axes: Option<(Vec3, f32)>) -> bool {
        if self.radius == 0.0 {
            return false;
        }
        self.changed |= delta != Vec3::ZERO;
        let (slot, bit) = self.address(fragment);
        if self.lookup.is_empty() {
            self.lookup.resize(self.held.len(), 0);
        }
        let Some(id) = self.place(slot).and_then(|place| self.lookup.get_mut(place)) else { return false };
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
        if let Some((wide, aspect)) = axes {
            // Differential of the perspective divide in output pixels. The
            // common divisor cancels when normalising the screen direction.
            let d = self.clip * wide.extend(0.0);
            let w = self.width as f32;
            let h = (self.count / self.width) as f32;
            let x = (slot % self.width) as f32 + 0.5;
            let y = (slot / self.width) as f32 + 0.5;
            let direction = Vec2::new(0.5 * w * (d.x + d.w) - x * d.w, 0.5 * h * (d.w - d.y) - y * d.w);
            self.kernels.resize(self.pixels.len(), Kernel::round(self.radius));
            self.kernels.push(Kernel::brushed(self.radius, aspect, direction));
        }
        self.pixels.push(Pixel { slot, mask: bit, depth, normal, delta });
        *id = self.pixels.len() as u32;
        true
    }

    fn neighbour(&self, slot: usize, centre: &Pixel, offset: usize) -> Option<(usize, &Pixel)> {
        let index = self.lookup.get(slot)?.checked_sub(1)? as usize;
        let p = self.pixels.get(index)?;
        if p.mask == 0 || p.normal.dot(centre.normal) < 0.97 || (p.depth - centre.depth).abs() > 0.02 * centre.depth * offset as f32 {
            return None;
        }
        Some((index, p))
    }

    fn gather(&self, index: usize, centre: &Pixel, horizontal: bool, radius: f32) -> Vec3 {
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
            let reach = radius.ceil() as usize;
            let edge = if forward { self.width - 1 - column } else { column };
            let limit = if horizontal { reach.min(edge) } else { reach };
            for offset in 1..=limit {
                let step = offset * stride;
                let slot = if forward { centre.slot.checked_add(step) } else { centre.slot.checked_sub(step) };
                let Some((id, p)) = slot.and_then(|s| self.neighbour(s, centre, offset)) else { break };
                let w = 1.0 - offset as f32 / (1.0 + radius);
                total += value(id, p) * w;
                weight += w;
            }
        }
        total / weight
    }

    /// Advance one pixel on the dominant axis and interpolate on the other.
    /// The nearest cell must belong to this patch at every step, including
    /// when the line crosses the side of the image.
    fn tilted(&self, index: usize, centre: &Pixel, axis: Vec2) -> Vec3 {
        if axis.x.abs() < 1e-5 {
            return self.gather(index, centre, false, axis.y);
        }
        let radius = axis.abs().max_element();
        let step = axis / radius;
        let along_x = step.x.abs() > step.y.abs();
        let column = centre.slot % self.width;
        let row = centre.slot / self.width;
        let mut total = self.horizontal.get(index).copied().unwrap_or(centre.delta);
        let mut weight = 1.0;
        for sign in [-1.0, 1.0] {
            for offset in 1..=radius.ceil() as usize {
                let at = step * (sign * offset as f32);
                let closest = at.round();
                let sample = |shift: Vec2| {
                    let x = column.checked_add_signed(shift.x as isize)?;
                    let y = row.checked_add_signed(shift.y as isize)?;
                    if x >= self.width || y >= self.count / self.width {
                        return None;
                    }
                    let (i, _) = self.neighbour(y * self.width + x, centre, offset)?;
                    self.horizontal.get(i).copied()
                };
                let Some(a) = sample(closest) else { break };
                let (minor, fraction) = if along_x { (Vec2::Y, at.y - closest.y) } else { (Vec2::X, at.x - closest.x) };
                let b = sample(closest + minor * fraction.signum()).unwrap_or(a);
                let w = 1.0 - offset as f32 / (1.0 + radius);
                total += a.lerp(b, fraction.abs()) * w;
                weight += w;
            }
        }
        total / weight
    }

    pub(super) fn finish(&mut self, canvas: &mut Canvas, allow_unfiltered: bool) {
        if self.pixels.is_empty() {
            return;
        }
        if self.changed && (allow_unfiltered || !self.overflow) {
            self.resolve(canvas);
        }
        for p in self.pixels.drain(..) {
            if let Some(id) = self.lookup.get_mut(p.slot) {
                *id = 0;
            }
        }
    }

    /// What `work` makes of every pixel stored, on every core.
    fn each(&self, work: impl Fn(usize, &Pixel) -> Vec3 + Sync + Send) -> Vec<Vec3> {
        let runs = parallel::runs(&self.pixels, 1024, |first, pixels| (first..).zip(pixels).map(|(i, p)| work(i, p)).collect::<Vec<_>>());
        runs.into_iter().flatten().collect()
    }

    fn resolve(&mut self, canvas: &mut Canvas) {
        if !self.overflow {
            self.horizontal = self.each(|i, p| {
                let radius = self.kernels.get(i).map_or(self.radius, |k| k.horizontal);
                self.gather(i, p, true, radius)
            });
        }
        let filtered = self.each(|i, p| {
            if self.overflow || p.mask == 0 {
                p.delta
            } else if let Some(kernel) = self.kernels.get(i) {
                self.tilted(i, p, kernel.second)
            } else {
                self.gather(i, p, false, self.radius)
            }
        });
        let n = self.samples;
        for (p, filtered) in self.pixels.iter().zip(filtered) {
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
