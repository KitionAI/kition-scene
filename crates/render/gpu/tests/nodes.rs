//! Every node that the GPU works out gives what the software renderer has for it, and what it
//! cannot work out it leaves to that renderer.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod alike;

use alike::{Nodes, STEP, apart, both, gpu, options, put, seen_from, sun};
use kition_scene_gpu::Gpu;
use kition_scene_model::glam::{Vec2, Vec3, Vec4};
use kition_scene_model::node_tree::{MATH, VECTOR_MATH, VECTOR_MATH_VALUE};
use kition_scene_model::uv_sets::UvSet;
use kition_scene_model::vertex_data::VertexAttribute;
use kition_scene_model::{Camera, Id, Image, Mesh, Primitive, Scene};
use serde_json::{Value, json};

/// Pixels along a card's place in the picture.
const CARD: u32 = 24;
const ACROSS: usize = 12;

/// A picture of many cards, each with a material of its own.
struct Cards {
    scene: Scene,
    names: Vec<(Id, String)>,
}

impl Cards {
    fn new() -> Self {
        let camera = Camera { orthographic: true, ortho_scale: ACROSS as f32, ..Camera::default() };
        let mut scene = seen_from(Vec3::Z * 10.0, Vec3::ZERO, camera, [CARD * ACROSS as u32, CARD * ACROSS as u32]);
        sun(&mut scene, Vec3::new(25.0, 35.0, 0.0), 0.0, Vec3::new(1.0, 0.9, 0.7));
        Self { scene, names: Vec::new() }
    }

    fn put(&mut self, name: impl Into<String>, mesh: Mesh, material: Id) {
        let at = self.names.len();
        assert!(at < ACROSS * ACROSS, "there is no place for another card");
        let place = Vec3::new((at % ACROSS) as f32 + 0.5, (at / ACROSS) as f32 + 0.5, 0.0) - Vec3::new(1.0, 1.0, 0.0) * (ACROSS as f32 / 2.0);
        let id = put(&mut self.scene, "Card", mesh, place, material);
        // Not along the pixels, and in a space of its own.
        let object = self.scene.object_mut(id).unwrap();
        object.rotation = Vec3::new(17.0, -11.0, 7.0);
        object.scale = Vec3::new(1.0, 0.9, 1.1);
        self.names.push((id, name.into()));
    }

    fn flat(&mut self, name: impl Into<String>, material: Id) {
        self.put(name, Primitive::Plane { size: 0.92 }.build().unwrap(), material);
    }

    fn ball(&mut self, name: impl Into<String>, material: Id) {
        self.put(name, ball(), material);
    }

    /// The cards that keep the GPU from drawing the picture.
    fn left(&self, gpu: &Gpu) -> Vec<&str> {
        let alone = |id: Id| {
            let mut scene = self.scene.clone();
            scene.objects.retain(|object| object.id == id || self.names.iter().all(|(card, _)| *card != object.id));
            both(gpu, &scene, &options(1)).drew
        };
        self.names.iter().filter(|(id, _)| !alone(*id)).map(|(_, name)| name.as_str()).collect()
    }

    /// `few` in a hundred of a card's pixels may differ: those on an edge or a step.
    fn check(&self, gpu: &Gpu, few: usize) {
        let pair = both(gpu, &self.scene, &options(1));
        assert!(pair.drew, "the GPU left it to the software renderer: {:?}", self.left(gpu));
        let mut wrong = Vec::new();
        for (id, name) in &self.names {
            let (mut all, mut far, mut worst) = (0, 0, (0.0, [0.0; 4], [0.0; 4]));
            let mut colors = Vec::new();
            for (at, _) in pair.software.object.iter().enumerate().filter(|(_, object)| *object == id) {
                let (a, b) = (pair.software.color[at], pair.gpu.color[at]);
                let apart = apart(a, b);
                all += 1;
                far += usize::from(apart > STEP);
                if apart > worst.0 {
                    worst = (apart, a, b);
                }
                colors.push(a);
            }
            assert!(all > 100, "{name}: the card is not to be seen");
            if far * 100 > all * few {
                wrong.push(format!("{name}: {far} of {all} pixels, the worst {:?} and not {:?}", worst.2, worst.1));
            }
        }
        assert!(wrong.is_empty(), "{} of {} cards:\n{}", wrong.len(), self.names.len(), wrong.join("\n"));
    }
}

