//! Production commands, including undo and package round trips.
#![allow(clippy::unwrap_used)]
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap()
}
fn key(d: &mut SceneDocument, name: &str, f: i32, z: f32) {
    run(d, "frame.set", json!({"frame":f}));
    run(d, "object.transform", json!({"objects":[name],"location":[0,0,z]}));
    run(d, "animation.insertKey", json!({"objects":[name],"properties":["location"],"frame":f}));
}
fn height(d: &mut SceneDocument, f: i32) -> f32 {
    run(d, "frame.set", json!({"frame":f}));
    let id = d.scene().object_named("Cube").unwrap().id;
    d.scene().world_matrix(id).unwrap().w_axis.z
}
#[test]
fn motion_edit_blends_overlapping_ranges_then_retimes_without_renaming_variables() {
    let mut doc = SceneDocument::create("Motion.kscene", 640, 360).unwrap();
    for (f, z) in [(1, 1.), (2, 3.), (3, 7.), (4, 9.), (5, 3.)] {
        key(&mut doc, "Cube", f, z);
    }
    run(&mut doc, "animation.insertKey", json!({"objects":["Cube"],"frame":3,"range":{"start":3,"end":5,"actionStart":1,"blendIn":2}}));
    assert_eq!([3, 4, 5].map(|f| height(&mut doc, f)), [7., 6., 7.]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(height(&mut doc, 5), 3.);
    run(&mut doc, "edit.redo", json!({}));
    run(
        &mut doc,
        "driver.add",
        json!({"object":"Cube","property":"scale","index":0,"expression":"frameOffset+frame",
        "variables":[{"name":"frameOffset","kind":"singleProperty","target":"Cube","property":"location","index":2}]}),
    );
    run(&mut doc, "driver.set", json!({"object":"Cube","property":"scale","index":0,"additive":true,"expression":"2"}));
    assert!(doc.execute("driver.set", json!({"object":"Cube","property":"scale","index":0,"additive":true,"expression":"?"})).is_err());
    run(&mut doc, "frame.range", json!({"objects":["Cube"],"start":1,"end":9,"scale":2}));
    let mut opened = SceneDocument::open("Again.kscene", &doc.save_package().unwrap()).unwrap();
    assert_eq!(height(&mut opened, 9), 7.);
    assert_eq!(opened.scene().object_named("Cube").unwrap().scale.x, 14.);
    assert_eq!(height(&mut opened, 7), 6.);
    assert_eq!(opened.scene().object_named("Cube").unwrap().scale.x, 12.);
}
#[test]
fn retiming_preserves_scripted_steps_at_exact_frames() {
    for (start, expression) in [(1, "floor(frame)"), (-1, "ceil(frame)")] {
        let mut doc = SceneDocument::create("Steps.kscene", 320, 180).unwrap();
        run(&mut doc, "driver.add", json!({"object":"Cube","property":"location","index":2,"expression":expression}));
        let offsets = [0, 1, 2, 3];
        let before = offsets.map(|i| height(&mut doc, start + i));
        assert_eq!(before, offsets.map(|i| (start + i) as f32));

        run(&mut doc, "frame.range", json!({"objects":["Cube"],"start":start,"end":start+9,"scale":3}));
        let mut back = SceneDocument::open("Steps.kscene", &doc.save_package().unwrap()).unwrap();
        let after = offsets.map(|i| height(&mut back, start + 3 * i));
        assert_eq!(after, before, "retiming shifted the scripted steps for {expression}");
        run(&mut doc, "edit.undo", json!({}));
        assert_eq!(offsets.map(|i| height(&mut doc, start + i)), before);
    }
}

#[test]
fn motion_edit_locks_a_moving_child_and_preserves_the_rest_of_the_take() {
    let mut d = SceneDocument::create("Contact.kscene", 640, 360).unwrap();
    run(&mut d, "object.addEmpty", json!({"name":"Root","location":[0,0,0]}));
    run(&mut d, "object.parent", json!({"objects":["Cube"],"parent":"Root"}));
    for f in 1..=5 {
        key(&mut d, "Root", f, f as f32);
        key(&mut d, "Cube", f, 0.);
    }
    let original = [1, 2, 3, 4, 5].map(|f| height(&mut d, f));
    run(&mut d, "animation.insertKey", json!({"objects":["Cube"],"frame":3,"range":{"start":2,"end":4,"contact":true}}));
    let result = [1, 2, 3, 4, 5].map(|f| height(&mut d, f));
    assert_eq!(result, [original[0], original[2], original[2], original[2], original[4]]);
    run(&mut d, "edit.undo", json!({}));
    assert_eq!([1, 2, 3, 4, 5].map(|f| height(&mut d, f)), original);
    let lock = json!({"objects":["Cube"],"frame":3,"mesh":"Cube","range":{"start":2,"end":4,"contact":true,"expression":"z<0"}});
    run(&mut d, "animation.insertKey", lock);
    assert_eq!([1, 2, 3, 4, 5].map(|f| height(&mut d, f)), result);
    assert!(
        d.execute("animation.insertKey", json!({"objects":["Cube"],"mesh":"Cube","range":{"start":1,"end":3,"contact":true,"expression":"0"}}))
            .is_err()
    );
    for extra in ["mesh", "root"] {
        let error = d.execute("animation.insertKey", json!({"objects":["Cube"],"properties":["location"],(extra):"Cube"})).unwrap_err();
        assert!(error.contains("`root` and `mesh` need a `range`"), "{extra}: {error}");
    }
    assert_eq!([1, 2, 3, 4, 5].map(|f| height(&mut d, f)), result);
}
#[test]
fn motion_edit_detects_a_crossing_only_between_keys_and_preserves_the_playhead() {
    let mut d = SceneDocument::create("Mesh.kscene", 640, 360).unwrap();
    run(
        &mut d,
        "mesh.setGeometry",
        json!({"object":"Cube","positions":[[-1,-1,0],[1,-1,0],[0,1,0],[0,0,0.25],[0,0.2,1],[0.2,0,1]],"faces":[[0,1,2],[3,4,5]]}),
    );
    run(&mut d, "shapeKey.add", json!({"object":"Cube","name":"Dip","expression":{"z":"-0.5","weight":"z == 0.25"}}));
    run(&mut d, "driver.add", json!({"object":"Cube","property":"shapeKey","shapeKey":"Dip","expression":"smoothPulse(frame,1,1.5,2)"}));
    run(&mut d, "frame.set", json!({"frame":10}));
    let check = json!({"object":"Cube","start":1,"end":2,"samples":2,"groups":[{"name":"base","expression":"z==0"}]});
    let r = run(&mut d, "animation.inspectMotion", check.clone());
    assert_eq!(r["added"], 1);
    assert_eq!(r["first"], 1.5);
    assert_eq!(r["baseline"], 0);
    assert_eq!(r["groups"][0]["drift"], 0.0);
    assert_eq!(d.scene().animation.timeline.frame, 10);
    assert_eq!(run(&mut d, "animation.inspectMotion", check), r);
    assert!(d.execute("animation.inspectMotion", json!({"object":"Cube","start":1,"end":100000})).is_err());
    run(&mut d, "edit.undo", json!({}));
    assert!(d.scene().animation.channels.is_empty());
}

#[test]
fn motion_edit_linear_and_eased_weights_are_distinct_before_midpoint() {
    let mut d = SceneDocument::create("Weights.kscene", 640, 360).unwrap();
    for f in 1..=5 {
        key(&mut d, "Cube", f, 8.);
    }
    for f in 7..=11 {
        key(&mut d, "Cube", f, 0.);
    }
    for (kind, expected) in [("linear", 2.), ("bezier", 1.25)] {
        run(&mut d, "animation.insertKey", json!({"objects":["Cube"],"range":{"start":7,"end":11,"actionStart":1,"blendIn":4,"interpolation":kind}}));
        assert_eq!(height(&mut d, 8), expected);
        run(&mut d, "edit.undo", json!({}));
        assert_eq!(height(&mut d, 8), 0.);
    }
}

#[test]
fn motion_edit_new_contact_channels_do_not_hold_the_last_offset_forever() {
    let mut d = SceneDocument::create("Contact.kscene", 640, 360).unwrap();
    run(&mut d, "object.addEmpty", json!({"name":"Root","location":[0,0,0]}));
    run(&mut d, "object.parent", json!({"objects":["Cube"],"parent":"Root"}));
    for f in 1..=5 {
        key(&mut d, "Root", f, f as f32);
    }
    run(&mut d, "animation.insertKey", json!({"objects":["Cube"],"frame":3,"range":{"start":2,"end":4,"contact":true}}));
    assert_eq!([1, 2, 3, 4, 5].map(|f| height(&mut d, f)), [1., 3., 3., 3., 5.]);
}

#[test]
fn motion_edit_contact_preserves_held_endpoints() {
    let mut d = SceneDocument::create("Plant.kscene", 640, 360).unwrap();
    run(&mut d, "object.addEmpty", json!({"name":"Root","location":[0,0,0]}));
    run(&mut d, "object.parent", json!({"objects":["Cube"],"parent":"Root"}));
    for f in 1..=7 {
        key(&mut d, "Root", f, f as f32);
    }
    key(&mut d, "Cube", 4, 2.);
    let playback = |doc: &mut SceneDocument| [1, 2, 3, 4, 5, 6, 7].map(|f| height(doc, f));
    let original = playback(&mut d);
    assert_eq!(original, [3., 4., 5., 6., 7., 8., 9.]);
    let plant = json!({"objects":["Cube"],"frame":4,"range":{"start":3,"end":5,"contact":true}});
    let receipt = run(&mut d, "animation.insertKey", plant.clone());
    let planted = [3., 4., 6., 6., 6., 8., 9.];
    assert_eq!(playback(&mut d), planted, "contact displaced the held ends of an existing track");
    // Nine contact samples and two extra keys on the moving axis alone.
    assert_eq!(receipt["keys"], 11);
    run(&mut d, "edit.undo", json!({}));
    assert_eq!(playback(&mut d), original);
    run(&mut d, "edit.redo", json!({}));
    let mut opened = SceneDocument::open("Plant.kscene", &d.save_package().unwrap()).unwrap();
    assert_eq!(playback(&mut opened), planted);
    let repeat = run(&mut opened, "animation.insertKey", plant);
    assert_eq!(repeat["keys"], 9);
    assert_eq!(playback(&mut opened), planted);
}

fn check_follow(last: f32, camera_first: bool, root_at_last: f32) {
    let mut d = SceneDocument::create("Follow.kscene", 640, 360).unwrap();
    let camera = |doc: &mut SceneDocument| {
        run(doc, "object.transform", json!({"objects":["Camera"],"location":[2,3,100]}));
        run(doc, "animation.insertKey", json!({"objects":["Camera"],"properties":["location"],"frame":last}));
    };
    if camera_first {
        camera(&mut d);
    }
    // Match a four-metre stride to a two-metre stride, blending over four frames.
    for i in 0..5 {
        key(&mut d, "Cube", i + 1, (4 * i) as f32);
        key(&mut d, "Cube", i + 7, (20 + 2 * i) as f32);
    }
    if !camera_first {
        camera(&mut d);
    }
    let range = json!({"start":7,"end":11,"actionStart":1,"axis":2,"follow":true,"blendIn":4,"interpolation":"linear"});
    run(&mut d, "animation.insertKey", json!({"objects":["Camera","Cube"],"root":"Cube","frame":7,"range":range}));
    let position = |doc: &SceneDocument| doc.scene().object_named("Camera").unwrap().location.to_array();
    let check = |doc: &mut SceneDocument| {
        assert_eq!(height(doc, 8), 22.5);
        assert_eq!(position(doc), [2., 3., 100.]);
        for (frame, root) in [(9, 26.), (10, 30.5), (11, 36.)] {
            assert_eq!(height(doc, frame), root);
            assert_eq!(position(doc), [2., 3., 100. + (root - root_at_last)], "camera lost the blended root at {frame}");
        }
    };
    check(&mut d);
    run(&mut d, "edit.undo", json!({}));
    assert_eq!(height(&mut d, 11), 28.);
    assert_eq!(position(&d), [2., 3., 100.]);
    run(&mut d, "edit.redo", json!({}));
    let mut opened = SceneDocument::open("Follow.kscene", &d.save_package().unwrap()).unwrap();
    check(&mut opened);
}

#[test]
fn motion_edit_camera_follows_from_a_key_during_the_blend() {
    check_follow(8., true, 22.5);
}

#[test]
fn motion_edit_camera_follows_from_a_fractional_key() {
    // The new root keys are linear between 22.5 and 26.
    check_follow(8.5, false, 24.25);
}

#[test]
fn motion_edit_contact_keeps_the_hold_of_a_key_outside_it() {
    // The cube's only key is before or after the contact, and holds through it.
    for outside in [1, 7] {
        let mut d = SceneDocument::create("Plant.kscene", 640, 360).unwrap();
        run(&mut d, "object.addEmpty", json!({"name":"Root","location":[0,0,0]}));
        run(&mut d, "object.parent", json!({"objects":["Cube"],"parent":"Root"}));
        for f in 1..=7 {
            key(&mut d, "Root", f, f as f32);
        }
        key(&mut d, "Cube", outside, 2.);
        assert_eq!([1, 2, 3, 4, 5, 6, 7].map(|f| height(&mut d, f)), [3., 4., 5., 6., 7., 8., 9.]);
        run(&mut d, "animation.insertKey", json!({"objects":["Cube"],"frame":4,"range":{"start":3,"end":5,"contact":true}}));
        let mut opened = SceneDocument::open("Plant.kscene", &d.save_package().unwrap()).unwrap();
        let planted = [1, 2, 3, 4, 5, 6, 7].map(|f| height(&mut opened, f));
        assert_eq!(planted, [3., 4., 6., 6., 6., 8., 9.], "the key at {outside} no longer holds beside the contact");
    }
}

#[test]
fn motion_edit_camera_follows_between_the_frames_too() {
    let mut d = SceneDocument::create("Follow.kscene", 640, 360).unwrap();
    for i in 0..5 {
        key(&mut d, "Cube", i + 1, (4 * i) as f32);
        key(&mut d, "Cube", i + 7, (20 + 2 * i) as f32);
    }
    run(&mut d, "object.transform", json!({"objects":["Camera"],"location":[2,3,100]}));
    run(&mut d, "animation.insertKey", json!({"objects":["Camera"],"properties":["location"],"frame":8.5}));
    let range = json!({"start":7,"end":11,"actionStart":1,"axis":2,"follow":true,"blendIn":4,"interpolation":"linear"});
    run(&mut d, "animation.insertKey", json!({"objects":["Camera","Cube"],"root":"Cube","frame":7,"range":range}));
    let apart = |frame: f32| {
        let scene = d.scene().at_frame(frame);
        scene.object_named("Camera").unwrap().location.z - scene.object_named("Cube").unwrap().location.z
    };
    for frame in [8.5, 8.625, 8.75, 8.875, 9., 9.5, 10.25, 11.] {
        assert!((apart(frame) - 75.75).abs() < 1e-3, "at {frame} the camera is {} from the root", apart(frame));
    }
}

#[test]
fn retiming_by_a_third_keeps_scripted_steps_with_the_keys() {
    let mut doc = SceneDocument::create("Steps.kscene", 320, 180).unwrap();
    run(&mut doc, "driver.add", json!({"object":"Cube","property":"location","index":2,"expression":"floor(frame)"}));
    for f in [1, 4, 7, 10] {
        run(&mut doc, "object.transform", json!({"objects":["Cube"],"scale":[f,1,1]}));
        run(&mut doc, "animation.insertKey", json!({"objects":["Cube"],"properties":["scale"],"frame":f}));
    }
    run(&mut doc, "frame.range", json!({"objects":["Cube"],"start":1,"end":4,"scale":0.33333334}));
    let mut back = SceneDocument::open("Steps.kscene", &doc.save_package().unwrap()).unwrap();
    for (frame, was) in [(1, 1.), (2, 4.), (3, 7.), (4, 10.)] {
        assert_eq!(height(&mut back, frame), was, "the step of frame {was} came late");
        assert_eq!(back.scene().object_named("Cube").unwrap().scale.x, was);
    }
}
