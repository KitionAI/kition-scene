//! Read path-rendered hair. Material slots and vertex group indices in the source start at one.

use kition_scene_model::particles::{Children, Kind, ParticleSystem};
use kition_scene_model::{SceneError, SharedMesh, VertexGroup};

use crate::file::{View, invalid};
use crate::list;

#[derive(Debug, Clone)]
pub struct Coat {
    pub object: usize,
    pub system: ParticleSystem,
    pub material: Option<usize>,
}

// Limit the total generated ribbon geometry, including children, before scene placement.
const MAX_SEGMENTS: u64 = 1_000_000;

#[derive(Default)]
pub struct Coats {
    pub items: Vec<Coat>,
    segments: u64,
}

fn positive(value: Option<f32>, default: f32) -> f32 {
    value.filter(|v| v.is_finite() && *v >= 0.).unwrap_or(default)
}

impl Coats {
    pub fn read(
        &mut self,
        object: View<'_>,
        index: usize,
        mesh: &mut SharedMesh,
        mut material_for: impl FnMut(usize) -> Option<usize>,
    ) -> Result<(), SceneError> {
        let Some(data) = object.follow("data") else { return Ok(()) };
        let mut seen = std::collections::HashSet::new();
        for source in list(object, "particlesystem", 256) {
            if !seen.insert(source.block) {
                break;
            }
            let Some(settings) = source.follow("part") else { continue };
            if settings.int("type") != Some(2) || settings.int("ren_as") != Some(6) {
                continue;
            }
            let name = source.text("name").filter(|name| !name.is_empty()).unwrap_or_else(|| "Hair".into());
            let mut system = ParticleSystem::new(name, Kind::Hair);
            system.count = u32::try_from(settings.int("totpart").unwrap_or(0)).map_err(|_| invalid("invalid strand count"))?;
            if system.count == 0 {
                continue;
            }
            system.seed = source.int("seed").unwrap_or(0) as u32;
            system.segments = settings.int("hair_step").unwrap_or(5).max(1) as u32;
            system.children = match settings.int("childtype") {
                Some(1) => Children::Simple,
                Some(2) => Children::Interpolated,
                _ => Children::None,
            };
            system.child_count = if system.children == Children::None { 0 } else { settings.int("ren_child_nbr").unwrap_or(0).max(0) as u32 };
            system.child_radius = positive(settings.f32("childrad"), system.child_radius);
            system.clump = positive(settings.f32("clumpfac"), 0.).min(1.);
            system.tip_spread = positive(settings.f32("rough_end"), 0.);
            system.tip_shape = positive(settings.f32("rough_end_shape"), 1.).max(0.01);
            system.normal_velocity = positive(settings.f32("normfac"), 1.);
            system.hair_length = system.normal_velocity * ParticleSystem::HAIR_GROWTH_SECONDS;
            system.object_velocity = crate::vector(&settings, "ob_vel", crate::Vec3::ZERO);
            let width = 2. * positive(settings.f32("rad_scale"), 0.01);
            let shape = |name| settings.f32(name).filter(|v| v.is_finite()).unwrap_or(0.).clamp(-1., 1.);
            system.strand_width = positive(settings.f32("rad_root"), 1.) * width;
            system.tip_width = positive(settings.f32("rad_tip"), 0.) * width;
            system.strand_shape = shape("shape");
            system.close_tip = settings.int("shape_flag").is_none_or(|flags| flags & 1 != 0);
            system.use_modifier_stack = settings.int("use_modifier_stack").is_some_and(|v| v != 0);
            system.show_parents = settings.int("draw").is_none_or(|flags| flags & (1 << 8) != 0);
            system.child_length_factor = positive(settings.f32("clength"), 1.).min(1.);
            system.child_length_threshold = positive(settings.f32("clength_thres"), 0.).min(1.);
            system.strand_roughness = positive(settings.f32("rough1"), 0.);
            system.roughness_scale = positive(settings.f32("rough1_size"), 1.).max(1e-6);
            system.clump_shape = shape("clumppow");
            if settings.int("child_flag").is_some_and(|f| f & 1 != 0) {
                system.clump_noise_scale = positive(settings.f32("clump_noise_size"), 0.);
            }
            system.check().map_err(invalid)?;
            self.segments += u64::from(system.count) * (1 + u64::from(system.child_count)) * u64::from(system.segments);
            if self.segments > MAX_SEGMENTS {
                return Err(invalid("too many strand segments"));
            }
            let group = |slot| {
                let number = (source.number_at("vgroup", slot)? as usize).checked_sub(1)?;
                list(data, "vertex_group_names", 10_000).nth(number)?.text("name").filter(|name| !name.is_empty())
            };
            system.density_group = group(0);
            system.length_group = group(2);
            // Some files have group names without any deform layer. They have uniform
            // coverage. A present layer with zero weights remains explicitly empty.
            if let Some(name) = &system.density_group
                && !mesh.groups.iter().any(|group| group.name == *name)
                && mesh.groups.len().saturating_add(1).saturating_mul(mesh.positions.len()) <= crate::rig::MAX_WEIGHTS
            {
                let weights = vec![1.; mesh.positions.len()];
                mesh.groups.push(VertexGroup { name: name.clone(), weights });
            }
            let material = settings.int("omat").and_then(|n| usize::try_from(n).ok()).and_then(|n| n.checked_sub(1)).and_then(&mut material_for);
            self.items.push(Coat { object: index, system, material });
        }
        Ok(())
    }
}
