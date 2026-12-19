//! Edit independent jumps without baking new keys.
#![allow(clippy::unwrap_used)]
use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

#[test]
fn motion_curve_drivers_edit_and_reopen() {
    let mut doc = SceneDocument::create("Take.kscene", 1280, 720).unwrap();
    doc.execute(
        "driver.add",
        json!({"object":"Cube","property":"location","index":2,"expression":"flightArc(frame,2,10,0.25)+flightArc(frame,11,23,0.375)"}),
    )
    .unwrap();
    doc.execute("driver.add", json!({"object":"Cube","property":"scale","index":2,"expression":"1-0.125*smoothPulse(frame,8,10,16)"})).unwrap();
    doc.execute("frame.set", json!({"frame":6})).unwrap();
    assert_eq!(doc.scene().object_named("Cube").unwrap().location.z, 0.25);
    doc.execute(
        "driver.set",
        json!({"object":"Cube","property":"location","index":2,"expression":"flightArc(frame,2,10,0.5)+flightArc(frame,11,23,0.375)"}),
    )
    .unwrap();
    let mut reopened = SceneDocument::open("Take.kscene", &doc.save_file(None).unwrap()).unwrap();
    for (frame, z, scale) in [(17, 0.375, 1.), (10, 0., 0.875), (6, 0.5, 1.), (2, 0., 1.), (23, 0., 1.), (13, 0.20833333, 0.9375)] {
        reopened.execute("frame.set", json!({"frame":frame})).unwrap();
        let cube = reopened.scene().object_named("Cube").unwrap();
        assert!((cube.location.z - z).abs() < 1e-6);
        assert_eq!(cube.scale.z, scale);
    }
}
