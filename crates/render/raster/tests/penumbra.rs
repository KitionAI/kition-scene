//! Vary the blocker depth without changing its projected silhouette.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use kition_scene_model::{
    LightKind, Primitive,
    glam::{Mat4, Vec3},
};
use kition_scene_raster::{
    Prepared,
    shadow::{CasterAlpha, ShadowMap, caster_bounds},
};

const SOURCE: Vec3 = Vec3::new(0.0, 0.0, 4.0);

fn card(kind: LightKind, gap: f32, radius: f32, alpha: Option<CasterAlpha>) -> ShadowMap {
    // Half-width at the floor is exactly one metre at every height.
    let mesh = Primitive::Plane { size: (4.0 - gap) * 0.5 }.build().unwrap();
    let casters = [(Arc::new(Prepared::new(mesh)), Mat4::from_translation(Vec3::Z * gap))];
    let size = if kind == LightKind::Area { radius * 2.0 } else { radius };
    ShadowMap::build(kind, SOURCE, Vec3::NEG_Z, std::f32::consts::FRAC_PI_2, size, caster_bounds(&casters), &casters, &[alpha], 512, 4).unwrap()
}

fn visible(map: &ShadowMap, x: f32) -> f32 {
    let p = Vec3::new(x, 0.17, 0.0);
    map.visibility(p, Vec3::Z, (SOURCE - p).normalize())
}

#[test]
fn lifting_the_card_widens_both_sides_of_the_transition() {
    for kind in [LightKind::Point, LightKind::Spot, LightKind::Area] {
        let low = card(kind, 0.18, 0.8, None);
        let high = card(kind, 1.5, 0.8, None);
        for shadow in [&low, &high] {
            assert_eq!(visible(shadow, 0.0), 0.0);
            assert_eq!(visible(shadow, 2.0), 1.0);
        }
        assert!(visible(&high, 0.9) > visible(&low, 0.9) + 0.05, "inside {kind:?}");
        assert!(visible(&high, 1.1) < visible(&low, 1.1) - 0.05, "outside {kind:?}");
        let small = card(kind, 1.5, 0.08, None);
        assert!(visible(&small, 0.9) < visible(&high, 0.9));
        let hard = card(kind, 1.5, 0.0, None);
        assert_eq!(visible(&hard, 0.9), 0.0);
        assert_eq!(visible(&hard, 1.1), 1.0);
    }
}

#[test]
fn clipped_and_blended_blockers_respect_transmission() {
    let alpha = |cutoff| Some(CasterAlpha { alpha: 0.25, texture: None, cutoff });
    let clear = card(LightKind::Point, 1.0, 0.4, alpha(Some(0.5)));
    let translucent = card(LightKind::Point, 1.0, 0.4, alpha(None));
    let solid = card(LightKind::Point, 1.0, 0.4, alpha(Some(0.1)));
    assert_eq!(visible(&clear, 0.0), 1.0);
    assert!((visible(&translucent, 0.0) - 0.75).abs() < 0.001);
    assert_eq!(visible(&solid, 0.0), 0.0);
    assert!(visible(&translucent, 1.0) > visible(&solid, 1.0));
}

#[test]
fn a_tilted_receiver_alone_cannot_block_the_source() {
    let plane = Primitive::Plane { size: 6.0 }.build().unwrap();
    let tilt = Mat4::from_rotation_x(0.65);
    let casters = [(Arc::new(Prepared::new(plane)), tilt)];
    let map = ShadowMap::build(LightKind::Point, SOURCE, Vec3::NEG_Z, 1.0, 0.85, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
    let normal = tilt.transform_vector3(Vec3::Z);
    for i in -8..=8 {
        let point = tilt.transform_point3(Vec3::new(0.25, i as f32 * 0.2, 0.0));
        assert_eq!(map.visibility(point, normal, (SOURCE - point).normalize()), 1.0);
    }
}

#[test]
fn a_shared_triangle_edge_transmits_once() {
    let filter = Some(CasterAlpha { alpha: 0.25, texture: None, cutoff: None });
    let map = card(LightKind::Point, 1.0, 0.4, filter);
    let centre = map.visibility(Vec3::ZERO, Vec3::Z, Vec3::Z);
    assert!((centre - 0.75).abs() < 0.001);
}

#[test]
fn a_cube_boundary_cannot_let_light_through_the_middle_of_a_shadow() {
    let source = Vec3::new(-5.0, 0.0, 5.0);
    let tile = Primitive::Plane { size: 1.28 }.build().unwrap();
    let casters = [(Arc::new(Prepared::new(tile)), Mat4::from_translation(Vec3::new(-1.8, 0.0, 1.8)))];
    for kind in [LightKind::Point, LightKind::Area] {
        let map = ShadowMap::build(kind, source, Vec3::NEG_Z, 1.0, 0.84, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
        for i in -12..=12 {
            let point = Vec3::X * (i as f32 * 0.01);
            let light = map.visibility(point, Vec3::Z, (source - point).normalize());
            assert_eq!(light, 0.0, "at {point:?} for {kind:?}");
        }
    }
}

#[test]
fn a_wide_straight_edge_has_no_double_steps() {
    // One texel on this receiver spans just over 36 mm. Across a wide
    // penumbra, two filter samples must not cross the edge in lockstep.
    let map = card(LightKind::Point, 1.5, 0.8, None);
    let mut largest = 0.0_f32;
    for millimetres in 480..1480 {
        let x = millimetres as f32 * 0.001;
        let change = visible(&map, x + 0.036) - visible(&map, x);
        assert!(change >= -1e-5, "at {x}, visibility fell by {}", -change);
        largest = largest.max(change);
    }
    assert!(largest > 0.05 && largest < 0.12, "largest step was {largest}");
}
