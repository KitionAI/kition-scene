//! Drivers: a property's value worked out from other values instead of keyframes. A driver sits
//! on a channel (the channel's keys, when it has any, then map the driver's value as a curve
//! does a frame). Its variables read a property, a transform channel, a joint bend,
//! the angle between two rotations or a signed or unsigned distance. A driver can
//! average, sum, take the smallest or largest value, or evaluate an expression
//! ([`crate::expression`]) over these values and `frame`.
//!
//! The scene applies drivers after keyframes, whenever the frame changes and after every edit
//! ([`Scene::apply_drivers`]), a few passes so drivers reading driven values settle.

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::animation::{Property, read_at, write_at};
use crate::constraints::{Space, Target, TransformChannel};
use crate::error::{Result, SceneError};
use crate::scene::{Id, Scene};

/// How a driver combines its variables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriverKind {
    Average,
    Sum,
    Min,
    Max,
    /// Evaluates the driver's expression.
    #[default]
    Scripted,
}

/// The space a Transform variable reads in: world (constraints and parents included), the
/// transform's own values, or local (constraints included, parents not).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VariableSpace {
    #[default]
    World,
    Transform,
    Local,
}

/// Where a variable's value comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Source {
    /// A property of an object, bone, shape key, or material (as channels name them).
    SingleProperty {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Id>,
        property: Property,
        #[serde(default)]
        index: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        path: String,
    },
    /// A location, rotation (XYZ Euler, degrees), or scale component of an object or a bone;
    /// axis 3 of scale is the average (the cube root of the three multiplied).
    Transform {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
        #[serde(default)]
        channel: TransformChannel,
        #[serde(default)]
        axis: u8,
        #[serde(default)]
        space: VariableSpace,
    },
    /// Unsigned angle between a posed bone and its parent, in degrees.
    /// Evaluated after constraints in armature space, independent of axial twist.
    BendAngle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
    },
    /// The angle, in degrees, between two objects' or bones' world rotations.
    RotationDifference {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<Target>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<Target>,
    },
    /// Signed displacement B minus A in the local axes of A's object.
    /// A bone supplies a point, leaving the reference axes fixed to the rig.
    AxisDistance {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<Target>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<Target>,
        #[serde(default)]
        axis: u8,
    },
    /// The distance between two objects' or bones' world locations.
    Distance {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<Target>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<Target>,
    },
}

impl Source {
    /// The objects the variable reads.
    pub fn objects(&self) -> Vec<Id> {
        match self {
            Self::SingleProperty { target, .. } => target.iter().copied().collect(),
            Self::Transform { target, .. } | Self::BendAngle { target } => target.iter().map(|target| target.object).collect(),
            Self::RotationDifference { a, b } | Self::Distance { a, b } | Self::AxisDistance { a, b, .. } => {
                a.iter().chain(b.iter()).map(|target| target.object).collect()
            }
        }
    }

    /// Keep the variable attached to the same bone on the same armature.
    pub fn rename_bone_target(&mut self, rig: Id, from: &str, to: &str) {
        match self {
            Self::SingleProperty { target, property, path, .. } => {
                if *target == Some(rig) && property.named() && *property != Property::ShapeKey && path == from {
                    to.clone_into(path);
                }
            }
            Self::Transform { target, .. } | Self::BendAngle { target } => {
                let Some(target) = target else { return };
                target.rename_bone(rig, from, to);
            }
            Self::RotationDifference { a, b } | Self::Distance { a, b } | Self::AxisDistance { a, b, .. } => {
                for target in a.iter_mut().chain(b) {
                    target.rename_bone(rig, from, to);
                }
            }
        }
    }

