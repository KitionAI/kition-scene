//! The kinds a ray is of: things may be there for some of them alone
//! ([`kition_scene_model::Unseen`]).

use kition_scene_model::Unseen;

/// Kinds of ray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rays(u8);

impl Rays {
    pub const NONE: Self = Self(0);
    /// From the camera, and on through what is not there.
    pub const CAMERA: Self = Self(1);
    /// From a matt surface, or scattered in a volume.
    pub const DIFFUSE: Self = Self(2);
    /// From a glossy one.
    pub const GLOSSY: Self = Self(4);
    /// Through a surface.
    pub const TRANSMISSION: Self = Self(8);

    /// The kinds that do not meet a thing.
    pub fn without(unseen: Unseen) -> Self {
        let kinds = [
            (unseen.by_camera, Self::CAMERA),
            (unseen.by_diffuse, Self::DIFFUSE),
            (unseen.by_glossy, Self::GLOSSY),
            (unseen.by_transmission, Self::TRANSMISSION),
        ];
        Self(kinds.iter().filter(|(out, _)| *out).map(|(_, kind)| kind.0).sum())
    }

    /// The same rays, gone through the surface when they cross it.
    pub fn through(self, crosses: bool) -> Self {
        if crosses { Self(self.0 | Self::TRANSMISSION.0) } else { self }
    }

    /// Whether a ray of every kind in `rays` is among these: one that is of two kinds meets what
    /// either meets.
    pub fn covers(self, rays: Self) -> bool {
        rays.0 != 0 && self.0 & rays.0 == rays.0
    }
}
