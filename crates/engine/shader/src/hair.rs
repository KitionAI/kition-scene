//! What a hair does to light, as a Principled Hair BSDF node describes it: how much its inside
//! absorbs, from a colour or from its pigments. The renderer works out the rest.

use glam::Vec3;

pub use kition_scene_model::strands::STRAND;

/// The hair's surface and inside. Lengths inside it are in its radii.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hair {
    /// How much the inside absorbs, per channel.
    pub absorption: Vec3,
    /// How far highlights spread along the hair, and around it, 0 to 1.
    pub roughness: f32,
    pub radial: f32,
    /// How much smoother the outside is than that, 0 to 1.
    pub coat: f32,
    pub ior: f32,
    /// How far the scales of the outside stand off, in radians: highlights lean to the root by it.
    pub tilt: f32,
    /// Which way the hair goes, from its root.
    pub along: Vec3,
}

/// How much a natural logarithm of a colour counts for absorption in hair that is so rough around
/// (Chiang, Bitterli, Tappan and Burley, "A Practical and Controllable Hair and Fur Model for
/// Production Path Tracing", 2016).
fn spread(radial: f32) -> f32 {
    let b = radial.clamp(0.0, 1.0);
    ((((0.245 * b + 5.574) * b - 10.73) * b + 2.532) * b - 0.215) * b + 5.969
}

/// The absorption that gives many hairs together the colour `color`.
pub fn absorption_of(color: Vec3, radial: f32) -> Vec3 {
    let root = color.clamp(Vec3::splat(1e-5), Vec3::ONE).map(f32::ln) / spread(radial);
    root * root
}

/// The colour that many hairs with `absorption` have together.
pub fn color_of(absorption: Vec3, radial: f32) -> Vec3 {
    (absorption.max(Vec3::ZERO).map(f32::sqrt) * -spread(radial)).exp()
}

/// The absorption of the pigments: `amount` of them (0 white to 1 black), the share `redness` of
/// which is the red one.
pub fn absorption_of_melanin(amount: f32, redness: f32) -> Vec3 {
    const BROWN: Vec3 = Vec3::new(0.508, 0.842, 1.66);
    const RED: Vec3 = Vec3::new(0.346, 0.737, 1.93);
    let amount = -(1.0 - amount.clamp(0.0, 1.0)).max(1e-4).ln();
    BROWN.lerp(RED, redness.clamp(0.0, 1.0)) * amount
}

/// A value that strands have more or less of by chance: `random` is the strand's number, and `by` how
/// far apart they are.
pub fn varied(random: f32, by: f32) -> f32 {
    (1.0 + 2.0 * (random - 0.5) * by.clamp(0.0, 1.0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_comes_back_from_its_absorption() {
        for radial in [0.1, 0.3, 0.8] {
            let color = Vec3::new(0.8, 0.3, 0.05);
            assert!((color_of(absorption_of(color, radial), radial) - color).length() < 1e-4);
        }
        assert_eq!(absorption_of(Vec3::ONE, 0.3), Vec3::ZERO);
    }

    #[test]
    fn more_pigment_is_darker_and_the_red_one_redder() {
        let color = |amount: f32, redness: f32| color_of(absorption_of_melanin(amount, redness), 0.3);
        assert!((color(0.0, 0.0) - Vec3::ONE).length() < 1e-4);
        assert!(color(0.3, 0.0).cmpgt(color(0.8, 0.0)).all());
        let (brown, red) = (color(0.5, 0.0), color(0.5, 1.0));
        assert!(red.x / red.z > 1.3 * brown.x / brown.z, "{brown} {red}");
    }
}
