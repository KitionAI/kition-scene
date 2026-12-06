//! glTF animations: object transforms out and in.
//!
//! Out: an object's node is sampled from its first key to its last at `frame / fps` seconds:
//! at its keys' frames when its keys are linear (with the whole frames between two keys added
//! where the motion strays from the straight blend glTF draws), held at them when they are
//! constant, and at every whole frame otherwise (curves, modifiers, constraints, simulations).
//! Translation, rotation, and scale are each written when they move, as two keys when they hold
//! away from the node's own value, and not at all when they stay at it. Properties glTF cannot
//! animate without extensions (hidden, light power and colour, lens, material colour) stay out.
//!
//! In: each animated node's translation, rotation, and scale are read at every time any of its
//! samplers has, and turned into location, rotation (XYZ Euler, unwrapped so it does not jump
//! by whole turns), and scale keys relative to the object's parent. Linear and cubic-spline
//! samplers become linear keys at their times, step samplers constant keys.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use kition_scene_model::glam::{Mat3, Mat4, Quat, Vec3};
use kition_scene_model::scene::matrix_euler;
use kition_scene_model::{Id, Interpolation, Mesh, ObjectData, Property, Scene, SceneError};
use serde_json::{Value, json};

use super::{Document, FLOAT, View, Writer, is_oriented, read_u32, to_gltf_world, usize_of, y_up};
use crate::{ImportedChannel, ImportedObject, MAX_ITEMS, invalid};

/// The most samples one exported animation may write per node.
const MAX_SAMPLES: i64 = 100_000;
/// How far a sample may stray from the straight blend of its neighbours before the frames
/// between two keys are sampled too.
const TOLERANCE: f32 = 1e-4;

/// A node's local matrix in glTF space, as the exporter writes it.
fn local_matrix(scene: &Scene, id: Id, exported: &HashMap<Id, usize>) -> Result<Mat4, SceneError> {
    let object = scene.object(id)?;
    let world = to_gltf_world(scene.world_matrix(id)?, is_oriented(&object.data));
    let mut parent = object.parent;
    while let Some(at) = parent {
        if exported.contains_key(&at) {
            break;
        }
        parent = scene.object(at)?.parent;
    }
    Ok(match parent {
        Some(parent) => to_gltf_world(scene.world_matrix(parent)?, is_oriented(&scene.object(parent)?.data)).inverse() * world,
        None => world,
    })
}

fn transform_channel(property: Property) -> bool {
    matches!(property, Property::Location | Property::Rotation | Property::Scale)
}

impl Writer {
    pub(super) fn floats(&mut self, values: &[f32], kind: &str, components: usize, bounds: bool) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 4);
        for value in values {
            bytes.extend(value.to_le_bytes());
        }
        let view = self.view(&bytes, None);
        let mut accessor = json!({ "bufferView": view, "componentType": FLOAT, "count": values.len() / components.max(1), "type": kind });
        if bounds
            && let (Some(min), Some(max), Value::Object(map)) =
                (values.iter().copied().reduce(f32::min), values.iter().copied().reduce(f32::max), &mut accessor)
        {
            map.insert("min".into(), json!([min]));
            map.insert("max".into(), json!([max]));
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// The input accessor of these times (one per distinct list).
    fn times(&mut self, times: &[f32]) -> usize {
        let key: Vec<u32> = times.iter().map(|time| time.to_bits()).collect();
        if let Some(found) = self.times.get(&key) {
            return *found;
        }
        let accessor = self.floats(times, "SCALAR", 1, true);
        self.times.insert(key, accessor);
        accessor
    }
}

/// glTF animation channels and their samplers (sampler indices from 0).
#[derive(Debug, Clone, Default)]
pub(super) struct Tracks {
    pub channels: Vec<Value>,
    pub samplers: Vec<Value>,
}

