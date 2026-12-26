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

#[test]
fn crossing_the_light_plane_keeps_the_front_of_the_card() {
    let plane = Arc::new(Prepared::new(Primitive::Plane { size: 8.0 }.build().unwrap()));
    // Two corners behind the light, two in front. Each triangle straddles the
    // eye plane. The ray directly down hits the centre of the card at z = 3.
    let tilt = Mat4::from_rotation_x(0.9);
    let casters = [(plane, Mat4::from_translation(Vec3::Z * 3.0) * tilt)];
    for kind in [LightKind::Point, LightKind::Spot, LightKind::Area] {
        for (filter, transmission) in [
            (None, 0.0),
            (Some(CasterAlpha { alpha: 0.25, texture: None, cutoff: None }), 0.75),
            (Some(CasterAlpha { alpha: 0.25, texture: None, cutoff: Some(0.5) }), 1.0),
        ] {
            let map = ShadowMap::build(kind, SOURCE, Vec3::NEG_Z, 1.5, 0.04, caster_bounds(&casters), &casters, &[filter], 512, 4).unwrap();
            for i in -12..=12 {
                let p = Vec3::new(i as f32 * 0.025, 0.0, 0.0);
                let value = map.visibility(p, Vec3::Z, (SOURCE - p).normalize());
                assert!((value - transmission).abs() < 0.001, "{kind:?} at {p:?}: {value}");
            }
        }
    }
}

#[test]
fn a_wide_edge_changes_by_less_than_seven_percent_per_texel() {
    let map = card(LightKind::Point, 1.5, 1.2, None);
    // 256 texels minus the overlap of 18 at either end span eight metres.
    let texel = 8.0 / 220.0;
    for i in 500..1500 {
        let x = i as f32 * 0.001;
        let step = (visible(&map, x + texel) - visible(&map, x)).abs();
        assert!(step < 0.07, "at {x} the step is {step}");
    }
}

#[test]
fn a_sun_shadow_moves_smoothly_between_texels() {
    let map = card(LightKind::Sun, 1.0, 0.1, None);
    let texel = 1.5 * std::f32::consts::SQRT_2 / 512.0;
    let sample = |i: i32| map.visibility(Vec3::X * (0.75 + i as f32 * texel / 16.0), Vec3::Z, Vec3::Z);
    assert_eq!(sample(-96), 0.0);
    assert_eq!(sample(96), 1.0);
    for i in -96..96 {
        let change = sample(i + 1) - sample(i);
        assert!((-1e-5..0.04).contains(&change), "at {i} the step is {change}");
    }
}

#[test]
fn narrow_strip_keeps_one_soft_shadow_across_tile_boundaries() {
    // A three-texel strip halfway to the source covers about 8 to 12 percent
    // of a disc of radius 16 within the central three quarters of its diameter.
    let strip = Arc::new(Prepared::new(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let floor = Arc::new(Prepared::new(Primitive::Plane { size: 12.0 }.build().unwrap()));
    for kind in [LightKind::Point, LightKind::Area, LightKind::Spot] {
        let texel = 8.0 / if kind == LightKind::Spot { 512.0 } else { 220.0 };
        let radius = texel * if kind == LightKind::Area { 32.0 } else { 16.0 };
        for shift in [-16.25, -1.25, 0.25, 8.75, 16.25] {
            let centre = shift * texel;
            let pose = Mat4::from_translation(Vec3::new(centre * 0.5, 0.0, 2.0)) * Mat4::from_scale(Vec3::new(0.75 * texel, 1.0, 1.0));
            let casters = [(Arc::clone(&strip), pose), (Arc::clone(&floor), Mat4::IDENTITY)];
            let map = |alpha| {
                ShadowMap::build(
                    kind,
                    SOURCE,
                    Vec3::NEG_Z,
                    std::f32::consts::FRAC_PI_2 - 0.1,
                    radius,
                    caster_bounds(&casters),
                    &casters,
                    &[alpha],
                    512,
                    4,
                )
                .unwrap()
            };
            let solid = map(None);
            let gauze = map(Some(CasterAlpha { alpha: 0.5, texture: None, cutoff: None }));
            let mut previous = None;
            for step in -48..=48 {
                let x = centre + step as f32 * 0.25 * texel;
                let coverage = 1.0 - visible(&solid, x);
                assert!((0.05..0.18).contains(&coverage), "{kind:?} at {x}, coverage {coverage}");
                assert!((1.0 - visible(&gauze, x) - 0.5 * coverage).abs() < 0.001);
                if let Some(last) = previous {
                    assert!(f32::abs(coverage - last) < 0.025, "{kind:?} at {x}");
                }
                previous = Some(coverage);
            }
            for side in [-1.0, 1.0] {
                assert_eq!(visible(&solid, centre + side * 19.0 * texel), 1.0);
            }
        }
    }
}

#[test]
fn narrow_strip_outside_the_disc_does_not_spread_a_contact_shadow() {
    let strip = Arc::new(Prepared::new(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let texel = 8.0 / 220.0;
    let at = |x: f32, height: f32| {
        let scale = 1.0 - height / 4.0;
        let pose = Mat4::from_translation(Vec3::new(x * texel * scale, 0.0, height)) * Mat4::from_scale(Vec3::new(texel * scale, 1.0, 1.0));
        (Arc::clone(&strip), pose)
    };
    // The elevated strip is in the same search neighbourhood but beyond
    // the light disc. The lower one is five texels away, almost touching.
    let casters = [at(21.0, 2.0), at(5.0, 0.04)];
    let map = ShadowMap::build(LightKind::Point, SOURCE, Vec3::NEG_Z, 1.0, texel * 16.0, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
    assert_eq!(visible(&map, 0.0), 1.0);
    assert_eq!(visible(&map, 5.0 * texel), 0.0);
}

#[test]
fn layered_shadow_keeps_the_solid_sample_at_its_own_depth() {
    let plane = Arc::new(Prepared::new(Primitive::Plane { size: 3.0 }.build().unwrap()));
    let layer = |alpha| Some(CasterAlpha { alpha, texture: None, cutoff: None });
    let mut casters = [(plane.clone(), Mat4::from_translation(Vec3::Z * 2.0)), (plane, Mat4::IDENTITY)];
    let mut alpha = [layer(0.25), layer(1.0)];
    for _ in 0..2 {
        let map = ShadowMap::build(LightKind::Point, SOURCE, Vec3::NEG_Z, 1.0, 0.0, caster_bounds(&casters), &casters, &alpha, 512, 4).unwrap();
        assert!((map.visibility(Vec3::Z, Vec3::Z, Vec3::Z) - 0.75).abs() < 0.001);
        assert_eq!(map.visibility(-Vec3::Z, Vec3::Z, Vec3::Z), 0.0);
        casters.reverse();
        alpha.reverse();
    }
}
