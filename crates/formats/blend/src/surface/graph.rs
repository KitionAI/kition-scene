//! A material's node tree as a shader group. Each node becomes the shader node of the same
//! meaning, with its settings, its unlinked values, and its links; node groups are laid out in
//! place, reroutes are skipped, and only what reaches the surface is read.

use std::collections::{BTreeSet, HashMap};

use kition_scene_model::Id;
use kition_scene_model::node_tree::{self, Implicit, Link, Node, NodeGroup, NodeKind, Socket, SocketDefault, SocketType, Tree};
use serde_json::{Value, json};

use super::{Images, inputs, rgba, scalar};
use crate::file::View;
use crate::{id_name, list};

/// The most nodes read from one material, and the deepest groups go into each other.
const MAX_NODES: usize = 4096;
const MAX_DEPTH: usize = 32;

/// What reading a material's nodes gives.
pub struct Graph {
    /// The shader group; its ids count from 1 and are given anew when it is placed.
    pub group: NodeGroup,
    /// Every node that reaches the surface has the same meaning here.
    pub whole: bool,
    /// The surface needs its nodes: the material's own fields do not say all of it.
    pub needed: bool,
}

/// Where a socket's value comes from.
enum Feed<'a> {
    /// The value a socket keeps for when nothing links into it.
    Kept(View<'a>),
    /// Another node's output, in the group node it is inside of.
    From {
        path: Vec<View<'a>>,
        node: View<'a>,
        output: String,
    },
    Nothing,
}

/// A node's counterpart here.
struct Twin {
    kind: &'static str,
    settings: Vec<(&'static str, &'static str)>,
    /// Input sockets by their names there and here, where these differ.
    inputs: Vec<(&'static str, &'static str)>,
    outputs: Vec<(&'static str, &'static str)>,
    values: Vec<(&'static str, Value)>,
    whole: bool,
}

fn twin(kind: &'static str) -> Twin {
    Twin { kind, settings: Vec::new(), inputs: Vec::new(), outputs: Vec::new(), values: Vec::new(), whole: true }
}

impl Twin {
    fn set(mut self, id: &'static str, choices: &[&'static str], index: Option<i64>) -> Self {
        match index.and_then(|index| usize::try_from(index).ok()).and_then(|index| choices.get(index)).filter(|choice| !choice.is_empty()) {
            Some(choice) => self.settings.push((id, choice)),
            None => self.whole = false,
        }
        self
    }

    fn flag(mut self, id: &'static str, on: bool) -> Self {
        self.settings.push((id, if on { "true" } else { "false" }));
        self
    }

    fn renamed(mut self, inputs: &[(&'static str, &'static str)], outputs: &[(&'static str, &'static str)]) -> Self {
        self.inputs.extend_from_slice(inputs);
        self.outputs.extend_from_slice(outputs);
        self
    }

    fn value(mut self, id: &'static str, value: Value) -> Self {
        self.values.push((id, value));
        self
    }

    fn only_if(mut self, whole: bool) -> Self {
        self.whole &= whole;
        self
    }
}

const BLENDS: &[&str] = &[
    "mix",
    "add",
    "multiply",
    "subtract",
    "screen",
    "divide",
    "difference",
    "darken",
    "lighten",
    "overlay",
    "dodge",
    "burn",
    "hue",
    "saturation",
    "value",
    "color",
    "softLight",
    "linearLight",
    "exclusion",
];
const MATH: &[&str] = &[
    "add",
    "subtract",
    "multiply",
    "divide",
    "sine",
    "cosine",
    "tangent",
    "arcsine",
    "arccosine",
    "arctangent",
    "power",
    "logarithm",
    "minimum",
    "maximum",
    "round",
    "lessThan",
    "greaterThan",
    "modulo",
    "absolute",
    "arctan2",
    "floor",
    "ceil",
    "fract",
    "sqrt",
    "inverseSqrt",
    "sign",
    "exponent",
    "radians",
    "degrees",
    "sinh",
    "cosh",
    "tanh",
    "trunc",
    "snap",
    "wrap",
    "compare",
    "multiplyAdd",
    "pingpong",
    "smoothMin",
    "smoothMax",
    "flooredModulo",
];
const VECTOR_MATH: &[&str] = &[
    "add",
    "subtract",
    "multiply",
    "divide",
    "crossProduct",
    "project",
    "reflect",
    "dotProduct",
    "distance",
    "length",
    "scale",
    "normalize",
    "snap",
    "floor",
    "ceil",
    "modulo",
    "fraction",
    "absolute",
    "minimum",
    "maximum",
    "wrap",
    "sine",
    "cosine",
    "tangent",
    "refract",
    "faceforward",
    "multiplyAdd",
    "power",
    "sign",
    "round",
];
const DIMENSIONS: &[&str] = &["", "1d", "2d", "3d"];
const COLOR_MODES: &[&str] = &["rgb", "hsv", "hsl"];