impl Tracks {
    /// Appends `other`'s channels and samplers.
    pub(super) fn extend(&mut self, other: Tracks) {
        let offset = self.samplers.len() as u64;
        self.samplers.extend(other.samplers);
        for mut channel in other.channels {
            if let Some(sampler) = channel.get("sampler").and_then(Value::as_u64)
                && let Some(map) = channel.as_object_mut()
            {
                map.insert("sampler".into(), json!(sampler + offset));
            }
            self.channels.push(channel);
        }
    }

    /// Writes one property of a node sampled at `frames` (`values` per frame, `width` numbers
    /// each, quaternions when `rotation`): left out when every sample is the node's `rest` (what
    /// the node itself holds), two keys when it holds still elsewhere, else every sample.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn write(
        &mut self,
        writer: &mut Writer,
        node: usize,
        path: &str,
        frames: &[f32],
        values: &[&[f32]],
        rest: &[f32],
        rotation: bool,
        step: bool,
        fps: f32,
    ) {
        let near = |a: &[f32], b: &[f32], tolerance: f32| {
            a.len() == b.len() && {
                let same = a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance);
                same || (rotation && a.iter().zip(b).all(|(x, y)| (x + y).abs() <= tolerance))
            }
        };
        let Some(first) = values.first() else { return };
        if values.iter().all(|value| near(value, rest, 1e-5)) {
            return;
        }
        let still = values.iter().all(|value| value.len() == first.len() && value.iter().zip(first.iter()).all(|(a, b)| (a - b).abs() <= 1e-6));
        let (frames, values): (Vec<f32>, Vec<&[f32]>) = match (still, frames.first(), frames.last()) {
            (true, Some(start), Some(end)) if frames.len() > 1 => (vec![*start, *end], vec![first, first]),
            _ => (frames.to_vec(), values.to_vec()),
        };
        let times: Vec<f32> = frames.iter().map(|frame| frame / fps).collect();
        let flat: Vec<f32> = values.iter().flat_map(|value| value.iter().copied()).collect();
        let width = first.len();
        let (kind, components) = match (path, width) {
            ("weights", _) => ("SCALAR", 1),
            (_, 3) => ("VEC3", 3),
            (_, 4) => ("VEC4", 4),
            _ => ("SCALAR", 1),
        };
        let input = writer.times(&times);
        let output = writer.floats(&flat, kind, components, false);
        let interpolation = if step { "STEP" } else { "LINEAR" };
        self.samplers.push(json!({ "input": input, "output": output, "interpolation": interpolation }));
        self.channels.push(json!({ "sampler": self.samplers.len() - 1, "target": { "node": node, "path": path } }));
    }
}

/// How a node's motion is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// Every whole frame (curves, modifiers, constraints, simulations: what keys cannot say).
    Dense,
    /// The keys' frames (linear keys), with the whole frames between two keys added where the
    /// motion strays from the straight blend glTF draws between them.
    Keys,
    /// The keys' frames, held (constant keys).
    Step,
}

/// The frames a node is sampled over: its keyed range, its keys' frames, and how.
#[derive(Debug, Clone)]
pub(super) struct Plan {
    pub first: f32,
    pub last: f32,
    pub keys: Vec<f32>,
    pub mode: Mode,
}

impl Plan {
    pub(super) fn new(first: f32, last: f32) -> Self {
        Self { first, last, keys: Vec::new(), mode: Mode::Step }
    }

    /// Takes in keyed channel `keys` (with `modifiers` or a driver making it dense); a rotation
    /// turning more than half a turn between two keys is dense too.
    pub(super) fn add(&mut self, keys: &[kition_scene_model::Keyframe], modified: bool, rotation: bool) {
        let (Some(start), Some(end)) = (keys.first(), keys.last()) else { return };
        self.first = self.first.min(start.frame);
        self.last = self.last.max(end.frame);
        self.keys.extend(keys.iter().map(|key| key.frame));
        let held = keys.len() < 2 || keys.iter().rev().skip(1).all(|key| key.interpolation == Interpolation::Constant);
        let linear = keys.iter().rev().skip(1).all(|key| matches!(key.interpolation, Interpolation::Linear | Interpolation::Constant));
        let turning = rotation && keys.windows(2).any(|pair| matches!(pair, [a, b] if (b.value - a.value).abs() > std::f32::consts::PI));
        self.mode = match self.mode {
            Mode::Dense => Mode::Dense,
            _ if modified || !linear || turning => Mode::Dense,
            Mode::Step if held => Mode::Step,
            _ => Mode::Keys,
        };
    }