fn ball() -> Mesh {
    let mut mesh = Primitive::UvSphere { radius: 0.45, segments: 24, rings: 12 }.build().unwrap();
    mesh.smooth = true;
    mesh
}

/// Values from -2 to 2 across a card and up it, and another that turns with them.
fn ground(nodes: &mut Nodes) -> u32 {
    let at = nodes.add("textureCoordinate", json!({}));
    nodes.from(
        "vectorMath",
        json!({ "operation": "multiplyAdd", "Vector_001": [4.0, 4.0, 3.0], "Vector_002": [-2.0, -2.0, -1.3] }),
        &[("Vector", at, "UV")],
    )
}

/// Shows a number and its opposite: a colour gives no light below nothing.
fn number(mut nodes: Nodes, scene: &mut Scene, from: u32, socket: &str) -> Id {
    let less = nodes.from("math", json!({ "operation": "multiply", "Value_001": -1.0 }), &[("Value", from, socket)]);
    let both = nodes.from("combineXyz", json!({ "Z": 0.25 }), &[("X", from, socket), ("Y", less, "Value")]);
    nodes.shown(scene, both, "Vector")
}

/// Shows a vector's three parts moved above nothing.
fn vector(mut nodes: Nodes, scene: &mut Scene, from: u32, socket: &str) -> Id {
    let moved = nodes.from("vectorMath", json!({ "operation": "add", "Vector_001": [3.0, 3.0, 3.0] }), &[("Vector", from, socket)]);
    nodes.shown(scene, moved, "Vector")
}

fn math(scene: &mut Scene, operation: &str, clamp: &str) -> Id {
    let mut nodes = Nodes::default();
    let ground = ground(&mut nodes);
    let parts = nodes.from("separateXyz", json!({}), &[("Vector", ground, "Vector")]);
    let values = json!({ "operation": operation, "useClamp": clamp, "Value_002": 0.3 });
    let given = nodes.from("math", values, &[("Value", parts, "X"), ("Value_001", parts, "Y")]);
    number(nodes, scene, given, "Value")
}

fn vector_math(scene: &mut Scene, operation: &str) -> Id {
    let mut nodes = Nodes::default();
    let ground = ground(&mut nodes);
    let parts = nodes.from("separateXyz", json!({}), &[("Vector", ground, "Vector")]);
    let other = nodes.from("combineXyz", json!({ "Z": 0.6 }), &[("X", parts, "Y"), ("Y", parts, "X")]);
    let values = json!({ "operation": operation, "Vector_002": [0.4, -0.3, 0.8], "Scale": 0.7 });
    let given = nodes.from("vectorMath", values, &[("Vector", ground, "Vector"), ("Vector_001", other, "Vector")]);
    if VECTOR_MATH_VALUE.contains(&operation) { number(nodes, scene, given, "Value") } else { vector(nodes, scene, given, "Vector") }
}

/// What the GPU has no form of.
const NO_MATH: [&str; 5] = ["arcsine", "arccosine", "sinh", "cosh", "tanh"];

#[test]
fn numbers_and_vectors() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    for operation in MATH.iter().filter(|operation| !NO_MATH.contains(operation)) {
        let material = math(&mut cards.scene, operation, "false");
        cards.flat(*operation, material);
    }
    let clamped = math(&mut cards.scene, "add", "true");
    cards.flat("a clamped sum", clamped);
    for operation in VECTOR_MATH {
        let material = vector_math(&mut cards.scene, operation);
        cards.flat(format!("{operation} of vectors"), material);
    }
    cards.check(gpu, 3);
}

