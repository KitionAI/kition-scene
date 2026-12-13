//! The fast PNG path uses the camera settings stored in the scene.
#![allow(clippy::unwrap_used)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

#[test]
fn fast_camera_focus_survives_saving_and_can_be_disabled() {
    let mut doc = SceneDocument::create("Focus.kscene", 320, 180).unwrap();
    doc.execute("render.set", json!({"width": 160, "height": 90})).unwrap();
    let original = doc.render_png_at(2, Some(1.0)).unwrap();
    doc.execute("camera.set", json!({"object": "Camera", "dof": {"enabled": true, "focusDistance": 1.0, "fStop": 0.25}})).unwrap();
    let blurred = doc.render_png_at(2, Some(1.0)).unwrap();
    assert_ne!(blurred, original);
    let mut reopened = SceneDocument::open("Focus.kscene", &doc.save_file(None).unwrap()).unwrap();
    assert_eq!(reopened.render_png_at(2, Some(1.0)).unwrap(), blurred);
    reopened.execute("camera.set", json!({"object": "Camera", "dof": {"enabled": false}})).unwrap();
    assert_eq!(reopened.render_png_at(2, Some(1.0)).unwrap(), original);
}
