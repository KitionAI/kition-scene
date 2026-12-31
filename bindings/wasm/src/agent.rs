//! The agent's side of the kit: one way per thing (the agent interface standard, kition-sdk
//! `docs/standards/agent-interface.md`).
//!
//! An agent is offered a small set of commands ([`KEPT`]); every other command is the editor's
//! (`kit.json` `agent.editorOnly`, which Kition's tools refuse, naming the kept way). In the kept
//! commands an agent names everything by one typed id, the one `scene_inspect`, `scene_query`,
//! receipts and answers give: `object:<n>`, `material:<n>`, `modifier:<n>`, `nodeGroup:<n>`,
//! `node:<n>`. A name, a bare number, a world point (`pick`), a step's `on` and the selection or
//! active object name nothing for an agent. A command names what it acts on in `id` (one) or `ids` (a list).
//! Values have one written form each: vectors `[x, y, z]`, colours the shared `kdm.Color`
//! `{rgbFloat: [r, g, b], alpha?}` (linear, not clamped), times whole frames.
//!
//! The editor keeps its own forms (names, numbers, the selection): an agent's call
//! ([`SceneDocument`]'s `execute_as` with an agent origin) is checked and written into those forms
//! here ([`execute`]), and its answer read back into the agent's ([`answer`]). The catalogue the
//! agent reads shows the agent's forms ([`describe`]). `scene_inspect` answers the agent's reads in
//! the headless kit ([`agent_reads`], [`reads`]) and through the person's open editor
//! (`agent_inspect`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use kition_kit::KitCommand;
use kition_scene_model::node_tree::{Node, NodeGroup, SocketType};
use kition_scene_model::{Id, Interpolation, ModifierKind, ObjectData, Property, Scene};
use serde_json::{Map, Value, json};

use crate::SceneDocument;
use crate::commands::{Needs, Spec, spec};
use crate::commands_nodes::{self, Holds};
use crate::params::{self, bad, schema as s};

static AGENT_READS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// While Kition's guard asks what a step rests on (`under`): an id the scene no longer has is
    /// still the id the step names (a premise on an object others deleted), not a refusal.
    static LENIENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets `key` of the JSON object `node` (nothing when it is no object).
fn put(node: &mut Value, key: &str, value: Value) {
    if let Some(members) = node.as_object_mut() {
        members.insert(key.into(), value);
    }
}

/// Makes `inspect()` answer as an agent reads the scene (typed ids, `kdm.Color` colours, mesh
/// vertices and faces, keys by property, no person's undo labels): the headless `kition-scene`,
/// which serves Kition's agent, turns it on; the editor's page keeps its own reads, and answers an
/// agent through it with `agent_inspect`.
pub fn agent_reads(on: bool) {
    AGENT_READS.store(on, Ordering::Relaxed);
}

pub(crate) fn reads_for_agent() -> bool {
    AGENT_READS.load(Ordering::Relaxed)
}

/// Whether the running command is in the form `scene_commands` lists: an agent's, or a host's
/// through the tools (`origin: "system"`), on a closed scene and on an open one.
pub(crate) fn is_agent(doc: &SceneDocument) -> bool {
    kition_kit::dispatch::takes_listed_form(doc.origin.kind)
}

// ---------------------------------------------------------------------------------------------
// Typed ids

/// What a typed id names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Object,
    Material,
    NodeGroup,
    Node,
    Modifier,
}

impl Kind {
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::Object => "object:",
            Self::Material => "material:",
            Self::NodeGroup => "nodeGroup:",
            Self::Node => "node:",
            Self::Modifier => "modifier:",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Object => "an object",
            Self::Material => "a material",
            Self::NodeGroup => "a node group",
            Self::Node => "a node",
            Self::Modifier => "a modifier",
        }
    }

    /// The object model's type name (`x-khp-types`).
    fn type_name(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Material => "Material",
            Self::NodeGroup => "NodeGroup",
            Self::Node => "Node",
            Self::Modifier => "Modifier",
        }
    }

    fn holds(self, scene: &Scene, id: Id) -> bool {
        match self {
            Self::Object => scene.object(id).is_ok(),
            Self::Material => scene.materials.iter().any(|material| material.id == id),
            Self::NodeGroup => scene.node_groups.iter().any(|group| group.id == id),
            Self::Node => scene.node_groups.iter().any(|group| group.nodes.iter().any(|node| node.id == id)),
            Self::Modifier => scene.modifier_by_key(id).is_some(),
        }
    }
}

/// `id` written as `kind`'s typed id.
pub(crate) fn typed_as(kind: Kind, id: Id) -> Value {
    Value::String(format!("{}{id}", kind.prefix()))
}

/// What `id` names in the scene, by looking: an object, a material, a node group, a node or a
/// modifier (one id space).
pub(crate) fn kind_of(scene: &Scene, id: Id) -> Option<Kind> {
    [Kind::Object, Kind::Material, Kind::NodeGroup, Kind::Node, Kind::Modifier].into_iter().find(|kind| kind.holds(scene, id))
}

/// `id` as its typed id; an id the scene no longer has is an object's (a deleted object).
pub(crate) fn typed(scene: &Scene, id: Id) -> Value {
    typed_as(kind_of(scene, id).unwrap_or(Kind::Object), id)
}

/// The id a typed id spells (`object:12`), whatever its kind.
pub(crate) fn untyped(text: &str) -> Option<Id> {
    let (_, digits) = text.split_once(':')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// An id Kition's tools hand the kit (`under`, `covered`, `derived`, `carried`): a typed tool id,
/// or a bare number.
pub(crate) fn tool_id(value: &Value) -> Option<Id> {
    match value {
        Value::String(text) => untyped(text).or_else(|| text.parse().ok()),
        Value::Number(number) => number.as_u64().and_then(|id| Id::try_from(id).ok()),
        _ => None,
    }
}

/// The id `value` names as `kind`, written only as `kind`'s typed id. Every other spelling (a
/// name, a number, digits, another kind's id) is refused, saying the one form.
pub(crate) fn parse(scene: &Scene, value: &Value, kind: Kind, param: &str) -> Result<Id, String> {
    let prefix = kind.prefix();
    let id = value.as_str().and_then(|text| text.strip_prefix(prefix)).and_then(|digits| untyped(&format!("x:{digits}")));
    let Some(id) = id else {
        return Err(bad(format!(
            "`{param}` got {value}: it takes {} by its id as scene_inspect reads it, \"{prefix}<n>\" (for example \"{prefix}3\"); a name, a number or a point names nothing",
            kind.noun()
        )));
    };
    if !kind.holds(scene, id) && !LENIENT.with(std::cell::Cell::get) {
        return Err(format!(
            "not-found: `{param}` is {value}, but the scene has no {} with that id; read scene_inspect for the ids it has",
            kind.noun().trim_start_matches("an ").trim_start_matches("a ")
        ));
    }
    Ok(id)
}

fn parse_list(scene: &Scene, value: &Value, kind: Kind, param: &str) -> Result<Vec<Id>, String> {
    let items = value.as_array().filter(|items| !items.is_empty()).ok_or_else(|| {
        bad(format!(
            "`{param}` got {value}: it is a list of {} ids, [\"{}<n>\", ...], with at least one",
            kind.type_name().to_lowercase(),
            kind.prefix()
        ))
    })?;
    items.iter().map(|item| parse(scene, item, kind, param)).collect()
}

fn typed_schema(kind: Kind, description: &str) -> Value {
    json!({ "type": "string", "pattern": format!("^{}[0-9]+$", kind.prefix()), "description": format!("{description}: {} id, \"{}<n>\"", kind.noun(), kind.prefix()) })
}

fn typed_list_schema(kind: Kind, description: &str) -> Value {
    json!({ "type": "array", "minItems": 1, "items": { "type": "string", "pattern": format!("^{}[0-9]+$", kind.prefix()) }, "description": format!("{description}: {} ids, [\"{}<n>\", ...]", kind.type_name().to_lowercase(), kind.prefix()) })
}

// ---------------------------------------------------------------------------------------------
// Colours: `kdm.Color` with the `rgbFloat` base

/// The `kdm.Color` schema an agent writes and reads.
fn color_schema(description: &str) -> Value {
    json!({
        "type": "object",
        "x-khp-type": "kdm.Color",
        "additionalProperties": false,
        "description": format!("{description}: {{rgbFloat: [r, g, b], alpha?}}, linear, not clamped (a light or an emission may go above 1); alpha 0 to 1, left out when 1"),
        "properties": {
            "rgbFloat": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "required": true, "description": "red, green and blue, linear" },
            "alpha": { "type": "number", "minimum": 0, "maximum": 1, "description": "opacity, 0 to 1 (1 when left out)" }
        }
    })
}

/// A `kdm.Color` written as the internal `[r, g, b, a]`.
fn color_in(value: &Value, param: &str) -> Result<Value, String> {
    let form = || {
        bad(format!(
            "`{param}` got {value}: a colour is {{\"rgbFloat\": [r, g, b]}} (linear), with \"alpha\" 0 to 1 when it is not opaque; not \"#rrggbb\", not [r, g, b]"
        ))
    };
    let Value::Object(members) = value else { return Err(form()) };
    if members.keys().any(|key| key != "rgbFloat" && key != "alpha") {
        return Err(form());
    }
    let components = members.get("rgbFloat").and_then(Value::as_array).filter(|items| items.len() == 3).ok_or_else(form)?;
    let rgb = components.iter().map(Value::as_f64).collect::<Option<Vec<_>>>().ok_or_else(form)?;
    let alpha = match members.get("alpha") {
        None => 1.0,
        Some(alpha) => alpha.as_f64().filter(|alpha| (0.0..=1.0).contains(alpha)).ok_or_else(form)?,
    };
    match rgb.as_slice() {
        [r, g, b] if [r, g, b].iter().all(|value| value.is_finite() && **value >= 0.0 && **value <= 1e6) => Ok(json!([r, g, b, alpha])),
        _ => Err(form()),
    }
}

/// `[r, g, b]` or `[r, g, b, a]` as read, as a `kdm.Color`.
pub(crate) fn color_out(value: &Value) -> Value {
    let Some(items) = value.as_array() else { return value.clone() };
    let numbers: Vec<f64> = items.iter().filter_map(Value::as_f64).collect();
    match numbers.as_slice() {
        [r, g, b] => json!({ "rgbFloat": [r, g, b] }),
        // Left out only when it is stored as 1: a clipped surface can hang on the last digit.
        [r, g, b, a] if *a as f32 >= 1.0 => json!({ "rgbFloat": [r, g, b] }),
        [r, g, b, a] => json!({ "rgbFloat": [r, g, b], "alpha": a }),
        _ => value.clone(),
    }
}

// ---------------------------------------------------------------------------------------------
// The kept commands

/// How a kept command names what it acts on, and the internal parameter it becomes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Names {
    /// Nothing (the scene, the world, a new object).
    Scene,
    /// `id`: one object (internal `object`).
    Object,
    /// `ids`: objects (internal `objects`).
    Objects,
    /// `id`: a material (internal `material`).
    Material,
    /// `id`: a modifier (internal `object` and `index`).
    Modifier,
    /// `id`: a mesh object, and `vertices`/`faces` inside it (internal `elements`).
    Elements,
    /// `id`: the camera (internal `camera`).
    Camera,
    /// `id`: a node group (internal `group`).
    Group,
    /// `id`: a node (internal `node`, and the `group` it is in).
    Node,
    /// `ids`: nodes of one group (internal `nodes`, and their `group`).
    Nodes,
    /// `from` and `to`: the nodes a link joins (and the `group` they are in).
    Link,
}

struct Kept {
    id: &'static str,
    names: Names,
    /// The parameter that says when, required for an agent (the compound commands' `start`).
    when: Option<&'static str>,
    /// What the command does, as the agent writes it.
    description: &'static str,
}

const fn kept(id: &'static str, names: Names, description: &'static str) -> Kept {
    Kept { id, names, when: None, description }
}

const fn timed(id: &'static str, names: Names, when: &'static str, description: &'static str) -> Kept {
    Kept { id, names, when: Some(when), description }
}

