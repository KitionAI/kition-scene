//! Capture a sculpt made on a posed mesh as an additive key before skinning.
use glam::{Mat3, Vec3};

use super::{armature_of, deformed_positions};
use crate::error::{Result, SceneError};
use crate::{Mesh, ModifierKind, Object, Scene};

/// Offsets for a key which, at 1 alongside the current shape keys, reproduces
/// `target` in the object's local axes immediately after its first armature.
/// The target is a mesh snapshot with the same vertex order as the basis.
pub fn pose_shape_offsets(object: &Object, scene: &Scene, target: &Mesh) -> Result<Vec<Vec3>> {
    let mesh = object.mesh().ok_or_else(|| SceneError::params("pose capture needs a mesh"))?;
    if mesh.positions.len() != target.positions.len() || mesh.faces != target.faces || mesh.loose_edges != target.loose_edges {
        return Err(SceneError::params("pose capture requires matching mesh topology and vertex order"));
    }
    let first = object.modifiers.iter().find(|m| m.enabled && !m.is_inertia()).map(|m| &m.kind);
    let Some(ModifierKind::Armature { object: Some(rig), preserve_volume, deform }) = first else {
        return Err(SceneError::params("make an armature with a rig the first enabled modifier after any Shape Inertia layers for pose capture"));
    };
    let rig_data = armature_of(scene, *rig).ok_or_else(|| SceneError::params("pose capture needs an armature"))?;
    if !deform.vertex_groups || deform.envelopes || rig_data.bones.iter().any(|bone| bone.deform && (bone.envelope_multiply || bone.segments > 1)) {
        return Err(SceneError::params("pose capture requires fixed vertex group weights and single-segment bones"));
    }
    if scene.cloth_key(object.id).is_some() {
        return Err(SceneError::params("a cloth bake overrides the shape keys on this mesh"));
    }

    // With fixed weights the per-vertex map is affine. Sample the origin and
    // basis vectors through the actual skinning path, including either rotation
    // blend and the relative mesh/rig transforms. This runs only on capture.
    let mut probe = Mesh { positions: vec![Vec3::ZERO; mesh.positions.len()], groups: mesh.groups.clone(), ..Default::default() };
    let mut sample = |point| {
        probe.positions.fill(point);
        deformed_positions(&probe, object, scene, *rig, *preserve_volume, deform)
            .ok_or_else(|| SceneError::params("could not evaluate the armature for pose capture"))
    };
    let origin = sample(Vec3::ZERO)?;
    let x = sample(Vec3::X)?;
    let y = sample(Vec3::Y)?;
    let z = sample(Vec3::Z)?;
    let mask = deform.mask(mesh);
    let mut offsets = mesh.positions.clone();
    crate::vertex_data::mix_shape_keys(&mut offsets, &mesh.shape_keys);
    for modifier in object.modifiers.iter().filter(|m| m.enabled).take_while(|m| m.is_inertia()) {
        modifier.add_inertia(&mut offsets, object, scene);
    }
    for (index, (current, &goal)) in offsets.iter_mut().zip(&target.positions).enumerate() {
        let at = |values: &[Vec3]| values.get(index).copied().ok_or_else(|| SceneError::params("missing skinning sample"));
        let o = at(&origin)?;
        let linear = Mat3::from_cols(at(&x)? - o, at(&y)? - o, at(&z)? - o);
        let share = mask.as_ref().and_then(|w| w.get(index)).copied().unwrap_or(1.0);
        let map = Mat3::IDENTITY * (1.0 - share) + linear * share;
        let d = map.determinant();
        let size = map.x_axis.length().max(map.y_axis.length()).max(map.z_axis.length());
        if !d.is_finite() || d.abs() <= 1e-6 * size.powi(3) {
            return Err(SceneError::params(format!("the armature collapses vertex {index} in this pose")));
        }
        let offset = map.inverse() * (goal - (map * *current + o * share));
        if !offset.is_finite() {
            return Err(SceneError::params(format!("invalid pose correction at vertex {index}")));
        }
        *current = offset;
    }
    Ok(offsets)
}
