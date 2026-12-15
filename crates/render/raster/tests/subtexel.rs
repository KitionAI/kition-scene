//! A normalised filter conserves the integral of a straight shadow.
//! Measure it in shadow texels so that thickening a wire cannot hide a dropout.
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
const TEXEL: f32 = 8.0 / 220.0;

fn plane(size: f32) -> Arc<Prepared> {
    Arc::new(Prepared::new(Primitive::Plane { size }.build().unwrap()))
}

fn strip(x: f32, width: f32, height: f32) -> (Arc<Prepared>, Mat4) {
    let scale = 1.0 - height / 4.0;
    let pose = Mat4::from_translation(Vec3::new(x * scale, 0.0, height)) * Mat4::from_scale(Vec3::new(width * 0.5 * scale, 1.4, 1.0));
    (plane(2.0), pose)
}

fn map(kind: LightKind, radius: f32, casters: &[(Arc<Prepared>, Mat4)], alphas: &[Option<CasterAlpha>]) -> ShadowMap {
    let side = if kind == LightKind::Area { radius * 2.0 } else { radius };
    ShadowMap::build(kind, SOURCE, Vec3::NEG_Z, std::f32::consts::FRAC_PI_2 - 0.1, side, caster_bounds(casters), casters, alphas, 512, 4).unwrap()
}

fn blocked(map: &ShadowMap, p: Vec3) -> f32 {
    1.0 - map.visibility(p, Vec3::Z, (SOURCE - p).normalize())
}

#[test]
fn the_shadow_keeps_its_width_between_texel_centres() {
    for kind in [LightKind::Area, LightKind::Point, LightKind::Spot] {
        let texel = if kind == LightKind::Spot { 8.0 / 512.0 } else { TEXEL };
        for width in [0.25, 0.5, 0.9] {
            for step in -4..=4 {
                let shift = step as f32 * 0.125;
                let casters = [strip(shift * texel, width * texel, 2.0), (plane(12.0), Mat4::IDENTITY)];
                let shadow = map(kind, 12.0 * texel, &casters, &[]);
                let integral = (-64..=64).map(|i| blocked(&shadow, Vec3::X * (i as f32 * 0.25 * texel))).sum::<f32>() * 0.25;
                assert!((integral - width).abs() < 0.002, "{kind:?} at {shift}, expected {width}, got {integral}");
            }
        }
    }
}

#[test]
fn tilted_wires_keep_their_alpha_and_leave_the_surroundings_lit() {
    for angle in [0.0_f32, 15.0, 45.0, 75.0, 90.0] {
        let rotation = Mat4::from_rotation_z(angle.to_radians());
        let (mesh, pose) = strip(0.0, TEXEL * 0.5, 2.0);
        let casters = [(mesh, rotation * pose), (plane(12.0), Mat4::IDENTITY)];
        let filter = |cutoff| Some(CasterAlpha { alpha: 0.5, texture: None, cutoff });
        let build = |alpha| map(LightKind::Point, 8.0 * TEXEL, &casters, &[alpha]);
        let (solid, gauze, clipped) = (build(None), build(filter(None)), build(filter(Some(0.75))));
        let axis = rotation.transform_vector3(Vec3::X);
        let mut integral = 0.0;
        for i in -48_i32..=48 {
            let p = axis * (i as f32 * TEXEL * 0.25);
            let shadow = blocked(&solid, p);
            integral += shadow * 0.25;
            assert!((blocked(&gauze, p) - 0.5 * shadow).abs() < 0.0005);
            assert_eq!(blocked(&clipped, p), 0.0);
            if i.abs() >= 44 {
                assert_eq!(shadow, 0.0);
            }
        }
        assert!((0.45..0.55).contains(&integral), "at {angle} degrees, got {integral}");
    }
}

#[test]
fn each_wire_is_compared_against_the_receiver_before_combining_transmission() {
    let front = strip(0.0, 0.5 * TEXEL, 2.0);
    let back = strip(0.0, 0.5 * TEXEL, 0.5);
    let single = map(LightKind::Point, 6.0 * TEXEL, std::slice::from_ref(&front), &[]);
    let both = map(LightKind::Point, 6.0 * TEXEL, &[back, front], &[]);
    let mut total = 0.0;
    for i in -32..=32 {
        let between = Vec3::new(i as f32 * 0.25 * TEXEL, 0.0, 1.0);
        let transmission = blocked(&single, between);
        total += transmission;
        assert!((blocked(&both, between) - transmission).abs() < 0.0001);
        assert_eq!(blocked(&both, between + Vec3::Z * 1.5), 0.0);
    }
    assert!(total > 1.0);
}

#[test]
fn a_round_wire_transmits_through_both_sides_of_its_shell() {
    let mesh = Primitive::Cylinder { vertices: 32, radius: TEXEL * 0.125, depth: 2.4, fill: kition_scene_model::Fill::Ngon }.build().unwrap();
    let wire = Arc::new(Prepared::new(mesh));
    for offset in [0.0, 0.25, 0.5, 0.75] {
        let pose = Mat4::from_translation(Vec3::new(offset * TEXEL * 0.5, 0.0, 2.0)) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let casters = [(Arc::clone(&wire), pose)];
        let build = |alpha| map(LightKind::Point, TEXEL, &casters, &[alpha]);
        let solid = build(None);
        let tinted = build(Some(CasterAlpha { alpha: 0.5, texture: None, cutoff: None }));
        let mut integral = 0.0;
        for step in -16..=16 {
            let p = Vec3::X * (step as f32 * TEXEL * 0.25);
            let opaque = blocked(&solid, p);
            integral += 0.25 * opaque;
            assert!((blocked(&tinted, p) - 0.75 * opaque).abs() < 0.001);
        }
        assert!((integral - 0.5).abs() < 0.01, "at {offset} got {integral}");
    }
}

#[test]
fn a_sloped_strip_does_not_cast_on_itself() {
    let (mesh, pose) = strip(0.0, TEXEL * 0.5, 2.0);
    let rotation = Mat4::from_rotation_x(0.6);
    let pose = pose * rotation;
    let normal = pose.inverse().transpose().transform_vector3(Vec3::Z).normalize();
    let shadow = map(LightKind::Point, 4.0 * TEXEL, &[(mesh, pose)], &[]);
    for i in -8..=8 {
        let point = pose.transform_point3(Vec3::Y * (i as f32 * 0.1));
        assert_eq!(shadow.visibility(point, normal, (SOURCE - point).normalize()), 1.0);
    }
}