/// Every command an agent runs, with what it names and how. Every other command is the editor's.
static KEPT: &[Kept] = &[
    // Make.
    kept(
        "mesh.add",
        Names::Scene,
        "Adds a mesh object of `shape` (plane, cube, circle, uvSphere, icoSphere, cylinder, cone, torus, grid, backdrop) with that shape's sizes, at `location` (rotation, scale, `name`), under `parent` and with `material` when given, and answers its `id`.",
    ),
    kept(
        "light.add",
        Names::Scene,
        "Adds a light (`lightKind` point, sun, spot or area; `color`, `power`, `radius`, `spotSize`, and the shape settings of light.set) at `location` (rotation, scale, `name`), under `parent` when given, and answers its `id`. A light shines along its own -Z: aim it with `rotation` or object.lookAt.",
    ),
    kept(
        "camera.add",
        Names::Scene,
        "Adds a camera (`lens`, the focal length in metres: 0.05 is a 50 mm lens) at `location` (rotation, scale, `name`), under `parent` when given, and answers its `id`; the scene's first camera becomes its active one. A camera looks along its own -Z: aim it with `rotation` or object.lookAt.",
    ),
    kept(
        "empty.add",
        Names::Scene,
        "Adds an empty (an axis marker of `size`, for parenting and aiming) at `location` (rotation, scale, `name`), under `parent` when given, and answers its `id`.",
    ),
    kept(
        "curve.add",
        Names::Scene,
        "Adds a curve object of `shape` (bezier, circle, path) at `location` (rotation, scale, `name`), under `parent` and with `material` when given, and answers its `id`; curve.set changes its splines and profile.",
    ),
    kept(
        "text.add",
        Names::Scene,
        "Adds a text object with `text`, `fontSize` and the other text.set members at `location` (rotation, scale, `name`), under `parent` and with `material` when given, and answers its `id`.",
    ),
    kept(
        "lattice.add",
        Names::Scene,
        "Adds a lattice of `resolution` at `location` (rotation, scale, `name`), under `parent` when given, and answers its `id`.",
    ),
    kept(
        "file.import",
        Names::Scene,
        "Imports the objects of a glTF, OBJ, STL, FBX, USD or .blend file in the workspace (`path`) into the scene and answers their `ids`, with a `warning` that names what of the file was left out, when something was.",
    ),
    // Change.
    kept(
        "object.set",
        Names::Objects,
        "Changes the objects `ids`: `name` (one id only), `hidden`, `castsShadow` (whether they keep light from what is behind them; for a light, whether things cast a shadow in it), `unseenBy` (what does not see them in path-traced renders: camera, diffuse, glossy, transmission), `color` (their own colour, which a material's Object Info node reads), `material` (a material id, or null for none), `lineArt` (include, occlusionOnly, exclude), and for meshes `smooth` and `smoothAngle` (degrees, or null).",
    ),
    kept(
        "object.transform",
        Names::Objects,
        "Sets `location` (metres), `rotation` (degrees, XYZ Euler) and/or `scale` of `ids` to the values given: the values scene_inspect reads. With a parent they are relative to the parent as it stood when it was parented; `worldLocation` reads where an object is.",
    ),
    kept(
        "object.parent",
        Names::Objects,
        "Parents `ids` to the object `parent`, or takes them off their parent with `parent: null`; each stays where it is in the world.",
    ),
    kept(
        "object.lookAt",
        Names::Object,
        "Turns object `id` (a camera or a light: they look along -Z) so it points at the world point `target` [x, y, z].",
    ),
    kept(
        "object.applyTransform",
        Names::Objects,
        "Bakes the `location` (false), `rotation` (true) and/or `scale` (true) of the meshes `ids` into their vertices and resets those values.",
    ),
    kept("object.originToGeometry", Names::Objects, "Moves the origin of `ids` to the centre of their geometry without moving the geometry."),
    kept("object.convertToMesh", Names::Objects, "Converts the curves and texts `ids` into meshes."),
    kept("object.setCamera", Names::Object, "Makes camera `id` the scene's active camera for renders."),
    kept("edit.delete", Names::Objects, "Deletes the objects `ids` from the scene; their children stay where they are."),
    kept(
        "edit.duplicate",
        Names::Objects,
        "Copies the objects `ids`, moved by `delta` [x, y, z] metres, and answers the copies' `ids` in the same order.",
    ),
    // Meshes.
    kept(
        "mesh.setGeometry",
        Names::Object,
        "Replaces the mesh of `id` with `positions` ([x, y, z] in the object's own axes) and `faces` (lists of vertex indexes from 0, counter-clockwise seen from outside), optionally smooth: the form scene_inspect reads as `mesh.positions` and `mesh.faces`. `faceUvs` gives an image its place: for each face a list of one [u, v] for each corner; without it new faces have no UVs (`mesh.uvs` reads false).",
    ),
    kept(
        "mesh.extrude",
        Names::Elements,
        "Extrudes the faces (or loose vertices and edges) of mesh `id` that `vertices`/`faces` name along their normals by `distance`, plus `offset`.",
    ),
    kept("mesh.extrudeIndividual", Names::Elements, "Extrudes each face `faces` names of mesh `id` along its own normal by `distance`."),
    kept("mesh.inset", Names::Elements, "Insets the faces `faces` names of mesh `id` by `thickness`, then moves them `depth` along their normals."),
    kept("mesh.bevel", Names::Elements, "Bevels the edges between the vertices `vertices` names of mesh `id` with `width` and `segments`."),
    kept("mesh.bevelVertices", Names::Elements, "Bevels the vertices `vertices` names of mesh `id` with `width`."),
    kept("mesh.loopCut", Names::Elements, "Adds `cuts` edge loops across the ring of edge `edge` [vertex, vertex] of mesh `id` at `factor`."),
    kept("mesh.subdivide", Names::Elements, "Subdivides the edges and faces of mesh `id` that `vertices`/`faces` name."),
    kept(
        "mesh.bisect",
        Names::Elements,
        "Cuts the whole of mesh `id` along the plane through `point` with `normal` (the object's own axes), optionally filling the cut and clearing one side.",
    ),
    kept(
        "mesh.spin",
        Names::Elements,
        "Spins the elements `vertices`/`faces` names of mesh `id` `angle` degrees about `axis` through `center` in `steps`.",
    ),
    kept("mesh.bridge", Names::Elements, "Bridges the two edge loops `vertices` names in mesh `id` with faces."),
    kept("mesh.fill", Names::Elements, "Makes a face of mesh `id` from the vertices `vertices`, in order."),
    kept("mesh.merge", Names::Elements, "Merges the vertices `vertices` names of mesh `id` at their centre."),
    kept("mesh.flip", Names::Elements, "Flips the normals of the faces `faces` names of mesh `id`."),
    kept("mesh.recalculateNormals", Names::Objects, "Turns every face of the meshes `ids` to face outwards, as a closed solid's faces do."),
    kept("mesh.deleteFaces", Names::Elements, "Deletes the faces `faces` names of mesh `id`, keeping their vertices."),
    kept("mesh.deleteVertices", Names::Elements, "Deletes the vertices `vertices` names of mesh `id` and the faces using them."),
    kept("mesh.dissolveVertices", Names::Elements, "Dissolves the vertices `vertices` names of mesh `id`, joining the faces around each."),
    kept(
        "mesh.dissolveEdges",
        Names::Elements,
        "Dissolves the edges between the vertices `vertices` names of mesh `id`, joining the faces on both sides.",
    ),
    kept("mesh.dissolveFaces", Names::Elements, "Dissolves the faces `faces` names of mesh `id` into one face per connected group."),
    kept(
        "mesh.separate",
        Names::Elements,
        "Moves the elements `vertices`/`faces` names of mesh `id` into a new object named `name`, and answers its `id`.",
    ),
    kept(
        "mesh.symmetrize",
        Names::Elements,
        "Mirrors one half of the whole mesh `id`, whatever `vertices` and `faces` name, onto the other across `axis`.",
    ),
    kept("mesh.markSeam", Names::Elements, "Marks the edges between the vertices `vertices` names of mesh `id` as UV seams."),
    kept("mesh.clearSeam", Names::Elements, "Clears the UV seams on the edges between the vertices `vertices` names of mesh `id`."),
    kept(
        "mesh.edgeSlide",
        Names::Elements,
        "Slides the edges between the vertices `vertices` names of mesh `id` along their neighbours by `factor`.",
    ),
    kept(
        "mesh.translate",
        Names::Elements,
        "Moves the elements `vertices`/`faces` names of mesh `id` by `offset` [x, y, z] in the object's own axes.",
    ),
    kept(
        "mesh.rotate",
        Names::Elements,
        "Turns the elements `vertices`/`faces` names of mesh `id` `angle` degrees about `axis` through their centre.",
    ),
    kept("mesh.scale", Names::Elements, "Scales the elements `vertices`/`faces` names of mesh `id` by `factor` about their centre."),
    kept("uv.unwrap", Names::Elements, "Unwraps the faces `faces` names of mesh `id` (all when left out) into UVs along its seams."),
    kept(
        "uv.smartProject",
        Names::Objects,
        "Projects every face of the meshes `ids` into UV islands by their angles (`angleLimit`), `margin` apart.",
    ),
    kept(
        "uv.cubeProject",
        Names::Objects,
        "Projects every face of the meshes `ids` into UVs from the side of a box it faces, one repeat of the image every `size` metres: for walls, floors and steps a tiling image covers.",
    ),
    // Modifiers.
    kept(
        "modifier.add",
        Names::Object,
        "Adds a modifier of `kind` with its settings to the end of mesh `id`'s stack, and answers the modifier's `id`.",
    ),
    kept(
        "modifier.set",
        Names::Modifier,
        "Changes modifier `id`: `name`, `enabled` and its settings; the modifier scene_inspect reads (its `kind` unchanged) is taken back as it is.",
    ),
    kept("modifier.remove", Names::Modifier, "Removes modifier `id` from its object's stack; the mesh shows without it."),
    kept("modifier.apply", Names::Modifier, "Applies modifier `id` to its mesh, with every modifier above it in the stack, and removes them."),
    kept("modifier.move", Names::Modifier, "Moves modifier `id` to place `to` in its stack, counted from 1."),
    // Materials.
    kept(
        "material.new",
        Names::Scene,
        "Makes a material with `name` and any material.set member, and answers its `id`; object.set {ids, material} gives it to objects.",
    ),
    kept(
        "material.set",
        Names::Material,
        "Changes material `id`: `name`, `baseColor`, `metallic`, `roughness`, `emission`, `emissionStrength`, alpha, transmission, its image slots and more.",
    ),
    kept("material.delete", Names::Material, "Deletes material `id`; refused while objects use it unless `force`."),
    kept(
        "material.setTexture",
        Names::Material,
        "Loads the image `path` (a .png or .jpg in the workspace) into slot `slot` of material `id`, or empties the slot with `clear`.",
    ),
    // Lights, cameras, the world and the render.
    kept(
        "light.set",
        Names::Object,
        "Changes light `id`: `lightKind`, `color`, `power` (watts; W/m² for a sun), `radius`, `spotSize` (degrees), `angle` (how wide a sun looks, in degrees), `spotBlend`, `height`, `round`, `softFalloff`.",
    ),
    kept(
        "camera.set",
        Names::Object,
        "Changes camera `id`: `lens`, clipping (`clipStart`, `clipEnd`), the sensor (`sensor`, `sensorHeight`, `sensorFit`: auto, horizontal or vertical; lens and sensor in metres), orthographic, and depth of field (`dof`, as scene_inspect reads it).",
    ),
    kept("world.set", Names::Scene, "Changes the world: its `color`, `strength`, `rotation`, `image`, `volume`, `surface`."),
    kept("world.setImage", Names::Scene, "Loads the image `path` (an .hdr, .exr, .png or .jpg in the workspace) as the world's light, or clears it."),
    kept("render.set", Names::Scene, "Changes the render settings: size, motion blur, ambient occlusion, colour management, lines."),
    // Node groups: a material's surface, the world's air, a mesh's modifier.
    kept(
        "node.newGroup",
        Names::Scene,
        "Makes a node group and answers its `id` and its nodes' ids. `tree` shader: the air of the whole scene (`world: true`: a Principled Volume, `node`, into the group's `output`) or a material's look (`material`: a Principled BSDF, `node`, into `output`), its first node with `values`. `tree` geometry: a mesh changed by nodes (answers its `input` and `output` nodes); modifier.add {id, kind: geometryNodes, group} puts it on a mesh.",
    ),
    kept(
        "node.removeGroup",
        Names::Group,
        "Deletes node group `id`; the world, materials, modifiers and groups that use it let go of it. Without its group the world has the air it had before one.",
    ),
    kept("node.renameGroup", Names::Group, "Renames node group `id`."),
    kept(
        "node.addNode",
        Names::Group,
        "Adds a node of `kind` to node group `id`, with its `values` by input or setting, and answers the node's `id` (a repeat or simulation zone's `output` node too). node.describe tells what a kind takes; node.link joins the node to others.",
    ),
    kept("node.removeNodes", Names::Nodes, "Deletes the nodes `ids`, all of one group, with their links (a zone's two nodes go together)."),
    kept(
        "node.setValue",
        Names::Node,
        "Sets the input or setting `socket` of node `id` to `value`; null puts back its default. An input with a link takes the link's value instead.",
    ),
    kept(
        "node.link",
        Names::Link,
        "Links output `fromSocket` of node `from` to input `toSocket` of node `to`, both of one group, in place of the link the input had.",
    ),
    kept(
        "node.unlink",
        Names::Link,
        "Takes away the links into input `toSocket` of node `to` (only the one from `from` and `fromSocket`, when given).",
    ),
    kept(
        "node.addInput",
        Names::Group,
        "Gives geometry node group `id` an input `name` of `kind` with a `default`: an output of its Group Input node, set for each modifier in modifier.set's `inputs`.",
    ),
    kept("node.removeInput", Names::Group, "Takes input `name` from node group `id`, with the links to it."),
    kept(
        "node.addOutput",
        Names::Group,
        "Gives geometry node group `id` an output `name` of `kind`: an input of its Group Output node, and an output of the `group` nodes that use it.",
    ),
    kept("node.removeOutput", Names::Group, "Takes output `name` from node group `id`, with the links to it."),
    kept(
        "node.addZoneItem",
        Names::Node,
        "Carries an item `name` of `kind` through the repeat or simulation zone of node `id`: a socket on both its nodes.",
    ),
    kept("node.removeZoneItem", Names::Node, "Takes item `name` from the zone of node `id`, with the links to it."),
    kept(
        "node.describe",
        Names::Scene,
        "Lists the node kinds a group of `tree` takes; with `kind`, that kind's inputs, outputs and settings: the ids node.addNode's `values`, node.setValue's `socket` and node.link name.",
    ),
    // Texts, curves, lattices.
    kept(
        "text.set",
        Names::Object,
        "Changes text `id`: `text`, `fontSize`, alignment, box, extrude, bevel, spacing; the `text` scene_inspect reads is taken back as it is.",
    ),
    kept(
        "curve.set",
        Names::Object,
        "Changes curve `id`: its splines, dimensions, extrude, bevel, fill; the `curve` scene_inspect reads is taken back as it is.",
    ),
    kept("lattice.set", Names::Object, "Changes lattice `id`: its resolution and interpolation, or puts its points back."),
    // Keys.
    kept(
        "animation.setKey",
        Names::Scene,
        "Keys `property` of `id` at whole frame `frame` to `value`: location, rotation (degrees) and scale [x, y, z] and hidden (true or false) of an object; power and color of a light; lens of a camera; baseColor of a material (`id` a material id). Replaces a key on that frame.",
    ),
    kept("animation.deleteKey", Names::Scene, "Deletes the keys of `property` of `id` on frame `frame`, or every key of it without `frame`."),
    kept(
        "frame.range",
        Names::Objects,
        "Sets the scene's first and last frame (`start`, `end`) and its `fps`. Supply both `ids` and `scale` to retime active curves around `start`.",
    ),
    // Physics: what the simulation moves, and its motion as keys.
    kept(
        "physics.world.set",
        Names::Scene,
        "Changes the physics world: `gravity` [x, y, z] in m/s², the frames it simulates (`frameStart`, `frameEnd`), `substeps` and `iterations` (more hold a pile steadier), `timeScale`.",
    ),
    kept(
        "physics.rigidBody.add",
        Names::Objects,
        "Makes the meshes `ids` rigid bodies, or changes those that are: `kind` active (the simulation moves them) or passive (others fall on them), with `shape` (mesh for uneven ground, passive only), `mass`, `friction`, `restitution`, damping. physics.bakeToKeys simulates them.",
    ),
    kept("physics.rigidBody.remove", Names::Objects, "Makes the objects `ids` rigid bodies no more; keys physics.bakeToKeys gave them stay."),
    kept(
        "physics.constraint.connect",
        Names::Objects,
        "Joins the rigid bodies `ids` one to the next, in order, each pair with a constraint of `kind` on a new empty halfway between them, and answers the empties' `ids`: place and turn one with object.transform, change its settings with physics.constraint.add.",
    ),
    kept(
        "physics.constraint.add",
        Names::Objects,
        "Gives the objects `ids` (empties, as a rule) a rigid body constraint, or changes the one they have: `kind`, the two bodies `object1` and `object2` it joins, limits, springs, motors, the impulse that breaks it. It acts at the object's place, along its axes: a hinge turns about its Z, a slider and a motor go along its X.",
    ),
    kept("physics.constraint.remove", Names::Objects, "Takes the rigid body constraints off the objects `ids`; the objects stay."),
    kept(
        "physics.field.new",
        Names::Scene,
        "Adds an empty with a force field and answers its `id`: `kind` force (away from it, towards it with a negative `strength`), wind (along its Z: turn it with `rotation`), vortex (round its Z), turbulence or drag. It acts on rigid bodies, cloth and soft bodies while they are simulated.",
    ),
    kept("physics.field.add", Names::Objects, "Gives the objects `ids` a force field, or changes the one they have; see physics.field.new."),
    kept("physics.field.remove", Names::Objects, "Takes the force fields off the objects `ids`; the objects stay."),
    kept(
        "physics.cloth.add",
        Names::Objects,
        "Makes the meshes `ids` cloth, or changes those that are: it falls, folds and lies on the objects with physics.collision.add. It needs vertices to fold at (mesh.add grid with subdivisions). `pinGroup`, a group of vertexGroup.assign, stays where it is: a flag on its pole, a curtain on its rail. `effectorWeights` say how much gravity and each kind of force field act on it. physics.bakeToKeys simulates it.",
    ),
    kept("physics.cloth.remove", Names::Objects, "Makes the meshes `ids` cloth no more; shapes physics.bakeToKeys gave them stay."),
    kept(
        "physics.softBody.add",
        Names::Objects,
        "Makes the meshes `ids` soft bodies, or changes those that are: they wobble, sag and spring back. With `goal` on (as it is at first) every vertex is drawn to where the mesh has it, by `goalDefault`; off, the body falls freely. `effectorWeights` say how much gravity and each kind of force field act on them. physics.bakeToKeys simulates them.",
    ),
    kept("physics.softBody.remove", Names::Objects, "Makes the meshes `ids` soft bodies no more; shapes physics.bakeToKeys gave them stay."),
    kept(
        "physics.collision.add",
        Names::Objects,
        "Makes cloth and soft bodies stop at the meshes `ids`, or changes how; rigid bodies stop at rigid bodies.",
    ),
    kept("physics.collision.remove", Names::Objects, "Lets cloth and soft bodies pass through the meshes `ids`."),
    kept(
        "vertexGroup.assign",
        Names::Object,
        "Gives `vertices` of mesh `id` the weight `weight` (1) in its vertex group `name`, made when it has none of that name; 0 takes them out. A cloth's `pinGroup` and a soft body's `goalGroup` name one.",
    ),
    kept("vertexGroup.remove", Names::Object, "Removes the vertex group `name` of mesh `id`."),
    kept(
        "physics.bakeToKeys",
        Names::Objects,
        "Simulates the physics over its world's frames and keys what it does to `ids`, or to everything it moves: an active rigid body's `location` and `rotation` (read in scene_inspect's `animation.channels`), and the shapes of cloth and soft bodies as shape keys. The keys are saved, rendered and exported. The bodies end as passive ones moved by their keys, cloth and soft bodies as plain meshes; to simulate again, add them again.",
    ),
    // Compound moves, each one undo step from a given frame.
    timed(
        "object.drop",
        Names::Objects,
        "start",
        "Keys `ids` falling in from `height` metres above where they rest at frame `start`, over `duration` frames, with an optional `bounce` and a squash as they land.",
    ),
    timed(
        "object.hop",
        Names::Objects,
        "start",
        "Keys `ids` hopping on an arc from where they are at frame `start` to `to` (a point, or an object id to land on) over `duration` frames.",
    ),
    timed(
        "object.gather",
        Names::Objects,
        "start",
        "Keys `ids` swirling in from where they are at frame `start` to a ring of `radius` round `center` (a point, or an object id), `stagger` frames apart.",
    ),
    timed(
        "object.wave",
        Names::Objects,
        "start",
        "Keys a wave running out from `origin` (a point, or an object id) at frame `start` over `ids`: each bumps in size (`property` scale) or switches its material's base colour to `color`.",
    ),
    timed(
        "object.pop",
        Names::Objects,
        "start",
        "Keys `ids` growing from nothing to their size with an overshoot from frame `start`, `stagger` frames apart.",
    ),
    timed(
        "camera.move",
        Names::Camera,
        "start",
        "Keys a preset move of camera `id` round `target` (a point, or an object id) from frame `start` for `duration` frames.",
    ),
    timed("camera.shake", Names::Camera, "frame", "Adds a decaying shake to camera `id` from frame `frame` on."),
    timed("camera.handheld", Names::Camera, "start", "Adds a slow handheld float to camera `id` from frame `start` to `end`."),
    kept(
        "light.studio",
        Names::Scene,
        "Builds or updates a three-point light rig aimed at `target` (a point, or an object id) and answers the lights' `ids`.",
    ),
    // Comments and undo.
    kept("comment.list", Names::Scene, "Lists the comment threads."),
    kept("comment.add", Names::Scene, "Adds a comment thread at `anchor` and answers its `id`."),
    kept("comment.reply", Names::Scene, "Replies to thread `id`."),
    kept("comment.edit", Names::Scene, "Changes the text of your comment `id`."),
    kept("comment.resolve", Names::Scene, "Resolves thread `id` (or opens it again with `resolved: false`)."),
    kept("comment.move", Names::Scene, "Puts thread `id` at another `anchor`."),
    kept("comment.delete", Names::Scene, "Deletes comment `id`, or thread `id` with all of its comments."),
    kept("edit.undo", Names::Scene, "Takes back your last step, leaving others' steps in place."),
    kept("edit.redo", Names::Scene, "Applies again the step your last undo took back."),
];

