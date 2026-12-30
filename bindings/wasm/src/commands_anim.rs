//! Animation commands: keyframes (insert, delete, clear, interpolation), the current frame and
//! frame range, jumping between keys, and rendering a frame range. Rotations are keyed and
//! shown in degrees.
//!
//! Objects hold their values at the current frame. Changing the frame writes every animated
//! value; editing an animated value without keying it lasts until the frame changes. Changing the frame is not an undo step and does not dirty the file.

use std::io::Write as _;

use kition_kit::KitCommand;
use kition_scene_model::{Id, Interpolation, Property, Scene, motion};
use serde_json::{Value, json};

use crate::params::{self, bad, schema as s};
use crate::{Mode, SceneDocument};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Always,
    /// Object mode with objects to act on (selected, or named).
    Objects,
    ObjectMode,
    Camera,
}

struct Spec {
    id: &'static str,
    title: &'static str,
    menu: &'static [&'static str],
    shortcut: Option<&'static str>,
    mutates: bool,
    needs: Needs,
    schema: fn() -> Value,
}

fn targets() -> Vec<(&'static str, Value)> {
    vec![
        ("objects", s::objects("The objects; the selection when left out")),
        (
            "properties",
            json!({ "type": "array", "items": { "type": "string", "enum": ["location", "rotation", "scale", "hidden", "power", "color", "lens", "baseColor"] }, "description": "What to key: location, rotation, scale, hidden; power and color of a light; lens of a camera; baseColor of the object's material (location, rotation, and scale when left out)" }),
        ),
        ("frame", s::quantity("The frame; the current frame when left out", "frame")),
        ("keyingSet", s::string("insertKey: key what this keying set names instead (the active one is used when no properties are given)")),
    ]
}

const ANIMATION: &[&str] = &["Object", "Animation"];

fn motion_fields() -> Vec<(&'static str, Value)> {
    vec![
        ("start", s::required(s::integer_quantity("First whole frame, inclusive", "frame"))),
        ("end", s::required(s::integer_quantity("Last whole frame, inclusive", "frame"))),
    ]
}

