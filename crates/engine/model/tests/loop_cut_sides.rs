//! A loop follows the quad strip even when the opposite endpoints have different index orders.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Mesh, ShapeKey, VertexGroup, knife, ops, ops_topology};

fn panel() -> Mesh {
    Mesh { positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y], faces: vec![vec![0, 1, 2, 3]], ..Mesh::default() }
}

#[test]
fn loop_cut_slides_from_the_seed_in_both_directions() {
    for flip in [false, true] {
        let mut mesh = panel();
        mesh.positions.extend([2.0 * Vec3::Y, Vec3::X + 2.0 * Vec3::Y]);
        mesh.faces.push(if flip { vec![4, 5, 2, 3] } else { vec![3, 2, 5, 4] });
        // The lower-numbered end of the middle edge is on the right.
        let made = ops::loop_cut(&mut mesh, (2, 3), 1, 0.25).unwrap();
        assert_eq!(made.len(), 3);
        for v in made {
            assert_eq!(mesh.positions[v as usize].x, 0.75, "a cut changed sides on the strip");
        }
        mesh.validate().unwrap();
    }
}

#[test]
fn loop_cut_closed_ring_keeps_a_level_cut_across_scrambled_indices() {
    let mut mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::Z, Vec3::X + Vec3::Z, Vec3::X, Vec3::Y, Vec3::Y + Vec3::Z],
        faces: vec![vec![0, 3, 2, 1], vec![3, 4, 5, 2], vec![4, 0, 1, 5]],
        ..Mesh::default()
    };
    let made = ops::loop_cut(&mut mesh, (0, 1), 1, 0.25).unwrap();
    assert_eq!(made.len(), 3);
    assert!(made.iter().all(|&v| mesh.positions[v as usize].z == 0.25));
    assert_eq!(mesh.faces.len(), 6);
    mesh.validate().unwrap();
}

fn panels() -> Mesh {
    let mut mesh = panel();
    mesh.positions.extend_from_within(..);
    mesh.faces.push(vec![4, 5, 6, 7]);
    mesh.uvs = [0.0, 2.0].map(|offset| mesh.positions[..4].iter().map(|v| v.truncate() + Vec2::X * offset).collect()).to_vec();
    mesh.hidden = vec![false, true];
    mesh.face_sets = vec![7, 9];
    mesh.seams = vec![[0, 1], [4, 5]];
    mesh.pinned = vec![0, 6];
    mesh.mask = vec![0.5, 0.5, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0];
    mesh.groups.push(VertexGroup { name: "back".into(), weights: mesh.mask.clone() });
    mesh.shape_keys.push(ShapeKey { name: "lift".into(), offsets: mesh.mask.iter().map(|&w| Vec3::Z * w).collect(), value: 0.5 });
    mesh
}

#[test]
fn loop_cut_keeps_paint_seams_and_deformation_on_the_cut_panel() {
    for (cuts, factor) in [(1, 0.0), (1, 0.25), (1, 1.0), (3, 0.5)] {
        let mut mesh = panels();
        let before = mesh.clone();
        let made = ops::loop_cut(&mut mesh, (4, 5), cuts, factor).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.pinned, before.pinned);
        assert_eq!(&mesh.mask[..8], &before.mask);
        assert_eq!(mesh.uvs[0], before.uvs[0]);
        assert_eq!(mesh.seams.len(), cuts as usize + 2);
        assert!(mesh.seams.contains(&[0, 1]));
        assert_eq!(mesh.face_sets[0], 7);
        assert!(!mesh.hidden[0]);
        for face in 1..mesh.faces.len() {
            assert_eq!(mesh.face_sets[face], 9);
            assert!(mesh.hidden[face]);
            for (&v, uv) in mesh.faces[face].iter().zip(&mesh.uvs[face]) {
                assert_eq!(*uv, mesh.positions[v as usize].truncate() + Vec2::X * 2.0);
            }
        }
        for v in made {
            let i = v as usize;
            let x = mesh.positions[i].x;
            assert_eq!(mesh.mask[i], x);
            assert_eq!(mesh.groups[0].weights[i], x);
            assert_eq!(mesh.shape_keys[0].offsets[i], Vec3::Z * x);
        }
    }
}

#[test]
fn loop_cut_interpolates_each_uv_border_at_the_open_end() {
    let mut mesh = panel();
    mesh.positions.push(-Vec3::Y);
    mesh.faces.push(vec![1, 0, 4]);
    mesh.uvs = vec![vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y], vec![Vec2::X * 5.0, Vec2::X * 3.0, Vec2::Y]];
    ops::loop_cut(&mut mesh, (0, 1), 1, 0.25).unwrap();
    assert_eq!(mesh.uvs[0][1], Vec2::X * 0.25);
    assert_eq!(mesh.faces[2], [1, 5, 0, 4]);
    assert_eq!(mesh.uvs[2][1], Vec2::X * 3.5);
    mesh.validate().unwrap();
}

#[test]
fn loop_cut_rejects_missing_endpoints_before_appending_vertices() {
    let mut mesh = panel();
    mesh.faces[0][2] = mesh.vertex_count();
    let before = mesh.clone();
    assert!(ops::loop_cut(&mut mesh, (0, 1), 1, 0.5).is_err());
    assert_eq!(mesh, before);
    let mut valid = panels();
    let before = valid.clone();
    assert!(ops::loop_cut(&mut valid, (4, 5), 0, 0.5).is_err());
    assert_eq!(valid, before);
}

#[test]
fn loop_cut_does_not_sample_the_panel_in_front() {
    let mut mesh = panels();
    ops::loop_cut(&mut mesh, (4, 5), 1, 0.25).unwrap();
    assert_eq!(mesh.face_sets, [7, 9, 9]);
    assert_eq!(mesh.hidden, [false, true, true]);
    assert_eq!(&mesh.mask[8..], &[0.25, 0.25]);
    assert_eq!(mesh.uvs[1][1], Vec2::X * 2.25);
}

#[test]
fn loop_cut_rejection_keeps_coincident_pins_and_weights() {
    let mut mesh = panels();
    let before = mesh.clone();
    assert!(ops::loop_cut(&mut mesh, (4, 5), 1, f32::NAN).is_err());
    assert_eq!(mesh, before);
}

fn cut_strip(width: f32, gap: f32, cuts: u32) -> Mesh {
    let mut mesh = panel();
    mesh.positions.extend([Vec3::X + 2.0 * Vec3::Y, 2.0 * Vec3::Y]);
    mesh.faces.push(vec![3, 2, 4, 5]);
    mesh.uvs = mesh
        .faces
        .iter()
        .zip([0.0, gap])
        .map(|(face, offset)| {
            face.iter()
                .map(|&v| {
                    let point = mesh.positions[v as usize];
                    Vec2::new((1.0 - point.x) * width + offset, point.y)
                })
                .collect()
        })
        .collect();
    mesh.pinned = vec![2];
    ops::loop_cut(&mut mesh, (2, 3), cuts, 0.1).unwrap();
    mesh
}

#[test]
fn loop_cut_keeps_shared_uvs_identical_in_both_corner_orders() {
    for cuts in [1, 2, 4] {
        for width in [1.0, 64.0] {
            let mesh = cut_strip(width, 0.0, cuts);
            let shared = mesh.positions.iter().enumerate().skip(6).filter(|(_, p)| p.y == 1.0);
            assert_eq!(shared.clone().count(), cuts as usize);
            for (i, point) in shared {
                let mut corners = Vec::new();
                for (face, row) in mesh.faces.iter().zip(&mesh.uvs) {
                    for (&vertex, &uv) in face.iter().zip(row) {
                        if vertex as usize == i {
                            corners.push(uv);
                        }
                    }
                }
                assert_eq!(corners.len(), 4);
                assert!(corners.iter().all(|&uv| uv == corners[0]), "shared vertex at {point:?}: {corners:?}");
            }
        }
    }
}

#[test]
fn loop_cut_keeps_live_unwrap_on_the_original_islands() {
    use kition_scene_model::unwrap::{Method, live_unwrap};
    for cuts in [1, 2] {
        for (gap, islands) in [(0.0, 1), (2.0, 2)] {
            let before = cut_strip(64.0, gap, cuts);
            let mut mesh = before.clone();
            for (face, row) in mesh.faces.iter().zip(&mut mesh.uvs) {
                for (&vertex, uv) in face.iter().zip(row) {
                    if vertex == 2 {
                        uv.x += 0.25;
                    }
                }
            }
            let moved = live_unwrap(&mut mesh, &before, &[2].into(), Method::AngleBased, 1).unwrap();
            assert_eq!(moved, islands, "{cuts} cuts, UV gap {gap}");
        }
    }
}

