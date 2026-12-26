//! Timed spring releases are independent of the seek order.
#![allow(clippy::unwrap_used)]
use kition_scene_model::expression::{parse, valid_name};
use std::{collections::BTreeMap, f64::consts::TAU};

#[test]
fn spring_release_eases_in_then_follows_the_damped_solution() {
    let curve = parse("springPulse(frame,2,6,8,0.6)").unwrap();
    let value = |frame| curve.eval(&BTreeMap::from([("frame".into(), frame)])).unwrap();
    assert_eq!(value(2.), 0.);
    assert_eq!(value(3.), 0.15625);
    assert_eq!(value(4.), 0.5);
    assert_eq!(value(6.), 1.);
    // Damped period = 8 / sqrt(1 - 0.6^2) = 10. Each half-wave
    // has a stationary extremum, with an exponentially falling envelope.
    let minimum = -(-0.6 * TAU * 5. / 8.).exp();
    assert!((value(11.) - minimum).abs() < 1e-12);
    assert!((value(16.) - minimum.powi(2)).abs() < 1e-12);
    assert!(value(6.00001) < 1. && value(6.00001) > 1. - 1e-9);
    assert!(value(5.99999) < 1. && value(5.99999) > 1. - 1e-9);
    assert_eq!(value(0.), 0.);
    assert_eq!(value(6.), 1.);
    assert!((value(11.) - minimum).abs() < 1e-12);
    let retimed = parse("springPulse((frame*3-2),2,6,8,0.6)").unwrap();
    assert_eq!(retimed.eval(&BTreeMap::from([("frame".into(), 4.5)])).unwrap(), value(11.5));
}

#[test]
fn spring_release_handles_critical_damping_and_small_periods() {
    let curve = parse("springPulse(frame,-1,0,1,1)").unwrap();
    let value = |frame| curve.eval(&BTreeMap::from([("frame".into(), frame)])).unwrap();
    assert!((value(1.) - (1. + TAU) * (-TAU).exp()).abs() < 1e-13);
    let mut previous = 1.;
    for i in 1..=100 {
        let now = value(f64::from(i) / 10.);
        assert!(now >= 0. && now <= previous);
        previous = now;
    }
    let tiny = parse("springPulse(frame,1,2,period,0.2)").unwrap();
    let variables = |frame| BTreeMap::from([("frame".into(), frame), ("period".into(), f64::MIN_POSITIVE)]);
    assert_eq!(tiny.eval(&variables(2.)).unwrap(), 1.);
    assert_eq!(tiny.eval(&variables(20.)).unwrap(), 0.);
    assert!(valid_name("springPulse"));
    let both = parse("springPulse + springPulse(2,0,2,4,1)").unwrap();
    assert_eq!(both.eval(&BTreeMap::from([("springPulse".into(), 3.)])).unwrap(), 4.);
}

#[test]
fn spring_release_rejects_bad_arity_and_invalid_windows_even_before_loading() {
    for text in ["springPulse(1,2,3,4)", "springPulse(1,2,3,4,5,6)"] {
        assert!(parse(text).is_err());
    }
    for text in [
        "springPulse(0,2,2,5,0.7)",
        "springPulse(0,3,2,5,0.7)",
        "springPulse(0,2,3,0,1)",
        "springPulse(0,2,3,-1,0.5)",
        "springPulse(0,1,2,3,0.19)",
        "springPulse(0,1,2,3,1.01)",
    ] {
        assert!(parse(text).unwrap().eval(&BTreeMap::new()).is_err(), "{text}");
    }
    assert!(parse("springPulse(0,1,2,p,0.6)").unwrap().eval(&BTreeMap::from([("p".into(), f64::INFINITY)])).is_err());
}
