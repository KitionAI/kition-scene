//! A shader group compiled for evaluation: the nodes the Material Output's Surface reaches, in an
//! order where each comes after what it reads, with settings parsed and images decoded once.
//! Values flow as numbers, vectors, colours, and surfaces; a link converts between the first
//! three (a colour read as a number is its luminance, a vector its
//! average).

mod plan;
mod wgsl;

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Mat3, Vec2, Vec3, Vec4};
use kition_scene_compositor::color::{self as compositor_color, Blend};
use kition_scene_model::Scene;
use kition_scene_model::node_tree::{self, Implicit, Node, NodeGroup, NodeKind, SocketDefault, SocketType, Tree};
use kition_scene_nodes::field::{map_range, math_op, vector_math_op};
use serde_json::Value;

use crate::classic::{self, ClassicCells};
use crate::closure::{Closure, Lobe, Phase, Principled, VolumeLobe};
use crate::hair::{self, Hair};
use crate::noise::{Domain, Fractal, noise_texture};
use crate::textures::{self, Extension, Interpolation, Picture, Pictures, Projection, Wave};
use crate::voronoi::{self, Dims, Found, Metric};
use crate::{Frame, Own, Point, RayKind, Space};
pub use wgsl::{NODES, Shader};

/// The light a surface sends towards the viewer, its own included: what the renderer around a
/// program answers when a Shader to RGB node asks.
pub type Lit<'a> = dyn FnMut(&Closure) -> Vec3 + 'a;

/// A surface that no lamp shines on.
fn unlit(closure: &Closure) -> Vec3 {
    closure.emission
}

/// A value between nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Val {
    None,
    F(f32),
    V(Vec3),
    C(Vec4),
    /// A surface: an index into the run's closures.
    S(usize),
}

const LUMINANCE: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

impl Val {
    fn f(self) -> f32 {
        match self {
            Self::F(value) => value,
            Self::V(value) => (value.x + value.y + value.z) / 3.0,
            Self::C(value) => value.truncate().dot(LUMINANCE),
            _ => 0.0,
        }
    }

    fn v(self) -> Vec3 {
        match self {
            Self::F(value) => Vec3::splat(value),
            Self::V(value) => value,
            Self::C(value) => value.truncate(),
            _ => Vec3::ZERO,
        }
    }

    fn c(self) -> Vec4 {
        match self {
            Self::F(value) => Vec4::new(value, value, value, 1.0),
            Self::V(value) => value.extend(1.0),
            Self::C(value) => value,
            _ => Vec4::new(0.0, 0.0, 0.0, 1.0),
        }
    }
}

/// Where an input's value comes from.
#[derive(Debug, Clone, PartialEq)]
enum Src {
    Const(Val),
    /// Another node's output slot.
    Slot(usize),
    /// A property of the point, when nothing links into the input.
    Implicit(Implicit),
}

/// How Vector Transform takes its vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Vector,
    Point,
    Normal,
}

/// What says how much light the inside of a hair absorbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pigment {
    Color,
    Melanin,
    Absorption,
}

/// A node with its settings parsed.
#[derive(Debug, Clone)]
enum Op {
    Output,
    Value,
    Rgb,
    MixColor {
        blend: Blend,
        clamp_factor: bool,
        clamp_result: bool,
    },
    Invert,
    HueSaturation,
    Math {
        op: fn(f32, f32, f32) -> f32,
        name: String,
        clamp: bool,
    },
    VectorMath {
        op: fn(Vec3, Vec3, Vec3, f32) -> Vec3,
        name: String,
    },
    SeparateXyz,
    CombineXyz,
    MapRange {
        vector: bool,
        interpolation: String,
        clamp: bool,
    },
    /// The scene's time when the group was compiled.
    SceneTime {
        seconds: f32,
        frame: f32,
    },
    TextureCoordinate,
    /// A named value of the mesh, by its place in the program's list.
    Attribute(usize),
    /// A value of the object, or of the instance, as a whole, by its place in the program's list.
    Own(usize),
    /// The object's location, its colour and its random number, the last two by their places there.
    ObjectData {
        color: usize,
        random: usize,
    },
    GeometryInfo,
    CameraData,
    LightPath,
    VectorTransform {
        turn: Turn,
        from: Frame,
        to: Frame,
    },
    Fresnel,
    LayerWeight,
    Principled,
    Diffuse,
    Glossy,
    Glass,
    Translucent,
    Subsurface,
    Sheen,
    /// A hair, whose inside absorbs by one of its colours; `random` is where a strand's own number is
    /// read (among the attributes) when nothing else gives one.
    Hair {
        by: Pigment,
        random: Option<usize>,
    },
    /// What a strand has of its own, read among the attributes.
    Strand(usize),
    Transparent,
    Emission,
    VolumeAbsorption,
    VolumeScatter {
        rayleigh: bool,
    },
    PrincipledVolume,
    MixShader,
    AddShader,
    /// The light a surface sends to the viewer, as a colour.
    ShaderToRgb,
    /// A surface of which only what passes straight through it matters: its opacity is the one input.
    Sheet,
    Image {
        picture: Option<Arc<Picture>>,
        extension: Extension,
        interpolation: Interpolation,
        /// The colour is that of what is there of the picture: something reads it without the Alpha
        /// output that says how much that is.
        weighted: bool,
        projection: Projection,
    },
    Noise {
        dims: String,
        kind: String,
        normalize: bool,
        /// Something reads the Color output.
        colored: bool,
        classic: bool,
    },
    Voronoi {
        dims: Dims,
        distance: String,
        feature: String,
        normalize: bool,
        classic: bool,
    },
    Gradient {
        kind: String,
    },
    Checker,
    Brick,
    Wave {
        kind: String,
        bands: String,
        rings: String,
        profile: String,
        classic: bool,
    },
    ColorRamp {
        stops: Vec<(f32, Vec4)>,
        interpolation: String,
    },
    SeparateColor {
        mode: String,
    },
    CombineColor {
        mode: String,
    },
    Mapping {
        kind: String,
    },
    Bump {
        invert: bool,
    },
    NormalMap {
        space: String,
    },
    /// A kind the shader tree does not take: zero outputs.
    Unknown,
}

#[derive(Debug, Clone)]
struct Step {
    op: Op,
    /// One per input socket of the kind, in order.
    inputs: Vec<Src>,
    /// It is the only one to read the surfaces that link into it.
    alone: bool,
    /// The first of the node's output slots (one per output socket of the kind), and how many.
    base: usize,
    count: usize,
    /// Which inputs are worked out only for some values of another.
    choice: Option<plan::Choice>,
    /// For Bump: the steps its Height reads, in order, to run again at nearby points.
    height: Vec<usize>,
}

impl Step {
    /// A number input's constant, or `None` when it is linked.
    fn input(&self, index: usize) -> Option<f32> {
        match self.inputs.get(index) {
            Some(Src::Const(value)) => Some(value.f()),
            _ => None,
        }
    }
}

/// A compiled shader group.
#[derive(Debug)]
pub struct Program {
    steps: Vec<Step>,
    slots: usize,
    surface: Option<Src>,
    /// The steps the surface needs at every point.
    surface_steps: Vec<usize>,
    varying: bool,
    /// The Material Output's Volume.
    volume: Option<Src>,
    volume_steps: Vec<usize>,
    volume_varying: bool,
    /// The names of the attributes its nodes read, each once.
    attributes: Vec<String>,
    /// What its nodes read of the object as a whole, each once.
    own: Vec<Own>,
}

fn json_val(value: &Value, kind: SocketType) -> Val {
    let number = |value: &Value| value.as_f64().map(|number| number as f32);
    let array = |value: &Value| value.as_array().map(|items| items.iter().map(|item| number(item).unwrap_or(0.0)).collect::<Vec<f32>>());
    match kind {
        SocketType::Float | SocketType::Int => Val::F(number(value).or_else(|| value.as_bool().map(f32::from)).unwrap_or(0.0)),
        SocketType::Bool => Val::F(value.as_bool().map_or_else(|| number(value).unwrap_or(0.0), f32::from)),
        SocketType::Vector | SocketType::Rotation => match array(value).as_deref() {
            Some([x, y, z, ..]) => Val::V(Vec3::new(*x, *y, *z)),
            _ => Val::V(Vec3::ZERO),
        },
        SocketType::Color => match array(value).as_deref() {
            Some([r, g, b, a]) => Val::C(Vec4::new(*r, *g, *b, *a)),
            Some([r, g, b]) => Val::C(Vec4::new(*r, *g, *b, 1.0)),
            _ => Val::C(Vec4::new(0.0, 0.0, 0.0, 1.0)),
        },
        _ => Val::None,
    }
}