    pub(super) fn dense(&mut self) {
        self.mode = Mode::Dense;
    }
}

/// What samples hold: a node's translation, rotation, and scale (ten numbers), or weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Transform,
    Weights,
}

/// The straight blend glTF draws between samples `a` and `b` at `t`.
fn between(a: &[f32], b: &[f32], t: f32, layout: Layout) -> Vec<f32> {
    let mut out: Vec<f32> = a.iter().zip(b).map(|(x, y)| x + (y - x) * t).collect();
    if layout == Layout::Transform
        && let (Some(qa), Some(qb)) = (a.get(3..7), b.get(3..7))
    {
        let (qa, mut qb) = (Quat::from_slice(qa), Quat::from_slice(qb));
        if qa.dot(qb) < 0.0 {
            qb = -qb;
        }
        let q = qa.slerp(qb, t).normalize().to_array();
        for (slot, value) in out.iter_mut().skip(3).take(4).zip(q) {
            *slot = value;
        }
    }
    out
}

/// Whether two samples are the same within the tolerance (quaternions either way round).
fn close(a: &[f32], b: &[f32], layout: Layout) -> bool {
    let near = |x: &[f32], y: &[f32], sign: f32| x.iter().zip(y).all(|(p, q)| (p - sign * q).abs() <= TOLERANCE * p.abs().max(1.0));
    match (layout, a.get(3..7), b.get(3..7)) {
        (Layout::Transform, Some(qa), Some(qb)) => {
            near(a.get(..3).unwrap_or(&[]), b.get(..3).unwrap_or(&[]), 1.0)
                && near(a.get(7..).unwrap_or(&[]), b.get(7..).unwrap_or(&[]), 1.0)
                && (near(qa, qb, 1.0) || near(qa, qb, -1.0))
        }
        _ => near(a, b, 1.0),
    }
}

/// Samples `at` over `plan`: (frame, value) pairs in frame order, quaternions kept on one side
/// of the double cover.
pub(super) fn sample(
    plan: &Plan,
    layout: Layout,
    at: &mut dyn FnMut(f32) -> Result<Vec<f32>, SceneError>,
) -> Result<Vec<(f32, Vec<f32>)>, SceneError> {
    let too_long = || invalid("an animation is too long to export");
    let frames: Vec<f32> = match plan.mode {
        Mode::Dense => {
            let (first, last) = (plan.first.floor() as i64, plan.last.ceil() as i64);
            if last - first + 1 > MAX_SAMPLES {
                return Err(too_long());
            }
            (first..=last).map(|frame| frame as f32).collect()
        }
        Mode::Keys | Mode::Step => {
            let mut keys: Vec<f32> = plan.keys.iter().copied().filter(|frame| frame.is_finite()).collect();
            keys.sort_by(f32::total_cmp);
            keys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            if keys.len() as i64 > MAX_SAMPLES {
                return Err(too_long());
            }
            keys
        }
    };
    let mut samples: Vec<(f32, Vec<f32>)> = Vec::with_capacity(frames.len());
    for frame in frames {
        samples.push((frame, at(frame)?));
    }
    if plan.mode == Mode::Keys {
        let mut extra: Vec<f32> = Vec::new();
        for pair in samples.windows(2) {
            let [(a, va), (b, vb)] = pair else { continue };
            let mut strays = false;
            for t in [0.25, 0.5, 0.75] {
                let frame = a + (b - a) * t;
                if !close(&at(frame)?, &between(va, vb, t, layout), layout) {
                    strays = true;
                    break;
                }
            }
            if !strays {
                continue;
            }
            let (low, high) = (a.floor() as i64 + 1, b.ceil() as i64 - 1);
            if (samples.len() + extra.len()) as i64 + (high - low + 1).max(1) > MAX_SAMPLES {
                return Err(too_long());
            }
            let inner: Vec<f32> = (low..=high).map(|frame| frame as f32).filter(|frame| *frame > a + 1e-4 && *frame < b - 1e-4).collect();
            if inner.is_empty() {
                extra.push((a + b) / 2.0);
            } else {
                extra.extend(inner);
            }
        }
        for frame in extra {
            samples.push((frame, at(frame)?));
        }
        samples.sort_by(|x, y| x.0.total_cmp(&y.0));
    }
    if layout == Layout::Transform {
        let mut previous: Option<Quat> = None;
        for (_, value) in &mut samples {
            let Some(slice) = value.get_mut(3..7) else { continue };
            let mut rotation = Quat::from_slice(slice);
            // Neighbouring samples on the same side of the quaternion double cover.
            if previous.is_some_and(|previous| previous.dot(rotation) < 0.0) {
                rotation = -rotation;
            }
            previous = Some(rotation);
            slice.copy_from_slice(&rotation.normalize().to_array());
        }
    }
    Ok(samples)
}

