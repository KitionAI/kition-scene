//! Secondary motion from keyed local shape changes. Integrate the scalar
//! channels once, then mix their offsets. Seeking never replays the rig.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use glam::Vec3;

use crate::animation::{Channel, Interpolation, Property};
use crate::vertex_data::{SHAPE_KEY_RANGE, group};
use crate::{Modifier, ModifierKind, Object, Scene};

pub(super) fn frequency() -> f32 {
    3.0
}
pub(super) fn damping() -> f32 {
    0.8
}

fn tracks<'a>(object: &Object, scene: &'a Scene) -> impl Iterator<Item = &'a Channel> {
    let id = object.id;
    scene.animation.channels.iter().filter(move |c| c.target == id && c.property == Property::ShapeKey && c.driver.is_none() && !c.keys.is_empty())
}

pub(crate) fn hash_history(object: &Object, scene: &Scene, hasher: &mut impl Hasher) {
    if object.modifiers.iter().any(|m| m.enabled && m.is_inertia()) {
        scene.nodes_frame().to_bits().hash(hasher);
        scene.animation.timeline.start.hash(hasher);
        scene.animation.timeline.fps.to_bits().hash(hasher);
        for channel in tracks(object, scene) {
            serde_json::to_string(channel).unwrap_or_default().hash(hasher);
        }
    }
}

struct Spring {
    omega: f64,
    decay: f64,
    wave: f64,
    now: f64,
    start: f64,
}

impl Spring {
    fn new(scene: &Scene, frequency: f32, damping: f32) -> Self {
        let timeline = &scene.animation.timeline;
        let omega = std::f64::consts::TAU * f64::from(frequency) / f64::from(timeline.fps);
        let ratio = f64::from(damping);
        let decay = omega * ratio;
        let now = f64::from(scene.nodes_frame());
        // Hold the first pose before playback. Discard only the exponentially
        // small tail of the response for long animations.
        let start = f64::from(timeline.start).max(now - 20.0 / decay);
        Self { omega, decay, wave: omega * (1.0 - ratio * ratio).sqrt(), now, start }
    }

    // Remaining error after a unit step, and its integral for a unit ramp.
    // The critically damped limit of sin(b t) / b is t.
    fn response(&self, age: f64) -> (f64, f64) {
        let envelope = (-self.decay * age).exp();
        let (sin, cos) = (self.wave * age).sin_cos();
        let sine = envelope * if self.wave == 0.0 { age } else { sin / self.wave };
        let step = envelope * cos + self.decay * sine;
        (step, 2.0 * self.decay / self.omega.powi(2) * (1.0 - step) + sine)
    }

    // Integrate curved segments and modified tracks on a fixed grid. A partial
    // interval at either end keeps the sample times stable when scrubbing.
    fn sampled_lag(&self, left_edge: f64, mut right: f64, value_at: impl Fn(f32) -> Option<f32>) -> f64 {
        let stride = (20.0 / (self.decay * 128.0)).max(0.5);
        let sample = |frame: f64| f64::from(value_at(frame as f32).unwrap_or_default().clamp(SHAPE_KEY_RANGE.0, SHAPE_KEY_RANGE.1));
        let mut value = sample(right);
        let mut integral = self.response(self.now - right).1;
        let mut grid = (right / stride).ceil() - 1.0;
        let mut lag = 0.0;
        for _ in 0..=128 {
            let left = (grid * stride).max(left_edge);
            if left >= right {
                break;
            }
            let next = sample(left);
            let older = self.response(self.now - left).1;
            lag += (next - value) * (older - integral) / (right - left);
            if left <= left_edge {
                break;
            }
            (right, value, integral) = (left, next, older);
            grid -= 1.0;
        }
        lag
    }