fn default_val(default: SocketDefault) -> Val {
    match default {
        SocketDefault::Float(value) => Val::F(value),
        SocketDefault::Int(value) => Val::F(value as f32),
        SocketDefault::Bool(value) => Val::F(f32::from(value)),
        SocketDefault::Vector(value) => Val::V(Vec3::from(value)),
        SocketDefault::Color(value) => Val::C(Vec4::from(value)),
        SocketDefault::None | SocketDefault::Str(_) => Val::None,
    }
}

fn ramp(node: &Node) -> Vec<(f32, Vec4)> {
    let stops: Vec<(f32, Vec4)> = node
        .values
        .get("ramp")
        .and_then(|ramp| ramp.get("elements"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|element| {
            let [position, color] = element.as_array()?.as_slice() else { return None };
            let channels: Vec<f32> = color.as_array()?.iter().filter_map(Value::as_f64).map(|value| value as f32).collect();
            let color = match channels.as_slice() {
                [r, g, b] => Vec4::new(*r, *g, *b, 1.0),
                [r, g, b, a, ..] => Vec4::new(*r, *g, *b, *a),
                _ => return None,
            };
            Some((position.as_f64()? as f32, color))
        })
        .collect();
    if stops.is_empty() { vec![(0.0, Vec4::new(0.0, 0.0, 0.0, 1.0)), (1.0, Vec4::ONE)] } else { stops }
}

fn op_of(scene: &Scene, node: &Node, kind: &NodeKind, pictures: &mut Pictures) -> Op {
    let setting = |id: &str| node_tree::setting(node, kind, id).to_owned();
    let flag = |id: &str| node_tree::setting(node, kind, id) == "true";
    match node.kind.as_str() {
        "materialOutput" => Op::Output,
        "value" => Op::Value,
        "rgb" => Op::Rgb,
        "mixColor" => {
            Op::MixColor { blend: Blend::parse(&setting("blendType")), clamp_factor: flag("clampFactor"), clamp_result: flag("clampResult") }
        }
        "invert" => Op::Invert,
        "hueSaturation" => Op::HueSaturation,
        "math" => Op::Math { op: math_op(&setting("operation")), name: setting("operation"), clamp: flag("useClamp") },
        "vectorMath" => Op::VectorMath { op: vector_math_op(&setting("operation")), name: setting("operation") },
        "separateXyz" => Op::SeparateXyz,
        "combineXyz" => Op::CombineXyz,
        "mapRange" => {
            Op::MapRange { vector: setting("dataType") == "floatVector", interpolation: setting("interpolationType"), clamp: flag("clamp") }
        }
        "sceneTime" => {
            let (frame, fps) = (scene.nodes_frame(), scene.animation.timeline.fps);
            Op::SceneTime { seconds: if fps > 0.0 { frame / fps } else { 0.0 }, frame }
        }
        "textureCoordinate" => Op::TextureCoordinate,
        "geometryInfo" => Op::GeometryInfo,
        "cameraData" => Op::CameraData,
        "lightPath" => Op::LightPath,
        "vectorTransform" => Op::VectorTransform {
            turn: match setting("transformType").as_str() {
                "point" => Turn::Point,
                "normal" => Turn::Normal,
                _ => Turn::Vector,
            },
            from: Frame::parse(&setting("convertFrom")),
            to: Frame::parse(&setting("convertTo")),
        },
        "fresnel" => Op::Fresnel,
        "layerWeight" => Op::LayerWeight,
        "principledBsdf" => Op::Principled,
        "diffuseBsdf" => Op::Diffuse,
        "glossyBsdf" => Op::Glossy,
        "glassBsdf" => Op::Glass,
        "translucentBsdf" => Op::Translucent,
        "subsurfaceScattering" => Op::Subsurface,
        "sheenBsdf" => Op::Sheen,
        "transparentBsdf" => Op::Transparent,
        "emission" => Op::Emission,
        "volumeAbsorption" => Op::VolumeAbsorption,
        "volumeScatter" => Op::VolumeScatter { rayleigh: setting("phase") == "rayleigh" },
        "principledVolume" => Op::PrincipledVolume,
        "mixShader" => Op::MixShader,
        "addShader" => Op::AddShader,
        "shaderToRgb" => Op::ShaderToRgb,
        "imageTexture" => {
            let srgb = setting("colorSpace") != "nonColor";
            let picture = textures::shown(node).and_then(|(hash, srgb)| pictures.get(scene, hash, srgb));
            let interpolation = Interpolation::parse(&setting("interpolation"));
            Op::Image {
                picture,
                extension: Extension::parse(&setting("extension")),
                interpolation,
                weighted: srgb,
                projection: Projection::parse(&setting("projection")),
            }
        }
        "noiseTexture" => Op::Noise {
            dims: setting("noiseDimensions"),
            kind: setting("noiseType"),
            normalize: flag("normalize"),
            colored: true,
            classic: setting("pattern") == "classic",
        },
        "voronoiTexture" => Op::Voronoi {
            dims: Dims::parse(&setting("voronoiDimensions")),
            distance: setting("distance"),
            feature: setting("feature"),
            normalize: flag("normalize"),
            classic: setting("pattern") == "classic",
        },
        "gradientTexture" => Op::Gradient { kind: setting("gradientType") },
        "checkerTexture" => Op::Checker,
        "brickTexture" => Op::Brick,
        "waveTexture" => Op::Wave {
            kind: setting("waveType"),
            bands: setting("bandsDirection"),
            rings: setting("ringsDirection"),
            profile: setting("waveProfile"),
            classic: setting("pattern") == "classic",
        },
        "colorRamp" => {
            let mut stops = ramp(node);
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            Op::ColorRamp { stops, interpolation: setting("interpolation") }
        }
        "separateColor" => Op::SeparateColor { mode: setting("mode") },
        "combineColor" => Op::CombineColor { mode: setting("mode") },
        "mapping" => Op::Mapping { kind: setting("vectorType") },
        "bump" => Op::Bump { invert: flag("invert") },
        "normalMap" => Op::NormalMap { space: setting("space") },
        _ => Op::Unknown,
    }
}

/// Nodes that read the point themselves (beyond their inputs).
fn reads_point(op: &Op) -> bool {
    let shape =
        matches!(op, Op::TextureCoordinate | Op::Attribute(_) | Op::Own(_) | Op::GeometryInfo | Op::Fresnel | Op::Bump { .. } | Op::NormalMap { .. });
    shape
        || matches!(
            op,
            Op::Strand(_)
                | Op::Hair { random: Some(_), .. }
                | Op::LightPath
                | Op::CameraData
                | Op::ObjectData { .. }
                | Op::VectorTransform { turn: Turn::Point, .. }
                | Op::ShaderToRgb
                // Which sides of the box show there is the surface's to say.
                | Op::Image { projection: Projection::Box, .. }
        )
}

/// Nodes that make surfaces: their Normal inputs follow the point without making the surface's
/// values vary.
fn makes_surface(op: &Op) -> bool {
    matches!(op, Op::Principled | Op::Diffuse | Op::Glossy | Op::Glass | Op::Translucent | Op::Subsurface | Op::Sheen | Op::Hair { .. })
}

impl crate::Brush {
    /// Read the constant direction controls of the surface connected to the
    /// active output. A linked control must be evaluated by the tracer.
    pub fn from_group(group: &NodeGroup) -> Option<Self> {
        if group.tree != Tree::Shader {
            return None;
        }
        let output = group.nodes.iter().rev().find(|n| n.kind == "materialOutput")?;
        let link = group.links.iter().rev().find(|l| l.to == output.id && l.to_socket == "Surface")?;
        let node = group.node(link.from)?;
        let (amount, rotation, lower) = match node.kind.as_str() {
            "principledBsdf" => ("Anisotropic", "Anisotropic Rotation", 0.0),
            "glossyBsdf" => ("Anisotropy", "Rotation", -1.0),
            _ => return None,
        };
        if link.from_socket != "BSDF" || group.links.iter().any(|l| l.to == node.id && [amount, rotation, "Tangent"].contains(&l.to_socket.as_str()))
        {
            return None;
        }
        let scalar = |name| node.values.get(name).map_or(0.0, |v| json_val(v, SocketType::Float).f());
        let tangent = node.values.get("Tangent").map_or(Vec3::ZERO, |v| json_val(v, SocketType::Vector).v());
        Self::new(scalar(amount).clamp(lower, 1.0), scalar(rotation), tangent)
    }
}

/// Room a [`Program`] works in, kept from point to point.
#[derive(Debug, Default)]
pub struct Scratch {
    slots: Vec<Val>,
    closures: Vec<Closure>,
    outputs: Vec<Val>,
    /// For every step the last point it was run for, and the point being worked out.
    ran: Vec<u32>,
    point: u32,
}

impl Scratch {
    /// Makes room for another point of a program with so many steps and slots.
    fn begin(&mut self, steps: usize, slots: usize) {
        if self.ran.len() < steps {
            self.ran.resize(steps, 0);
        }
        if self.slots.len() < slots {
            self.slots.resize(slots, Val::None);
        }
        self.closures.clear();
        self.point = self.point.wrapping_add(1);
        if self.point == 0 {
            self.ran.fill(0);
            self.point = 1;
        }
    }

    fn ran(&self, step: usize) -> bool {
        self.ran.get(step) == Some(&self.point)
    }

    fn mark(&mut self, step: usize) {
        if let Some(ran) = self.ran.get_mut(step) {
            *ran = self.point;
        }
    }
}

impl Program {
    /// Compiles a shader group of `scene` (its images decoded through `pictures`). A group whose
    /// Material Output has nothing in its Surface gives a black surface.
    pub fn new(scene: &Scene, group: &NodeGroup, pictures: &mut Pictures) -> Self {
        let (program, names, colours) = Self::drafted(scene, group, pictures);
        program.settled(&names, &colours)
    }

    /// A step for every node that leads to an end, with what tells each from others with the same
    /// inputs, and which slots hold a colour.
    fn drafted(scene: &Scene, group: &NodeGroup, pictures: &mut Pictures) -> (Self, Vec<String>, Vec<bool>) {
        let empty = Self {
            steps: Vec::new(),
            slots: 0,
            surface: None,
            surface_steps: Vec::new(),
            varying: false,
            volume: None,
            volume_steps: Vec::new(),
            volume_varying: false,
            attributes: Vec::new(),
            own: Vec::new(),
        };
        // The last Material Output is the one that counts.
        let output = group.nodes.iter().rev().find(|node| node.kind == "materialOutput");
        let Some(output) = output.filter(|_| group.tree == Tree::Shader) else { return (empty, Vec::new(), Vec::new()) };
        let mut incoming: BTreeMap<(u32, &str), (u32, &str)> = BTreeMap::new();
        for link in &group.links {
            incoming.insert((link.to, link.to_socket.as_str()), (link.from, link.from_socket.as_str()));
        }
        // Depth-first from the output: each node after the nodes it reads.
        let mut order: Vec<u32> = Vec::new();
        let mut state: BTreeMap<u32, bool> = BTreeMap::new();
        fn visit(id: u32, group: &NodeGroup, incoming: &BTreeMap<(u32, &str), (u32, &str)>, state: &mut BTreeMap<u32, bool>, order: &mut Vec<u32>) {
            match state.get(&id) {
                Some(_) => return,
                None => {
                    state.insert(id, false);
                }
            }
            for ((to, _), (from, _)) in incoming.range((id, "")..) {
                if *to != id {
                    break;
                }
                if group.node(*from).is_some() && state.get(from) != Some(&false) {
                    visit(*from, group, incoming, state, order);
                }
            }
            state.insert(id, true);
            order.push(id);
        }
        visit(output.id, group, &incoming, &mut state, &mut order);
        // Slots: each node's outputs in turn.
        let mut base_of: BTreeMap<u32, usize> = BTreeMap::new();
        let mut colours = Vec::new();
        let mut slots = 0;
        for id in &order {
            let Some(kind) = group.node(*id).and_then(|node| node_tree::node_kind(&node.kind)) else { continue };
            base_of.insert(*id, slots);
            slots += kind.outputs.len();
            colours.extend(kind.outputs.iter().map(|socket| socket.kind == SocketType::Color));
        }
        let slot_of = |from: u32, socket: &str| -> Option<usize> {
            let node = group.node(from)?;
            let kind = node_tree::node_kind(&node.kind)?;
            let index = kind.outputs.iter().position(|item| item.id == socket)?;
            Some(base_of.get(&from)? + index)
        };
        let mut attributes: Vec<String> = Vec::new();
        let mut read_place = |wanted: &str| {
            attributes.iter().position(|known| known == wanted).unwrap_or_else(|| {
                attributes.push(wanted.to_owned());
                attributes.len() - 1
            })
        };
        let mut own: Vec<Own> = Vec::new();
        let mut own_place = |wanted: Own| {
            own.iter().position(|known| *known == wanted).unwrap_or_else(|| {
                own.push(wanted);
                own.len() - 1
            })
        };
        let mut steps = Vec::new();
        // What tells a step from others with the same inputs.
        let mut names: Vec<String> = Vec::new();
        let mut varying_slots = vec![false; slots];
        for id in &order {
            let Some(node) = group.node(*id) else { continue };
            let Some(kind) = node_tree::node_kind(&node.kind) else { continue };
            let op = if node.kind == "objectData" {
                Op::ObjectData { color: own_place(Own::Color), random: own_place(Own::Random) }
            } else if node.kind == "attribute" && node_tree::setting(node, kind, "attributeType") == "instancer" {
                Op::Own(own_place(Own::Named(node.values.get("Name").and_then(Value::as_str).unwrap_or_default().to_owned())))
            } else if node.kind == "attribute" {
                Op::Attribute(read_place(node.values.get("Name").and_then(Value::as_str).unwrap_or_default()))
            } else if node.kind == "hairInfo" {
                Op::Strand(read_place(hair::STRAND))
            } else if node.kind == "principledHairBsdf" {
                let by = match node_tree::setting(node, kind, "parametrization") {
                    "absorption" => Pigment::Absorption,
                    "melanin" => Pigment::Melanin,
                    _ => Pigment::Color,
                };
                // Without a link the number is the strand's own.
                let random = (!incoming.contains_key(&(node.id, "Random"))).then(|| read_place(hair::STRAND));
                Op::Hair { by, random }
            } else if node_tree::in_tree(&node.kind, Tree::Shader) {
                op_of(scene, node, kind, pictures)
            } else {
                Op::Unknown
            };
            let mut varying = reads_point(&op);
            let inputs: Vec<Src> = kind
                .inputs
                .iter()
                .map(|socket| {
                    if let Some((from, from_socket)) = incoming.get(&(node.id, socket.id))
                        && let Some(slot) = slot_of(*from, from_socket)
                    {
                        varying |= varying_slots.get(slot).copied().unwrap_or(false);
                        return Src::Slot(slot);
                    }
                    // An angle's stored degrees are evaluated in radians (`node_tree::evaluated_angle`).
                    if let Some(value) = node.values.get(socket.id) {
                        return Src::Const(if socket.is_angle() {
                            json_val(&node_tree::evaluated_angle(value), socket.kind)
                        } else {
                            json_val(value, socket.kind)
                        });
                    }
                    // A picture of everything around is looked up by where a point is.
                    let around = matches!(op, Op::Image { projection: Projection::Globe, .. });
                    match if around && socket.implicit.is_some() { Some(Implicit::Position) } else { socket.implicit } {
                        Some(implicit) => {
                            varying |= !(implicit == Implicit::Normal && makes_surface(&op));
                            Src::Implicit(implicit)
                        }
                        None if socket.is_angle() => Src::Const(json_val(&node_tree::evaluated_angle(&socket.default.json()), socket.kind)),
                        None => Src::Const(default_val(socket.default)),
                    }
                })
                .collect();
            let base = base_of.get(id).copied().unwrap_or(0);
            for index in 0..kind.outputs.len() {
                if let Some(flag) = varying_slots.get_mut(base + index) {
                    *flag = varying;
                }
            }
            names.push(format!("{} {:?}", node.kind, node.values));
            steps.push(Step { op, inputs, base, count: kind.outputs.len(), choice: None, height: Vec::new(), alone: false });
        }
        // A noise's colour is worked out only when something reads it.
        let read: Vec<usize> = steps
            .iter()
            .flat_map(|step| &step.inputs)
            .filter_map(|src| match src {
                Src::Slot(slot) => Some(*slot),
                _ => None,
            })
            .collect();
        for (step, name) in steps.iter_mut().zip(&mut names) {
            let second = read.contains(&(step.base + 1));
            match &mut step.op {
                Op::Noise { colored, .. } => *colored = second,
                Op::Image { weighted, .. } => *weighted &= !second,
                _ => continue,
            }
            name.push_str(if second { " both" } else { " first" });
        }
        let input = |socket: &str| incoming.get(&(output.id, socket)).and_then(|(from, from_socket)| slot_of(*from, from_socket)).map(Src::Slot);
        let varies = |src: &Option<Src>| match src {
            Some(Src::Slot(slot)) => varying_slots.get(*slot).copied().unwrap_or(false),
            _ => false,
        };
        let (surface, volume) = (input("Surface"), input("Volume"));
        let (varying, volume_varying) = (varies(&surface), varies(&volume));
        let program =
            Self { steps, slots, surface, surface_steps: Vec::new(), varying, volume, volume_steps: Vec::new(), volume_varying, attributes, own };
        (program, names, colours)
    }

    /// Whether something links into the Material Output's Surface (a material with only a
    /// volume has no surface: light passes its boundary unchanged).
    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// The program that gives only what passes straight through the surface: everything that has no
    /// say in that is left out.
    pub fn sheet(&self) -> Self {
        let mut steps = self.steps.clone();
        for step in &mut steps {
            if makes_surface(&step.op) || matches!(step.op, Op::Emission) {
                let opacity = match (&step.op, step.inputs.get(4)) {
                    (Op::Principled, Some(alpha)) => alpha.clone(),
                    _ => Src::Const(Val::F(1.0)),
                };
                (step.op, step.inputs) = (Op::Sheet, vec![opacity]);
            }
        }
        let sheet = Self {
            steps,
            slots: self.slots,
            surface: self.surface.clone(),
            surface_steps: Vec::new(),
            varying: self.varying,
            volume: None,
            volume_steps: Vec::new(),
            volume_varying: false,
            attributes: self.attributes.clone(),
            own: self.own.clone(),
        };
        sheet.trimmed()
    }

    /// How much of the surface is there on its front and on its back, when that is all it follows.
    /// Asked of a [`Program::sheet`].
    pub fn sides(&self) -> Option<[f32; 2]> {
        const BACKFACING: usize = 5;
        let faces: Vec<usize> = self.steps.iter().filter(|step| matches!(step.op, Op::GeometryInfo)).map(|step| step.base).collect();
        let sided = |src: &Src| match src {
            Src::Const(_) => true,
            Src::Slot(slot) => faces.iter().all(|base| *slot < *base || *slot >= base + BACKFACING),
            Src::Implicit(_) => false,
        };
        let plain = |step: &Step| (matches!(step.op, Op::GeometryInfo) || !reads_point(&step.op)) && step.inputs.iter().all(sided);
        if !self.steps.iter().all(plain) {
            return None;
        }
        Some([false, true].map(|backfacing| {
            let mut point = Point::at(Vec3::ZERO, Vec3::Z);
            point.backfacing = backfacing;
            self.eval(&point, &Space::identity()).coverage()
        }))
    }

    /// Whether the surface may let light straight through somewhere: a Transparent BSDF, or a
    /// Principled BSDF whose Alpha is linked or below 1.
    pub fn passes_light(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::Transparent) || matches!(step.op, Op::Principled) && step.input(4) != Some(1.0))
    }

    /// Whether its nodes ask which ray sees a point.
    pub fn reads_ray(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::LightPath))
    }

    /// Whether the surface may be glass somewhere.
    pub fn refracts(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::Glass) || matches!(step.op, Op::Principled) && step.input(14) != Some(0.0))
    }

    /// Whether the surface may be metal somewhere.
    pub fn metal(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::Glossy) || matches!(step.op, Op::Principled) && step.input(1) != Some(0.0))
    }

    /// Whether the surface may give light somewhere.
    pub fn emits(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::Emission) || matches!(step.op, Op::Principled) && step.input(24) != Some(0.0))
    }

    /// Whether the surface depends on which way the texture coordinates run along it.
    pub fn follows_tangent(&self) -> bool {
        self.steps.iter().any(|step| match step.op {
            Op::GeometryInfo | Op::Bump { .. } | Op::NormalMap { .. } => true,
            Op::Principled => step.input(11) != Some(0.0),
            Op::Glossy => step.input(2) != Some(0.0),
            _ => false,
        })
    }

    /// The names of the attributes its nodes read, in the order [`crate::Reading`] gives their values.
    pub fn attributes(&self) -> &[String] {
        &self.attributes
    }

    /// What its nodes read of the object as a whole, in the order [`crate::Reading`] gives the values.
    pub fn own(&self) -> &[Own] {
        &self.own
    }

    /// Whether something links into the Material Output's Volume.
    pub fn has_volume(&self) -> bool {
        self.volume.is_some()
    }

    /// Whether the volume's values change from point to point.
    pub fn volume_varying(&self) -> bool {
        self.volume_varying
    }

    /// The volume at a point (`point.normal` is unused there; the incoming direction is the
    /// ray's): its lobes and the light it sends out per metre.
    pub fn eval_volume(&self, point: &Point, space: &Space) -> Closure {
        self.eval_output(self.volume.as_ref(), &self.volume_steps, point, space, &mut Scratch::default(), &mut unlit)
    }

    /// Whether the surface's values change from point to point (textures, coordinates, bumps).
    pub fn varying(&self) -> bool {
        self.varying
    }

    /// The surface at a point, where no lamp shines.
    pub fn eval(&self, point: &Point, space: &Space) -> Closure {
        self.eval_lit(point, space, &mut Scratch::default(), &mut unlit)
    }

    /// The surface at a point. `lit` is the light a surface has there: Shader to RGB makes a colour
    /// of it. `scratch` is room to work in, for whoever evaluates many points.
    pub fn eval_lit(&self, point: &Point, space: &Space, scratch: &mut Scratch, lit: &mut Lit) -> Closure {
        self.eval_output(self.surface.as_ref(), &self.surface_steps, point, space, scratch, lit)
    }

    /// Whether something follows where the camera is, beyond the side a point is seen from.
    pub fn follows_camera(&self) -> bool {
        let camera = |step: &Step| match step.op {
            Op::CameraData => true,
            Op::VectorTransform { from, to, .. } => from == Frame::Camera || to == Frame::Camera,
            _ => false,
        };
        self.steps.iter().any(camera)
    }

    /// Whether the surface's look follows the light on it: it has a Shader to RGB node.
    pub fn follows_light(&self) -> bool {
        self.steps.iter().any(|step| matches!(step.op, Op::ShaderToRgb))
    }

    fn eval_output(&self, output: Option<&Src>, steps: &[usize], point: &Point, space: &Space, scratch: &mut Scratch, lit: &mut Lit) -> Closure {
        let Some(Src::Slot(surface)) = output else { return Closure::default() };
        scratch.begin(self.steps.len(), self.slots);
        self.run_all(steps, point, space, scratch, lit);
        match scratch.slots.get(*surface) {
            Some(Val::S(index)) => scratch.closures.get_mut(*index).map(std::mem::take).unwrap_or_default(),
            _ => Closure::default(),
        }
    }

    #[inline]
    fn read(&self, src: &Src, point: &Point, space: &Space, slots: &[Val]) -> Val {
        match src {
            Src::Const(value) => *value,
            Src::Slot(slot) => slots.get(*slot).copied().unwrap_or(Val::None),
            Src::Implicit(implicit) => match implicit {
                Implicit::Normal => Val::V(point.normal),
                Implicit::Generated => Val::V(space.generated(point.position)),
                Implicit::Uv => Val::V(point.uv.extend(0.0)),
                Implicit::Position => Val::V(point.position),
                Implicit::Index => Val::F(0.0),
            },
        }
    }

    /// Runs a step that only counts, as most do, straight into its slots; says whether it was one.
    #[inline]
    fn run_plain(&self, step: &Step, point: &Point, space: &Space, slots: &mut [Val]) -> bool {
        let input = |at: usize| step.inputs.get(at).map_or(Val::None, |src| self.read(src, point, space, slots));
        let value = match &step.op {
            Op::Math { op, clamp, .. } => {
                let value = op(input(0).f(), input(1).f(), input(2).f());
                Val::F(if *clamp { value.clamp(0.0, 1.0) } else { value })
            }
            Op::MixColor { blend, clamp_factor, clamp_result } => {
                let factor = input(0).f();
                let factor = if *clamp_factor { factor.clamp(0.0, 1.0) } else { factor };
                let mixed = Vec4::from(compositor_color::mix(*blend, factor, input(1).c().to_array(), input(2).c().to_array()));
                Val::C(if *clamp_result { mixed.clamp(Vec4::ZERO, Vec4::ONE) } else { mixed })
            }
            Op::Value => Val::F(input(0).f()),
            Op::Rgb => Val::C(input(0).c()),
            Op::CombineXyz => Val::V(Vec3::new(input(0).f(), input(1).f(), input(2).f())),
            Op::SeparateXyz => {
                let value = input(0).v();
                for (slot, value) in slots.iter_mut().skip(step.base).zip(value.to_array()) {
                    *slot = Val::F(value);
                }
                return true;
            }
            _ => return false,
        };
        if let Some(slot) = slots.get_mut(step.base) {
            *slot = value;
        }
        true
    }

    /// Runs one step. `outputs` is room for its values, kept from step to step.
    #[allow(clippy::too_many_arguments)]
    fn run(&self, index: usize, point: &Point, space: &Space, slots: &mut [Val], closures: &mut Vec<Closure>, outputs: &mut Vec<Val>, lit: &mut Lit) {
        let Some(step) = self.steps.get(index) else { return };
        if self.run_plain(step, point, space, slots) {
            return;
        }
        let input = |at: usize| step.inputs.get(at).map_or(Val::None, |src| self.read(src, point, space, slots));
        let f = |at: usize| input(at).f();
        let v = |at: usize| input(at).v();
        let c = |at: usize| input(at).c();
        let unit = |at: usize| {
            let n = v(at).normalize_or_zero();
            if n == Vec3::ZERO { point.normal } else { n }
        };
        let shader = |at: usize, closures: &mut [Closure]| match input(at) {
            Val::S(index) if step.alone => closures.get_mut(index).map(std::mem::take).unwrap_or_default(),
            Val::S(index) => closures.get(index).cloned().unwrap_or_default(),
            _ => Closure::default(),
        };
        outputs.clear();
        match &step.op {
            Op::Output | Op::Unknown => {}
            // Done above.
            Op::Value | Op::Rgb | Op::MixColor { .. } | Op::Math { .. } | Op::SeparateXyz | Op::CombineXyz => {}
            Op::Invert => {
                let color = c(0).to_array();
                outputs.push(Val::C(Vec4::from(compositor_color::invert(color, f(1), f(2) > 0.5, f(3) > 0.5))));
            }
            Op::HueSaturation => {
                let color = c(0);
                let [hue, saturation, value] = compositor_color::rgb_to_hsv(color.truncate().to_array());
                // Of a surface's colour nothing is more than fully saturated.
                let turned = [(hue + f(1) - 0.5).rem_euclid(1.0), (saturation * f(2)).clamp(0.0, 1.0), value * f(3)];
                let turned = Vec3::from(compositor_color::hsv_to_rgb(turned));
                outputs.push(Val::C(color.truncate().lerp(turned, f(4)).max(Vec3::ZERO).extend(color.w)));
            }
            Op::VectorMath { op, .. } => {
                let out = op(v(0), v(1), v(2), f(3));
                outputs.push(Val::V(out));
                outputs.push(Val::F(out.x));
            }
            Op::MapRange { vector, interpolation, clamp } => {
                if *vector {
                    let (value, from_min, from_max, to_min, to_max) = (v(6), v(7), v(8), v(9), v(10));
                    let axis = |a: usize| map_range(value[a], from_min[a], from_max[a], to_min[a], to_max[a], f(5), interpolation, *clamp);
                    outputs.push(Val::F(0.0));
                    outputs.push(Val::V(Vec3::new(axis(0), axis(1), axis(2))));
                } else {
                    outputs.push(Val::F(map_range(f(0), f(1), f(2), f(3), f(4), f(5), interpolation, *clamp)));
                    outputs.push(Val::V(Vec3::ZERO));
                }
            }
            Op::TextureCoordinate => {
                let reflection = (2.0 * point.normal.dot(point.incoming) * point.normal - point.incoming).normalize_or_zero();
                outputs.extend([
                    Val::V(space.generated(point.position)),
                    Val::V(space.object_normal(point.normal)),
                    Val::V(point.uv.extend(0.0)),
                    Val::V(space.object(point.position)),
                    Val::V(reflection),
                ]);
            }
            Op::SceneTime { seconds, frame } => outputs.extend([Val::F(*seconds), Val::F(*frame)]),
            Op::Attribute(index) => {
                let value = point.reading.value(*index);
                let rgb = value.truncate();
                outputs.extend([Val::C(value), Val::V(rgb), Val::F(rgb.element_sum() / 3.0), Val::F(value.w)]);
            }
            Op::Strand(index) => {
                let value = point.reading.value(*index);
                outputs.extend([
                    Val::F(f32::from(u8::from(value.w > 0.0))),
                    Val::F(value.x),
                    Val::F(value.y),
                    Val::F(2.0 * value.w),
                    Val::F(value.z),
                ]);
            }
            Op::Own(index) => {
                let value = point.reading.own.get(*index).copied().unwrap_or(Vec4::ZERO);
                let rgb = value.truncate();
                outputs.extend([Val::C(value), Val::V(rgb), Val::F(rgb.element_sum() / 3.0), Val::F(value.w)]);
            }
            Op::ObjectData { color, random } => {
                let own = |index: &usize| point.reading.own.get(*index).copied().unwrap_or(Vec4::ONE);
                let location = space.turn_point(Frame::Object, Frame::World, Vec3::ZERO);
                outputs.extend([Val::V(location), Val::C(own(color)), Val::F(own(color).w), Val::F(own(random).x)]);
            }
            Op::GeometryInfo => outputs.extend([
                Val::V(point.position),
                Val::V(point.normal),
                Val::V(point.tangent_axis()),
                Val::V(point.true_normal),
                Val::V(point.incoming),
                Val::F(f32::from(point.backfacing)),
            ]),
            Op::LightPath => {
                let ray = point.ray;
                let is = |holds: bool| Val::F(f32::from(u8::from(holds)));
                let kinds = [RayKind::Camera, RayKind::Shadow, RayKind::Diffuse, RayKind::Glossy];
                outputs.extend(kinds.map(|kind| is(ray.kind == kind)));
                let bounced = matches!(ray.kind, RayKind::Diffuse | RayKind::Glossy);
                let length = if ray.kind == RayKind::Camera && ray.length <= 0.0 { space.view(point.position).length() } else { ray.length };
                outputs.extend([is(bounced && !ray.through), is(ray.through), Val::F(length), Val::F(ray.depth as f32)]);
            }
            Op::CameraData => {
                let seen = space.view(point.position);
                outputs.extend([Val::V(seen.normalize_or_zero()), Val::F(seen.z.abs()), Val::F(seen.length())]);
            }
            Op::VectorTransform { turn, from, to } => outputs.push(Val::V(match turn {
                Turn::Vector => space.turn_vector(*from, *to, v(0)),
                Turn::Point => space.turn_point(*from, *to, v(0)),
                Turn::Normal => space.turn_normal(*from, *to, v(0)),
            })),
            Op::Fresnel => {
                let ior = f(0).max(1e-5);
                let eta = if point.backfacing { 1.0 / ior } else { ior };
                outputs.push(Val::F(fresnel(unit(1).dot(point.incoming), eta)));
            }
            Op::LayerWeight => {
                // Two outputs: Fresnel of an IOR of 1 / (1 − Blend), and Facing, one
                // minus |cos| bent by Blend (0.5 leaves it straight).
                let blend = f(0).clamp(0.0, 1.0 - 1e-5);
                let cosine = unit(1).dot(point.incoming);
                let eta = (1.0 - blend).max(1e-5);
                let eta = if point.backfacing { eta } else { 1.0 / eta };
                let bend = if blend < 0.5 { 2.0 * blend } else { 0.5 / (1.0 - blend) };
                outputs.push(Val::F(fresnel(cosine, eta)));
                outputs.push(Val::F(1.0 - cosine.abs().powf(bend)));
            }
            Op::Principled => {
                let p = Principled {
                    base: c(0).truncate(),
                    metallic: f(1).clamp(0.0, 1.0),
                    roughness: f(2).clamp(0.0, 1.0),
                    ior: f(3),
                    normal: unit(5),
                    subsurface: f(6).clamp(0.0, 1.0),
                    subsurface_radius: v(7),
                    subsurface_scale: f(8),
                    specular_level: f(9).max(0.0),
                    specular_tint: c(10).truncate(),
                    anisotropic: f(11).clamp(0.0, 1.0),
                    anisotropic_rotation: f(12),
                    tangent: {
                        let t = v(13);
                        if t == Vec3::ZERO {
                            space.surface_tangent(point.position, point.normal, point.tangent.truncate())
                        } else {
                            t.normalize_or_zero()
                        }
                    },
                    transmission: f(14).clamp(0.0, 1.0),
                    coat: f(15).clamp(0.0, 1.0),
                    coat_roughness: f(16).clamp(0.0, 1.0),
                    coat_ior: f(17),
                    coat_tint: c(18).truncate(),
                    coat_normal: unit(19),
                    sheen: f(20).max(0.0),
                    sheen_roughness: f(21).clamp(0.0, 1.0),
                    sheen_tint: c(22).truncate(),
                };
                let alpha = f(4).clamp(0.0, 1.0);
                let emission = c(23).truncate() * f(24);
                let closure = Closure { lobes: vec![(1.0, Lobe::Principled(p))], emission, ..Closure::default() };
                let mut closure = closure.scaled(alpha);
                closure.transparent += Vec3::splat(1.0 - alpha);
                outputs.push(push(closures, closure));
            }
            Op::Diffuse => {
                let lobe = Lobe::Diffuse { color: c(0).truncate(), roughness: f(1), normal: unit(2) };
                outputs.push(push(closures, Closure::lobe(lobe)));
            }
            Op::Glossy => {
                let tangent = {
                    let t = v(5);
                    if t == Vec3::ZERO {
                        space.surface_tangent(point.position, point.normal, point.tangent.truncate())
                    } else {
                        t.normalize_or_zero()
                    }
                };
                let lobe = Lobe::Glossy {
                    color: c(0).truncate(),
                    roughness: f(1).clamp(0.0, 1.0),
                    anisotropy: f(2).clamp(-1.0, 1.0),
                    rotation: f(3),
                    normal: unit(4),
                    tangent,
                };
                outputs.push(push(closures, Closure::lobe(lobe)));
            }
            Op::Glass => {
                let lobe = Lobe::Glass { color: c(0).truncate(), roughness: f(1).clamp(0.0, 1.0), ior: f(2).max(1e-3), normal: unit(3) };
                outputs.push(push(closures, Closure::lobe(lobe)));
            }
            Op::Translucent => {
                outputs.push(push(closures, Closure::lobe(Lobe::Translucent { color: c(0).truncate(), normal: unit(1) })));
            }
            Op::Subsurface => {
                let lobe = Lobe::Subsurface { color: c(0).truncate(), radius: v(2) * f(1), normal: unit(3) };
                outputs.push(push(closures, Closure::lobe(lobe)));
            }
            Op::Sheen => {
                let lobe = Lobe::Sheen { color: c(0).truncate(), roughness: f(1).clamp(0.0, 1.0), normal: unit(2) };
                outputs.push(push(closures, Closure::lobe(lobe)));
            }
            Op::Hair { by, random } => {
                let random = random.map_or_else(|| f(12), |index| point.reading.value(index).z);
                let rough = hair::varied(random, f(11));
                let radial = (f(6) * rough).clamp(0.0, 1.0);
                let absorption = match by {
                    Pigment::Absorption => v(4).max(Vec3::ZERO),
                    Pigment::Color => hair::absorption_of(c(0).truncate(), radial),
                    Pigment::Melanin => {
                        let melanin = hair::absorption_of_melanin(f(1) * hair::varied(random, f(10)), f(2));
                        melanin + hair::absorption_of(c(3).truncate(), radial)
                    }
                };
                let along = point.tangent.truncate().normalize_or(point.normal.any_orthonormal_vector());
                let hair = Hair {
                    absorption,
                    roughness: (f(5) * rough).clamp(0.0, 1.0),
                    radial,
                    coat: f(7).clamp(0.0, 1.0),
                    ior: f(8).max(1.0),
                    tilt: f(9),
                    along,
                };
                outputs.push(push(closures, Closure::lobe(Lobe::Hair(hair))));
            }
            Op::Transparent => outputs.push(push(closures, Closure { transparent: c(0).truncate(), ..Closure::default() })),
            Op::Emission => outputs.push(push(closures, Closure { emission: c(0).truncate() * f(1), ..Closure::default() })),
            // Volumes, per metre and unit density: absorption
            // takes away one less the colour, scattering the colour itself.
            Op::VolumeAbsorption => {
                let density = f(1).max(0.0);
                let absorption = (Vec3::ONE - c(0).truncate().clamp(Vec3::ZERO, Vec3::ONE)) * density;
                let lobe = VolumeLobe { absorption, scattering: Vec3::ZERO, phase: Phase::HenyeyGreenstein(0.0) };
                outputs.push(push(closures, Closure { volume: vec![lobe], ..Closure::default() }));
            }
            Op::VolumeScatter { rayleigh } => {
                let density = f(1).max(0.0);
                let scattering = c(0).truncate().clamp(Vec3::ZERO, Vec3::ONE) * density;
                let phase = if *rayleigh { Phase::Rayleigh } else { Phase::HenyeyGreenstein(f(2).clamp(-0.999, 0.999)) };
                outputs
                    .push(push(closures, Closure { volume: vec![VolumeLobe { absorption: Vec3::ZERO, scattering, phase }], ..Closure::default() }));
            }
            Op::PrincipledVolume => {
                // Scattering is the colour; what is not scattered is absorbed, less as the
                // absorption colour's square root rises (one less √colour).
                let density = f(1).max(0.0);
                let color = c(0).truncate().clamp(Vec3::ZERO, Vec3::ONE);
                let absorption_color = c(3).truncate().clamp(Vec3::ZERO, Vec3::ONE);
                let absorbed =
                    (Vec3::ONE - color) * (Vec3::ONE - Vec3::new(absorption_color.x.sqrt(), absorption_color.y.sqrt(), absorption_color.z.sqrt()));
                let lobe = VolumeLobe {
                    absorption: absorbed * density,
                    scattering: color * density,
                    phase: Phase::HenyeyGreenstein(f(2).clamp(-0.999, 0.999)),
                };
                let emission = c(5).truncate().max(Vec3::ZERO) * f(4).max(0.0);
                outputs.push(push(closures, Closure { volume: vec![lobe], emission, ..Closure::default() }));
            }
            Op::MixShader => {
                let factor = f(0).clamp(0.0, 1.0);
                let mixed = if factor == 0.0 {
                    shader(1, closures)
                } else if factor == 1.0 {
                    shader(2, closures)
                } else {
                    shader(1, closures).scaled(1.0 - factor) + shader(2, closures).scaled(factor)
                };
                outputs.push(push(closures, mixed));
            }
            Op::AddShader => {
                let sum = shader(0, closures) + shader(1, closures);
                outputs.push(push(closures, sum));
            }
            Op::ShaderToRgb => {
                let closure = shader(0, closures);
                outputs.push(Val::C(lit(&closure).extend(1.0)));
                outputs.push(Val::F(closure.coverage()));
            }
            Op::Sheet => {
                let clear = 1.0 - f(0).clamp(0.0, 1.0);
                outputs.push(push(closures, Closure { transparent: Vec3::splat(clear), ..Closure::default() }));
            }
            Op::Image { picture, extension, interpolation, weighted, projection } => {
                let look = |picture: &Arc<Picture>| {
                    let at = |place| picture.sample(place, *extension, *interpolation);
                    match projection {
                        Projection::Flat => at(v(0).truncate()),
                        Projection::Globe => at(textures::on_globe(v(0), picture.size()[1])),
                        Projection::Box => {
                            let sides = textures::on_box(v(0), space.object_normal(point.normal), f(2));
                            sides.into_iter().filter(|(_, share)| *share > 0.0).map(|(place, share)| at(place) * share).sum()
                        }
                    }
                };
                let color = picture.as_ref().map_or(Vec4::new(1.0, 0.0, 1.0, 1.0), look);
                let part = if *weighted { color.w } else { 1.0 };
                outputs.push(Val::C((color.truncate() * part).extend(1.0)));
                outputs.push(Val::F(color.w));
            }
            Op::Noise { dims, kind, normalize, colored, classic } => {
                let fractal = Fractal { detail: f(2), roughness: f(3), lacunarity: f(4), offset: f(5), gain: f(6) };
                let p = Domain::of(dims, v(0) * f(1));
                let texture = if *classic { classic::noise_texture } else { noise_texture };
                let (value, color) = texture(p, kind, &fractal, f(7), *normalize, *colored);
                outputs.push(Val::F(value));
                outputs.push(Val::C(color.extend(1.0)));
            }
            Op::Voronoi { dims, distance, feature, normalize, classic } => {
                let scale = f(1);
                let settings = voronoi::Settings {
                    dims: *dims,
                    metric: Metric::parse(distance, f(6)),
                    randomness: f(7).clamp(0.0, 1.0),
                    detail: f(2),
                    roughness: f(3),
                    lacunarity: f(4),
                    smoothness: f(5),
                    normalize: *normalize,
                };
                let found = if *classic {
                    voronoi::outputs(feature, v(0) * scale, &settings.of(ClassicCells(*dims)))
                } else {
                    voronoi::outputs(feature, v(0) * scale, &settings)
                };
                outputs.extend(match found {
                    Found::Edge(distance) => [Val::F(distance), Val::None, Val::None, Val::F(0.0)],
                    Found::Radius(radius) => [Val::F(0.0), Val::None, Val::None, Val::F(radius)],
                    Found::Feature(found) => {
                        let position = if scale != 0.0 { found.position / scale } else { Vec3::ZERO };
                        [Val::F(found.distance), Val::C(found.color.extend(1.0)), Val::V(position), Val::F(0.0)]
                    }
                });
            }
            Op::Gradient { kind } => {
                let value = textures::gradient(kind, v(0)).clamp(0.0, 1.0);
                outputs.push(Val::C(Vec4::new(value, value, value, 1.0)));
                outputs.push(Val::F(value));
            }
            Op::Checker => {
                let first = textures::checker(v(0) * f(3));
                outputs.push(Val::C(if first { c(1) } else { c(2) }));
                outputs.push(Val::F(f32::from(first)));
            }
            Op::Brick => {
                let rows = |index: usize| f(index).round().clamp(0.0, 99.0) as i32;
                let wall =
                    textures::Wall { width: f(8), height: f(9), mortar: f(5), smooth: f(6), offset: (rows(11), f(10)), squash: (rows(13), f(12)) };
                let (tint, mortar) = wall.at(v(0) * f(4));
                let brick = c(1).lerp(c(2), (tint + f(7)).clamp(0.0, 1.0));
                outputs.push(Val::C(brick.lerp(c(3), mortar)));
                outputs.push(Val::F(mortar));
            }
            Op::Wave { kind, bands, rings, profile, classic } => {
                let wave =
                    Wave { kind, bands, rings, profile, distortion: f(2), detail: f(3), detail_scale: f(4), detail_roughness: f(5), phase: f(6) };
                let value = textures::wave(&wave, v(0) * f(1), *classic);
                outputs.push(Val::C(Vec4::new(value, value, value, 1.0)));
                outputs.push(Val::F(value));
            }
            Op::ColorRamp { stops, interpolation } => {
                let color = ramp_at(stops, interpolation, f(0));
                outputs.push(Val::C(color));
                outputs.push(Val::F(color.w));
            }
            Op::SeparateColor { mode } => {
                let [a, b, d] = textures::to_model(mode, c(0).truncate().to_array());
                outputs.extend([Val::F(a), Val::F(b), Val::F(d)]);
            }
            Op::CombineColor { mode } => {
                let rgb = textures::from_model(mode, [f(0), f(1), f(2)]);
                outputs.push(Val::C(Vec3::from(rgb).extend(1.0)));
            }
            Op::Mapping { kind } => outputs.push(Val::V(mapping(kind, v(0), v(1), v(2), v(3)))),
            Op::Bump { invert } => {
                let normal = unit(4);
                let height = f(3);
                let distance = if *invert { -f(1) } else { f(1) };
                let strength = f(0).max(0.0);
                let bent = if step.height.is_empty() || distance == 0.0 {
                    normal
                } else {
                    let t1 = {
                        let along = point.dpdu - normal * normal.dot(point.dpdu);
                        let along = along.normalize_or_zero();
                        if along != Vec3::ZERO { along } else { point.tangent_axis() }
                    };
                    let t2 = normal.cross(t1);
                    let size = point.position.abs().max_element().max(1.0);
                    let epsilon = if point.footprint > 0.0 { (point.footprint * f(2).max(0.0)).max(BUMP_FLOOR * size) } else { BUMP_STEP * size };
                    let mut at = |offset: Vec3| {
                        let moved = point.moved(offset);
                        let mut scratch = slots.to_vec();
                        let (mut scratch_closures, mut scratch_outputs) = (Vec::new(), Vec::new());
                        for dependency in &step.height {
                            self.run(*dependency, &moved, space, &mut scratch, &mut scratch_closures, &mut scratch_outputs, lit);
                        }
                        step.inputs.get(3).map_or(0.0, |src| self.read(src, &moved, space, &scratch).f())
                    };
                    let gradient = t1 * ((at(t1 * epsilon) - height) / epsilon) + t2 * ((at(t2 * epsilon) - height) / epsilon);
                    (normal - gradient * distance).normalize_or_zero()
                };
                let out = (normal * (1.0 - strength.min(1.0)) + bent * strength.min(1.0)).normalize_or_zero();
                outputs.push(Val::V(if out == Vec3::ZERO { normal } else { out }));
            }
            Op::NormalMap { space: kind } => {
                let strength = f(0).max(0.0);
                let color = c(1).truncate() * 2.0 - Vec3::ONE;
                let normal = point.normal;
                let mapped = match kind.as_str() {
                    "object" => space.world_normal(color),
                    "world" => color.normalize_or_zero(),
                    _ => {
                        let tangent = point.tangent.truncate();
                        let tangent = (tangent - normal * normal.dot(tangent)).normalize_or_zero();
                        if tangent == Vec3::ZERO {
                            normal
                        } else {
                            let bitangent = normal.cross(tangent) * if point.tangent.w < 0.0 { -1.0 } else { 1.0 };
                            (tangent * color.x + bitangent * color.y + normal * color.z).normalize_or_zero()
                        }
                    }
                };
                let out = (normal + (mapped - normal) * strength).normalize_or_zero();
                outputs.push(Val::V(if out == Vec3::ZERO { normal } else { out }));
            }
        }
        // An output the step has no value for is empty, whatever another point left there.
        let values = outputs.iter().copied().chain(std::iter::repeat(Val::None));
        for (slot, value) in slots.iter_mut().skip(step.base).take(step.count).zip(values) {
            *slot = value;
        }
    }
}