fn crossing_patch() -> Mesh {
    // A flat patch with a strip that goes up, around the corner and back across its first quad.
    Mesh {
        positions: [(0, 0), (3, 0), (3, 3), (0, 3), (3, 5), (0, 6), (5, 3), (6, 0), (6, 6), (9, 9)]
            .into_iter()
            .map(|(x, y)| Vec3::new(x as f32, y as f32, 0.))
            .collect(),
        faces: vec![vec![0, 1, 2, 3], vec![3, 2, 4, 5], vec![5, 4, 8, 9], vec![9, 8, 6, 7], vec![7, 6, 2, 1], vec![2, 6, 8, 4]],
        face_sets: vec![7, 1, 1, 1, 1, 2],
        hidden: vec![true, false, false, false, false, false],
        seams: vec![[1, 2]],
        pinned: vec![0, 3],
        ..Mesh::default()
    }
}

#[test]
fn loop_cut_connects_both_passes_through_the_same_quad() {
    let mut patch = crossing_patch();
    patch.uvs = patch
        .faces
        .iter()
        .enumerate()
        .map(|(i, face)| face.iter().map(|&v| patch.positions[v as usize].truncate() + Vec2::splat(if i == 0 { 10. } else { 0. })).collect())
        .collect();
    patch.mask = patch.positions.iter().map(|p| (p.x + p.y) / 18.).collect();
    patch.groups.push(VertexGroup { name: "patch".into(), weights: patch.mask.clone() });
    patch.shape_keys.push(ShapeKey { name: "wave".into(), offsets: patch.positions.clone(), value: 0.5 });
    for seed in [(0, 1), (8, 9), (0, 3)] {
        for cuts in [1, 2, 4] {
            let mut mesh = patch.clone();
            let made = ops::loop_cut(&mut mesh, seed, cuts, 0.25).unwrap();
            let n = cuts as usize;
            assert_eq!(made.len(), 7 * n + n * n, "missing crossing vertices at {seed:?}");
            assert_eq!(mesh.faces.len(), (n + 1) * (n + 1) + 4 * (n + 1) + 1);
            assert!(mesh.faces.iter().all(|f| f.len() == 4));
            assert_eq!(mesh.pinned, patch.pinned);
            assert_eq!(mesh.seams.len(), n + 1);
            let mut inside = 0;
            for vertex in made {
                let v = vertex as usize;
                let p = mesh.positions[v];
                if p.x > 0. && p.y > 0. && p.x < 3. && p.y < 3. {
                    inside += 1;
                    // Every new interior point must meet both cuts exactly, including a slide.
                    let border = &mesh.positions[10..10 + 7 * n];
                    assert!(border.iter().any(|q| q.y == 0. && (q.x - p.x).abs() < 1e-6));
                    assert!(border.iter().any(|q| q.x == 0. && (q.y - p.y).abs() < 1e-6));
                    assert_eq!(mesh.faces.iter().filter(|f| f.contains(&vertex)).count(), 4);
                    assert!((mesh.mask[v] - (p.x + p.y) / 18.).abs() < 1e-6);
                    assert_eq!(mesh.groups[0].weights[v], mesh.mask[v]);
                    assert_eq!(mesh.shape_keys[0].offsets[v], p);
                }
            }
            assert_eq!(inside, n * n);
            for i in 0..(n + 1) * (n + 1) {
                assert!(mesh.hidden[i]);
                assert_eq!(mesh.face_sets[i], 7);
                assert!(mesh.face_normal(&mesh.faces[i]).z > 0.);
                for (&v, uv) in mesh.faces[i].iter().zip(&mesh.uvs[i]) {
                    assert!((*uv - mesh.positions[v as usize].truncate() - Vec2::splat(10.)).length() < 3e-6);
                }
            }
            mesh.validate().unwrap();
        }
    }
}

#[test]
fn loop_cut_crossing_on_a_half_twist_meets_the_sliding_cut() {
    let patch = crossing_patch();
    let mut mesh = Mesh { positions: patch.positions, faces: patch.faces, ..Mesh::default() };
    // Join the two open ends so the strip returns across the first face with a twist.
    mesh.positions.extend([Vec3::new(-1., 0., 2.), Vec3::new(0., -1., 2.)]);
    mesh.faces.extend([vec![3, 0, 10, 11], vec![10, 11, 0, 1]]);
    mesh.faces.rotate_left(1);
    let (path, closed) = ops::loop_cut_path(&mesh, (0, 3)).unwrap();
    assert!(closed);
    assert_eq!(path.last(), Some(&(3, 0)));
    let made = ops::loop_cut(&mut mesh, (0, 3), 1, 0.25).unwrap();
    // At x = 2.25 the diagonal from (0, .75) to (3, 2.25) reaches y = 1.875.
    let point = Vec3::new(2.25, 1.875, 0.);
    assert!(made.iter().any(|&v| mesh.positions[v as usize] == point));
    mesh.validate().unwrap();
}

// Dissolving a cut joins existing corners, even when the original charts overlap in 3D.
#[test]
fn dissolve_cut_restores_the_full_uv_outline() {
    let mut mesh = panel();
    let chart = [Vec2::ZERO, Vec2::X * 7., Vec2::ONE, Vec2::Y * 3.];
    mesh.uvs = vec![chart.to_vec()];
    let cut = ops::loop_cut(&mut mesh, (0, 1), 1, 0.25).unwrap();
    ops_topology::dissolve_edges(&mut mesh, &[(cut[1], cut[0])]).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.faces[0].len(), 4);
    for (&v, uv) in mesh.faces[0].iter().zip(&mesh.uvs[0]) {
        assert_eq!(*uv, chart[v as usize], "corner {v}");
    }
}

#[test]
fn dissolve_parallel_cuts_keeps_the_panels_separate() {
    for cuts in [1, 3] {
        let mut mesh = panels();
        let before = mesh.clone();
        ops::loop_cut(&mut mesh, (4, 5), cuts, 0.25).unwrap();
        let edges: Vec<_> = mesh
            .edges()
            .into_iter()
            .filter(|&[a, b]| a >= 8 && mesh.positions[a as usize].y != mesh.positions[b as usize].y)
            .map(|[a, b]| (b, a))
            .rev()
            .collect();
        assert_eq!(edges.len(), cuts as usize);
        ops_topology::dissolve_edges(&mut mesh, &edges).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.positions, before.positions);
        assert_eq!(mesh.face_sets, before.face_sets);
        assert_eq!(mesh.hidden, before.hidden);
        assert_eq!(mesh.mask, before.mask);
        assert_eq!(mesh.groups, before.groups);
        assert_eq!(mesh.shape_keys, before.shape_keys);
        assert_eq!(mesh.pinned, before.pinned);
        assert_eq!(mesh.seams, before.seams);
        assert_eq!(mesh.uvs[0], before.uvs[0]);
        for (&v, uv) in mesh.faces[1].iter().zip(&mesh.uvs[1]) {
            assert_eq!(*uv, before.uvs[1][v as usize - 4]);
        }
    }
}

#[test]
fn dissolve_faces_then_boundary_vertices_keeps_each_surviving_corner() {
    let mut mesh = panels();
    let before = mesh.clone();
    let cut = ops::loop_cut(&mut mesh, (4, 5), 1, 0.25).unwrap();
    assert_eq!(ops_topology::dissolve_faces(&mut mesh, &[2, 1]).unwrap(), [1]);
    assert_eq!(mesh.faces[1].len(), 6);
    for (&v, uv) in mesh.faces[1].iter().zip(&mesh.uvs[1]) {
        assert_eq!(*uv, mesh.positions[v as usize].truncate() + Vec2::X * 2.);
    }
    ops_topology::dissolve_vertices(&mut mesh, &cut.into_iter().collect()).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh, before);
}