fn unlinked(node: View<'_>, name: &str) -> bool {
    inputs(node).find(|socket| socket.text("identifier").as_deref() == Some(name)).is_none_or(|socket| socket.pointer("link") == 0)
}

/// The counterpart of a node, or `None` for one without.
fn twin_of(node: View<'_>, name: &str, further_uvs: &BTreeSet<String>) -> Option<Twin> {
    let stored = node.follow("storage");
    let field = |field: &str| stored.and_then(|view| view.int(field));
    let (first, second) = (node.int("custom1"), node.int("custom2"));
    let distribution = if first == Some(2) { "ggx" } else { "multiGgx" };
    Some(match name {
        "ShaderNodeBsdfPrincipled" => twin("principledBsdf")
            .set("distribution", &[distribution], Some(0))
            .only_if(unlinked(node, "Thin Film Thickness") && input_value(node, "Thin Film Thickness").unwrap_or(0.0) == 0.0),
        "ShaderNodeBsdfDiffuse" => twin("diffuseBsdf"),
        "ShaderNodeBsdfAnisotropic" | "ShaderNodeBsdfGlossy" => twin("glossyBsdf").set("distribution", &[distribution], Some(0)),
        "ShaderNodeBsdfGlass" => twin("glassBsdf").set("distribution", &[distribution], Some(0)),
        "ShaderNodeBsdfRefraction" => twin("glassBsdf").only_if(false),
        "ShaderNodeBsdfTranslucent" => twin("translucentBsdf"),
        "ShaderNodeBsdfTransparent" => twin("transparentBsdf"),
        "ShaderNodeSubsurfaceScattering" => twin("subsurfaceScattering"),
        "ShaderNodeBsdfSheen" => twin("sheenBsdf"),
        "ShaderNodeBsdfHairPrincipled" => {
            let by = field("parametrization").or(first);
            twin("principledHairBsdf").set("parametrization", &["color", "melanin", "absorption"], by).only_if(field("model").unwrap_or(0) == 0)
        }
        "ShaderNodeEmission" => twin("emission"),
        "ShaderNodeBackground" => twin("emission").renamed(&[], &[("Background", "Emission")]),
        "ShaderNodeMixShader" => twin("mixShader"),
        "ShaderNodeAddShader" => twin("addShader"),
        "ShaderNodeVolumeAbsorption" => twin("volumeAbsorption"),
        "ShaderNodeVolumeScatter" => twin("volumeScatter").only_if(first.unwrap_or(0) == 0),
        "ShaderNodeVolumePrincipled" => twin("principledVolume"),
        "ShaderNodeTexNoise" => twin("noiseTexture")
            .set("noiseDimensions", DIMENSIONS, field("dimensions"))
            .set("noiseType", &["multifractal", "fbm", "hybridMultifractal", "ridgedMultifractal", "heteroTerrain"], field("type"))
            .flag("normalize", field("normalize").unwrap_or(1) != 0)
            .only_if(field("dimensions") != Some(1)),
        "ShaderNodeTexVoronoi" => twin("voronoiTexture")
            .set("voronoiDimensions", DIMENSIONS, field("dimensions"))
            .set("feature", &["f1", "f2", "smoothF1", "distanceToEdge", "nSphereRadius"], field("feature"))
            .set("distance", &["euclidean", "manhattan", "chebychev", "minkowski"], field("distance"))
            .flag("normalize", field("normalize").unwrap_or(0) != 0)
            .only_if(field("dimensions") != Some(1)),
        "ShaderNodeTexGradient" => twin("gradientTexture").set(
            "gradientType",
            &["linear", "quadratic", "easing", "diagonal", "radial", "quadraticSphere", "spherical"],
            field("gradient_type"),
        ),
        "ShaderNodeTexChecker" => twin("checkerTexture"),
        "ShaderNodeTexBrick" => {
            let brick = stored?;
            let number = |name: &str, usual: f32| json!(brick.f32(name).filter(|value| value.is_finite()).unwrap_or(usual));
            twin("brickTexture")
                .value("Offset", number("offset", 0.5))
                .value("Offset Rows", json!(brick.int("offset_freq").unwrap_or(2)))
                .value("Squash", number("squash", 1.0))
                .value("Squash Rows", json!(brick.int("squash_freq").unwrap_or(2)))
        }
        "ShaderNodeTexWave" => twin("waveTexture")
            .set("waveType", &["bands", "rings"], field("wave_type"))
            .set("bandsDirection", &["x", "y", "z", "diagonal"], field("bands_direction"))
            .set("ringsDirection", &["x", "y", "z", "spherical"], field("rings_direction"))
            .set("waveProfile", &["sin", "saw", "tri"], field("wave_profile")),
        "ShaderNodeTexImage" => twin("imageTexture")
            .set("interpolation", &["linear", "closest", "cubic", "cubic"], field("interpolation"))
            .set("extension", &["repeat", "extend", "clip", "mirror"], field("extension"))
            .set("colorSpace", &["srgb", "nonColor"], Some(i64::from(holds_numbers(node))))
            .set("projection", &["flat", "box"], field("projection"))
            .value("Blend", json!(stored.and_then(|image| image.f32("projection_blend")).filter(|blend| blend.is_finite()).unwrap_or(0.0)))
            .only_if(matches!(field("projection").unwrap_or(0), 0 | 1)),
        "ShaderNodeTexEnvironment" => twin("imageTexture")
            .set("projection", &["equirectangular"], Some(0))
            .set("interpolation", &["linear", "closest", "cubic", "cubic"], field("interpolation"))
            .set("colorSpace", &["srgb", "nonColor"], Some(i64::from(holds_numbers(node))))
            .only_if(field("projection").unwrap_or(0) == 0),
        "ShaderNodeValToRGB" => {
            let band = stored?;
            let count = band.int("tot").and_then(|count| usize::try_from(count).ok())?.min(32);
            let kept = band.nested("data")?;
            let stops: Option<Vec<Value>> = (0..count)
                .map(|index| {
                    let stop = band.file.view("CBData", kept.at + index * kept.info.size, kept.block)?;
                    let numbers: Option<Vec<f32>> = ["r", "g", "b", "a", "pos"].iter().map(|name| stop.f32(name).filter(|v| v.is_finite())).collect();
                    let [r, g, b, a, position] = numbers?.try_into().ok()?;
                    Some(json!([position, [r, g, b, a]]))
                })
                .collect();
            let kind = band.int("ipotype");
            twin("colorRamp")
                .value("ramp", json!({ "elements": stops? }))
                .set("interpolation", &["linear", "ease", "ease", "ease", "constant"], kind)
                .only_if(!matches!(kind, Some(2 | 3)) && band.int("color_mode").unwrap_or(0) == 0)
        }
        "ShaderNodeMapRange" => twin("mapRange")
            .set("dataType", &["float", "floatVector"], Some(i64::from(field("data_type") == Some(48))))
            .set("interpolationType", &["linear", "stepped", "smoothstep", "smootherstep"], field("interpolation_type"))
            .flag("clamp", field("clamp").unwrap_or(1) != 0),
        "ShaderNodeClamp" => {
            twin("mapRange").flag("clamp", true).renamed(&[("Min", "From Min"), ("Max", "From Max"), ("Min", "To Min"), ("Max", "To Max")], &[])
        }
        "ShaderNodeMath" => twin("math").set("operation", MATH, first).flag("useClamp", second.unwrap_or(0) & 1 != 0),
        "ShaderNodeVectorMath" => twin("vectorMath").set("operation", VECTOR_MATH, first),
        "ShaderNodeMapping" => twin("mapping").set("vectorType", &["point", "texture", "vector", "normal"], first),
        "ShaderNodeBump" => {
            let bump = twin("bump").flag("invert", first.unwrap_or(0) != 0);
            // Before the filter's width could be set it was a whole pixel.
            let settable = inputs(node).any(|socket| socket.text("identifier").as_deref() == Some("Filter Width"));
            if settable { bump } else { bump.value("Filter Width", json!(1.0)) }
        }
        "ShaderNodeNormalMap" => twin("normalMap").set("space", &["tangent", "object", "world"], field("space")),
        "ShaderNodeSeparateColor" => twin("separateColor").set("mode", COLOR_MODES, field("mode")),
        "ShaderNodeCombineColor" => twin("combineColor").set("mode", COLOR_MODES, field("mode")),
        "ShaderNodeSeparateRGB" => twin("separateColor").renamed(&[("Image", "Color")], &[("R", "Red"), ("G", "Green"), ("B", "Blue")]),
        "ShaderNodeCombineRGB" => twin("combineColor").renamed(&[("R", "Red"), ("G", "Green"), ("B", "Blue")], &[("Image", "Color")]),
        "ShaderNodeSeparateXYZ" => twin("separateXyz"),
        "ShaderNodeCombineXYZ" => twin("combineXyz"),
        "ShaderNodeInvert" => twin("invert"),
        "ShaderNodeHueSaturation" => twin("hueSaturation").renamed(&[("Color", "Image")], &[("Color", "Image")]),
        // A straight line through the colour, for values that nothing drives.
        "ShaderNodeBrightContrast" => {
            let (bright, contrast) = (input_value(node, "Bright").unwrap_or(0.0), input_value(node, "Contrast").unwrap_or(0.0));
            twin("vectorMath")
                .set("operation", &["multiplyAdd"], Some(0))
                .value("Vector_001", json!(vec![1.0 + contrast; 3]))
                .value("Vector_002", json!(vec![bright - 0.5 * contrast; 3]))
                .renamed(&[("Color", "Vector")], &[("Color", "Vector")])
                .only_if(unlinked(node, "Bright") && unlinked(node, "Contrast"))
        }
        // A power of each channel.
        "ShaderNodeGamma" => {
            twin("vectorMath").set("operation", &["power"], Some(0)).renamed(&[("Color", "Vector"), ("Gamma", "Vector_001")], &[("Color", "Vector")])
        }
        // A colour read as a number is its luminance.
        "ShaderNodeRGBToBW" => twin("math").value("Value_001", json!(0.0)).renamed(&[("Color", "Value")], &[("Val", "Value")]),
        "ShaderNodeRGB" => {
            let color = list(node, "outputs", 8).next().and_then(rgba)?;
            twin("rgb").value("Color", json!(color))
        }
        "ShaderNodeValue" => {
            let value = list(node, "outputs", 8).next().and_then(scalar)?;
            twin("value").value("Value", json!(value))
        }
        "ShaderNodeTexCoord" => twin("textureCoordinate").only_if(node.pointer("id") == 0),
        "ShaderNodeUVMap" => match stored.and_then(|view| view.text("uv_map")).filter(|name| further_uvs.contains(name)) {
            Some(name) => twin("attribute").value("Name", json!(name)).renamed(&[], &[("UV", "Vector")]),
            None => twin("textureCoordinate"),
        },
        // What the mesh or the instance keeps: an object's own properties stay behind.
        "ShaderNodeAttribute" => twin("attribute").value("Name", json!(stored?.text("name")?)).set(
            "attributeType",
            &["geometry", "", "instancer"],
            field("type").or(Some(0)),
        ),
        "ShaderNodeObjectInfo" => twin("objectData"),
        "ShaderNodeHairInfo" => twin("hairInfo"),
        // Without a name it is the mesh's active colour, which a material cannot tell.
        "ShaderNodeVertexColor" => {
            let name = stored?.text("layer_name")?;
            let known = !name.is_empty();
            twin("attribute").value("Name", json!(name)).only_if(known)
        }
        "ShaderNodeNewGeometry" => twin("geometryInfo"),
        "ShaderNodeCameraData" => twin("cameraData"),
        "ShaderNodeLightPath" => twin("lightPath"),
        "ShaderNodeShaderToRGB" => twin("shaderToRgb"),
        "ShaderNodeVectorTransform" => {
            let frames = &["world", "object", "camera"];
            twin("vectorTransform")
                .set("transformType", &["vector", "point", "normal"], field("type"))
                .set("convertFrom", frames, field("convert_from"))
                .set("convertTo", frames, field("convert_to"))
        }
        "ShaderNodeFresnel" => twin("fresnel"),
        "ShaderNodeLayerWeight" => twin("layerWeight"),
        "ShaderNodeMix" => {
            let (value, result) = match field("data_type") {
                Some(1) => ([("A_Vector", "A"), ("B_Vector", "B")], "Result_Vector"),
                Some(2) => ([("A_Color", "A"), ("B_Color", "B")], "Result_Color"),
                _ => ([("A_Float", "A"), ("B_Float", "B")], "Result_Float"),
            };
            let blend = if field("data_type") == Some(2) { field("blend_type") } else { Some(0) };
            twin("mixColor")
                .set("blendType", BLENDS, blend)
                .flag("clampFactor", field("clamp_factor").unwrap_or(1) != 0)
                .flag("clampResult", field("clamp_result").unwrap_or(0) != 0)
                .renamed(&value, &[(result, "Result")])
                .renamed(&[("Factor_Float", "Factor")], &[])
                .only_if(field("data_type") != Some(14) && !(field("data_type") == Some(1) && field("factor_mode") == Some(1)))
        }
        "ShaderNodeMixRGB" => twin("mixColor")
            .set("blendType", BLENDS, first)
            .flag("clampFactor", true)
            .flag("clampResult", second.unwrap_or(0) & 2 != 0)
            .renamed(&[("Fac", "Factor"), ("Color1", "A"), ("Color2", "B")], &[("Color", "Result")]),
        _ => return None,
    })
}