/// A local matrix as ten numbers: translation, rotation (a quaternion), scale.
pub(super) fn trs(matrix: Mat4) -> Vec<f32> {
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    let mut out = Vec::with_capacity(10);
    out.extend(translation.to_array());
    out.extend(rotation.normalize().to_array());
    out.extend(scale.to_array());
    out
}

/// Writes a node's sampled transform: each of translation, rotation, and scale that moves (or
/// holds away from what the node holds, `rest`).
#[allow(clippy::too_many_arguments)]
pub(super) fn write_transform(
    tracks: &mut Tracks,
    writer: &mut Writer,
    node: usize,
    samples: &[(f32, Vec<f32>)],
    rest: &[f32],
    step: bool,
    fps: f32,
) {
    let frames: Vec<f32> = samples.iter().map(|(frame, _)| *frame).collect();
    for (path, range, rotation) in [("translation", 0..3, false), ("rotation", 3..7, true), ("scale", 7..10, false)] {
        let values: Vec<&[f32]> = samples.iter().filter_map(|(_, value)| value.get(range.clone())).collect();
        let Some(rest) = rest.get(range.clone()) else { continue };
        if values.len() != samples.len() {
            continue;
        }
        tracks.write(writer, node, path, &frames, &values, rest, rotation, step, fps);
    }
}

