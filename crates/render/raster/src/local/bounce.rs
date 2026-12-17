//! One short diffuse bounce at contacts. Use the occlusion picture to
//! locate receivers, then trace into the scene, including outside the camera.
//! Only direct diffuse lighting at the first covered hit can return.

use glam::Vec3;

use super::{Contact, Reflections, origin_bias, satin::Filter};
use crate::{Fragment, Lights, Projector, SurfacePoint};

pub(super) struct Bounce {
    pub(super) filter: Filter,
    distance: f32,
    samples: u32,
    directions: [Vec3; 16],
}

impl Bounce {
    pub(super) fn new(projector: &Projector, samples: u32, distance: f32) -> Option<Self> {
        if !distance.is_finite() || distance <= 0.0 || (projector.width / samples).saturating_mul(projector.height / samples) > 4_194_304 {
            return None;
        }
        // Two opposite azimuths per pixel. Over four rows and columns the
        // squared radius covers sixteen strata of a cosine-weighted hemisphere.
        let directions = std::array::from_fn(|i| {
            let r2 = (i as f32 + 0.5) / 16.0;
            let (y, x) = (((i * 7) % 16) as f32 * std::f32::consts::PI / 16.0).sin_cos();
            Vec3::new(x * r2.sqrt(), y * r2.sqrt(), (1.0 - r2).sqrt())
        });
        Some(Self { filter: Filter::new(projector, samples), distance, samples, directions })
    }
}

impl Reflections {
    pub(crate) fn bounce(&mut self, lights: &Lights, eye: Vec3, primary: Fragment, point: &SurfacePoint, ambient: f32) {
        let Some(bounce) = &mut self.diffuse else { return };
        if !bounce.filter.active() || !primary.normal.is_normalized() {
            return;
        }
        let (x, y) = (primary.x / bounce.samples, primary.y / bounce.samples);
        let mut normal = primary.normal;
        if normal.dot(eye - primary.position) < 0.0 {
            normal = -normal;
        }
        if bounce.filter.share(primary, normal) {
            return;
        }
        let phase = (x & 1) * 8 + (y & 1) * 4 + (x & 2) + ((y & 2) >> 1);
        let Some(&sample) = bounce.directions.get(phase as usize) else { return };
        let (u, v) = normal.any_orthonormal_pair();
        let side = u * sample.x + v * sample.y;
        let up = normal * sample.z;
        let bias = origin_bias(primary.position);
        let origin = primary.position + normal * bias;
        let mut incoming = Vec3::ZERO;
        for direction in [up + side, up - side] {
            let Some(Contact { fragment: hit, point: paint, distance, .. }) =
                self.geometry.nearest(&self.sources, primary, origin, direction, bias, bounce.distance, 1.0)
            else {
                continue;
            };
            let colour = paint.base * (1.0 - paint.metallic);
            if colour.max_element() <= 0.0 {
                continue;
            }
            let facing = if hit.normal.dot(direction) > 0.0 { -hit.normal } else { hit.normal };
            let mut irradiance = Vec3::ZERO;
            for light in &lights.lights {
                let (to_light, power, _) = light.incident(hit.position);
                let cosine = facing.dot(to_light);
                if cosine > 0.0 {
                    let visibility =
                        light.shadow.as_ref().map_or(1.0, |map| map.sample(hit.position, hit.normal, to_light, Some(phase as usize % 4)));
                    irradiance += power * (visibility * cosine);
                }
            }
            // Fade out at the search limit and compress extreme intensities
            // before reconstruction so a single hot sample cannot dominate.
            let radiance = colour * irradiance;
            if radiance.is_finite() {
                let falloff = 1.0 - (distance / bounce.distance).powi(2);
                incoming += radiance * (falloff * falloff / (1.0 + radiance.max_element() * 0.25));
            }
        }
        let contact = ((1.0 - ambient) * 4.0).clamp(0.0, 1.0);
        let albedo = point.base * (1.0 - point.metallic);
        // Average the two directions and return at most half their light.
        bounce.filter.store(primary, normal, albedo * incoming * (0.25 * contact), None);
    }
}
