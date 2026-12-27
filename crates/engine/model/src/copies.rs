//! Placing copies. A copy stands a move away from its original at every frame, not only until
//! the next one is evaluated: what writes its location (keys, NLA strips, drivers) and what ties
//! it to another copied object (Child Of, Copy Location with an offset) carry the move too.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

use crate::animation::{Action, ActionChannel, Channel, Keyframe, Property, in_nla, read_at};
use crate::constraints::ConstraintKind;
use crate::error::{Result, SceneError};
use crate::fmodifier::{FModifier, add_constant};
use crate::nla::{BlendType, Extrapolation};
use crate::scene::{Id, Scene, unique_name};

/// How often a place that depends on another copy's place is worked out again.
const PASSES: usize = 4;

/// Whether `a` is off `b` by more than their rounding.
fn off(a: f32, b: f32) -> bool {
    let error = (a - b).abs();
    error.is_finite() && error > 1e-5 * b.abs().max(1.0)
}

/// Raises a curve by `delta` at every frame: its keys, or, under a modifier that would change
/// the difference (a Limits, a Generator in the curve's place), what the whole stack gives.
fn raise(keys: &mut [Keyframe], modifiers: &mut Vec<FModifier>, delta: f32) -> Result<()> {
    if modifiers.iter().all(FModifier::keeps_offset) {
        for key in keys {
            key.value += delta;
        }
        return Ok(());
    }
    add_constant(modifiers, delta).map_err(SceneError::NotAllowed)
}

impl Scene {
    /// Moves `copies` (original to copy) by `offset` in the world. A copy whose parent is copied
    /// too goes with the parent.
    pub fn place_copies(&mut self, copies: &BTreeMap<Id, Id>, offset: Vec3) -> Result<()> {
        if offset == Vec3::ZERO {
            return Ok(());
        }
        let made: BTreeSet<Id> = copies.values().copied().collect();
        let mut moves: BTreeMap<Id, Vec3> = BTreeMap::new();
        for &copy in &made {
            if self.object(copy)?.parent.is_some_and(|parent| made.contains(&parent)) {
                continue;
            }
            let delta = self.parent_frame(copy)?.inverse().transform_vector3(offset);
            if !delta.is_finite() {
                let name = &self.object(copy)?.name;
                return Err(SceneError::NotAllowed(format!("the parent of {name} has no size on an axis, so {name} cannot be moved in the world")));
            }
            self.object_mut(copy)?.location += delta;
            moves.insert(copy, delta);
        }

        // Copy Location with an offset adds the copied target's move to the owner's own.
        let mut tied = Vec::new();
        for (&original, &copy) in copies {
            let adds = self.object(copy)?.constraints.iter().any(|constraint| {
                constraint.enabled
                    && matches!(&constraint.kind, ConstraintKind::CopyLocation { offset: true, target: Some(target), .. } if made.contains(&target.object))
            });
            if adds {
                tied.push((copy, self.world_matrix(original)?.w_axis.truncate() + offset));
            }
        }
        for _ in 0..PASSES {
            let mut settled = true;
            for &(copy, wanted) in &tied {
                let now = self.world_matrix(copy)?.w_axis.truncate();
                if !wanted.to_array().into_iter().zip(now.to_array()).any(|(wanted, now)| off(now, wanted)) {
                    continue;
                }
                let delta = self.parent_frame(copy)?.inverse().transform_vector3(wanted - now);
                if delta.is_finite() {
                    self.object_mut(copy)?.location += delta;
                    *moves.entry(copy).or_insert(Vec3::ZERO) += delta;
                    settled = false;
                }
            }
            if settled {
                break;
            }
        }

        for (&copy, &delta) in &moves {
            self.move_location_animation(copy, delta)?;
        }
        self.hold_driven_locations(&made)
    }

