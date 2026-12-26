//! A shared edge separates two UV islands on a deforming patch.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::particles::{self, Cache, Children, Kind, ParticleSystem, View};
use kition_scene_model::{Mesh, ObjectData, Scene, ShapeKey};

fn patch(children: Children, show: bool) -> Scene {
    let mut scene = Scene::empty();
    let mesh = Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ONE - Vec3::Z],
        faces: vec![vec![0, 1, 2], vec![1, 3, 2]],
        uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::X * 3., Vec2::ONE + 2. * Vec2::X, Vec2::Y + 2. * Vec2::X]],
        shape_keys: vec![ShapeKey { name: "Lift".into(), offsets: vec![Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::Z * 4.], value: 0. }],
        ..Mesh::default()
    };
    let id = scene.add_object("Patch", ObjectData::mesh(mesh));
    let mut system = ParticleSystem::new("Down", Kind::Hair);
    system.count = 12;
    system.children = children;
    system.child_count = 3;
    system.show_parents = show;
    system.segments = 2;
    system.use_emitter_uv = true;
    scene.object_mut(id).unwrap().particles.push(system);
    scene
}

fn ribbons(scene: &Scene) -> Mesh {
    let made = particles::realize(scene, View { eye: Some(Vec3::new(0., -20., 10.)), ..View::default() }, &mut Cache::new()).unwrap();
    made.scene.objects.last().unwrap().mesh().unwrap().clone()
}

#[test]
fn hair_root_uv_matches_the_visible_face_across_a_seam_and_stays_attached() {
    for show in [false, true] {
        for after in [false, true] {
            let mut scene = patch(Children::Interpolated, show);
            scene.objects[0].particles[0].use_modifier_stack = after;
            let still = ribbons(&scene);
            assert_eq!(still.uvs.len(), if show { 96 } else { 72 });
            let mut islands = [false; 2];
            for (i, pair) in still.uvs.as_chunks::<2>().0.iter().enumerate() {
                let root = (still.positions[6 * i] + still.positions[6 * i + 1]) * 0.5;
                let side = usize::from(root.x + root.y > 1.);
                islands[side] = true;
                let expected = root.truncate() + 2. * side as f32 * Vec2::X;
                assert!(pair.iter().flatten().all(|uv| uv.distance(expected) < 1e-5));
            }
            assert_eq!(islands, [true, true]);
            scene.objects[0].mesh_mut().unwrap().shape_keys[0].value = 1.;
            let moved = ribbons(&scene);
            assert_ne!(still.positions, moved.positions);
            assert_eq!(still.uvs, moved.uvs);
        }
    }
}

#[test]
fn hair_root_uv_keeps_simple_children_with_their_guide_and_defaults_to_a_ramp() {
    let mut scene = patch(Children::Simple, true);
    let all = ribbons(&scene);
    scene.objects[0].particles[0].show_parents = false;
    let hidden = ribbons(&scene);
    assert_eq!(hidden.uvs.len(), 72);
    for (n, faces) in hidden.uvs.as_chunks::<6>().0.iter().enumerate() {
        assert!(faces.iter().flatten().all(|uv| *uv == all.uvs[n * 2][0]));
    }
    scene.objects[0].particles[0].use_emitter_uv = false;
    let ramp = ribbons(&scene);
    assert_eq!(ramp.uvs[0][0], Vec2::new(0., 0.5));
    assert_eq!(ramp.uvs[1][1], Vec2::new(1., 0.5));
    scene.objects[0].particles[0].use_emitter_uv = true;
    scene.objects[0].mesh_mut().unwrap().uvs.clear();
    assert_eq!(ramp.uvs, ribbons(&scene).uvs);
}
