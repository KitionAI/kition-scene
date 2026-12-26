//! Smooth a surface and optionally bring the detail of its rest mesh into the pose.

use glam::{DVec3, Vec3};

use crate::{Mesh, Modifier, ModifierKind, Object, Scene};

/// The neighbours of each vertex along edges.
fn neighbours(mesh: &Mesh) -> Vec<Vec<u32>> {
    let mut out = vec![Vec::new(); mesh.positions.len()];
    for [a, b] in mesh.edges() {
        if let Some(list) = out.get_mut(a as usize) {
            list.push(b);
        }
        if let Some(list) = out.get_mut(b as usize) {
            list.push(a);
        }
    }
    out
}

/// Jacobi passes read only the previous pass. Reuse the two position buffers.
fn relax(points: &mut Vec<Vec3>, around: &[Vec<u32>], factor: f32, iterations: u32, mask: Option<&[f32]>) {
    let mut next = vec![Vec3::ZERO; points.len()];
    for _ in 0..iterations {
        for (i, ((target, point), list)) in next.iter_mut().zip(points.iter()).zip(around).enumerate() {
            let strength = mask.map_or(factor, |weights| factor * weights.get(i).copied().unwrap_or_default());
            *target = if list.is_empty() || strength == 0.0 {
                *point
            } else {
                let mean = list.iter().filter_map(|other| points.get(*other as usize)).copied().sum::<Vec3>() / list.len() as f32;
                point.lerp(mean, strength)
            };
        }
        std::mem::swap(points, &mut next);
    }
}

/// Pin the boundary on every pass. Smoothing a whole mesh and masking its
/// result would let changes outside the brush leak back into the selection.
pub(crate) fn smooth_selection(mesh: &Mesh, points: &[Vec3], weights: &[(u32, f32)], factor: f32, iterations: u32) -> Vec<Vec3> {
    let mut result = points.to_vec();
    let mut mask = vec![0.; points.len()];
    for &(vertex, weight) in weights {
        if let Some(slot) = mask.get_mut(vertex as usize) {
            *slot = weight;
        }
    }
    relax(&mut result, &neighbours(mesh), factor, iterations, Some(&mask));
    result
}

/// A corner's bisector, in-plane perpendicular and normal. Using both edges avoids
/// favouring one side of a bending joint. Near-collinear corners get little say.
fn frame(points: &[Vec3], [a, b, c]: [usize; 3]) -> Option<(glam::DMat3, f64)> {
    let origin = points.get(b)?.as_dvec3();
    let left = (points.get(a)?.as_dvec3() - origin).try_normalize()?;
    let right = (points.get(c)?.as_dvec3() - origin).try_normalize()?;
    let cross = left.cross(right);
    let weight = cross.length();
    if weight < 1e-6 {
        return None;
    }
    let normal = cross / weight;
    let tangent = (left + right).try_normalize()?;
    Some((glam::DMat3::from_cols(tangent, normal.cross(tangent), normal), weight))
}

/// The detail lost by relaxing the original mesh belongs to its local surface.
/// Transport it through each smoothed corner's rotation, then average at the
/// common vertex. Pure rigid motion thus keeps even sharp features intact.
fn restore(rest: &Mesh, input: &Mesh, posed: &mut [Vec3], relaxed: &[Vec3]) {
    let mut detail = vec![(DVec3::ZERO, 0.0); posed.len()];
    for face in &rest.faces {
        let ring = face.iter().cycle();
        for ((a, b), c) in face.iter().zip(ring.clone().skip(1)).zip(ring.skip(2)) {
            let corner = [*a as usize, *b as usize, *c as usize];
            let Some((source, from)) = frame(relaxed, corner) else { continue };
            let Some((target, to)) = frame(posed, corner) else { continue };
            let index = *b as usize;
            if let (Some(original), Some(base), Some((sum, total))) = (rest.positions.get(index), relaxed.get(index), detail.get_mut(index)) {
                let offset = original.as_dvec3() - base.as_dvec3();
                let weight = from.min(to);
                *sum += target * (source.transpose() * offset) * weight;
                *total += weight;
            }
        }
    }
    for ((point, original), (sum, total)) in posed.iter_mut().zip(&input.positions).zip(detail) {
        if total > 0.0 {
            let restored = (point.as_dvec3() + sum / total).as_vec3();
            if restored.is_finite() {
                *point = restored;
                continue;
            }
        }
        // Loose edges and collapsed faces have no reliable surface orientation.
        *point = *original;
    }
}