/// Whether the picture of a node is kept as light or plain numbers, not as sRGB.
fn holds_numbers(node: View<'_>) -> bool {
    let space = node.follow("id").and_then(|image| image.nested("colorspace_settings")).and_then(|space| space.text("name"));
    space.is_some_and(|name| matches!(name.as_str(), "Non-Color" | "Raw" | "Generic Data" | "Linear Rec.709" | "Linear"))
}

fn input_value(node: View<'_>, name: &str) -> Option<f32> {
    inputs(node).find(|socket| socket.text("identifier").as_deref() == Some(name)).and_then(scalar)
}

/// A socket's kept value as the node here takes it.
fn kept(socket: View<'_>, kind: &Socket) -> Option<Value> {
    let numbers = |count: usize| {
        let values = socket.follow("default_value")?.floats("value")?;
        let values = values.get(..count.min(values.len()))?;
        values.iter().all(|value| value.is_finite()).then(|| values.to_vec())
    };
    match kind.kind {
        SocketType::Float => scalar(socket).map(|value| json!(if kind.is_angle() { value.to_degrees() } else { value })),
        SocketType::Vector => {
            // A number stands for three alike.
            let values = numbers(3).filter(|values| values.len() == 3).or_else(|| Some(vec![scalar(socket)?; 3]))?;
            let turned: Vec<f32> = if kind.is_angle() { values.iter().map(|angle| angle.to_degrees()).collect() } else { values };
            (turned.len() == 3).then(|| json!(turned))
        }
        SocketType::Color => rgba(socket).map(|color| json!(color)),
        _ => None,
    }
}

