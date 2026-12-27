//! Drivers, keying sets, and actions.
//!
//! A driver works a property out from other values ([`kition_scene_model::drivers`]): `driver.add`
//! puts one on a property of an object, a bone (`bone`), a shape key (`shapeKey`), or the
//! object's material (`baseColor`), and `driver.set` changes its kind, expression, and
//! variables. Angles are stored and read in degrees; a driver evaluates in radians: a variable that
//! reads a rotation enters the expression in radians, and a driver's value on a rotation is radians,
//! turned into the degrees the channel stores where it is written (`degrees()` and `radians()`
//! convert).
//!
//! Keying sets name what Insert Keyframe keys: the built-in ones (location, rotation, scale, and
//! their mixes, every property already keyed, a whole character) or the scene's own, which list
//! properties of named objects and bones. The active one is what `animation.insertKey` and
//! `pose.insertKey` key when they are given no properties.
//!
//! Actions are named sets of keys no object owns: `action.new` stashes an object's keys in one,
//! `action.assign` gives an object (or an armature's bones) an action's keys, and the Action
//! constraint plays one.

use kition_kit::KitCommand;
use kition_scene_model::animation::{Action, ActionChannel, BuiltinKeyingSet, KeyingPath, KeyingSet, KeyingSetRef, Property};
use kition_scene_model::constraints::{ConstraintKind, Target, TransformChannel};
use kition_scene_model::drivers::{Driver, DriverKind, Source, Variable, VariableSpace};
use kition_scene_model::{Channel, Id, ObjectData, Scene};
use serde_json::{Value, json};

use crate::params::{self, bad, schema as s};
use crate::{Mode, SceneDocument};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Always,
    /// An object to work on: the active one, or one named.
    Object,
}

struct Spec {
    id: &'static str,
    title: &'static str,
    menu: &'static [&'static str],
    needs: Needs,
    schema: fn() -> Value,
}

const DRIVERS: &[&str] = &["Object", "Animation", "Drivers"];
const KEYING: &[&str] = &["Object", "Animation", "Keying Sets"];
const ACTIONS: &[&str] = &["Object", "Animation", "Actions"];

const PROPERTIES: &[&str] =
    &["location", "rotation", "scale", "hidden", "power", "color", "lens", "baseColor", "boneLocation", "boneRotation", "boneScale", "shapeKey"];

fn driven_fields() -> Vec<(&'static str, Value)> {
    vec![
        (
            "object",
            s::object("The object (or the armature of `bone`, the mesh of `shapeKey`, the owner of the material); the active object when left out"),
        ),
        (
            "property",
            s::required(s::choice(
                "The driven property (bone ones name `bone`, shapeKey names `shapeKey`, baseColor is the object's material's)",
                PROPERTIES,
            )),
        ),
        ("index", s::integer("The component (x 0, y 1, z 2, alpha 3); every component when left out")),
        ("bone", s::string("The bone of a bone property")),
        ("shapeKey", s::string("The shape key of a shapeKey property")),
    ]
}

fn driver_fields() -> Vec<(&'static str, Value)> {
    vec![
        ("kind", s::choice("How the variables combine (scripted evaluates `expression`)", &["average", "sum", "min", "max", "scripted"])),
        (
            "expression",
            s::string(
                "scripted: Python-style arithmetic over the variables and `frame` (+ - * / // % **, comparisons, and, or, not, a if c else b, sin, cos, min, max, clamp, lerp, radians, degrees, ...). Angles are in radians here, though the scene stores and reads them in degrees: a variable that reads a rotation or an angle enters in radians, and a value that drives a rotation is radians (radians(45) is 45 degrees). flightArc(frame, start, end, height) and smoothPulse(frame, start, peak, end) are zero outside their frame ranges. Use start < end and place the pulse peak strictly inside. springPulse(frame, start, peak, period, damping) loads from start to peak and releases with a positive period in frames and damping from 0.2 to 1",
            ),
        ),
        (
            "variables",
            json!({ "type": "array", "items": { "type": "object", "additionalProperties": false, "properties": {
                "name": s::string("The variable's name, as the expression uses it"),
                "kind": s::choice("What the variable reads", &["singleProperty", "transform", "distance", "axisDistance", "rotationDifference", "bendAngle"]),
                "target": { "oneOf": [
                    { "type": "integer", "description": "singleProperty: the object's id (a material's id for a material's property)" },
                    { "type": "string", "description": "singleProperty: the object's (or material's) name" },
                    { "type": "object", "additionalProperties": false, "description": "transform: the object (its id or name) and, for an armature, a bone", "properties": {
                        "object": s::object("The source object by id or name"),
                        "bone": s::string("A bone's name")
                    } }
                ], "description": "singleProperty: the object (or, for a material's property, the material) by id or name; transform: {object, bone?}, bendAngle: {object, bone} naming a child bone" },
                "property": s::string("singleProperty: the property read (location, rotation, scale, baseColor, ...)"),
                "index": s::integer("singleProperty: the component, from 0"),
                "path": s::string("singleProperty: the bone or the shape key whose property it reads"),
                "channel": s::choice("transform: the channel read", &["location", "rotation", "scale"]),
                "axis": s::integer("axisDistance and transform: 0 (x), 1 (y), 2 (z), or for scale 3, the average of the three"),
                "space": s::choice("transform: the space it is read in", &["world", "transform", "local"]),
                "a": { "type": "object", "additionalProperties": false, "description": "distance, axisDistance and rotationDifference: the first object and, for an armature, a bone", "properties": {
                    "object": s::object("The first source object by id or name"),
                    "bone": s::string("A bone's name")
                } },
                "b": { "type": "object", "additionalProperties": false, "description": "distance, axisDistance and rotationDifference: the second object and, for an armature, a bone", "properties": {
                    "object": s::object("The second source object by id or name"),
                    "bone": s::string("A bone's name")
                } }
            } }, "description": "The variables, replacing any, as inspect reads them. One that reads a rotation or an angle (singleProperty of a rotation, transform with channel rotation, rotationDifference, bendAngle) gives radians, whatever `kind` combines them: { name, kind: singleProperty, target?, property, index, path? } | { name, kind: transform, target?: {object, bone?}, channel, axis, space } | { name, kind: bendAngle, target?: {object, bone} } (angle in radians between the solved bone and its parent, ignoring twist) | { name, kind: axisDistance, a?: {object, bone?}, b?: {object, bone?}, axis } (signed B minus A in metres on A’s object axes after constraints) | { name, kind: distance or rotationDifference, a?: {object, bone?}, b?: {object, bone?} }" }),
        ),
    ]
}