/// A fold can bring edges much closer together than in the rest mesh. A large
/// rest offset would drive vertices past each other there. Bound the change
/// relative to the shortest incident edge, continuously as the joint closes.
fn limit(input: &[Vec3], posed: &mut [Vec3], around: &[Vec<u32>]) {
    for ((original, point), list) in input.iter().zip(posed).zip(around) {
        let shortest = list.iter().filter_map(|&v| input.get(v as usize)).map(|p| original.distance_squared(*p)).fold(f32::INFINITY, f32::min);
        let delta = *point - *original;
        let change = delta.length_squared();
        if !change.is_finite() {
            *point = *original;
        } else if change > 0.0 && shortest.is_finite() {
            let bound = shortest * 0.25_f32.powi(2);
            *point = *original + delta * (bound / (bound + change)).sqrt();
        }
    }
}

pub(super) struct Input<'a> {
    pub(super) rest: Option<&'a Mesh>,
    pub(super) weights: Option<&'a [f32]>,
}

pub(super) fn input<'a>(mesh: &'a Mesh, object: &'a Object, preserve: bool, group: Option<&str>) -> Result<Input<'a>, &'static str> {
    let rest = if preserve {
        let rest = object.mesh().ok_or("rest detail needs a mesh object")?;
        if rest.positions.len() != mesh.positions.len() || rest.faces != mesh.faces || rest.loose_edges != mesh.loose_edges {
            return Err("move this modifier above modifiers that change the mesh topology");
        }
        Some(rest)
    } else {
        None
    };
    let weights = match group {
        Some(name) => {
            let group = crate::vertex_data::group(mesh, name)
                .filter(|g| g.weights.len() == mesh.positions.len())
                .ok_or("choose an existing vertex group or clear the group to smooth all vertices")?;
            Some(group.weights.as_slice())
        }
        None => None,
    };
    Ok(Input { rest, weights })
}

impl Modifier {
    /// Why this smoothing modifier would leave its input unchanged.
    pub fn smooth_input_error(&self, mesh: &Mesh, object: &Object) -> Option<&'static str> {
        match &self.kind {
            ModifierKind::Smooth { preserve_volume, vertex_group, .. } => input(mesh, object, *preserve_volume, vertex_group.as_deref()).err(),
            ModifierKind::Relax { vertex_group, .. } => input(mesh, object, true, vertex_group.as_deref()).err(),
            _ => None,
        }
    }
}

/// The first unavailable smoothing input in this stack, after earlier modifiers.
pub fn smooth_error(object: &Object, scene: &Scene) -> Option<String> {
    let last = object.modifiers.iter().rposition(|modifier| {
        modifier.enabled
            && matches!(
                modifier.kind,
                ModifierKind::Smooth { preserve_volume: true, .. } | ModifierKind::Smooth { vertex_group: Some(_), .. } | ModifierKind::Relax { .. }
            )
    })?;
    // No earlier modifiers means the shape keys can only change positions. Avoid
    // copying all of an animated object's key data just to check a group name.
    if last == 0 {
        let first = object.modifiers.first()?;
        let reason = first.smooth_input_error(object.mesh()?, object)?;
        return Some(format!("{}: {reason}", first.name));
    }
    let mut stack = super::Stack::default();
    let mut mesh = object.base_mesh(scene)?;
    crate::vertex_data::apply_shape_keys(&mut mesh);
    for (index, modifier) in object.modifiers.iter().enumerate().take(last + 1).filter(|(_, m)| m.enabled) {
        if let Some(reason) = modifier.smooth_input_error(&mesh, object) {
            return Some(format!("{}: {reason}", modifier.name));
        }
        if index < last {
            mesh = stack.apply(modifier, mesh, object, scene, 0);
        }
    }
    None
}

pub(super) fn apply(mesh: &Mesh, object: &Object, factor: f32, iterations: u32, preserve: bool, group: Option<&str>, invert: bool) -> Mesh {
    let mut out = mesh.clone();
    if iterations == 0 || factor == 0.0 {
        return out;
    }
    let Ok(Input { rest, weights }) = input(mesh, object, preserve, group) else { return out };
    if rest.is_some_and(|rest| rest.positions == mesh.positions) {
        return out;
    }
    let around = neighbours(mesh);
    relax(&mut out.positions, &around, factor, iterations, None);
    if let Some(rest) = rest {
        let mut relaxed = rest.positions.clone();
        relax(&mut relaxed, &around, factor, iterations, None);
        restore(rest, mesh, &mut out.positions, &relaxed);
        limit(&mesh.positions, &mut out.positions, &around);
    }
    if let Some(weights) = weights {
        for ((point, original), weight) in out.positions.iter_mut().zip(&mesh.positions).zip(weights) {
            let share = if invert { 1.0 - weight } else { *weight }.clamp(0.0, 1.0);
            if share == 0.0 {
                *point = *original;
            } else if share < 1.0 {
                *point = original.lerp(*point, share);
            }
        }
    }
    out
}
