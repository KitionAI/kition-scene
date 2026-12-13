//! Fast depth of field. Spread each visible sample over its projected opening, in
//! linear light. A foreground opening can cover sharp detail behind it, but a
//! blurred background cannot wash over an in-focus silhouette. Only the front
//! surface is known, so a revealed surface behind it is an approximation.

use glam::{DVec4, Vec3};
use kition_scene_model::Scene;

use crate::{Canvas, view::CameraView};

/// Bound both the work and the number of scanlines kept at once, even for a
/// nearly open lens focused at the near clip plane.
const LIMIT: i32 = 24;
const SUBDIVISIONS: i32 = 8;
const LEVELS: usize = (LIMIT * SUBDIVISIONS + 1) as usize;

pub(super) struct Lens {
    inverse_focus: f32,
    scale: f32,
    stretch: f32,
    blades: u32,
    turn: f32,
}

impl Lens {
    pub(super) fn new(scene: &Scene, view: &CameraView) -> Option<Self> {
        let camera = &view.camera;
        let dof = &camera.dof;
        if camera.orthographic || !dof.enabled || dof.f_stop <= 0.0 {
            return None;
        }
        let focus = match dof.focus_object.and_then(|id| scene.world_matrix(id).ok()) {
            Some(target) => -view.view.transform_point3(target.w_axis.truncate()).z,
            None => dof.focus_distance,
        };
        // The same projected aperture as a ray through the thin lens. Depth is
        // measured along the optical axis, and the gate includes the sensor fit.
        let width = scene.render.width as f32;
        let aspect = width / scene.render.height.max(1) as f32;
        let focal_pixels = width / (2.0 * camera.frame_half_size(aspect).0);
        let scale = focal_pixels * camera.lens * 0.001 / (2.0 * dof.f_stop);
        if !(focus > 1e-4 && focus.is_finite() && scale > 0.0 && scale.is_finite()) {
            return None;
        }
        Some(Self {
            inverse_focus: focus.recip(),
            scale,
            stretch: if dof.ratio.is_finite() { dof.ratio.clamp(0.01, 100.0) } else { 1.0 },
            blades: dof.blades.min(kition_scene_model::scene::MAX_BLADES),
            turn: if dof.rotation.is_finite() { dof.rotation.to_radians() } else { 0.0 },
        })
    }

    /// Signed major radius in eighths of a pixel. Positive is in front of focus.
    fn radius(&self, depth: f32) -> i32 {
        if depth.is_nan() || depth <= 0.0 {
            return 0;
        }
        let radius = (depth.recip() - self.inverse_focus) * self.scale / self.stretch.min(1.0);
        if radius.abs() < 0.5 { 0 } else { (radius.clamp(-(LIMIT as f32), LIMIT as f32) * SUBDIVISIONS as f32).round() as i32 }
    }

    /// Horizontal extent through an aperture of unit radius. A polygon has a
    /// corner at π / blades + turn, as in the tracing camera.
    fn chord(&self, y: f32) -> Option<(f32, f32)> {
        if y.abs() >= 1.0 {
            return None;
        }
        let edge = (1.0 - y * y).sqrt();
        let (mut left, mut right) = (-edge, edge);
        if self.blades >= 3 {
            let step = std::f32::consts::TAU / self.blades as f32;
            let apothem = (step * 0.5).cos();
            for i in 0..self.blades {
                let (sin, cos) = (self.turn + step * i as f32).sin_cos();
                let bound = apothem - sin * y;
                if cos.abs() < 1e-6 {
                    if bound < 0.0 {
                        return None;
                    }
                } else if cos > 0.0 {
                    right = right.min(bound / cos);
                } else {
                    left = left.max(bound / cos);
                }
            }
        }
        (right > left).then_some((left, right))
    }

    fn footprint(&self, level: i32) -> Vec<Span> {
        let radius = level as f32 / SUBDIVISIONS as f32;
        let rx = radius / self.stretch.max(1.0);
        let ry = radius * self.stretch.min(1.0);
        let rows = ry.ceil() as i32;
        let mut spans: Vec<Span> = Vec::new();
        let mut area = 0.0;
        for dy in -rows..=rows {
            // Sample two heights per pixel and integrate the horizontal coverage.
            // Reflect non-symmetric openings on the opposite side of focus.
            for offset in [-0.25, 0.25] {
                let y = if ry < 0.5 { 0.0 } else { (dy as f32 + offset) / ry };
                if ry < 0.5 && dy != 0 {
                    continue;
                }
                let Some((left, right)) = self.chord(y) else { continue };
                let lo = left * rx + 0.5;
                let hi = right * rx + 0.5;
                let start = lo.floor() as i32;
                let end = hi.ceil() as i32;
                let mut add = |from, to, weight: f32| {
                    if from < to && weight > 0.0 {
                        spans.push(Span { dy, from, to, weight: f64::from(weight) });
                        area += f64::from(weight) * f64::from(to - from);
                    }
                };
                if end - start == 1 {
                    add(start, end, hi - lo);
                } else {
                    add(start, start + 1, start as f32 + 1.0 - lo);
                    add(start + 1, end - 1, 1.0);
                    add(end - 1, end, hi - (end - 1) as f32);
                }
            }
        }
        for span in &mut spans {
            span.weight /= area;
        }
        spans
    }

