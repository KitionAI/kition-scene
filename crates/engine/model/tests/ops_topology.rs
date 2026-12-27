//! The Edit Mode topology operations against the expected results for the same mesh and
//! selection: vertex, edge, and face counts, face sizes, and bounds.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::modifiers::boundary_edges;
use kition_scene_model::{Fill, Mesh, Primitive, ops_topology};

fn cube() -> Mesh {
    Primitive::Cube { size: 2.0 }.build().unwrap()
}

fn set(values: &[u32]) -> BTreeSet<u32> {
    values.iter().copied().collect()
}

/// Vertices, edges, faces, and sorted face sizes.
fn counts(mesh: &Mesh) -> (usize, usize, usize, Vec<usize>) {
    mesh.validate().unwrap();
    let mut sizes: Vec<usize> = mesh.faces.iter().map(Vec::len).collect();
    sizes.sort_unstable();
    (mesh.positions.len(), mesh.edges().len(), mesh.faces.len(), sizes)
}

fn bounds(mesh: &Mesh, min: [f32; 3], max: [f32; 3]) {
    let found = mesh.bounds(Mat4::IDENTITY);
    assert!(found.min.abs_diff_eq(Vec3::from(min), 1e-3) && found.max.abs_diff_eq(Vec3::from(max), 1e-3), "{found:?}");
}

#[test]
fn extruding_vertices_edges_and_single_faces() {
    let mut mesh = cube();
    ops_topology::extrude_loose(&mut mesh, &set(&[7]), Vec3::Z).unwrap();
    assert_eq!(counts(&mesh), (9, 13, 6, vec![4; 6]));
    bounds(&mesh, [-1.0; 3], [1.0, 1.0, 2.0]);

    let mut mesh = cube();
    ops_topology::extrude_loose(&mut mesh, &set(&[3, 7]), Vec3::Z).unwrap();
    assert_eq!(counts(&mesh), (10, 15, 7, vec![4; 7]));

    let mut mesh = cube();
    ops_topology::extrude_individual(&mut mesh, &[5, 1], 0.5).unwrap();
    assert_eq!(counts(&mesh), (16, 28, 14, vec![4; 14]));
    bounds(&mesh, [-1.0; 3], [1.0, 1.5, 1.5]);
    assert!(boundary_edges(&mesh).is_empty());
}

#[test]
fn dissolving_vertices_edges_and_faces() {
    let mut grid = Primitive::Grid { x_subdivisions: 2, y_subdivisions: 2, size: 2.0 }.build().unwrap();
    ops_topology::dissolve_vertices(&mut grid, &set(&[4])).unwrap();
    assert_eq!(counts(&grid), (8, 8, 1, vec![8]));

    let mut mesh = cube();
    ops_topology::dissolve_edges(&mut mesh, &[(3, 7)]).unwrap();
    assert_eq!(counts(&mesh), (6, 9, 5, vec![3, 3, 4, 4, 4]));
    assert!(boundary_edges(&mesh).is_empty());

    let mut mesh = cube();
    ops_topology::dissolve_faces(&mut mesh, &[5, 1]).unwrap();
    assert_eq!(counts(&mesh), (8, 11, 5, vec![4, 4, 4, 4, 6]));
    assert!(boundary_edges(&mesh).is_empty());
}

#[test]
fn dissolving_wire_vertices_keeps_the_chain_and_ring_connected() {
    let mut wire = Mesh { positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y], loose_edges: vec![[1, 0], [1, 2]], ..Mesh::default() };
    ops_topology::dissolve_vertices(&mut wire, &set(&[1])).unwrap();
    assert_eq!(wire.positions, [Vec3::ZERO, Vec3::Y], "dissolving the bend lost the wire endpoints");
    assert_eq!(wire.edges(), [[0, 1]]);
    assert_eq!(counts(&wire), (2, 1, 0, vec![]));

    let mut ring = Primitive::Circle { vertices: 6, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    ops_topology::dissolve_vertices(&mut ring, &set(&[1, 2])).unwrap();
    assert_eq!(counts(&ring), (4, 4, 0, vec![]));
    let mut edges = ring.edges();
    edges.sort_unstable();
    assert_eq!(edges, [[0, 1], [0, 3], [1, 2], [2, 3]]);
}