/// How far Bump looks around a point for the height's slope, in metres, where the width of a pixel
/// is not known; and the least it looks, which positions' rounding still leaves a slope.
const BUMP_STEP: f32 = 1e-3;
const BUMP_FLOOR: f32 = 1e-5;

fn push(closures: &mut Vec<Closure>, closure: Closure) -> Val {
    closures.push(closure);
    Val::S(closures.len() - 1)
}

/// Dielectric Fresnel reflectance for the cosine on the incident side and the relative index.
pub fn fresnel(cosine: f32, eta: f32) -> f32 {
    let c = cosine.abs();
    let g2 = eta * eta - 1.0 + c * c;
    if g2 <= 0.0 {
        return 1.0;
    }
    let g = g2.sqrt();
    let a = (g - c) / (g + c);
    let b = (c * (g + c) - 1.0) / (c * (g - c) + 1.0);
    0.5 * a * a * (1.0 + b * b)
}

fn rotation(euler: Vec3) -> Mat3 {
    Mat3::from_rotation_z(euler.z) * Mat3::from_rotation_y(euler.y) * Mat3::from_rotation_x(euler.x)
}

/// The Mapping node.
fn mapping(kind: &str, vector: Vec3, location: Vec3, euler: Vec3, scale: Vec3) -> Vec3 {
    let turn = rotation(euler);
    let safe = |value: f32| if value != 0.0 { 1.0 / value } else { 0.0 };
    match kind {
        "texture" => {
            let inverse = Vec3::new(safe(scale.x), safe(scale.y), safe(scale.z));
            (turn.transpose() * (vector - location)) * inverse
        }
        "vector" => turn * (vector * scale),
        "normal" => (turn * (vector * Vec3::new(safe(scale.x), safe(scale.y), safe(scale.z)))).normalize_or_zero(),
        _ => turn * (vector * scale) + location,
    }
}