#[test]
fn dissolve_fan_keeps_the_outer_uvs_and_renumbers_later_vertices() {
    let mut mesh = panels();
    mesh.positions.insert(4, Vec3::new(0.5, 0.5, 0.));
    mesh.faces = vec![vec![0, 1, 4], vec![5, 6, 7, 8], vec![1, 2, 4], vec![2, 3, 4], vec![3, 0, 4]];
    let front = mesh.uvs[0].clone();
    let back = mesh.uvs[1].clone();
    mesh.uvs = mesh.faces.iter().map(|face| face.iter().map(|&v| mesh.positions[v as usize].truncate()).collect()).collect();
    mesh.uvs[1] = back.clone();
    mesh.face_sets = vec![7, 9, 7, 7, 7];
    mesh.hidden = vec![false, true, false, false, false];
    mesh.pinned = vec![0, 4, 7];
    mesh.seams = vec![[0, 1], [0, 4], [5, 6]];
    mesh.mask.insert(4, 0.75);
    mesh.groups[0].weights.insert(4, 0.75);
    mesh.shape_keys[0].offsets.insert(4, Vec3::Z * 0.75);
    mesh.validate().unwrap();
    ops_topology::dissolve_vertices(&mut mesh, &[4].into()).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.uvs, [back, front]);
    assert_eq!(mesh.face_sets, [9, 7]);
    assert_eq!(mesh.hidden, [true, false]);
    let before = panels();
    assert_eq!(mesh.pinned, before.pinned);
    assert_eq!(mesh.seams, before.seams);
    assert_eq!(mesh.groups, before.groups);
    assert_eq!(mesh.shape_keys, before.shape_keys);
    assert_eq!(mesh.mask, before.mask);
}

#[test]
fn dissolve_rejected_or_unshared_elements_leave_both_panels_alone() {
    let mut mesh = panels();
    let before = mesh.clone();
    assert!(ops_topology::dissolve_faces(&mut mesh, &[99]).is_err());
    assert_eq!(mesh, before);
    assert!(ops_topology::dissolve_vertices(&mut mesh, &[99].into()).is_err());
    assert_eq!(mesh, before);
    ops_topology::dissolve_edges(&mut mesh, &[(0, 1)]).unwrap();
    assert_eq!(mesh, before);
    assert!(ops_topology::dissolve_faces(&mut mesh, &[0, 1]).unwrap().is_empty());
    assert_eq!(mesh, before);
}

#[test]
fn dissolve_face_groups_keep_the_uv_on_each_outgoing_boundary_edge() {
    // The two triangles disagree at the diagonal. Each remaining edge has just one source.
    let mut mesh = panels();
    mesh.faces = vec![vec![0, 1, 2], vec![0, 2, 3], vec![4, 5, 6], vec![4, 6, 7]];
    mesh.face_sets = vec![7, 7, 9, 9];
    mesh.hidden = vec![false, false, true, true];
    mesh.uvs = (0..4).map(|f| (0..3).map(|i| Vec2::new(f as f32, i as f32)).collect()).collect();
    let before = mesh.clone();
    assert_eq!(ops_topology::dissolve_faces(&mut mesh, &[3, 1, 0, 2, 1]).unwrap(), [0, 1]);
    mesh.validate().unwrap();
    assert_eq!(mesh.faces, panels().faces);
    assert_eq!(mesh.face_sets, [7, 9]);
    assert_eq!(mesh.hidden, [false, true]);
    for (face, pair) in mesh.uvs.iter().zip(before.uvs.as_chunks::<2>().0) {
        assert_eq!(face, &[pair[0][0], pair[0][1], pair[1][1], pair[1][2]]);
    }
}

#[test]
fn dissolve_triangle_does_not_paint_its_neighbours_edge() {
    let mut mesh = panel();
    mesh.faces = vec![vec![0, 1, 2], vec![0, 2, 3]];
    mesh.seams = vec![[0, 1], [1, 2]];
    mesh.face_sets = vec![7, 9];
    mesh.hidden = vec![false, true];
    mesh.uvs = vec![vec![Vec2::ZERO; 3], vec![Vec2::X; 3]];
    ops_topology::dissolve_vertices(&mut mesh, &[1].into()).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.faces, [vec![0, 1, 2]]);
    assert!(mesh.seams.is_empty());
    assert_eq!(mesh.face_sets, [9]);
    assert_eq!(mesh.hidden, [true]);
    assert_eq!(mesh.uvs, [vec![Vec2::X; 3]]);
}

#[test]
fn edit_cut_slides_only_the_chosen_panel_along_its_uv_rails() {
    for factor in [0., -0.5, 0.5, -1., 1.] {
        let mut mesh = panels();
        let cut = ops::loop_cut(&mut mesh, (4, 5), 1, 0.25).unwrap();
        let before = mesh.clone();
        assert_eq!(knife::edge_slide(&mut mesh, &cut.into_iter().collect(), factor).unwrap(), 2);
        mesh.validate().unwrap();
        assert_eq!(mesh.uvs[0], before.uvs[0]);
        for i in [1, 2] {
            for (&v, uv) in mesh.faces[i].iter().zip(&mesh.uvs[i]) {
                assert_eq!(*uv, mesh.positions[v as usize].truncate() + Vec2::X * 2., "factor {factor}, vertex {v}");
            }
        }
        assert_eq!(mesh.pinned, before.pinned);
        assert_eq!(mesh.seams, before.seams);
        assert_eq!(mesh.face_sets, before.face_sets);
        assert_eq!(mesh.hidden, before.hidden);
        assert_eq!(mesh.mask, before.mask);
        assert_eq!(mesh.groups, before.groups);
        assert_eq!(mesh.shape_keys, before.shape_keys);
    }
}

#[test]
fn edit_cut_slide_keeps_a_continuous_chart_together_without_welding_a_seam() {
    for gap in [0., 8.] {
        let mut mesh = cut_strip(4., gap, 1);
        let cut = (6..mesh.vertex_count()).collect();
        knife::edge_slide(&mut mesh, &cut, 0.5).unwrap();
        for (face, row) in mesh.faces.iter().zip(&mesh.uvs) {
            let shift = if face.contains(&4) || face.contains(&5) { gap } else { 0. };
            for (&v, &uv) in face.iter().zip(row) {
                let p = mesh.positions[v as usize];
                let expected = Vec2::new((1. - p.x) * 4. + shift, p.y);
                assert!((uv - expected).length() < 1e-5, "vertex {v}, got {uv:?}, want {expected:?}");
            }
        }
    }
}

#[test]
fn edit_cut_merge_keeps_the_chart_and_averages_only_selected_data() {
    let mut mesh = panels();
    let cut = ops::loop_cut(&mut mesh, (4, 5), 1, 0.25).unwrap();
    let target = ops::merge_at_center(&mut mesh, &cut).unwrap();
    mesh.validate().unwrap();
    assert_eq!(target, 8);
    assert_eq!(mesh.positions[8], Vec3::new(0.25, 0.5, 0.));
    assert_eq!(mesh.face_sets, [7, 9, 9]);
    assert_eq!(mesh.hidden, [false, true, true]);
    assert_eq!(mesh.pinned, [0, 6]);
    for i in [1, 2] {
        for (&v, uv) in mesh.faces[i].iter().zip(&mesh.uvs[i]) {
            assert_eq!(*uv, mesh.positions[v as usize].truncate() + Vec2::X * 2.);
        }
    }

    let mut mesh = panels();
    ops::merge_at_center(&mut mesh, &[5, 4, 5]).unwrap();
    assert_eq!(mesh.groups[0].weights, [0.5, 0.5, 0.5, 0.5, 0.5, 1., 0.]);
    assert_eq!(mesh.mask, mesh.groups[0].weights);
    assert_eq!(mesh.shape_keys[0].offsets[4], Vec3::Z * 0.5);
    assert_eq!(mesh.pinned, [0, 5]);
    assert_eq!(mesh.seams, [[0, 1]]);
    mesh.validate().unwrap();
}

#[test]
fn edit_cut_merge_drops_only_the_collapsed_face_and_keeps_the_other_island() {
    let mut mesh = panels();
    let old = mesh.clone();
    ops::merge_at_center(&mut mesh, &[0, 1, 2]).unwrap();
    assert_eq!(mesh.faces, [vec![2, 3, 4, 5]]);
    assert_eq!(mesh.uvs, [old.uvs[1].clone()]);
    assert_eq!(mesh.face_sets, [9]);
    assert_eq!(mesh.hidden, [true]);
    assert_eq!(mesh.seams, [[2, 3]]);
    assert_eq!(mesh.pinned, [0, 4]);
    assert_eq!(&mesh.mask[2..], &old.mask[4..]);
    mesh.validate().unwrap();
}