fn is_default(value: &Value, default: SocketDefault) -> bool {
    let numbers = |value: &Value| match value {
        Value::Array(items) => items.iter().filter_map(Value::as_f64).collect(),
        other => other.as_f64().into_iter().collect::<Vec<f64>>(),
    };
    let (mine, theirs) = (numbers(value), numbers(&default.json()));
    mine.len() == theirs.len() && mine.iter().zip(&theirs).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// Where a node is in the file: the group nodes around it, and its own block.
type Place = (Vec<usize>, usize);

struct Reader<'i> {
    images: &'i mut Images,
    nodes: Vec<Node>,
    links: Vec<Link>,
    /// The nodes made so far.
    made: HashMap<Place, Option<(Id, usize)>>,
    twins: Vec<Twin>,
    whole: bool,
    needed: bool,
}

impl Reader<'_> {
    /// Follows what links into `socket`, through reroutes and in and out of groups.
    fn feed<'a>(&self, mut socket: View<'a>, path: &[View<'a>]) -> Feed<'a> {
        let mut path = path.to_vec();
        for _ in 0..1024 {
            let Some(link) = socket.follow("link") else { return Feed::Kept(socket) };
            let (Some(node), Some(from)) = (link.follow("fromnode"), link.follow("fromsock")) else { return Feed::Nothing };
            let (Some(kind), Some(output)) = (node.text("idname"), from.text("identifier")) else { return Feed::Nothing };
            let named = |owner: View<'a>| inputs(owner).find(|socket| socket.text("identifier").as_deref() == Some(output.as_str()));
            let next = match kind.as_str() {
                "NodeReroute" => inputs(node).next(),
                "NodeGroupInput" => path.pop().and_then(named),
                "ShaderNodeGroup" => {
                    if path.len() >= MAX_DEPTH {
                        return Feed::Nothing;
                    }
                    path.push(node);
                    let output = node.follow("id").and_then(|tree| {
                        let outputs = || list(tree, "nodes", 10_000).filter(|node| node.text("idname").as_deref() == Some("NodeGroupOutput"));
                        outputs().find(|node| node.int("flag").unwrap_or(0) & 64 != 0).or_else(|| outputs().next())
                    });
                    output.and_then(named)
                }
                _ => return Feed::From { path, node, output },
            };
            match next {
                Some(next) => socket = next,
                None => return Feed::Nothing,
            }
        }
        Feed::Nothing
    }

    /// The node here for one there, made the first time it is met.
    fn node<'a>(&mut self, node: View<'a>, path: &[View<'a>]) -> Option<(Id, usize)> {
        let key = (path.iter().map(|group| group.block).collect::<Vec<_>>(), node.block);
        if let Some(known) = self.made.get(&key) {
            return *known;
        }
        // Met again before it is done, a node is in a loop.
        self.made.insert(key.clone(), None);
        let name = node.text("idname")?;
        let muted = node.int("flag").unwrap_or(0) & 512 != 0;
        let Some(twin) = twin_of(node, &name, &self.images.further_uvs).filter(|_| !muted && self.nodes.len() < MAX_NODES) else {
            self.whole = false;
            return None;
        };
        let kind = node_tree::node_kind(twin.kind)?;
        self.whole &= twin.whole;
        self.needed |= !matches!(twin.kind, "principledBsdf" | "imageTexture" | "normalMap" | "separateColor" | "textureCoordinate");
        self.needed |= twin.kind == "imageTexture"
            && twin
                .settings
                .iter()
                .any(|setting| matches!(setting, ("interpolation", "closest" | "cubic") | ("extension", "extend" | "clip" | "mirror")));
        let id = Id::try_from(self.nodes.len() + 1).ok()?;
        let place = node.floats("location").filter(|at| at.len() == 2 && at.iter().all(|v| v.is_finite()));
        let location = place.and_then(|at| <[f32; 2]>::try_from(at).ok()).unwrap_or_default();
        let mut made = Node { id, kind: twin.kind.into(), location, values: Default::default() };
        for (setting, choice) in &twin.settings {
            if kind.settings.iter().any(|item| item.id == *setting && item.default != *choice) {
                made.values.insert((*setting).into(), json!(choice));
            }
        }
        for (socket, value) in &twin.values {
            made.values.insert((*socket).into(), value.clone());
        }
        if twin.kind == "imageTexture" {
            match node.follow("id").filter(|image| image.info.name == "Image").and_then(|image| self.images.packed(image)) {
                Some(hash) => {
                    made.values.insert("Image".into(), json!(hash));
                }
                None => self.whole = false,
            }
        }
        self.nodes.push(made);
        let slot = self.twins.len();
        self.twins.push(twin);
        self.made.insert(key, Some((id, slot)));
        self.fill(id, slot, kind, node, path);
        Some((id, slot))
    }

    /// Links and sets the inputs of a node just made.
    fn fill<'a>(&mut self, id: Id, slot: usize, kind: &'static NodeKind, node: View<'a>, path: &[View<'a>]) {
        for socket in inputs(node) {
            let Some(theirs) = socket.text("identifier") else { continue };
            let renames = self.twins.get(slot).map(|twin| twin.inputs.clone()).unwrap_or_default();
            let mut ours: Vec<&str> = renames.iter().filter(|(there, _)| *there == theirs).map(|(_, here)| *here).collect();
            if ours.is_empty() && !renames.iter().any(|(_, here)| *here == theirs) {
                ours.push(theirs.as_str());
            }
            let ours: Vec<&'static Socket> = ours.iter().filter_map(|name| kind.inputs.iter().find(|input| input.id == *name)).collect();
            if ours.is_empty() {
                // An input there is no counterpart for matters only when it is in use; moving the
                // surface itself is a modifier's work here.
                self.whole &= socket.pointer("link") == 0 || kind.id == "materialOutput";
                continue;
            }
            match self.feed(socket, path) {
                Feed::Nothing => {}
                Feed::Kept(value) => {
                    for input in ours {
                        // What stands in for a normal or coordinates is no value to keep, except
                        // where a group's own input gives one.
                        if matches!(input.implicit, Some(Implicit::Normal | Implicit::Generated | Implicit::Uv))
                            && (value.block, value.at) == (socket.block, socket.at)
                        {
                            continue;
                        }
                        if let Some(value) = kept(value, input).filter(|value| !is_default(value, input.default)) {
                            self.needed |= kind.id == "principledBsdf" && beyond_fields(input.id);
                            self.keep(id, input.id, value);
                        }
                    }
                }
                Feed::From { path, node, output } => {
                    let Some((from, twin)) = self.node(node, &path) else { continue };
                    let output = self
                        .twins
                        .get(twin)
                        .map(|twin| twin.outputs.iter().find(|(there, _)| *there == output).map_or(output.as_str(), |(_, here)| *here).to_owned())
                        .unwrap_or_default();
                    let known = self
                        .nodes
                        .iter()
                        .find(|node| node.id == from)
                        .and_then(|node| node_tree::node_kind(&node.kind))
                        .is_some_and(|kind| kind.outputs.iter().any(|socket| socket.id == output));
                    if !known {
                        self.whole = false;
                        continue;
                    }
                    self.needed |= match node.text("idname").as_deref() {
                        Some("ShaderNodeTexCoord") => output != "UV",
                        // Nothing in a material's own fields follows the mesh's attributes.
                        Some("ShaderNodeAttribute" | "ShaderNodeVertexColor" | "ShaderNodeHairInfo") => true,
                        Some("ShaderNodeUVMap") => output != "UV",
                        _ => false,
                    };
                    for input in ours {
                        self.needed |= kind.id == "principledBsdf" && beyond_fields(input.id);
                        self.links.push(Link { from, from_socket: output.clone(), to: id, to_socket: input.id.into() });
                    }
                }
            }
        }
    }

    fn keep(&mut self, id: Id, socket: &str, value: Value) {
        if let Some(node) = self.nodes.iter_mut().find(|node| node.id == id) {
            node.values.insert(socket.into(), value);
        }
    }
}