/// The Color Ramp at `at`.
fn ramp_at(stops: &[(f32, Vec4)], interpolation: &str, at: f32) -> Vec4 {
    let Some(&(first_at, first)) = stops.first() else { return Vec4::ZERO };
    if at <= first_at {
        return first;
    }
    for pair in stops.windows(2) {
        let [(a_at, a), (b_at, b)] = pair else { continue };
        if at < *b_at {
            if interpolation == "constant" {
                return *a;
            }
            let span = b_at - a_at;
            let mut t = if span > 0.0 { (at - a_at) / span } else { 1.0 };
            if interpolation == "ease" {
                t = t * t * (3.0 - 2.0 * t);
            }
            return a.lerp(*b, t);
        }
    }
    stops.last().map_or(first, |(_, last)| *last)
}

/// A point on a flat plane in world space facing +Z, for evaluating texture nodes alone.
pub fn plane_point(uv: Vec2) -> Point<'static> {
    let mut point = Point::at(Vec3::new(2.0 * uv.x - 1.0, 2.0 * uv.y - 1.0, 0.0), Vec3::Z);
    point.uv = uv;
    point.dpdu = Vec3::X * 2.0;
    point.dpdv = Vec3::Y * 2.0;
    point.tangent = Vec4::new(1.0, 0.0, 0.0, 1.0);
    point
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_scene_model::node_tree::Link;
    use serde_json::json;
    use std::f32::consts::PI;

    fn node(id: u32, kind: &str, values: Value) -> Node {
        Node {
            id,
            kind: kind.into(),
            location: [0.0, 0.0],
            values: values.as_object().map(|map| map.clone().into_iter().collect()).unwrap_or_default(),
        }
    }

    fn link(from: u32, from_socket: &str, to: u32, to_socket: &str) -> Link {
        Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() }
    }

    fn group(nodes: Vec<Node>, links: Vec<Link>) -> NodeGroup {
        let group = NodeGroup { id: 1, name: "Shader".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links };
        group.validate(&[]).unwrap();
        group
    }

    #[test]
    fn a_new_shader_group_is_the_default_principled_surface() {
        let scene = Scene::default();
        let program = Program::new(&scene, &NodeGroup::shader(1, "Shader", 2, 3), &mut Pictures::default());
        assert!(!program.varying());
        let closure = program.eval(&plane_point(Vec2::splat(0.5)), &Space::identity());
        let flat = closure.flatten();
        assert!((flat.base - Vec3::splat(0.8)).length() < 1e-6);
        assert_eq!((flat.metallic, flat.roughness, flat.alpha), (0.0, 0.5, 1.0));
        let Some((_, Lobe::Principled(p))) = closure.lobes.first() else { panic!("{closure:?}") };
        assert!((p.f0() - Vec3::splat(0.04)).length() < 1e-6);
    }

    #[test]
    fn a_checker_into_a_mix_of_diffuse_and_emission_varies() {
        let scene = Scene::default();
        let g = group(
            vec![
                node(1, "checkerTexture", json!({ "Scale": 2.0 })),
                node(2, "diffuseBsdf", json!({})),
                node(3, "emission", json!({ "Strength": 3.0 })),
                node(4, "mixShader", json!({})),
                node(5, "materialOutput", json!({})),
            ],
            vec![
                link(1, "Color", 2, "Color"),
                link(1, "Fac", 4, "Fac"),
                link(2, "BSDF", 4, "Shader"),
                link(3, "Emission", 4, "Shader_001"),
                link(4, "Shader", 5, "Surface"),
            ],
        );
        let program = Program::new(&scene, &g, &mut Pictures::default());
        assert!(program.varying());
        let first = program.eval(&plane_point(Vec2::new(0.1, 0.1)), &Space::identity());
        let second = program.eval(&plane_point(Vec2::new(0.6, 0.1)), &Space::identity());
        // Generated coordinates of the unit space over the plane: one square lit, one not.
        assert_ne!(first.emission, second.emission);
        assert!(first.emission.x == 0.0 || second.emission.x == 0.0);
        assert!(first.emission.x == 3.0 || second.emission.x == 3.0);
    }

    #[test]
    fn layer_weight_facing_rises_towards_the_silhouette() {
        let scene = Scene::default();
        // Facing into an emission's strength: 0 seen head-on, near 1 at a grazing angle.
        let g = group(
            vec![node(1, "layerWeight", json!({ "Blend": 0.5 })), node(2, "emission", json!({})), node(3, "materialOutput", json!({}))],
            vec![link(1, "Facing", 2, "Strength"), link(2, "Emission", 3, "Surface")],
        );
        let program = Program::new(&scene, &g, &mut Pictures::default());
        let seen = |incoming: Vec3| {
            let mut point = Point::at(Vec3::ZERO, Vec3::Z);
            point.incoming = incoming.normalize();
            program.eval(&point, &Space::identity()).emission.x
        };
        assert!(seen(Vec3::Z).abs() < 1e-5, "head-on");
        assert!((seen(Vec3::new(1.0, 0.0, 1.0)) - (1.0 - std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-4, "45°");
        assert!(seen(Vec3::new(1.0, 0.0, 0.02)) > 0.97, "grazing");
        // Its Fresnel is the Fresnel node's at an IOR of 1 / (1 − Blend) = 2.
        let fresnel_of = |kind: &str, values: Value, socket: &str| {
            let g = group(
                vec![node(1, kind, values), node(2, "emission", json!({})), node(3, "materialOutput", json!({}))],
                vec![link(1, socket, 2, "Strength"), link(2, "Emission", 3, "Surface")],
            );
            let program = Program::new(&scene, &g, &mut Pictures::default());
            let mut point = Point::at(Vec3::ZERO, Vec3::Z);
            point.incoming = Vec3::new(1.0, 0.0, 1.0).normalize();
            program.eval(&point, &Space::identity()).emission.x
        };
        let layer = fresnel_of("layerWeight", json!({ "Blend": 0.5 }), "Fresnel");
        assert!(layer > 0.0 && (layer - fresnel_of("fresnel", json!({ "IOR": 2.0 }), "Fac")).abs() < 1e-5, "{layer}");
    }

    #[test]
    fn bump_bends_the_normal_up_a_slope() {
        let scene = Scene::default();
        // Height = the point's x: the normal tilts towards −x.
        let g = group(
            vec![
                node(1, "textureCoordinate", json!({})),
                node(2, "separateXyz", json!({})),
                node(3, "bump", json!({ "Distance": 1.0 })),
                node(4, "diffuseBsdf", json!({})),
                node(5, "materialOutput", json!({})),
            ],
            vec![link(1, "Object", 2, "Vector"), link(2, "X", 3, "Height"), link(3, "Normal", 4, "Normal"), link(4, "BSDF", 5, "Surface")],
        );
        let program = Program::new(&scene, &g, &mut Pictures::default());
        let closure = program.eval(&plane_point(Vec2::splat(0.5)), &Space::identity());
        let Some((_, Lobe::Diffuse { normal, .. })) = closure.lobes.first() else { panic!() };
        let expected = Vec3::new(-1.0, 0.0, 1.0).normalize();
        assert!((*normal - expected).length() < 1e-3, "{normal}");
    }

    #[test]
    fn an_attribute_is_mixed_across_its_triangle_and_bumps_the_normal() {
        let scene = Scene::default();
        let g = group(
            vec![
                node(1, "attribute", json!({ "Name": "height" })),
                node(2, "bump", json!({ "Distance": 1.0 })),
                node(3, "attribute", json!({ "Name": "tint" })),
                node(4, "diffuseBsdf", json!({})),
                node(5, "materialOutput", json!({})),
            ],
            vec![link(1, "Fac", 2, "Height"), link(2, "Normal", 4, "Normal"), link(3, "Color", 4, "Color"), link(4, "BSDF", 5, "Surface")],
        );
        let program = Program::new(&scene, &g, &mut Pictures::default());
        assert!(program.varying());
        // A triangle with corners (0, 0), (2, 0), (0, 2), whose height grows by 0.5 a metre along x.
        let mut corners = vec![[Vec4::ZERO; 3]; 2];
        for (index, name) in program.attributes().iter().enumerate() {
            corners[index] = match name.as_str() {
                "height" => [Vec4::ZERO, Vec4::new(1.0, 1.0, 1.0, 1.0), Vec4::ZERO],
                _ => [Vec4::X, Vec4::Y, Vec4::Z],
            };
        }
        let mut point = Point::at(Vec3::new(0.5, 1.0, 0.0), Vec3::Z);
        point.reading = crate::Reading {
            corners: &corners,
            own: &[],
            weights: Vec2::new(0.25, 0.5),
            across: crate::Reading::slopes(Vec3::X * 2.0, Vec3::Y * 2.0),
        };
        let closure = program.eval(&point, &Space::identity());
        let Some((_, Lobe::Diffuse { normal, color, .. })) = closure.lobes.first() else { panic!() };
        assert!((*color - Vec3::new(0.25, 0.25, 0.5)).length() < 1e-6, "{color}");
        assert!((*normal - Vec3::new(-0.5, 0.0, 1.0).normalize()).length() < 1e-3, "{normal}");
    }

    #[test]
    fn a_bump_looks_a_tenth_of_a_pixel_to_the_side() {
        let scene = Scene::default();
        // Stripes a millimetre apart are flat to a look of exactly one stripe, and steep to a short one.
        let g = group(
            vec![
                node(1, "textureCoordinate", json!({})),
                node(2, "waveTexture", json!({ "Scale": 1000.0 / 20.0 * std::f64::consts::TAU })),
                node(3, "bump", json!({ "Distance": 0.001 })),
                node(4, "diffuseBsdf", json!({})),
                node(5, "materialOutput", json!({})),
            ],
            vec![link(1, "Object", 2, "Vector"), link(2, "Fac", 3, "Height"), link(3, "Normal", 4, "Normal"), link(4, "BSDF", 5, "Surface")],
        );
        let program = Program::new(&scene, &g, &mut Pictures::default());
        let tilt = |footprint: f32| {
            let mut point = plane_point(Vec2::new(0.500_1, 0.5));
            point.footprint = footprint;
            let closure = program.eval(&point, &Space::identity());
            let Some((_, Lobe::Diffuse { normal, .. })) = closure.lobes.first() else { panic!() };
            normal.x.abs()
        };
        assert!(tilt(0.01) < 0.05, "a pixel of ten stripes: {}", tilt(0.01));
        assert!(tilt(0.000_5) > 0.5, "a pixel of half a stripe: {}", tilt(0.000_5));
    }

    #[test]
    fn color_ramps_and_mapping() {
        let stops = vec![(0.25, Vec4::new(1.0, 0.0, 0.0, 1.0)), (0.75, Vec4::new(0.0, 0.0, 1.0, 1.0))];
        assert_eq!(ramp_at(&stops, "linear", 0.0), stops[0].1);
        assert_eq!(ramp_at(&stops, "linear", 0.5), Vec4::new(0.5, 0.0, 0.5, 1.0));
        assert_eq!(ramp_at(&stops, "constant", 0.7), stops[0].1);
        assert_eq!(ramp_at(&stops, "linear", 0.9), stops[1].1);
        let p = mapping("point", Vec3::X, Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, PI / 2.0), Vec3::splat(2.0));
        assert!((p - Vec3::new(0.0, 2.0, 1.0)).length() < 1e-6);
        let back = mapping("texture", p, Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, PI / 2.0), Vec3::splat(2.0));
        assert!((back - Vec3::X).length() < 1e-6);
        assert!((fresnel(1.0, 1.5) - 0.04).abs() < 1e-6);
    }
}
