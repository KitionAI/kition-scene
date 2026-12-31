//! The shader nodes: what a material's shader group (`Tree::Shader`) is built from. Sockets carry
//! the nodes' usual socket identifiers and defaults; menus are settings here, with lower-case
//! choices. A surface flows through `Shader` sockets into the Material Output; an unlinked Normal
//! input is the surface's own normal, and an unlinked texture Vector the generated coordinates (UV
//! for Image Texture).

use crate::node_tree::{Implicit, NodeKind, Setting, Socket, SocketDefault, SocketType, angle, float, implicit, named, out, s, vector, when};

const fn color(id: &'static str, value: [f32; 4]) -> Socket {
    s(id, SocketType::Color, SocketDefault::Color(value))
}

const fn shader(id: &'static str) -> Socket {
    s(id, SocketType::Shader, SocketDefault::None)
}

const GREY: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// A Normal input: the surface's normal when nothing links into it.
const NORMAL: Socket = implicit(vector("Normal", [0.0, 0.0, 0.0]), Implicit::Normal);
/// A procedural texture's Vector: the generated coordinates when nothing links into it.
const GENERATED: Socket = implicit(vector("Vector", [0.0, 0.0, 0.0]), Implicit::Generated);
const BOOL: &[&str] = &["false", "true"];

/// Microfacet distributions.
pub const DISTRIBUTIONS: &[&str] = &["ggx", "multiGgx"];
/// The Gradient Texture's kinds.
pub const GRADIENT_TYPES: &[&str] = &["linear", "quadratic", "easing", "diagonal", "spherical", "quadraticSphere", "radial"];
/// The Noise Texture's fractal kinds.
pub const NOISE_TYPES: &[&str] = &["fbm", "multifractal", "ridgedMultifractal", "hybridMultifractal", "heteroTerrain"];
/// Where a procedural texture has its spots and cells: where other makers of the same texture have
/// them, or where Scene first had them, which a file's textures keep that say neither.
pub const PATTERNS: &[&str] = &["standard", "classic"];
/// The dimensions procedural textures work in.
pub const DIMENSIONS: &[&str] = &["1d", "2d", "3d"];
/// Voronoi distance metrics.
pub const DISTANCES: &[&str] = &["euclidean", "manhattan", "chebychev", "minkowski"];
/// Voronoi features.
pub const FEATURES: &[&str] = &["f1", "f2", "smoothF1", "distanceToEdge", "nSphereRadius"];
const NOT_EDGE: &[&str] = &["f1", "f2", "smoothF1"];
const MUSGRAVE_OFFSET: &[&str] = &["ridgedMultifractal", "hybridMultifractal", "heteroTerrain"];
const MUSGRAVE_GAIN: &[&str] = &["ridgedMultifractal", "hybridMultifractal"];
/// How Color Ramp blends between its stops.
pub const RAMP_INTERPOLATIONS: &[&str] = &["linear", "constant", "ease"];
/// Volume Scatter's phase functions: how scattered light spreads around its direction.
pub const PHASES: &[&str] = &["henyeyGreenstein", "rayleigh"];
/// The spaces Vector Transform goes between; the camera's has X right, Y up and Z ahead.
pub const SPACES: &[&str] = &["world", "object", "camera"];
/// What an Attribute node reads: the mesh's values around a point, or the instance's as a whole.
pub const ATTRIBUTE_TYPES: &[&str] = &["geometry", "instancer"];
/// What a Principled Hair BSDF node says the hair's inside absorbs by.
pub const HAIR_COLORS: &[&str] = &["color", "melanin", "absorption"];
/// Colour models of Separate and Combine Color.
pub const COLOR_MODES: &[&str] = &["rgb", "hsv", "hsl"];