/// Inputs of the Principled BSDF that a material's own fields have no place for.
fn beyond_fields(input: &str) -> bool {
    !matches!(
        input,
        "Base Color" | "Metallic" | "Roughness" | "IOR" | "Alpha" | "Normal" | "Transmission Weight" | "Emission Color" | "Emission Strength"
    ) && !matches!(
        input,
        // These say nothing without the weight of their layer, which has no field either (a
        // material's own sheen is another kind of fibre).
        "Sheen Roughness" | "Sheen Tint" | "Subsurface Radius" | "Subsurface Scale" | "Coat Roughness" | "Coat IOR" | "Coat Tint"
    )
}

/// The active output node of a tree, of the kind `name`.
fn output<'a>(tree: View<'a>, name: &str) -> Option<View<'a>> {
    let outputs = || list(tree, "nodes", 10_000).filter(|node| node.text("idname").as_deref() == Some(name));
    outputs().find(|node| node.int("flag").unwrap_or(0) & 64 != 0).or_else(|| outputs().next())
}

/// Reads the nodes that give a material its surface and volume.
pub fn read(data: View<'_>, images: &mut Images) -> Option<Graph> {
    read_to(data, "ShaderNodeOutputMaterial", images)
}

/// Reads the nodes that give the world its light, when every one of them has the same meaning
/// here and something is linked into the background.
pub fn read_world(data: View<'_>, images: &mut Images) -> Option<Graph> {
    let end = output(data.follow("nodetree")?, "ShaderNodeOutputWorld")?;
    let surface = inputs(end).find(|socket| socket.text("identifier").as_deref() == Some("Surface"))?;
    let plain = surface
        .follow("link")
        .and_then(|link| link.follow("fromnode"))
        .is_none_or(|node| node.text("idname").as_deref() == Some("ShaderNodeBackground") && inputs(node).all(|socket| socket.pointer("link") == 0));
    if plain {
        return None;
    }
    read_to(data, "ShaderNodeOutputWorld", images).filter(|graph| graph.whole)
}