/// The scene's object animation as glTF channels, or `None` when nothing exported moves.
pub(super) fn export(scene: &Scene, ids: &[Id], exported: &HashMap<Id, usize>, writer: &mut Writer) -> Result<Option<Tracks>, SceneError> {
    let animation = &scene.animation;
    // Constrained objects move with whatever their targets follow: they are sampled over every
    // key in the scene (their constraints baked in).
    let everything = animation
        .channels
        .iter()
        .filter_map(|channel| Some((channel.keys.first()?.frame, channel.keys.last()?.frame)))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    // Driven objects follow their drivers' sources the same way.
    let constrained = |id: Id| {
        scene.object(id).is_ok_and(|object| !object.constraints.is_empty())
            || animation.channels.iter().any(|channel| channel.target == id && channel.driver.is_some() && transform_channel(channel.property))
    };
    let keyed = animation.channels.iter().any(|channel| transform_channel(channel.property));
    let follows = everything.is_some() && ids.iter().any(|id| constrained(*id));
    let simulated = ids.iter().any(|id| scene.simulated_range(*id).is_some());
    if !(keyed || follows || simulated) {
        return Ok(None);
    }
    let fps = animation.timeline.fps;
    // The frames each node moves over: its own keys, and those of ancestors between it and its
    // nearest exported ancestor (which the node's local matrix then carries).
    let mut plans: BTreeMap<usize, Plan> = BTreeMap::new();
    for (node, id) in ids.iter().enumerate() {
        let mut current = Some(*id);
        let mut first = true;
        while let Some(at) = current {
            if !first && exported.contains_key(&at) {
                break;
            }
            first = false;
            // Simulated bodies move over their bake.
            if let Some(span) = scene.simulated_range(at) {
                let plan = plans.entry(node).or_insert_with(|| Plan::new(span.0, span.1));
                plan.first = plan.first.min(span.0);
                plan.last = plan.last.max(span.1);
                plan.dense();
            }
            if let (true, Some(span)) = (constrained(at), everything) {
                let plan = plans.entry(node).or_insert_with(|| Plan::new(span.0, span.1));
                plan.first = plan.first.min(span.0);
                plan.last = plan.last.max(span.1);
                plan.dense();
            }
            for channel in animation.channels.iter().filter(|channel| channel.target == at && transform_channel(channel.property)) {
                if let (Some(start), Some(end)) = (channel.keys.first(), channel.keys.last()) {
                    let plan = plans.entry(node).or_insert_with(|| Plan::new(start.frame, end.frame));
                    plan.add(&channel.keys, !channel.modifiers.is_empty() || channel.driver.is_some(), channel.property == Property::Rotation);
                }
            }
            current = scene.object(at)?.parent;
        }
    }
    if plans.is_empty() {
        return Ok(None);
    }
    // A transform-only copy of the scene to step through the frames.
    let mut stepper = scene.clone();
    for object in &mut stepper.objects {
        if let ObjectData::Mesh(mesh) = &mut object.data {
            *mesh = Mesh::default();
        }
        object.modifiers.clear();
    }
    let mut tracks = Tracks::default();
    for (node, plan) in plans {
        let Some(id) = ids.get(node).copied() else { continue };
        let rest = trs(local_matrix(scene, id, exported)?);
        let samples = sample(&plan, Layout::Transform, &mut |frame| {
            stepper.go_to_frame(frame);
            Ok(trs(local_matrix(&stepper, id, exported)?))
        })?;
        write_transform(&mut tracks, writer, node, &samples, &rest, plan.mode == Mode::Step, fps);
    }
    Ok((!tracks.channels.is_empty()).then_some(tracks))
}

/// One sampler: times and values (cubic-spline values without their tangents).
pub(super) struct Sampler {
    pub(super) times: Vec<f32>,
    pub(super) values: Vec<Vec<f32>>,
    pub(super) step: bool,
}

impl Sampler {
    /// The value at `time`: held before the first and after the last key, linear (or held, for
    /// step samplers) between; quaternions are blended and renormalised.
    pub(super) fn at(&self, time: f32) -> Option<Vec<f32>> {
        let first = self.values.first()?;
        let last = self.values.last()?;
        if time <= *self.times.first()? {
            return Some(first.clone());
        }
        if time >= *self.times.last()? {
            return Some(last.clone());
        }
        let slot = self.times.iter().rposition(|at| *at <= time)?;
        let (from, to) = (self.values.get(slot)?, self.values.get(slot + 1)?);
        if self.step {
            return Some(from.clone());
        }
        let (t0, t1) = (*self.times.get(slot)?, *self.times.get(slot + 1)?);
        let t = if t1 > t0 { (time - t0) / (t1 - t0) } else { 1.0 };
        if from.len() == 4 {
            let a = Quat::from_slice(from);
            let mut b = Quat::from_slice(to);
            if a.dot(b) < 0.0 {
                b = -b;
            }
            return Some(a.slerp(b, t).normalize().to_array().to_vec());
        }
        Some(from.iter().zip(to).map(|(a, b)| a + (b - a) * t).collect())
    }
}

fn read_floats(document: &Document<'_>, index: usize, components: usize) -> Result<Vec<Vec<f32>>, SceneError> {
    let View { data, stride, count, component, components: found } = document.accessor(index)?;
    if component != FLOAT || found != components {
        return Err(invalid(format!("animation accessor {index} is not float data of the right shape")));
    }
    let mut out = Vec::with_capacity(count);
    for element in 0..count {
        let at = element * stride;
        let mut value = Vec::with_capacity(components);
        for slot in 0..components {
            let number = read_u32(data, at + slot * 4).map(f32::from_bits).filter(|value| value.is_finite());
            value.push(number.ok_or_else(|| invalid(format!("animation accessor {index} holds a value that is not a finite number")))?);
        }
        out.push(value);
    }
    Ok(out)
}