fn kept_of(command: &str) -> Option<&'static Kept> {
    KEPT.iter().find(|kept| kept.id == command)
}

/// How `kept` names what it acts on, by the editor's schema: an element command whose editor's
/// form names no `elements` acts on whole meshes (`ids`).
fn names_of(doc: &SceneDocument, kept: &Kept) -> Names {
    if kept.names != Names::Elements {
        return kept.names;
    }
    match crate::commands::schema_of(doc, kept.id).map(crate::params::parameters) {
        Some(properties) if properties.get("elements").is_none() && properties.get("objects").is_some() => Names::Objects,
        Some(properties) if properties.get("elements").is_none() && properties.get("object").is_some() => Names::Object,
        _ => Names::Elements,
    }
}

/// The commands an agent runs.
pub fn kept_commands() -> impl Iterator<Item = &'static str> {
    KEPT.iter().map(|kept| kept.id)
}

/// Commands only an agent's set has: one per kind of thing made, one change of an object's own
/// members, one key with its value. The editor's menus have their own.
pub(crate) static SPECS: &[Spec] = &[
    spec("mesh.add", "Add Mesh", &[], None, true, Needs::Always, mesh_add_schema),
    spec("light.add", "Add Light", &[], None, true, Needs::Always, light_add_schema),
    spec("camera.add", "Add Camera", &[], None, true, Needs::Always, camera_add_schema),
    spec("empty.add", "Add Empty", &[], None, true, Needs::Always, empty_add_schema),
    spec("curve.add", "Add Curve", &[], None, true, Needs::Always, curve_add_schema),
    spec("text.add", "Add Text", &[], None, true, Needs::Always, text_add_schema),
    spec("lattice.add", "Add Lattice", &[], None, true, Needs::Always, lattice_add_schema),
    spec("object.set", "Set Object", &[], None, true, Needs::Always, object_set_schema),
    spec("animation.setKey", "Set Key", &[], None, true, Needs::Always, set_key_schema),
];

