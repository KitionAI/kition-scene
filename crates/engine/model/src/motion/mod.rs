//! Author edits on ordinary curves and relative keys. No playback state.
pub mod surface;
use std::collections::{BTreeMap, BTreeSet};

use crate::{Channel, Id, Interpolation, Keyframe, Property, Scene, animation::MAX_FRAME, expression};
use glam::Vec3;

/// Scalar field over the undeformed, object-local mesh, in metres.
/// Coordinates stay attached to the same vertices as the pose changes.
pub fn field(points: &[Vec3], formula: &str) -> Result<Vec<f32>, String> {
    let parsed = expression::parse(formula)?;
    if let Some(name) = parsed.names().iter().find(|s| !matches!(s.as_str(), "x" | "y" | "z" | "e" | "pi" | "True" | "False")) {
        return Err(format!("unknown coordinate {name}"));
    }
    if points.len().saturating_mul(formula.len()) > 80_000_000 {
        return Err("field evaluation budget exceeded".into());
    }
    let mut vars = BTreeMap::from([("x".to_string(), 0.), ("y".to_string(), 0.), ("z".to_string(), 0.)]);
    points
        .iter()
        .map(|p| {
            for (v, n) in vars.values_mut().zip(p.to_array()) {
                *v = f64::from(n);
            }
            let v = parsed.eval(&vars)?;
            if v.abs() > 1e9 {
                return Err("field value is out of range".into());
            }
            Ok(v as f32)
        })
        .collect()
}

/// Compile a mask and three displacement components into editable offsets.
pub fn offsets(points: &[Vec3], components: [&str; 3], weight: &str) -> Result<Vec<Vec3>, String> {
    let [x, y, z] = components;
    let mask = field(points, weight)?;
    if !mask.iter().all(|n| (0.0..=1.0).contains(n)) {
        return Err("weights must be between zero and one".into());
    }
    let mut out = vec![Vec3::ZERO; points.len()];
    for (axis, formula) in [(Vec3::X, x), (Vec3::Y, y), (Vec3::Z, z)] {
        for ((point, value), w) in out.iter_mut().zip(field(points, formula)?).zip(&mask) {
            *point += axis * (value * w);
        }
    }
    Ok(out)
}

/// Sample one section into another, matching a source event to a destination
/// event. Before the event the clock may be stretched, afterwards it runs 1:1.
pub struct Transition {
    pub start: i32,
    pub end: i32,
    pub frame: i32,
    pub source: f32,
    pub scale: f32,
    pub blend_in: f32,
    pub linear_blend: bool,
    /// Match translation on one world axis at the event. Children inherit it.
    pub root: Option<(Id, u8)>,
    /// Continue an existing camera track past its last key with the root.
    pub follow: bool,
}

/// The most keys one transition writes.
const MAX_KEYS: usize = 1_000_000;

fn span(start: i32, end: i32) -> Result<usize, String> {
    if start < -MAX_FRAME || end > MAX_FRAME || end < start || end - start >= 4096 {
        return Err("choose an ordered range of at most 4096 frames".into());
    }
    Ok((end - start + 1) as usize)
}

fn replace(c: &mut Channel, start: i32, end: i32, keys: Vec<Keyframe>) {
    let a = c.keys.partition_point(|k| k.frame < start as f32 - 0.0001);
    let b = c.keys.partition_point(|k| k.frame <= end as f32 + 0.0001);
    c.keys.splice(a..b, keys);
}

fn linear(frame: i32, value: f32) -> Keyframe {
    Keyframe { frame: frame as f32, value, interpolation: Interpolation::Linear }
}

impl Transition {
    fn clock(&self, frame: i32) -> f32 {
        let d = (frame - self.frame) as f32;
        self.source + if d < 0. { d * self.scale } else { d }
    }