#[test]
fn ranges_and_mappings() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    for interpolation in ["linear", "stepped", "smoothstep", "smootherstep"] {
        for clamp in ["false", "true"] {
            let settings = json!({ "interpolationType": interpolation, "clamp": clamp, "Steps": 3.0, "From Min": -1.0, "From Max": 1.2, "To Min": 0.2, "To Max": 1.7 });
            let mut nodes = Nodes::default();
            let ground_at = ground(&mut nodes);
            let parts = nodes.from("separateXyz", json!({}), &[("Vector", ground_at, "Vector")]);
            let given = nodes.from("mapRange", settings, &[("Value", parts, "X")]);
            let material = number(nodes, &mut cards.scene, given, "Result");
            cards.flat(format!("a {interpolation} range, clamped: {clamp}"), material);

            let settings = json!({
                "interpolationType": interpolation, "clamp": clamp, "dataType": "floatVector", "Steps": 3.0,
                "From_Min_FLOAT3": [-1.0, 1.4, 0.0], "From_Max_FLOAT3": [1.0, -1.0, 0.0], "To_Min_FLOAT3": [0.1, 0.2, 0.3], "To_Max_FLOAT3": [0.8, 1.4, 1.0],
            });
            let mut nodes = Nodes::default();
            let ground_at = ground(&mut nodes);
            let given = nodes.from("mapRange", settings, &[("Vector", ground_at, "Vector")]);
            let material = vector(nodes, &mut cards.scene, given, "Vector");
            cards.flat(format!("a {interpolation} range of vectors, clamped: {clamp}"), material);
        }
    }
    for kind in ["point", "texture", "vector", "normal"] {
        for scale in [[1.3, 0.6, 2.0], [1.0, 0.0, 1.0]] {
            let settings = json!({ "vectorType": kind, "Location": [0.2, -0.4, 0.1], "Rotation": [20.0, 35.0, -50.0], "Scale": scale });
            let mut nodes = Nodes::default();
            let ground = ground(&mut nodes);
            let given = nodes.from("mapping", settings, &[("Vector", ground, "Vector")]);
            let material = vector(nodes, &mut cards.scene, given, "Vector");
            cards.flat(format!("a {kind} mapping by {scale:?}"), material);
        }
    }
    cards.check(gpu, 3);
}

/// The blends the GPU has no form of.
const NO_BLEND: [&str; 9] = ["burn", "dodge", "linearLight", "exclusion", "divide", "hue", "saturation", "color", "value"];

fn mixed(scene: &mut Scene, blend: &str, factor: Value, clamp: &str) -> Id {
    let mut nodes = Nodes::default();
    let at = nodes.add("textureCoordinate", json!({}));
    let parts = nodes.from("separateXyz", json!({}), &[("Vector", at, "UV")]);
    let a = nodes.from("combineColor", json!({ "Blue": 0.3 }), &[("Red", parts, "X"), ("Green", parts, "Y")]);
    let b = nodes.from("combineColor", json!({ "Green": 0.7 }), &[("Red", parts, "Y"), ("Blue", parts, "X")]);
    let settings = json!({ "blendType": blend, "Factor": factor, "clampFactor": clamp, "clampResult": clamp });
    let given = nodes.from("mixColor", settings, &[("A", a, "Color"), ("B", b, "Color")]);
    vector(nodes, scene, given, "Result")
}