static SPECS: &[Spec] = &[
    Spec {
        id: "driver.add",
        title: "Add Driver",
        menu: DRIVERS,
        needs: Needs::Object,
        schema: || {
            let mut fields = driven_fields();
            fields.extend(driver_fields());
            s::of(fields)
        },
    },
    Spec {
        id: "driver.set",
        title: "Change Driver",
        menu: &[],
        needs: Needs::Object,
        schema: || {
            let mut fields = driven_fields();
            fields.extend(driver_fields());
            fields
                .push(("additive", s::boolean("Add an expression to an existing scripted driver. Keep its variables and append new, distinct ones")));
            s::of(fields)
        },
    },
    Spec { id: "driver.remove", title: "Remove Driver", menu: DRIVERS, needs: Needs::Object, schema: || s::of(driven_fields()) },
    Spec {
        id: "keyingSet.new",
        title: "Add Keying Set",
        menu: KEYING,
        needs: Needs::Always,
        schema: || s::of(vec![("name", s::string("Its name (Keying Set)"))]),
    },
    Spec {
        id: "keyingSet.remove",
        title: "Remove Keying Set",
        menu: &[],
        needs: Needs::Always,
        schema: || s::of(vec![("name", s::string("The keying set; the active one when left out"))]),
    },
    Spec {
        id: "keyingSet.addPaths",
        title: "Add to Keying Set",
        menu: KEYING,
        needs: Needs::Always,
        schema: || {
            s::of(vec![
                ("name", s::string("The keying set; the active one of the scene's own when left out")),
                ("objects", s::objects("The objects; the selection when left out")),
                (
                    "properties",
                    json!({ "type": "array", "items": { "type": "string", "enum": PROPERTIES }, "description": "The properties (location, rotation, and scale when left out; bone ones with `bones`)" }),
                ),
                (
                    "bones",
                    json!({ "type": "array", "items": { "type": "string" }, "description": "Bones of the (one) armature named; its location, rotation, and scale" }),
                ),
            ])
        },
    },
    Spec {
        id: "keyingSet.removePath",
        title: "Remove from Keying Set",
        menu: &[],
        needs: Needs::Always,
        schema: || {
            s::of(vec![
                ("name", s::string("The keying set; the active one when left out")),
                ("index", s::required(s::integer("The path's position, from 0"))),
            ])
        },
    },
    Spec {
        id: "keyingSet.setActive",
        title: "Active Keying Set",
        menu: &[],
        needs: Needs::Always,
        schema: || {
            s::of(vec![(
                "name",
                s::string(
                    "location, rotation, scale, locRot, locScale, locRotScale, rotScale, available, wholeCharacter, or the name of one of the scene's own; null for none",
                ),
            )])
        },
    },
    Spec {
        id: "action.new",
        title: "New Action",
        menu: ACTIONS,
        needs: Needs::Always,
        schema: || {
            s::of(vec![
                ("name", s::string("Its name (Action)")),
                ("object", s::object("An object whose keys (an armature's bones' too) the action takes; an empty action when left out")),
            ])
        },
    },
    Spec {
        id: "action.assign",
        title: "Assign Action",
        menu: ACTIONS,
        needs: Needs::Object,
        schema: || {
            s::of(vec![
                ("objects", s::objects("The objects; the selection when left out")),
                (
                    "action",
                    s::required(s::string("The action; its keys replace each object's (bone keys go to an armature's bones of the same names)")),
                ),
            ])
        },
    },
    Spec {
        id: "action.remove",
        title: "Remove Action",
        menu: &[],
        needs: Needs::Always,
        schema: || s::of(vec![("name", s::required(s::string("The action")))]),
    },
    Spec {
        id: "action.rename",
        title: "Rename Action",
        menu: &[],
        needs: Needs::Always,
        schema: || s::of(vec![("name", s::required(s::string("The action"))), ("to", s::required(s::string("The new name")))]),
    },
];

fn spec_of(id: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.id == id)
}