#[test]
fn edit_cut_merge_is_atomic_for_invalid_or_singleton_selections() {
    let mut mesh = panels();
    let old = mesh.clone();
    assert!(ops::merge_at_center(&mut mesh, &[4, 99]).is_err());
    assert_eq!(mesh, old);
    assert!(ops::merge_at_center(&mut mesh, &[]).is_err());
    assert_eq!(mesh, old);
    assert_eq!(ops::merge_at_center(&mut mesh, &[5, 5]).unwrap(), 5);
    assert_eq!(mesh, old);
}

#[test]
fn edit_cut_slide_distinguishes_charts_that_touch_only_at_one_uv() {
    let mut mesh = cut_strip(4., 0., 1);
    for (face, row) in mesh.faces.iter().zip(&mut mesh.uvs) {
        let upper = face.contains(&4) || face.contains(&5);
        for (&v, uv) in face.iter().zip(row) {
            if v >= 6 && mesh.positions[v as usize].y == 1. {
                uv.x = 0.;
            } else if upper {
                uv.x *= 2.;
            }
        }
    }
    let cut = (6..mesh.vertex_count()).collect();
    knife::edge_slide(&mut mesh, &cut, -0.5).unwrap();
    let mut xs = [vec![], vec![]];
    for (face, row) in mesh.faces.iter().zip(&mesh.uvs) {
        let upper = usize::from(face.contains(&4) || face.contains(&5));
        for (&v, uv) in face.iter().zip(row) {
            if v >= 6 && mesh.positions[v as usize].y == 1. {
                xs[upper].push(uv.x);
            }
        }
    }
    assert_eq!(xs, [vec![2., 2.], vec![4., 4.]]);
}

#[test]
fn edit_cut_reindex_does_not_revive_unaligned_paint() {
    let mut mesh = panels();
    mesh.face_sets.push(11);
    mesh.hidden.push(true);
    mesh.reindex(&(0..mesh.vertex_count()).collect::<Vec<_>>());
    assert!(mesh.face_sets.is_empty() && mesh.hidden.is_empty());
}

#[test]
fn panel_edit_bridge_keeps_each_rail_and_untouched_faces() {
    for closed in [false, true] {
        let mut mesh = panels();
        mesh.seams = vec![[4, 5]];
        mesh.pinned = vec![4];
        let mut top = panel();
        top.uvs = vec![top.positions.iter().map(|p| p.truncate() + 4.0 * Vec2::X).collect()];
        for point in &mut top.positions {
            point.z = 1.0;
        }
        mesh.append(&top);
        let before = mesh.clone();
        let pick = if closed { (4..12).collect() } else { [4, 5, 8, 9].into() };
        let made = ops_topology::bridge(&mut mesh, &pick).unwrap();
        assert_eq!(made.len(), if closed { 4 } else { 1 });
        assert_eq!(&mesh.uvs[..3], &before.uvs);
        assert_eq!(&mesh.hidden[..3], &before.hidden);
        assert_eq!(&mesh.face_sets[..3], &before.face_sets);
        assert_eq!(mesh.seams, before.seams);
        assert_eq!(mesh.pinned, before.pinned);
        assert_eq!(mesh.mask, before.mask);
        assert_eq!(mesh.shape_keys, before.shape_keys);
        for f in made {
            for (&v, &uv) in mesh.faces[f as usize].iter().zip(&mesh.uvs[f as usize]) {
                let offset = if v < 8 { 2.0 } else { 4.0 };
                assert_eq!(uv, mesh.positions[v as usize].truncate() + Vec2::X * offset);
            }
        }
        mesh.validate().unwrap();
    }
}

#[test]
fn panel_edit_rejected_bridge_changes_no_pins_or_seams() {
    let mut mesh = panels();
    mesh.seams = vec![[4, 5]];
    let original = mesh.clone();
    assert!(ops_topology::bridge(&mut mesh, &[4, 5].into()).is_err());
    assert_eq!(mesh, original);
}

#[test]
fn panel_edit_bisect_uses_each_faces_own_corners_and_edge_weights() {
    for reverse in [false, true] {
        for (inside, outside) in [(false, false), (true, false), (false, true)] {
            let mut mesh = panels();
            mesh.seams = vec![[4, 5]];
            mesh.pinned = vec![4];
            if reverse {
                mesh.faces[1].reverse();
                mesh.uvs[1].reverse();
            }
            let cut = ops_topology::bisect(&mut mesh, Vec3::X * 0.25, Vec3::X, inside, outside, false).unwrap();
            mesh.validate().unwrap();
            assert_eq!(cut.len(), 4);
            let half = if inside || outside { 1 } else { 2 };
            assert_eq!(mesh.faces.len(), half * 2);
            assert_eq!(mesh.seams.len(), half);
            assert_eq!(mesh.pinned.len(), usize::from(!inside));
            for (i, face) in mesh.faces.iter().enumerate() {
                let back = i >= half;
                assert_eq!(mesh.hidden[i], back);
                assert_eq!(mesh.face_sets[i], if back { 9 } else { 7 });
                for (&vertex, &uv) in face.iter().zip(&mesh.uvs[i]) {
                    let v = vertex as usize;
                    let p = mesh.positions[v];
                    assert_eq!(uv, p.truncate() + if back { Vec2::X * 2.0 } else { Vec2::ZERO });
                    let weight = if back { p.x } else { 0.5 };
                    assert_eq!(mesh.mask[v], weight);
                    assert_eq!(mesh.groups[0].weights[v], weight);
                    assert_eq!(mesh.shape_keys[0].offsets[v], Vec3::Z * weight);
                    if !back {
                        assert!(!mesh.seams.iter().any(|s| s.contains(&vertex)));
                        assert!(!mesh.pinned.contains(&vertex));
                    }
                }
            }
        }
    }
}

#[test]
fn panel_edit_bisect_interpolates_a_wire_on_its_own_endpoints() {
    let mut mesh = panels();
    mesh.positions.extend([Vec3::ZERO, Vec3::X]);
    mesh.loose_edges.push([8, 9]);
    mesh.mask.extend([1.0, 0.0]);
    mesh.groups[0].weights.extend([1.0, 0.0]);
    mesh.shape_keys[0].offsets.extend([Vec3::Z, Vec3::ZERO]);
    mesh.seams = vec![[8, 9]];
    let cut = ops_topology::bisect(&mut mesh, Vec3::X * 0.25, Vec3::X, false, false, false).unwrap();
    assert_eq!(mesh.loose_edges.len(), 2);
    let middle = mesh.loose_edges[0][1];
    assert!(cut.contains(&middle));
    assert_eq!(mesh.mask[middle as usize], 0.75);
    assert_eq!(mesh.shape_keys[0].offsets[middle as usize], 0.75 * Vec3::Z);
    assert_eq!(mesh.seams.len(), 2);
    assert!(mesh.seams.iter().all(|e| e.contains(&middle)));
    mesh.validate().unwrap();
}

#[test]
fn panel_edit_symmetry_mirrors_each_surviving_panel() {
    let mut mesh = panels();
    for v in &mut mesh.positions {
        v.x -= 0.25;
    }
    for v in &mut mesh.shape_keys[0].offsets {
        v.x = v.z;
    }
    mesh.seams = vec![[4, 5]];
    ops_topology::symmetrize(&mut mesh, 0, true).unwrap();
    assert_eq!(mesh.faces.len(), 4);
    assert_eq!(mesh.face_sets, [7, 9, 7, 9]);
    assert_eq!(mesh.hidden, [false, true, false, true]);
    assert_eq!(mesh.seams.len(), 2);
    for (f, face) in mesh.faces.iter().enumerate() {
        let back = f % 2 == 1;
        for (&v, &uv) in face.iter().zip(&mesh.uvs[f]) {
            let v = v as usize;
            let p = mesh.positions[v];
            let x = p.x.abs() + 0.25;
            let weight = if back { x } else { 0.5 };
            assert_eq!(mesh.mask[v], weight);
            assert_eq!(uv, Vec2::new(x + if back { 2.0 } else { 0.0 }, p.y));
            if p.x != 0.0 {
                assert_eq!(mesh.shape_keys[0].offsets[v].x, p.x.signum() * weight);
            }
        }
    }
    mesh.validate().unwrap();
}

