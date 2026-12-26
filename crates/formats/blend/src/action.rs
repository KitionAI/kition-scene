//! Named bone actions. Sample the source component curves before changing the
//! rotation representation: the time handles of two components can differ.

use std::collections::BTreeMap;

use kition_scene_exchange::{ImportedChannel, ImportedClip, ImportedObject};
use kition_scene_model::glam::{Mat3, Quat, Vec2, Vec3, Vec4};
use kition_scene_model::scene::matrix_euler;
use kition_scene_model::{Interpolation, ObjectData, Property, SceneError};

use crate::anim::{self, MAX_CURVES, MAX_KEYS};
use crate::file::{File, View, invalid};

const MAX_SAMPLES: usize = 1_000_000;

#[derive(Clone, Copy)]
struct Key {
    left: Vec2,
    point: Vec2,
    right: Vec2,
    mode: Interpolation,
}

fn keys(file: &File, curve: View<'_>, budget: &mut usize) -> Result<Vec<Key>, SceneError> {
    let mut out = Vec::new();
    let Some(block) = curve.target("bezt") else { return Ok(out) };
    let total = usize::try_from(curve.int("totvert").unwrap_or(0)).unwrap_or(0);
    if total > MAX_KEYS || total > *budget {
        return Err(invalid("too many action keys"));
    }
    *budget -= total;
    for i in 0..total {
        let key = file.view_in("BezTriple", block, i).ok_or_else(|| invalid("missing action key"))?;
        let values = key.floats("vec").unwrap_or_default();
        let &[lx, ly, _, x, y, _, rx, ry, ..] = values.as_slice() else { return Err(invalid("missing action handles")) };
        if ![lx, ly, x, y, rx, ry].into_iter().all(f32::is_finite) || x.abs() > kition_scene_model::animation::MAX_FRAME as f32 {
            return Err(invalid("invalid bone action key"));
        }
        let mode = match key.int("ipo").unwrap_or(2) {
            0 => Interpolation::Constant,
            1 => Interpolation::Linear,
            _ => Interpolation::Bezier,
        };
        out.push(Key { left: Vec2::new(lx, ly), point: Vec2::new(x, y), right: Vec2::new(rx, ry), mode });
    }
    out.sort_by(|a, b| a.point.x.total_cmp(&b.point.x));
    Ok(out)
}