fn placement(fields: &mut Vec<(&'static str, Value)>) {
    fields.push(("location", s::vec3_quantity("Where it goes, in metres", "m")));
    fields.push(("rotation", s::vec3_quantity("Rotation in degrees, XYZ Euler", "deg")));
    fields.push(("scale", s::vec3("Scale")));
    fields.push(("name", s::string("Its name (a unique one is made from the kind when left out)")));
    fields.push(("parent", s::object("The object it hangs from")));
}

fn material_ref() -> Value {
    json!({ "oneOf": [{ "type": "integer", "description": "the material's id" }, { "type": "null" }], "description": "Its material" })
}

const SHAPES: [&str; 10] = ["plane", "cube", "circle", "uvSphere", "icoSphere", "cylinder", "cone", "torus", "grid", "backdrop"];

fn mesh_add_schema() -> Value {
    let mut fields = vec![
        ("shape", s::required(s::choice("What to make", &SHAPES))),
        ("size", s::quantity("plane, cube, grid: side length in metres (2)", "m")),
        (
            "radius",
            s::quantity("circle, uvSphere, icoSphere, cylinder: radius in metres (1); backdrop: radius of the curve from floor to wall (3)", "m"),
        ),
        ("vertices", s::integer("circle, cylinder, cone: vertices around (32)")),
        ("fill", s::choice("circle, cylinder, cone: how the ends are closed", &["nothing", "ngon", "triangleFan"])),
        ("segments", s::integer("uvSphere: segments around (32); backdrop: segments round the curve (16)")),
        ("rings", s::integer("uvSphere: rings from pole to pole (16)")),
        ("subdivisions", s::integer("icoSphere: subdivisions, 1 to 8 (2)")),
        ("depth", s::quantity("cylinder, cone: height in metres (2); backdrop: depth of the floor in front of the curve (10)", "m")),
        ("radius1", s::quantity("cone: bottom radius in metres (1)", "m")),
        ("radius2", s::quantity("cone: top radius in metres (0)", "m")),
        ("majorRadius", s::quantity("torus: ring radius in metres (1)", "m")),
        ("minorRadius", s::quantity("torus: tube radius in metres (0.25)", "m")),
        ("majorSegments", s::integer("torus: segments around the ring (48)")),
        ("minorSegments", s::integer("torus: segments around the tube (12)")),
        ("xSubdivisions", s::integer("grid: faces along X (10)")),
        ("ySubdivisions", s::integer("grid: faces along Y (10)")),
        ("width", s::quantity("backdrop: width in metres (20)", "m")),
        ("height", s::quantity("backdrop: height of the wall in metres (8)", "m")),
        ("material", material_ref()),
    ];
    placement(&mut fields);
    s::of(fields)
}

fn light_add_schema() -> Value {
    let mut fields = vec![
        ("lightKind", s::choice("Which light (point)", &["point", "sun", "spot", "area"])),
        ("color", s::color("Colour")),
        ("power", s::quantity("Watts (W/m² for a sun)", "W")),
        ("radius", s::quantity(crate::commands::LIGHT_SIZE, "m")),
        ("spotSize", s::quantity("Spot cone angle in degrees", "deg")),
    ];
    fields.extend(crate::commands::light_shape());
    placement(&mut fields);
    s::of(fields)
}

fn camera_add_schema() -> Value {
    let mut fields = vec![("lens", s::quantity("Focal length in metres, 0.001 to 5 (0.05)", "m"))];
    placement(&mut fields);
    s::of(fields)
}

fn empty_add_schema() -> Value {
    let mut fields = vec![("size", s::quantity("Axis length in metres (1)", "m"))];
    placement(&mut fields);
    s::of(fields)
}

fn curve_add_schema() -> Value {
    let mut fields = vec![
        ("shape", s::required(s::choice("What to make", &["bezier", "circle", "path"]))),
        ("radius", s::quantity("Size in metres: a bezier spans twice this, a path four times this; a circle's radius (1)", "m")),
        ("material", material_ref()),
    ];
    placement(&mut fields);
    s::of(fields)
}

fn text_add_schema() -> Value {
    let mut fields: Vec<(&'static str, Value)> = crate::commands_curve::text_settings().into_iter().filter(|(name, _)| *name != "object").collect();
    fields.push(("material", material_ref()));
    placement(&mut fields);
    s::of(fields)
}

fn lattice_add_schema() -> Value {
    let mut fields = vec![(
        "resolution",
        json!({ "type": "object", "additionalProperties": false, "properties": { "u": { "type": "integer", "required": true }, "v": { "type": "integer", "required": true }, "w": { "type": "integer", "required": true } }, "description": "Points along U, V and W, each 1 to 64: {u, v, w}" }),
    )];
    placement(&mut fields);
    s::of(fields)
}

fn object_set_schema() -> Value {
    s::of(vec![
        ("objects", s::required(s::objects("The objects"))),
        ("name", s::string("A new name; with one object only")),
        ("hidden", s::boolean("Hidden in the viewport and renders")),
        (
            "castsShadow",
            s::boolean(
                "Whether they keep light from what is behind them; without, they are still drawn, lit and in the shadow of others. For a light, whether things cast a shadow in it",
            ),
        ),
        ("unseenBy", crate::commands::unseen_by()),
        ("color", s::color("Their own colour, which a material's Object Info node reads; white when never set")),
        ("material", material_ref()),
        ("lineArt", s::choice("How they take part in Freestyle lines", &["include", "occlusionOnly", "exclude"])),
        ("smooth", s::boolean("Meshes: smooth shading")),
        (
            "smoothAngle",
            json!({ "oneOf": [{ "type": "number" }, { "type": "null" }], "description": "Meshes: with smooth shading, edges sharper than this many degrees stay sharp, 0 to 180; null for none" }),
        ),
    ])
}

const KEYED: [&str; 8] = ["location", "rotation", "scale", "hidden", "power", "color", "lens", "baseColor"];

fn set_key_schema() -> Value {
    s::of(vec![
        ("object", s::required(s::object("What is keyed: an object; for baseColor a material"))),
        ("property", s::required(s::choice("What is keyed", &KEYED))),
        ("frame", s::required(s::integer_quantity("The frame of the key, a whole number", "frame"))),
        (
            "value",
            s::required(
                json!({ "oneOf": [{ "type": "array", "items": { "type": "number" } }, { "type": "number" }, { "type": "boolean" }, { "type": "object", "additionalProperties": true }], "description": "The value at that frame: [x, y, z] for location (metres), rotation (degrees) and scale; true or false for hidden; a number for power (W) and lens (metres); a colour {rgbFloat: [r, g, b]} for color and baseColor" }),
            ),
        ),
        ("interpolation", s::choice("How the value moves on to the next key (bezier)", &["bezier", "linear", "constant"])),
    ])
}

// ---------------------------------------------------------------------------------------------
// What the agent's commands do (in the editor's forms, ids as numbers)

/// Runs a command of [`SPECS`]; `None` for every other command.
pub(crate) fn run_change(doc: &mut SceneDocument, command: &str, params: &Value) -> Option<Result<Value, String>> {
    Some(match command {
        "mesh.add" => mesh_add(doc, params),
        "light.add" => made(doc, "object.addLight", params, &["lightKind", "color", "power"], |doc, id, params| {
            let mut rest = Map::new();
            for key in ["radius", "spotSize", "angle", "spotBlend", "height", "round", "softFalloff"] {
                if let Some(value) = params.get(key).filter(|value| !value.is_null()) {
                    rest.insert(key.into(), value.clone());
                }
            }
            if !rest.is_empty() {
                rest.insert("object".into(), json!(id));
                change(doc, "light.set", &Value::Object(rest))?;
            }
            Ok(())
        }),
        "camera.add" => made(doc, "object.addCamera", params, &["lens"], |_, _, _| Ok(())),
        "empty.add" => made(doc, "object.addEmpty", params, &["size"], |_, _, _| Ok(())),
        "curve.add" => {
            let internal = match params::string(params, "shape") {
                Ok(Some("bezier")) => "object.addCurveBezier",
                Ok(Some("circle")) => "object.addCurveCircle",
                Ok(Some("path")) => "object.addCurvePath",
                Ok(other) => {
                    return Some(Err(bad(format!(
                        "`shape` got {}: it is bezier, circle or path",
                        other.map_or_else(|| "nothing".into(), |shape| format!("`{shape}`"))
                    ))));
                }
                Err(error) => return Some(Err(error)),
            };
            made(doc, internal, params, &["radius"], |_, _, _| Ok(()))
        }
        "text.add" => {
            let keys: Vec<&str> = params.as_object().map(|members| members.keys().map(String::as_str).collect()).unwrap_or_default();
            let own: Vec<&str> =
                keys.into_iter().filter(|key| !matches!(*key, "location" | "rotation" | "scale" | "name" | "parent" | "material")).collect();
            made(doc, "object.addText", params, &own, |_, _, _| Ok(()))
        }
        "lattice.add" => made(doc, "object.addLattice", params, &["resolution"], |_, _, _| Ok(())),
        "object.set" => object_set(doc, params),
        "animation.setKey" => set_key(doc, params),
        _ => return None,
    })
}

/// Runs the editor's command `internal` as a part of the running step (no step of its own).
fn change(doc: &mut SceneDocument, internal: &str, params: &Value) -> Result<Value, String> {
    match internal {
        "object.addCurveBezier" | "object.addCurveCircle" | "object.addCurvePath" | "object.addText" => {
            crate::commands_curve::run_change(doc, internal, params)
        }
        "object.addLattice" => crate::commands_lattice::run_change(doc, internal, params),
        // A primitive is a new object whatever mode the person's editor is in (the editor's add
        // joins the mesh it edits).
        "object.addPlane"
        | "object.addCube"
        | "object.addCircle"
        | "object.addUvSphere"
        | "object.addIcoSphere"
        | "object.addCylinder"
        | "object.addCone"
        | "object.addTorus"
        | "object.addGrid" => {
            let shape = crate::commands::primitive(internal, params)?;
            let mesh = shape.build().map_err(|error| error.to_string())?;
            crate::commands::add_object(doc, shape.display_name(), ObjectData::mesh(mesh), params)
        }
        _ => crate::commands::run_change(doc, internal, params),
    }
}

/// Runs the editor's add command `internal` with the placement, the name and `own` members of
/// `params`, then `then`, then gives the new object its `parent` and `material`: `{object}`.
fn made(
    doc: &mut SceneDocument,
    internal: &str,
    params: &Value,
    own: &[&str],
    then: impl FnOnce(&mut SceneDocument, Id, &Value) -> Result<(), String>,
) -> Result<Value, String> {
    let mut given = Map::new();
    for key in own.iter().copied().chain(["location", "rotation", "scale", "name"]) {
        if let Some(value) = params.get(key).filter(|value| !value.is_null()) {
            given.insert(key.into(), value.clone());
        }
    }
    let answer = change(doc, internal, &Value::Object(given))?;
    let id = answer
        .get("object")
        .and_then(Value::as_u64)
        .and_then(|id| Id::try_from(id).ok())
        .ok_or_else(|| "failed: the object was not made".to_string())?;
    then(doc, id, params)?;
    if let Some(parent) = params.get("parent").filter(|value| !value.is_null()) {
        let parent = params::resolve(&doc.scene, parent)?;
        doc.scene.set_parent(id, Some(parent)).map_err(|error| bad(error.to_string()))?;
    }
    if let Some(material) = params.get("material").filter(|value| !value.is_null()) {
        let material = crate::commands::material_ref_value(&doc.scene, material)?;
        let object = doc.scene.object_mut(id).map_err(|error| error.to_string())?;
        if !object.has_geometry() {
            return Err(bad(format!("{} has no surface to give a material", object.name)));
        }
        object.material = Some(material);
    }
    Ok(json!({ "object": id }))
}

fn mesh_add(doc: &mut SceneDocument, params: &Value) -> Result<Value, String> {
    let shape = params::string(params, "shape")?;
    let internal = match shape {
        Some("plane") => "object.addPlane",
        Some("cube") => "object.addCube",
        Some("circle") => "object.addCircle",
        Some("uvSphere") => "object.addUvSphere",
        Some("icoSphere") => "object.addIcoSphere",
        Some("cylinder") => "object.addCylinder",
        Some("cone") => "object.addCone",
        Some("torus") => "object.addTorus",
        Some("grid") => "object.addGrid",
        Some("backdrop") => "object.addBackdrop",
        other => {
            return Err(bad(format!(
                "`shape` got {}: it is one of {}",
                other.map_or_else(|| "nothing".into(), |shape| format!("`{shape}`")),
                SHAPES.join(", ")
            )));
        }
    };
    // The members the shape takes; a member of another shape is refused, not ignored.
    let takes: &[&str] = match shape.unwrap_or_default() {
        "plane" | "cube" => &["size"],
        "grid" => &["size", "xSubdivisions", "ySubdivisions"],
        "circle" => &["radius", "vertices", "fill"],
        "uvSphere" => &["radius", "segments", "rings"],
        "icoSphere" => &["radius", "subdivisions"],
        "cylinder" => &["radius", "depth", "vertices", "fill"],
        "cone" => &["radius1", "radius2", "depth", "vertices", "fill"],
        "torus" => &["majorRadius", "minorRadius", "majorSegments", "minorSegments"],
        _ => &["width", "depth", "height", "radius", "segments"],
    };
    let shared = ["shape", "location", "rotation", "scale", "name", "parent", "material"];
    if let Some(members) = params.as_object()
        && let Some(other) = members.keys().find(|key| !takes.contains(&key.as_str()) && !shared.contains(&key.as_str()))
    {
        return Err(bad(format!(
            "`{other}` is no member of a {} mesh: it takes {}",
            shape.unwrap_or_default(),
            takes.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", ")
        )));
    }
    made(doc, internal, params, takes, |_, _, _| Ok(()))
}

fn object_set(doc: &mut SceneDocument, params: &Value) -> Result<Value, String> {
    let ids = params::objects(&doc.scene, params, "objects")?.filter(|ids| !ids.is_empty()).ok_or_else(|| bad("`ids` is required"))?;
    let name = params::string(params, "name")?.map(str::trim);
    let hidden = params::boolean(params, "hidden")?;
    let casts_shadow = params::boolean(params, "castsShadow")?;
    let unseen = crate::commands::unseen_param(params)?;
    let color = params::color(params, "color")?;
    let line_art = match params::string(params, "lineArt")? {
        Some(name) => Some(
            kition_scene_model::LineArtUsage::from_name(name)
                .ok_or_else(|| bad(format!("`lineArt` is include, occlusionOnly or exclude, not {name}")))?,
        ),
        None => None,
    };
    let material = match params.get("material") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(Some(crate::commands::material_ref_value(&doc.scene, value)?)),
    };
    let smooth = params::boolean(params, "smooth")?;
    let smooth_angle = match params.get("smoothAngle") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(_) => {
            let degrees = params::need_number(params, "smoothAngle")?;
            if !(0.0..=180.0).contains(&degrees) {
                return Err(bad("`smoothAngle` is between 0 and 180 degrees"));
            }
            Some(Some(degrees))
        }
    };
    if name.is_some() && ids.len() != 1 {
        return Err(bad("`name` names one object: give it with one id, {ids: [one id], name}"));
    }
    if name.is_some_and(str::is_empty) {
        return Err(bad("`name` is empty"));
    }
    if name.is_none()
        && hidden.is_none()
        && casts_shadow.is_none()
        && unseen.is_none()
        && color.is_none()
        && line_art.is_none()
        && material.is_none()
        && smooth.is_none()
        && smooth_angle.is_none()
    {
        return Err(bad("give at least one of `name`, `hidden`, `castsShadow`, `unseenBy`, `color`, `material`, `lineArt`, `smooth`, `smoothAngle`"));
    }
    for id in &ids {
        if let Some(name) = name {
            let unique = if doc.scene.object_named(name).is_some_and(|object| object.id != *id) {
                doc.scene.unique_object_name(name)
            } else {
                name.to_string()
            };
            doc.scene.object_mut(*id).map_err(|error| error.to_string())?.name = unique;
        }
        let object = doc.scene.object_mut(*id).map_err(|error| error.to_string())?;
        if let Some(hidden) = hidden {
            object.hidden = hidden;
        }
        if let Some(casts) = casts_shadow {
            object.casts_shadow = casts;
        }
        object.unseen = unseen.unwrap_or(object.unseen);
        object.color = color.unwrap_or(object.color);
        if let Some(usage) = line_art {
            object.line_art = usage;
        }
        if let Some(material) = material {
            if material.is_some() && !object.has_geometry() {
                return Err(bad(format!("{} has no surface to give a material", object.name)));
            }
            object.material = material;
        }
        if smooth.is_some() || smooth_angle.is_some() {
            let label = object.name.clone();
            let mesh = object.mesh_mut().ok_or_else(|| bad(format!("{label} is not a mesh: `smooth` and `smoothAngle` are a mesh's")))?;
            // Shading asked for takes the place of normals the corners brought with them.
            mesh.own_normals = None;
            if let Some(smooth) = smooth {
                mesh.smooth = smooth;
            }
            if let Some(angle) = smooth_angle {
                mesh.smooth_angle = angle;
                if angle.is_some() {
                    mesh.smooth = true;
                }
            }
        }
    }
    Ok(json!({ "objects": ids }))
}

fn set_key(doc: &mut SceneDocument, params: &Value) -> Result<Value, String> {
    let property_name = params::string(params, "property")?.ok_or_else(|| bad("`property` is required"))?;
    let property = Property::parse(property_name)
        .filter(|property| KEYED.contains(&property.name()))
        .ok_or_else(|| bad(format!("`property` got `{property_name}`: it is one of {}", KEYED.join(", "))))?;
    let frame = params
        .get("frame")
        .and_then(Value::as_i64)
        .filter(|frame| frame.unsigned_abs() <= 1_000_000)
        .ok_or_else(|| bad("`frame` is a whole frame number"))?;
    let target = params.get("object").ok_or_else(|| bad("`id` is required"))?;
    let target = if property.on_material() { crate::commands::material_ref_value(&doc.scene, target)? } else { params::resolve(&doc.scene, target)? };
    let value = params.get("value").ok_or_else(|| bad("`value` is required"))?;
    let values: Vec<f32> = match property {
        Property::Location | Property::Rotation | Property::Scale => params::vec3(params, "value")?
            .map(|value| value.to_array().to_vec())
            .ok_or_else(|| bad(format!("`value` of {property_name} is [x, y, z]")))?,
        Property::Hidden => vec![if value.as_bool().ok_or_else(|| bad("`value` of hidden is true or false"))? { 1.0 } else { 0.0 }],
        Property::Color | Property::BaseColor => {
            let read = if property == Property::Color { params::radiance } else { params::color };
            let [r, g, b, a] = read(params, "value")?.ok_or_else(|| bad("`value` is a colour"))?;
            if property == Property::Color { vec![r, g, b] } else { vec![r, g, b, a] }
        }
        // A lens key out of range is refused, not clamped when the animation plays.
        Property::Lens => vec![
            params::metres_in(params, "value", kition_scene_model::scene::LENS_RANGE, crate::commands::LENS_IS)?
                .ok_or_else(|| bad("`value` is required"))?,
        ],
        _ => vec![params::need_number(params, "value")?],
    };
    // Whether the target has the property at all (a cube has no power).
    if kition_scene_model::animation::read_at(&doc.scene, target, property, 0, "").is_none() {
        return Err(bad(format!(
            "{} has no {property_name} to key",
            doc.scene.object(target).map(|object| object.name.clone()).unwrap_or_else(|_| "it".into())
        )));
    }
    let interpolation = match params::string(params, "interpolation")? {
        Some(name) => Interpolation::parse(name).ok_or_else(|| bad("`interpolation` is bezier, linear or constant"))?,
        None if property == Property::Hidden => Interpolation::Constant,
        None => Interpolation::Bezier,
    };
    if (0..property.components()).any(|index| doc.scene.driver_of(target, property, index, "").is_some()) {
        return Err(bad(format!("a driver sets this {property_name}; it takes no keys")));
    }
    let frame = frame as f32;
    let mine = |channel: &kition_scene_model::Channel| channel.target == target && channel.property == property && channel.path.is_empty();
    // The interpolation the inspected key at this frame shows (its first component's), when there
    // is a key: the call then edits that key.
    let shown = doc.scene.animation.channels.iter().filter(|channel| mine(channel)).find_map(|channel| key_at(channel, frame));
    let mut written = 0;
    for (index, value) in values.iter().enumerate() {
        let index = index as u8;
        let own =
            doc.scene.animation.channels.iter().find(|channel| mine(channel) && channel.index == index).and_then(|channel| key_at(channel, frame));
        // An inspected key fills in the components that have no key at its frame. Given back as
        // they were read they get none: a key there would reshape the curve (a longer cycle).
        if shown.is_some() && own.is_none() && (component_at(&doc.scene, target, property, index, frame) - value).abs() <= 1e-5 * value.abs().max(1.0)
        {
            continue;
        }
        // Components keyed with different interpolations show the first one's: given back, each
        // keeps its own.
        let interpolation = own.filter(|_| shown == Some(interpolation)).unwrap_or(interpolation);
        written += 1;
        let channels = &mut doc.scene.animation.channels;
        match channels
            .iter_mut()
            .find(|channel| channel.target == target && channel.property == property && channel.index == index && channel.path.is_empty())
        {
            Some(channel) => {
                channel.insert(frame, *value, interpolation);
                if let Some(key) = channel.keys.iter_mut().find(|key| (key.frame - frame).abs() <= 1e-4) {
                    key.interpolation = interpolation;
                }
            }
            None => channels.push(kition_scene_model::Channel {
                target,
                property,
                index,
                path: String::new(),
                keys: vec![kition_scene_model::Keyframe { frame, value: *value, interpolation }],
                driver: None,
                modifiers: Vec::new(),
            }),
        }
    }
    let current = doc.scene.animation.timeline.frame as f32;
    doc.scene.go_to_frame(current);
    Ok(json!({ "keys": written }))
}

