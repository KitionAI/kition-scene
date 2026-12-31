//! Surfaces: what a shader group gives a point. A closure is a weighted sum of scattering lobes
//! (the Principled BSDF's layers, diffuse, glossy, and glass) with light it sends out and light it
//! lets straight through; Mix Shader blends two, Add Shader sums them. The tracer scatters light
//! off every lobe; the fast camera draws one representative surface ([`Closure::flatten`]).

use glam::Vec3;

use crate::Brush;

/// The Principled BSDF's inputs at a point. Normals and tangents are in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Principled {
    pub base: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    pub ior: f32,
    pub normal: Vec3,
    pub subsurface: f32,
    pub subsurface_radius: Vec3,
    pub subsurface_scale: f32,
    pub specular_level: f32,
    pub specular_tint: Vec3,
    pub anisotropic: f32,
    pub anisotropic_rotation: f32,
    pub tangent: Vec3,
    pub transmission: f32,
    pub coat: f32,
    pub coat_roughness: f32,
    pub coat_ior: f32,
    pub coat_tint: Vec3,
    pub coat_normal: Vec3,
    pub sheen: f32,
    pub sheen_roughness: f32,
    pub sheen_tint: Vec3,
}

impl Principled {
    /// The dielectric reflectance at normal incidence: the IOR's, scaled by twice the specular
    /// level and tinted by the specular tint.
    pub fn f0(&self) -> Vec3 {
        (self.specular_tint * normal_reflectance(self.ior) * (2.0 * self.specular_level).max(0.0)).min(Vec3::ONE)
    }
}

/// The reflectance at normal incidence of a dielectric with index of refraction `ior` in air (1.5 for a value that is none).
pub fn normal_reflectance(ior: f32) -> f32 {
    let ior = if ior.is_finite() && ior > 0.0 { ior } else { 1.5 };
    ((ior - 1.0) / (ior + 1.0)).powi(2)
}

/// How much a surface reflects at a grazing angle: all of it, except that the dielectric part's
/// reflection fades out as its `reflectance` goes below 2% (no real dielectric is under that, so
/// such a surface has its specular part turned down).
pub fn grazing_reflectance(reflectance: Vec3, metallic: f32) -> f32 {
    let dielectric = (50.0 * reflectance.max_element()).clamp(0.0, 1.0);
    dielectric + (1.0 - dielectric) * metallic.clamp(0.0, 1.0)
}

/// One scattering lobe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lobe {
    Principled(Principled),
    /// Lambertian (Oren–Nayar's roughness is not modelled).
    Diffuse {
        color: Vec3,
        roughness: f32,
        normal: Vec3,
    },
    /// A metal-like GGX reflection tinted by `color`.
    Glossy {
        color: Vec3,
        roughness: f32,
        anisotropy: f32,
        rotation: f32,
        normal: Vec3,
        tangent: Vec3,
    },
    /// A smooth or rough dielectric that reflects and refracts.
    Glass {
        color: Vec3,
        roughness: f32,
        ior: f32,
        normal: Vec3,
    },
    /// Light that comes out evenly on the other side (paper, a leaf, a lampshade).
    Translucent {
        color: Vec3,
        normal: Vec3,
    },
    /// Light that goes in, wanders, and comes out nearby (wax, skin, marble); `radius` is how
    /// far each channel goes on average, in metres.
    Subsurface {
        color: Vec3,
        radius: Vec3,
        normal: Vec3,
    },
    /// A hair: light goes around it, through it, and back out of it.
    Hair(crate::hair::Hair),
    /// A layer of fibres alone.
    Sheen {
        color: Vec3,
        roughness: f32,
        normal: Vec3,
    },
}

/// How a volume scatters light around the direction it was going.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Henyey–Greenstein with anisotropy `g` (−1 back, 0 even, 1 forward).
    HenyeyGreenstein(f32),
    /// Rayleigh: (1 + cos²θ) shaped, as small particles scatter.
    Rayleigh,
}

/// One part of a volume: per metre, how much light it absorbs and scatters (per channel), and
/// how it scatters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeLobe {
    pub absorption: Vec3,
    pub scattering: Vec3,
    pub phase: Phase,
}

/// A surface or a volume: lobes with their weights, light sent out, and light let through.
/// Volume nodes give `volume` lobes, and their light (per metre) is `emission`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Closure {
    pub lobes: Vec<(f32, Lobe)>,
    pub emission: Vec3,
    /// What passes straight through (Transparent BSDF, the Principled BSDF's alpha).
    pub transparent: Vec3,
    pub volume: Vec<VolumeLobe>,
}

/// Both closures together (the Add Shader node).
impl std::ops::Add for Closure {
    type Output = Self;

    fn add(mut self, other: Self) -> Self {
        self.lobes.extend(other.lobes);
        self.volume.extend(other.volume);
        self.emission += other.emission;
        self.transparent += other.transparent;
        self
    }
}

impl Closure {
    pub fn lobe(lobe: Lobe) -> Self {
        Self { lobes: vec![(1.0, lobe)], ..Self::default() }
    }

