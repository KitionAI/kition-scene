//! Surface attachment for procedural hair on a deforming mesh.
use glam::{Mat3, Vec3};

use super::{CHILD_SEED, Strand, strands};
use crate::{Children, Distribution, ParticleSystem, Start, Surface};

/// Use the same edge at both ends so a rigid twist about the normal also
/// turns the fibre. The orthonormal bases discard stretch and shear.
fn frame(surface: &Surface, [a, b, c]: [u32; 3], normal: Vec3) -> Option<Mat3> {
    let p = *surface.positions.get(a as usize)?;
    let q = *surface.positions.get(b as usize)?;
    let r = *surface.positions.get(c as usize)?;
    let n = normal.try_normalize()?;
    let side = n.cross(q - p).try_normalize().or_else(|| n.cross(r - p).try_normalize())?;
    Some(Mat3::from_cols(side.cross(n), side, n))
}

struct Motion {
    from: Start,
    to: Start,
    rotation: Mat3,
}

impl Motion {
    fn new(rest: &Surface, posed: &Surface, (face, u, v): ([u32; 3], f32, f32)) -> Self {
        let from = rest.on_triangle(face, u, v);
        let to = posed.on_triangle(face, u, v);
        let rotation = match (frame(rest, face, from.normal), frame(posed, face, to.normal)) {
            (Some(a), Some(b)) => b * a.transpose(),
            _ => Mat3::IDENTITY,
        };
        Self { from, to, rotation }
    }

    fn carry(&self, strand: &mut Strand) {
        for p in strand {
            *p = self.to.position + self.rotation * (*p - self.from.position);
        }
    }
}

/// Grow guides, choose neighbours and sample clump noise before posing, then
/// transport each strand from its original triangle. Simple children share
/// their guide's frame, interpolated children have their own attachment.
pub fn bound_strands(system: &ParticleSystem, rest: &Surface, posed: &Surface) -> Vec<Strand> {
    if system.use_modifier_stack {
        // Distribute once by rest area. Moving the emitter changes the sampled
        // normal, never which triangle a strand or its neighbours grow from.
        let starts: Vec<_> =
            rest.face_samples(system.distribution, system.count, system.seed).map(|(face, u, v)| posed.on_triangle(face, u, v)).collect();
        let parents: Vec<_> = starts.iter().map(|start| super::straight(*start, system)).collect();
        return super::visible_on(system, posed, &starts, parents, Some(rest));
    }
    let mut result = strands(system, rest);
    let n = system.count as usize;
    let per = system.child_count as usize;
    let guides = if system.show_parents || system.children == Children::None || per == 0 { n } else { 0 };
    let split = guides.min(result.len());
    let (parents, children) = result.split_at_mut(split);
    if !parents.is_empty() || system.children == Children::Simple {
        for (i, sample) in rest.face_samples(system.distribution, system.count, system.seed).enumerate() {
            let motion = Motion::new(rest, posed, sample);
            if let Some(strand) = parents.get_mut(i) {
                motion.carry(strand);
            }
            if system.children == Children::Simple {
                for strand in children.iter_mut().skip(i.saturating_mul(per)).take(per) {
                    motion.carry(strand);
                }
            }
        }
    }
    if system.children == Children::Interpolated && !children.is_empty() {
        let samples = rest.face_samples(Distribution::Random, u32::try_from(children.len()).unwrap_or(u32::MAX), system.seed ^ CHILD_SEED);
        for (strand, sample) in children.iter_mut().zip(samples) {
            Motion::new(rest, posed, sample).carry(strand);
        }
    }
    result
}