#[test]
fn dissolving_wire_vertices_reuses_existing_edges() {
    let mut ring = Primitive::Circle { vertices: 3, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    ops_topology::dissolve_vertices(&mut ring, &set(&[0])).unwrap();
    assert_eq!(ring.loose_edges.len(), 1);
    assert_eq!(counts(&ring), (2, 1, 0, vec![]));

    let mut mesh = cube();
    let [a, b] = mesh.edges()[0];
    mesh.positions.push(Vec3::ZERO);
    mesh.loose_edges.extend([[a, 8], [8, b]]);
    ops_topology::dissolve_vertices(&mut mesh, &set(&[8])).unwrap();
    assert!(mesh.loose_edges.is_empty());
    assert_eq!(counts(&mesh), (8, 12, 6, vec![4; 6]));
}

/// Points on a zigzag, so that no three are in line.
fn points(count: u8) -> Vec<Vec3> {
    (0..count).map(|at| Vec3::new(f32::from(at), f32::from(at % 2), f32::from(at % 3))).collect()
}

#[test]
fn dissolving_where_a_wire_meets_a_face_keeps_one_edge() {
    // The wire takes the triangle's place whichever of the two bends is dissolved first.
    for (face, wires) in [(vec![0, 2, 3], vec![[0, 1], [1, 3]]), (vec![0, 1, 3], vec![[0, 2], [2, 3]])] {
        let mut mesh = Mesh { positions: points(4), faces: vec![face], loose_edges: wires, ..Mesh::default() };
        ops_topology::dissolve_vertices(&mut mesh, &set(&[1, 2])).unwrap();
        assert_eq!(counts(&mesh), (2, 1, 0, vec![]), "the wire between the ends that are left");
        assert_eq!(mesh.positions, [points(4)[0], points(4)[3]]);
    }
    // A face that gets the edge itself has it once.
    for (face, wires) in [(vec![0, 2, 3, 4], vec![[0, 1], [1, 3]]), (vec![0, 1, 3, 4], vec![[0, 2], [2, 3]])] {
        let mut mesh = Mesh { positions: points(5), faces: vec![face], loose_edges: wires, ..Mesh::default() };
        ops_topology::dissolve_vertices(&mut mesh, &set(&[1, 2])).unwrap();
        assert!(mesh.loose_edges.is_empty(), "a face's edge is no wire: {:?}", mesh.loose_edges);
        assert_eq!(counts(&mesh), (3, 3, 1, vec![3]));
    }
}

#[test]
fn dissolving_leaves_points_elsewhere_alone() {
    let far = Vec3::new(9.0, 0.0, 0.0);
    let grid = || {
        let mut grid = Primitive::Grid { x_subdivisions: 2, y_subdivisions: 2, size: 2.0 }.build().unwrap();
        grid.positions.push(far);
        grid
    };
    let mut mesh = grid();
    ops_topology::dissolve_vertices(&mut mesh, &set(&[4])).unwrap();
    assert_eq!((mesh.positions.len(), mesh.positions.last()), (9, Some(&far)), "dissolving a vertex");
    ops_topology::dissolve_vertices(&mut mesh, &set(&[8])).unwrap();
    assert_eq!(mesh.positions.len(), 8, "the point itself is dissolved when it is the one chosen");

    let mut mesh = grid();
    ops_topology::dissolve_edges(&mut mesh, &[(1, 4), (4, 7)]).unwrap();
    assert_eq!(mesh.positions.last(), Some(&far), "dissolving edges");

    let mut mesh = grid();
    ops_topology::dissolve_faces(&mut mesh, &[0, 1, 2, 3]).unwrap();
    assert_eq!(counts(&mesh), (9, 8, 1, vec![8]), "dissolving faces");
    assert_eq!(mesh.positions.last(), Some(&far));
}

#[test]
fn separating_leaves_no_seam_without_its_edge() {
    let mesh = Mesh {
        positions: points(8),
        faces: vec![vec![0, 1, 2], vec![1, 0, 3], vec![0, 4, 5], vec![1, 6, 7]],
        seams: vec![[0, 1]],
        ..Mesh::default()
    };
    let selected = set(&[0, 1, 2, 3]);
    let part = ops_topology::split_off(&mesh, &selected);
    assert_eq!((part.faces.len(), part.seams.clone()), (2, vec![[0, 1]]));
    let mut rest = mesh;
    ops_topology::remove_split(&mut rest, &selected);
    assert_eq!(rest.faces.len(), 2);
    assert!(rest.seams.is_empty(), "both ends stay, the edge between them went with the part: {:?}", rest.seams);
}

#[test]
fn bridging_two_rings() {
    let mut mesh = Primitive::Circle { vertices: 6, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    let mut top = mesh.clone();
    for point in &mut top.positions {
        point.z += 2.0;
    }
    mesh.append(&top);
    let all: BTreeSet<u32> = (0..mesh.vertex_count()).collect();
    let made = ops_topology::bridge(&mut mesh, &all).unwrap();
    assert_eq!(made.len(), 6);
    assert_eq!(counts(&mesh), (12, 18, 6, vec![4; 6]));
    bounds(&mesh, [-0.866, -1.0, 0.0], [0.866, 1.0, 2.0]);
}

#[test]
fn bisecting_with_and_without_clearing() {
    let mut mesh = cube();
    ops_topology::bisect(&mut mesh, Vec3::new(0.0, 0.0, 0.3), Vec3::Z, false, false, false).unwrap();
    assert_eq!(counts(&mesh), (12, 20, 10, vec![4; 10]));

    let mut mesh = cube();
    let cut = ops_topology::bisect(&mut mesh, Vec3::new(0.0, 0.0, 0.3), Vec3::Z, false, true, true).unwrap();
    assert_eq!(counts(&mesh), (8, 12, 6, vec![4; 6]));
    bounds(&mesh, [-1.0; 3], [1.0, 1.0, 0.3]);
    assert!(boundary_edges(&mesh).is_empty(), "the fill closes the cut");
    assert_eq!(cut.len(), 4);
    let mut check = mesh.clone();
    kition_scene_model::ops::recalculate_outside(&mut check);
    assert_eq!(check.faces, mesh.faces, "the fill faces outwards");

    let mut mesh = cube();
    ops_topology::bisect(&mut mesh, Vec3::new(0.0, 0.0, 0.3), Vec3::Z, true, false, false).unwrap();
    assert_eq!(counts(&mesh), (8, 12, 5, vec![4; 5]));
    bounds(&mesh, [-1.0, -1.0, 0.3], [1.0; 3]);
}

#[test]
fn spinning_a_ring() {
    let circle = Primitive::Circle { vertices: 8, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    let all: BTreeSet<u32> = (0..8).collect();
    let mut quarter = circle.clone();
    ops_topology::spin(&mut quarter, &all, 4, 90f32.to_radians(), Vec3::Y, Vec3::new(2.0, 0.0, 0.0)).unwrap();
    assert_eq!(counts(&quarter), (40, 72, 32, vec![4; 32]));
    bounds(&quarter, [-1.0, -1.0, -3.0], [2.0, 1.0, 0.0]);

    let mut whole = circle;
    ops_topology::spin(&mut whole, &all, 8, 360f32.to_radians(), Vec3::Y, Vec3::new(2.0, 0.0, 0.0)).unwrap();
    assert_eq!(counts(&whole), (64, 128, 64, vec![4; 64]));
    bounds(&whole, [-1.0, -1.0, -3.0], [5.0, 1.0, 3.0]);
    assert!(boundary_edges(&whole).is_empty(), "a whole turn closes into a torus");
}

#[test]
fn bevelling_vertices() {
    let mut mesh = cube();
    ops_topology::bevel_vertices(&mut mesh, &(0..8).collect(), 0.2).unwrap();
    let mut sizes = vec![3; 8];
    sizes.extend([8; 6]);
    assert_eq!(counts(&mesh), (24, 36, 14, sizes));
    assert!(boundary_edges(&mesh).is_empty());

    let mut mesh = cube();
    ops_topology::bevel_vertices(&mut mesh, &set(&[7]), 0.2).unwrap();
    assert_eq!(counts(&mesh), (10, 15, 7, vec![3, 4, 4, 4, 5, 5, 5]));
}

#[test]
fn symmetrizing() {
    let mut mesh = cube();
    ops_topology::symmetrize(&mut mesh, 0, true).unwrap();
    assert_eq!(counts(&mesh), (12, 20, 10, vec![4; 10]));
    assert!(boundary_edges(&mesh).is_empty());

    let mut sphere = Primitive::UvSphere { segments: 8, rings: 4, radius: 1.0 }.build().unwrap();
    for point in &mut sphere.positions {
        point.x += 0.3;
    }
    ops_topology::symmetrize(&mut sphere, 0, false).unwrap();
    let (vertices, edges, faces, _) = counts(&sphere);
    assert_eq!((vertices, edges, faces), (30, 60, 32));
    bounds(&sphere, [-0.7, -0.8757, -0.8757], [0.7, 0.8757, 0.8757]);
}

#[test]
fn splitting_a_selection_off() {
    let mut mesh = cube();
    let top: BTreeSet<u32> = set(&[1, 3, 5, 7]);
    let part = ops_topology::split_off(&mesh, &top);
    assert_eq!(counts(&part), (4, 4, 1, vec![4]));
    ops_topology::remove_split(&mut mesh, &top);
    assert_eq!(counts(&mesh), (8, 12, 5, vec![4; 5]), "the shared vertices stay with the sides");
}

#[test]
fn separate_weights_keep_the_two_sides_of_a_coincident_surface_distinct() {
    use kition_scene_model::{ShapeKey, VertexGroup, glam::Vec2};
    let mesh = Mesh {
        positions: [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z].repeat(2),
        faces: vec![vec![0, 1, 2], vec![4, 5, 6]],
        loose_edges: vec![[0, 3], [4, 7]],
        groups: vec![VertexGroup { name: "Lid".into(), weights: vec![0., 0., 0., 0., 1., 0.75, 0.5, 0.25] }],
        shape_keys: vec![ShapeKey {
            name: "Blink".into(),
            value: 0.25,
            offsets: vec![Vec3::X, Vec3::X, Vec3::X, Vec3::X, Vec3::Y, Vec3::Y, Vec3::Y, Vec3::Y],
        }],
        uvs: vec![vec![Vec2::X; 3], vec![Vec2::Y; 3]],
        pinned: vec![1, 6],
        seams: vec![[0, 1], [5, 6]],
        face_sets: vec![4, 9],
        mask: vec![0., 0., 0., 0., 1., 1., 1., 1.],
        ..Mesh::default()
    };
    for selected in [set(&[0, 1, 2, 3]), set(&[4, 5, 6, 7])] {
        let mut remainder = mesh.clone();
        let part = ops_topology::split_off(&mesh, &selected);
        ops_topology::remove_split(&mut remainder, &selected);
        let (a, b) = if selected.contains(&0) { (part, remainder) } else { (remainder, part) };
        for side in [&a, &b] {
            side.validate().unwrap();
            assert_eq!(side.loose_edges, [[0, 3]]);
            assert_eq!(side.shape_keys[0].value, 0.25);
            assert_eq!(side.groups[0].name, "Lid");
        }
        assert_eq!(a.groups[0].weights, [0.; 4]);
        assert_eq!(b.groups[0].weights, [1., 0.75, 0.5, 0.25]);
        assert_eq!(a.shape_keys[0].offsets, [Vec3::X; 4]);
        assert_eq!(b.shape_keys[0].offsets, [Vec3::Y; 4]);
        assert_eq!(a.mask, [0.; 4]);
        assert_eq!(b.mask, [1.; 4]);
        assert_eq!(a.pinned, [1]);
        assert_eq!(b.pinned, [2]);
        assert_eq!(a.seams, [[0, 1]]);
        assert_eq!(b.seams, [[1, 2]]);
        assert_eq!(a.face_sets, [4]);
        assert_eq!(b.face_sets, [9]);
        assert_eq!(a.uvs[0], [Vec2::X; 3]);
        assert_eq!(b.uvs[0], [Vec2::Y; 3]);
    }
}
