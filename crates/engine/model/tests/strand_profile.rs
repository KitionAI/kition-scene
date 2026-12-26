//! Generated geometry keeps the visible strands separate from the grooming guides.
use kition_scene_model::glam::Vec3;
use kition_scene_model::particles::{self, Cache, Kind, ParticleSystem, View};
use kition_scene_model::{ObjectData, Primitive, Scene};
use serde_json::json;

fn coat(settings: serde_json::Value) -> Result<(Scene, u32), Box<dyn std::error::Error>> {
    let mut scene = Scene::empty();
    let id = scene.add_object("Patch", ObjectData::mesh(Primitive::Plane { size: 2. }.build()?));
    let mut data = serde_json::to_value(ParticleSystem::new("Coat", Kind::Hair))?;
    data.as_object_mut().ok_or("settings object")?.extend(settings.as_object().ok_or("profile overrides")?.clone());
    scene.object_mut(id)?.particles.push(serde_json::from_value(data)?);
    Ok((scene, id))
}

#[test]
fn profile_guides_can_be_hidden_without_losing_their_children() {
    let (scene, id) = coat(json!({"count":4,"children":"interpolated","childCount":3,"showParents":false,"hairLength":1.,
                                 "childLengthFactor":0.75,"childLengthThreshold":0.}))
    .unwrap();
    let local = particles::surface(&scene, id, false).unwrap();
    let system = scene.object(id).unwrap().particles.first().unwrap();
    assert_eq!(particles::hair::parents(system, &local).len(), 4);
    let shown = particles::strands(&scene, id, 0, false);
    assert_eq!(shown.len(), 12);
    assert_eq!(shown, particles::hair::strands(system, &local));
    for strand in shown {
        assert!((particles::hair::length(&strand) - 0.75).abs() < 1e-5);
    }
    let (plain, patch) = coat(json!({"count":4,"showParents":false})).unwrap();
    assert_eq!(particles::strands(&plain, patch, 0, false).len(), 4);
}

#[test]
fn profile_tip_and_shape_control_the_ribbon_width() {
    let (scene, _) = coat(json!({"count":1,"segments":4,"strandWidth":0.1,"tipWidth":0.02,"closeTip":false,"strandShape":-0.5})).unwrap();
    let view = View { eye: Some(Vec3::new(0., -8., 3.)), ..View::default() };
    let made = particles::realize(&scene, view, &mut Cache::new()).unwrap();
    let mesh = made.scene.objects.last().unwrap().mesh().unwrap();
    let widths: Vec<_> = mesh.positions.as_chunks::<2>().0.iter().map(|[a, b]| a.distance(*b)).collect();
    let [root, _, mid, _, tip] = widths.as_slice() else { panic!("incorrect strand geometry") };
    assert!((*root - 0.1).abs() < 1e-5);
    assert!((*tip - 0.02).abs() < 1e-5);
    assert!(*mid < 0.06 && *mid > 0.02);
}

#[test]
fn profile_roughness_bends_children_but_keeps_roots_and_seed() {
    let settings = json!({"count":2,"segments":6,"children":"simple","childCount":6,"strandRoughness":0.08,"roughnessScale":0.4});
    let (rough, id) = coat(settings.clone()).unwrap();
    let mut smooth = settings;
    smooth["strandRoughness"] = 0.into();
    let (plain, patch) = coat(smooth).unwrap();
    let a = particles::strands(&rough, id, 0, false);
    let b = particles::strands(&plain, patch, 0, false);
    assert_eq!(a.len(), 14);
    assert_eq!(a, particles::strands(&rough, id, 0, false));
    for (n, (bent, straight)) in a.iter().zip(b).enumerate() {
        assert_eq!(bent.first(), straight.first());
        if n < 2 {
            assert_eq!(*bent, straight);
        } else {
            assert!(bent.windows(3).any(|s| matches!(s,[p,q,r] if (*q-*p).cross(*r-*q).length()>1e-6)));
        }
    }
}

#[test]
fn clump_noise_varies_attraction_without_shifting_roots_or_guides() {
    let options = json!({"count":4,"children":"simple","childCount":8,"childRadius":0.3,"clump":0.8,"clumpNoiseScale":0.14});
    let (scene, id) = coat(options.clone()).unwrap();
    let mut plain = options;
    plain["clumpNoiseScale"] = 0.into();
    let (base, patch) = coat(plain).unwrap();
    let a = particles::strands(&scene, id, 0, false);
    let b = particles::strands(&base, patch, 0, false);
    assert_eq!(a.len(), 36);
    assert_eq!(a, particles::strands(&scene, id, 0, false));
    assert_eq!(a.get(..4), b.get(..4));
    let mut changed = 0;
    for (one, two) in a.iter().zip(&b).skip(4) {
        assert_eq!(one.first(), two.first());
        if one.last().unwrap().distance(*two.last().unwrap()) > 1e-5 {
            changed += 1;
        }
    }
    assert!(changed > 20, "{changed} different tips");
}