    pub(super) fn apply(&self, canvas: &mut Canvas) {
        let width = canvas.width as usize;
        let height = canvas.height as usize;
        let reach = canvas.depth.iter().map(|depth| self.radius(*depth).abs()).max().unwrap_or(0);
        if reach == 0 || width == 0 {
            return;
        }
        let reach = (reach as usize).div_ceil(SUBDIVISIONS as usize);
        let ring = reach * 2 + 1;
        let mut buffer = vec![Layers::default(); ring * width];
        let mut openings = Vec::from_iter((0..LEVELS).map(|_| None));
        // A span touches just two endpoints. Summing the row recovers its interior,
        // so work per pixel grows with aperture diameter, not area.
        for y in 0..height + reach {
            if y < height {
                let begin = y * width;
                let Some(row) = canvas.color.get(begin..begin + width) else { return };
                let Some(z) = canvas.depth.get(begin..begin + width) else { return };
                for (x, (&[r, g, b, _], &depth)) in row.iter().zip(z).enumerate() {
                    let radius = self.radius(depth);
                    if radius == 0 {
                        continue;
                    }
                    let near = radius > 0;
                    let Some(slot) = openings.get_mut(radius.unsigned_abs() as usize) else { continue };
                    let spans = slot.get_or_insert_with(|| self.footprint(radius.abs()));
                    let sample = Vec3::new(r, g, b).as_dvec3().extend(1.0);
                    for span in spans.iter() {
                        let (dy, from, to) = if near { (span.dy, span.from, span.to) } else { (-span.dy, 1 - span.to, 1 - span.from) };
                        let dest = y as i32 + dy;
                        if dest < 0 || dest >= height as i32 {
                            continue;
                        }
                        let start = (x as i32 + from).max(0) as usize;
                        let end = (x as i32 + to).max(0) as usize;
                        if start >= width || end <= start {
                            continue;
                        }
                        let index = dest as usize % ring * width;
                        let contribution = sample * span.weight;
                        if let Some(first) = buffer.get_mut(index + start) {
                            *first.layer(near) += contribution;
                        }
                        if end < width
                            && let Some(last) = buffer.get_mut(index + end)
                        {
                            *last.layer(near) -= contribution;
                        }
                    }
                }
            }
            // No subsequent source can reach this row. Reuse its storage.
            let Some(ready) = y.checked_sub(reach) else { continue };
            let begin = ready * width;
            let index = ready % ring * width;
            let Some(row) = canvas.color.get_mut(begin..begin + width) else { return };
            let Some(z) = canvas.depth.get(begin..begin + width) else { return };
            let Some(deltas) = buffer.get_mut(index..index + width) else { return };
            let mut sum = Layers::default();
            for ((pixel, depth), delta) in row.iter_mut().zip(z).zip(deltas) {
                sum.near += delta.near;
                sum.far += delta.far;
                *delta = Layers::default();
                let [r, g, b, alpha] = *pixel;
                let radius = self.radius(*depth);
                let mut color = Vec3::new(r, g, b).as_dvec3();
                if radius != 0 && sum.far.w > 1e-9 {
                    color = sum.far.truncate() / sum.far.w;
                }
                if sum.near.w > 1e-9 {
                    let coverage = if radius > 0 && sum.far.w <= 1e-9 { 1.0 } else { sum.near.w.min(1.0) };
                    color = color.lerp(sum.near.truncate() / sum.near.w, coverage);
                }
                *pixel = color.as_vec3().extend(alpha).to_array();
            }
        }
    }
}

struct Span {
    dy: i32,
    from: i32,
    to: i32,
    weight: f64,
}

/// RGB sums and coverage. Double precision keeps bright highlights from
/// leaving a residual stripe after their span ends.
#[derive(Clone, Copy, Default)]
struct Layers {
    near: DVec4,
    far: DVec4,
}

impl Layers {
    fn layer(&mut self, near: bool) -> &mut DVec4 {
        if near { &mut self.near } else { &mut self.far }
    }
}