/// Every shader node kind, in the add menu's order.
pub static SHADER_KINDS: &[NodeKind] = &[
    NodeKind {
        id: "materialOutput",
        title: "Material Output",
        category: "Output",
        inputs: &[shader("Surface"), shader("Volume")],
        outputs: &[],
        settings: &[],
    },
    NodeKind {
        id: "textureCoordinate",
        title: "Texture Coordinate",
        category: "Input",
        inputs: &[],
        outputs: &[
            out("Generated", SocketType::Vector),
            out("Normal", SocketType::Vector),
            out("UV", SocketType::Vector),
            out("Object", SocketType::Vector),
            out("Reflection", SocketType::Vector),
        ],
        settings: &[],
    },
    NodeKind {
        id: "attribute",
        title: "Attribute",
        category: "Input",
        inputs: &[s("Name", SocketType::String, SocketDefault::Str(""))],
        outputs: &[
            out("Color", SocketType::Color),
            out("Vector", SocketType::Vector),
            named(out("Fac", SocketType::Float), "Factor"),
            out("Alpha", SocketType::Float),
        ],
        settings: &[Setting { id: "attributeType", choices: ATTRIBUTE_TYPES, default: "geometry" }],
    },
    NodeKind {
        id: "objectData",
        title: "Object Info",
        category: "Input",
        inputs: &[],
        outputs: &[
            out("Location", SocketType::Vector),
            out("Color", SocketType::Color),
            out("Alpha", SocketType::Float),
            out("Random", SocketType::Float),
        ],
        settings: &[],
    },
    NodeKind {
        id: "hairInfo",
        title: "Hair Info",
        category: "Input",
        inputs: &[],
        outputs: &[
            out("Is Strand", SocketType::Float),
            out("Intercept", SocketType::Float),
            out("Length", SocketType::Float),
            out("Thickness", SocketType::Float),
            out("Random", SocketType::Float),
        ],
        settings: &[],
    },
    NodeKind {
        id: "geometryInfo",
        title: "Geometry",
        category: "Input",
        inputs: &[],
        outputs: &[
            out("Position", SocketType::Vector),
            out("Normal", SocketType::Vector),
            out("Tangent", SocketType::Vector),
            out("True Normal", SocketType::Vector),
            out("Incoming", SocketType::Vector),
            out("Backfacing", SocketType::Float),
        ],
        settings: &[],
    },
    NodeKind {
        id: "cameraData",
        title: "Camera Data",
        category: "Input",
        inputs: &[],
        outputs: &[out("View Vector", SocketType::Vector), out("View Z Depth", SocketType::Float), out("View Distance", SocketType::Float)],
        settings: &[],
    },
    NodeKind {
        id: "lightPath",
        title: "Light Path",
        category: "Input",
        inputs: &[],
        outputs: &[
            out("Is Camera Ray", SocketType::Float),
            out("Is Shadow Ray", SocketType::Float),
            out("Is Diffuse Ray", SocketType::Float),
            out("Is Glossy Ray", SocketType::Float),
            out("Is Reflection Ray", SocketType::Float),
            out("Is Transmission Ray", SocketType::Float),
            out("Ray Length", SocketType::Float),
            out("Ray Depth", SocketType::Float),
        ],
        settings: &[],
    },
    NodeKind {
        id: "fresnel",
        title: "Fresnel",
        category: "Input",
        inputs: &[float("IOR", 1.5), NORMAL],
        outputs: &[named(out("Fac", SocketType::Float), "Factor")],
        settings: &[],
    },
    NodeKind {
        id: "layerWeight",
        title: "Layer Weight",
        category: "Input",
        inputs: &[float("Blend", 0.5), NORMAL],
        outputs: &[out("Fresnel", SocketType::Float), out("Facing", SocketType::Float)],
        settings: &[],
    },
    NodeKind {
        id: "principledBsdf",
        title: "Principled BSDF",
        category: "Shader",
        inputs: &[
            color("Base Color", GREY),
            float("Metallic", 0.0),
            float("Roughness", 0.5),
            float("IOR", 1.5),
            float("Alpha", 1.0),
            NORMAL,
            float("Subsurface Weight", 0.0),
            vector("Subsurface Radius", [1.0, 0.2, 0.1]),
            float("Subsurface Scale", 0.005),
            float("Specular IOR Level", 0.5),
            color("Specular Tint", WHITE),
            float("Anisotropic", 0.0),
            float("Anisotropic Rotation", 0.0),
            vector("Tangent", [0.0, 0.0, 0.0]),
            float("Transmission Weight", 0.0),
            float("Coat Weight", 0.0),
            float("Coat Roughness", 0.03),
            float("Coat IOR", 1.5),
            color("Coat Tint", WHITE),
            implicit(vector("Coat Normal", [0.0, 0.0, 0.0]), Implicit::Normal),
            float("Sheen Weight", 0.0),
            float("Sheen Roughness", 0.5),
            color("Sheen Tint", WHITE),
            color("Emission Color", WHITE),
            float("Emission Strength", 0.0),
        ],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[Setting { id: "distribution", choices: DISTRIBUTIONS, default: "multiGgx" }],
    },
    NodeKind {
        id: "diffuseBsdf",
        title: "Diffuse BSDF",
        category: "Shader",
        inputs: &[color("Color", GREY), float("Roughness", 0.0), NORMAL],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "glossyBsdf",
        title: "Glossy BSDF",
        category: "Shader",
        inputs: &[
            color("Color", GREY),
            float("Roughness", 0.5),
            float("Anisotropy", 0.0),
            float("Rotation", 0.0),
            NORMAL,
            vector("Tangent", [0.0, 0.0, 0.0]),
        ],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[Setting { id: "distribution", choices: DISTRIBUTIONS, default: "multiGgx" }],
    },
    NodeKind {
        id: "glassBsdf",
        title: "Glass BSDF",
        category: "Shader",
        inputs: &[color("Color", WHITE), float("Roughness", 0.0), float("IOR", 1.5), NORMAL],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[Setting { id: "distribution", choices: DISTRIBUTIONS, default: "multiGgx" }],
    },
    NodeKind {
        id: "translucentBsdf",
        title: "Translucent BSDF",
        category: "Shader",
        inputs: &[color("Color", GREY), NORMAL],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "subsurfaceScattering",
        title: "Subsurface Scattering",
        category: "Shader",
        inputs: &[color("Color", GREY), float("Scale", 0.05), vector("Radius", [1.0, 0.2, 0.1]), NORMAL],
        outputs: &[named(out("BSSRDF", SocketType::Shader), "BSDF")],
        settings: &[],
    },
    NodeKind {
        id: "sheenBsdf",
        title: "Sheen BSDF",
        category: "Shader",
        inputs: &[color("Color", GREY), float("Roughness", 0.5), NORMAL],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "principledHairBsdf",
        title: "Principled Hair BSDF",
        category: "Shader",
        inputs: &[
            color("Color", [0.017_513, 0.005_763, 0.002_059, 1.0]),
            float("Melanin", 0.8),
            float("Melanin Redness", 1.0),
            color("Tint", WHITE),
            vector("Absorption Coefficient", [0.245_531, 0.52, 1.365]),
            float("Roughness", 0.3),
            float("Radial Roughness", 0.3),
            float("Coat", 0.0),
            float("IOR", 1.55),
            angle(float("Offset", 2.0)),
            float("Random Color", 0.0),
            float("Random Roughness", 0.0),
            float("Random", 0.0),
        ],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[Setting { id: "parametrization", choices: HAIR_COLORS, default: "color" }],
    },
    NodeKind {
        id: "transparentBsdf",
        title: "Transparent BSDF",
        category: "Shader",
        inputs: &[color("Color", WHITE)],
        outputs: &[out("BSDF", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "emission",
        title: "Emission",
        category: "Shader",
        inputs: &[color("Color", WHITE), float("Strength", 1.0)],
        outputs: &[out("Emission", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "volumeAbsorption",
        title: "Volume Absorption",
        category: "Shader",
        inputs: &[color("Color", GREY), float("Density", 1.0)],
        outputs: &[out("Volume", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "volumeScatter",
        title: "Volume Scatter",
        category: "Shader",
        inputs: &[color("Color", GREY), float("Density", 1.0), float("Anisotropy", 0.0)],
        outputs: &[out("Volume", SocketType::Shader)],
        settings: &[Setting { id: "phase", choices: PHASES, default: "henyeyGreenstein" }],
    },
    NodeKind {
        id: "principledVolume",
        title: "Principled Volume",
        category: "Shader",
        inputs: &[
            color("Color", [0.5, 0.5, 0.5, 1.0]),
            float("Density", 1.0),
            float("Anisotropy", 0.0),
            color("Absorption Color", [0.0, 0.0, 0.0, 1.0]),
            float("Emission Strength", 0.0),
            color("Emission Color", WHITE),
        ],
        outputs: &[out("Volume", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "mixShader",
        title: "Mix Shader",
        category: "Shader",
        inputs: &[named(float("Fac", 0.5), "Factor"), shader("Shader"), named(shader("Shader_001"), "Shader")],
        outputs: &[out("Shader", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "addShader",
        title: "Add Shader",
        category: "Shader",
        inputs: &[shader("Shader"), named(shader("Shader_001"), "Shader")],
        outputs: &[out("Shader", SocketType::Shader)],
        settings: &[],
    },
    NodeKind {
        id: "imageTexture",
        title: "Image Texture",
        category: "Texture",
        inputs: &[
            implicit(vector("Vector", [0.0, 0.0, 0.0]), Implicit::Uv),
            s("Image", SocketType::String, SocketDefault::Str("")),
            // How far the sides of a box projection run into each other.
            float("Blend", 0.0),
        ],
        outputs: &[out("Color", SocketType::Color), out("Alpha", SocketType::Float)],
        settings: &[
            Setting { id: "interpolation", choices: &["linear", "closest", "cubic"], default: "linear" },
            Setting { id: "extension", choices: &["repeat", "extend", "clip", "mirror"], default: "repeat" },
            Setting { id: "colorSpace", choices: &["srgb", "nonColor"], default: "srgb" },
            // Laid on by two coordinates, a picture of everything around looked up by a direction, or
            // thrown on from the sides of a box, each surface from the side it faces.
            Setting { id: "projection", choices: &["flat", "equirectangular", "box"], default: "flat" },
        ],
    },
    NodeKind {
        id: "noiseTexture",
        title: "Noise Texture",
        category: "Texture",
        inputs: &[
            GENERATED,
            float("Scale", 5.0),
            float("Detail", 2.0),
            float("Roughness", 0.5),
            float("Lacunarity", 2.0),
            when(float("Offset", 0.0), "noiseType", MUSGRAVE_OFFSET),
            when(float("Gain", 1.0), "noiseType", MUSGRAVE_GAIN),
            float("Distortion", 0.0),
        ],
        outputs: &[named(out("Fac", SocketType::Float), "Factor"), out("Color", SocketType::Color)],
        settings: &[
            Setting { id: "noiseDimensions", choices: DIMENSIONS, default: "3d" },
            Setting { id: "noiseType", choices: NOISE_TYPES, default: "fbm" },
            Setting { id: "normalize", choices: BOOL, default: "true" },
            Setting { id: "pattern", choices: PATTERNS, default: "standard" },
        ],
    },
    NodeKind {
        id: "voronoiTexture",
        title: "Voronoi Texture",
        category: "Texture",
        inputs: &[
            GENERATED,
            float("Scale", 5.0),
            when(float("Detail", 0.0), "feature", NOT_EDGE),
            when(float("Roughness", 0.5), "feature", NOT_EDGE),
            when(float("Lacunarity", 2.0), "feature", NOT_EDGE),
            when(float("Smoothness", 1.0), "feature", &["smoothF1"]),
            when(float("Exponent", 0.5), "distance", &["minkowski"]),
            float("Randomness", 1.0),
        ],
        outputs: &[
            when(out("Distance", SocketType::Float), "feature", &["f1", "f2", "smoothF1", "distanceToEdge"]),
            when(out("Color", SocketType::Color), "feature", NOT_EDGE),
            when(out("Position", SocketType::Vector), "feature", NOT_EDGE),
            when(out("Radius", SocketType::Float), "feature", &["nSphereRadius"]),
        ],
        settings: &[
            Setting { id: "voronoiDimensions", choices: DIMENSIONS, default: "3d" },
            Setting { id: "distance", choices: DISTANCES, default: "euclidean" },
            Setting { id: "feature", choices: FEATURES, default: "f1" },
            Setting { id: "normalize", choices: BOOL, default: "false" },
            Setting { id: "pattern", choices: PATTERNS, default: "standard" },
        ],
    },
    NodeKind {
        id: "gradientTexture",
        title: "Gradient Texture",
        category: "Texture",
        inputs: &[GENERATED],
        outputs: &[out("Color", SocketType::Color), named(out("Fac", SocketType::Float), "Factor")],
        settings: &[Setting { id: "gradientType", choices: GRADIENT_TYPES, default: "linear" }],
    },
    NodeKind {
        id: "checkerTexture",
        title: "Checker Texture",
        category: "Texture",
        inputs: &[GENERATED, color("Color1", GREY), color("Color2", [0.2, 0.2, 0.2, 1.0]), float("Scale", 5.0)],
        outputs: &[out("Color", SocketType::Color), named(out("Fac", SocketType::Float), "Factor")],
        settings: &[],
    },
    NodeKind {
        id: "brickTexture",
        title: "Brick Texture",
        category: "Texture",
        inputs: &[
            GENERATED,
            color("Color1", GREY),
            color("Color2", [0.2, 0.2, 0.2, 1.0]),
            color("Mortar", [0.0, 0.0, 0.0, 1.0]),
            float("Scale", 5.0),
            float("Mortar Size", 0.02),
            float("Mortar Smooth", 0.1),
            float("Bias", 0.0),
            float("Brick Width", 0.5),
            float("Row Height", 0.25),
            // Every so many rows, how far the bricks are moved along (a share of one), and how much
            // wider they are.
            float("Offset", 0.5),
            float("Offset Rows", 2.0),
            float("Squash", 1.0),
            float("Squash Rows", 2.0),
        ],
        outputs: &[out("Color", SocketType::Color), named(out("Fac", SocketType::Float), "Factor")],
        settings: &[],
    },
    NodeKind {
        id: "waveTexture",
        title: "Wave Texture",
        category: "Texture",
        inputs: &[
            GENERATED,
            float("Scale", 5.0),
            float("Distortion", 0.0),
            float("Detail", 2.0),
            float("Detail Scale", 1.0),
            float("Detail Roughness", 0.5),
            float("Phase Offset", 0.0),
        ],
        outputs: &[out("Color", SocketType::Color), named(out("Fac", SocketType::Float), "Factor")],
        settings: &[
            Setting { id: "waveType", choices: &["bands", "rings"], default: "bands" },
            Setting { id: "bandsDirection", choices: &["x", "y", "z", "diagonal"], default: "x" },
            Setting { id: "ringsDirection", choices: &["x", "y", "z", "spherical"], default: "x" },
            Setting { id: "waveProfile", choices: &["sin", "saw", "tri"], default: "sin" },
            Setting { id: "pattern", choices: PATTERNS, default: "standard" },
        ],
    },
    NodeKind {
        id: "colorRamp",
        title: "Color Ramp",
        category: "Converter",
        inputs: &[named(float("Fac", 0.5), "Factor"), s("ramp", SocketType::Ramp, SocketDefault::None)],
        outputs: &[out("Color", SocketType::Color), out("Alpha", SocketType::Float)],
        settings: &[Setting { id: "interpolation", choices: RAMP_INTERPOLATIONS, default: "linear" }],
    },
    NodeKind {
        id: "shaderToRgb",
        title: "Shader to RGB",
        category: "Converter",
        inputs: &[shader("Shader")],
        outputs: &[out("Color", SocketType::Color), out("Alpha", SocketType::Float)],
        settings: &[],
    },
    NodeKind {
        id: "separateColor",
        title: "Separate Color",
        category: "Converter",
        inputs: &[color("Color", GREY)],
        outputs: &[out("Red", SocketType::Float), out("Green", SocketType::Float), out("Blue", SocketType::Float)],
        settings: &[Setting { id: "mode", choices: COLOR_MODES, default: "rgb" }],
    },
    NodeKind {
        id: "combineColor",
        title: "Combine Color",
        category: "Converter",
        inputs: &[float("Red", 0.0), float("Green", 0.0), float("Blue", 0.0)],
        outputs: &[out("Color", SocketType::Color)],
        settings: &[Setting { id: "mode", choices: COLOR_MODES, default: "rgb" }],
    },
    NodeKind {
        id: "mapping",
        title: "Mapping",
        category: "Vector",
        inputs: &[
            vector("Vector", [0.0, 0.0, 0.0]),
            when(vector("Location", [0.0, 0.0, 0.0]), "vectorType", &["point", "texture"]),
            angle(vector("Rotation", [0.0, 0.0, 0.0])),
            vector("Scale", [1.0, 1.0, 1.0]),
        ],
        outputs: &[out("Vector", SocketType::Vector)],
        settings: &[Setting { id: "vectorType", choices: &["point", "texture", "vector", "normal"], default: "point" }],
    },
    NodeKind {
        id: "bump",
        title: "Bump",
        category: "Vector",
        inputs: &[float("Strength", 1.0), float("Distance", 0.001), float("Filter Width", 0.1), float("Height", 1.0), NORMAL],
        outputs: &[out("Normal", SocketType::Vector)],
        settings: &[Setting { id: "invert", choices: BOOL, default: "false" }],
    },
    NodeKind {
        id: "normalMap",
        title: "Normal Map",
        category: "Vector",
        inputs: &[float("Strength", 1.0), color("Color", [0.5, 0.5, 1.0, 1.0])],
        outputs: &[out("Normal", SocketType::Vector)],
        settings: &[Setting { id: "space", choices: &["tangent", "object", "world"], default: "tangent" }],
    },
    NodeKind {
        id: "vectorTransform",
        title: "Vector Transform",
        category: "Vector",
        inputs: &[vector("Vector", [0.5, 0.5, 0.5])],
        outputs: &[out("Vector", SocketType::Vector)],
        settings: &[
            Setting { id: "transformType", choices: &["vector", "point", "normal"], default: "vector" },
            Setting { id: "convertFrom", choices: SPACES, default: "world" },
            Setting { id: "convertTo", choices: SPACES, default: "object" },
        ],
    },
];

/// Kinds of the other trees a shader group also takes: inputs, colour, and maths nodes that
/// work the same on a surface point.
pub const SHARED_WITH_SHADERS: &[&str] =
    &["value", "rgb", "mixColor", "invert", "hueSaturation", "math", "vectorMath", "separateXyz", "combineXyz", "mapRange", "sceneTime"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_tree::{NODE_KINDS, Tree, in_tree, kinds_of, node_kind};

    #[test]
    fn shader_kinds_are_their_own_and_shared_ones_are_known() {
        for kind in SHADER_KINDS {
            assert!(!NODE_KINDS.iter().any(|other| other.id == kind.id), "{} is a geometry node id too", kind.id);
            assert!(std::ptr::eq(node_kind(kind.id).unwrap(), kind));
            assert!(in_tree(kind.id, Tree::Shader) && !in_tree(kind.id, Tree::Geometry) && !in_tree(kind.id, Tree::Compositor));
            for setting in kind.settings {
                assert!(setting.choices.contains(&setting.default), "{}: {}", kind.id, setting.id);
            }
            for socket in kind.inputs.iter().chain(kind.outputs) {
                if let Some((setting, values)) = socket.when {
                    let known = kind.settings.iter().find(|item| item.id == setting).unwrap_or_else(|| panic!("{}: no setting {setting}", kind.id));
                    for value in values {
                        assert!(known.choices.contains(value), "{}: {setting} has no {value}", kind.id);
                    }
                }
            }
        }
        for id in SHARED_WITH_SHADERS {
            assert!(node_kind(id).is_some() && in_tree(id, Tree::Shader), "{id}");
        }
        assert!(!in_tree("meshCube", Tree::Shader) && !in_tree("glare", Tree::Shader));
        assert_eq!(kinds_of(Tree::Shader).len(), SHADER_KINDS.len() + SHARED_WITH_SHADERS.len());
    }
}