fn enabled(doc: &SceneDocument, needs: Needs) -> bool {
    let object_mode = doc.session.mode == Mode::Object;
    match needs {
        Needs::Always => object_mode,
        Needs::Object => object_mode && (doc.session.editor.active.is_some() || !doc.session.editor.selected.is_empty()),
    }
}

/// The commands, with whether each can run now.
pub fn catalogue(doc: &SceneDocument) -> Vec<KitCommand> {
    SPECS
        .iter()
        .map(|spec| KitCommand {
            id: spec.id.into(),
            title: spec.title.into(),
            menu: (!spec.menu.is_empty()).then(|| spec.menu.iter().map(|part| (*part).to_string()).collect()),
            shortcut: None,
            params: None,
            schema: Some((spec.schema)()),
            mutates: true,
            enabled: enabled(doc, spec.needs),
            ..Default::default()
        })
        .collect()
}

/// The commands that cannot run now.
pub fn disabled(doc: &SceneDocument) -> Vec<String> {
    SPECS.iter().filter(|spec| !enabled(doc, spec.needs)).map(|spec| spec.id.to_string()).collect()
}

/// Runs one of these commands, or answers `None` when `command` is not one.
pub fn execute(doc: &mut SceneDocument, command: &str, params: &Value) -> Option<Result<Value, String>> {
    let spec = spec_of(command)?;
    if !params.is_object() && !params.is_null() {
        return Some(Err(bad("the parameters must be an object")));
    }
    let named = params.get("object").or_else(|| params.get("objects")).is_some_and(|value| !value.is_null());
    if !(enabled(doc, spec.needs) || (named && enabled(doc, Needs::Always))) {
        return Some(Err(format!("not-allowed: {} cannot run now", spec.title)));
    }
    let before = doc.step(spec.title);
    let session = doc.session.clone();
    Some(match run(doc, command, params) {
        Ok(value) => {
            doc.tidy_session();
            if let Err(error) = doc.scene.validate() {
                doc.restore(before);
                doc.session = session;
                return Some(Err(format!("not-allowed: {}", error.to_string().replace("invalid-file: ", ""))));
            }
            doc.committed(before).map(|()| value)
        }
        Err(error) => {
            doc.restore(before);
            doc.session = session;
            Err(error)
        }
    })
}

fn object_param(doc: &SceneDocument, params: &Value, key: &str) -> Result<Id, String> {
    match params.get(key).filter(|value| !value.is_null()) {
        Some(value) => params::resolve(&doc.scene, value),
        None => doc.session.editor.active.ok_or_else(|| format!("not-allowed: there is no active object; name `{key}`")),
    }
}

fn property_of(text: &str) -> Result<Property, String> {
    Property::parse(text).ok_or_else(|| bad(format!("unknown property {text}")))
}

/// The channels (target, property, index, path) a driver command names.
fn driven(doc: &SceneDocument, params: &Value) -> Result<Vec<(Id, Property, u8, String)>, String> {
    let object = object_param(doc, params, "object")?;
    let property = property_of(params::string(params, "property")?.ok_or_else(|| bad("`property` is required"))?)?;
    let path = match property {
        Property::BoneLocation | Property::BoneRotation | Property::BoneScale => {
            params::string(params, "bone")?.ok_or_else(|| bad("a bone property names its `bone`"))?.to_string()
        }
        Property::ShapeKey => params::string(params, "shapeKey")?.ok_or_else(|| bad("a shapeKey property names its `shapeKey`"))?.to_string(),
        _ => String::new(),
    };
    let target = if property.on_material() {
        doc.scene.object(object).map_err(|error| error.to_string())?.material.ok_or_else(|| bad("the object has no material"))?
    } else {
        object
    };
    let indices: Vec<u8> = match params::integer(params, "index")? {
        Some(index) if index < u32::from(property.components()) => vec![index as u8],
        Some(index) => return Err(bad(format!("{} has no component {index}", property.name()))),
        None => (0..property.components()).collect(),
    };
    for index in &indices {
        if kition_scene_model::animation::read_at(&doc.scene, target, property, *index, &path).is_none() {
            return Err(bad(format!("that has no {}", property.name())));
        }
    }
    Ok(indices.into_iter().map(|index| (target, property, index, path.clone())).collect())
}

/// A variable's `key` as stored, `{object, bone?}` (the object by id or name).
fn target_from(doc: &SceneDocument, item: &Value, key: &str) -> Result<Option<Target>, String> {
    let Some(value) = item.get(key).filter(|value| !value.is_null()) else { return Ok(None) };
    let shape = || "give {\"object\": <id or name>, \"bone\"?: <name>}".to_string();
    let Value::Object(fields) = value else { return Err(bad(format!("a variable's `{key}` got {value}: {}", shape()))) };
    if let Some(other) = fields.keys().find(|member| !matches!(member.as_str(), "object" | "bone")) {
        return Err(bad(format!("a variable's `{key}` has no member `{other}`: {}", shape())));
    }
    let object = params::resolve(&doc.scene, fields.get("object").ok_or_else(|| bad(format!("a variable's `{key}` needs `object`: {}", shape())))?)?;
    let bone = match fields.get("bone") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(other) => return Err(bad(format!("a variable's `{key}.bone` got {other}: give a bone's name"))),
    };
    if let Some(name) = &bone {
        let armature = kition_scene_model::armature::armature_of(&doc.scene, object).ok_or_else(|| bad(format!("`{key}.bone` needs an armature")))?;
        armature.bone(name).ok_or_else(|| format!("not-found: no bone {name}"))?;
    }
    Ok(Some(Target { object, bone }))
}