/// A `weights` sampler: `components` scalars (one per morph target) for each time.
pub(super) fn weights_sampler(document: &Document<'_>, sampler: &Value, components: usize) -> Result<Sampler, SceneError> {
    let input = usize_of(sampler, "input").ok_or_else(|| invalid("an animation sampler has no input"))?;
    let output = usize_of(sampler, "output").ok_or_else(|| invalid("an animation sampler has no output"))?;
    let times: Vec<f32> = read_floats(document, input, 1)?.into_iter().filter_map(|value| value.first().copied()).collect();
    if times.windows(2).any(|pair| matches!(pair, [a, b] if b < a)) {
        return Err(invalid("animation times are not in order"));
    }
    let interpolation = sampler.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR");
    let scalars: Vec<f32> = read_floats(document, output, 1)?.into_iter().filter_map(|value| value.first().copied()).collect();
    let mut values: Vec<Vec<f32>> = scalars.chunks(components.max(1)).map(<[f32]>::to_vec).collect();
    if interpolation == "CUBICSPLINE" {
        values = values.chunks(3).filter_map(|triple| triple.get(1).cloned()).collect();
    }
    if values.len() != times.len() || times.is_empty() || values.iter().any(|value| value.len() != components.max(1)) {
        return Err(invalid("a weights sampler's times and values do not match"));
    }
    Ok(Sampler { times, values, step: interpolation == "STEP" })
}

pub(super) fn sampler(document: &Document<'_>, sampler: &Value, components: usize) -> Result<Sampler, SceneError> {
    let input = usize_of(sampler, "input").ok_or_else(|| invalid("an animation sampler has no input"))?;
    let output = usize_of(sampler, "output").ok_or_else(|| invalid("an animation sampler has no output"))?;
    let times: Vec<f32> = read_floats(document, input, 1)?.into_iter().filter_map(|value| value.first().copied()).collect();
    if times.windows(2).any(|pair| matches!(pair, [a, b] if b < a)) {
        return Err(invalid("animation times are not in order"));
    }
    let interpolation = sampler.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR");
    let mut values = read_floats(document, output, components)?;
    if interpolation == "CUBICSPLINE" {
        // In-tangent, value, out-tangent per key: keep the values.
        values = values.chunks(3).filter_map(|triple| triple.get(1).cloned()).collect();
    }
    if values.len() != times.len() || times.is_empty() {
        return Err(invalid("an animation sampler's times and values do not match"));
    }
    Ok(Sampler { times, values, step: interpolation == "STEP" })
}

/// Turns a node's local glTF matrix into its object's local matrix in the scene: both ends of
/// a parent relation are converted by the same change of axes, so only the node's own matrix
/// matters (cameras and lights keep looking down their own -Z).
fn scene_local(local: Mat4, oriented: bool, parent_oriented: Option<bool>) -> Mat4 {
    let c = y_up();
    match (parent_oriented, oriented) {
        (None, true) | (Some(false), true) => c.inverse() * local,
        (None, false) | (Some(false), false) => c.inverse() * local * c,
        (Some(true), true) => local,
        (Some(true), false) => local * c,
    }
}

/// Unwraps `angle` to the turn nearest `previous`.
fn unwrap(angle: f32, previous: f32) -> f32 {
    let turn = std::f32::consts::TAU;
    angle + ((previous - angle) / turn).round() * turn
}

/// One animation of the file: its name, what it does to each node (path → sampler), and the
/// times it spans.
pub(super) struct ClipData {
    pub name: Option<String>,
    pub nodes: BTreeMap<usize, BTreeMap<String, Sampler>>,
    pub span: Option<(f32, f32)>,
}

impl ClipData {
    /// The node's translation, rotation, and scale samplers in this clip.
    pub(super) fn transforms(&self, node: usize) -> Option<&BTreeMap<String, Sampler>> {
        self.nodes.get(&node).filter(|paths| paths.keys().any(|path| path != "weights"))
    }
}