#[test]
fn panel_edit_plane_cut_on_a_shared_edge_keeps_seams_and_cap_rows_aligned() {
    use kition_scene_model::primitives::Primitive;
    for fill in [false, true] {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        mesh.uvs = mesh
            .faces
            .iter()
            .enumerate()
            .map(|(f, face)| face.iter().map(|&v| Vec2::new(f as f32, mesh.positions[v as usize].x)).collect())
            .collect();
        mesh.face_sets = (1..=6).collect();
        mesh.hidden = vec![false; 6];
        let made = ops_topology::bisect(&mut mesh, Vec3::X * 0.25, Vec3::X, true, false, fill).unwrap();
        assert_eq!(made.len(), 4);
        assert_eq!(mesh.faces.len(), 5 + usize::from(fill));
        assert!(mesh.uvs_aligned());
        for (i, face) in mesh.faces.iter().take(5).enumerate() {
            let src = mesh.face_sets[i] - 1;
            for (&v, &uv) in face.iter().zip(&mesh.uvs[i]) {
                assert_eq!(uv, Vec2::new(src as f32, mesh.positions[v as usize].x));
            }
        }
        mesh.validate().unwrap();
    }
}

// A cut very close to one end can round to that endpoint if measured from the far end.
#[test]
fn panel_edit_near_endpoint_is_independent_of_vertex_and_wire_order() {
    for far_first in [true, false] {
        for reversed in [true, false] {
            let near = 1.0 / 32768.0;
            let x = if far_first { [1024.0, -near] } else { [-near, 1024.0] };
            let weights = x.map(|v| if v > 0.0 { 1.0 } else { 0.0 });
            let mut mesh = Mesh {
                positions: x.map(|v| Vec3::X * v).to_vec(),
                loose_edges: vec![if reversed { [1, 0] } else { [0, 1] }],
                mask: weights.to_vec(),
                seams: vec![[0, 1]],
                ..Mesh::default()
            };
            let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::X, false, true, false).unwrap();
            assert_eq!(cut.len(), 1);
            assert_eq!(mesh.positions.len(), 2);
            assert_eq!(mesh.loose_edges.len(), 1);
            assert_eq!(mesh.seams.len(), 1);
            let at = *cut.first().unwrap() as usize;
            assert!(mesh.positions[at].x.abs() < 1e-10);
            assert!((mesh.mask[at] - near / 1024.0).abs() < 1e-13);
            mesh.validate().unwrap();
        }
    }
}

#[test]
fn panel_edit_off_center_bisect_preserves_caps_and_shared_corner_values() {
    use kition_scene_model::primitives::Primitive;
    for (left, right) in [(-1.0 / 32768.0, 1024.0), (-2100.0, 1700.0), (-0.0003, 2900.0)] {
        for sign in [1.0, -1.0] {
            for inside in [true, false] {
                let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
                for p in &mut mesh.positions {
                    p.x = if p.x * sign < 0.0 { left } else { right };
                }
                mesh.mask = mesh.positions.iter().map(|v| if v.x == right { 1.0 } else { 0.0 }).collect();
                mesh.uvs = mesh.faces.iter().map(|f| f.iter().map(|&v| Vec2::new(mesh.mask[v as usize], 0.25)).collect()).collect();
                let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::X, inside, !inside, true).unwrap();
                assert_eq!(cut.len(), 4, "{left} {right} {sign} {inside}");
                assert_eq!(mesh.positions.len(), 8);
                assert_eq!(mesh.faces.len(), 6);
                assert!(mesh.faces.iter().any(|face| face.iter().all(|v| cut.contains(v))));
                let weight = (-f64::from(left) / (f64::from(right) - f64::from(left))) as f32;
                for v in cut {
                    let i = v as usize;
                    assert!(mesh.positions[i].x.abs() < 1e-8);
                    assert!((mesh.mask[i] - weight).abs() <= weight * f32::EPSILON);
                    for (face, row) in mesh.faces.iter().zip(&mesh.uvs) {
                        if let Some(at) = face.iter().position(|&k| k == v) {
                            assert_eq!(row[at].x, mesh.mask[i]);
                        }
                    }
                }
                mesh.validate().unwrap();
            }
        }
    }
}

#[test]
fn panel_edit_oblique_cut_returns_new_vertices_even_when_the_stored_point_rounds() {
    // The point nearest to the mathematical intersection need not be on the plane in f32.
    let mut mesh = Mesh { positions: vec![Vec3::new(8192.0, 0.0, 0.0), Vec3::new(8193.0, 0.0, 0.0)], loose_edges: vec![[0, 1]], ..Mesh::default() };
    let point = Vec3::new(8192.0, 1.0, 0.0);
    let cut = ops_topology::bisect(&mut mesh, point, Vec3::new(3.0, 1.0, 0.0), true, false, false).unwrap();
    assert_eq!(cut.len(), 1);
    assert_eq!(mesh.loose_edges.len(), 1);
    let i = *cut.first().unwrap() as usize;
    assert_eq!(mesh.positions[i].x, (8192.0_f64 + 1.0 / 3.0) as f32);
    mesh.validate().unwrap();
}

#[test]
fn panel_edit_fill_does_not_duplicate_an_untouched_coplanar_panel() {
    let mut mesh = panel();
    mesh.uvs = vec![vec![Vec2::X; 4]];
    let before = mesh.clone();
    ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::Z, false, true, true).unwrap();
    assert_eq!(mesh, before);
}

#[test]
fn panel_edit_fill_only_caps_the_new_opening_even_along_existing_edges() {
    use kition_scene_model::primitives::Primitive;
    let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
    let mut flat = panel();
    for p in &mut flat.positions {
        *p = Vec3::new(p.x + 4.0, -p.x - 4.0, p.y);
    }
    mesh.append(&flat);
    // The diagonal passes through two existing edges. Fill those edges and the
    // two new ones, leaving the disconnected quad in the plane alone.
    let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::X + Vec3::Y, true, false, true).unwrap();
    assert_eq!(cut.len(), 8);
    assert_eq!(mesh.faces.len(), 6);
    assert_eq!(mesh.faces.iter().filter(|f| f.iter().all(|&v| mesh.positions[v as usize].x >= 4.0)).count(), 1);
    mesh.validate().unwrap();
}

#[test]
fn panel_edit_repeating_an_oblique_cut_preserves_the_first_cap_and_its_uvs() {
    use kition_scene_model::primitives::Primitive;
    for origin in [0.0, 1024.0, 8192.0] {
        for inside in [true, false] {
            let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
            for p in &mut mesh.positions {
                p.x = origin + (p.x + 1.0) * 0.5;
                p.y *= 0.25;
            }
            mesh.uvs = mesh.faces.iter().map(|face| face.iter().map(|&i| mesh.positions[i as usize].truncate()).collect()).collect();
            let cut =
                |mesh: &mut Mesh| ops_topology::bisect(mesh, Vec3::new(origin, 1.5, 0.0), Vec3::new(3.0, 1.0, 0.0), inside, !inside, true).unwrap();
            let first = cut(&mut mesh);
            assert_eq!(first.len(), 4);
            assert_eq!(mesh.faces.len(), 6);
            let once = mesh.clone();
            assert_eq!(cut(&mut mesh), first, "{origin}, clear_inner={inside}");
            assert_eq!(mesh, once);
        }
    }
}

#[test]
fn panel_edit_distinguishes_adjacent_coordinates_on_either_side_of_the_plane() {
    use kition_scene_model::primitives::Primitive;
    for inside in [true, false] {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        let x = 8192.0_f32;
        let side = if inside { x.next_up() } else { x.next_down() };
        for p in &mut mesh.positions {
            p.x = if p.x < 0.0 { x.next_down() } else { x.next_up() };
        }
        let cut = ops_topology::bisect(&mut mesh, Vec3::X * x, Vec3::X, inside, !inside, true).unwrap();
        assert_eq!(cut.len(), 4);
        assert_eq!(mesh.positions.iter().filter(|p| p.x == side).count(), 4);
        assert_eq!(mesh.positions.iter().filter(|p| p.x == x).count(), 4);
        mesh.validate().unwrap();
    }
}

fn notched_panel() -> Mesh {
    let points = [(0., 0.), (3., 0.), (3., 3.), (2., 3.), (2., 1.), (1., 1.), (1., 3.), (0., 3.)];
    let positions = points.map(|(x, y)| Vec3::new(x, y, 0.)).to_vec();
    Mesh { positions, faces: vec![(0..8).collect()], ..Mesh::default() }
}