/// A variable as stored and as inspect reads it, with its objects by id or name.
fn variable_from(doc: &SceneDocument, item: &Value) -> Result<Variable, String> {
    let name = item.get("name").and_then(Value::as_str).unwrap_or("var").to_string();
    let kind = item.get("kind").and_then(Value::as_str).unwrap_or("singleProperty");
    let members: &[&str] = match kind {
        "singleProperty" => &["name", "kind", "target", "property", "index", "path"],
        "transform" => &["name", "kind", "target", "channel", "axis", "space"],
        "bendAngle" => &["name", "kind", "target"],
        "axisDistance" => &["name", "kind", "a", "b", "axis"],
        "distance" | "rotationDifference" => &["name", "kind", "a", "b"],
        other => {
            return Err(bad(format!(
                "a variable's `kind` got `{other}`: it is one of singleProperty, transform, distance, axisDistance, rotationDifference, bendAngle"
            )));
        }
    };
    if let Some(other) = item.as_object().and_then(|fields| fields.keys().find(|member| !members.contains(&member.as_str()))) {
        return Err(bad(format!("a {kind} variable has no member `{other}`: its members are {}", members.join(", "))));
    }
    let source = match kind {
        "singleProperty" => {
            let property = property_of(item.get("property").and_then(Value::as_str).unwrap_or("location"))?;
            let path = item.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
            let target = match item.get("target").filter(|value| !value.is_null()) {
                None => None,
                Some(value) if property.on_material() => Some(crate::commands::material_ref_value(&doc.scene, value)?),
                Some(value) => Some(params::resolve(&doc.scene, value)?),
            };
            let index = item.get("index").and_then(Value::as_u64).unwrap_or(0).min(3) as u8;
            Source::SingleProperty { target, property, index, path }
        }
        "axisDistance" => {
            let axis = match item.get("axis") {
                None => 0,
                Some(value) => value.as_u64().filter(|axis| *axis <= 2).ok_or_else(|| bad("axisDistance needs axis 0 (X), 1 (Y) or 2 (Z)"))? as u8,
            };
            Source::AxisDistance { a: target_from(doc, item, "a")?, b: target_from(doc, item, "b")?, axis }
        }
        "bendAngle" => {
            let target = target_from(doc, item, "target")?;
            if let Some(target) = &target {
                let child = target.bone.as_deref().and_then(|name| kition_scene_model::armature::armature_of(&doc.scene, target.object)?.bone(name));
                if child.and_then(|bone| bone.parent.as_ref()).is_none() {
                    return Err(bad("bendAngle needs a bone with a parent"));
                }
            }
            Source::BendAngle { target }
        }
        "transform" => {
            let channel = match item.get("channel").and_then(Value::as_str).unwrap_or("location") {
                "location" => TransformChannel::Location,
                "rotation" => TransformChannel::Rotation,
                "scale" => TransformChannel::Scale,
                other => return Err(bad(format!("a variable's `channel` got `{other}`: it is one of location, rotation, scale"))),
            };
            let axis = match item.get("axis") {
                None | Some(Value::Null) => 0,
                Some(value) => value
                    .as_u64()
                    .filter(|axis| *axis < 3 || (*axis == 3 && channel == TransformChannel::Scale))
                    .and_then(|axis| u8::try_from(axis).ok())
                    .ok_or_else(|| bad(format!("a variable's `axis` got {value}: it is 0 (x), 1 (y), 2 (z), or 3 (the average) for scale")))?,
            };
            let space = match item.get("space").and_then(Value::as_str).unwrap_or("world") {
                "world" => VariableSpace::World,
                "transform" => VariableSpace::Transform,
                "local" => VariableSpace::Local,
                other => return Err(bad(format!("a variable's `space` got `{other}`: it is one of world, transform, local"))),
            };
            Source::Transform { target: target_from(doc, item, "target")?, channel, axis, space }
        }
        _ => {
            let (a, b) = (target_from(doc, item, "a")?, target_from(doc, item, "b")?);
            if kind == "distance" { Source::Distance { a, b } } else { Source::RotationDifference { a, b } }
        }
    };
    Ok(Variable { name, source })
}

/// Applies `kind`, `expression`, and `variables` from `params` to a driver.
fn configure(doc: &SceneDocument, driver: &mut Driver, params: &Value) -> Result<(), String> {
    if let Some(kind) = params::string(params, "kind")? {
        driver.kind = match kind {
            "average" => DriverKind::Average,
            "sum" => DriverKind::Sum,
            "min" => DriverKind::Min,
            "max" => DriverKind::Max,
            "scripted" => DriverKind::Scripted,
            other => return Err(bad(format!("unknown driver kind {other}"))),
        };
    }
    if let Some(expression) = params::string(params, "expression")? {
        driver.expression = expression.to_string();
    }
    if let Some(value) = params.get("variables").filter(|value| !value.is_null()) {
        let items = value.as_array().ok_or_else(|| bad("`variables` is a list"))?;
        driver.variables = items.iter().map(|item| variable_from(doc, item)).collect::<Result<_, _>>()?;
    }
    driver.check().map_err(|error| error.to_string())
}