fn sample(keys: &[Key], frame: f32, default: f32) -> f32 {
    let (before, after) = keys.split_at(keys.partition_point(|key| key.point.x <= frame));
    let Some(a) = before.last() else { return after.first().map_or(default, |b| b.point.y) };
    let Some(b) = after.first() else { return a.point.y };
    let span = b.point.x - a.point.x;
    if a.mode == Interpolation::Constant || frame == a.point.x {
        return a.point.y;
    }
    if a.mode == Interpolation::Linear {
        return a.point.y + (b.point.y - a.point.y) * ((frame - a.point.x) / span);
    }
    let clamp = |v: Vec2| if v.x.abs() > span { v * (span / v.x.abs()) } else { v };
    let right = a.point + clamp(a.right - a.point);
    let left = b.point + clamp(b.left - b.point);
    let cubic = |t: f32| {
        let s = 1. - t;
        a.point * (s * s * s) + right * (3. * s * s * t) + left * (3. * s * t * t) + b.point * (t * t * t)
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..24 {
        let t = (lo + hi) * 0.5;
        let p = cubic(t);
        if p.x == frame {
            return p.y;
        }
        if p.x < frame { lo = t } else { hi = t }
    }
    cubic((lo + hi) * 0.5).y
}

// Both XYZ solutions describe the same orientation. Unwrap each about the
// previous frame, including when the principal solution changes at a pole.
fn continuous(angles: Vec3, previous: Option<Vec3>) -> Vec3 {
    let Some(old) = previous else { return angles };
    let near = |a: Vec3| a + ((old - a) / 360.).round() * 360.;
    let a = near(angles);
    let b = near(Vec3::new(angles.x + 180., 180. - angles.y, angles.z + 180.));
    if a.distance_squared(old) <= b.distance_squared(old) { a } else { b }
}

#[derive(Default)]
struct Curves([Vec<Key>; 4]);

impl Curves {
    fn channels(
        &self,
        object: usize,
        bone: &str,
        property: Property,
        order: Option<i64>,
        fps: f32,
        budget: &mut usize,
    ) -> Result<Vec<ImportedChannel>, SceneError> {
        let mut start = f32::INFINITY;
        let mut end = f32::NEG_INFINITY;
        let mut flat = true;
        for curve in &self.0 {
            if let (Some(first), Some(last)) = (curve.first(), curve.last()) {
                start = start.min(first.point.x);
                end = end.max(last.point.x);
                flat &= curve.iter().all(|k| k.point.y == first.point.y && k.left.y == first.point.y && k.right.y == first.point.y);
            }
        }
        if !start.is_finite() {
            return Ok(Vec::new());
        }
        let interior = if flat { 0 } else { (end.ceil() - start.floor() - 1.).max(0.) as usize };
        let count = 1 + interior + usize::from(end > start);
        let mut out = Vec::new();
        for index in 0..3u8 {
            if property != Property::BoneRotation && self.0.get(usize::from(index)).is_none_or(Vec::is_empty) {
                continue;
            }
            *budget = budget.checked_sub(count).ok_or_else(|| invalid("too many bone action samples"))?;
            out.push(ImportedChannel {
                object,
                property,
                index,
                path: bone.into(),
                keys: Vec::with_capacity(count),
                interpolation: Interpolation::Linear,
            });
        }
        let mut previous = None;
        for i in 0..count {
            let frame = if i == 0 {
                start
            } else if i + 1 == count {
                end
            } else {
                start.floor() + i as f32
            };
            let [a, b, c, d] = &self.0;
            let xyz = || Vec3::new(sample(a, frame, 0.), sample(b, frame, 0.), sample(c, frame, 0.));
            let value = if let Some(order) = order {
                let angles = if order == 1 {
                    kition_scene_model::scene::degrees(xyz())
                } else {
                    continuous(matrix_euler(crate::ordered_rotation(xyz(), order)), previous)
                };
                previous = Some(angles);
                angles
            } else if property == Property::BoneRotation {
                let q = Vec4::new(sample(b, frame, 0.), sample(c, frame, 0.), sample(d, frame, 0.), sample(a, frame, 1.))
                    .try_normalize()
                    .unwrap_or(Vec4::W);
                let angles = continuous(matrix_euler(Mat3::from_quat(Quat::from_array(q.to_array()))), previous);
                previous = Some(angles);
                angles
            } else {
                xyz()
            };
            if !value.is_finite() {
                return Err(invalid("invalid action sample"));
            }
            for channel in &mut out {
                let scalar = match channel.index {
                    0 => value.x,
                    1 => value.y,
                    _ => value.z,
                };
                channel.keys.push((frame / fps, scalar));
            }
        }
        Ok(out)
    }
}

pub(super) fn read(file: &File, name: &str, objects: &[ImportedObject], object_blocks: &[usize], fps: f32) -> Result<ImportedClip, SceneError> {
    let mut actions =
        file.blocks.iter().filter(|b| &b.code == b"AC\0\0").filter_map(|b| file.view_in("bAction", b, 0)).filter(|a| crate::id_name(a) == name);
    let action = actions.next().ok_or_else(|| invalid(format!("unknown bone action {name}")))?;
    if actions.next().is_some() || action.int("slot_array_num").unwrap_or(0) > 1 || action.int("layer_array_num").unwrap_or(0) > 1 {
        return Err(invalid("choose an unambiguous, single-layer, single-slot action"));
    }
    let curves = anim::action_curves(file, action, None);
    if curves.len() >= MAX_CURVES {
        return Err(invalid("too many action curves"));
    }
    let mut remaining = MAX_SAMPLES;
    let mut bones = BTreeMap::<String, [Curves; 4]>::new();
    for curve in curves {
        let Some((name, prop)) = anim::path(file, &curve).strip_prefix("pose.bones[\"").and_then(|s| s.rsplit_once("\"].")) else { continue };
        let (group, limit) = match prop {
            "location" => (0, 3),
            "rotation_quaternion" => (1, 4),
            "scale" => (2, 3),
            "rotation_euler" => (3, 3),
            _ => continue,
        };
        let Some(axis) = curve.int("array_index").and_then(|n| usize::try_from(n).ok()).filter(|i| *i < limit) else { continue };
        let bone = name.replace("\\\"", "\"").replace("\\\\", "\\");
        let Some(destination) = bones.entry(bone).or_default().get_mut(group).and_then(|g| g.0.get_mut(axis)) else { continue };
        if !destination.is_empty() {
            return Err(invalid(format!("overlapping bone action curves for {name}.{prop} component {axis}")));
        }
        *destination = keys(file, curve, &mut remaining)?;
    }
    let mut matches = objects
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let ObjectData::Armature(rig) = &o.data else { return None };
            let score = rig.bones.iter().filter(|b| bones.contains_key(&b.name)).count();
            (score > 0).then_some((score, i, rig))
        })
        .collect::<Vec<_>>();
    matches.sort_by_key(|m| m.0);
    let Some((score, object, rig)) = matches.pop() else { return Err(invalid("no armature matches this bone action")) };
    if matches.last().is_some_and(|m| m.0 == score) {
        return Err(invalid("ambiguous armature for bone action"));
    }
    let orders = object_blocks
        .get(object)
        .and_then(|index| file.blocks.get(*index))
        .and_then(|block| file.view_in("Object", block, 0))
        .and_then(|view| view.follow("pose"))
        .into_iter()
        .flat_map(|pose| crate::list(pose, "chanbase", kition_scene_model::armature::MAX_BONES))
        .filter_map(|channel| Some((channel.text("name")?, channel.int("rotmode")?)))
        .collect::<BTreeMap<_, _>>();
    let mut channels = Vec::new();
    let mut budget = MAX_SAMPLES;
    for bone in &rig.bones {
        let Some([location, quaternion, scale, euler]) = bones.get(&bone.name) else { continue };
        let mode = orders.get(&bone.name).copied();
        let angles = euler.0.iter().any(|c| !c.is_empty()) && (quaternion.0.iter().all(Vec::is_empty) || matches!(mode, Some(1..=6)));
        let (rotation, order) = if angles { (euler, Some(mode.filter(|m| (1..=6).contains(m)).unwrap_or(1))) } else { (quaternion, None) };
        for (curves, property, order) in
            [(location, Property::BoneLocation, None), (rotation, Property::BoneRotation, order), (scale, Property::BoneScale, None)]
        {
            channels.extend(curves.channels(object, &bone.name, property, order, fps, &mut budget)?);
        }
    }
    if channels.is_empty() {
        return Err(invalid("bone action has no supported keys"));
    }
    Ok(ImportedClip { name: name.into(), channels })
}