#[test]
fn panel_edit_notch_produces_two_separate_arms_with_their_own_corners() {
    for level in [1., 2.] {
        for reversed in [false, true] {
            let mut mesh = notched_panel();
            if reversed {
                mesh.faces[0].reverse();
            }
            mesh.uvs = vec![mesh.faces[0].iter().map(|&v| mesh.positions[v as usize].truncate() + Vec2::X * 7.).collect()];
            mesh.face_sets = vec![13];
            mesh.hidden = vec![true];
            let cut = ops_topology::bisect(&mut mesh, Vec3::Y * level, Vec3::Y, false, false, false).unwrap();
            assert_eq!(cut.len(), 4);
            assert_eq!(mesh.faces.len(), 3);
            assert_eq!(mesh.face_sets, [13; 3]);
            assert_eq!(mesh.hidden, [true; 3]);
            let mut arms = 0;
            for (face, row) in mesh.faces.iter().zip(&mesh.uvs) {
                assert_eq!(mesh.face_normal(face).z < 0., reversed);
                if face.iter().any(|&v| mesh.positions[v as usize].y > level) {
                    arms += 1;
                    assert_eq!(face.len(), 4);
                    assert!([0., 2.].iter().any(|x| face.iter().all(|&v| (0.0..=1.0).contains(&(mesh.positions[v as usize].x - x)))));
                }
                for (&v, uv) in face.iter().zip(row) {
                    assert!(uv.distance(mesh.positions[v as usize].truncate() + Vec2::X * 7.) < 1e-5);
                }
            }
            assert_eq!(arms, 2);
            mesh.validate().unwrap();
        }
    }
}

#[test]
fn panel_edit_a_cut_touching_the_tip_of_a_notch_keeps_a_shared_vertex() {
    let mut mesh = notched_panel();
    mesh.positions[4].x = 1.5;
    mesh.positions.remove(5);
    mesh.faces[0].pop();
    let cut = ops_topology::bisect(&mut mesh, Vec3::Y, Vec3::Y, true, false, false).unwrap();
    assert_eq!(cut.len(), 3);
    assert_eq!(mesh.faces.len(), 2);
    assert_eq!(mesh.positions.len(), 7);
    let shared: Vec<_> = mesh.faces[0].iter().filter(|v| mesh.faces[1].contains(v)).copied().collect();
    assert_eq!(shared.len(), 1);
    assert_eq!(mesh.positions[shared[0] as usize], Vec3::new(1.5, 1., 0.));
    mesh.validate().unwrap();
}

#[test]
fn panel_edit_fill_closes_both_arms_of_a_notched_solid() {
    let mut mesh = notched_panel();
    mesh.positions.extend_from_within(..);
    for p in &mut mesh.positions[8..] {
        p.z = 1.;
    }
    mesh.faces[0].reverse();
    mesh.faces.push((8..16).collect());
    for a in 0..8 {
        let b = (a + 1) % 8;
        mesh.faces.push(vec![a, b, b + 8, a + 8]);
    }
    let cut = ops_topology::bisect(&mut mesh, Vec3::Y * 2., Vec3::Y, true, false, true).unwrap();
    assert_eq!(cut.len(), 8);
    assert_eq!((mesh.positions.len(), mesh.edges().len(), mesh.faces.len()), (16, 24, 12));
    assert!(mesh.faces.iter().all(|f| f.len() == 4));
    assert_eq!(mesh.faces.iter().filter(|f| f.iter().all(|v| cut.contains(v))).count(), 2);
    mesh.validate().unwrap();
}

// Alternating peaks and valleys around the origin. At z = 0 the cut outlines
// touch at the saddle vertex, while a slightly higher plane separates them.
fn saddle(peaks: u32) -> Mesh {
    let mut mesh = Mesh { positions: vec![Vec3::ZERO, -2.0 * Vec3::Z], ..Mesh::default() };
    for i in 0..2 * peaks {
        let (y, x) = (std::f32::consts::PI * i as f32 / peaks as f32).sin_cos();
        mesh.positions.push(Vec3::new(x, y, if i % 2 == 0 { 1.0 } else { -1.0 }));
        let (a, b) = (i + 2, (i + 1) % (2 * peaks) + 2);
        mesh.faces.extend([vec![0, a, b], vec![1, b, a]]);
    }
    mesh
}

#[test]
fn panel_edit_fill_closes_each_loop_at_a_saddle_with_its_own_corner_sources() {
    use kition_scene_model::mesh::face_edges;
    for peaks in [2, 3] {
        for reverse in [false, true] {
            for above in [false, true] {
                let mut mesh = saddle(peaks);
                if reverse {
                    mesh.faces.reverse();
                }
                let sides = mesh.faces.len();
                for (i, face) in mesh.faces.iter().enumerate() {
                    mesh.uvs.push(face.iter().map(|&v| Vec2::new(i as f32, mesh.positions[v as usize].x)).collect());
                    mesh.face_sets.push(i as u32 + 1);
                    mesh.hidden.push(i % 2 == 0);
                }
                let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::Z, above, !above, true).unwrap();
                assert_eq!(cut.len(), (3 * peaks + 1) as usize);
                assert_eq!(mesh.faces.len(), sides + peaks as usize);
                for i in sides..mesh.faces.len() {
                    let face = &mesh.faces[i];
                    assert_eq!(face.len(), 4);
                    assert!(face.contains(&0) && face.iter().all(|v| cut.contains(v)));
                    assert_eq!(mesh.face_normal(face).z < 0.0, above);
                    for (slot, (a, b)) in face_edges(face).enumerate() {
                        let source = mesh.faces[..sides].iter().position(|f| face_edges(f).any(|edge| edge == (b, a))).unwrap();
                        let corner = mesh.faces[source].iter().position(|&v| v == a).unwrap();
                        assert_eq!(mesh.uvs[i][slot], mesh.uvs[source][corner]);
                        if slot == 0 {
                            assert_eq!(mesh.face_sets[i], mesh.face_sets[source]);
                            assert_eq!(mesh.hidden[i], mesh.hidden[source]);
                        }
                    }
                }
                mesh.validate().unwrap();
            }
        }
    }
}

#[test]
fn panel_edit_fill_skips_an_open_path_without_losing_the_closed_loop() {
    for (z, missing) in [(0.25, 0), (0.0, 0), (0.0, 1)] {
        for reverse in [false, true] {
            let mut mesh = saddle(2);
            mesh.faces.remove(missing);
            if reverse {
                mesh.faces.reverse();
            }
            let cut = ops_topology::bisect(&mut mesh, Vec3::Z * z, Vec3::Z, true, false, true).unwrap();
            assert_eq!(mesh.faces.len(), 8);
            let cap = mesh.faces.last().unwrap();
            assert_eq!(cap.len(), 4);
            assert!(cap.iter().all(|&v| cut.contains(&v) && mesh.positions[v as usize].x <= 0.0));
            mesh.validate().unwrap();
        }
    }
}

// Two peaked strips between the same poles. The slice through both poles
// contains two separate kites with an empty diamond between them.
#[test]
fn panel_edit_fill_does_not_bridge_the_gap_between_two_shared_vertices() {
    use kition_scene_model::mesh::face_edges;
    let mut roof = Mesh {
        positions: vec![
            -Vec3::X,
            Vec3::X,
            Vec3::new(0., -2., -1.),
            Vec3::new(0., -1., 1.),
            -Vec3::Z,
            Vec3::new(0., 1., 1.),
            Vec3::new(0., 2., -1.),
            -2. * Vec3::Z,
        ],
        ..Mesh::default()
    };
    for i in 2..6 {
        roof.faces.extend([vec![0, i, i + 1], vec![1, i + 1, i]]);
    }
    roof.faces.extend([vec![2, 0, 7], vec![1, 2, 7], vec![6, 1, 7], vec![0, 6, 7]]);
    // A folded sheet touches just the left pole. Its open cut must not
    // contribute any area to the two closed outlines.
    let mut with_sheet = roof.clone();
    with_sheet.positions.extend([Vec3::new(-3., 0., 0.), Vec3::new(-3., -10., 0.), Vec3::new(-2., -1., 1.), Vec3::new(-2., -1., -1.)]);
    with_sheet.faces.extend([vec![8, 0, 10], vec![0, 8, 11], vec![9, 8, 10], vec![8, 9, 11]]);
    for roof in [with_sheet, roof] {
        for (a, b) in [(2, 6), (0, 4), (3, 7), (0, 0)] {
            for above in [true, false] {
                for reversed in [false, true] {
                    let mut mesh = roof.clone();
                    mesh.faces.swap(a, b);
                    if reversed {
                        for face in &mut mesh.faces {
                            face.reverse();
                        }
                    }
                    let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::Z, above, !above, true).unwrap();
                    let caps: Vec<_> = mesh.faces.iter().filter(|f| f.iter().all(|v| cut.contains(v))).collect();
                    assert_eq!(caps.len(), 2);
                    for cap in caps {
                        assert_eq!(cap.len(), 4);
                        let area: f32 = face_edges(cap).map(|(i, j)| mesh.positions[i as usize].cross(mesh.positions[j as usize]).z * 0.5).sum();
                        assert_eq!(area, if above != reversed { -1. } else { 1. }, "faces {a} and {b}, above {above}, reversed {reversed}");
                    }
                    mesh.validate().unwrap();
                }
            }
        }
    }
}