fn keying_ref(scene: &Scene, name: &str) -> Result<KeyingSetRef, String> {
    if let Some(builtin) = BuiltinKeyingSet::ALL.iter().find(|builtin| builtin.name() == name) {
        return Ok(KeyingSetRef::Builtin(*builtin));
    }
    if scene.animation.keying_sets.sets.iter().any(|set| set.name == name) {
        return Ok(KeyingSetRef::Custom(name.to_string()));
    }
    Err(format!("not-found: no keying set {name}"))
}

/// The scene's own keying set `params` names, or the active one.
fn own_set(scene: &Scene, params: &Value) -> Result<String, String> {
    match params::string(params, "name")? {
        Some(name) if scene.animation.keying_sets.sets.iter().any(|set| set.name == name) => Ok(name.to_string()),
        Some(name) => Err(format!("not-found: no keying set {name} of the scene's own")),
        None => match &scene.animation.keying_sets.active {
            Some(KeyingSetRef::Custom(name)) => Ok(name.clone()),
            _ => Err("not-allowed: name a keying set of the scene's own (or make one active)".into()),
        },
    }
}

fn selection(doc: &SceneDocument, params: &Value) -> Result<Vec<Id>, String> {
    match params::objects(&doc.scene, params, "objects")? {
        Some(ids) => Ok(ids),
        None if !doc.session.editor.selected.is_empty() => Ok(doc.session.editor.selected.clone()),
        None => Err("not-allowed: select an object first, or name `objects`".into()),
    }
}

fn unique(base: &str, taken: impl Fn(&str) -> bool) -> String {
    kition_scene_model::scene::unique_name(base, taken)
}

/// On entry and exit, tweak mode skips the action channels a driver owns. Changing
/// that set in between would erase skipped keys or bring back keys just cleared.
/// Check all components before touching any of them, including existing drivers.
fn check_tweak_drivers(scene: &Scene, channels: &[(Id, Property, u8, String)], adding: bool) -> Result<(), String> {
    for (target, property, index, path) in channels {
        if property.on_material() || *property == Property::ShapeKey {
            continue;
        }
        let Some(tweak) = scene.object(*target).ok().and_then(|object| object.nla.tweak.as_ref()) else { continue };
        let matches = |channel: &ActionChannel| channel.property == *property && channel.index == *index && channel.path == *path;
        if adding && tweak.stash.iter().any(matches) {
            return Err(bad(format!("Leave tweak mode and clear the {} keyframes before adding a driver", property.name())));
        }
        // The object has keys of its own put aside there: the driver was laid over them while the
        // strip was tweaked, and neither can leave before the other. It comes off here.
        if !adding && tweak.stash.iter().any(matches) {
            continue;
        }
        let driven = scene.driver_of(*target, *property, *index, path).is_some();
        if driven != adding && scene.animation.action(&tweak.action).is_some_and(|action| action.channels.iter().any(matches)) {
            return Err(format!("not-allowed: leave tweak mode first to keep the {} keyframes in {}", property.name(), tweak.action));
        }
    }
    Ok(())
}