/// The interpolation of the channel's key at `frame`, if it has one there.
fn key_at(channel: &kition_scene_model::Channel, frame: f32) -> Option<Interpolation> {
    channel.keys.iter().find(|key| (key.frame - frame).abs() <= 1e-4).map(|key| key.interpolation)
}

/// A component's authored value at `frame`: its keys' curve before its modifiers (playback applies
/// those), the scene's value where it has no keys.
fn component_at(scene: &Scene, target: Id, property: Property, index: u8, frame: f32) -> f32 {
    scene
        .animation
        .channels
        .iter()
        .find(|channel| {
            channel.target == target && channel.property == property && channel.index == index && channel.path.is_empty() && channel.driver.is_none()
        })
        .and_then(|channel| {
            let cyclic = kition_scene_model::fmodifier::cyclic(&channel.modifiers);
            kition_scene_model::animation::curve_value(&channel.keys, property, frame, cyclic)
        })
        .or_else(|| kition_scene_model::animation::read(scene, target, property, index))
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------------------------------------
// The agent's call

/// What `command` is for an agent: its kept form, or `None` when the agent does not run it.
pub(crate) fn offered(command: &str) -> bool {
    kept_of(command).is_some()
}

/// The commands Kition's tools run on an agent's connection and close to the agent's own steps
/// (`kition_kit::schema::AGENT_CLOSED` without its parameters): the inspect tool's read and
/// preview, the export tool's file.
pub fn shared_commands() -> impl Iterator<Item = &'static str> {
    kition_kit::schema::AGENT_CLOSED.iter().copied().filter(|command| !command.contains('#'))
}

/// Refuses an agent's `command` of the catalogue unless it is offered to agents
/// ([`kept_commands`]) or one of [`shared_commands`]: the kit's own check is an allow-list, so a
/// command new to the kit is a person's until it is offered. A name that is no command is left to
/// fail as unknown.
pub(crate) fn refuse_unoffered(doc: &SceneDocument, command: &str) -> Result<(), String> {
    if offered(command) || shared_commands().any(|shared| shared == command) || !crate::commands::is_command(doc, command) {
        return Ok(());
    }
    Err(format!("invalid-params: `{command}` is not offered to agents; scene_commands lists the commands an agent runs"))
}

/// Whether a call of a person's names its objects in the agent's form (`id`, `ids`, `delta`):
/// the one form every caller may write (a diagnostic's `fix` is written so).
pub(crate) fn in_agent_form(doc: &SceneDocument, command: &str, params: &Value) -> bool {
    let Some(kept) = kept_of(command).filter(|kept| !kept.id.starts_with("comment.")) else { return false };
    let internal = crate::commands::schema_of(doc, kept.id).map(crate::params::parameters).cloned().unwrap_or(Value::Null);
    params
        .as_object()
        .is_some_and(|given| given.keys().any(|key| matches!(key.as_str(), "id" | "ids" | "delta" | "socket") && internal.get(key).is_none()))
}

/// Runs an agent's `command`: checks its parameters against the agent's form, writes them into
/// the editor's, runs it as one step, and answers in the agent's form. A command the agent is not
/// offered runs as it is (Kition's tools refuse an agent's step that names one; the host's own
/// calls on the agent's connection, a preview or an export, still run).
pub(crate) fn execute(doc: &mut SceneDocument, command: &str, params: &Value) -> Result<Value, String> {
    let Some(kept) = kept_of(command).filter(|kept| !kept.id.starts_with("comment.")) else {
        return crate::commands::execute(doc, command, params);
    };
    let internal_command = internal_command(kept, params);
    let mut internal = translate(doc, kept, params)?;
    // Only an editor action assigns to the selection. Agents assign through object.set or on creation.
    if kept.id == "material.new" {
        put(&mut internal, "assign", Value::Bool(false));
    }
    let answer = crate::commands::execute(doc, internal_command, &internal)?;
    Ok(answer_of(doc, kept, &internal, answer))
}

/// The editor's command an agent's call runs: `object.parent` with `parent: null` takes the
/// objects off their parent. Deleting without a frame clears just the named property.
fn internal_command(kept: &Kept, params: &Value) -> &'static str {
    match kept.id {
        "object.parent" if params.get("parent").is_some_and(Value::is_null) => "object.clearParent",
        "animation.deleteKey" if params.get("frame").is_none() => "animation.clear",
        _ => kept.id,
    }
}

/// The agent's parameters of `kept` in the editor's form, refusing every other spelling.
fn translate(doc: &SceneDocument, kept: &Kept, params: &Value) -> Result<Value, String> {
    let scene = &doc.scene;
    let empty = Map::new();
    let Some(given) = params.as_object().or_else(|| params.is_null().then_some(&empty)) else {
        return Err(bad("the parameters are an object"));
    };
    let schema = agent_schema(doc, kept);
    let properties = schema.as_object().cloned().unwrap_or_default();
    // Every key the agent's form has; none other (the editor's `object`, `objects`, `pick`,
    // `elements`, `index`, `rename` included).
    if let Some(unknown) = given.keys().find(|key| !properties.contains_key(*key)) {
        let mut known: Vec<&String> = properties.keys().collect();
        known.sort();
        return Err(bad(format!(
            "`{unknown}` is no parameter of {} for an agent: it takes {}",
            kept.id,
            known.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", ")
        )));
    }
    for (key, node) in &properties {
        if node.get("required").and_then(Value::as_bool) == Some(true) && given.get(key).is_none_or(Value::is_null) {
            return Err(bad(format!("`{key}` is required: {}", node.get("description").and_then(Value::as_str).unwrap_or_default())));
        }
    }
    if kept.id == "frame.range" && given.contains_key("ids") != given.contains_key("scale") {
        return Err(bad("retiming requires both `ids` and `scale`"));
    }
    let internal_schema = crate::commands::schema_of(doc, internal_command(kept, params)).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    let mut elements = Map::new();
    for (key, value) in given {
        let node = properties.get(key).unwrap_or(&Value::Null);
        match (key.as_str(), names_of(doc, kept)) {
            ("id", Names::Object) => {
                out.insert("object".into(), json!(parse(scene, value, Kind::Object, "id")?));
            }
            ("id", Names::Camera) => {
                out.insert("camera".into(), json!(parse(scene, value, Kind::Object, "id")?));
            }
            ("ids", Names::Objects) => {
                out.insert("objects".into(), json!(parse_list(scene, value, Kind::Object, "ids")?));
            }
            ("id", Names::Material) => {
                out.insert("material".into(), json!(parse(scene, value, Kind::Material, "id")?));
            }
            ("users", Names::Material) if kept.id == "material.set" => {
                // An inspection includes this count. Only object assignments can change it.
                if value.as_f64().is_none_or(|count| count < 0.0 || count.fract() != 0.0) {
                    return Err(bad(format!("`users` got {value}: it is a whole number from 0, as scene_inspect reads it")));
                }
            }
            ("id", Names::Modifier) => {
                let key = parse(scene, value, Kind::Modifier, "id")?;
                let (object, index) = scene.modifier_by_key(key).ok_or_else(|| format!("not-found: no modifier {value}"))?;
                out.insert("object".into(), json!(object));
                out.insert("index".into(), json!(index));
            }
            ("id", Names::Group) => {
                out.insert("group".into(), json!(parse(scene, value, Kind::NodeGroup, "id")?));
            }
            ("id", Names::Node) => {
                let node = parse(scene, value, Kind::Node, "id")?;
                out.insert("node".into(), json!(node));
                in_group(scene, &mut out, "id", &[node])?;
            }
            ("ids", Names::Nodes) => {
                let nodes = parse_list(scene, value, Kind::Node, "ids")?;
                in_group(scene, &mut out, "ids", &nodes)?;
                out.insert("nodes".into(), json!(nodes));
            }
            ("socket", Names::Node) => {
                out.insert("id".into(), value.clone());
            }
            ("value" | "values" | "default" | "inputs", _) if holds_node_values(kept.id, key) => {}
            ("id", Names::Elements) => {
                elements.insert("object".into(), json!(parse(scene, value, Kind::Object, "id")?));
            }
            ("vertices" | "faces", Names::Elements) if !has(&internal_schema, key) => {
                elements.insert(key.clone(), value.clone());
            }
            ("name", Names::Modifier) => {
                out.insert("rename".into(), value.clone());
            }
            ("id", _) if kept.id == "animation.setKey" => {
                out.insert("object".into(), json!(keyed(scene, value)?));
            }
            ("value", _) if kept.id == "animation.setKey" => {
                let property = given.get("property").and_then(Value::as_str).unwrap_or_default();
                let value = match property {
                    "color" | "baseColor" => color_in(value, "value")?,
                    "location" | "rotation" | "scale" => {
                        vector(value, "value")?;
                        value.clone()
                    }
                    _ => value.clone(),
                };
                out.insert("value".into(), value);
            }
            ("id", _) if kept.id == "animation.deleteKey" => {
                let kind = if given.get("property").and_then(Value::as_str) == Some("baseColor") { Kind::Material } else { Kind::Object };
                out.insert("objects".into(), json!([parse(scene, value, kind, "id")?]));
            }
            ("property", _) if kept.id == "animation.deleteKey" => {
                out.insert("properties".into(), json!([value]));
            }
            ("to", Names::Modifier) => {
                let to =
                    value.as_u64().filter(|to| *to >= 1).ok_or_else(|| bad(format!("`to` got {value}: a place in the stack, counted from 1")))?;
                out.insert("to".into(), json!(to - 1));
            }
            ("delta", _) if kept.id == "edit.duplicate" => {
                vector(value, "delta")?;
                out.insert("offset".into(), value.clone());
            }
            _ => {
                out.insert(key.clone(), value_in(scene, key, node, value)?);
            }
        }
    }
    if !elements.is_empty() {
        out.insert("elements".into(), Value::Object(elements));
    }
    if names_of(doc, kept) == Names::Link {
        let ends: Vec<Id> = ["from", "to"].iter().filter_map(|end| out.get(*end)?.as_u64()).filter_map(|id| Id::try_from(id).ok()).collect();
        in_group(scene, &mut out, "to", &ends)?;
    }
    if kept.id == "node.setValue" && !given.contains_key("value") {
        return Err(bad("`value` is required: what the input or setting becomes; null puts back its default"));
    }
    // What a node's or a modifier's value names or colours is known by its socket.
    for key in ["value", "values", "default", "inputs"] {
        if let Some(value) = given.get(key).filter(|_| holds_node_values(kept.id, key)) {
            let value = node_values_in(scene, kept.id, key, &out, value)?;
            out.insert(key.into(), value);
        }
    }
    // `parent: null` runs object.clearParent, which takes the objects alone.
    if kept.id == "object.parent" && given.get("parent").is_some_and(Value::is_null) {
        out.remove("parent");
    }
    if let Some(when) = kept.when
        && given.get(when).is_none_or(Value::is_null)
    {
        return Err(bad(format!("`{when}` is required: the frame it starts on, a whole number")));
    }
    Ok(Value::Object(out))
}

/// Gives `out` the `group` the nodes `nodes` (the parameter `param`) are in: one group.
fn in_group(scene: &Scene, out: &mut Map<String, Value>, param: &str, nodes: &[Id]) -> Result<(), String> {
    let mut group: Option<Id> = None;
    for node in nodes {
        // Only the guard asks about a node the scene no longer has.
        let Some(of) = scene.node_groups.iter().find(|group| group.node(*node).is_some()).map(|group| group.id) else { continue };
        if group.is_some_and(|group| group != of) {
            return Err(bad(format!("`{param}` got node:{node}, a node of nodeGroup:{of}: the nodes of one call are of one group")));
        }
        group = Some(of);
    }
    if let Some(group) = group {
        out.insert("group".into(), json!(group));
    }
    Ok(())
}

/// Whether `command`'s parameter `key` holds values of a node or of a node group's inputs.
fn holds_node_values(command: &str, key: &str) -> bool {
    matches!(
        (command, key),
        ("node.setValue", "value")
            | ("node.addNode" | "node.newGroup", "values")
            | ("node.addInput", "default")
            | ("modifier.add" | "modifier.set", "inputs")
    )
}

/// `value`, the parameter `param` of `command` (see [`holds_node_values`]), in the editor's form;
/// `out` has the rest of the parameters so.
fn node_values_in(scene: &Scene, command: &str, param: &str, out: &Map<String, Value>, value: &Value) -> Result<Value, String> {
    let id = |key: &str| out.get(key).and_then(Value::as_u64).and_then(|id| Id::try_from(id).ok());
    let text = |key: &str| out.get(key).and_then(Value::as_str).unwrap_or_default();
    match command {
        "node.setValue" => {
            // A node the scene no longer has: its value's kind is not known (the guard refuses it).
            let Some((group, node)) = id("group").and_then(|group| scene.node_group(group)).and_then(|group| Some((group, group.node(id("node")?)?)))
            else {
                return Ok(value.clone());
            };
            socket_value_in(scene, commands_nodes::value_holds(group, &scene.node_groups, node, text("id")), param, value)
        }
        "node.addInput" => {
            let kind = serde_json::from_value(json!(text("kind"))).unwrap_or(SocketType::Any);
            socket_value_in(scene, commands_nodes::holds(kind), param, value)
        }
        "modifier.add" | "modifier.set" => {
            let current = id("object").zip(id("index")).and_then(|(object, index)| scene.object(object).ok()?.modifiers.get(index as usize));
            let group = id("group").or_else(|| match current.map(|modifier| &modifier.kind) {
                Some(ModifierKind::GeometryNodes { group, .. }) => *group,
                _ => None,
            });
            let sockets = group.and_then(|group| scene.node_group(group)).map(|group| group.inputs.as_slice()).unwrap_or_default();
            members_in(value, param, |key, value| {
                let holds = sockets.iter().find(|socket| socket.name == key).map_or(Holds::Plain, |socket| commands_nodes::holds(socket.kind));
                socket_value_in(scene, holds, key, value)
            })
        }
        _ => {
            let kind = match command {
                "node.newGroup" if out.get("world").and_then(Value::as_bool) == Some(true) => "principledVolume",
                "node.newGroup" => "principledBsdf",
                _ => text("kind"),
            };
            let of = id("group").and_then(|group| scene.node_group(group)).cloned().unwrap_or_else(|| NodeGroup::shader(0, "", 0, 0));
            // The settings and the group a node uses decide what its other values are.
            let mut node = Node { id: 0, kind: kind.to_owned(), location: [0.0, 0.0], values: BTreeMap::new() };
            for (key, value) in value.as_object().into_iter().flatten() {
                let value = if kind == "group" && key == "group" { json!(parse(scene, value, Kind::NodeGroup, key)?) } else { value.clone() };
                node.values.insert(key.clone(), value);
            }
            members_in(value, param, |key, value| {
                socket_value_in(scene, commands_nodes::value_holds(&of, &scene.node_groups, &node, key), key, value)
            })
        }
    }
}