#[test]
fn colours() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    for blend in ["mix", "add", "subtract", "multiply", "screen", "difference", "darken", "lighten", "overlay", "softLight"] {
        for (factor, clamp) in [(0.7, "true"), (1.0, "false"), (0.0, "false"), (1.6, "false"), (1.6, "true")] {
            let material = mixed(&mut cards.scene, blend, json!(factor), clamp);
            cards.flat(format!("{blend} by {factor}, clamped: {clamp}"), material);
        }
    }
    for (factor, color, alpha) in [(1.0, true, false), (0.4, true, true), (0.8, false, true)] {
        let mut nodes = Nodes::default();
        let at = nodes.add("textureCoordinate", json!({}));
        let given = nodes.from("invert", json!({ "Fac": factor, "Invert Color": color, "Invert Alpha": alpha }), &[("Color", at, "UV")]);
        let material = vector(nodes, &mut cards.scene, given, "Color");
        cards.flat(format!("inverted by {factor}"), material);
    }
    for mode in ["rgb", "hsv"] {
        let mut nodes = Nodes::default();
        let at = nodes.add("textureCoordinate", json!({}));
        let mixed = nodes.from("mixColor", json!({ "blendType": "add", "Factor": 1.0, "B": [0.1, 0.0, 0.4, 1.0] }), &[("A", at, "UV")]);
        let parts = nodes.from("separateColor", json!({ "mode": mode }), &[("Color", mixed, "Result")]);
        let turned = nodes.from("math", json!({ "operation": "add", "Value_001": 0.35 }), &[("Value", parts, "Red")]);
        let split = [("X", parts, "Red"), ("Y", parts, "Green"), ("Z", parts, "Blue")];
        let mut seen = nodes.clone();
        let split = seen.from("combineXyz", json!({}), &split);
        let material = vector(seen, &mut cards.scene, split, "Vector");
        cards.flat(format!("the parts of {mode}"), material);
        let whole =
            nodes.from("combineColor", json!({ "mode": mode }), &[("Red", turned, "Value"), ("Green", parts, "Green"), ("Blue", parts, "Blue")]);
        let material = nodes.shown(&mut cards.scene, whole, "Color");
        cards.flat(format!("a colour of {mode}"), material);
    }
    let stops =
        json!({ "elements": [[0.1, [1.0, 0.2, 0.0, 1.0]], [0.4, [0.0, 0.8, 0.3, 0.5]], [0.55, [0.1, 0.1, 0.9, 1.0]], [0.9, [1.0, 1.0, 0.6, 0.2]]] });
    for (kind, ramp) in
        ["linear", "constant", "ease"].iter().flat_map(|kind| [(kind, stops.clone()), (kind, json!({ "elements": [[0.5, [0.2, 0.4, 0.6, 1.0]]] }))])
    {
        let mut nodes = Nodes::default();
        let at = nodes.add("textureCoordinate", json!({}));
        let parts = nodes.from("separateXyz", json!({}), &[("Vector", at, "UV")]);
        let given = nodes.from("colorRamp", json!({ "interpolation": kind, "ramp": ramp }), &[("Fac", parts, "X")]);
        let emission = nodes.from("emission", json!({}), &[("Color", given, "Color"), ("Strength", given, "Alpha")]);
        let material = nodes.material(&mut cards.scene, emission, "Emission");
        cards.flat(format!("a {kind} ramp"), material);
    }
    cards.check(gpu, 3);
}

fn picture(scene: &mut Scene) -> String {
    let (width, height) = (7u32, 5u32);
    let mix = |at: u32, by: u32| ((at * by) % 251 + 2) as u8;
    let rgba: Vec<u8> = (0..width * height).flat_map(|at| [mix(at, 97), mix(at, 41), mix(at, 173), mix(at, 59)]).collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    scene.add_image(Image::new("patches.png", bytes).unwrap())
}

#[test]
fn pictures() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    let hash = picture(&mut cards.scene);
    for interpolation in ["linear", "closest", "cubic"] {
        for extension in ["repeat", "extend", "clip", "mirror"] {
            for space in ["srgb", "nonColor"] {
                let mut nodes = Nodes::default();
                let ground = ground(&mut nodes);
                let settings = json!({ "Image": hash, "interpolation": interpolation, "extension": extension, "colorSpace": space });
                let given = nodes.from("imageTexture", settings, &[("Vector", ground, "Vector")]);
                let moved = nodes.from("math", json!({ "operation": "add", "Value_001": 0.5 }), &[("Value", given, "Alpha")]);
                let emission = nodes.from("emission", json!({}), &[("Color", given, "Color"), ("Strength", moved, "Value")]);
                let material = nodes.material(&mut cards.scene, emission, "Emission");
                cards.flat(format!("{interpolation}, {extension}, {space}"), material);
            }
        }
    }
    // Without a picture it is the colour that says so.
    let mut nodes = Nodes::default();
    let given = nodes.add("imageTexture", json!({ "Image": "" }));
    let material = nodes.shown(&mut cards.scene, given, "Color");
    cards.flat("no picture", material);
    cards.check(gpu, 5);
}