#[test]
fn panel_edit_symmetry_keeps_each_panel_in_the_mirror_plane_once() {
    let mut mesh = panels();
    let original = mesh.clone();
    ops_topology::symmetrize(&mut mesh, 2, true).unwrap();
    assert_eq!(mesh, original);

    // Fold the back panel out along one edge. Only this panel needs a copy.
    mesh.positions[5].z = 1.0;
    mesh.positions[6].z = 1.0;
    let before = mesh.clone();
    ops_topology::symmetrize(&mut mesh, 2, true).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.faces.len(), 3);
    assert_eq!(&mesh.faces[..2], before.faces);
    assert_eq!(&mesh.uvs[..2], before.uvs);
    assert!(mesh.uvs[2].iter().eq(before.uvs[1].iter().rev()));
    assert_eq!(mesh.face_sets, [7, 9, 9]);
    assert_eq!(mesh.hidden, [false, true, true]);
    assert_eq!(mesh.seams, [[0, 1], [4, 5], [4, 8]]);
    assert_eq!(mesh.pinned, [0, 6, 9]);
    assert_eq!(mesh.shape_keys[0].offsets[9], -Vec3::Z);
    let once = mesh.clone();
    ops_topology::symmetrize(&mut mesh, 2, true).unwrap();
    assert_eq!(mesh, once);
}

fn loose_points() -> Mesh {
    let mask = vec![0.25, 0.5, 0.75];
    Mesh {
        positions: vec![Vec3::new(-1.0, 2.0, 0.0), Vec3::Y, Vec3::new(2.0, 3.0, 0.0)],
        groups: vec![VertexGroup { name: "guides".into(), weights: mask.clone() }],
        shape_keys: vec![ShapeKey { name: "slide".into(), offsets: mask.iter().map(|&w| Vec3::X * w).collect(), value: 0.5 }],
        pinned: vec![0, 1, 2],
        mask,
        ..Mesh::default()
    }
}

#[test]
fn panel_edit_bisect_clears_only_loose_points_on_the_discarded_side() {
    let before = loose_points();
    for (inner, outer, kept) in [(false, false, vec![0, 1, 2]), (true, false, vec![1, 2]), (false, true, vec![0, 1])] {
        let mut mesh = before.clone();
        let cut = ops_topology::bisect(&mut mesh, Vec3::ZERO, Vec3::X, inner, outer, true).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.positions, kept.iter().map(|&i| before.positions[i]).collect::<Vec<_>>());
        assert_eq!(mesh.mask, kept.iter().map(|&i| before.mask[i]).collect::<Vec<_>>());
        assert_eq!(mesh.groups[0].weights, mesh.mask);
        assert_eq!(mesh.shape_keys[0].offsets, kept.iter().map(|&i| before.shape_keys[0].offsets[i]).collect::<Vec<_>>());
        assert_eq!(mesh.pinned, (0..mesh.vertex_count()).collect::<Vec<_>>());
        assert_eq!(cut, [u32::from(!inner)].into());
        assert!(mesh.loose_edges.is_empty() && mesh.faces.is_empty());
    }
}

#[test]
fn panel_edit_symmetry_reflects_loose_points_and_their_data_once() {
    for positive in [false, true] {
        let mut mesh = loose_points();
        let source = if positive { 2 } else { 0 };
        let point = mesh.positions[source];
        let weight = mesh.mask[source];
        let reflected = Vec3::new(-point.x, point.y, point.z);
        ops_topology::symmetrize(&mut mesh, 0, positive).unwrap();
        mesh.validate().unwrap();
        assert_eq!(mesh.positions.len(), 3);
        for (p, w, offset) in [(point, weight, weight), (Vec3::Y, 0.5, 0.5), (reflected, weight, -weight)] {
            let i = mesh.positions.iter().position(|&v| v == p).unwrap();
            assert_eq!(mesh.groups[0].weights[i], w);
            assert_eq!(mesh.mask[i], w);
            assert_eq!(mesh.shape_keys[0].offsets[i], Vec3::X * offset);
        }
        assert_eq!(mesh.pinned, [0, 1, 2]);
        let once = mesh.clone();
        ops_topology::symmetrize(&mut mesh, 0, positive).unwrap();
        assert_eq!(mesh, once);
    }
}

#[test]
fn panel_edit_bevel_leaves_independent_points_at_the_same_position_alone() {
    use kition_scene_model::primitives::Primitive;
    for edges in [false, true] {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        let corner = mesh.positions[0];
        // Two distinct guides coincide with an unedited corner, with only one pinned.
        mesh.positions.extend([corner, corner]);
        mesh.pinned = vec![8];
        if edges {
            ops::bevel_edges(&mut mesh, &[(6, 7)], 0.25, 2).unwrap();
        } else {
            ops_topology::bevel_vertices(&mut mesh, &[7].into(), 0.25).unwrap();
        }
        mesh.validate().unwrap();
        let alone: Vec<_> = mesh.used_vertices().iter().enumerate().filter_map(|(i, used)| (!used).then_some(i)).collect();
        assert_eq!(alone.len(), 2);
        assert_eq!(mesh.pinned, [alone[0] as u32]);
        assert!(alone.into_iter().all(|i| mesh.positions[i] == corner));
    }
}

#[test]
fn panel_edit_bevel_takes_weights_from_its_own_corners() {
    use kition_scene_model::primitives::Primitive;
    for segments in [0, 1, 2, 4] {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        // A second shell occupies the same space. Give the shells different deformation data.
        mesh.append(&mesh.clone());
        mesh.mask = [vec![0.25; 8], vec![0.75; 8]].concat();
        mesh.groups.push(VertexGroup { name: "shell".into(), weights: mesh.mask.clone() });
        mesh.shape_keys.push(ShapeKey { name: "lift".into(), offsets: mesh.mask.iter().map(|w| Vec3::Z * *w).collect(), value: 0.5 });
        let made = if segments == 0 {
            ops_topology::bevel_vertices(&mut mesh, &[15].into(), 0.125).unwrap()
        } else {
            let edges: Vec<_> = mesh.edges().into_iter().filter(|[a, b]| *a >= 8 && *b >= 8).map(|[a, b]| (a, b)).collect();
            ops::bevel_edges(&mut mesh, &edges, 0.125, segments).unwrap()
        };
        assert!(!made.is_empty());
        mesh.validate().unwrap();
        for (i, &value) in mesh.mask.iter().enumerate() {
            assert_eq!(value, if i < 8 { 0.25 } else { 0.75 });
            assert_eq!(mesh.groups[0].weights[i], value);
            assert_eq!(mesh.shape_keys[0].offsets[i], Vec3::Z * value);
        }
    }
}

#[test]
fn panel_edit_rejected_bevel_does_not_spread_pins_to_coincident_points() {
    let mut mesh = panel();
    mesh.positions.push(mesh.positions[0]);
    mesh.pinned = vec![4];
    let before = mesh.clone();
    assert!(ops::bevel_edges(&mut mesh, &[(0, 1)], 0.25, 1).is_err());
    assert_eq!(mesh, before);
    assert!(ops_topology::bevel_vertices(&mut mesh, &[0].into(), 0.25).is_err());
    assert_eq!(mesh, before);
}