fn run(doc: &mut SceneDocument, command: &str, params: &Value) -> Result<Value, String> {
    match command {
        "driver.add" | "driver.set" => {
            let channels = driven(doc, params)?;
            if command == "driver.add" {
                check_tweak_drivers(&doc.scene, &channels, true)?;
            }
            for (target, property, index, path) in &channels {
                let existing = doc.scene.animation.channels.iter().position(|channel| {
                    channel.target == *target && channel.property == *property && channel.index == *index && channel.path == *path
                });
                let mut driver = match existing.and_then(|slot| doc.scene.animation.channels.get(slot)) {
                    Some(channel) if channel.driver.is_none() => {
                        return Err(bad(format!("{} has keyframes; clear them before driving it", property.name())));
                    }
                    Some(channel) => channel.driver.clone().unwrap_or_default(),
                    None if command == "driver.set" => return Err(format!("not-found: no driver on {}", property.name())),
                    // A new driver has a variable `var` to fill in, unless the command gives its
                    // own expression without one.
                    None => {
                        let expression = params::string(params, "expression")?.unwrap_or("var");
                        let wants_var = kition_scene_model::expression::parse(expression)
                            .map(|parsed| parsed.names())
                            .unwrap_or_default()
                            .iter()
                            .any(|name| name == "var");
                        Driver {
                            variables: if wants_var {
                                vec![Variable {
                                    name: "var".into(),
                                    source: Source::SingleProperty { target: None, property: Property::Location, index: 0, path: String::new() },
                                }]
                            } else {
                                Vec::new()
                            },
                            ..Driver::default()
                        }
                    }
                };
                if params::boolean(params, "additive")?.unwrap_or(false) {
                    if command != "driver.set" || driver.kind != DriverKind::Scripted || params.get("kind").is_some() {
                        return Err(bad("additive requires driver.set on a scripted driver without a change of kind"));
                    }
                    let extra = params::string(params, "expression")?.ok_or_else(|| bad("give the expression to add"))?;
                    driver.expression = format!("({})+({extra})", driver.expression);
                    if let Some(value) = params.get("variables") {
                        for item in value.as_array().ok_or_else(|| bad("variables must be a list"))? {
                            driver.variables.push(variable_from(doc, item)?);
                        }
                    }
                    driver.check().map_err(|e| bad(e.to_string()))?;
                    for name in kition_scene_model::expression::parse(extra).map_err(bad)?.names() {
                        if !matches!(name.as_str(), "pi" | "e" | "True" | "False" | "frame")
                            && !driver.variables.iter().any(|variable| variable.name == name)
                        {
                            return Err(bad(format!("unknown variable {name} in the added expression")));
                        }
                    }
                } else {
                    configure(doc, &mut driver, params)?;
                }

                match existing.and_then(|slot| doc.scene.animation.channels.get_mut(slot)) {
                    Some(channel) => channel.driver = Some(driver),
                    None => doc.scene.animation.channels.push(Channel {
                        target: *target,
                        property: *property,
                        index: *index,
                        path: path.clone(),
                        keys: Vec::new(),
                        driver: Some(driver),
                        modifiers: Vec::new(),
                    }),
                }
            }
            let frame = doc.scene.animation.timeline.frame as f32;
            doc.scene.apply_drivers(frame);
            Ok(json!({ "drivers": channels.len() }))
        }
        "driver.remove" => {
            let channels = driven(doc, params)?;
            check_tweak_drivers(&doc.scene, &channels, false)?;
            let channels: Vec<_> = channels
                .into_iter()
                .filter(|(target, property, index, path)| doc.scene.driver_of(*target, *property, *index, path).is_some())
                .collect();
            let before = doc.scene.animation.channels.len();
            doc.scene.animation.channels.retain(|channel| {
                channel.driver.is_none()
                    || !channels.iter().any(|(target, property, index, path)| {
                        channel.target == *target && channel.property == *property && channel.index == *index && channel.path == *path
                    })
            });
            let removed = before - doc.scene.animation.channels.len();
            if removed == 0 {
                return Err("not-allowed: nothing there is driven".into());
            }
            for (target, property, index, path) in &channels {
                doc.scene.nla_retake_channel(*target, *property, *index, path);
            }
            Ok(json!({ "removed": removed }))
        }
        "keyingSet.new" => {
            let base = params::string(params, "name")?.unwrap_or("Keying Set");
            let sets = &doc.scene.animation.keying_sets.sets;
            let name =
                unique(base, |name| sets.iter().any(|set| set.name == name) || BuiltinKeyingSet::ALL.iter().any(|builtin| builtin.name() == name));
            doc.scene.animation.keying_sets.sets.push(KeyingSet { name: name.clone(), paths: Vec::new() });
            doc.scene.animation.keying_sets.active = Some(KeyingSetRef::Custom(name.clone()));
            Ok(json!({ "name": name }))
        }
        "keyingSet.remove" => {
            let name = own_set(&doc.scene, params)?;
            let sets = &mut doc.scene.animation.keying_sets;
            sets.sets.retain(|set| set.name != name);
            if sets.active == Some(KeyingSetRef::Custom(name.clone())) {
                sets.active = None;
            }
            Ok(json!({ "removed": name }))
        }
        "keyingSet.addPaths" => {
            let name = own_set(&doc.scene, params)?;
            let objects = selection(doc, params)?;
            let bones: Option<Vec<String>> = match params.get("bones").filter(|value| !value.is_null()) {
                Some(Value::Array(items)) => Some(
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_string).ok_or_else(|| bad("bones are named by strings")))
                        .collect::<Result<_, _>>()?,
                ),
                Some(_) => return Err(bad("`bones` is a list of names")),
                None => None,
            };
            let properties: Vec<Property> = match params.get("properties").filter(|value| !value.is_null()) {
                Some(Value::Array(items)) => items.iter().map(|item| property_of(item.as_str().unwrap_or_default())).collect::<Result<_, _>>()?,
                Some(_) => return Err(bad("`properties` is a list")),
                None if bones.is_some() => vec![Property::BoneLocation, Property::BoneRotation, Property::BoneScale],
                None => vec![Property::Location, Property::Rotation, Property::Scale],
            };
            let mut added = Vec::new();
            for object in &objects {
                match &bones {
                    Some(names) => {
                        for bone in names {
                            for property in properties.iter().filter(|property| property.named() && **property != Property::ShapeKey) {
                                added.push(KeyingPath { target: *object, property: *property, path: bone.clone() });
                            }
                        }
                    }
                    None => {
                        for property in &properties {
                            let target = if property.on_material() {
                                doc.scene.object(*object).ok().and_then(|object| object.material).ok_or_else(|| bad("an object has no material"))?
                            } else {
                                *object
                            };
                            added.push(KeyingPath { target, property: *property, path: String::new() });
                        }
                    }
                }
            }
            let set = doc.scene.animation.keying_sets.sets.iter_mut().find(|set| set.name == name).ok_or("not-found: the keying set")?;
            let mut count = 0;
            for path in added {
                if !set.paths.contains(&path) {
                    set.paths.push(path);
                    count += 1;
                }
            }
            Ok(json!({ "name": name, "added": count }))
        }
        "keyingSet.removePath" => {
            let name = own_set(&doc.scene, params)?;
            let index = params::integer(params, "index")?.ok_or_else(|| bad("`index` is required"))? as usize;
            let set = doc.scene.animation.keying_sets.sets.iter_mut().find(|set| set.name == name).ok_or("not-found: the keying set")?;
            if index >= set.paths.len() {
                return Err(format!("not-found: the keying set has no path {index}"));
            }
            set.paths.remove(index);
            Ok(json!({ "name": name, "paths": set.paths.len() }))
        }
        "keyingSet.setActive" => {
            let active = match params.get("name") {
                None | Some(Value::Null) => None,
                Some(Value::String(name)) => Some(keying_ref(&doc.scene, name)?),
                Some(_) => return Err(bad("`name` is a keying set's name or null")),
            };
            doc.scene.animation.keying_sets.active = active;
            Ok(json!({ "active": params.get("name").cloned().unwrap_or(Value::Null) }))
        }
        "action.new" => {
            let base = params::string(params, "name")?.unwrap_or("Action");
            let name = unique(base, |name| doc.scene.animation.actions.iter().any(|action| action.name == name));
            let mut channels = Vec::new();
            if let Some(value) = params.get("object").filter(|value| !value.is_null()) {
                let object = params::resolve(&doc.scene, value)?;
                channels = doc
                    .scene
                    .animation
                    .channels
                    .iter()
                    .filter(|channel| {
                        channel.target == object && channel.driver.is_none() && !channel.keys.is_empty() && channel.property != Property::ShapeKey
                    })
                    .map(|channel| ActionChannel {
                        property: channel.property,
                        index: channel.index,
                        path: channel.path.clone(),
                        keys: channel.keys.clone(),
                        modifiers: channel.modifiers.clone(),
                    })
                    .collect();
                if channels.is_empty() {
                    return Err("not-allowed: the object has no keys to take".into());
                }
            }
            let count = channels.len();
            doc.scene.animation.actions.push(Action { name: name.clone(), channels });
            Ok(json!({ "name": name, "channels": count }))
        }
        "action.assign" => {
            let name = params::string(params, "action")?.ok_or_else(|| bad("`action` is required"))?;
            let action = doc.scene.animation.action(name).cloned().ok_or_else(|| format!("not-found: no action {name}"))?;
            let objects = selection(doc, params)?;
            if objects.iter().any(|object| doc.scene.tweaked_strip(*object).is_some()) {
                return Err("not-allowed: leave tweak mode first".into());
            }
            let mut keyed = 0;
            // Shape key keys are replaced only by an action that keys shape keys.
            let shapes = action.channels.iter().any(|channel| channel.property == Property::ShapeKey);
            for object in objects {
                let armature = kition_scene_model::armature::armature_of(&doc.scene, object).cloned();
                // The object's own keys go; the action's take their place.
                doc.scene
                    .animation
                    .channels
                    .retain(|channel| channel.driver.is_some() || channel.target != object || (channel.property == Property::ShapeKey && !shapes));
                for channel in &action.channels {
                    let fits = match channel.property {
                        Property::BoneLocation | Property::BoneRotation | Property::BoneScale => {
                            armature.as_ref().is_some_and(|armature| armature.bone(&channel.path).is_some())
                        }
                        Property::ShapeKey => {
                            kition_scene_model::animation::read_at(&doc.scene, object, Property::ShapeKey, 0, &channel.path).is_some()
                        }
                        property => kition_scene_model::animation::read_at(&doc.scene, object, property, channel.index, "").is_some(),
                    };
                    if !fits || doc.scene.driver_of(object, channel.property, channel.index, &channel.path).is_some() {
                        continue;
                    }
                    doc.scene.animation.channels.push(Channel {
                        target: object,
                        property: channel.property,
                        index: channel.index,
                        path: channel.path.clone(),
                        keys: channel.keys.clone(),
                        driver: None,
                        modifiers: channel.modifiers.clone(),
                    });
                    keyed += 1;
                }
            }
            let frame = doc.scene.animation.timeline.frame as f32;
            doc.scene.go_to_frame(frame);
            Ok(json!({ "action": name, "channels": keyed }))
        }
        "action.remove" | "action.rename" => {
            let name = params::string(params, "name")?.ok_or_else(|| bad("`name` is required"))?.to_string();
            if doc.scene.animation.action(&name).is_none() {
                return Err(format!("not-found: no action {name}"));
            }
            let to = if command == "action.rename" {
                let to = params::string(params, "to")?.ok_or_else(|| bad("`to` is required"))?.trim().to_string();
                if to.is_empty() || doc.scene.animation.actions.iter().any(|action| action.name == to) {
                    return Err(bad(format!("an action is already called {to}, or the name is empty")));
                }
                Some(to)
            } else {
                None
            };
            match &to {
                Some(to) => {
                    if let Some(action) = doc.scene.animation.actions.iter_mut().find(|action| action.name == name) {
                        action.name = to.clone();
                    }
                }
                None => doc.scene.animation.actions.retain(|action| action.name != name),
            }
            // Strips follow the rename, or go with a removed action.
            doc.scene.nla_follow_action(&name, to.as_deref());
            // Action constraints follow the rename, or let go of a removed action.
            for object in &mut doc.scene.objects {
                let mut stacks: Vec<&mut Vec<kition_scene_model::Constraint>> = vec![&mut object.constraints];
                if let ObjectData::Armature(armature) = &mut object.data {
                    stacks.extend(armature.bones.iter_mut().map(|bone| &mut bone.constraints));
                }
                for stack in stacks {
                    for constraint in stack.iter_mut() {
                        if let ConstraintKind::Action { action: Some(played), .. } = &mut constraint.kind
                            && *played == name
                        {
                            match &to {
                                Some(to) => *played = to.clone(),
                                None => constraint.kind = clear_action(&constraint.kind),
                            }
                        }
                    }
                }
            }
            Ok(json!({ "name": to.unwrap_or(name) }))
        }
        other => Err(format!("unknown-command: {other}")),
    }
}