#[test]
fn noise_and_checks() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    for dimensions in ["1d", "2d", "3d"] {
        for kind in ["fbm", "multifractal", "ridgedMultifractal", "hybridMultifractal", "heteroTerrain"] {
            for (normalize, distortion, colored) in [("true", 0.0, true), ("false", 0.8, true), ("true", 0.0, false)] {
                let mut nodes = Nodes::default();
                let at = nodes.add("textureCoordinate", json!({}));
                let settings = json!({
                    "noiseDimensions": dimensions, "noiseType": kind, "normalize": normalize, "Distortion": distortion,
                    "Scale": 3.1, "Detail": 2.4, "Roughness": 0.6, "Lacunarity": 2.1, "Offset": 0.7, "Gain": 1.3,
                });
                let given = nodes.from("noiseTexture", settings, &[("Vector", at, "Object")]);
                let material = if colored { vector(nodes, &mut cards.scene, given, "Color") } else { number(nodes, &mut cards.scene, given, "Fac") };
                cards.flat(format!("{dimensions} {kind}, {normalize}, {distortion}, {colored}"), material);
            }
        }
    }
    for output in ["Color", "Fac"] {
        let mut nodes = Nodes::default();
        let given = nodes.add("checkerTexture", json!({ "Scale": 4.3, "Color1": [0.9, 0.1, 0.2, 1.0] }));
        let material = nodes.shown(&mut cards.scene, given, output);
        cards.flat(format!("checks, their {output}"), material);
    }
    cards.check(gpu, 5);
}

#[test]
fn what_a_point_is() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    for (kind, outputs) in [
        ("textureCoordinate", &["Generated", "Normal", "UV", "Object", "Reflection"][..]),
        ("geometryInfo", &["Position", "Normal", "Tangent", "True Normal", "Incoming", "Backfacing"]),
        ("cameraData", &["View Vector", "View Z Depth", "View Distance"]),
        ("fresnel", &["Fac"]),
        ("layerWeight", &["Fresnel", "Facing"]),
    ] {
        for output in outputs {
            let mut nodes = Nodes::default();
            let values = if kind == "layerWeight" { json!({ "Blend": 0.3 }) } else { json!({}) };
            let given = nodes.add(kind, values);
            // Far from nothing, they are brought near.
            let near = nodes.from("vectorMath", json!({ "operation": "scale", "Scale": 0.2 }), &[("Vector", given, output)]);
            let material = vector(nodes, &mut cards.scene, near, "Vector");
            cards.ball(format!("{output} of {kind}"), material);
        }
    }
    for turn in ["vector", "point", "normal"] {
        for (from, to) in [
            ("world", "object"),
            ("world", "camera"),
            ("object", "world"),
            ("object", "camera"),
            ("camera", "world"),
            ("camera", "object"),
            ("world", "world"),
        ] {
            let mut nodes = Nodes::default();
            let point = nodes.add("geometryInfo", json!({}));
            let given =
                nodes.from("vectorTransform", json!({ "transformType": turn, "convertFrom": from, "convertTo": to }), &[("Vector", point, "Normal")]);
            let near = nodes.from("vectorMath", json!({ "operation": "scale", "Scale": 0.15 }), &[("Vector", given, "Vector")]);
            let material = vector(nodes, &mut cards.scene, near, "Vector");
            cards.ball(format!("a {turn} from {from} to {to}"), material);
        }
    }
    // Values the mesh has of its own.
    let mut mesh = ball();
    let values = mesh.positions.iter().map(|at| Vec4::new(at.x + 0.5, at.y + 0.5, at.z + 0.5, 0.5 + at.x)).collect();
    mesh.attributes.push(VertexAttribute { name: "own".into(), values });
    let corners = mesh.uvs.iter().flatten().map(|uv| Vec2::new(uv.y, 1.0 - uv.x)).collect();
    mesh.uv_sets.push(UvSet::new("turned", &mesh.faces, corners).unwrap());
    for name in ["own", "turned", "missing"] {
        for output in ["Color", "Vector", "Fac", "Alpha"] {
            let mut nodes = Nodes::default();
            let given = nodes.add("attribute", json!({ "Name": name }));
            let material = vector(nodes, &mut cards.scene, given, output);
            cards.put(format!("{output} of the attribute {name}"), mesh.clone(), material);
        }
    }
    cards.check(gpu, 5);
}

