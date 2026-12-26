//! Edit the end shape without changing the mix value, basis or other shapes.
use std::borrow::Cow;
use std::collections::BTreeSet;

use glam::Vec3;

use crate::armature::{pose_edit_positions, pose_shape_deltas};
use crate::error::{Result, SceneError};
use crate::proportional::{self, Proportional};
use crate::scene::euler_matrix;
use crate::{Id, Scene};

/// Local relaxation of the selected part of a key and its followers.
#[derive(Debug, Clone, Copy)]
pub struct ShapeSmoothing {
    pub factor: f32,
    pub iterations: u32,
}

/// One shape-key edit in object axes. Smooth, scale about the original
/// selection centre or supplied origin, turn about that point and translate.
#[derive(Debug, Default)]
pub struct ShapeEdit {
    pub offset: Vec3,
    pub smoothing: Option<ShapeSmoothing>,
    pub scale: Option<Vec3>,
    /// XYZ Euler degrees. Falloff scales the angles before rotation.
    pub rotation: Option<Vec3>,
    pub origin: Option<Vec3>,
    pub proportional: Option<Proportional>,
    pub posed: bool,
}

impl ShapeEdit {
    /// Validate the entire edit before writing, including skinning inversion.
    /// Returns the number of selected vertices and followers.
    pub fn apply(&self, scene: &mut Scene, id: Id, name: &str, selected: &BTreeSet<u32>) -> Result<usize> {
        if !self.offset.is_finite() || self.origin.is_some_and(|o| !o.is_finite()) || self.rotation.is_some_and(|r| !r.is_finite()) {
            return Err(SceneError::params("shape transform must be finite"));
        }
        if self.scale.is_some_and(|v| !v.is_finite()) {
            return Err(SceneError::params("shape scale must be finite"));
        }
        if self.smoothing.is_some_and(|s| !(0.0..=1.0).contains(&s.factor) || !(1..=32).contains(&s.iterations)) {
            return Err(SceneError::params("shape smoothing needs a factor from 0 to 1 and 1 to 32 iterations"));
        }
        let around_origin = self.rotation.is_some() || self.scale.is_some();
        if self.origin.is_some() && !around_origin {
            return Err(SceneError::params("an origin needs a rotation or scale"));
        }
        if self.proportional.is_some_and(|p| !p.radius.is_finite() || p.radius <= 0.) {
            return Err(SceneError::params("shape radius must be positive and finite"));
        }
        let object = scene.object(id)?;
        let mesh = object.mesh().ok_or_else(|| SceneError::params("shape keys need a mesh"))?;
        let missing = || SceneError::not_found(format!("no shape key named {name}"));
        let key = mesh.shape_keys.iter().find(|k| k.name == name).ok_or_else(missing)?;
        let count = mesh.positions.len();
        if key.offsets.len() != count || selected.last().is_some_and(|i| *i as usize >= count) {
            return Err(SceneError::params("missing shape vertex"));
        }
        // Shape-dependent operations edit the end shape even at zero weight.
        // A translation alone keeps the selection radius on the visible pose.
        let full = around_origin || self.smoothing.is_some();
        let points: Cow<'_, [Vec3]> = if self.posed && (full || self.proportional.is_some()) {
            Cow::Owned(pose_edit_positions(object, scene, full.then_some(key))?)
        } else if full {
            Cow::Owned(mesh.positions.iter().zip(&key.offsets).map(|(p, d)| *p + *d).collect())
        } else {
            Cow::Borrowed(&mesh.positions)
        };
        let origin = self
            .origin
            .unwrap_or_else(|| selected.iter().filter_map(|i| points.get(*i as usize)).copied().sum::<Vec3>() / selected.len().max(1) as f32);
        let mut weights = self.proportional.map(|p| proportional::weights_at(mesh, &points, selected, p)).unwrap_or_default();
        weights.extend(selected.iter().map(|i| (*i, 1.)));
        let softened = self.smoothing.map(|s| crate::modifiers::smooth_selection(mesh, &points, &weights, s.factor, s.iterations));
        let mut changes = Vec::with_capacity(weights.len());
        for (i, weight) in weights {
            let i = i as usize;
            let mut change = self.offset * weight;
            if full {
                let point = *points.get(i).ok_or_else(|| SceneError::params("missing shape point"))?;
                let smooth = softened.as_ref().and_then(|positions| positions.get(i)).copied().unwrap_or(point);
                change += smooth - point;
                if around_origin {
                    let arm = smooth - origin;
                    let mut target = arm;
                    if let Some(scale) = self.scale {
                        target *= Vec3::ONE.lerp(scale, weight);
                    }
                    if let Some(rotation) = self.rotation {
                        target = euler_matrix(rotation * weight) * target;
                    }
                    change += target - arm;
                }
            }
            changes.push((i, change));
        }
        if self.posed {
            let mut delta = vec![Vec3::ZERO; count];
            for &(i, change) in &changes {
                *delta.get_mut(i).ok_or_else(|| SceneError::params("missing posed vertex"))? = change;
            }
            let local = pose_shape_deltas(object, scene, delta)?;
            for (i, value) in &mut changes {
                *value = *local.get(*i).ok_or_else(|| SceneError::params("missing posed vertex"))?;
            }
        }
        for (i, value) in &mut changes {
            *value += *key.offsets.get(*i).ok_or_else(|| SceneError::params("missing shape vertex"))?;
            if !value.is_finite() {
                return Err(SceneError::params("shape edit exceeds the coordinate range"));
            }
        }
        let mesh = scene.object_mut(id)?.mesh_mut().ok_or_else(|| SceneError::params("shape keys need a mesh"))?;
        let key = mesh.shape_keys.iter_mut().find(|k| k.name == name).ok_or_else(missing)?;
        for &(i, value) in &changes {
            if let Some(slot) = key.offsets.get_mut(i) {
                *slot = value;
            }
        }
        Ok(changes.len())
    }
}