#[test]
fn panel_edit_bevel_keeps_the_chart_and_shortened_seam_on_the_second_shell() {
    use kition_scene_model::primitives::Primitive;
    for edges in [true, false] {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        mesh.append(&mesh.clone());
        mesh.uvs = mesh.faces.iter().enumerate().map(|(i, f)| vec![Vec2::splat(if i < 6 { 1.0 } else { 4.0 }); f.len()]).collect();
        mesh.face_sets = [vec![2; 6], vec![9; 6]].concat();
        mesh.hidden = [vec![false; 6], vec![true; 6]].concat();
        let adjacent = mesh.edges().into_iter().find(|&[a, b]| b == 15 && a != 14).unwrap();
        mesh.seams = vec![adjacent];
        if edges {
            ops::bevel_edges(&mut mesh, &[(14, 15)], 0.125, 2).unwrap();
        } else {
            ops_topology::bevel_vertices(&mut mesh, &[15].into(), 0.125).unwrap();
        }
        mesh.validate().unwrap();
        assert_eq!(mesh.seams.len(), 1);
        assert!(mesh.seams[0].iter().all(|&i| i >= 8));
        assert_eq!(mesh.uvs.len(), mesh.faces.len());
        for (i, row) in mesh.uvs.iter().enumerate() {
            assert!(row.iter().all(|uv| uv.distance(Vec2::splat(if i < 6 { 1.0 } else { 4.0 })) < 1e-5));
            assert_eq!(mesh.face_sets[i], if i < 6 { 2 } else { 9 });
            assert_eq!(mesh.hidden[i], i >= 6);
        }
    }
}

#[test]
fn panel_edit_spin_carries_the_selected_edge_through_partial_and_closed_turns() {
    use kition_scene_model::glam::Mat3;
    for degrees in [90.0_f32, -90.0, 360.0, -360.0] {
        let mut mesh = panels();
        let before = mesh.clone();
        let center = -Vec3::X;
        let angle = degrees.to_radians();
        let last = ops_topology::spin(&mut mesh, &[4, 5].into(), 4, angle, Vec3::Y, center).unwrap();
        mesh.validate().unwrap();
        let closed = degrees.abs() == 360.0;
        assert_eq!(last, if closed { [4, 5].into() } else { [14, 15].into() });
        assert_eq!(mesh.positions.len(), if closed { 14 } else { 16 });
        assert_eq!(&mesh.uvs[..2], &before.uvs);
        assert_eq!(&mesh.mask[..8], &before.mask);
        assert_eq!(mesh.seams, before.seams);
        assert_eq!(mesh.pinned, before.pinned);
        assert_eq!(mesh.face_sets, [7, 9, 9, 9, 9, 9]);
        assert_eq!(mesh.hidden, [false, true, true, true, true, true]);
        for row in &mesh.uvs[2..] {
            assert!(row.iter().all(|uv| (2.0..=3.0).contains(&uv.x)));
        }
        for i in 8..mesh.positions.len() {
            let source = 4 + i % 2;
            let step = ((i - 8) / 2 + 1) as f32;
            let turn = Mat3::from_axis_angle(Vec3::Y, -angle * step / 4.0);
            let rotated = center + turn * (before.positions[source] - center);
            assert!(mesh.positions[i].distance(rotated) < 1e-5);
            assert_eq!(mesh.mask[i], before.mask[source]);
            assert_eq!(mesh.groups[0].weights[i], before.groups[0].weights[source]);
            assert!(mesh.shape_keys[0].offsets[i].distance(turn * before.shape_keys[0].offsets[source]) < 1e-5);
        }
    }
}

#[test]
fn panel_edit_spinning_a_wire_does_not_reorient_or_repaint_another_surface() {
    let mut mesh = panel();
    mesh.positions.iter_mut().for_each(|p| p.z = -1.0);
    mesh.positions.extend([Vec3::X, Vec3::X + Vec3::Z, 2.0 * Vec3::X]);
    mesh.loose_edges.push([4, 5]);
    mesh.uvs = vec![vec![Vec2::ONE; 4]];
    mesh.face_sets = vec![7];
    mesh.hidden = vec![true];
    mesh.mask = vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75];
    let before = mesh.clone();
    ops_topology::spin(&mut mesh, &[4, 5, 6].into(), 4, std::f32::consts::TAU, Vec3::Z, Vec3::ZERO).unwrap();
    mesh.validate().unwrap();
    assert_eq!(mesh.faces[0], before.faces[0]);
    assert_eq!(mesh.uvs[0], before.uvs[0]);
    assert_eq!(mesh.face_sets, [7, 0, 0, 0, 0]);
    assert_eq!(mesh.hidden, [true, false, false, false, false]);
    assert!(mesh.uvs[1..].iter().flatten().all(|uv| *uv == Vec2::ZERO));
    assert_eq!(mesh.loose_edges.len(), 4);
    assert_eq!(mesh.mask[7..], [0.25, 0.5, 0.75].repeat(3));
}

#[test]
fn panel_edit_invalid_spin_leaves_coincident_pins_and_indices_untouched() {
    let original = panels();
    for (selection, steps, angle) in [([4, 5], 0, 90.0_f32), ([4, 5], 1, 360.0), ([4, 8], 2, 90.0), ([4, 19], 2, 90.0)] {
        let mut mesh = original.clone();
        assert!(ops_topology::spin(&mut mesh, &selection.into(), steps, angle.to_radians(), Vec3::Y, Vec3::ZERO).is_err());
        assert_eq!(mesh, original);
    }
}

fn check_swept_winding(mesh: &Mesh) {
    let mut edges = std::collections::BTreeMap::<_, Vec<_>>::new();
    for face in &mesh.faces {
        for (a, b) in kition_scene_model::mesh::face_edges(face) {
            edges.entry((a.min(b), a.max(b))).or_default().push(a);
        }
    }
    for (edge, starts) in edges {
        // A full turn on an existing panel leaves three faces on its starting edge.
        if let [a, b] = starts.as_slice() {
            assert_ne!(a, b, "both neighbours traverse {edge:?} in the same direction");
        }
    }
}

#[test]
fn panel_edit_spin_follows_the_panel_winding_around_every_corner() {
    for reverse in [false, true] {
        for angle in [90.0_f32, -90.0, 360.0, -360.0] {
            let mut mesh = panels();
            if reverse {
                ops::flip(&mut mesh, &[1]).unwrap();
            }
            let before = mesh.clone();
            ops_topology::spin(&mut mesh, &[4, 5, 6, 7].into(), 4, angle.to_radians(), Vec3::Y, -Vec3::X).unwrap();
            mesh.validate().unwrap();
            assert_eq!(&mesh.faces[..2], &before.faces);
            assert_eq!(&mesh.uvs[..2], &before.uvs);
            check_swept_winding(&mesh);
            for (face, row) in mesh.faces[2..].iter().zip(&mesh.uvs[2..]) {
                for (&id, uv) in face.iter().zip(row).filter(|(v, _)| **v < 8) {
                    let source = before.faces[1].iter().position(|&v| v == id).unwrap();
                    assert_eq!(*uv, before.uvs[1][source]);
                }
            }
        }
    }
}

fn check_swept_wire(spin: bool) {
    for reverse in [false, true] {
        let mut mesh = panel();
        if reverse {
            ops::flip(&mut mesh, &[0]).unwrap();
        }
        // A wire continues the selected edge past its end. Its middle
        // vertex has the largest index, so sorting each edge flips one strip.
        mesh.positions.extend([3.0 * Vec3::X, 2.0 * Vec3::X]);
        mesh.loose_edges = vec![[4, 5], [1, 5]];
        let before = mesh.faces[0].clone();
        let selected = [0, 1, 4, 5].into();
        if spin {
            ops_topology::spin(&mut mesh, &selected, 3, 1.0, Vec3::Y, -Vec3::X).unwrap();
        } else {
            ops_topology::extrude_loose(&mut mesh, &selected, Vec3::Z).unwrap();
        }
        mesh.validate().unwrap();
        assert_eq!(mesh.faces[0], before);
        assert!(mesh.loose_edges.is_empty());
        check_swept_winding(&mesh);
    }
}

#[test]
fn panel_edit_spin_continues_around_an_attached_wire() {
    check_swept_wire(true);
}

#[test]
fn panel_edit_extrusion_continues_around_an_attached_wire() {
    check_swept_wire(false);
}