#[test]
fn surfaces() {
    let Some(gpu) = gpu() else { return };
    let mut cards = Cards::new();
    let red = json!([0.8, 0.25, 0.1, 1.0]);
    for (kind, values, socket) in [
        ("diffuseBsdf", json!({ "Color": red }), "BSDF"),
        ("glossyBsdf", json!({ "Color": red, "Roughness": 0.75 }), "BSDF"),
        ("glossyBsdf", json!({ "Color": red, "Roughness": 1.0 }), "BSDF"),
        ("translucentBsdf", json!({ "Color": red }), "BSDF"),
        ("subsurfaceScattering", json!({ "Color": red }), "BSSRDF"),
        ("sheenBsdf", json!({ "Color": red }), "BSDF"),
        ("emission", json!({ "Color": red, "Strength": 2.5 }), "Emission"),
        ("principledBsdf", json!({ "Base Color": red }), "BSDF"),
        ("principledBsdf", json!({ "Base Color": red, "Metallic": 1.0, "Roughness": 0.8 }), "BSDF"),
        ("principledBsdf", json!({ "Base Color": red, "Metallic": 0.4, "Roughness": 0.5, "IOR": 2.1 }), "BSDF"),
        ("principledBsdf", json!({ "Base Color": red, "IOR": 0.8, "Specular IOR Level": 0.9, "Specular Tint": [0.2, 0.9, 0.4, 1.0] }), "BSDF"),
        ("principledBsdf", json!({ "Base Color": red, "Emission Color": [0.1, 0.3, 0.9, 1.0], "Emission Strength": 1.5 }), "BSDF"),
    ] {
        let mut nodes = Nodes::default();
        let given = nodes.add(kind, values.clone());
        let material = nodes.material(&mut cards.scene, given, socket);
        cards.ball(format!("{kind} {values}"), material);
    }
    // Light as a colour, from a surface that a normal map bends.
    let hash = picture(&mut cards.scene);
    for strength in [0.0, 0.6, 1.0, 1.8] {
        let mut nodes = Nodes::default();
        let shown = nodes.add("imageTexture", json!({ "Image": hash, "colorSpace": "nonColor" }));
        let normal = nodes.from("normalMap", json!({ "Strength": strength }), &[("Color", shown, "Color")]);
        let surface = nodes.from("principledBsdf", json!({ "Roughness": 0.4 }), &[("Normal", normal, "Normal")]);
        let mut tones = nodes.clone();
        let material = nodes.material(&mut cards.scene, surface, "BSDF");
        cards.ball(format!("bent by {strength}"), material);
        let light = tones.from("shaderToRgb", json!({}), &[("Shader", surface, "BSDF")]);
        let material = tones.shown(&mut cards.scene, light, "Color");
        cards.ball(format!("the light of one bent by {strength}"), material);
    }
    // Mixes and sums; what a mix takes nothing of is not worked out.
    for factor in [0.0, 0.35, 1.0] {
        let mut nodes = Nodes::default();
        let matt = nodes.add("diffuseBsdf", json!({ "Color": red }));
        let shine = nodes.add("glossyBsdf", json!({ "Roughness": 0.8 }));
        let mix = nodes.from("mixShader", json!({ "Fac": factor }), &[("Shader", matt, "BSDF"), ("Shader_001", shine, "BSDF")]);
        let light = nodes.add("emission", json!({ "Color": [0.0, 0.2, 0.3, 1.0] }));
        let sum = nodes.from("addShader", json!({}), &[("Shader", mix, "Shader"), ("Shader_001", light, "Emission")]);
        let material = nodes.material(&mut cards.scene, sum, "Shader");
        cards.ball(format!("mixed by {factor}"), material);
        let mut nodes = Nodes::default();
        let weight = nodes.add("layerWeight", json!({ "Blend": factor }));
        let matt = nodes.add("diffuseBsdf", json!({ "Color": red }));
        let noise = nodes.add("noiseTexture", json!({}));
        let other = nodes.from("diffuseBsdf", json!({}), &[("Color", noise, "Color")]);
        let mix = nodes.from("mixShader", json!({}), &[("Fac", weight, "Facing"), ("Shader", matt, "BSDF"), ("Shader_001", other, "BSDF")]);
        let material = nodes.material(&mut cards.scene, mix, "Shader");
        cards.ball(format!("mixed by a facing of {factor}"), material);
    }
    // Nothing in the output.
    let mut nodes = Nodes::default();
    let nothing = nodes.add("mixShader", json!({}));
    let material = nodes.material(&mut cards.scene, nothing, "Shader");
    cards.ball("nothing at all", material);
    cards.check(gpu, 5);
}

