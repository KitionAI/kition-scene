#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
use kition_scene_model::glam::{Quat, Vec3};
use kition_scene_model::particles::{self, Children, Kind, ParticleSystem};
use kition_scene_model::{Mesh, ObjectData, Scene, ShapeKey};

fn deformed_coat(children: Children, show_parents: bool) -> (usize, f32, f32) {
    let mut scene = Scene::empty();
    let positions = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X * 4., Vec3::X * 5., Vec3::X * 4. + Vec3::Y];
    let turn = Quat::from_rotation_y(1.1) * Quat::from_rotation_z(0.5);
    let move_root = |p: Vec3| if p.x < 2. { turn * (p * 0.25) + Vec3::Z } else { p };
    let offsets = positions.iter().map(|p| move_root(*p) - *p).collect();
    let key = ShapeKey { name: "Fold".into(), offsets, value: 0. };
    let mesh = Mesh { positions, faces: vec![vec![0, 1, 2], vec![3, 4, 5]], shape_keys: vec![key], ..Mesh::default() };
    let id = scene.add_object("Patches", ObjectData::Mesh(mesh));
    let mut coat = ParticleSystem::new("Down", Kind::Hair);
    coat.count = 40;
    coat.children = children;
    coat.child_count = 3;
    coat.show_parents = show_parents;
    coat.object_velocity = Vec3::X * 0.02;
    coat.strand_roughness = 0.02;
    coat.tip_spread = 0.035;
    coat.hair_length = 0.16;
    scene.object_mut(id).unwrap().particles.push(coat);
    let at_rest = particles::strands(&scene, id, 0, false);
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.;
    let posed = particles::strands(&scene, id, 0, false);
    assert_eq!(at_rest.len(), posed.len());
    let (mut root_error, mut bend_error) = (0_f32, 0_f32);
    for (a, b) in at_rest.iter().zip(&posed) {
        root_error = root_error.max(b[0].distance(move_root(a[0])));
        for (&p, &q) in a.iter().zip(b) {
            let v = p - a[0];
            let expected = if a[0].x < 2. { turn * v } else { v };
            bend_error = bend_error.max(expected.distance(q - b[0]));
        }
    }
    (posed.len(), root_error, bend_error)
}

#[test]
fn coat_binding_follows_the_same_patch_through_a_fold() {
    for (mode, show, count) in [(Children::None, true, 40), (Children::Interpolated, false, 120), (Children::Interpolated, true, 160)] {
        let (n, roots, bends) = deformed_coat(mode, show);
        assert_eq!(n, count);
        assert!(roots < 0.00001 && bends < 0.00001, "{mode:?} {show}: roots {roots}, offsets {bends}");
    }
}