    /// The closure scaled by `factor`.
    pub fn scaled(mut self, factor: f32) -> Self {
        for (weight, _) in &mut self.lobes {
            *weight *= factor;
        }
        self.emission *= factor;
        self.transparent *= factor;
        self.lobes.retain(|(weight, _)| *weight > 0.0);
        let factor = factor.max(0.0);
        for lobe in &mut self.volume {
            lobe.absorption *= factor;
            lobe.scattering *= factor;
        }
        self.volume.retain(|lobe| lobe.absorption.max_element() > 0.0 || lobe.scattering.max_element() > 0.0);
        self
    }

    /// How much of the surface is there: one less what passes straight through.
    pub fn coverage(&self) -> f32 {
        (1.0 - (self.transparent.x + self.transparent.y + self.transparent.z) / 3.0).clamp(0.0, 1.0)
    }

    /// One principled surface that stands for the lobes (their weighted average), for renderers
    /// that draw one. Its colour and light are those of the part that is there: `alpha` says how
    /// much that is, and the renderer covers the pixel by it.
    pub fn flatten(&self) -> Flat {
        let total: f32 = self.lobes.iter().map(|(weight, _)| *weight).sum();
        let alpha = self.coverage();
        let there = if alpha > 0.0 { alpha } else { 1.0 };
        let mut flat = Flat { emission: self.emission / there, alpha, ..Flat::default() };
        if total <= 0.0 {
            flat.base = Vec3::ZERO;
            flat.reflectance = Vec3::ZERO;
            return flat;
        }
        let (mut base, mut metallic, mut roughness, mut transmission, mut ior, mut normal) = (Vec3::ZERO, 0.0, 0.0, 0.0, 0.0, Vec3::ZERO);
        let mut reflectance = Vec3::ZERO;
        let mut behind = 0.0;
        for (weight, lobe) in &self.lobes {
            let share = weight / total;
            if let Lobe::Translucent { color, .. } = lobe {
                behind += color.element_sum() * share;
            }
            let (b, m, r, t, i, n, f) = match lobe {
                Lobe::Principled(p) => (p.base, p.metallic, p.roughness, p.transmission, p.ior, p.normal, p.f0()),
                Lobe::Diffuse { color, normal, .. } => (*color, 0.0, 1.0, 0.0, 1.5, *normal, Vec3::ZERO),
                Lobe::Glossy { color, roughness, normal, .. } => (*color, 1.0, *roughness, 0.0, 1.5, *normal, Vec3::ZERO),
                Lobe::Glass { color, roughness, ior, normal } => (*color, 0.0, *roughness, 1.0, *ior, *normal, Vec3::splat(normal_reflectance(*ior))),
                Lobe::Translucent { color, normal } | Lobe::Subsurface { color, normal, .. } | Lobe::Sheen { color, normal, .. } => {
                    (*color, 0.0, 1.0, 0.0, 1.5, *normal, Vec3::ZERO)
                }
                Lobe::Hair(hair) => {
                    let color = crate::hair::color_of(hair.absorption, hair.radial);
                    (color, 0.0, hair.roughness, 0.0, hair.ior, Vec3::ZERO, Vec3::splat(normal_reflectance(hair.ior)))
                }
            };
            base += b * share;
            metallic += m * share;
            roughness += r * share;
            transmission += t * share;
            ior += i * share;
            normal += n * share;
            // A metal part reflects by its colour, so it has no say here.
            reflectance += f * share * (1.0 - m.clamp(0.0, 1.0));
        }
        // A sum of differently oriented distributions has no single axis.
        flat.brush = match self.lobes.as_slice() {
            [(_, Lobe::Principled(p))] => Brush::new(p.anisotropic, p.anisotropic_rotation, p.tangent),
            [(_, Lobe::Glossy { anisotropy, rotation, tangent, .. })] => Brush::new(*anisotropy, *rotation, *tangent),
            _ => None,
        };
        // Nothing lets light through a metal, not even in part.
        let whole = base.element_sum();
        flat.through = if metallic <= 0.0 && whole > 0.0 { (behind / whole).clamp(0.0, 1.0) } else { 0.0 };
        // Lobes with less weight than what is there of the surface darken it.
        flat.base = base * (total / there).min(1.0);
        flat.metallic = metallic;
        flat.roughness = roughness;
        flat.transmission = transmission;
        flat.ior = ior;
        if metallic < 1.0 {
            flat.reflectance = (reflectance / (1.0 - metallic.max(0.0))).clamp(Vec3::ZERO, Vec3::ONE);
        }
        flat.normal = normal.normalize_or_zero();
        flat
    }
}

/// A principled surface standing for a closure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flat {
    pub brush: Option<Brush>,
    pub base: Vec3,
    /// How much of what `base` gives is light that falls on the other side and comes through.
    pub through: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub emission: Vec3,
    pub alpha: f32,
    pub transmission: f32,
    pub ior: f32,
    /// What the dielectric part reflects at normal incidence.
    pub reflectance: Vec3,
    /// World normal (zero when the lobes have none).
    pub normal: Vec3,
}

