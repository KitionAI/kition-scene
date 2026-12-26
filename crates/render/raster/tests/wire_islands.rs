//! Parts with no shared vertices should cast as they do before joining.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use kition_scene_model::{
    Fill, LightKind, Mesh, Primitive,
    glam::{Mat4, Vec3},
};
use kition_scene_raster::{
    Prepared,
    shadow::{CasterAlpha, ShadowMap, caster_bounds},
};

const LIGHT: Vec3 = Vec3::new(0.0, 0.0, 4.0);
const TEXEL: f32 = 8.0 / 220.0;

fn strip(centre: f32, width: f32, z: f32) -> Mesh {
    let scale = (1.0 - z / LIGHT.z) * TEXEL;
    let point = |x, y| Vec3::new((centre + x * width) * scale, y, z);
    Mesh { positions: vec![point(-0.5, -1.4), point(0.5, -1.4), point(0.5, 1.4), point(-0.5, 1.4)], faces: vec![vec![0, 1, 2, 3]], ..Mesh::default() }
}

fn join(meshes: &[Mesh]) -> Mesh {
    let mut joined = Mesh::default();
    for mesh in meshes {
        let base = joined.positions.len() as u32;
        joined.positions.extend_from_slice(&mesh.positions);
        joined.faces.extend(mesh.faces.iter().map(|face| face.iter().map(|v| v + base).collect()));
    }
    joined
}

fn shadow(meshes: &[Mesh], alpha: Option<f32>) -> ShadowMap {
    let casters: Vec<_> = meshes.iter().map(|m| (Arc::new(Prepared::new(m.clone())), Mat4::IDENTITY)).collect();
    let alphas: Vec<_> = meshes.iter().map(|_| alpha.map(|alpha| CasterAlpha { alpha, cutoff: None, texture: None })).collect();
    ShadowMap::build(LightKind::Point, LIGHT, Vec3::NEG_Z, 1.0, 8.0 * TEXEL, caster_bounds(&casters), &casters, &alphas, 512, 4).unwrap()
}

fn blocked(map: &ShadowMap, x: f32, z: f32) -> f32 {
    let p = Vec3::new(x * TEXEL, 0.0, z);
    1.0 - map.visibility(p, Vec3::Z, (LIGHT - p).normalize())
}

fn integral(map: &ShadowMap) -> f32 {
    (-64..=64).map(|i| blocked(map, i as f32 * 0.25, 0.0)).sum::<f32>() * 0.25
}

#[test]
fn a_broad_part_cannot_erase_a_wire_as_it_moves() {
    let plate = strip(48.0, 20.0, 2.0);
    for dx in [-0.5, -0.13, 0.0, 0.37, 0.5] {
        let meshes = [plate.clone(), strip(dx, 0.5, 2.0)];
        let combined = shadow(&[join(&meshes)], None);
        let separate = shadow(&meshes, None);
        assert!((integral(&combined) - 0.5).abs() < 0.002);
        for i in -32..=136 {
            let x = i as f32 * 0.5;
            assert!((blocked(&combined, x, 0.0) - blocked(&separate, x, 0.0)).abs() < 0.0001);
        }
    }
}

#[test]
fn crossing_two_texels_keeps_the_integral_continuous() {
    for width in [1.74, 1.76, 2.0, 2.25, 2.5] {
        for dx in [0.0, 0.25, 0.5, 0.75] {
            let sum = integral(&shadow(&[strip(dx, width, 2.0)], None));
            assert!((sum - width).abs() < 0.002, "width {width} at {dx}, got {sum}");
        }
    }
}

#[test]
fn a_wider_edge_moves_towards_centre_sampling_gradually() {
    // At 2.75 texels the outer cells are one quarter covered by the
    // centred footprint of side 0.5. At a half-step the same edge fills it.
    for (dx, expected) in [(0.0, 2.5), (0.5, 3.0)] {
        let sum = integral(&shadow(&[strip(dx, 2.75, 2.0)], None));
        assert!((sum - expected).abs() < 0.002, "at {dx}, got {sum}");
    }
}

#[test]
fn overlapping_parts_keep_their_depth_and_shell_opacity() {
    let mut wire = Primitive::Cylinder { vertices: 32, radius: TEXEL * 0.125, depth: 2.4, fill: Fill::Ngon }.build().unwrap();
    for v in &mut wire.positions {
        *v = Vec3::new(v.x, -v.z, 2.0 + v.y);
    }
    let pieces = [wire, strip(0.0, 0.5, 0.5)];
    let mut joined = join(&pieces);
    joined.faces.rotate_right(1);
    for alpha in [None, Some(0.5)] {
        let separate = shadow(&pieces, alpha);
        let together = shadow(std::slice::from_ref(&joined), alpha);
        for z in [0.0, 1.0, 2.75] {
            let mut total = 0.0;
            for i in -40..=40 {
                let x = i as f32 * 0.25;
                let got = blocked(&together, x, z);
                total += got;
                assert!((got - blocked(&separate, x, z)).abs() < 0.0001, "at {x}, {z}");
            }
            if z < 2.0 {
                assert!(total > 0.5);
            } else {
                assert_eq!(total, 0.0);
            }
        }
    }
}

#[test]
fn a_contact_strip_fills_the_cells_between_its_edges() {
    for at in [-5.0, 5.0] {
        let mesh = strip(at, 2.0, 0.04);
        for alpha in [None, Some(0.5)] {
            let map = shadow(std::slice::from_ref(&mesh), alpha);
            assert_eq!(blocked(&map, at, 0.0), alpha.unwrap_or(1.0));
            assert_eq!(blocked(&map, at - 2.0, 0.0), 0.0);
            assert_eq!(blocked(&map, at + 2.0, 0.0), 0.0);
        }
    }
}

#[test]
fn dense_ribbons_still_cover_fractions_of_a_texel() {
    // A short strip across the map centre and many disconnected strips well to the right.
    let mut pieces = vec![strip(0., 0.25, 2.)];
    for i in 0..9000 {
        let mut other = strip(50. + (i % 60) as f32 * 0.5, 0.25, 2.);
        for v in &mut other.positions {
            v.y = v.y * 0.002 + ((i / 60) as f32 - 75.) * 0.01;
        }
        pieces.push(other);
    }
    let map = shadow(&[join(&pieces)], None);
    let sum = integral(&map);
    assert!((sum - 0.25).abs() < 0.002, "integral {sum}");
}