    /// Lets go of objects in `gone`.
    pub fn forget(&mut self, gone: &[Id]) {
        let lost = |slot: &mut Option<Target>| {
            if slot.as_ref().is_some_and(|target| gone.contains(&target.object)) {
                *slot = None;
            }
        };
        match self {
            Self::SingleProperty { target, .. } => {
                if target.is_some_and(|id| gone.contains(&id)) {
                    *target = None;
                }
            }
            Self::Transform { target, .. } | Self::BendAngle { target } => lost(target),
            Self::RotationDifference { a, b } | Self::Distance { a, b } | Self::AxisDistance { a, b, .. } => {
                lost(a);
                lost(b);
            }
        }
    }
}

/// One variable of a driver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    pub name: String,
    #[serde(flatten)]
    pub source: Source,
}

/// A driver: how a channel's value is worked out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Driver {
    #[serde(default)]
    pub kind: DriverKind,
    /// The expression of a scripted driver.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expression: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Variable>,
}

impl Default for Driver {
    /// A scripted driver of one variable `var`.
    fn default() -> Self {
        Self { kind: DriverKind::Scripted, expression: "var".into(), variables: Vec::new() }
    }
}

/// The most variables a driver may have.
pub const MAX_VARIABLES: usize = 64;

impl Driver {
    /// Read the copies of selected objects, keeping outside targets and shared materials.
    pub fn retarget_copies(&mut self, copies: &BTreeMap<Id, Id>) {
        let retarget = |id: &mut Id| {
            if let Some(&copy) = copies.get(id) {
                *id = copy;
            }
        };
        for variable in &mut self.variables {
            match &mut variable.source {
                Source::SingleProperty { target: Some(id), property, .. } if !property.on_material() => retarget(id),
                Source::Transform { target: Some(target), .. } | Source::BendAngle { target: Some(target) } => retarget(&mut target.object),
                Source::SingleProperty { .. } | Source::Transform { target: None, .. } | Source::BendAngle { target: None } => {}
                Source::RotationDifference { a, b } | Source::Distance { a, b } | Source::AxisDistance { a, b, .. } => {
                    for target in a.iter_mut().chain(b.iter_mut()) {
                        retarget(&mut target.object);
                    }
                }
            }
        }
    }

    /// Checks names and the expression.
    pub fn check(&self) -> Result<()> {
        if self.variables.len() > MAX_VARIABLES {
            return Err(SceneError::params(format!("a driver has at most {MAX_VARIABLES} variables")));
        }
        let mut names = Vec::new();
        for variable in &self.variables {
            if !crate::expression::valid_name(&variable.name) {
                return Err(SceneError::params(format!("`{}` cannot name a variable", variable.name)));
            }
            if names.contains(&variable.name.as_str()) {
                return Err(SceneError::params(format!("two variables are called `{}`", variable.name)));
            }
            names.push(variable.name.as_str());
            if matches!(&variable.source, Source::AxisDistance { axis, .. } if *axis > 2) {
                return Err(SceneError::params("an axis distance variable's axis is 0 to 2"));
            }
            if let Source::Transform { axis, channel, .. } = &variable.source
                && (*axis > 3 || (*axis == 3 && *channel != TransformChannel::Scale))
            {
                return Err(SceneError::params("a transform variable's axis is 0 to 2 (3, the average, for scale)"));
            }
        }
        if self.kind == DriverKind::Scripted {
            crate::expression::parse(&self.expression).map_err(SceneError::params)?;
        }
        Ok(())
    }

    /// The driver's value in `scene` at `frame`, in the evaluation domain: an angle a variable
    /// reads enters in radians (see [`evaluation_value`]), so a driver of a rotation channel
    /// answers radians; [`written_value`] turns it into what the channel stores.
    pub fn evaluate(&self, scene: &Scene, frame: f32) -> std::result::Result<f32, String> {
        let mut values = BTreeMap::new();
        for variable in &self.variables {
            values.insert(
                variable.name.clone(),
                f64::from(evaluation_value(scene, &variable.source).ok_or_else(|| format!("`{}` reads nothing", variable.name))?),
            );
        }
        let numbers: Vec<f64> = self.variables.iter().filter_map(|variable| values.get(&variable.name).copied()).collect();
        let empty = || "the driver has no variables".to_string();
        let value = match self.kind {
            DriverKind::Average => numbers.iter().sum::<f64>() / numbers.len().max(1) as f64,
            DriverKind::Sum => numbers.iter().sum(),
            DriverKind::Min => numbers.iter().copied().reduce(f64::min).ok_or_else(empty)?,
            DriverKind::Max => numbers.iter().copied().reduce(f64::max).ok_or_else(empty)?,
            DriverKind::Scripted => {
                values.insert("frame".into(), f64::from(frame));
                crate::expression::parse(&self.expression)?.eval(&values)?
            }
        };
        if matches!(self.kind, DriverKind::Average) && numbers.is_empty() {
            return Err(empty());
        }
        Ok(value as f32)
    }
}

