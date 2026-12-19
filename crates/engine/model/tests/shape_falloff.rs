//! Proportional shape edits measure distance on the surface being adjusted.
use std::collections::BTreeSet;

use kition_scene_model::Mesh;
use kition_scene_model::glam::Vec3;
use kition_scene_model::proportional::{Falloff, Proportional, weights, weights_at};

#[test]
fn shape_falloff_uses_current_lengths_and_stays_on_the_selected_island() {
    let mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::X * 2., Vec3::X * 3., Vec3::Z],
        loose_edges: vec![[0, 1], [1, 2], [2, 3]],
        ..Default::default()
    };
    // A folded strip beside an unconnected point. The last strip vertex
    // approaches the first one but is still far away along the edges.
    let posed = [Vec3::ZERO, Vec3::X * 0.5, Vec3::X * 0.5 + Vec3::Y, Vec3::Y * 0.25, Vec3::ZERO];
    let selection = BTreeSet::from([0]);
    let along = Proportional { radius: 2., falloff: Falloff::Linear, connected: true };
    assert_eq!(weights(&mesh, &selection, along), [(1, 0.5)]);
    assert_eq!(weights_at(&mesh, &posed, &selection, along), [(1, 0.75), (2, 0.25)]);
    let across = Proportional { connected: false, ..along };
    let points = weights_at(&mesh, &posed, &selection, across);
    assert!(points.contains(&(3, 0.875)));
    assert!(points.contains(&(4, 1.)));
    let tiny = Proportional { radius: 1e-25, ..across };
    assert_eq!(weights_at(&mesh, &posed, &selection, tiny), [(4, 1.)]);
    assert_eq!(weights_at(&mesh, &posed, &BTreeSet::from([0, 2]), along).iter().find(|(i, _)| *i == 1), Some(&(1, 0.75)));
}
