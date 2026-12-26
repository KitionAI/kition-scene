//! Build the span of skinning transforms for a segmented bone. Work in
//! bone space, so object transforms and the bone's roll apply only once.
use std::collections::BTreeMap;

use glam::{Mat3, Mat4, Quat, Vec3};

use super::{Armature, Bone};
use crate::dual_quat::{self, Part};

pub(super) struct Curve {
    start: Vec3,
    axis: Vec3,
    count: u32,
    nodes: Vec<(Mat4, Option<Part>)>,
}

impl Curve {
    pub(super) fn new(armature: &Armature, bone: &Bone, poses: &BTreeMap<String, Mat4>, preserve: bool) -> Option<Self> {
        let count = bone.segments;
        if !(2..=super::MAX_SEGMENTS).contains(&count) {
            return None;
        }
        let find = |name: &str| armature.bone(name).filter(|b| b.name != bone.name);
        let parent = bone.head_handle.as_deref().and_then(find).or_else(|| bone.parent.as_deref().and_then(find).filter(|_| bone.connected));
        let child = bone.tail_handle.as_deref().and_then(find).or_else(|| {
            let mut children = armature.bones.iter().filter(|b| b.connected && b.parent.as_deref() == Some(&bone.name));
            children.next().filter(|_| children.next().is_none())
        });
        if parent.is_none() && child.is_none() {
            return None;
        }
        let frames = |posed: bool| {
            let matrix = |b: &Bone| if posed { poses.get(&b.name).copied() } else { Some(b.rest_matrix()) };
            let m = matrix(bone)?;
            let basis = axes(m)?;
            let scale = Mat4::from_scale(Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length()));
            let length = bone.length() * m.y_axis.length();
            let head = m.w_axis.truncate();
            let tail = head + m.y_axis.truncate() * bone.length();
            let tangent = |other: Option<&Bone>, start: bool| {
                let Some(next) = other else { return Vec3::Y };
                let Some(other) = matrix(next) else { return Vec3::Y };
                let axis = other.y_axis.truncate();
                let origin = other.w_axis.truncate();
                // Use the chord through a curved neighbour and the axis of
                // a rigid neighbour. Calculate these before applying scale.
                let chord = if next.segments <= 1 {
                    axis
                } else if start {
                    tail - origin
                } else {
                    origin + axis * next.length() - head
                };
                (basis.transpose() * chord).normalize_or(Vec3::Y)
            };
            let a = tangent(parent, true);
            let b = tangent(child, false);
            let gain = 2. / (1. + (0.5 + 0.5 * a.dot(b)).max(0.).sqrt());
            let (a, b) = if bone.head_ease == 0. && bone.tail_ease == 0. {
                (Vec3::Y, Vec3::Y)
            } else {
                (a * (gain * bone.head_ease), b * (gain * bone.tail_ease))
            };
            // Swing aligns the axes. Only the remaining twist around local
            // Y belongs to the roll, independent of the bend angle.
            let roll = child.and_then(matrix).and_then(axes).map_or(0., |end| {
                let q = Quat::from_mat3(&(basis.transpose() * end));
                if q.w.abs() + q.y.abs() < 1e-6 { 0. } else { 2. * (q.y * q.w.signum()).atan2(q.w.abs()) }
            });
            let mut origin = Mat4::from_mat3(basis);
            origin.w_axis = m.w_axis;
            Some(sections(origin, length, count, a, b, scale, roll))
        };
        let rest = frames(false)?;
        let posed = frames(true)?;
        let mut nodes = Vec::with_capacity(rest.len());
        for (a, b) in rest.into_iter().zip(posed) {
            let m = b * a.inverse();
            if !m.is_finite() {
                return None;
            }
            let skin = if crate::scene::identity_but_rounding(m, b) { Mat4::IDENTITY } else { m };
            nodes.push((skin, preserve.then(|| dual_quat::part(skin, a))));
        }
        let along = bone.tail - bone.head;
        Some(Self { start: bone.head, axis: along / along.length_squared(), count, nodes })
    }

    /// Blend adjacent cross sections by distance along the rest bone,
    /// extending each end frame rigidly beyond its endpoint.
    pub(super) fn samples(&self, p: Vec3) -> impl Iterator<Item = (f32, Mat4, Option<Part>)> + '_ {
        let t = (p - self.start).dot(self.axis).clamp(0., 1.) * self.count as f32;
        let at = t as usize;
        [(at, 1. - t.fract()), (at.saturating_add(1), t.fract())].into_iter().filter_map(|(i, w)| {
            let (m, part) = *self.nodes.get(i)?;
            (w > 0.).then_some((w, m, part))
        })
    }
}

fn axes(m: Mat4) -> Option<Mat3> {
    let y = m.y_axis.truncate().try_normalize()?;
    let x = y.cross(m.z_axis.truncate()).try_normalize()?;
    Some(Mat3::from_cols(x, y, x.cross(y)))
}

/// Sample the cubic at equal distances. This keeps the skin weights
/// uniform even if one end has a very short handle.
fn sections(basis: Mat4, length: f32, count: u32, a: Vec3, b: Vec3, scale: Mat4, roll: f32) -> Vec<Mat4> {
    let sample = |u: f32| {
        let v = 1. - u;
        let offset = (a - Vec3::Y) * v - (b - Vec3::Y) * u;
        let p = Vec3::Y * u + offset * (u * v);
        let derivative = Vec3::Y + offset * (v - u) + (2. * Vec3::Y - a - b) * (u * v);
        (p, derivative)
    };
    let steps = count * 4;
    let mut path = Vec::with_capacity(steps as usize + 1);
    let mut last = Vec3::ZERO;
    let mut total = 0.;
    for j in 0..=steps {
        let p = sample(j as f32 / steps as f32).0;
        total += last.distance(p);
        path.push(total);
        last = p;
    }
    (0..=count)
        .map(|i| {
            let target = total * (i as f32 / count as f32);
            let end = path.partition_point(|d| *d < target).clamp(1, steps as usize);
            let start = end - 1;
            let l = path.get(start).copied().unwrap_or(0.);
            let h = path.get(end).copied().unwrap_or(total);
            let t = (start as f32 + (target - l) / (h - l).max(1e-8)) / steps as f32;
            let (p, tangent) = sample(t.clamp(0., 1.));
            let axis = tangent.try_normalize().unwrap_or_else(|| if i == 0 { 3. * Vec3::Y - b } else { 3. * Vec3::Y - a }.normalize_or(Vec3::Y));
            let rotation = Quat::from_rotation_arc(Vec3::Y, axis);
            let twist = Quat::from_rotation_y(roll * i as f32 / count as f32);
            basis * Mat4::from_rotation_translation(rotation * twist, p * length) * scale
        })
        .collect()
}