fn read_to(data: View<'_>, end: &str, images: &mut Images) -> Option<Graph> {
    let end = output(data.follow("nodetree")?, end)?;
    let mut reader = Reader {
        images,
        nodes: vec![Node { id: 1, kind: "materialOutput".into(), location: [300.0, 0.0], values: Default::default() }],
        links: Vec::new(),
        made: HashMap::new(),
        twins: vec![twin("materialOutput")],
        whole: true,
        needed: false,
    };
    let place = end.floats("location").filter(|at| at.iter().all(|v| v.is_finite())).and_then(|at| <[f32; 2]>::try_from(at).ok());
    if let (Some(place), Some(node)) = (place, reader.nodes.first_mut()) {
        node.location = place;
    }
    let kind = node_tree::node_kind("materialOutput")?;
    reader.fill(1, 0, kind, end, &[]);
    if reader.links.is_empty() {
        return None;
    }
    let group = NodeGroup {
        id: 0,
        name: id_name(&data),
        tree: Tree::Shader,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: reader.nodes,
        links: reader.links,
    };
    group.validate(&[]).ok()?;
    Some(Graph { group, whole: reader.whole, needed: reader.needed })
}

/// One colour that stands for what a socket gets: its own, or the middle of what is mixed.
pub fn average(socket: View<'_>, depth: usize) -> Option<[f32; 4]> {
    if depth > 16 {
        return None;
    }
    let Some(link) = socket.follow("link") else { return rgba(socket) };
    let node = link.follow("fromnode")?;
    let named = |name: &str| inputs(node).find(|socket| socket.text("identifier").as_deref() == Some(name));
    let middle = |a: Option<[f32; 4]>, b: Option<[f32; 4]>| match (a, b) {
        (Some(a), Some(b)) => Some(std::array::from_fn(|i| 0.5 * (a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)))),
        (a, b) => a.or(b),
    };
    match node.text("idname")?.as_str() {
        "NodeReroute" => average(inputs(node).next()?, depth + 1),
        "ShaderNodeRGB" => list(node, "outputs", 8).next().and_then(rgba),
        "ShaderNodeMix" => middle(average(named("A_Color")?, depth + 1), average(named("B_Color")?, depth + 1)),
        "ShaderNodeMixRGB" => middle(average(named("Color1")?, depth + 1), average(named("Color2")?, depth + 1)),
        _ => None,
    }
}
