//! Booleans that must stay exact over chains of cuts, with cutters whose parts overlap, and with
//! operands made from filled curves or wound inside out: the volume each cut removes is the
//! cutter's share, and every result is a closed, outward-facing solid.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::csg::Operation;
use kition_scene_model::curve::{Dimensions, FillMode};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::modifiers::boundary_edges;
use kition_scene_model::scene::euler_matrix;
use kition_scene_model::{ControlPoint, Curve, Mesh, Primitive, Spline};

fn volume(mesh: &Mesh) -> f64 {
    mesh.triangles()
        .iter()
        .map(|(triangle, _)| {
            let [a, b, c] = triangle.map(|index| mesh.positions[index as usize].as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

fn placed(mut mesh: Mesh, location: [f32; 3], rotation_degrees: [f32; 3]) -> Mesh {
    let rotation = Vec3::from(rotation_degrees.map(f32::to_radians));
    mesh.transform(Mat4::from_translation(Vec3::from(location)) * Mat4::from_mat3(euler_matrix(rotation)));
    mesh
}

fn cylinder(vertices: u32, radius: f32, depth: f32) -> Mesh {
    Primitive::Cylinder { vertices, radius, depth, fill: kition_scene_model::Fill::Ngon }.build().unwrap()
}

/// A closed 2D curve of poly splines, filled on both sides and extruded by `extrude`.
fn prism(outlines: &[Vec<[f32; 2]>], extrude: f32) -> Mesh {
    let splines = outlines
        .iter()
        .map(|points| Spline::Poly { points: points.iter().map(|[x, y]| ControlPoint::at(Vec3::new(*x, *y, 0.0))).collect(), cyclic: true })
        .collect();
    Curve { splines, dimensions: Dimensions::Flat, fill_mode: FillMode::Both, extrude, ..Curve::default() }.to_mesh()
}

/// The report's window cutter: a 0.6 wide arch, flat at the bottom, round at the top.
fn arch_cutter() -> Mesh {
    let mut points = vec![[-0.3, -0.5], [0.3, -0.5], [0.3, 0.5]];
    for step in 1..12 {
        let angle = std::f32::consts::PI * step as f32 / 12.0;
        points.push([0.3 * angle.cos(), 0.5 + 0.3 * angle.sin()]);
    }
    points.push([-0.3, 0.5]);
    prism(&[points], 0.25)
}

/// The six window placements around the drum, as in the report.
fn window_places() -> Vec<([f32; 3], [f32; 3])> {
    (0..6)
        .map(|k| {
            let angle = 15.0 + 60.0 * k as f32;
            let radians = angle.to_radians();
            ([2.35 * radians.cos(), 2.35 * radians.sin(), 2.55], [90.0, 0.0, angle + 90.0])
        })
        .collect()
}

fn drum() -> Mesh {
    placed(cylinder(48, 2.35, 3.1), [0.0, 0.0, 2.53], [0.0; 3])
}

fn assert_closed(mesh: &Mesh, what: &str) {
    assert!(boundary_edges(mesh).is_empty(), "{what}: {} open edges", boundary_edges(mesh).len());
    mesh.validate().unwrap();
}

fn difference(a: &Mesh, b: &Mesh, what: &str) -> Mesh {
    let out = kition_scene_model::csg::try_boolean(a, b, Operation::Difference).unwrap_or_else(|error| panic!("{what}: {error}"));
    assert_closed(&out, what);
    out
}

fn joined(parts: &[Mesh]) -> Mesh {
    let mut out = Mesh::default();
    for part in parts {
        out.append(part);
    }
    out
}

/// Cuts the drum with each cutter in turn: every cut must take the same volume (the windows sit
/// alike on the 48-gon), and leave a closed mesh for the next.
fn cut_one_by_one(cutter: &Mesh) -> (Mesh, Vec<f64>) {
    let mut out = drum();
    let mut volumes = vec![volume(&out)];
    for (k, (location, rotation)) in window_places().into_iter().enumerate() {
        out = difference(&out, &placed(cutter.clone(), location, rotation), &format!("cut {}", k + 1));
        volumes.push(volume(&out));
    }
    (out, volumes)
}

fn assert_even_steps(volumes: &[f64], what: &str) {
    let first = volumes[0] - volumes[1];
    assert!(first > 0.01, "{what}: the first cut removed {first}");
    for (k, pair) in volumes.windows(2).enumerate() {
        let step = pair[0] - pair[1];
        assert!((step - first).abs() < 1e-3, "{what}: cut {} removed {step}, the first {first} ({volumes:?})", k + 1);
    }
}

#[test]
fn chained_cuts_with_curve_cutters_all_take_effect() {
    let (_, volumes) = cut_one_by_one(&arch_cutter());
    // The reference solver: 53.63 → 53.45 → 53.27 → 53.10 → 52.92 → 52.74 → 52.5625.
    assert!((volumes[0] - 53.6298).abs() < 1e-3 && (volumes[6] - 52.5625).abs() < 1e-3, "{volumes:?}");
    assert_even_steps(&volumes, "arch cutters");
}

#[test]
fn chained_cuts_with_cylinder_cutters_all_take_effect() {
    let (_, volumes) = cut_one_by_one(&cylinder(16, 0.3, 1.2));
    assert_even_steps(&volumes, "cylinder cutters");
}

#[test]
fn a_joined_cutter_takes_what_its_parts_take_one_by_one() {
    let (_, volumes) = cut_one_by_one(&arch_cutter());
    let cutters: Vec<Mesh> = window_places().into_iter().map(|(location, rotation)| placed(arch_cutter(), location, rotation)).collect();
    let once = difference(&drum(), &joined(&cutters), "joined cutters");
    assert!((volume(&once) - volumes[6]).abs() < 1e-3, "joined {} against one by one {}", volume(&once), volumes[6]);
}

/// The report's arcade: a ring (radius 1.75 to 2.15, 0.75 high) and eight radial cylinders whose
/// inner ends overlap one another inside the ring's hole.
fn arcade() -> (Mesh, Vec<Mesh>) {
    let circle = |radius: f32| -> Vec<[f32; 2]> {
        (0..64)
            .map(|k| {
                let angle = std::f32::consts::TAU * k as f32 / 64.0;
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect()
    };
    let ring = placed(prism(&[circle(2.15), circle(1.75)], 0.375), [0.0, 0.0, 3.425], [0.0; 3]);
    let arches = (0..8)
        .map(|k| {
            let angle = 22.5 + 45.0 * k as f32;
            let radians = angle.to_radians();
            placed(cylinder(24, 0.62, 1.2), [1.95 * radians.cos(), 1.95 * radians.sin(), 3.05], [0.0, 90.0, angle])
        })
        .collect();
    (ring, arches)
}

#[test]
fn a_cutter_whose_parts_overlap_cuts_as_their_union() {
    let (ring, arches) = arcade();
    assert!((volume(&ring) - 3.6698).abs() < 2e-3, "ring {}", volume(&ring));
    let once = difference(&ring, &joined(&arches), "eight joined arches");
    // The reference solver, cutting the arches one by one: 1.7361.
    assert!((volume(&once) - 1.7361).abs() < 2e-3, "eight joined arches leave {}", volume(&once));
    let neighbours = difference(&ring, &joined(&arches[..2]), "two neighbouring arches");
    let apart = difference(&ring, &joined(&[arches[0].clone(), arches[2].clone()]), "two arches apart");
    assert!((volume(&neighbours) - volume(&apart)).abs() < 1e-3, "neighbours {} against apart {}", volume(&neighbours), volume(&apart));
}

/// A rounded rectangle (23.75 × 13.25) with a rounded slot through it, as the report's ring.
fn slotted_plate(reverse_outer: bool, reverse_hole: bool) -> Vec<Vec<[f32; 2]>> {
    let rounded = |half: [f32; 2], radius: f32| -> Vec<[f32; 2]> {
        let mut points = Vec::new();
        for (corner, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
            let centre = [sx * (half[0] - radius), sy * (half[1] - radius)];
            for step in 0..=8 {
                let angle = std::f32::consts::FRAC_PI_2 * (corner as f32 + step as f32 / 8.0);
                points.push([centre[0] + radius * angle.cos(), centre[1] + radius * angle.sin()]);
            }
        }
        points
    };
    let mut outer = rounded([11.875, 6.625], 5.875);
    let mut hole = rounded([11.375, 6.125], 5.375);
    if reverse_outer {
        outer.reverse();
    }
    if reverse_hole {
        hole.reverse();
    }
    vec![outer, hole]
}

#[test]
fn a_filled_extruded_curve_with_a_hole_is_a_closed_outward_solid() {
    let mut reference = None;
    for (reverse_outer, reverse_hole) in [(false, false), (true, false), (false, true), (true, true)] {
        let what = format!("outer reversed {reverse_outer}, hole reversed {reverse_hole}");
        let plate = placed(prism(&slotted_plate(reverse_outer, reverse_hole), 0.11), [0.0, 0.0, 0.07], [0.0; 3]);
        assert_closed(&plate, &what);
        let solid = volume(&plate);
        assert!(solid > 6.0 && solid < 7.5, "{what}: volume {solid}");
        assert!((solid - *reference.get_or_insert(solid)).abs() < 1e-4, "{what}: volume {solid}");
        // Every face points out: the solid's own winding, with no recalculation.
        let mut turned = plate.clone();
        kition_scene_model::ops::recalculate_outside(&mut turned);
        assert_eq!(turned.faces, plate.faces, "{what}: faces were not all facing out");
        // A box through one side takes a piece out and adds nothing.
        let mut cutter = Primitive::Cube { size: 1.0 }.build().unwrap();
        cutter.transform(Mat4::from_translation(Vec3::new(1.775, -6.6, 0.5)) * Mat4::from_scale(Vec3::new(8.05, 1.2, 3.0)));
        let cut = difference(&plate, &cutter, &what);
        let (before, after) = (plate.bounds(Mat4::IDENTITY), cut.bounds(Mat4::IDENTITY));
        assert!(volume(&cut) < solid - 0.1 && volume(&cut) > solid - 2.0, "{what}: {solid} became {}", volume(&cut));
        assert!((after.size().z - 0.22).abs() < 1e-4 && after.min.abs_diff_eq(before.min, 1e-4), "{what}: {before:?} became {after:?}");
    }
}

fn cube(size: f32, centre: Vec3) -> Mesh {
    let mut mesh = Primitive::Cube { size }.build().unwrap();
    mesh.transform(Mat4::from_translation(centre));
    mesh
}

#[test]
fn inputs_wound_inside_out_or_inconsistently_are_read_as_the_solid_they_bound() {
    let slab = cube(4.0, Vec3::new(0.0, 0.0, 2.5));
    let expected = volume(&difference(&cube(2.0, Vec3::ZERO), &slab, "plain"));
    let mut inside_out = cube(2.0, Vec3::ZERO);
    inside_out.flip_all();
    assert!(volume(&inside_out) < 0.0);
    assert!((volume(&difference(&inside_out, &slab, "inside out")) - expected).abs() < 1e-5);
    let mut mixed = cube(2.0, Vec3::ZERO);
    for face in mixed.faces.iter_mut().step_by(2) {
        face.reverse();
    }
    assert!((volume(&difference(&mixed, &slab, "mixed winding")) - expected).abs() < 1e-5);
    let mut flipped_slab = slab.clone();
    flipped_slab.flip_all();
    assert!((volume(&difference(&cube(2.0, Vec3::ZERO), &flipped_slab, "cutter inside out")) - expected).abs() < 1e-5);
}

#[test]
fn a_hollow_solid_keeps_its_cavity_however_the_cavity_is_wound() {
    // A 4-cube with a 2-cube cavity (volume 56), cut in half by a slab: 28.
    let half = cube(8.0, Vec3::new(0.0, 0.0, 4.0));
    for cavity_inward in [true, false] {
        let mut cavity = cube(2.0, Vec3::ZERO);
        if cavity_inward {
            cavity.flip_all();
        }
        let hollow = joined(&[cube(4.0, Vec3::ZERO), cavity]);
        let out = difference(&hollow, &half, &format!("cavity wound inward {cavity_inward}"));
        assert!((volume(&out) - 28.0).abs() < 1e-4, "cavity wound inward {cavity_inward}: {}", volume(&out));
    }
}

#[test]
fn overlapping_pieces_of_the_first_mesh_count_once() {
    let pair = joined(&[cube(2.0, Vec3::ZERO), cube(2.0, Vec3::ONE)]);
    let far = cube(1.0, Vec3::splat(10.0));
    assert!((volume(&difference(&pair, &far, "overlapping first mesh")) - 15.0).abs() < 1e-4);
    let union = kition_scene_model::csg::try_boolean(&pair, &far, Operation::Union).unwrap();
    assert!((volume(&union) - 16.0).abs() < 1e-4);
    let intersect = kition_scene_model::csg::try_boolean(&cube(4.0, Vec3::ZERO), &pair, Operation::Intersect).unwrap();
    assert_closed(&intersect, "intersect with overlapping pieces");
    assert!((volume(&intersect) - 15.0).abs() < 1e-4, "{}", volume(&intersect));
}

#[test]
fn an_open_mesh_is_refused_with_its_open_edges() {
    let mut open = cube(2.0, Vec3::ZERO);
    open.faces.pop();
    let error = kition_scene_model::csg::try_boolean(&cube(2.0, Vec3::ONE), &open, Operation::Difference).unwrap_err();
    assert_eq!(error, kition_scene_model::csg::BooleanError::Open { input: kition_scene_model::csg::Input::Second, edges: 4 });
    // Coincident points (a mesh split along its seams) are joined first.
    let mut split = Mesh::default();
    let whole = cube(2.0, Vec3::ZERO);
    for face in &whole.faces {
        let first = split.vertex_count();
        split.positions.extend(face.iter().map(|index| whole.positions[*index as usize]));
        split.faces.push((first..first + face.len() as u32).collect());
    }
    assert!((volume(&difference(&split, &cube(2.0, Vec3::ONE), "split along seams")) - 7.0).abs() < 1e-5);
}

/// One operand of the fixture: `{"positions": [[x, y, z]…], "faces": [[i…]…]}`.
fn fixture_mesh(value: &serde_json::Value) -> Mesh {
    let positions = value["positions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|point| Vec3::new(point[0].as_f64().unwrap() as f32, point[1].as_f64().unwrap() as f32, point[2].as_f64().unwrap() as f32))
        .collect();
    Mesh { positions, faces: serde_json::from_value(value["faces"].clone()).unwrap(), ..Mesh::default() }
}

#[test]
fn a_sliver_left_by_an_earlier_cut_is_no_solid_of_its_own() {
    // The report's drum after five window cuts (made through the scene, with welded cutters)
    // and the sixth cutter. The fifth cut left a closed sliver a quarter of a millimetre across
    // (1e-14 in volume) on the drum; read as a solid of its own, it made the sixth cut fail.
    let fixture: serde_json::Value = serde_json::from_str(include_str!("fixtures/drum-sixth-cut.json")).unwrap();
    let (drum, cutter) = (fixture_mesh(&fixture["a"]), fixture_mesh(&fixture["b"]));
    let out = difference(&drum, &cutter, "sixth cut");
    // The reference solver: 52.7404 → 52.5625.
    assert!((volume(&drum) - 52.7404).abs() < 1e-3 && (volume(&out) - 52.5625).abs() < 1e-3, "{} → {}", volume(&drum), volume(&out));
}