    /// Only touches the requested range. Sampling happens before any write,
    /// including when the two ranges overlap.
    pub fn apply(&self, scene: &mut Scene, objects: &BTreeSet<Id>) -> Result<usize, String> {
        let count = span(self.start, self.end)?;
        if !(self.start..=self.end).contains(&self.frame)
            || !self.scale.is_finite()
            || self.scale <= 0.
            || !self.source.is_finite()
            || self.clock(self.start) < -(MAX_FRAME as f32)
            || self.clock(self.end) > MAX_FRAME as f32
            || !(0.0..=count as f32).contains(&self.blend_in)
        {
            return Err("invalid event, clock range, speed or blend length".into());
        }
        let mut top = BTreeSet::new();
        for id in objects {
            let o = scene.object(*id).map_err(|e| e.to_string())?;
            if !o.nla.is_empty() {
                return Err("blend the active curves outside the NLA stack".into());
            }
            if o.parent.is_none() {
                top.insert(*id);
            }
        }
        let translation = if let Some((id, axis)) = self.root {
            if axis > 2 || !top.contains(&id) {
                return Err("the root must be an unparented member of objects, axis 0 to 2".into());
            }
            let c = scene
                .channel(id, Property::Location, axis)
                .filter(|c| !c.keys.is_empty() && c.modifiers.is_empty())
                .ok_or("key the root axis first")?;
            Some((axis, c.evaluate(self.frame as f32).ok_or("no destination")? - c.evaluate(self.source).ok_or("no source")?))
        } else {
            None
        };
        if self.follow && (translation.is_none() || scene.camera.is_none_or(|id| !top.contains(&id) || self.root.is_some_and(|r| r.0 == id))) {
            return Err("follow needs a separate root and unparented active camera in objects".into());
        }
        let mut edits = Vec::new();
        let mut root_edit = None;
        let mut follow = None;
        for (index, c) in scene.animation.channels.iter().enumerate() {
            if !objects.contains(&c.target) || c.driver.is_some() || c.keys.is_empty() || c.property.on_material() {
                continue;
            }
            if !c.modifiers.is_empty() {
                return Err("bake curve modifiers before blending".into());
            }
            let motion = translation.filter(|(axis, _)| c.property == Property::Location && c.index == *axis && top.contains(&c.target));
            if self.follow && Some(c.target) == scene.camera {
                if motion.is_some()
                    && let Some(&last) = c.keys.last()
                    && (self.start as f32..self.end as f32).contains(&last.frame)
                {
                    follow = Some((index, last));
                }
                continue;
            }
            if c.property == Property::Location && self.root == Some((c.target, c.index)) {
                root_edit = Some(edits.len());
            }
            if (edits.len() + 1).saturating_mul(count) > MAX_KEYS {
                return Err("too many keys in one transition".into());
            }
            let mut keys = Vec::with_capacity(count);
            for f in self.start..=self.end {
                let u = if self.blend_in > 0. { ((f - self.start) as f32 / self.blend_in).min(1.) } else { 1. };
                let w = if self.linear_blend { u } else { u * u * (3. - 2. * u) };
                let a = c.evaluate(f as f32).ok_or("missing destination key")?;
                let b = c.evaluate(self.clock(f)).ok_or("missing source key")? + motion.map_or(0., |(_, d)| d);
                let v = (1. - w) * a + w * b;
                if !v.is_finite() {
                    return Err("non-finite transition".into());
                }
                keys.push(linear(f, v));
            }
            edits.push((index, self.start, keys));
        }
        // The camera may come before the root in channel order. Follow the motion
        // that will actually play, including the blend at the camera's last key.
        if let Some((index, last)) = follow {
            let (_, _, root) = root_edit.and_then(|slot| edits.get(slot)).ok_or("missing root")?;
            let base = crate::animation::curve_value(root, Property::Location, last.frame, false).ok_or("missing root")?;
            let start = last.frame.floor() as i32 + 1;
            let mut keys = Vec::new();
            for key in root.iter().filter(|key| key.frame >= start as f32) {
                let value = last.value + (key.value - base);
                if !value.is_finite() {
                    return Err("non-finite transition".into());
                }
                keys.push(Keyframe { value, ..*key });
            }
            if edits.len().saturating_mul(count).saturating_add(keys.len()) > MAX_KEYS {
                return Err("too many keys in one transition".into());
            }
            edits.push((index, start, keys));
        }
        if edits.is_empty() {
            return Err("no editable keys to blend".into());
        }
        let changed = edits.len();
        for (index, start, keys) in edits {
            if let Some(c) = scene.animation.channels.get_mut(index) {
                replace(c, start, self.end, keys);
                // The root goes straight from frame to frame: so does the camera from its last key.
                if let Some((_, last)) = follow.filter(|(camera, _)| *camera == index)
                    && let Some(key) = c.keys.iter_mut().find(|key| key.frame == last.frame)
                {
                    key.interpolation = Interpolation::Linear;
                }
            }
        }
        Ok(changed)
    }
}