    fn lag(&self, channel: &Channel) -> f32 {
        if !channel.modifiers.is_empty() {
            return self.sampled_lag(self.start, self.now, |frame| channel.evaluate(frame)) as f32;
        }
        let clamp = |v: f32| f64::from(v.clamp(SHAPE_KEY_RANGE.0, SHAPE_KEY_RANGE.1));
        let mut lag = 0.0;
        let keys = &channel.keys;
        let first = keys.partition_point(|k| f64::from(k.frame) <= self.start).saturating_sub(1);
        let last = keys.partition_point(|k| f64::from(k.frame) <= self.now);
        let segments = keys.get(first..last.saturating_add(1).min(keys.len())).unwrap_or_default();
        // Integrate steps and ramps at their actual key times, including
        // fractional keys mixed with curved segments.
        for (index, pair) in segments.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            let from = f64::from(a.frame);
            let to = f64::from(b.frame);
            if to <= from || from >= self.now || to <= self.start {
                continue;
            }
            let difference = clamp(a.value) - clamp(b.value);
            let left = from.max(self.start);
            let right = to.min(self.now);
            match a.interpolation {
                Interpolation::Constant => {
                    if to <= self.now {
                        lag += difference * self.response(self.now - to).0;
                    }
                }
                Interpolation::Linear => {
                    let older = self.response(self.now - left).1;
                    let newer = self.response(self.now - right).1;
                    lag += difference * (older - newer) / (to - from);
                }
                Interpolation::Bezier => {
                    // Only the adjacent keys affect these two handles. Avoid
                    // rescanning the whole track for each sample of a long curve.
                    let slot = first + index;
                    let local = keys.get(slot.saturating_sub(1)..(slot + 3).min(keys.len())).unwrap_or_default();
                    lag += self.sampled_lag(left, right, |frame| crate::animation::curve_value(local, Property::ShapeKey, frame, false));
                }
            }
        }
        lag as f32
    }
}

impl Modifier {
    /// Inertia layers operate in the shape keys' original local axes.
    pub fn is_inertia(&self) -> bool {
        matches!(self.kind, ModifierKind::Inertia { .. })
    }

    fn weights<'a>(&self, object: &'a Object, scene: &Scene) -> Result<Option<&'a [f32]>, &'static str> {
        let ModifierKind::Inertia { vertex_group, .. } = &self.kind else { return Ok(None) };
        let mesh = object.mesh().ok_or("choose a mesh with animated shape keys")?;
        if object.modifiers.iter().take_while(|m| m.name != self.name).any(|m| m.enabled && !m.is_inertia()) {
            return Err("move Shape Inertia before skinning and other modifiers");
        }
        if scene.cloth_key(object.id).is_some() {
            return Err("a cloth bake overrides the shape keys");
        }
        if !tracks(object, scene).any(|c| mesh.shape_keys.iter().any(|k| k.name == c.path)) {
            return Err("animate a shape key with keyframes on this object");
        }
        let Some(name) = vertex_group else { return Ok(None) };
        let group =
            group(mesh, name).filter(|g| g.weights.len() == mesh.positions.len()).ok_or("choose an existing vertex group or clear the group")?;
        Ok(Some(&group.weights))
    }

    pub(crate) fn add_inertia(&self, points: &mut [Vec3], object: &Object, scene: &Scene) {
        let ModifierKind::Inertia { factor, frequency, damping, invert_vertex_group, .. } = &self.kind else { return };
        if *factor == 0.0 || self.kind.check().is_err() {
            return;
        }
        let Some(mesh) = object.mesh().filter(|m| m.positions.len() == points.len()) else { return };
        let spring = Spring::new(scene, *frequency, *damping);
        if spring.now <= spring.start {
            return;
        }
        let Ok(weights) = self.weights(object, scene) else { return };
        let keys: HashMap<_, _> = mesh.shape_keys.iter().map(|k| (k.name.as_str(), k)).collect();
        let mut delta = vec![Vec3::ZERO; points.len()];
        for track in tracks(object, scene) {
            let Some(key) = keys.get(track.path.as_str()) else { continue };
            let lag = spring.lag(track);
            if lag == 0.0 || !lag.is_finite() {
                continue;
            }
            for (sum, offset) in delta.iter_mut().zip(&key.offsets) {
                *sum += *offset * lag;
            }
        }
        for (i, (point, shift)) in points.iter_mut().zip(delta).enumerate() {
            let mask = weights.and_then(|w| w.get(i)).map_or(1.0, |&w| if *invert_vertex_group { 1.0 - w } else { w });
            let result = *point + shift * (mask * *factor);
            if result.is_finite() {
                *point = result;
            }
        }
    }
}

/// The first unapplied shape inertia layer in stack order.
pub fn inertia_error(object: &Object, scene: &Scene) -> Option<String> {
    object.modifiers.iter().filter(|m| m.enabled && m.is_inertia()).find_map(|m| {
        let reason = m.weights(object, scene).err()?;
        Some(format!("{}: {reason}", m.name))
    })
}
