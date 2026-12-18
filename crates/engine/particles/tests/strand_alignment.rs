use glam::Vec3;
use kition_scene_particles::{Kind, ParticleSystem, Surface, hair};

#[test]
fn weighted_alignment_in_emitter_space() {
    let mut system = ParticleSystem::new("Fuzz", Kind::Hair);
    system.count = 8;
    system.object_velocity = Vec3::new(0.5, -0.25, 0.);
    system.hair_length = 2.;
    let surface = Surface {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        normals: vec![Vec3::Z; 3],
        triangles: vec![[0, 1, 2]],
        lengths: vec![0.25; 3],
        ..Surface::default()
    };
    let strands = hair::parents(&system, &surface);
    assert_eq!(strands.len(), 8);
    for strand in strands {
        assert_eq!(strand.len(), system.segments as usize + 1);
        let root = strand.first().copied().unwrap_or(Vec3::NAN);
        let tip = strand.last().copied().unwrap_or(Vec3::NAN);
        assert!((tip - root).distance(Vec3::new(0.5, -0.25, 0.5)) < 1e-6, "offset {:?}", tip - root);
    }
}

#[test]
fn child_clump_and_spread_leave_roots_fixed() -> Result<(), serde_json::Error> {
    use kition_scene_particles::Children;
    let mut system = ParticleSystem::new("Coat", Kind::Hair);
    system.count = 1;
    system.children = Children::Interpolated;
    system.child_count = 16;
    system.hair_length = 1.;
    let surface =
        Surface { positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y], normals: vec![Vec3::Z; 3], triangles: vec![[0, 1, 2]], ..Surface::default() };
    let before = hair::strands(&system, &surface);
    let mut settings = serde_json::to_value(&system)?;
    settings["clump"] = 1.0.into();
    let gathered = hair::strands(&serde_json::from_value(settings.clone())?, &surface);
    assert_eq!(gathered.len(), 17);
    let tip = |s: &hair::Strand| s.last().copied().unwrap_or(Vec3::NAN);
    let target = gathered.first().map(tip).unwrap_or(Vec3::NAN);
    for (old, new) in before.iter().zip(&gathered) {
        assert_eq!(old.first(), new.first());
        assert!(target.distance(tip(new)) < 1e-6);
    }
    settings["tipSpread"] = 0.1.into();
    settings["tipShape"] = 2.0.into();
    let spread = serde_json::from_value(settings)?;
    let children = hair::strands(&spread, &surface);
    assert_eq!(children, hair::strands(&spread, &surface));
    assert_eq!(children.first(), gathered.first());
    for (old, new) in gathered.iter().zip(&children).skip(1) {
        assert_eq!(old.first(), new.first());
        let shift = tip(new).distance(tip(old));
        assert!(shift > 0. && shift <= 0.100001);
        let a = old.get(1).copied().unwrap_or(Vec3::NAN);
        let b = new.get(1).copied().unwrap_or(Vec3::NAN);
        assert!((a.distance(b) - shift / (system.segments as f32).powi(2)).abs() < 1e-6);
    }
    Ok(())
}