/// Bake an IK target's fixed world position through its animated parent.
/// Evaluate on an isolated timeline, then replace only the contact interval.
pub fn lock_contact(
    scene: &mut Scene,
    id: Id,
    start: i32,
    end: i32,
    frame: i32,
    patch: Option<(Id, surface::Contact, f32)>,
) -> Result<(Vec3, usize), String> {
    span(start, end)?;
    let object = scene.object(id).map_err(|e| e.to_string())?;
    if !(start..=end).contains(&frame) || !object.constraints.is_empty() || !object.nla.is_empty() || object.physics.is_some() {
        return Err("use an unconstrained target and a reference frame in the contact range".into());
    }
    if scene.animation.channels.iter().any(|c| c.target == id && c.property == Property::Location && (c.driver.is_some() || !c.modifiers.is_empty()))
    {
        return Err("contact location must be directly keyable".into());
    }
    let mut sample = scene.clone();
    sample.go_to_frame(frame as f32);
    let measure = |scene: &Scene| -> Result<Vec3, String> {
        if let Some((target, region, _)) = &patch {
            region.sole(scene, *target)
        } else {
            Ok(scene.world_matrix(id).map_err(|e| e.to_string())?.transform_point3(Vec3::ZERO))
        }
    };
    let tolerance = patch.as_ref().map_or(1e-5, |p| p.2);
    if !tolerance.is_finite() || tolerance <= 0. {
        return Err("expected positive contact tolerance".into());
    }
    let anchor = measure(&sample)?;
    let mut keys = [Vec::new(), Vec::new(), Vec::new()];
    let mut changed = false;
    for f in start..=end {
        sample.go_to_frame(f as f32);
        let parent = sample.parent_frame(id).map_err(|e| e.to_string())?;
        if !parent.is_finite() || parent.determinant().abs() < 1e-10 {
            return Err("singular parent transform".into());
        }
        let mut local = sample.object(id).map_err(|e| e.to_string())?.location;
        let mut error = anchor - measure(&sample)?;
        for _ in 0..8 {
            if error.length() <= tolerance {
                break;
            }
            local += parent.inverse().transform_vector3(error);
            if !local.is_finite() {
                return Err("invalid contact position".into());
            }
            sample.object_mut(id).map_err(|e| e.to_string())?.location = local;
            if !sample.apply_drivers(f as f32).is_empty() {
                return Err("driver evaluation failed while locking contact".into());
            }
            changed = true;
            error = anchor - measure(&sample)?;
        }
        if !error.is_finite() || error.length() > tolerance {
            return Err(format!("unreachable contact at frame {f}, check target and mesh region"));
        }
        for (curve, v) in keys.iter_mut().zip(local.to_array()) {
            curve.push(linear(f, v));
        }
    }
    // A planted mesh may already have subframe roll keys. Preserve them.
    if patch.is_some() && !changed {
        return Ok((anchor, 0));
    }
    // New channels hold their endpoints outside the keyed range. Restore
    // any previously constant components on the neighbouring frames.
    let rest = object.location.to_array();
    let mut written = 3 * span(start, end)?;
    for ((index, mut curve), initial) in (0u8..3).zip(keys).zip(rest) {
        if let Some(c) = scene.animation.channels.iter_mut().find(|c| c.target == id && c.property == Property::Location && c.index == index) {
            // A track holds its first value before its first key and its last after its last.
            // Where the contact cuts into such a hold, keep it on the neighbouring frame.
            let ends = c.keys.first().copied().zip(c.keys.last().copied());
            let held = |frame: i32| {
                let (frame, (first, last)) = (frame as f32, ends?);
                if first.frame > frame + 0.0001 {
                    Some(first.value)
                } else if last.frame < frame - 0.0001 {
                    Some(last.value)
                } else {
                    None
                }
            };
            if start > -MAX_FRAME
                && let (Some(value), Some(sample)) = (held(start - 1), curve.first())
                && value != sample.value
            {
                curve.insert(0, linear(start - 1, value));
                written += 1;
            }
            if end < MAX_FRAME
                && let (Some(value), Some(sample)) = (held(end + 1), curve.last())
                && value != sample.value
            {
                curve.push(linear(end + 1, value));
                written += 1;
            }
            replace(c, start, end, curve);
        } else {
            if start > -MAX_FRAME {
                curve.insert(0, linear(start - 1, initial));
                written += 1;
            }
            if end < MAX_FRAME {
                curve.push(linear(end + 1, initial));
                written += 1;
            }
            scene.animation.channels.push(Channel {
                target: id,
                property: Property::Location,
                index,
                path: String::new(),
                keys: curve,
                driver: None,
                modifiers: vec![],
            });
        }
    }
    Ok((anchor, written))
}

