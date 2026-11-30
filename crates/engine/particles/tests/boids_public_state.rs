//! The reference values in `fixtures/boids-public-state.json` and
//! `fixtures/boids-mixed-public-state.json`: identical particle motion state with different seeds
//! turns differently, so the motion state does not hold the random state some turns use.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::Value;

#[test]
fn recorded_seed_dependent_turns_begin_from_identical_public_motion_state() {
    let simple: Value = serde_json::from_str(include_str!("fixtures/boids-public-state.json")).unwrap();
    assert_eq!(simple["seed0"][1], simple["seed1MatchingPublicState"][1]);
    assert_ne!(simple["seed0"][2], simple["seed1MatchingPublicState"][2]);
    assert_ne!(simple["seed0"][2], simple["velocityOverrideControl"][2]);
    let mixed: Value = serde_json::from_str(include_str!("fixtures/boids-mixed-public-state.json")).unwrap();
    assert_eq!(mixed["observations"].as_array().unwrap().len(), 2);
    for observation in mixed["observations"].as_array().unwrap() {
        assert_eq!(observation["seed0"]["samples"][0], observation["seed1MatchingPublicState"]["samples"][0]);
        assert_ne!(observation["seed0"]["samples"][1], observation["seed1MatchingPublicState"]["samples"][1]);
    }
}