/// The world matrix of an object or a bone.
fn world_of(scene: &Scene, target: &Target) -> Option<Mat4> {
    crate::constraints::target_world(scene, target)
}

/// Measure from an object origin or solved bone head to another one.
/// Within one rig, stay in pose space so large world translations cannot
/// erase a short span. Across objects, undo the full reference basis,
/// including any nonuniform scale, reflection or parent shear.
fn axis_distance(scene: &Scene, a: &Target, b: &Target, axis: u8) -> Option<f32> {
    let frame = scene.world_matrix(a.object).ok()?;
    let basis = glam::Mat3::from_mat4(frame).as_dmat3();
    let determinant = basis.determinant();
    let volume = basis.x_axis.length() * basis.y_axis.length() * basis.z_axis.length();
    if !determinant.is_finite() || determinant.abs() <= volume * 1e-8 {
        return None;
    }
    let same = a.object == b.object;
    let pose = (a.bone.is_some() || (same && b.bone.is_some())).then(|| crate::constraints::bone_matrices(scene, a.object, 0));
    let local = |target: &Target| -> Option<Vec3> {
        match &target.bone {
            Some(name) => Some(pose.as_ref()?.get(name)?.w_axis.truncate()),
            None => Some(Vec3::ZERO),
        }
    };
    let end = if same {
        local(b)?.as_dvec3()
    } else {
        let other = world_of(scene, b)?.w_axis.truncate().as_dvec3();
        basis.inverse() * (other - frame.w_axis.truncate().as_dvec3())
    };
    let offset = end - local(a)?.as_dvec3();
    let value = *offset.to_array().get(usize::from(axis))? as f32;
    value.is_finite().then_some(value)
}

/// Whether a variable reads an angle (a rotation channel or property, or a rotation difference).
fn reads_angle(source: &Source) -> bool {
    match source {
        Source::SingleProperty { property, .. } => is_angle(*property),
        Source::Transform { channel, .. } => *channel == TransformChannel::Rotation,
        Source::RotationDifference { .. } | Source::BendAngle { .. } => true,
        Source::Distance { .. } | Source::AxisDistance { .. } => false,
    }
}

/// Whether a channel's property is an angle (stored in degrees).
fn is_angle(property: Property) -> bool {
    matches!(property, Property::Rotation | Property::BoneRotation)
}

/// A variable's value as driver evaluation sees it. The rule: angles are stored and read in
/// degrees; driver evaluation (the kinds and expressions) computes in radians, so an angle a
/// variable reads turns into radians on the way in.
fn evaluation_value(scene: &Scene, source: &Source) -> Option<f32> {
    let value = variable_value(scene, source)?;
    Some(if reads_angle(source) { value.to_radians() } else { value })
}

/// The value a driver writes to a channel without keys, from the driver's value: the same rule
/// on the way out, so a rotation channel's driven value turns from radians back into the
/// degrees it stores. (A channel with keys maps the driver's value through its keys, whose
/// values are already in the channel's unit.)
pub fn written_value(property: Property, value: f32) -> f32 {
    if is_angle(property) { value.to_degrees() } else { value }
}