/// Counts `more` read or made keys against the file's limit.
pub(super) fn spend(budget: &mut usize, more: usize) -> Result<(), SceneError> {
    *budget = budget.saturating_add(more);
    if *budget > MAX_ITEMS {
        return Err(invalid("the file's animations are too large"));
    }
    Ok(())
}

/// Reads every animation of the file: nodes' translation, rotation, and scale, and the weights
/// of nodes `targets` gives a morph target count.
pub(super) fn read_clips(document: &Document<'_>, targets: &dyn Fn(usize) -> Option<usize>, budget: &mut usize) -> Result<Vec<ClipData>, SceneError> {
    let mut out = Vec::new();
    for animation in document.list("animations") {
        // Every animation costs work per object afterwards, however little it holds.
        spend(budget, 1)?;
        let name = animation.get("name").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_string);
        let mut clip = ClipData { name, nodes: BTreeMap::new(), span: None };
        let samplers = animation.get("samplers").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        for channel in animation.get("channels").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let Some(target) = channel.get("target") else { continue };
            let (Some(node), Some(path)) = (usize_of(target, "node"), target.get("path").and_then(Value::as_str)) else { continue };
            let components = match path {
                "translation" | "scale" => 3,
                "rotation" => 4,
                "weights" => match targets(node) {
                    Some(count) => count.max(1),
                    None => continue,
                },
                _ => continue,
            };
            let index = usize_of(channel, "sampler").ok_or_else(|| invalid("an animation channel has no sampler"))?;
            let found = samplers.get(index).ok_or_else(|| invalid(format!("animation sampler {index} is not there")))?;
            let found = if path == "weights" { weights_sampler(document, found, components)? } else { sampler(document, found, components)? };
            spend(budget, found.times.len())?;
            if let (Some(first), Some(last)) = (found.times.first(), found.times.last()) {
                clip.span = Some(clip.span.map_or((*first, *last), |(a, b)| (a.min(*first), b.max(*last))));
            }
            clip.nodes.entry(node).or_default().insert(path.to_string(), found);
        }
        out.push(clip);
    }
    Ok(out)
}

/// Each clip's keys of nine numbers (location, Euler rotation, scale) for one object or bone
/// (`None` where the clip does not move it), and how they interpolate.
pub(super) type Moves = Vec<Option<(Vec<f32>, Vec<[f32; 9]>, bool)>>;

/// The objects each clip animates (by their nodes, joints, or weights).
pub(super) type Participants = [BTreeSet<usize>];

/// The channels of every number of `moves` that is away from `rest` in some clip, per clip. A
/// clip that animates the object but leaves such a number alone holds it at rest over its
/// frames (its action then puts the object back where the file has it).
#[allow(clippy::too_many_arguments)]
pub(super) fn emit(
    clips: &[ClipData],
    participants: &Participants,
    moves: &Moves,
    rest: [f32; 9],
    properties: [Property; 3],
    object: usize,
    path: &str,
    out: &mut [Vec<ImportedChannel>],
    budget: &mut usize,
) -> Result<(), SceneError> {
    spend(budget, clips.len())?;
    for (slot, (property, index)) in properties.iter().flat_map(|property| (0..3u8).map(move |index| (*property, index))).enumerate() {
        let Some(rest_value) = rest.get(slot).copied() else { continue };
        let away =
            moves.iter().flatten().any(|(_, keys, _)| keys.iter().any(|key| key.get(slot).is_some_and(|value| (value - rest_value).abs() > 1e-5)));
        if !away {
            continue;
        }
        for (((clip, found), list), animates) in clips.iter().zip(moves).zip(out.iter_mut()).zip(participants) {
            let (mut keys, step): (Vec<(f32, f32)>, bool) = match found {
                Some((times, values, step)) => (times.iter().zip(values).filter_map(|(time, key)| Some((*time, *key.get(slot)?))).collect(), *step),
                None => match clip.span {
                    Some((first, last)) if animates.contains(&object) => (vec![(first, rest_value), (last, rest_value)], false),
                    _ => continue,
                },
            };
            // A number that holds still is two keys.
            if let (Some(&(start, value)), Some(&(end, _))) = (keys.first(), keys.last())
                && keys.len() > 2
                && keys.iter().all(|(_, other)| (other - value).abs() <= 1e-6)
            {
                keys = vec![(start, value), (end, value)];
            }
            keys.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-7);
            if keys.is_empty() {
                continue;
            }
            spend(budget, keys.len())?;
            let interpolation = if step { Interpolation::Constant } else { Interpolation::Linear };
            list.push(ImportedChannel { object, property, index, path: path.to_string(), keys, interpolation });
        }
    }
    Ok(())
}