/// The fraction of small whole numbers a scale stands for, if there is one: 0.33333334 is 1/3.
fn ratio(scale: f32) -> Option<(u32, u32)> {
    // Continued fraction: the convergents are the best fractions of their size.
    let (mut before, mut last) = ((0u32, 1u32), (1u32, 0u32));
    let mut rest = f64::from(scale);
    for _ in 0..16 {
        let whole = rest.floor();
        if !(0.0..=4096.0).contains(&whole) {
            return None;
        }
        let next = |last: u32, before: u32| (whole as u32).checked_mul(last)?.checked_add(before).filter(|part| *part <= 4096);
        let found = (next(last.0, before.0)?, next(last.1, before.1)?);
        if (f64::from(found.0) / f64::from(found.1)) as f32 == scale {
            return Some(found);
        }
        (before, last) = (last, found);
        rest = 1.0 / (rest - whole);
    }
    None
}

/// Affine retiming around a fixed scene frame. Rewrite only the time token,
/// never a user variable such as 'frameOffset' or a driver mapping key.
pub fn retime(scene: &mut Scene, ids: &BTreeSet<Id>, anchor: i32, scale: f32) -> Result<usize, String> {
    if anchor.unsigned_abs() > MAX_FRAME as u32 || !(0.001..=1000.).contains(&scale) {
        return Err("choose a frame in range and a scale from 0.001 to 1000".into());
    }
    for id in ids {
        if !scene.object(*id).map_err(|e| e.to_string())?.nla.is_empty() {
            return Err("retime the NLA strips separately".into());
        }
    }
    let mut replacements = Vec::new();
    for (slot, c) in scene.animation.channels.iter().enumerate() {
        if !ids.contains(&c.target) || c.property.on_material() {
            continue;
        }
        if !c.modifiers.is_empty() {
            return Err("bake curve modifiers before retiming".into());
        }
        let mut changed = c.clone();
        if let Some(driver) = &mut changed.driver {
            if driver.kind != crate::drivers::DriverKind::Scripted {
                continue;
            }
            // Invert the key transform directly. Rounding a reciprocal and bias separately
            // can move a whole frame just below a step in floor(frame). So can a scale that is
            // itself a rounded ratio (a third): it is undone as the ratio.
            let clock = match ratio(scale) {
                Some((over, under)) if under > 1 => format!("((frame{:+})*{under}/{over}{anchor:+})", -anchor),
                _ => format!("((frame{:+})/{scale}{anchor:+})", -anchor),
            };
            let mut text = String::new();
            let mut token = String::new();
            for ch in driver.expression.chars().chain(std::iter::once(' ')) {
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    token.push(ch);
                } else {
                    text.push_str(if token == "frame" { &clock } else { &token });
                    token.clear();
                    text.push(ch);
                }
            }
            driver.expression = text.trim_end().to_string();
            driver.check().map_err(|e| e.to_string())?;
        } else {
            let mut last = f32::NEG_INFINITY;
            for k in &mut changed.keys {
                let t = (k.frame - anchor as f32) * scale + anchor as f32;
                if !t.is_finite() || t.abs() > MAX_FRAME as f32 || t - last <= 0.0001 {
                    return Err("retiming would merge or lose keys".into());
                }
                k.frame = t;
                last = t;
            }
        }
        replacements.push((slot, changed));
    }
    if replacements.is_empty() {
        return Err("no active curves to retime".into());
    }
    let count = replacements.len();
    for (slot, c) in replacements {
        if let Some(target) = scene.animation.channels.get_mut(slot) {
            *target = c;
        }
    }
    Ok(count)
}