/// Without mapping keys the curve is the identity. Its input is the driver's result,
/// so time modifiers remap that input and value modifiers act on the resulting value.
/// Keep angles in radians until the whole stack has run.
pub fn unkeyed_value(channel: &crate::animation::Channel, value: f32) -> f32 {
    let (time, _) = crate::fmodifier::time(&channel.modifiers, None, value);
    written_value(channel.property, crate::fmodifier::value(&channel.modifiers, time, time))
}

/// What a driver's result writes into its channel's property: through the mapping keys, when the
/// channel has any, and its modifiers. A stack whose numbers run out (a steep polynomial far along
/// its curve) gives nothing to write.
pub fn driven_value(channel: &crate::animation::Channel, value: f32) -> std::result::Result<f32, String> {
    let value = if channel.keys.is_empty() { unkeyed_value(channel, value) } else { channel.evaluate(value).unwrap_or(value) };
    if value.is_finite() { Ok(value) } else { Err("the curve's modifiers give no finite number here".into()) }
}

/// A variable's value as stored and read (angles in degrees).
pub(crate) fn variable_value(scene: &Scene, source: &Source) -> Option<f32> {
    match source {
        Source::SingleProperty { target, property, index, path } => read_at(scene, (*target)?, *property, *index, path),
        Source::Transform { target, channel, axis, space } => {
            let target = target.as_ref()?;
            let values = match space {
                VariableSpace::World => crate::constraint_math::channel_values(world_of(scene, target)?, *channel),
                VariableSpace::Local => {
                    let into = crate::constraints::target_space(scene, target, Space::Local)?;
                    crate::constraint_math::channel_values(into.inverse() * world_of(scene, target)?, *channel)
                }
                VariableSpace::Transform => {
                    let (location, rotation, scale) = match &target.bone {
                        None => {
                            let object = scene.object(target.object).ok()?;
                            (object.location, object.rotation, object.scale)
                        }
                        Some(bone) => {
                            let pose = crate::armature::armature_of(scene, target.object)?.bone(bone)?.pose;
                            (pose.location, pose.rotation, pose.scale)
                        }
                    };
                    match channel {
                        TransformChannel::Location => location,
                        TransformChannel::Rotation => rotation,
                        TransformChannel::Scale => scale,
                    }
                }
            };
            if *axis == 3 {
                // The average scale: the cube root of the volume.
                return Some((values.x * values.y * values.z).cbrt());
            }
            values.to_array().get(usize::from(*axis)).copied()
        }
        Source::BendAngle { target } => {
            let Target { object, bone } = target.as_ref()?;
            let child = bone.as_deref()?;
            let parent = crate::armature::armature_of(scene, *object)?.bone(child)?.parent.as_deref()?;
            // Both directions must come from the same solved pose, including IK.
            // atan2 retains precision close to a straight or fully folded joint.
            let pose = crate::constraints::bone_matrices(scene, *object, 0);
            let a = pose.get(parent)?.y_axis.truncate().try_normalize()?;
            let b = pose.get(child)?.y_axis.truncate().try_normalize()?;
            Some(a.cross(b).length().atan2(a.dot(b)).to_degrees())
        }
        Source::RotationDifference { a, b } => {
            let turn = |target: &Option<Target>| -> Option<Quat> {
                let (_, rotation, _) = crate::constraint_math::split(world_of(scene, target.as_ref()?)?);
                Some(Quat::from_mat3(&rotation).normalize())
            };
            let (a, b) = (turn(a)?, turn(b)?);
            Some((2.0 * a.dot(b).abs().min(1.0).acos()).to_degrees())
        }
        Source::AxisDistance { a, b, axis } => axis_distance(scene, a.as_ref()?, b.as_ref()?, *axis),
        Source::Distance { a, b } => {
            let at = |target: &Option<Target>| -> Option<Vec3> { Some(world_of(scene, target.as_ref()?)?.w_axis.truncate()) };
            Some(at(a)?.distance(at(b)?))
        }
    }
}