/// The keyframes of each of the file's clips, for objects `node_of[i]` is the node of.
pub(super) fn import(
    clips: &[ClipData],
    participants: &Participants,
    nodes: &[Value],
    node_of: &[usize],
    objects: &[ImportedObject],
    budget: &mut usize,
) -> Result<Vec<Vec<ImportedChannel>>, SceneError> {
    let mut out: Vec<Vec<ImportedChannel>> = vec![Vec::new(); clips.len()];
    for (object, node) in node_of.iter().enumerate() {
        if !clips.iter().any(|clip| clip.transforms(*node).is_some()) {
            continue;
        }
        let Some(imported) = objects.get(object) else { continue };
        // A local matrix with shear is held through the parent inverse; leave it still.
        if imported.parent_inverse != Mat4::IDENTITY {
            continue;
        }
        let rest = nodes.get(*node).map(super::node_matrix).transpose()?.unwrap_or(Mat4::IDENTITY);
        let (rest_scale, rest_rotation, rest_translation) = rest.to_scale_rotation_translation();
        let oriented = is_oriented(&imported.data);
        let parent_oriented = imported.parent.and_then(|parent| objects.get(parent)).map(|parent| is_oriented(&parent.data));
        let nine = |local: Mat4| {
            let (scale, rotation, location) = scene_local(local, oriented, parent_oriented).to_scale_rotation_translation();
            let euler = matrix_euler(Mat3::from_quat(rotation));
            [location.x, location.y, location.z, euler.x, euler.y, euler.z, scale.x, scale.y, scale.z]
        };
        let mut moves: Moves = Vec::with_capacity(clips.len());
        for clip in clips {
            let Some(paths) = clip.transforms(*node) else {
                moves.push(None);
                continue;
            };
            let mut times: Vec<f32> = paths.values().flat_map(|sampler| sampler.times.iter().copied()).collect();
            times.sort_by(f32::total_cmp);
            times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            let step = paths.values().all(|sampler| sampler.step);
            let mut keys: Vec<[f32; 9]> = Vec::with_capacity(times.len());
            let mut previous: Option<[f32; 9]> = None;
            for time in &times {
                let vec3 =
                    |path: &str, rest: Vec3| paths.get(path).and_then(|sampler| sampler.at(*time)).map_or(rest, |value| Vec3::from_slice(&value));
                let rotation =
                    paths.get("rotation").and_then(|sampler| sampler.at(*time)).map_or(rest_rotation, |value| Quat::from_slice(&value).normalize());
                let mut key = nine(Mat4::from_scale_rotation_translation(vec3("scale", rest_scale), rotation, vec3("translation", rest_translation)));
                // Unwrapped within the clip, so it does not jump by whole turns.
                if let Some(previous) = previous {
                    for slot in 3..6 {
                        if let (Some(value), Some(last)) = (key.get_mut(slot), previous.get(slot)) {
                            *value = unwrap(*value, *last);
                        }
                    }
                }
                previous = Some(key);
                keys.push(key);
            }
            moves.push(Some((times, keys, step)));
        }
        emit(clips, participants, &moves, nine(rest), [Property::Location, Property::Rotation, Property::Scale], object, "", &mut out, budget)?;
    }
    Ok(out)
}