/// Each member of the object `value` through `one`.
fn members_in(value: &Value, param: &str, one: impl Fn(&str, &Value) -> Result<Value, String>) -> Result<Value, String> {
    match value {
        Value::Null => Ok(Value::Null),
        Value::Object(members) => {
            members.iter().map(|(key, value)| Ok((key.clone(), one(key, value)?))).collect::<Result<Map<_, _>, String>>().map(Value::Object)
        }
        _ => Err(bad(format!("`{param}` got {value}: it is an object of values by name, {{\"Density\": 0.01}}"))),
    }
}

/// A socket's value as the agent writes it, in the editor's form.
fn socket_value_in(scene: &Scene, holds: Holds, key: &str, value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    Ok(match holds {
        Holds::Object => json!(parse(scene, value, Kind::Object, key)?),
        Holds::Material => json!(parse(scene, value, Kind::Material, key)?),
        Holds::Group => json!(parse(scene, value, Kind::NodeGroup, key)?),
        Holds::Color => color_in(value, key)?,
        Holds::Ramp => ramp_in(value, key)?,
        Holds::Plain => value.clone(),
    })
}

/// A socket's value as the scene keeps it, as the agent reads and writes it.
fn socket_value_out(holds: Holds, value: &Value) -> Value {
    let id = |kind: Kind| value.as_u64().and_then(|id| Id::try_from(id).ok()).map_or_else(|| value.clone(), |id| typed_as(kind, id));
    match holds {
        Holds::Object => id(Kind::Object),
        Holds::Material => id(Kind::Material),
        Holds::Group => id(Kind::NodeGroup),
        Holds::Color => color_out(value),
        Holds::Ramp => ramp_out(value),
        Holds::Plain => value.clone(),
    }
}

/// A Color Ramp's `{stops: [{position, color}]}` as the scene keeps it.
fn ramp_in(value: &Value, key: &str) -> Result<Value, String> {
    let form = || {
        bad(format!(
            "`{key}` got {value}: a ramp is {{\"stops\": [{{\"position\": 0, \"color\": {{\"rgbFloat\": [r, g, b]}}}}, ...]}}, positions from 0 to 1"
        ))
    };
    let members = value.as_object().filter(|members| members.keys().all(|member| member == "stops")).ok_or_else(form)?;
    let stops = members.get("stops").and_then(Value::as_array).ok_or_else(form)?;
    let mut elements: Vec<Value> = Vec::new();
    for stop in stops {
        let stop = stop.as_object().filter(|stop| stop.keys().all(|member| member == "position" || member == "color")).ok_or_else(form)?;
        let (position, color) = stop.get("position").zip(stop.get("color")).ok_or_else(form)?;
        elements.push(json!([position, color_in(color, "color")?]));
    }
    Ok(json!({ "elements": elements }))
}

/// A Color Ramp's stops as the agent reads them ([`ramp_in`]).
fn ramp_out(value: &Value) -> Value {
    let Some(elements) = value.get("elements").and_then(Value::as_array) else { return value.clone() };
    let stops: Vec<Value> = elements
        .iter()
        .filter_map(|element| match element.as_array()?.as_slice() {
            [position, color] => Some(json!({ "position": position, "color": color_out(color) })),
            _ => None,
        })
        .collect();
    json!({ "stops": stops })
}

/// What a key's `id` names: an object, or for a material's colour the material.
fn keyed(scene: &Scene, value: &Value) -> Result<Id, String> {
    match value.as_str() {
        Some(text) if text.starts_with(Kind::Material.prefix()) => parse(scene, value, Kind::Material, "id"),
        _ => parse(scene, value, Kind::Object, "id"),
    }
}

fn has(schema: &Value, key: &str) -> bool {
    crate::params::parameters(schema).get(key).is_some()
}

/// `value` of the agent's parameter `key` (schema `node`) in the editor's form.
fn value_in(scene: &Scene, key: &str, node: &Value, value: &Value) -> Result<Value, String> {
    if let Some(kind) = ref_kind(node) {
        if value.is_null() {
            return if accepts_null(node) { Ok(Value::Null) } else { Err(bad(format!("`{key}` is required to name {}", kind.noun()))) };
        }
        if value.is_array() && accepts_point(node) {
            vector(value, key)?;
            return Ok(value.clone());
        }
        return Ok(json!(parse(scene, value, kind, key)?));
    }
    if node.get("x-khp-type").and_then(Value::as_str) == Some("kdm.Color") {
        return color_in(value, key);
    }
    if is_vector(node) {
        vector(value, key)?;
        return Ok(value.clone());
    }
    // A member holding an object of members (a camera's `dof`): its references written too.
    if let (Value::Object(members), Some(properties)) = (value, node.get("properties").and_then(Value::as_object)) {
        let mut out = Map::new();
        for (member, inner) in members {
            let inner_node = properties.get(member).unwrap_or(&Value::Null);
            out.insert(member.clone(), value_in(scene, member, inner_node, inner)?);
        }
        return Ok(Value::Object(out));
    }
    Ok(value.clone())
}

/// A vector is `[x, y, z]` (or `[x, y]` where the schema says so), never `{x, y, z}`.
fn vector(value: &Value, key: &str) -> Result<(), String> {
    match value {
        Value::Array(items) if items.iter().all(|item| item.as_f64().is_some_and(f64::is_finite)) => Ok(()),
        _ => Err(bad(format!("`{key}` got {value}: a point or a vector is an array, [x, y, z]"))),
    }
}

fn is_vector(node: &Value) -> bool {
    node.get("type").and_then(Value::as_str) == Some("array")
        && node.get("items").and_then(|items| items.get("type")).and_then(Value::as_str) == Some("number")
}

/// The kind of id the agent's schema node names (its `x-khp-types`).
fn ref_kind(node: &Value) -> Option<Kind> {
    let types = node.get(kition_kit::schema::TYPES_KEYWORD)?.as_array()?;
    match types.first()?.as_str()? {
        "Object" => Some(Kind::Object),
        "Material" => Some(Kind::Material),
        "NodeGroup" => Some(Kind::NodeGroup),
        "Node" => Some(Kind::Node),
        "Modifier" => Some(Kind::Modifier),
        _ => None,
    }
}

fn accepts_null(node: &Value) -> bool {
    node.get("x-null").and_then(Value::as_bool) == Some(true)
}

fn accepts_point(node: &Value) -> bool {
    node.get("x-point").and_then(Value::as_bool) == Some(true)
}

// ---------------------------------------------------------------------------------------------
// The agent's schemas

/// Whether an editor's schema node names an object, a material or a node group by id or name:
/// it takes a whole number and says it is an id.
fn editor_ref(node: &Value) -> bool {
    fn takes_integer(node: &Value) -> bool {
        node.get("type").and_then(Value::as_str) == Some("integer")
            || node.get("oneOf").and_then(Value::as_array).is_some_and(|branches| branches.iter().any(takes_integer))
    }
    takes_integer(node)
        && node.get("type").and_then(Value::as_str) != Some("array")
        && node
            .to_string()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("id") || word.eq_ignore_ascii_case("ids"))
}

fn editor_point(node: &Value) -> bool {
    node.get("oneOf")
        .and_then(Value::as_array)
        .is_some_and(|branches| branches.iter().any(|branch| branch.get("type").and_then(Value::as_str) == Some("array")))
}

fn editor_null(node: &Value) -> bool {
    node.get("oneOf")
        .and_then(Value::as_array)
        .is_some_and(|branches| branches.iter().any(|branch| branch.get("type").and_then(Value::as_str) == Some("null")))
        || node.get("description").and_then(Value::as_str).is_some_and(|text| text.contains("null"))
}

fn editor_color(node: &Value) -> bool {
    node.get("oneOf").and_then(Value::as_array).is_some_and(|branches| {
        branches.iter().any(|branch| branch.get("description").and_then(Value::as_str).is_some_and(|text| text.contains("#rrggbb")))
    })
}