fn clear_action(kind: &ConstraintKind) -> ConstraintKind {
    let mut kind = kind.clone();
    if let ConstraintKind::Action { action, .. } = &mut kind {
        *action = None;
    }
    kind
}

/// The keying set `animation.insertKey` or `pose.insertKey` uses: the one named, or with no
/// properties given the active one.
pub fn keying_set_for(doc: &SceneDocument, params: &Value) -> Result<Option<KeyingSetRef>, String> {
    if let Some(name) = params::string(params, "keyingSet")? {
        return keying_ref(&doc.scene, name).map(Some);
    }
    if params.get("properties").is_some_and(|value| !value.is_null()) {
        return Ok(None);
    }
    Ok(doc.scene.animation.keying_sets.active.clone())
}

fn keying_name(set: &KeyingSetRef) -> String {
    match set {
        KeyingSetRef::Builtin(builtin) => builtin.name().to_string(),
        KeyingSetRef::Custom(name) => name.clone(),
    }
}

/// A variable as stored, which driver.add and driver.set take back as it is.
fn variable_json(variable: &Variable) -> Value {
    serde_json::to_value(variable).unwrap_or(Value::Null)
}

/// Drivers on the animation channels, actions, and keying sets in `inspect()`.
pub fn extend_inspect(doc: &SceneDocument, inspected: &mut Value) {
    let scene = &doc.scene;
    let frame = scene.animation.timeline.frame as f32;
    let drivers: Vec<Value> = scene
        .animation
        .channels
        .iter()
        .filter_map(|channel| {
            let driver = channel.driver.as_ref()?;
            let kind = match driver.kind {
                DriverKind::Average => "average",
                DriverKind::Sum => "sum",
                DriverKind::Min => "min",
                DriverKind::Max => "max",
                DriverKind::Scripted => "scripted",
            };
            // A driver without keys reads out the value it writes (degrees on a rotation
            // channel); a mapped driver the value its keys map (the evaluation domain's).
            let read = driver.evaluate(scene, frame).and_then(|value| {
                let written = kition_scene_model::drivers::driven_value(channel, value)?;
                Ok(if channel.keys.is_empty() { written } else { value })
            });
            let (value, error) = match read {
                Ok(value) => (json!(crate::short(value)), Value::Null),
                Err(error) => (Value::Null, json!(error)),
            };
            let owner = if channel.property.on_material() { "material" } else { "object" };
            let mut entry = json!({
                "property": channel.property.name(),
                "index": channel.index,
                "kind": kind,
                "expression": driver.expression,
                "variables": driver.variables.iter().map(variable_json).collect::<Vec<_>>(),
                "value": value,
                "error": error,
                "mapped": !channel.keys.is_empty(),
            });
            if let Some(fields) = entry.as_object_mut() {
                // A driver that evaluates has no `error`, one that fails no `value`.
                fields.retain(|_, member| !member.is_null());
                fields.insert(owner.into(), json!(channel.target));
                if !channel.path.is_empty() {
                    fields.insert("path".into(), json!(channel.path));
                }
            }
            Some(entry)
        })
        .collect();
    let actions: Vec<Value> = scene
        .animation
        .actions
        .iter()
        .map(|action| {
            let mut properties: Vec<&str> = action.channels.iter().map(|channel| channel.property.name()).collect();
            properties.dedup();
            let range = action.range().map(|(start, end)| json!([start, end])).unwrap_or(Value::Null);
            json!({ "name": action.name, "channels": action.channels.len(), "properties": properties, "range": range })
        })
        .collect();
    let sets: Vec<Value> = scene
        .animation
        .keying_sets
        .sets
        .iter()
        .map(|set| {
            let paths: Vec<Value> = set
                .paths
                .iter()
                .map(|path| {
                    let name = scene
                        .object(path.target)
                        .map(|object| object.name.clone())
                        .or_else(|_| scene.material(path.target).map(|material| material.name.clone()))
                        .unwrap_or_default();
                    json!({ "target": path.target, "name": name, "property": path.property.name(), "path": path.path })
                })
                .collect();
            json!({ "name": set.name, "paths": paths })
        })
        .collect();
    let Some(animation) = inspected.get_mut("animation").and_then(Value::as_object_mut) else { return };
    animation.insert("drivers".into(), json!(drivers));
    animation.insert("actions".into(), json!(actions));
    animation.insert(
        "keyingSets".into(),
        json!({
            "sets": sets,
            "active": scene.animation.keying_sets.active.as_ref().map(keying_name),
            "builtins": BuiltinKeyingSet::ALL.iter().map(|builtin| builtin.name()).collect::<Vec<_>>(),
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_schema_is_well_formed() {
        for spec in SPECS {
            kition_kit::schema::validate(&(spec.schema)()).unwrap_or_else(|error| panic!("{}: {error}", spec.id));
        }
    }
}
