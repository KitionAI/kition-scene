//! A soft fibre layer shared by the fast and traced cameras.
use glam::Vec3;
use kition_scene_model::Material;

/// How the fibres send light on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Form {
    /// The Charlie distribution, as glTF's sheen has it; `power` is one over the squared roughness.
    Charlie { power: f32 },
    /// Light that scatters from fibre to fibre before it leaves: Zeltner, Burley and Chiang's fit
    /// ("Practical Multiple-Scattering Sheen Using Linearly Transformed Cosines", 2022), with the
    /// rational functions MaterialX gives for its table (`mx_microfacet_sheen.glsl`, Apache-2.0).
    Scattered { roughness: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheen {
    color: Vec3,
    form: Form,
}

impl Default for Sheen {
    /// No fibres.
    fn default() -> Self {
        Self { color: Vec3::ZERO, form: Form::Charlie { power: 1.0 } }
    }
}

impl Sheen {
    pub fn new(material: &Material) -> Self {
        let color = material.sheen_color.clamp(Vec3::ZERO, Vec3::ONE);
        Self { color, form: Form::Charlie { power: material.sheen_roughness.clamp(0.07, 1.).powi(2).recip() } }
    }

    /// The layer the shader nodes describe: a colour (its weight in it) and a roughness.
    pub fn scattered(color: Vec3, roughness: f32) -> Self {
        Self { color: color.clamp(Vec3::ZERO, Vec3::ONE), form: Form::Scattered { roughness: roughness.clamp(0.07, 1.) } }
    }

    /// What the layer sends on, scaled by π like a diffuse albedo: `cos_o` and `cos_i` are the
    /// cosines of the two directions with the normal, `between` the cosine between them.
    pub fn response(self, cos_o: f32, cos_i: f32, between: f32) -> Vec3 {
        if self.color == Vec3::ZERO {
            return Vec3::ZERO;
        }
        match self.form {
            // Neubelt and Pettineo's visibility.
            Form::Charlie { power } => {
                let cos_h = (cos_o + cos_i) / (2. + 2. * between).max(1e-12).sqrt();
                let sin2 = (1. - cos_h * cos_h).clamp(0., 1.);
                let distribution = (2. + power) * sin2.powf(0.5 * power);
                self.color * (distribution / (8. * (cos_o + cos_i - cos_o * cos_i).max(1e-5)))
            }
            // A cosine lobe stretched and leant over, in the plane of the eye.
            Form::Scattered { roughness } => {
                let sin_o = (1. - cos_o * cos_o).max(0.).sqrt();
                let along = if sin_o > 1e-6 { (between - cos_o * cos_i) / sin_o } else { 0. };
                let across2 = (1. - cos_i * cos_i - along * along).max(0.);
                let (stretch, lean) = lobe(cos_o.clamp(0., 1.), roughness);
                let x = stretch * along + lean * cos_i;
                let length2 = x * x + stretch * stretch * across2 + cos_i * cos_i;
                self.albedo(cos_o) * (stretch / length2.max(1e-9)).powi(2)
            }
        }
    }

    /// What is left for the surface under the fibres when they send `sent` of the light on.
    pub fn leaves(self, sent: Vec3) -> Vec3 {
        match self.form {
            Form::Charlie { .. } => Vec3::ONE - sent,
            // Coloured fibres soak up what they do not send on: they shade every colour alike.
            Form::Scattered { .. } => Vec3::splat((1. - sent.max_element()).max(0.)),
        }
    }

    /// Diffuse reflectance of a fully scattered fibre layer. Integrate
    /// directional albedo in projected solid angle (u = cos² theta).
    pub fn diffuse_albedo(self) -> Vec3 {
        match self.form {
            Form::Charlie { power } => self.lookup(power, None),
            Form::Scattered { roughness } => {
                let steps = 16;
                let at = |step: u32| (step as f32 + 0.5) / steps as f32;
                let mean: f32 = (0..steps).map(|step| 2. * at(step) * scattered_albedo(at(step), roughness) / steps as f32).sum();
                self.color * mean.min(1.)
            }
        }
    }

    /// Directional albedo under uniform light. Integrate the cosine-weighted hemisphere
    /// once per quantized roughness and viewing angle. The underlying layer receives
    /// the remaining fraction of the light.
    pub fn albedo(self, cos_o: f32) -> Vec3 {
        match self.form {
            _ if self.color == Vec3::ZERO => Vec3::ZERO,
            Form::Charlie { power } => self.lookup(power, Some(cos_o)),
            Form::Scattered { roughness } => self.color * scattered_albedo(cos_o.clamp(0., 1.), roughness),
        }
    }

    fn lookup(self, power: f32, cosine: Option<f32>) -> Vec3 {
        if self.color == Vec3::ZERO {
            return Vec3::ZERO;
        }
        const SIZE: usize = 32;
        static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
        let values = TABLE.get_or_init(|| {
            let mut table = Vec::with_capacity(SIZE * (SIZE + 1));
            for j in 0..SIZE {
                let roughness = (j as f32 / (SIZE - 1) as f32).max(0.07);
                let layer = Self { color: Vec3::ONE, form: Form::Charlie { power: roughness.powi(2).recip() } };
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
                            sum += layer.response(z, h, eye.dot(light)).x;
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
        let row = (power.recip().sqrt() * (SIZE - 1) as f32).round() as usize;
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

/// The share of light scattering fibres send on, seen at `cos`.
fn scattered_albedo(cos: f32, roughness: f32) -> f32 {
    let (x, y) = (cos, roughness);
    let spread = y * (0.0206607 + 1.58491 * y) / (0.0379424 + y * (1.32227 + y));
    let middle = y * (-0.193854 + y * (-1.14885 + y * (1.7932 - 0.95943 * y * y))) / (0.046391 + y);
    let floor = y * (0.000654023 + (-0.0207818 + 0.119681 * y) * y) / (1.26264 + y * (-1.92021 + y));
    let away = (x - middle) / spread;
    ((-0.5 * away * away).exp() / (spread * std::f32::consts::TAU.sqrt()) + floor).clamp(0., 1.)
}

/// How far scattering fibres' lobe is stretched and leant over, seen at `cos`: the two numbers of
/// the matrix that takes it back to a cosine lobe.
fn lobe(cos: f32, roughness: f32) -> (f32, f32) {
    let (x, y) = (cos, roughness);
    let stretch = (2.58126 * x + 0.813703 * y) * y / (1. + 0.310327 * x * x + 2.60994 * x * y);
    let lean = (1. - x).max(0.).sqrt() * (y - 1.) * y * y * y / (0.0000254053 + 1.71228 * x - 1.71506 * x * y + 1.34174 * y * y);
    (stretch, lean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scattering_fibres_send_on_what_their_albedo_says() {
        for roughness in [0.2f32, 0.5, 0.9] {
            let sheen = Sheen::scattered(Vec3::ONE, roughness);
            for cos in [0.1f32, 0.5, 0.95] {
                let eye = Vec3::new((1. - cos * cos).sqrt(), 0., cos);
                // Rings closer together towards the horizon, where the light goes.
                let (rings, sectors) = (400, 200);
                let mut sent = 0.;
                for ring in 0..rings {
                    let t = (ring as f32 + 0.5) / rings as f32;
                    let z = t * t;
                    for sector in 0..sectors {
                        let angle = (sector as f32 + 0.5) * std::f32::consts::TAU / sectors as f32;
                        let flat = (1. - z * z).sqrt();
                        let light = Vec3::new(flat * angle.cos(), flat * angle.sin(), z);
                        sent += sheen.response(cos, z, eye.dot(light)).x * z * 4. * t / (rings * sectors) as f32;
                    }
                }
                let stated = sheen.albedo(cos).x;
                assert!((sent - stated).abs() < 0.02 * stated + 0.002, "roughness {roughness} cos {cos}: {sent} against {stated}");
            }
        }
    }

    #[test]
    fn fibres_are_brightest_at_the_rim() {
        for roughness in [0.3f32, 0.6] {
            for sheen in [Sheen::scattered(Vec3::ONE, roughness), Sheen { color: Vec3::ONE, form: Form::Charlie { power: roughness.powi(-2) } }] {
                assert!(sheen.albedo(0.05).x > 2. * sheen.albedo(1.).x);
            }
        }
    }
}