fn description(node: &Value) -> String {
    node.get("description").and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// What kind of thing a reference parameter of the editor's names, by its name.
fn ref_kind_of(command: &str, key: &str) -> Kind {
    match key {
        "material" => Kind::Material,
        "shader" | "volume" | "surface" | "group" => Kind::NodeGroup,
        "from" | "to" if command.starts_with("node.") => Kind::Node,
        _ => Kind::Object,
    }
}

/// The agent's schema node of a reference: a typed id (with the point and null its parameter
/// also takes).
fn reference(kind: Kind, node: &Value) -> Value {
    let point = editor_point(node);
    let null = editor_null(node);
    let mut text =
        description(node).replace("(id or name)", "").replace("id or name", "id").replace(" (its id or name; null for none)", "; null for none");
    if point {
        text.push_str("; or a point [x, y, z] in metres");
    }
    let mut typed = typed_schema(kind, &text);
    if point {
        typed = json!({ "oneOf": [typed_schema(kind, &text), { "type": "array", "items": { "type": "number" } }], "description": typed.get("description").cloned().unwrap_or(Value::Null) });
        put(&mut typed, "x-point", json!(true));
    }
    if null {
        put(&mut typed, "x-null", json!(true));
    }
    // A choice between an id and coordinates changes the spelling of a
    // target, but the command still needs the target itself.
    if node.get("required").and_then(Value::as_bool) == Some(true) {
        put(&mut typed, "required", json!(true));
    }
    put(&mut typed, kition_kit::schema::TYPES_KEYWORD, json!([kind.type_name()]));
    typed
}

/// The schema an agent reads and writes for `kept`, from the editor's.
fn agent_schema(doc: &SceneDocument, kept: &Kept) -> Value {
    static SCHEMAS: std::sync::OnceLock<std::collections::HashMap<&'static str, Value>> = std::sync::OnceLock::new();
    SCHEMAS.get_or_init(|| KEPT.iter().map(|kept| (kept.id, build_schema(doc, kept))).collect()).get(kept.id).cloned().unwrap_or(Value::Null)
}

/// What an agent's node values are, by the command that takes them (see [`holds_node_values`]).
fn node_values_are(command: &str) -> String {
    const FORMS: &str = "a number, true or false, a text, [x, y, z] (degrees where the input's `unit` is deg), one of a setting's `choices`, a colour {rgbFloat: [r, g, b]}, a ramp {stops: [{position, color}]}, an object's, a material's, an image's or a node group's id";
    match command {
        "node.setValue" => format!("The value: {FORMS}; null puts back the default"),
        "node.newGroup" => {
            "shader: values of its first node, by input: a Principled Volume's (world) or a Principled BSDF's, as node.setValue's `value`".into()
        }
        "node.addNode" => format!("Its inputs and settings by id, each {FORMS}"),
        "node.addInput" => {
            "The value a modifier that sets none has, as `kind` says: a number, true or false, a text, [x, y, z], an object's or a material's id"
                .into()
        }
        _ => "geometryNodes: values of the group's inputs by name; what an object or a material input takes is its id".into(),
    }
}

fn build_schema(doc: &SceneDocument, kept: &Kept) -> Value {
    let internal = crate::commands::schema_of(doc, kept.id).cloned().unwrap_or_else(|| s::of(vec![]));
    let properties = match crate::params::parameters(&internal) {
        Value::Object(properties) => properties.clone(),
        _ => Map::new(),
    };
    let mut out = Map::new();
    let id = |kind: Kind, text: &str| {
        let mut node = typed_schema(kind, text);
        put(&mut node, "required", json!(true));
        put(&mut node, kition_kit::schema::TYPES_KEYWORD, json!([kind.type_name()]));
        node
    };
    let names = names_of(doc, kept);
    match names {
        Names::Object => {
            out.insert("id".into(), id(Kind::Object, "The object"));
        }
        Names::Camera => {
            out.insert("id".into(), id(Kind::Object, "The camera"));
        }
        Names::Objects => {
            // What the bodies to key are, when left out, is the command's own to say.
            let text = if kept.id == "physics.bakeToKeys" {
                "The active rigid bodies, cloth and soft bodies to key; every one when left out"
            } else {
                "The objects"
            };
            let mut node = typed_list_schema(Kind::Object, text);
            if !matches!(kept.id, "frame.range" | "physics.bakeToKeys") {
                put(&mut node, "required", json!(true));
            }
            put(&mut node, kition_kit::schema::TYPES_KEYWORD, json!(["Object"]));
            out.insert("ids".into(), node);
        }
        Names::Material => {
            out.insert("id".into(), id(Kind::Material, "The material"));
            if kept.id == "material.set" {
                let mut count = s::integer("How many use it, as scene_inspect reads it. Ignored on write");
                put(&mut count, "minimum", json!(0));
                out.insert("users".into(), count);
            }
        }
        Names::Modifier => {
            out.insert("id".into(), id(Kind::Modifier, "The modifier"));
        }
        Names::Elements => {
            out.insert("id".into(), id(Kind::Object, "The mesh object"));
            if !properties.contains_key("vertices") {
                out.insert(
                    "vertices".into(),
                    s::indices("Vertex indexes from 0, as scene_inspect's mesh.positions lists them; with `faces` left out too, every vertex"),
                );
            }
            if !properties.contains_key("faces") {
                out.insert("faces".into(), s::indices("Face indexes from 0, as scene_inspect's mesh.faces lists them"));
            }
        }
        Names::Group => {
            out.insert("id".into(), id(Kind::NodeGroup, "The node group"));
        }
        Names::Node => {
            out.insert("id".into(), id(Kind::Node, "The node"));
        }
        Names::Nodes => {
            let mut node = typed_list_schema(Kind::Node, "The nodes");
            put(&mut node, "required", json!(true));
            put(&mut node, kition_kit::schema::TYPES_KEYWORD, json!([Kind::Node.type_name()]));
            out.insert("ids".into(), node);
        }
        Names::Link | Names::Scene => {}
    }
    for (key, node) in properties {
        match (key.as_str(), names) {
            ("pick" | "elements", _) => {}
            ("object" | "camera", Names::Object | Names::Camera) => {}
            ("objects", Names::Objects) => {}
            // An element command names its mesh in `id`, never the selection's objects.
            ("objects", Names::Elements) => {}
            ("material", Names::Material) => {}
            ("object" | "index", Names::Modifier) => {}
            ("name", Names::Modifier) => {}
            ("group" | "node" | "nodes", Names::Group | Names::Node | Names::Nodes | Names::Link) => {}
            ("group", _) if kept.id == "node.describe" => {}
            // A mesh takes the group by modifier.add {id, kind, group}, or modifier.set {id, group}.
            ("object" | "modifier", _) if kept.id == "node.newGroup" => {}
            ("id", Names::Node) => {
                out.insert(
                    "socket".into(),
                    s::required(s::string("The input or setting to set, by its `id` in the node scene_inspect reads (\"Density\")")),
                );
            }
            ("value" | "values" | "default" | "inputs", _) if holds_node_values(kept.id, &key) => {
                let mut node = node;
                put(&mut node, "description", json!(node_values_are(kept.id)));
                out.insert(key.clone(), node);
            }
            ("rename", Names::Modifier) => {
                out.insert("name".into(), s::string("A new name"));
            }
            ("to", Names::Modifier) => {
                out.insert("to".into(), s::integer("Its new place in the stack, counted from 1"));
            }
            ("assign", _) if kept.id == "material.new" => {}
            ("base64" | "format" | "name", _) if matches!(kept.id, "file.import" | "material.setTexture" | "world.setImage") => {}
            ("offset", _) if kept.id == "edit.duplicate" => {
                out.insert("delta".into(), s::vec3_quantity("Move the copies by this much, in metres", "m"));
            }
            ("objects", _) if kept.id == "object.set" => {}
            ("object", _) if kept.id == "animation.setKey" => {
                out.insert("id".into(), {
                    let mut node = json!({ "type": "string", "pattern": "^(object|material):[0-9]+$", "required": true, "description": "What is keyed: an object id, \"object:<n>\"; for baseColor a material id, \"material:<n>\"" });
                    put(&mut node, kition_kit::schema::TYPES_KEYWORD, json!(["Object", "Material"]));
                    node
                });
            }
            (_, _) if editor_ref(&node) && !matches!(key.as_str(), "index" | "faceSet") => {
                let mut reference = reference(ref_kind_of(kept.id, &key), &node);
                // object.parent's `null` takes the objects off their parent.
                if kept.id == "object.parent" && key == "parent" {
                    put(&mut reference, "x-null", json!(true));
                    put(&mut reference, "description", json!("The parent: an object id, \"object:<n>\"; null takes the objects off their parent"));
                }
                out.insert(key.clone(), reference);
            }
            (_, _) if editor_color(&node) => {
                let text = description(&node);
                out.insert(key.clone(), color_schema(text.trim_end_matches(" (#rrggbb or linear [r, g, b])")));
            }
            (_, _) => {
                let mut node = node;
                if key == "dof"
                    && let Some(members) = node.get_mut("properties").and_then(Value::as_object_mut)
                    && let Some(focus) = members.get("focusObject").cloned()
                {
                    members.insert("focusObject".into(), reference(Kind::Object, &focus));
                }
                out.insert(key.clone(), node);
            }
        }
    }
    if kept.id == "animation.setKey" {
        out.remove("object");
    }
    // The editor's selection stands in for them there.
    if kept.id == "vertexGroup.assign"
        && let Some(node) = out.get_mut("vertices")
    {
        put(node, "description", json!("Vertex indexes from 0, as scene_inspect's mesh.positions lists them"));
        put(node, "required", json!(true));
    }
    if kept.id == "animation.deleteKey" {
        out.remove("properties");
        out.remove("objects");
        out.remove("keyingSet");
        out.insert("id".into(), {
            let mut node = json!({ "type": "string", "pattern": "^(object|material):[0-9]+$", "required": true, "description": "What is keyed: an object id, \"object:<n>\"; for baseColor a material id, \"material:<n>\"" });
            put(&mut node, kition_kit::schema::TYPES_KEYWORD, json!(["Object", "Material"]));
            node
        });
        out.insert("property".into(), s::required(s::choice("What is keyed", &KEYED)));
        out.insert("frame".into(), s::integer_quantity("The frame of the key; every key of the property when left out", "frame"));
    }
    if let Some(when) = kept.when
        && let Some(node) = out.get_mut(when)
    {
        // Only the interactive editor can fall back to a frame from its view.
        let text = description(node);
        let text = text.trim_end_matches(" (the current frame)").trim_end_matches(" (the scene's first frame)");
        put(node, "description", json!(text));
        put(node, "required", json!(true));
        put(node, "type", json!("integer"));
        put(node, "unit", json!("frame"));
    }
    if kept.id == "frame.range" {
        if let Some(node) = out.get_mut("scale") {
            put(
                node,
                "description",
                json!("Stretch active keys and scripted time for `ids` around `start`. Set `end` explicitly. 0.5 doubles speed."),
            );
        }
        for key in ["start", "end"] {
            if let Some(node) = out.get_mut(key) {
                put(node, "type", json!("integer"));
            }
        }
    }
    Value::Object(out)
}

/// `node` without the keys only this module reads (the kinds of ids, null and point unions, the
/// shared colour) and the JSON Schema keys a `ParameterSchemaSpec` has not.
fn clean(node: &Value) -> Value {
    match node {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .filter(|(key, _)| !key.starts_with("x-") && !matches!(key.as_str(), "pattern" | "minItems" | "maxItems"))
                .map(|(key, value)| (key.clone(), clean(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(clean).collect()),
        other => other.clone(),
    }
}

/// The catalogue as an agent reads it: the kept commands in their agent forms, with what they
/// name by id and nothing they read of the editor; every other command as the editor has it
/// (Kition's tools do not list them to an agent).
pub fn describe(doc: &SceneDocument, commands: &mut [KitCommand]) {
    // The same for every document, and asked for with each command that runs.
    static FORMS: std::sync::OnceLock<std::collections::HashMap<&'static str, Form>> = std::sync::OnceLock::new();
    let forms = FORMS.get_or_init(|| {
        let kept = |command: &KitCommand| kept_of(&command.id).filter(|kept| !kept.id.starts_with("comment."));
        commands.iter().filter_map(|command| kept(command).map(|kept| (kept.id, form(doc, kept, command.schema.as_ref())))).collect()
    });
    for command in commands.iter_mut() {
        let (Some(kept), Some(form)) = (kept_of(&command.id), forms.get(command.id.as_str())) else { continue };
        command.schema = Some(form.schema.clone());
        command.description = kept.description.to_owned();
        command.targets = None;
        // The agent's form names everything it acts on: it reads no editor state (the editor's
        // forms that fall back to the selection stay in `acts::reads`).
        command.reads = &[];
        command.places = &[];
        command.objects = form.objects;
        command.object_types = form.types;
        command.name_field = None;
        command.name_params = &[];
        command.index = None;
        command.index_numbers = false;
    }
}

/// How an agent writes a kept command: its parameters, those that name objects, and the kinds of
/// what each of them names.
struct Form {
    schema: Value,
    objects: &'static [&'static str],
    types: &'static [(&'static str, &'static [&'static str])],
}

/// The [`Form`] of `kept`, whose own schema is `own`.
fn form(doc: &SceneDocument, kept: &Kept, own: Option<&Value>) -> Form {
    let schema = agent_schema(doc, kept);
    let mut objects: Vec<&'static str> = Vec::new();
    let mut types: Vec<(&'static str, &'static [&'static str])> = Vec::new();
    if let Value::Object(properties) = &schema {
        // The members naming objects, one level into an object member (a camera's
        // `dof.focusObject`) too.
        let nested: Vec<(String, &Value)> = properties
            .iter()
            .flat_map(|(key, node)| {
                let inner: Vec<(String, &Value)> = node
                    .get("properties")
                    .and_then(Value::as_object)
                    .map(|members| members.iter().map(|(member, inner)| (format!("{key}.{member}"), inner)).collect())
                    .unwrap_or_default();
                std::iter::once((key.clone(), node)).chain(inner)
            })
            .collect();
        for (key, node) in nested {
            let Some(kinds) = node.get(kition_kit::schema::TYPES_KEYWORD).and_then(Value::as_array) else { continue };
            let key: &'static str = Box::leak(key.into_boxed_str());
            let kinds: Vec<&'static str> = kinds.iter().filter_map(Value::as_str).map(|kind| &*Box::leak(kind.to_owned().into_boxed_str())).collect();
            // A point or an object: its coordinates are no ids, so it is not an object
            // parameter; a typed id in it is a string, which Kition's guard reads as an id.
            if !accepts_point(node) {
                objects.push(key);
            }
            types.push((key, Box::leak(kinds.into_boxed_slice())));
        }
    }
    // The parameter schema keeps only what a `ParameterSchemaSpec` has; the kinds of ids are
    // `object_types`, which hosts mark.
    let declared_path = own.and_then(|schema| crate::params::parameters(schema).get("path")).cloned();
    let mut schema = clean(&schema);
    if let (Some(path), Some(properties)) = (declared_path, schema.as_object_mut())
        && properties.contains_key("path")
    {
        properties.insert("path".into(), path);
    }
    Form { schema, objects: Box::leak(objects.into_boxed_slice()), types: Box::leak(types.into_boxed_slice()) }
}

// ---------------------------------------------------------------------------------------------
// The agent's answers

/// Answer keys holding ids of objects (the editor's numbers), and their kind.
const ANSWER_IDS: [(&str, Kind); 12] = [
    ("object", Kind::Object),
    ("objects", Kind::Object),
    ("parent", Kind::Object),
    ("children", Kind::Object),
    ("deleted", Kind::Object),
    ("hidden", Kind::Object),
    ("shown", Kind::Object),
    ("camera", Kind::Object),
    ("lights", Kind::Object),
    ("material", Kind::Material),
    ("released", Kind::Object),
    ("target", Kind::Object),
];

/// The editor's answer to `kept` as an agent reads it: what it made by `id` (or `ids`), every
/// other id typed.
fn answer_of(doc: &SceneDocument, kept: &Kept, internal: &Value, answer: Value) -> Value {
    let scene = &doc.scene;
    let number = |value: &Value| value.as_u64().and_then(|id| Id::try_from(id).ok());
    match kept.id {
        "mesh.add" | "light.add" | "camera.add" | "empty.add" | "curve.add" | "text.add" | "lattice.add" => {
            return json!({ "id": answer.get("object").and_then(number).map(|id| typed_as(Kind::Object, id)) });
        }
        // deleted counts scalar keys here. In edit.delete it lists object ids.
        "animation.deleteKey" => return answer,
        "material.new" => return json!({ "id": answer.get("material").and_then(number).map(|id| typed_as(Kind::Material, id)) }),
        "modifier.add" => {
            let object = answer.get("object").and_then(number);
            let index = answer.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
            let key = object.zip(index).and_then(|(object, index)| scene.object(object).ok()?.modifiers.get(index)?.key);
            let mut out = json!({ "id": key.map(|key| typed_as(Kind::Modifier, key)) });
            if let Some(warning) = answer.get("warning") {
                put(&mut out, "warning", warning.clone());
            }
            return out;
        }
        "node.newGroup" | "node.addNode" => {
            let mut out = Map::new();
            let (made, kind) = if kept.id == "node.newGroup" { ("group", Kind::NodeGroup) } else { ("node", Kind::Node) };
            out.insert("id".into(), answer.get(made).and_then(number).map_or(Value::Null, |id| typed_as(kind, id)));
            for key in ["node", "input", "output"].into_iter().filter(|key| *key != made) {
                if let Some(id) = answer.get(key).and_then(number) {
                    out.insert(key.into(), typed_as(Kind::Node, id));
                }
            }
            return Value::Object(out);
        }
        "node.removeNodes" => {
            let removed: Vec<Value> =
                answer.get("removed").and_then(Value::as_array).into_iter().flatten().filter_map(number).map(|id| typed_as(Kind::Node, id)).collect();
            return json!({ "removed": removed });
        }
        "node.unlink" => return json!({ "removed": answer.get("removed").cloned().unwrap_or(json!(0)) }),
        "node.describe" => return kinds_read(answer, internal.get("kind").is_none_or(Value::is_null)),
        // What they changed is read in scene_inspect's `nodeGroups`.
        id if id.starts_with("node.") => return json!({}),
        "modifier.set" | "modifier.remove" | "modifier.apply" | "modifier.move" => {
            let mut out = Map::new();
            if let Some(warning) = answer.get("warning") {
                out.insert("warning".into(), warning.clone());
            }
            return Value::Object(out);
        }
        "physics.field.new" => return json!({ "id": answer.get("object").and_then(number).map(|id| typed_as(Kind::Object, id)) }),
        "physics.constraint.connect" => {
            let made = answer.get("objects").and_then(Value::as_array).into_iter().flatten();
            let ids: Vec<Value> = made.filter_map(|object| object.get("id").and_then(number)).map(|id| typed_as(Kind::Object, id)).collect();
            return json!({ "ids": ids });
        }
        "physics.world.set" | "physics.bakeToKeys" => {}
        // Their settings are read in scene_inspect's `physics`, and a mesh's groups with it.
        id if id.starts_with("physics.") || id.starts_with("vertexGroup.") => return json!({}),
        "edit.duplicate" | "file.import" => {
            let ids: Vec<Value> = answer
                .get("objects")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(number)
                .map(|id| typed_as(Kind::Object, id))
                .collect();
            let mut out = json!({ "ids": ids });
            if let Some(warning) = answer.get("warning") {
                put(&mut out, "warning", warning.clone());
            }
            return out;
        }
        "mesh.separate" => {
            if let Some(id) = answer
                .get("object")
                .and_then(number)
                .filter(|id| Some(json!(id)) != internal.get("elements").and_then(|elements| elements.get("object")).cloned())
            {
                return json!({ "id": typed_as(Kind::Object, id) });
            }
        }
        _ => {}
    }
    let Value::Object(members) = answer else { return answer };
    let mut out = Map::new();
    for (key, value) in members {
        let kind = ANSWER_IDS.iter().find(|(name, _)| *name == key).map(|(_, kind)| *kind);
        let value = match kind {
            Some(kind) => typed_values(scene, &value, kind),
            None => value,
        };
        let key = match key.as_str() {
            "object" => "id".to_owned(),
            "objects" => "ids".to_owned(),
            _ => key,
        };
        out.insert(key, value);
    }
    Value::Object(out)
}

/// node.describe's answer as an agent reads it: one kind with its sockets, or, in a `list` of
/// every kind of a tree, what each is called.
fn kinds_read(answer: Value, list: bool) -> Value {
    let kind_read = |mut kind: Value| {
        if list {
            return json!({ "id": kind.get("id"), "title": kind.get("title"), "category": kind.get("category") });
        }
        defaults_read(&mut kind);
        kind
    };
    match answer.get("kinds").and_then(Value::as_array) {
        Some(kinds) => json!({ "kinds": kinds.iter().cloned().map(kind_read).collect::<Vec<_>>() }),
        None => kind_read(answer),
    }
}

/// The defaults of `node`'s inputs as an agent writes values.
fn defaults_read(node: &mut Value) {
    for socket in node.get_mut("inputs").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        let kind = socket.get("kind").cloned().and_then(|kind| serde_json::from_value(kind).ok()).unwrap_or(SocketType::Any);
        if let Some(default) = socket.get("default").map(|value| socket_value_out(commands_nodes::holds(kind), &decimal(value))) {
            socket.insert("default".into(), default);
        }
    }
}

/// `value` with the numbers of a node kind's own defaults (kept as `f32`) as they are written:
/// 0.8, not 0.800000011920929.
fn decimal(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(decimal).collect()),
        Value::Number(number) if number.is_f64() => number.as_f64().map_or(Value::Null, |number| json!(crate::short(number as f32))),
        other => other.clone(),
    }
}