static SPECS: &[Spec] = &[
    Spec {
        id: "animation.inspectMotion",
        title: "Inspect Motion",
        menu: &[],
        shortcut: None,
        mutates: false,
        needs: Needs::ObjectMode,
        schema: || {
            let mut fields = motion_fields();
            fields.extend([
            ("object",s::required(s::object("Animated mesh, with the same topology at every sample"))),
            ("objects",s::objects("Obstacle meshes. Bounds extend down to the floor")),
            ("samples",s::integer("Samples per frame interval, 1 to 16 (1), plus the end frame")),
            ("floor",s::quantity("Floor Z in world coordinates (0)","m")),
            ("threshold",s::quantity("Maximum absolute gap at contact (0.00001)","m")),
            ("groups",json!({"type":"array","description":"Up to 16 contact regions selected by positive expressions over basis coordinates in metres",
             "items":{"type":"object","additionalProperties":false,"properties":{"name":s::string("Region label"),"expression":s::string("Contact region, using x, y, z"),"center":s::string("Subset for centroid tracking (default whole region)")}}}))
        ]);
            s::of(fields)
        },
    },
    Spec {
        id: "animation.insertKey",
        title: "Insert Keyframe",
        menu: ANIMATION,
        shortcut: Some("I"),
        mutates: true,
        needs: Needs::Objects,
        schema: || {
            let mut fields = targets();
            fields.push(("mesh", s::object("Optional skinned mesh to plant by its contact region instead of the control origin")));
            fields.push(("root", s::object("Optional unparented root in objects to align on one translation axis for a range blend")));
            fields.push(("range",json!({"type":"object","additionalProperties":false,"description":"Bake whole frames from start through end. Use contact or supply actionStart for a blend. Omit properties and keyingSet.",
              "properties":{
                "start":s::integer_quantity("First destination frame","frame"),
                "end":s::integer_quantity("Last destination frame","frame"),
                "contact":s::boolean("Hold one object or IK target at its world position on frame (default start)"),
                "expression":s::string("With mesh, positive region over basis x, y, z. Hold its lowest Z at the anchor height"),
                "center":s::string("With mesh, positive subset for horizontal centroid (whole region by default)"),
                "threshold":s::quantity("With mesh, maximum residual error at each whole frame (default 0.00001)","m"),
                "actionStart":s::quantity("Source frame matching the event at frame","frame"),
                "scale":s::number("Source frames per frame before the event (1). After the event playback is 1:1"),
                "interpolation":s::choice("Transition weight, smooth cubic (bezier) or constant rate (linear)",&["bezier","linear"]),
                "blendIn":s::quantity("Rise to full influence over this many frames from start (0)","frame"),
                "axis":s::integer("Root axis to match, X 0, Y 1 (default), Z 2"),
                "follow":s::boolean("Extend the active camera in objects after its last key by following the root on this axis")
              }})));
            s::of(fields)
        },
    },
    Spec {
        id: "animation.deleteKey",
        title: "Delete Keyframe",
        menu: ANIMATION,
        shortcut: Some("Alt+I"),
        mutates: true,
        needs: Needs::Objects,
        schema: || s::of(targets()),
    },
    Spec {
        id: "animation.clear",
        title: "Clear Keyframes",
        menu: ANIMATION,
        shortcut: Some("Shift+Alt+I"),
        mutates: true,
        needs: Needs::Objects,
        schema: || {
            s::of(vec![
                ("objects", s::objects("The objects; the selection when left out")),
                (
                    "properties",
                    json!({ "type": "array", "items": { "type": "string" }, "description": "Only these properties (every animated one when left out)" }),
                ),
            ])
        },
    },
    Spec {
        id: "animation.setInterpolation",
        title: "Interpolation",
        menu: ANIMATION,
        shortcut: None,
        mutates: true,
        needs: Needs::Objects,
        schema: || {
            let mut fields = targets();
            fields.push(("interpolation", s::required(s::choice("How the curve runs from a key to the next", &["bezier", "linear", "constant"]))));
            if let Some((_, frame)) = fields.iter_mut().find(|(key, _)| *key == "frame") {
                *frame = s::number("Only the keys on this frame (every key when left out)");
            }
            s::of(fields)
        },
    },
    Spec {
        id: "frame.set",
        title: "Go to Frame",
        menu: &[],
        shortcut: None,
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![("frame", s::required(s::number("The frame")))]),
    },
    Spec {
        id: "frame.next",
        title: "Next Frame",
        menu: &["View", "Frame"],
        shortcut: Some("ArrowRight"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "frame.previous",
        title: "Previous Frame",
        menu: &["View", "Frame"],
        shortcut: Some("ArrowLeft"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "frame.start",
        title: "Jump to Start",
        menu: &["View", "Frame"],
        shortcut: Some("Shift+ArrowLeft"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "frame.end",
        title: "Jump to End",
        menu: &["View", "Frame"],
        shortcut: Some("Shift+ArrowRight"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "animation.nextKey",
        title: "Jump to Next Keyframe",
        menu: &["View", "Frame"],
        shortcut: Some("ArrowUp"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "animation.previousKey",
        title: "Jump to Previous Keyframe",
        menu: &["View", "Frame"],
        shortcut: Some("ArrowDown"),
        mutates: false,
        needs: Needs::Always,
        schema: || s::of(vec![]),
    },
    Spec {
        id: "frame.range",
        title: "Frame Range",
        menu: &["Render"],
        shortcut: None,
        mutates: true,
        needs: Needs::Always,
        schema: || {
            s::of(vec![
                ("start", s::integer_quantity("The first frame", "frame")),
                ("end", s::integer_quantity("The last frame", "frame")),
                ("fps", s::number("Frames per second")),
                (
                    "scale",
                    s::number(
                        "With objects, stretch their active keys and scripted time around start. 0.5 doubles speed. Set end explicitly. Seeks to start",
                    ),
                ),
                ("objects", s::objects("Objects to retime with scale. Include all controls and cameras that should stay synchronized")),
            ])
        },
    },
    Spec {
        id: "render.animation",
        title: "Render Animation",
        menu: &["Render"],
        shortcut: Some("Cmd+F12"),
        mutates: false,
        needs: Needs::Camera,
        schema: || {
            s::of(vec![
                ("format", s::choice("A ZIP of PNGs (default) or an MP4 movie at the scene rate", &["zip", "mp4"])),
                (
                    "workers",
                    s::integer(
                        "Number of render threads for MP4 export, 1 to 8 natively (one a processor core, at most 4 where a GPU draws), 1 on the web (1)",
                    ),
                ),
                ("quality", s::integer("MP4 quantizer, 0 to 51, lower is finer (18)")),
                ("scale", s::number("Render size multiplier, above zero up to 1 (1)")),
                ("audio", crate::movie::audio_schema()),
                ("start", s::integer_quantity("The first frame (the range's start when left out)", "frame")),
                ("end", s::integer_quantity("The last frame (the range's end when left out)", "frame")),
                ("step", s::integer_quantity("Render every nth frame (1)", "frame")),
                ("samples", s::integer("Samples per pixel side, 1 to 4 (1)")),
            ])
        },
    },
];

fn spec_of(id: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.id == id)
}

fn enabled(doc: &SceneDocument, needs: Needs) -> bool {
    let object_mode = doc.session.mode == Mode::Object && doc.session.rig.is_none();
    match needs {
        Needs::Always => true,
        Needs::Objects => object_mode && !doc.session.editor.selected.is_empty(),
        Needs::ObjectMode => object_mode,
        Needs::Camera => doc.scene.camera.is_some(),
    }
}

/// The animation commands, with whether each can run now.
pub fn catalogue(doc: &SceneDocument) -> Vec<KitCommand> {
    SPECS
        .iter()
        .map(|spec| KitCommand {
            id: spec.id.into(),
            title: spec.title.into(),
            menu: (!spec.menu.is_empty()).then(|| spec.menu.iter().map(|part| (*part).to_string()).collect()),
            shortcut: spec.shortcut.map(Into::into),
            params: None,
            schema: Some((spec.schema)()),
            mutates: spec.mutates,
            enabled: enabled(doc, spec.needs),
            ..Default::default()
        })
        .collect()
}

/// The animation commands that cannot run now.
pub fn disabled(doc: &SceneDocument) -> Vec<String> {
    SPECS.iter().filter(|spec| !enabled(doc, spec.needs)).map(|spec| spec.id.to_string()).collect()
}

/// Runs an animation command, or answers `None` when `command` is not one.
pub fn execute(doc: &mut SceneDocument, command: &str, params: &Value) -> Option<Result<Value, String>> {
    let spec = spec_of(command)?;
    if !params.is_object() && !params.is_null() {
        return Some(Err(bad("the parameters must be an object")));
    }
    // Objects named by the command count as the ones to act on.
    let named = params.get("objects").is_some_and(|value| !value.is_null());
    let allowed = enabled(doc, spec.needs) || (spec.needs == Needs::Objects && named && enabled(doc, Needs::ObjectMode));
    if !allowed {
        return Some(Err(format!("not-allowed: {} cannot run now", spec.title)));
    }
    if !spec.mutates {
        return Some(run_view(doc, command, params));
    }
    let before = doc.step(spec.title);
    let session = doc.session.clone();
    Some(match run_change(doc, command, params) {
        Ok(value) => {
            doc.tidy_session();
            if let Err(error) = doc.scene.validate() {
                doc.restore(before);
                doc.session = session;
                return Some(Err(format!("failed: the change would break the scene ({error})")));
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

fn frame_param(doc: &SceneDocument, params: &Value) -> Result<f32, String> {
    Ok(params::number(params, "frame")?.unwrap_or(doc.scene.animation.timeline.frame as f32))
}

fn properties(params: &Value, fallback: &[Property]) -> Result<Vec<Property>, String> {
    match params.get("properties").filter(|value| !value.is_null()) {
        None => Ok(fallback.to_vec()),
        Some(Value::Array(items)) => {
            items.iter().map(|item| item.as_str().and_then(Property::parse).ok_or_else(|| bad(format!("unknown property {item}")))).collect()
        }
        Some(Value::String(name)) => Property::parse(name).map(|property| vec![property]).ok_or_else(|| bad(format!("unknown property {name}"))),
        Some(_) => Err(bad("`properties` is a list of property names")),
    }
}

fn objects(doc: &SceneDocument, params: &Value) -> Result<Vec<Id>, String> {
    match params::objects(&doc.scene, params, "objects")? {
        Some(ids) => Ok(ids),
        None if !doc.session.editor.selected.is_empty() => Ok(doc.session.editor.selected.clone()),
        None => Err("not-allowed: select an object first, or name `objects`".into()),
    }
}

/// The id a property of an object is keyed on: the object, or its material.
fn target_of(scene: &Scene, object: Id, property: Property) -> Result<Id, String> {
    if property.on_material() {
        return scene.object(object).map_err(|error| error.to_string())?.material.ok_or_else(|| bad("the object has no material to key"));
    }
    Ok(object)
}

/// An agent addresses a material directly, even before any object wears it. The
/// editor addresses the material through its objects, as it does when inserting.
fn removal_targets(doc: &SceneDocument, params: &Value, properties: &[Property]) -> Result<Vec<(Id, Property)>, String> {
    if properties == [Property::BaseColor]
        && let Some([value]) = params.get("objects").and_then(Value::as_array).map(Vec::as_slice)
        && let Some(id) = value.as_u64().and_then(|id| Id::try_from(id).ok())
        && doc.scene.material(id).is_ok()
    {
        return Ok(vec![(id, Property::BaseColor)]);
    }
    let mut targets = Vec::new();
    for object in objects(doc, params)? {
        for property in properties {
            if let Ok(target) = target_of(&doc.scene, object, *property) {
                targets.push((target, *property));
            }
        }
    }
    Ok(targets)
}

const TRANSFORM: &[Property] = &[Property::Location, Property::Rotation, Property::Scale];

fn whole(params: &Value, key: &str) -> Result<i32, String> {
    let f = params::need_number(params, key)?;
    if f.fract() != 0. || f.abs() > kition_scene_model::animation::MAX_FRAME as f32 {
        return Err(bad(format!("{key} needs a whole frame in range")));
    }
    Ok(f as i32)
}

fn motion_object(doc: &SceneDocument, params: &Value) -> Result<Id, String> {
    params::resolve(&doc.scene, params.get("object").ok_or_else(|| bad("object is required"))?)
}

fn inspect_motion(doc: &SceneDocument, params: &Value) -> Result<Value, String> {
    use motion::surface::{Contact, Sampling};
    let id = motion_object(doc, params)?;
    let points = &doc.scene.object(id).ok().and_then(|o| o.mesh()).ok_or_else(|| bad("choose a mesh"))?.positions;
    let mut contacts = Vec::new();
    if let Some(groups) = params.get("groups") {
        let entries = groups.as_array().filter(|g| g.len() <= 16).ok_or_else(|| bad("groups needs a list of up to 16 regions"))?;
        for item in entries {
            if item.as_object().is_none_or(|m| m.keys().any(|k| !matches!(k.as_str(), "name" | "expression" | "center"))) {
                return Err(bad("a region takes name, expression and optional center"));
            }
            let name = params::string(item, "name")?
                .filter(|s| !s.trim().is_empty() && s.len() <= 256)
                .ok_or_else(|| bad("group needs a name of up to 256 bytes"))?;
            let region = params::string(item, "expression")?.ok_or_else(|| bad("group needs an expression"))?;
            contacts.push(Contact::new(points, name.into(), region, params::string(item, "center")?).map_err(bad)?);
        }
    }
    let settings = Sampling {
        start: whole(params, "start")?,
        end: whole(params, "end")?,
        samples: params::integer(params, "samples")?.unwrap_or(1),
        floor: params::number(params, "floor")?.unwrap_or(0.),
        threshold: params::number(params, "threshold")?.unwrap_or(0.00001),
    };
    let other = params::objects(&doc.scene, params, "objects")?.unwrap_or_default();
    let report = settings.inspect(&doc.scene, id, contacts, &other).map_err(bad)?;
    let groups = report
        .contacts
        .iter()
        .map(|g| {
            json!({"name":g.name,"drift":g.drift,"frame":g.at,
        "intervals":g.intervals.iter().map(|(a,b)|json!({"start":a,"end":b})).collect::<Vec<_>>() })
        })
        .collect::<Vec<_>>();
    let clearance = report.clearance.iter().map(|(id, d, f)| json!({"object":id,"distance":d,"frame":f})).collect::<Vec<_>>();
    let pairs = report.added.iter().take(64).map(|(a, b)| json!({"a":a,"b":b})).collect::<Vec<_>>();
    Ok(json!({"object":id,"samples":report.samples,"triangles":report.triangles,"baseline":report.baseline,
        "added":report.added.len(),"first":report.first,"pairs":pairs,"minimum":report.minimum,"groups":groups,"clearance":clearance}))
}

fn run_change(doc: &mut SceneDocument, command: &str, params: &Value) -> Result<Value, String> {
    match command {
        "animation.insertKey" => {
            if let Some(range) = params.get("range") {
                if params.get("properties").is_some() || params.get("keyingSet").is_some() {
                    return Err(bad("range keys do not take properties or keyingSet"));
                }
                let start = whole(range, "start")?;
                let end = whole(range, "end")?;
                let frame = if params.get("frame").is_some() { whole(params, "frame")? } else { start };
                let ids = objects(doc, params)?;
                let receipt = if params::boolean(range, "contact")?.unwrap_or(false) {
                    let [id] = ids.as_slice() else {
                        return Err(bad("select one IK target or object for contact"));
                    };
                    if params.get("root").is_some()
                        || range.as_object().is_some_and(|r| {
                            r.keys().any(|k| !matches!(k.as_str(), "start" | "end" | "contact" | "expression" | "center" | "threshold"))
                        })
                    {
                        return Err(bad("do not mix contact and blend fields"));
                    }
                    let patch = if let Some(value) = params.get("mesh") {
                        let target = params::resolve(&doc.scene, value)?;
                        let mesh =
                            doc.scene.object(target).ok().and_then(|o| o.mesh()).ok_or_else(|| bad("`mesh` names an object without a mesh"))?;
                        let formula = params::string(range, "expression")?.ok_or_else(|| bad("`mesh` needs a contact expression"))?;
                        let region =
                            motion::surface::Contact::new(&mesh.positions, String::new(), formula, params::string(range, "center")?).map_err(bad)?;
                        let threshold = params::number(range, "threshold")?.unwrap_or(0.00001);
                        Some((target, region, threshold))
                    } else {
                        if ["expression", "center", "threshold"].iter().any(|k| range.get(*k).is_some()) {
                            return Err(bad("a contact region needs `mesh`"));
                        }
                        None
                    };
                    let (position, keys) = motion::lock_contact(&mut doc.scene, *id, start, end, frame, patch).map_err(bad)?;
                    json!({"object":id,"position":position,"frame":frame,"keys":keys})
                } else {
                    if params.get("mesh").is_some()
                        || range.as_object().is_none_or(|r| {
                            r.keys().any(|k| {
                                !matches!(
                                    k.as_str(),
                                    "start" | "end" | "contact" | "actionStart" | "scale" | "blendIn" | "interpolation" | "axis" | "follow"
                                )
                            })
                        })
                    {
                        return Err(bad("unknown blend fields or contact mesh"));
                    }
                    let axis = params::integer(range, "axis")?.unwrap_or(1);
                    if axis > 2 || (range.get("axis").is_some() && params.get("root").is_none()) {
                        return Err(bad("axis 0 to 2 requires a root"));
                    }
                    let root = params.get("root").map(|v| params::resolve(&doc.scene, v)).transpose()?.map(|id| (id, axis as u8));
                    let blend = motion::Transition {
                        start,
                        end,
                        frame,
                        source: params::need_number(range, "actionStart")?,
                        scale: params::number(range, "scale")?.unwrap_or(1.),
                        blend_in: params::number(range, "blendIn")?.unwrap_or(0.),
                        linear_blend: match params::string(range, "interpolation")?.unwrap_or("bezier") {
                            "bezier" => false,
                            "linear" => true,
                            _ => return Err(bad("range interpolation must be linear or bezier")),
                        },
                        root,
                        follow: params::boolean(range, "follow")?.unwrap_or(false),
                    };
                    let changed = blend.apply(&mut doc.scene, &ids.into_iter().collect()).map_err(bad)?;
                    json!({"changed":changed,"frame":frame})
                };
                doc.scene.go_to_frame(doc.scene.animation.timeline.frame as f32);
                return Ok(receipt);
            }
            if params.get("root").is_some() || params.get("mesh").is_some() {
                return Err(bad("`root` and `mesh` need a `range`"));
            }
            let frame = frame_param(doc, params)?;
            if let Some(set) = crate::commands_drivers::keying_set_for(doc, params)? {
                let objects = objects(doc, params)?;
                let keys = doc.scene.insert_keying_set(&set, &objects, None, frame).map_err(|error| error.to_string())?;
                return Ok(json!({ "frame": frame, "keys": keys }));
            }
            let wanted = properties(params, TRANSFORM)?;
            let mut keys = 0;
            for object in objects(doc, params)? {
                for property in &wanted {
                    let target = target_of(&doc.scene, object, *property)?;
                    keys += doc.scene.insert_key(target, *property, frame).map_err(|error| error.to_string())?;
                }
            }
            Ok(json!({ "frame": frame, "keys": keys }))
        }
        "animation.deleteKey" => {
            let frame = frame_param(doc, params)?;
            let wanted = properties(params, &Property::ALL)?;
            let mut keys = 0;
            for (target, property) in removal_targets(doc, params, &wanted)? {
                keys += doc.scene.delete_key(target, property, frame);
            }
            if keys == 0 {
                return Err(format!("not-allowed: there is no keyframe on frame {frame}"));
            }
            Ok(json!({ "frame": frame, "deleted": keys }))
        }
        "animation.clear" => {
            let only = match params.get("properties").filter(|value| !value.is_null()) {
                Some(_) => Some(properties(params, &[])?),
                None => None,
            };
            let mut channels = 0;
            if let Some(list) = only {
                for (target, property) in removal_targets(doc, params, &list)? {
                    channels += doc.scene.clear_animation(target, Some(property));
                }
            } else {
                for object in objects(doc, params)? {
                    channels += doc.scene.clear_animation(object, None);
                    if let Ok(target) = target_of(&doc.scene, object, Property::BaseColor) {
                        channels += doc.scene.clear_animation(target, Some(Property::BaseColor));
                    }
                }
            }
            if channels == 0 {
                return Err("not-allowed: nothing is animated".into());
            }
            Ok(json!({ "cleared": channels }))
        }
        "animation.setInterpolation" => {
            let interpolation = params::string(params, "interpolation")?
                .and_then(Interpolation::parse)
                .ok_or_else(|| bad("`interpolation` must be bezier, linear, or constant"))?;
            let frame = params::number(params, "frame")?;
            let wanted = properties(params, &Property::ALL)?;
            let mut targets = Vec::new();
            for object in objects(doc, params)? {
                for property in &wanted {
                    if let Ok(target) = target_of(&doc.scene, object, *property) {
                        targets.push((target, *property));
                    }
                }
            }
            // In tweak mode `frame` is a scene frame: the key is at the strip's action frame, as
            // insertKey and deleteKey place and find it (material and shape key keys are not mapped).
            let frames: Vec<Option<f32>> = targets
                .iter()
                .map(|(target, property)| {
                    frame.map(
                        |frame| if property.on_material() || *property == Property::ShapeKey { frame } else { doc.scene.key_time(*target, frame) },
                    )
                })
                .collect();
            let mut changed = 0;
            for channel in doc.scene.animation.channels.iter_mut() {
                let Some(at) = targets.iter().position(|wanted| *wanted == (channel.target, channel.property)) else { continue };
                if channel.property == Property::Hidden {
                    continue;
                }
                let frame = frames.get(at).copied().flatten();
                for key in channel.keys.iter_mut().filter(|key| frame.is_none_or(|frame| (key.frame - frame).abs() <= 1e-4)) {
                    key.interpolation = interpolation;
                    changed += 1;
                }
            }
            if changed == 0 {
                return Err("not-allowed: no keyframe to change".into());
            }
            Ok(json!({ "changed": changed }))
        }
        "frame.range" => {
            if let Some(scale) = params::number(params, "scale")? {
                let anchor = whole(params, "start")?;
                let ids = params::objects(&doc.scene, params, "objects")?.ok_or_else(|| bad("scale requires explicit objects"))?;
                motion::retime(&mut doc.scene, &ids.into_iter().collect(), anchor, scale).map_err(bad)?;
                doc.scene.go_to_frame(anchor as f32);
            } else if params.get("objects").is_some() {
                return Err(bad("objects requires scale"));
            }
            let timeline = &mut doc.scene.animation.timeline;
            if let Some(start) = params::number(params, "start")? {
                timeline.start = start.round() as i32;
            }
            if let Some(end) = params::number(params, "end")? {
                timeline.end = end.round() as i32;
            }
            if let Some(fps) = params::number(params, "fps")? {
                timeline.fps = fps;
            }
            let timeline = doc.scene.animation.timeline;
            if timeline.start > timeline.end {
                return Err(bad("the range must start before it ends"));
            }
            if !(timeline.fps > 0.0 && timeline.fps <= 1000.0) {
                return Err(bad("`fps` must be between 0 and 1000"));
            }
            Ok(json!({ "start": timeline.start, "end": timeline.end, "fps": timeline.fps }))
        }
        other => Err(format!("unknown-command: {other}")),
    }
}

fn go(doc: &mut SceneDocument, frame: f32) -> Result<Value, String> {
    if !frame.is_finite() || frame.abs() > kition_scene_model::animation::MAX_FRAME as f32 {
        return Err(bad("the frame is out of range"));
    }
    let frame = frame.round();
    doc.scene.go_to_frame(frame);
    doc.touched();
    Ok(json!({ "frame": doc.scene.animation.timeline.frame }))
}

fn run_view(doc: &mut SceneDocument, command: &str, params: &Value) -> Result<Value, String> {
    let timeline = doc.scene.animation.timeline;
    let current = timeline.frame as f32;
    match command {
        "animation.inspectMotion" => inspect_motion(doc, params),
        "frame.set" => go(doc, params::need_number(params, "frame")?),
        // Stepping past the end wraps to the start, as playback does.
        "frame.next" => go(doc, if timeline.frame >= timeline.end { timeline.start as f32 } else { current + 1.0 }),
        "frame.previous" => go(doc, if timeline.frame <= timeline.start { timeline.end as f32 } else { current - 1.0 }),
        "frame.start" => go(doc, timeline.start as f32),
        "frame.end" => go(doc, timeline.end as f32),
        "animation.nextKey" | "animation.previousKey" => {
            let keys = doc.scene.key_frames(&[]);
            // Compare the whole frames that go() will visit. A subframe can otherwise
            // send the playhead back to the same frame on every jump.
            let found = if command == "animation.nextKey" {
                keys.into_iter().find(|frame| frame.round() > current)
            } else {
                keys.into_iter().rev().find(|frame| frame.round() < current)
            };
            match found {
                Some(frame) => go(doc, frame),
                None => Err("not-allowed: there is no keyframe that way".into()),
            }
        }
        "render.animation" => render_animation(doc, params),
        other => Err(format!("unknown-command: {other}")),
    }
}

/// The most pixels a frame-range render may make altogether.
const MAX_ANIMATION_PIXELS: u64 = 400_000_000;
/// The most frames a frame-range render may make.
const MAX_ANIMATION_FRAMES: i64 = 1000;

/// The range a frame-range render is asked for: its first and last frames, the step from one to the
/// next, and how many it makes.
fn frame_range(doc: &SceneDocument, params: &Value) -> Result<(i32, i32, u32, i64), String> {
    let timeline = doc.scene.animation.timeline;
    let start = params::number(params, "start")?.map_or(timeline.start, |frame| frame.round() as i32);
    let end = params::number(params, "end")?.map_or(timeline.end, |frame| frame.round() as i32);
    let step = params::integer(params, "step")?.unwrap_or(1).max(1);
    if start > end {
        return Err(bad("the range must start before it ends"));
    }
    // Validate the count before iterating even for ranges spanning all signed frames.
    Ok((start, end, step, (i64::from(end) - i64::from(start)) / i64::from(step) + 1))
}

/// The frames a frame-range render draws; none when the render refuses the range itself.
pub(crate) fn frames_drawn(doc: &SceneDocument, params: &Value) -> Vec<i32> {
    let movie = params.get("format").and_then(Value::as_str) == Some("mp4");
    let most = if movie { i64::from(crate::movie::MAX_FRAMES) } else { MAX_ANIMATION_FRAMES };
    match frame_range(doc, params) {
        Ok((start, end, step, count)) if count <= most => (start..=end).step_by(step as usize).collect(),
        _ => Vec::new(),
    }
}

/// How large the pictures of an animation are: samples a side of a pixel, the scale, and the pixels.
fn picture_size(doc: &SceneDocument, params: &Value) -> Result<(u32, f32, [u32; 2]), String> {
    let samples = params::integer(params, "samples")?.unwrap_or(1).clamp(1, 4);
    let scale = params::number(params, "scale")?.unwrap_or(1.);
    if scale <= 0. || scale > 1. {
        return Err(bad("scale must be above zero and at most 1"));
    }
    let side = |n: u32| ((n as f32 * scale).round() as u32).max(1);
    Ok((samples, scale, [side(doc.scene.render.width), side(doc.scene.render.height)]))
}

/// The movie that `params` ask for.
pub(crate) fn movie_order(doc: &SceneDocument, params: &Value) -> Result<crate::movie::Order, String> {
    let (start, _, step, count) = frame_range(doc, params)?;
    let (samples, scale, size) = picture_size(doc, params)?;
    if step != 1 {
        return Err(bad("MP4 renders every frame, step must be 1"));
    }
    let frames = u32::try_from(count).map_err(|_| bad("movie range is too long"))?;
    crate::movie::order(doc, params, start, frames, samples, scale, size)
}

pub(crate) fn render_animation(doc: &SceneDocument, params: &Value) -> Result<Value, String> {
    let (start, end, step, count) = frame_range(doc, params)?;
    let (samples, scale, [width, height]) = picture_size(doc, params)?;
    let pixels = u64::from(width) * u64::from(height) * u64::from(samples * samples);
    match params::string(params, "format")?.unwrap_or("zip") {
        "mp4" => return crate::movie::render(doc, params, movie_order(doc, params)?),
        "zip" if ["audio", "quality", "workers"].iter().any(|field| params.get(*field).is_some()) => {
            return Err(bad("audio, quality and workers require MP4"));
        }
        "zip" => {}
        _ => return Err(bad("expected zip or mp4")),
    }
    if count > MAX_ANIMATION_FRAMES || pixels.saturating_mul(count as u64) > MAX_ANIMATION_PIXELS {
        return Err(bad("the range is too long to render at once; render fewer frames or a smaller picture"));
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).last_modified_time(zip::DateTime::default());
    for frame in (start..=end).step_by(step as usize) {
        let png = doc.render_png_scaled(samples, Some(frame as f32), scale, None)?;
        zip.start_file(format!("frame-{frame:04}.png"), options).map_err(|error| format!("failed: {error}"))?;
        zip.write_all(&png).map_err(|error| format!("failed: {error}"))?;
    }
    let bytes = zip.finish().map_err(|error| format!("failed: {error}"))?.into_inner();
    Ok(json!({ "mime": "application/zip", "extension": "zip", "frames": count, "base64": crate::commands::base64(&bytes) }))
}

impl SceneDocument {
    /// A PNG of the scene rendered through its camera at `frame` (the current frame when `None`).
    pub fn render_png_at(&self, samples: u32, frame: Option<f32>) -> Result<Vec<u8>, String> {
        let scene = match frame {
            Some(frame) if frame.is_finite() => crate::commands_particles::render_scene(self, self.scene.at_frame(frame)),
            Some(_) => return Err(bad("the frame is not a number")),
            None => return self.render_png(samples),
        };
        crate::commands_compositor::camera_png(self, &scene, samples)
    }

    /// [`render_png_at`](Self::render_png_at) at `scale` times the scene's render size (`file.export`'s
    /// `scale`); refused when a side would pass the largest render size.
    pub fn render_png_scaled(&self, samples: u32, frame: Option<f32>, scale: f32, camera: Option<Id>) -> Result<Vec<u8>, String> {
        if (scale - 1.0).abs() < f32::EPSILON && camera.is_none() {
            return self.render_png_at(samples, frame);
        }
        let scene = self.render_scene_at(frame, scale, camera)?;
        crate::commands_compositor::camera_png(self, &scene, samples)
    }

    /// The scene as a render draws it: posed at `frame` (the current frame when `None`), with its
    /// particles' instances, at `scale` times the render size; refused when a side would pass the
    /// largest render size.
    pub fn render_scene_at(&self, frame: Option<f32>, scale: f32, camera: Option<Id>) -> Result<kition_scene_model::Scene, String> {
        let mut posed = match frame {
            Some(frame) if frame.is_finite() => self.scene.at_frame(frame),
            Some(_) => return Err(bad("the frame is not a number")),
            None => self.scene.clone(),
        };
        // Another camera than the scene's active one, for this picture only.
        if let Some(camera) = camera {
            posed.camera = Some(camera);
        }
        let mut scene = crate::commands_particles::render_scene(self, posed);
        if (scale - 1.0).abs() < f32::EPSILON {
            return Ok(scene);
        }
        let max = kition_scene_model::scene::MAX_RENDER_SIDE;
        let side = |pixels: u32| ((pixels as f32 * scale).round() as u32).max(1);
        let (width, height) = (side(scene.render.width), side(scene.render.height));
        if width > max || height > max {
            return Err(bad(format!("at this scale the picture is {width} × {height}, more than {max} on a side")));
        }
        scene.render.width = width;
        scene.render.height = height;
        Ok(scene)
    }
}

use crate::short;

/// Adds the timeline, the channels, and each object's animated properties to inspect.
pub fn extend_inspect(doc: &SceneDocument, inspected: &mut Value) {
    let scene = &doc.scene;
    let timeline = scene.animation.timeline;
    let channels: Vec<Value> = scene
        .animation
        .channels
        .iter()
        .map(|channel| {
            let keys: Vec<Value> = channel
                .keys
                .iter()
                .map(|key| {
                    json!({ "frame": short(key.frame), "value": short(key.value), "interpolation": match key.interpolation { Interpolation::Bezier => "bezier", Interpolation::Linear => "linear", Interpolation::Constant => "constant" } })
                })
                .collect();
            let owner = if channel.property.on_material() { "material" } else { "object" };
            let mut entry = json!({ "property": channel.property.name(), "index": channel.index, "keys": keys });
            if let Some(fields) = entry.as_object_mut() {
                fields.insert(owner.into(), json!(channel.target));
                if !channel.path.is_empty() {
                    fields.insert("path".into(), json!(channel.path));
                }
            }
            entry
        })
        .collect();
    let selected = doc.session.editor.selected.clone();
    let mut keyed: Vec<Id> = selected.clone();
    for id in &selected {
        if let Some(material) = scene.object(*id).ok().and_then(|object| object.material) {
            keyed.push(material);
        }
    }
    let Some(map) = inspected.as_object_mut() else { return };
    map.insert(
        "animation".into(),
        json!({
            "frame": timeline.frame,
            "start": timeline.start,
            "end": timeline.end,
            "fps": short(timeline.fps),
            "selectedKeyFrames": scene.key_frames(&keyed).into_iter().map(short).collect::<Vec<_>>(),
            "keyFrames": scene.key_frames(&[]).into_iter().map(short).collect::<Vec<_>>(),
            "channels": channels,
        }),
    );
    if let Some(objects) = map.get_mut("objects").and_then(Value::as_array_mut) {
        for entry in objects {
            let Some(id) = entry.get("id").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok()) else { continue };
            let material = scene.object(id).ok().and_then(|object| object.material);
            let mut animated: Vec<&str> = Vec::new();
            for channel in &scene.animation.channels {
                let mine = if channel.property.on_material() { Some(channel.target) == material } else { channel.target == id };
                if mine && !animated.contains(&channel.property.name()) {
                    animated.push(channel.property.name());
                }
            }
            // Properties with a key on the current frame.
            let mut keyed_now: Vec<&str> = Vec::new();
            for channel in &scene.animation.channels {
                let mine = if channel.property.on_material() { Some(channel.target) == material } else { channel.target == id };
                if mine
                    && channel.keys.iter().any(|key| (key.frame - timeline.frame as f32).abs() <= 1e-4)
                    && !keyed_now.contains(&channel.property.name())
                {
                    keyed_now.push(channel.property.name());
                }
            }
            if let (false, Some(fields)) = (animated.is_empty(), entry.as_object_mut()) {
                fields.insert("animated".into(), json!(animated));
                fields.insert("keyedNow".into(), json!(keyed_now));
            }
        }
    }
}
