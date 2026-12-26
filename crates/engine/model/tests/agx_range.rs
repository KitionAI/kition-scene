//! The neutral axis of the display transform is independent of the scene.
use kition_scene_model::color::{ColorManagement, ViewTransform};

#[test]
fn agx_preserves_middle_grey_and_the_neutral_axis() {
    let view = ColorManagement { view: ViewTransform::Agx, ..ColorManagement::default() };
    let grey = 0.18;
    for (level, target) in [(grey, grey), (0., 0.), (grey * 2f32.powf(6.5), 1.)] {
        let mapped = view.apply([level; 3]);
        assert!(mapped.iter().all(|value| (value - target).abs() < 1e-5), "{level} -> {mapped:?}");
    }
    let mut last = [0.; 3];
    for n in -159..=104 {
        let level = grey * 2f32.powf(n as f32 / 16.);
        let mapped = view.apply([level; 3]);
        assert!(mapped.into_iter().zip(last).all(|(next, previous)| next > previous));
        assert!(mapped.iter().all(|v| (*v - mapped[0]).abs() < 1e-5));
        last = mapped;
    }
}
