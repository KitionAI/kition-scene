//! Retune one landing in a driver with several motion windows.
#![allow(clippy::unwrap_used)]
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

fn height(d: &mut SceneDocument, frame: i32) -> f32 {
    d.execute("frame.set", json!({"frame":frame})).unwrap();
    d.scene().object_named("Cube").unwrap().location.z
}
#[test]
fn spring_release_can_be_retuned_undone_and_reopened() {
    let mut d = SceneDocument::create("Bounce.kscene", 1280, 720).unwrap();
    d.execute(
        "driver.add",
        json!({"object":"Cube","property":"location","index":2,"expression":"flightArc(frame,1,9,0.3)-0.1*springPulse(frame,9,12,8,0.6)"}),
    )
    .unwrap();
    let before = height(&mut d, 17);
    assert!(before > 0.);
    d.execute(
        "driver.set",
        json!({"object":"Cube","property":"location","index":2,"expression":"flightArc(frame,1,9,0.3)-0.1*springPulse(frame,9,12,8,1)"}),
    )
    .unwrap();
    let after = d.scene().object_named("Cube").unwrap().location.z;
    assert!(after < 0.);
    d.execute("edit.undo", json!({})).unwrap();
    assert_eq!(d.scene().object_named("Cube").unwrap().location.z, before);
    d.execute("edit.redo", json!({})).unwrap();
    assert_eq!(d.scene().object_named("Cube").unwrap().location.z, after);
    let mut loaded = SceneDocument::open("Bounce.kscene", &d.save_file(None).unwrap()).unwrap();
    for (f, z) in [(12, -0.1), (5, 0.3), (17, after), (9, 0.), (17, after)] {
        assert!((height(&mut loaded, f) - z).abs() < 1e-6);
    }
}