    /// Moves the location `object`'s own keys and its NLA give by `delta` (in the location's own
    /// axes) at every frame. Its fields are the caller's to move, its drivers
    /// [`Scene::hold_driven_locations`]'s.
    pub fn move_location_animation(&mut self, object: Id, delta: Vec3) -> Result<()> {
        if delta == Vec3::ZERO {
            return Ok(());
        }
        let owner = self.object(object)?;
        let name = owner.name.clone();
        let nla = &owner.nla;
        if nla.tweak.is_some() {
            return Err(SceneError::NotAllowed(format!("leave tweak mode on {name} first")));
        }
        let own: Vec<&Channel> = self.animation.channels.iter().filter(|channel| channel.target == object && in_nla(channel)).collect();
        // The axes a layer under the object's own keys shows through on.
        let mut layered = [false; 3];
        if !nla.is_empty() {
            let own_alone = nla.solo().is_none()
                && nla.action.blend == BlendType::Replace
                && nla.action.influence >= 1.0
                && nla.action.extrapolation == Extrapolation::Hold;
            for (property, index, _, _) in nla.evaluate(&own, &self.animation.actions, 0.0) {
                let keyed = own.iter().any(|channel| channel.property == property && channel.index == index);
                if property == Property::Location
                    && !(keyed && own_alone)
                    && let Some(axis) = layered.get_mut(usize::from(index))
                {
                    *axis = true;
                }
            }
            for (axis, delta) in layered.iter_mut().zip(delta.to_array()) {
                *axis &= delta != 0.0;
            }
        }
        if layered.contains(&true) {
            // Muted by another track's solo, or multiplied by the keys above, the added strip
            // would not move the object by its value.
            if nla.solo().is_some() {
                return Err(SceneError::NotAllowed(format!("turn off the solo track that moves {name} first")));
            }
            if nla.action.blend == BlendType::Multiply
                && nla.action.influence > 0.0
                && own.iter().any(|channel| channel.property == Property::Location)
            {
                return Err(SceneError::NotAllowed(format!("the keys of {name} multiply its strips, so a move cannot be added to them")));
            }
        }
        // Keys that are added to the layers below move with them.
        let replaces = nla.is_empty() || nla.action.blend == BlendType::Replace;
        let moved = |index: u8| {
            let index = usize::from(index);
            let below = layered.get(index).copied().unwrap_or(false);
            delta.to_array().get(index).copied().filter(|delta| *delta != 0.0 && (replaces || !below))
        };
        for channel in &mut self.animation.channels {
            if channel.target == object
                && channel.property == Property::Location
                && in_nla(channel)
                && let Some(delta) = moved(channel.index)
            {
                raise(&mut channel.keys, &mut channel.modifiers, delta)?;
            }
        }
        let channels: Vec<ActionChannel> = (0u8..)
            .zip(layered.into_iter().zip(delta.to_array()))
            .filter(|(_, (layered, _))| *layered)
            .map(|(index, (_, value))| ActionChannel {
                property: Property::Location,
                index,
                path: String::new(),
                keys: vec![Keyframe { frame: 1.0, value, interpolation: crate::Interpolation::Constant }],
                modifiers: Vec::new(),
            })
            .collect();
        if channels.is_empty() {
            return Ok(());
        }
        // Its strips play actions other objects play too: the move is a strip of its own, added on
        // top of them.
        let action = unique_name(&format!("{name}Offset"), |taken| self.animation.actions.iter().any(|action| action.name == taken));
        self.animation.actions.push(Action { name: action.clone(), channels });
        let track = self.nla_add_track(object, Some("Offset"), None)?;
        let (_, strip) = self.nla_add_strip(object, Some(track), &action, 1.0)?;
        if let Some(strip) = self.object_mut(object)?.nla.tracks.get_mut(track).and_then(|track| track.strips.get_mut(strip)) {
            strip.blend = BlendType::Add;
        }
        Ok(())
    }

    /// Makes the drivers of `objects`' locations give the locations their fields hold now: what a
    /// driver gives otherwise is raised by the difference.
    pub fn hold_driven_locations(&mut self, objects: &BTreeSet<Id>) -> Result<()> {
        let mut driven = Vec::new();
        for (slot, channel) in self.animation.channels.iter().enumerate() {
            if channel.driver.is_some()
                && channel.property == Property::Location
                && objects.contains(&channel.target)
                && let Some(wanted) = read_at(self, channel.target, channel.property, channel.index, &channel.path)
            {
                driven.push((slot, channel.target, channel.index, wanted));
            }
        }
        if driven.is_empty() {
            return Ok(());
        }
        let frame = self.animation.timeline.frame as f32;
        // One copy's driver can read another copy's location.
        for _ in 0..PASSES {
            self.apply_drivers(frame);
            let mut settled = true;
            for &(slot, target, index, wanted) in &driven {
                let Some(now) = read_at(self, target, Property::Location, index, "") else { continue };
                if off(now, wanted)
                    && let Some(channel) = self.animation.channels.get_mut(slot)
                {
                    add_constant(&mut channel.modifiers, wanted - now).map_err(SceneError::NotAllowed)?;
                    settled = false;
                }
            }
            if settled {
                break;
            }
        }
        Ok(())
    }
}
