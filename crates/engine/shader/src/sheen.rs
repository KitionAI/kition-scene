//! A soft fibre layer shared by the fast and traced cameras.
use glam::Vec3;
use kition_scene_model::Material;

#[derive(Debug, Clone, Copy, Default)]
pub struct Sheen {
    color: Vec3,
    power: f32,
}

impl Sheen {
    pub fn new(material: &Material) -> Self {
        let color = material.sheen_color.clamp(Vec3::ZERO, Vec3::ONE);
        Self { color, power: material.sheen_roughness.clamp(0.07, 1.).powi(2).recip() }
    }

    /// Charlie distribution with Neubelt visibility, scaled by π like a diffuse albedo.
    pub fn response(self, cos_o: f32, cos_i: f32, cos_h: f32) -> Vec3 {
        if self.color == Vec3::ZERO {
            return Vec3::ZERO;
        }
        let sin2 = (1. - cos_h * cos_h).clamp(0., 1.);
        let distribution = (2. + self.power) * sin2.powf(0.5 * self.power);
        self.color * (distribution / (8. * (cos_o + cos_i - cos_o * cos_i).max(1e-5)))
    }

    /// Diffuse reflectance of a fully scattered fibre layer. Integrate
    /// directional albedo in projected solid angle (u = cos² theta).
    pub fn diffuse_albedo(self) -> Vec3 {
        self.lookup(None)
    }

    /// Directional albedo under uniform light. Integrate the cosine-weighted hemisphere
    /// once per quantized roughness and viewing angle. The underlying layer receives
    /// the remaining fraction of the light.
    pub fn albedo(self, cos_o: f32) -> Vec3 {
        self.lookup(Some(cos_o))
    }

    fn lookup(self, cosine: Option<f32>) -> Vec3 {
        if self.color == Vec3::ZERO {
            return Vec3::ZERO;
        }
        const SIZE: usize = 32;
        static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
        let values = TABLE.get_or_init(|| {
            let mut table = Vec::with_capacity(SIZE * (SIZE + 1));
            for j in 0..SIZE {
                let roughness = (j as f32 / (SIZE - 1) as f32).max(0.07);
                let layer = Self { color: Vec3::ONE, power: roughness.powi(2).recip() };
                let mut prior = 0.;
                let mut integral = 0.;
                for i in 0..SIZE {
                    let z = i as f32 / (SIZE - 1) as f32;
                    let eye = Vec3::new((1. - z * z).sqrt(), 0., z);
                    let mut sum = 0.;
                    for ring in 0..12 {
                        let r = ((ring as f32 + 0.5) / 12.).sqrt();
                        let h = (1. - r * r).sqrt();
                        for sector in 0..12 {
                            let angle = (sector as f32 + 0.5) * std::f32::consts::PI / 12.;
                            let light = Vec3::new(r * angle.cos(), r * angle.sin(), h);
                            sum += layer.response(z, h, (eye + light).normalize_or_zero().z).x;
                        }
                    }
                    let current = (sum / 144.).clamp(0., 1.);
                    table.push(current);
                    // Integrate the linear interpolant against 2 cos(theta)
                    // in each interval. Cache the average beside its row.
                    if i > 0 {
                        integral += (i as f32 - 2. / 3.) * prior + (i as f32 - 1. / 3.) * current;
                    }
                    prior = current;
                }
                table.push(integral / ((SIZE - 1) * (SIZE - 1)) as f32);
            }
            table
        });
        let row = (self.power.recip().sqrt() * (SIZE - 1) as f32).round() as usize;
        let offset = row * (SIZE + 1);
        let Some(cos_o) = cosine else {
            return self.color * values.get(offset + SIZE).copied().unwrap_or(0.);
        };
        let x = cos_o.clamp(0., 1.) * (SIZE - 1) as f32;
        let start = offset + x as usize;
        let a = values.get(start).copied().unwrap_or(0.);
        let b = values.get(start + 1).copied().unwrap_or(a);
        self.color * (a + (b - a) * x.fract())
    }
}