impl Default for Flat {
    fn default() -> Self {
        Self {
            brush: None,
            base: Vec3::splat(0.8),
            through: 0.0,
            metallic: 0.0,
            roughness: 0.5,
            emission: Vec3::ZERO,
            alpha: 1.0,
            transmission: 0.0,
            ior: 1.5,
            reflectance: Vec3::splat(0.04),
            normal: Vec3::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_halves_weights_and_flattening_averages() {
        let red = Closure::lobe(Lobe::Diffuse { color: Vec3::X, roughness: 0.0, normal: Vec3::Z });
        let gold = Closure::lobe(Lobe::Glossy {
            color: Vec3::new(1.0, 0.8, 0.0),
            roughness: 0.2,
            anisotropy: 0.0,
            rotation: 0.0,
            normal: Vec3::Z,
            tangent: Vec3::X,
        });
        let mixed = red.scaled(0.5) + gold.scaled(0.5);
        let flat = mixed.flatten();
        assert!((flat.base - Vec3::new(1.0, 0.4, 0.0)).length() < 1e-6);
        assert!((flat.metallic - 0.5).abs() < 1e-6);
        let clear = Closure { transparent: Vec3::ONE, ..Closure::default() };
        assert_eq!(clear.coverage(), 0.0);
        assert_eq!(clear.flatten().base, Vec3::ZERO);
    }

    #[test]
    fn flattening_a_see_through_surface_keeps_its_own_colour_and_light() {
        let mut solid = Closure::lobe(Lobe::Diffuse { color: Vec3::new(0.8, 0.4, 0.2), roughness: 0.0, normal: Vec3::Z });
        solid.emission = Vec3::new(3.0, 2.0, 1.0);
        let mut sheet = solid.clone().scaled(0.25);
        sheet.transparent = Vec3::splat(0.75);
        let (solid, sheet) = (solid.flatten(), sheet.flatten());
        assert!((sheet.alpha - 0.25).abs() < 1e-6, "{sheet:?}");
        assert!((sheet.base - solid.base).length() < 1e-6, "{sheet:?}");
        assert!((sheet.emission - solid.emission).length() < 1e-5, "{sheet:?}");
    }

    #[test]
    fn flattening_keeps_what_the_dielectric_part_reflects() {
        let flat = |level: f32, tint: Vec3, metallic: f32| {
            let paint = Principled { specular_level: level, specular_tint: tint, metallic, ..principled() };
            Closure::lobe(Lobe::Principled(paint)).flatten().reflectance
        };
        assert!(flat(0.5, Vec3::ONE, 0.0).abs_diff_eq(Vec3::splat(0.04), 1e-6));
        assert_eq!(flat(0.0, Vec3::ONE, 0.0), Vec3::ZERO);
        assert!(flat(1.0, Vec3::X, 0.5).abs_diff_eq(Vec3::new(0.08, 0.0, 0.0), 1e-6), "the metal part has no say");
        let matt = Closure::lobe(Lobe::Diffuse { color: Vec3::ONE, roughness: 0.0, normal: Vec3::Z });
        assert_eq!(matt.flatten().reflectance, Vec3::ZERO);
        assert_eq!(Closure { emission: Vec3::ONE, ..Closure::default() }.flatten().reflectance, Vec3::ZERO);
        let glass = Closure::lobe(Lobe::Glass { color: Vec3::ONE, roughness: 0.0, ior: 1.5, normal: Vec3::Z });
        let half = matt.scaled(0.5) + glass.scaled(0.5);
        assert!(half.flatten().reflectance.abs_diff_eq(Vec3::splat(0.02), 1e-6));
    }

    #[test]
    fn a_reflection_turned_down_below_any_dielectric_fades_at_grazing_angles() {
        assert_eq!(grazing_reflectance(Vec3::splat(0.04), 0.0), 1.0);
        assert_eq!(grazing_reflectance(Vec3::splat(0.02), 0.0), 1.0);
        assert!((grazing_reflectance(Vec3::splat(0.01), 0.0) - 0.5).abs() < 1e-6);
        assert_eq!(grazing_reflectance(Vec3::ZERO, 0.0), 0.0);
        assert_eq!(grazing_reflectance(Vec3::ZERO, 1.0), 1.0);
    }

    fn principled() -> Principled {
        Principled {
            base: Vec3::ONE,
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            normal: Vec3::Z,
            subsurface: 0.0,
            subsurface_radius: Vec3::ONE,
            subsurface_scale: 0.0,
            specular_level: 0.5,
            specular_tint: Vec3::ONE,
            anisotropic: 0.0,
            anisotropic_rotation: 0.0,
            tangent: Vec3::X,
            transmission: 0.0,
            coat: 0.0,
            coat_roughness: 0.0,
            coat_ior: 1.5,
            coat_tint: Vec3::ONE,
            coat_normal: Vec3::Z,
            sheen: 0.0,
            sheen_roughness: 0.0,
            sheen_tint: Vec3::ONE,
        }
    }
}