impl Scene {
    /// Writes every driven value: each driver's value (through its channel's keys, when it has
    /// any) at `frame`. Drivers reading driven values settle over a few passes. Answers the
    /// drivers that could not be evaluated, with why, by channel position.
    pub fn apply_drivers(&mut self, frame: f32) -> Vec<(usize, String)> {
        let driven: Vec<usize> =
            self.animation.channels.iter().enumerate().filter(|(_, channel)| channel.driver.is_some()).map(|(slot, _)| slot).collect();
        let mut failed = Vec::new();
        if driven.is_empty() {
            return failed;
        }
        for pass in 0..4 {
            let mut moved = false;
            failed.clear();
            for slot in &driven {
                let Some(channel) = self.animation.channels.get(*slot) else { continue };
                let Some(driver) = &channel.driver else { continue };
                let (target, property, index, path) = (channel.target, channel.property, channel.index, channel.path.clone());
                let value = match driver.evaluate(self, frame).and_then(|value| driven_value(channel, value)) {
                    Ok(value) => value,
                    Err(error) => {
                        failed.push((*slot, error));
                        continue;
                    }
                };
                let before = read_at(self, target, property, index, &path);
                // Even a very small step can drive a much larger change. Compare
                // the stored value after clamping so a saturated channel settles.
                if before != Some(value) && write_at(self, target, property, index, &path, value) {
                    moved |= before != read_at(self, target, property, index, &path);
                }
            }
            if !moved || pass == 3 {
                break;
            }
        }
        failed
    }

    /// The channel driving a property, if a driver drives it.
    pub fn driver_of(&self, target: Id, property: Property, index: u8, path: &str) -> Option<&crate::animation::Channel> {
        self.animation.channels.iter().find(|channel| {
            channel.driver.is_some() && channel.target == target && channel.property == property && channel.index == index && channel.path == path
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Channel;

    #[test]
    fn a_driver_follows_another_object() {
        let mut scene = Scene::starter();
        let cube = scene.object_named("Cube").unwrap().id;
        let light = scene.object_named("Light").unwrap().id;
        scene.object_mut(light).unwrap().location = Vec3::new(1.0, 2.0, 3.0);
        scene.animation.channels.push(Channel {
            target: cube,
            property: Property::Location,
            index: 2,
            path: String::new(),
            keys: Vec::new(),
            driver: Some(Driver {
                kind: DriverKind::Scripted,
                expression: "height * 2 + frame".into(),
                variables: vec![Variable {
                    name: "height".into(),
                    source: Source::Transform {
                        target: Some(Target { object: light, bone: None }),
                        channel: TransformChannel::Location,
                        axis: 2,
                        space: VariableSpace::World,
                    },
                }],
            }),
            modifiers: Vec::new(),
        });
        scene.validate_animation().unwrap();
        scene.go_to_frame(4.0);
        assert!((scene.object(cube).unwrap().location.z - 10.0).abs() < 1e-5);
        // An average of a property.
        scene.animation.channels[0].driver = Some(Driver {
            kind: DriverKind::Average,
            expression: String::new(),
            variables: vec![
                Variable {
                    name: "a".into(),
                    source: Source::SingleProperty { target: Some(light), property: Property::Location, index: 0, path: String::new() },
                },
                Variable {
                    name: "b".into(),
                    source: Source::SingleProperty { target: Some(light), property: Property::Location, index: 1, path: String::new() },
                },
            ],
        });
        scene.apply_drivers(1.0);
        assert!((scene.object(cube).unwrap().location.z - 1.5).abs() < 1e-5);
        // Keys on the driven channel map the driver's value.
        scene.animation.channels[0].keys = vec![
            crate::animation::Keyframe { frame: 0.0, value: 0.0, interpolation: crate::animation::Interpolation::Linear },
            crate::animation::Keyframe { frame: 2.0, value: 10.0, interpolation: crate::animation::Interpolation::Linear },
        ];
        scene.apply_drivers(1.0);
        assert!((scene.object(cube).unwrap().location.z - 7.5).abs() < 1e-4);
    }
}