/// Node group `read`, of the scene's `group`, as an agent reads it: every id typed, every value
/// as node.setValue takes it.
fn group_read(scene: &Scene, group: &NodeGroup, read: &mut Map<String, Value>) {
    retype(read, "id", Kind::NodeGroup);
    for node in read.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten() {
        defaults_read(node);
        let Some(node) = node.as_object_mut() else { continue };
        let stored = node.get("id").and_then(Value::as_u64).and_then(|id| Id::try_from(id).ok()).and_then(|id| group.node(id));
        if let (Some(stored), Some(values)) = (stored, node.get_mut("values").and_then(Value::as_object_mut)) {
            for (key, value) in values.iter_mut() {
                *value = socket_value_out(commands_nodes::value_holds(group, &scene.node_groups, stored, key), value);
            }
            // A zone's pair and items are read in `zone`; they are no values to set.
            if kition_scene_model::node_tree::has_dynamic_sockets(&stored.kind) {
                values.retain(|key, _| !matches!(key.as_str(), "output" | "items"));
            }
        }
        if let Some(zone) = node.get_mut("zone").and_then(Value::as_object_mut) {
            retype(zone, "pair", Kind::Node);
        }
        retype(node, "id", Kind::Node);
    }
    for link in read.get_mut("links").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        retype(link, "from", Kind::Node);
        retype(link, "to", Kind::Node);
    }
    for (socket, input) in group.inputs.iter().zip(read.get_mut("inputs").and_then(Value::as_array_mut).into_iter().flatten()) {
        let default = socket_value_out(commands_nodes::holds(socket.kind), &socket.default);
        put(input, "default", default);
    }
}

/// Every whole number in `value` (or its list) as a typed id of `kind`. An entry that names its
/// object among other members (light.studio's lights) names it by its typed `id` too.
fn typed_values(scene: &Scene, value: &Value, kind: Kind) -> Value {
    let number = |value: &Value| value.as_u64().and_then(|id| Id::try_from(id).ok());
    let one = |value: &Value| match (number(value), value) {
        (Some(id), _) if kind == Kind::Object => typed(scene, id),
        (Some(id), _) => typed_as(kind, id),
        (None, Value::Object(members)) if kind == Kind::Object => {
            let mut entry = Map::new();
            for (key, member) in members {
                match number(member) {
                    Some(id) if key == "id" || key == "object" => entry.insert("id".to_owned(), typed(scene, id)),
                    _ => entry.insert(key.clone(), member.clone()),
                };
            }
            Value::Object(entry)
        }
        _ => value.clone(),
    };
    match value {
        Value::Array(items) => Value::Array(items.iter().map(one).collect()),
        other => one(other),
    }
}

// ---------------------------------------------------------------------------------------------
// The agent's read of the scene

/// The most vertices a mesh may have for scene_inspect to list its `positions` and `faces`.
pub const MESH_LISTED: usize = 2000;

/// `inspect()` as an agent reads it.
pub(crate) fn reads(doc: &SceneDocument, mut inspected: Value) -> Value {
    let scene = &doc.scene;
    let Some(top) = inspected.as_object_mut() else { return inspected };
    // The person's undo labels are the person's (`edit.undo` undoes the agent's own steps).
    for key in ["canUndo", "canRedo", "undo", "redo"] {
        top.remove(key);
    }
    if let Some(objects) = top.get_mut("objects").and_then(Value::as_array_mut) {
        for entry in objects.iter_mut() {
            let Some(fields) = entry.as_object_mut() else { continue };
            let id = fields.get("id").and_then(Value::as_u64).and_then(|id| Id::try_from(id).ok());
            retype(fields, "id", Kind::Object);
            retype(fields, "parent", Kind::Object);
            retype(fields, "material", Kind::Material);
            if let Some(color) = fields.get("color").cloned() {
                fields.insert("color".into(), color_out(&color));
            }
            if let Some(light) = fields.get_mut("light").and_then(Value::as_object_mut)
                && let Some(color) = light.get("color").cloned()
            {
                light.insert("color".into(), color_out(&color));
            }
            if let Some(dof) = fields.get_mut("camera").and_then(|camera| camera.get_mut("dof")).and_then(Value::as_object_mut) {
                retype(dof, "focusObject", Kind::Object);
            }
            let keys: Vec<Option<Id>> = id
                .and_then(|id| scene.object(id).ok())
                .map(|object| object.modifiers.iter().map(|modifier| modifier.key).collect())
                .unwrap_or_default();
            if let Some(modifiers) = fields.get_mut("modifiers").and_then(Value::as_array_mut) {
                for (index, modifier) in modifiers.iter_mut().enumerate() {
                    let Some(modifier) = modifier.as_object_mut() else { continue };
                    // Its id first, as every object's read has it.
                    let mut ordered = Map::new();
                    ordered.insert("id".into(), keys.get(index).copied().flatten().map_or(Value::Null, |key| typed_as(Kind::Modifier, key)));
                    ordered.append(modifier);
                    *modifier = ordered;
                    retype(modifier, "object", Kind::Object);
                    // Its inputs, by what the group's interface says each is.
                    let group = modifier.get("group").and_then(Value::as_u64).and_then(|id| Id::try_from(id).ok());
                    let sockets = group.and_then(|group| scene.node_group(group)).map(|group| group.inputs.as_slice()).unwrap_or_default();
                    for (name, value) in modifier.get_mut("inputs").and_then(Value::as_object_mut).into_iter().flatten() {
                        if let Some(socket) = sockets.iter().find(|socket| socket.name == *name) {
                            *value = socket_value_out(commands_nodes::holds(socket.kind), value);
                        }
                    }
                    retype(modifier, "group", Kind::NodeGroup);
                }
            }
            for key in ["bevelObject", "taperObject", "followCurve"] {
                for holder in ["curve", "text"] {
                    if let Some(member) = fields.get_mut(holder).and_then(Value::as_object_mut) {
                        retype(member, key, Kind::Object);
                    }
                }
            }
            // A mesh's vertices and faces, in the form mesh.setGeometry writes and the mesh
            // commands' `vertices` and `faces` count.
            if let Some(mesh) = id.and_then(|id| scene.object(id).ok()).and_then(|object| match &object.data {
                ObjectData::Mesh(mesh) => Some(mesh),
                _ => None,
            }) && let Some(read) = fields.get_mut("mesh").and_then(Value::as_object_mut)
            {
                if mesh.positions.len() <= MESH_LISTED {
                    read.insert(
                        "positions".into(),
                        Value::Array(
                            mesh.positions.iter().map(|point| json!([crate::short(point.x), crate::short(point.y), crate::short(point.z)])).collect(),
                        ),
                    );
                    read.insert("faces".into(), json!(mesh.faces));
                } else {
                    read.insert("listed".into(), json!(format!("more than {MESH_LISTED} vertices: positions and faces are not listed")));
                }
            }
            // Constraints name their targets by id too.
            if let Some(constraints) = fields.get_mut("constraints").and_then(Value::as_array_mut) {
                for constraint in constraints.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(target) = constraint.get_mut("target").and_then(Value::as_object_mut) {
                        retype(target, "object", Kind::Object);
                    }
                    retype(constraint, "target", Kind::Object);
                }
            }
        }
    }
    if let Some(materials) = top.get_mut("materials").and_then(Value::as_array_mut) {
        for material in materials.iter_mut().filter_map(Value::as_object_mut) {
            retype(material, "id", Kind::Material);
            retype(material, "shader", Kind::NodeGroup);
            for key in ["baseColor", "sheenColor", "emission"] {
                if let Some(color) = material.get(key).cloned() {
                    material.insert(key.into(), color_out(&color));
                }
            }
        }
    }
    if let Some(groups) = top.get_mut("nodeGroups").and_then(Value::as_array_mut) {
        for (read, group) in groups.iter_mut().filter_map(Value::as_object_mut).zip(&scene.node_groups) {
            group_read(scene, group, read);
        }
    }
    retype(top, "camera", Kind::Object);
    if let Some(world) = top.get_mut("world").and_then(Value::as_object_mut) {
        if let Some(color) = world.get("color").cloned() {
            world.insert("color".into(), color_out(&color));
        }
        retype(world, "volume", Kind::NodeGroup);
        retype(world, "surface", Kind::NodeGroup);
    }
    if let Some(render) = top.get_mut("render").and_then(Value::as_object_mut) {
        retype(render, "compositor", Kind::NodeGroup);
        if let Some(color) = render.get("lineColor").cloned() {
            render.insert("lineColor".into(), color_out(&color));
        }
    }
    if let Some(physics) = top.get_mut("physics").and_then(Value::as_object_mut) {
        // The bake a person watches is the session's: an agent's is physics.bakeToKeys' keys.
        for key in ["bakeable", "state", "frames", "total", "error"] {
            physics.remove(key);
        }
        for body in physics.get_mut("objects").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            retype(body, "id", Kind::Object);
            if let Some(joint) = body.get_mut("rigidConstraint").and_then(Value::as_object_mut) {
                retype(joint, "object1", Kind::Object);
                retype(joint, "object2", Kind::Object);
            }
        }
    }
    if let Some(animation) = top.get_mut("animation").and_then(Value::as_object_mut) {
        let channels = keys_by_property(scene);
        animation.insert("channels".into(), channels);
    }
    inspected
}

/// `fields[key]`, a whole number, as `kind`'s typed id.
fn retype(fields: &mut Map<String, Value>, key: &str, kind: Kind) {
    if let Some(value) = fields.get(key).and_then(Value::as_u64).and_then(|id| Id::try_from(id).ok()) {
        fields.insert(key.into(), typed_as(kind, value));
    }
}

/// The keys of every object's and material's own property (not bones', shape keys' or driven
/// ones), one entry per property with its whole value at each keyed frame: what
/// `animation.setKey {id, property, frame, value}` writes.
fn keys_by_property(scene: &Scene) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<(Id, Property)> = Vec::new();
    for channel in scene.animation.channels.iter().filter(|channel| channel.path.is_empty() && channel.driver.is_none()) {
        let target = (channel.target, channel.property);
        if seen.contains(&target) || !KEYED.contains(&channel.property.name()) {
            continue;
        }
        seen.push(target);
        let parts: Vec<&kition_scene_model::Channel> = scene
            .animation
            .channels
            .iter()
            .filter(|other| other.target == channel.target && other.property == channel.property && other.path.is_empty() && other.driver.is_none())
            .collect();
        let mut frames: Vec<f32> = parts.iter().flat_map(|part| part.keys.iter().map(|key| key.frame)).collect();
        frames.sort_by(f32::total_cmp);
        frames.dedup_by(|a, b| (*a - *b).abs() <= 1e-4);
        let components = usize::from(channel.property.components());
        let keys: Vec<Value> = frames
            .iter()
            .map(|frame| {
                // A curve can move just one axis. Keep the other components at
                // their stored values when the agent writes this whole key back.
                let values: Vec<f32> =
                    (0..components).map(|index| component_at(scene, channel.target, channel.property, index as u8, *frame)).collect();
                let interpolation = parts.iter().find_map(|part| key_at(part, *frame)).map_or("bezier", |interpolation| match interpolation {
                        Interpolation::Bezier => "bezier",
                        Interpolation::Linear => "linear",
                        Interpolation::Constant => "constant",
                    });
                let value = match channel.property {
                    Property::Hidden => json!(values.first().is_some_and(|value| *value >= 0.5)),
                    Property::Color | Property::BaseColor => color_out(&json!(values.iter().map(|value| crate::short(*value)).collect::<Vec<_>>())),
                    _ if components == 1 => json!(values.first().map_or(0.0, |value| crate::short(*value))),
                    _ => json!(values.iter().map(|value| crate::short(*value)).collect::<Vec<_>>()),
                };
                let whole = (*frame - frame.round()).abs() <= 1e-4;
                json!({ "frame": if whole { json!(frame.round() as i64) } else { json!(crate::short(*frame)) }, "value": value, "interpolation": interpolation })
            })
            .collect();
        let kind = if channel.property.on_material() { Kind::Material } else { Kind::Object };
        out.push(json!({ "id": typed_as(kind, channel.target), "property": channel.property.name(), "keys": keys }));
    }
    Value::Array(out)
}

// ---------------------------------------------------------------------------------------------
// What Kition's guard reads

/// The agent's step `command` with `params` in the editor's form, for the guard's questions
/// (`under`): `None` when the agent's form does not hold (the step is refused when it runs).
pub(crate) fn step_for_guard(doc: &SceneDocument, command: &str, params: &Value) -> Option<(&'static str, Value)> {
    let kept = kept_of(command)?;
    LENIENT.with(|lenient| lenient.set(true));
    let internal = translate(doc, kept, params);
    LENIENT.with(|lenient| lenient.set(false));
    let internal = internal.ok()?;
    Some((internal_command(kept, params), internal))
}

/// `under`'s answer with every id typed.
pub(crate) fn typed_under(scene: &Scene, mut under: kition_kit::Under) -> kition_kit::Under {
    let one = |value: &Value| match value {
        Value::Number(_) => value.as_u64().and_then(|id| Id::try_from(id).ok()).map_or_else(|| value.clone(), |id| typed(scene, id)),
        _ => value.clone(),
    };
    under.objects = under.objects.iter().map(one).collect();
    for premise in &mut under.premises {
        premise.id = one(&premise.id);
    }
    for within in &mut under.within {
        within.parent = one(&within.parent);
    }
    for content in &mut under.content {
        content.id = one(&content.id);
    }
    under
}
