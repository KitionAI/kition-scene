//! A small patch crosses a face when pushed too far. The correction should
//! affect only the colliding region and leave unrelated offsets unchanged.
use kition_scene_model::{
    Mesh,
    glam::Vec3,
    motion::{self, surface},
};

#[test]
fn motion_field_follows_the_basis_and_rejects_invalid_input() {
    let points = [Vec3::ZERO, Vec3::Y, Vec3::X];
    let result = motion::offsets(&points, ["x/2", "y+1", "0.4"], "smoothstep(0,2,y)").unwrap();
    assert_eq!(result, [Vec3::ZERO, Vec3::new(0., 1., 0.2), Vec3::ZERO]);
    assert!(motion::field(&points, "frame").is_err());
    assert!(motion::offsets(&points, ["1", "0", "0"], "1.1").is_err());
    assert!(motion::field(&points, "1/x").is_err());
    assert!(surface::Contact::new(&points, "tip".into(), "x>0", Some("y>0")).is_err());
}

#[test]
fn motion_field_protects_new_crossings_without_erasing_an_old_one() {
    let mut mesh = Mesh::default();
    for x in [0., 3.] {
        let i = mesh.positions.len() as u32;
        let shift = Vec3::X * x;
        mesh.positions.extend(
            [
                Vec3::new(-1., -1., 0.),
                Vec3::new(1., -1., 0.),
                Vec3::Y,
                Vec3::Z * if x == 0. { 0.2 } else { -0.2 },
                Vec3::new(0., 0.2, 1.),
                Vec3::new(0.2, 0., 1.),
            ]
            .map(|v| v + shift),
        );
        mesh.faces.extend([vec![i, i + 1, i + 2], vec![i + 3, i + 4, i + 5]]);
    }
    let tris = surface::topology(&mesh).unwrap();
    let mut delta = vec![Vec3::ZERO; 12];
    delta[3].z = -0.6;
    delta[9].z = -0.03;
    let pairs = |offsets: &[Vec3]| {
        let points = mesh.positions.iter().zip(offsets).map(|(a, b)| *a + *b).collect::<Vec<_>>();
        surface::intersections(&tris, &points).unwrap().into_iter().collect::<Vec<_>>()
    };
    assert_eq!(pairs(&delta), [(0, 1), (2, 3)]);
    surface::protect(&mesh, &mesh.positions, &mut delta).unwrap();
    assert_eq!(pairs(&delta), [(2, 3)]);
    assert!(delta[3].z < 0. && delta[3].z >= -0.2);
    assert_eq!(delta[9].z, -0.03);
}