/// A picture of one card that the GPU does not draw: the software renderer does, as it would have.
fn left(gpu: &Gpu, name: &str, material: impl FnOnce(&mut Scene) -> Id) {
    let mut cards = Cards::new();
    let material = material(&mut cards.scene);
    cards.flat(name, material);
    let pair = both(gpu, &cards.scene, &options(1));
    assert!(!pair.drew, "{name}: the GPU drew it after all");
    assert_eq!(pair.gpu.color, pair.software.color, "{name}");
    assert_eq!(pair.gpu.object, pair.software.object, "{name}");
}

#[test]
fn what_it_has_no_form_of_it_leaves() {
    let Some(gpu) = gpu() else { return };
    for operation in NO_MATH {
        left(gpu, operation, |scene| math(scene, operation, "false"));
    }
    for blend in NO_BLEND {
        left(gpu, blend, |scene| mixed(scene, blend, json!(0.7), "false"));
    }
    for (kind, values, socket) in [
        ("voronoiTexture", json!({}), "Color"),
        ("gradientTexture", json!({}), "Color"),
        ("waveTexture", json!({}), "Color"),
        ("bump", json!({}), "Normal"),
        ("normalMap", json!({ "space": "object" }), "Normal"),
        ("combineColor", json!({ "mode": "hsl" }), "Color"),
        // Metal in which its surroundings are to be seen.
        ("glossyBsdf", json!({ "Roughness": 0.2 }), "BSDF"),
    ] {
        left(gpu, kind, |scene| {
            let mut nodes = Nodes::default();
            let given = nodes.add(kind, values);
            // Something that changes from point to point, so that it is not worked out beforehand.
            if kind == "bump" {
                let height = nodes.add("checkerTexture", json!({}));
                let bent = nodes.from("bump", json!({}), &[("Height", height, "Fac")]);
                return nodes.shown(scene, bent, "Normal");
            }
            if kind == "normalMap" || kind == "combineColor" {
                let at = nodes.add("textureCoordinate", json!({}));
                let values = if kind == "normalMap" { json!({ "space": "object" }) } else { json!({ "mode": "hsl", "Green": 0.5 }) };
                let into = if kind == "normalMap" { "Color" } else { "Red" };
                let bent = nodes.from(kind, values, &[(into, at, "UV")]);
                return nodes.shown(scene, bent, socket);
            }
            if socket == "BSDF" { nodes.material(scene, given, socket) } else { nodes.shown(scene, given, socket) }
        });
    }
}
