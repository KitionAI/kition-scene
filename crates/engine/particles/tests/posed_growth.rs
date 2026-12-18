#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use glam::{Quat, Vec3};
use kition_scene_particles::{Children, Kind, ParticleSystem, Surface, hair};

#[test]
fn posed_growth_keeps_the_patch_and_the_emitter_direction() {
    let rest = Surface {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X * 2., Vec3::X * 3., Vec3::X * 2. + Vec3::Y],
        normals: vec![Vec3::Z; 6],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
        lengths: vec![0.5; 6],
        ..Surface::default()
    };
    let turn = Quat::from_rotation_y(1.);
    let deform = |p: Vec3| turn * if p.x < 1.5 { p * 0.2 } else { p };
    let posed = Surface { positions: rest.positions.iter().copied().map(deform).collect(), normals: vec![turn * Vec3::Z; 6], ..rest.clone() };
    let mut coat = ParticleSystem::new("Down", Kind::Hair);
    coat.use_modifier_stack = true;
    coat.count = 32;
    coat.object_velocity = Vec3::X * 0.05;
    coat.hair_length = 0.12;
    let offset = (turn * Vec3::Z * coat.hair_length + coat.object_velocity * ParticleSystem::HAIR_GROWTH_SECONDS) * 0.5;
    for (kind, show, count) in [(Children::None, true, 32), (Children::Interpolated, false, 64), (Children::Simple, true, 96)] {
        coat.children = kind;
        coat.child_count = 2;
        coat.child_radius = 0.;
        coat.show_parents = show;
        let strands = hair::bound_strands(&coat, &rest, &posed);
        let original = hair::strands(&coat, &rest);
        assert_eq!(strands.len(), count);
        assert_eq!(original.len(), count);
        for (strand, initial) in strands.iter().zip(original) {
            let root = strand[0];
            assert!(root.distance(deform(initial[0])) < 1e-5);
            assert!((strand.last().unwrap() - root).distance(offset) < 1e-5);
        }
    }
}
