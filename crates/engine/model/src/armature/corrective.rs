//! Capture a posed sculpt or displacement as an additive key before skinning.
use glam::{Mat3, Vec3};

use super::armature_of;
use crate::error::{Result, SceneError};
use crate::modifiers::Stack;
use crate::{Mesh, Modifier, ModifierKind, Object, Scene};

/// The enabled armatures from the start of the deformation stack. Shape
/// inertia precedes them, while any later surface effects stay live.
pub fn pose_armatures(object: &Object) -> impl Iterator<Item = &Modifier> {
    object.modifiers.iter().filter(|m| m.enabled).skip_while(|m| m.is_inertia()).take_while(|m| matches!(m.kind, ModifierKind::Armature { .. }))
}

fn validate(object: &Object, scene: &Scene) -> Result<()> {
    let mut layers = pose_armatures(object).peekable();
    if layers.peek().is_none() {
        return Err(SceneError::params("make an armature with a rig the first enabled modifier after any Shape Inertia layers for pose capture"));
    }
    if scene.cloth_key(object.id).is_some() {
        return Err(SceneError::params("a cloth bake overrides the shape keys on this mesh"));
    }
    let world = scene.world_matrix(object.id)?;
    for layer in layers {
        let ModifierKind::Armature { object: Some(rig), deform, .. } = &layer.kind else {
            return Err(SceneError::params(format!("choose a rig for {}", layer.name)));
        };
        let data = armature_of(scene, *rig).ok_or_else(|| SceneError::params("pose capture needs an armature"))?;
        if !deform.vertex_groups || deform.envelopes || data.bones.iter().any(|bone| bone.deform && (bone.envelope_multiply || bone.segments > 1)) {
            return Err(SceneError::params(format!("{} needs fixed vertex group weights and single-segment bones for pose capture", layer.name)));
        }
        let relative = scene.world_matrix(*rig)?.inverse() * world;
        if !relative.is_finite() || !relative.inverse().is_finite() {
            return Err(SceneError::params(format!("{} has a singular transform in this pose", layer.name)));
        }
    }
    Ok(())
}

/// Offsets for a key which, at 1 alongside the current shape keys, reproduces
/// the target in local axes immediately after the consecutive armatures.
pub fn pose_shape_offsets(object: &Object, scene: &Scene, target: &Mesh) -> Result<Vec<Vec3>> {
    let mesh = object.mesh().ok_or_else(|| SceneError::params("pose capture needs a mesh"))?;
    if mesh.positions.len() != target.positions.len() || mesh.faces != target.faces || mesh.loose_edges != target.loose_edges {
        return Err(SceneError::params("pose capture requires matching mesh topology and vertex order"));
    }
    let posed = pose_shape_positions(object, scene)?;
    let delta = target.positions.iter().zip(posed).map(|(goal, point)| *goal - point).collect();
    invert(object, scene, mesh, delta, false)
}

/// Current shape-key editing surface in object axes, at the same point in
/// the stack as pose capture. Its vertex indices still match the basis.
pub fn pose_shape_positions(object: &Object, scene: &Scene) -> Result<Vec<Vec3>> {
    pose_edit_positions(object, scene, None)
}

/// Evaluate a turn at the end of the edited shape, leaving other keys live.
pub(crate) fn pose_edit_positions(object: &Object, scene: &Scene, full: Option<&crate::ShapeKey>) -> Result<Vec<Vec3>> {
    let mesh = object.mesh().ok_or_else(|| SceneError::params("pose capture needs a mesh"))?;
    validate(object, scene)?;
    let mut current = mesh.positions.clone();
    crate::vertex_data::mix_shape_keys(&mut current, &mesh.shape_keys);
    if let Some(key) = full {
        for (point, offset) in current.iter_mut().zip(&key.offsets) {
            *point += *offset * (1.0 - key.value);
        }
    }
    for modifier in object.modifiers.iter().filter(|m| m.enabled).take_while(|m| m.is_inertia()) {
        modifier.add_inertia(&mut current, object, scene);
    }
    Ok(skin(object, scene, mesh, current))
}

/// Convert a full-weight displacement in posed object axes into a key edit.
/// Unedited vertices stay exactly fixed, even at collapsed joints elsewhere.
pub fn pose_shape_deltas(object: &Object, scene: &Scene, delta: Vec<Vec3>) -> Result<Vec<Vec3>> {
    let mesh = object.mesh().ok_or_else(|| SceneError::params("pose capture needs a mesh"))?;
    if delta.len() != mesh.positions.len() {
        return Err(SceneError::params("pose offsets must have one vector per vertex"));
    }
    validate(object, scene)?;
    invert(object, scene, mesh, delta, true)
}

// Run the same stack as playback. Multi Modifier reads the previous rig's
// input and blends over its output, so inverting the rigs separately fails.
fn skin(object: &Object, scene: &Scene, mesh: &Mesh, positions: Vec<Vec3>) -> Vec<Vec3> {
    let probe = Mesh { positions, groups: mesh.groups.clone(), ..Default::default() };
    let mut stack = Stack::default();
    pose_armatures(object).fold(probe, |input, step| stack.apply(step, input, object, scene, 0)).positions
}

fn invert(object: &Object, scene: &Scene, mesh: &Mesh, mut delta: Vec<Vec3>, sparse: bool) -> Result<Vec<Vec3>> {
    // With fixed weights the composite map is affine at each vertex. Only
    // its linear part acts on a displacement. Probe without the key data.
    let sample = |point| skin(object, scene, mesh, vec![point; mesh.positions.len()]);
    let [origin, x, y, z] = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z].map(sample);
    for (index, change) in delta.iter_mut().enumerate() {
        if sparse && *change == Vec3::ZERO {
            continue;
        }
        let at = |values: &[Vec3]| values.get(index).copied().ok_or_else(|| SceneError::params("missing skinning sample"));
        let o = at(&origin)?;
        let map = Mat3::from_cols(at(&x)? - o, at(&y)? - o, at(&z)? - o);
        let d = map.determinant();
        let size = map.x_axis.length().max(map.y_axis.length()).max(map.z_axis.length());
        if !d.is_finite() || d.abs() <= 1e-6 * size.powi(3) {
            return Err(SceneError::params(format!("the armature stack collapses vertex {index} in this pose")));
        }
        *change = map.inverse() * *change;
        if !change.is_finite() {
            return Err(SceneError::params(format!("invalid pose correction at vertex {index}")));
        }
    }
    Ok(delta)
}
