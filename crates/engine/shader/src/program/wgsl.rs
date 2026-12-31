//! A program as WGSL, so that a GPU works a surface out as the evaluator does. The text follows
//! from how the nodes are linked alone: the numbers in them are read from a list, so materials
//! that differ in their colours, or a material whose values move with time, share one shader.
//!
//! Each step is written once, in the innermost block that all who read it are in: what a mix takes
//! nothing of is not worked out there either.

use std::fmt::Write;
use std::sync::Arc;

use kition_scene_compositor::color::Blend;
use kition_scene_model::node_tree::Implicit;

use super::{Op, Pigment, Program, Src, Step, Turn, Val};
use crate::Frame;
use crate::textures::{Extension, Interpolation, Picture, Projection};

/// What the text of a program calls, and what it needs in turn (see the file's head).
pub const NODES: &str = include_str!("../nodes.wgsl");

/// Programs written as WGSL functions from a `Point` to a `Closure`.
#[derive(Debug, Default)]
pub struct Shader {
    pub text: String,
    /// The numbers the text reads, from where the point's `constants` says they begin.
    pub numbers: Vec<f32>,
    /// The pictures it shows: `picture_0`, `picture_1` and so on.
    pub pictures: Vec<Arc<Picture>>,
    /// Something reads which way the texture coordinates run.
    pub follows_tangent: bool,
}

/// What a value is, as WGSL has it: `f32`, `vec3f`, `vec4f` or `Closure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    None,
    F,
    V,
    C,
    S,
}

#[derive(Debug, Clone)]
struct Term {
    text: String,
    kind: Kind,
}

impl Term {
    fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self { text: text.into(), kind }
    }

    fn f(&self) -> String {
        match self.kind {
            Kind::F => self.text.clone(),
            Kind::V => format!("mean({})", self.text),
            Kind::C => format!("luminance({})", self.text),
            _ => "0.0".into(),
        }
    }

    fn v(&self) -> String {
        match self.kind {
            Kind::F => format!("vec3f({})", self.text),
            Kind::V => self.text.clone(),
            Kind::C => format!("{}.rgb", self.text),
            _ => "vec3f(0.0)".into(),
        }
    }

    fn c(&self) -> String {
        match self.kind {
            Kind::F => format!("vec4f(vec3f({}), 1.0)", self.text),
            Kind::V => format!("vec4f({}, 1.0)", self.text),
            Kind::C => self.text.clone(),
            _ => "vec4f(0.0, 0.0, 0.0, 1.0)".into(),
        }
    }

    fn s(&self) -> String {
        if self.kind == Kind::S { self.text.clone() } else { "nothing()".into() }
    }
}

/// The blocks of a function: which one each step is in, and each block's parent. A block other than
/// the first belongs to an input that is worked out only for some values of another.
struct Blocks {
    home: Vec<Option<usize>>,
    parents: Vec<usize>,
    /// The step and the input a block is for.
    of: Vec<(usize, usize)>,
}

impl Blocks {
    /// `end` is what the function gives; `steps` those of the program.
    fn new(program: &Program, end: &Src) -> Self {
        let mut blocks = Self { home: vec![None; program.steps.len()], parents: vec![0], of: vec![(usize::MAX, 0)] };
        blocks.read(program, end, 0);
        for index in (0..program.steps.len()).rev() {
            let Some(home) = blocks.home.get(index).copied().flatten() else { continue };
            let Some(step) = program.steps.get(index) else { continue };
            for (input, src) in step.inputs.iter().enumerate() {
                let waits = step.choice.as_ref().is_some_and(|choice| choice.waits(input));
                let block = if waits {
                    blocks.parents.push(home);
                    blocks.of.push((index, input));
                    blocks.parents.len() - 1
                } else {
                    home
                };
                blocks.read(program, src, block);
            }
        }
        blocks
    }

    /// Takes note that something in `block` reads `src`.
    fn read(&mut self, program: &Program, src: &Src, block: usize) {
        let Src::Slot(slot) = src else { return };
        let Some(owner) = super::plan::owner(&program.steps, *slot) else { return };
        let known = self.home.get(owner).copied().flatten();
        let home = known.map_or(block, |known| self.around(known, block));
        if let Some(entry) = self.home.get_mut(owner) {
            *entry = Some(home);
        }
    }

    /// The innermost block around both. A block's parent comes before it.
    fn around(&self, mut a: usize, mut b: usize) -> usize {
        while a != b {
            if a > b {
                a = self.parents.get(a).copied().unwrap_or(0);
            } else {
                b = self.parents.get(b).copied().unwrap_or(0);
            }
        }
        a
    }
}

/// One function being written.
struct Function<'a> {
    program: &'a Program,
    blocks: Blocks,
    /// The function that answers how much light a surface sends to the viewer.
    lit: &'static str,
    slots: Vec<Option<Term>>,
    text: String,
}

fn interpolation(name: &str) -> &'static str {
    match name {
        "stepped" => "STEPPED",
        "smoothstep" => "SMOOTH",
        "smootherstep" => "SMOOTHER",
        _ => "LINEAR",
    }
}

fn math(name: &str, a: &str, b: &str, c: &str) -> Option<String> {
    Some(match name {
        "add" => format!("({a} + {b})"),
        "subtract" => format!("({a} - {b})"),
        "multiply" => format!("({a} * {b})"),
        "divide" => format!("divided({a}, {b})"),
        "multiplyAdd" => format!("({a} * {b} + {c})"),
        "power" => format!("power({a}, {b})"),
        "logarithm" => format!("logarithm({a}, {b})"),
        "sqrt" => format!("sqrt(max({a}, 0.0))"),
        "inverseSqrt" => format!("divided(1.0, sqrt(max({a}, 0.0)))"),
        "absolute" => format!("abs({a})"),
        "exponent" => format!("exp({a})"),
        "minimum" => format!("min({a}, {b})"),
        "maximum" => format!("max({a}, {b})"),
        "lessThan" => format!("select(0.0, 1.0, {a} < {b})"),
        "greaterThan" => format!("select(0.0, 1.0, {a} > {b})"),
        "sign" => format!("sign_of({a})"),
        "compare" => format!("select(0.0, 1.0, abs({a} - {b}) <= max({c}, 1e-5))"),
        "smoothMin" => format!("smooth_min({a}, {b}, {c})"),
        "smoothMax" => format!("(-smooth_min(-({a}), -({b}), {c}))"),
        "round" => format!("floor({a} + 0.5)"),
        "floor" => format!("floor({a})"),
        "ceil" => format!("ceil({a})"),
        "trunc" => format!("trunc({a})"),
        "fract" => format!("fract({a})"),
        "modulo" => format!("modulo({a}, {b})"),
        "flooredModulo" => format!("floored_modulo({a}, {b})"),
        "wrap" => format!("wrapped({a}, {b}, {c})"),
        "snap" => format!("snapped({a}, {b})"),
        "pingpong" => format!("pingpong({a}, {b})"),
        "sine" => format!("sin({a})"),
        "cosine" => format!("cos({a})"),
        "tangent" => format!("tan({a})"),
        "arctangent" => format!("atan({a})"),
        "arctan2" => format!("arctangent2({a}, {b})"),
        "radians" => format!("radians({a})"),
        "degrees" => format!("degrees({a})"),
        _ => return None,
    })
}

fn vector_math(name: &str, a: &str, b: &str, c: &str, scale: &str) -> Option<String> {
    let each = |f: &dyn Fn(&str) -> Option<String>| Some(format!("vec3f({}, {}, {})", f("x")?, f("y")?, f("z")?));
    Some(match name {
        "add" => format!("({a} + {b})"),
        "subtract" => format!("({a} - {b})"),
        "multiply" => format!("({a} * {b})"),
        "multiplyAdd" => format!("({a} * {b} + {c})"),
        "crossProduct" => format!("cross({a}, {b})"),
        "project" => format!("projected_on({a}, {b})"),
        "reflect" => format!("reflect({a}, unit_or_zero({b}))"),
        "refract" => format!("refracted({a}, {b}, {scale})"),
        "faceforward" => format!("select(-({a}), {a}, dot({c}, {b}) < 0.0)"),
        "dotProduct" => format!("vec3f(dot({a}, {b}))"),
        "distance" => format!("vec3f(distance({a}, {b}))"),
        "length" => format!("vec3f(length({a}))"),
        "scale" => format!("({a} * {scale})"),
        "normalize" => format!("unit_or_zero({a})"),
        "absolute" => format!("abs({a})"),
        "minimum" => format!("min({a}, {b})"),
        "maximum" => format!("max({a}, {b})"),
        "floor" => format!("floor({a})"),
        "ceil" => format!("ceil({a})"),
        "fraction" => format!("fract({a})"),
        "round" => format!("floor({a} + 0.5)"),
        "sine" => format!("sin({a})"),
        "cosine" => format!("cos({a})"),
        "tangent" => format!("tan({a})"),
        "divide" | "power" | "sign" | "modulo" | "snap" => return each(&|axis| math(name, &format!("{a}.{axis}"), &format!("{b}.{axis}"), "0.0")),
        "wrap" => return each(&|axis| math(name, &format!("{a}.{axis}"), &format!("{b}.{axis}"), &format!("{c}.{axis}"))),
        _ => return None,
    })
}

fn blend(blend: Blend) -> Option<&'static str> {
    Some(match blend {
        Blend::Mix => "mix_mix",
        Blend::Add => "mix_add",
        Blend::Subtract => "mix_subtract",
        Blend::Multiply => "mix_multiply",
        Blend::Screen => "mix_screen",
        Blend::Difference => "mix_difference",
        Blend::Darken => "mix_darken",
        Blend::Lighten => "mix_lighten",
        Blend::Overlay => "mix_overlay",
        Blend::SoftLight => "mix_soft_light",
        _ => return None,
    })
}

/// The matrices to a frame and from it; none for the world.
fn matrices(frame: Frame) -> Option<[&'static str; 2]> {
    match frame {
        Frame::World => None,
        Frame::Object => Some(["world_to_object(p.record)", "object_to_world(p.record)"]),
        Frame::Camera => Some(["world_to_camera()", "camera_to_world()"]),
    }
}

fn turned(turn: Turn, from: Frame, to: Frame, value: &str) -> String {
    let mut text = value.to_owned();
    if from != to {
        // A normal goes by the transpose of the way back.
        let by = |way: &str, back: &str, text: String| match turn {
            Turn::Vector => format!("turned_by({way}, {text})"),
            Turn::Point => format!("moved_by({way}, {text})"),
            Turn::Normal => format!("normal_by({back}, {text})"),
        };
        if let Some([into, out]) = matrices(from) {
            text = by(out, into, text);
        }
        if let Some([into, out]) = matrices(to) {
            text = by(into, out, text);
        }
    }
    if turn == Turn::Normal { format!("unit_or_zero({text})") } else { text }
}

impl Shader {
    /// Writes the program's surface as the function `name`, in which `lit` answers what light a
    /// surface sends to the viewer. `None` when it has a node this cannot write.
    pub fn write(&mut self, program: &Program, name: &str, lit: &'static str) -> Option<()> {
        let nothing = Src::Const(Val::None);
        let end = program.surface.as_ref().unwrap_or(&nothing);
        let mut function = Function {
            program,
            blocks: Blocks::new(program, end),
            lit,
            slots: vec![None; program.slots],
            text: format!("fn {name}(p: Point) -> Closure {{\n"),
        };
        self.block(&mut function, 0)?;
        let result = self.term(&function, end);
        let _ = writeln!(function.text, "    return {};\n}}", result.s());
        self.text.push_str(&function.text);
        Some(())
    }

    /// Writes the steps of a block, in order, each after the blocks it alone needs.
    fn block(&mut self, function: &mut Function, block: usize) -> Option<()> {
        let program = function.program;
        for (index, step) in program.steps.iter().enumerate() {
            if function.blocks.home.get(index).copied().flatten() != Some(block) {
                continue;
            }
            let mut later: Vec<Option<Term>> = vec![None; step.inputs.len()];
            if let Some(choice) = &step.choice {
                let first = self.term(function, step.inputs.get(choice.first)?).f();
                let first = if choice.clamp { format!("clamp({first}, 0.0, 1.0)") } else { first };
                let _ = writeln!(function.text, "    let f{index} = {first};");
                for (input, unless) in choice.waiting() {
                    let inner = function.blocks.of.iter().position(|of| *of == (index, input))?;
                    let name = format!("l{index}_{input}");
                    let src = step.inputs.get(input)?;
                    // Its kind is known once it is written.
                    let outer = std::mem::take(&mut function.text);
                    self.block(function, inner)?;
                    let value = self.term(function, src);
                    let inside = std::mem::replace(&mut function.text, outer);
                    let (kind, start) = match value.kind {
                        Kind::F => (Kind::F, "0.0"),
                        Kind::V => (Kind::V, "vec3f(0.0)"),
                        Kind::C => (Kind::C, "vec4f(0.0, 0.0, 0.0, 1.0)"),
                        Kind::S => (Kind::S, "nothing()"),
                        Kind::None => (Kind::F, "0.0"),
                    };
                    let given = if value.kind == Kind::None { "0.0".to_owned() } else { value.text };
                    let _ = writeln!(
                        function.text,
                        "    var {name} = {start};\n    if (f{index} != {unless:?}) {{\n{inside}    {name} = {given};\n    }}"
                    );
                    if let Some(entry) = later.get_mut(input) {
                        *entry = Some(Term::new(kind, name));
                    }
                }
            }
            let inputs: Vec<Term> = step.inputs.iter().zip(later).map(|(src, later)| later.unwrap_or_else(|| self.term(function, src))).collect();
            let outputs = self.outputs(function, step, &inputs)?;
            for (slot, term) in (step.base..step.base + step.count).zip(outputs) {
                let read = |src: &Src| *src == Src::Slot(slot);
                if term.kind == Kind::None
                    || !(program.steps.iter().flat_map(|step| &step.inputs).any(read) || program.surface.as_ref().is_some_and(read))
                {
                    continue;
                }
                let _ = writeln!(function.text, "    let s{slot} = {};", term.text);
                if let Some(entry) = function.slots.get_mut(slot) {
                    *entry = Some(Term::new(term.kind, format!("s{slot}")));
                }
            }
        }
        Some(())
    }

    fn number(&mut self, values: &[f32]) -> usize {
        let at = self.numbers.len();
        self.numbers.extend_from_slice(values);
        at
    }

    fn term(&mut self, function: &Function, src: &Src) -> Term {
        match src {
            Src::Const(Val::F(value)) => {
                let at = self.number(&[*value]);
                Term::new(Kind::F, format!("number(p.constants + {at}u)"))
            }
            Src::Const(Val::V(value)) => {
                let at = self.number(&value.to_array());
                Term::new(Kind::V, format!("vector(p.constants + {at}u)"))
            }
            Src::Const(Val::C(value)) => {
                let at = self.number(&value.to_array());
                Term::new(Kind::C, format!("color(p.constants + {at}u)"))
            }
            Src::Const(_) => Term::new(Kind::None, ""),
            Src::Slot(slot) => function.slots.get(*slot).cloned().flatten().unwrap_or(Term::new(Kind::None, "")),
            Src::Implicit(Implicit::Normal) => Term::new(Kind::V, "p.normal"),
            Src::Implicit(Implicit::Generated) => Term::new(Kind::V, "generated(p)"),
            Src::Implicit(Implicit::Uv) => Term::new(Kind::V, "vec3f(p.uv, 0.0)"),
            Src::Implicit(Implicit::Position) => Term::new(Kind::V, "p.position"),
            Src::Implicit(Implicit::Index) => Term::new(Kind::F, "0.0"),
        }
    }

    /// The picture's place in the list.
    fn picture(&mut self, picture: &Arc<Picture>) -> usize {
        let known = self.pictures.iter().position(|known| Arc::ptr_eq(known, picture));
        known.unwrap_or_else(|| {
            self.pictures.push(Arc::clone(picture));
            self.pictures.len() - 1
        })
    }

    /// What a step gives, an expression for each output.
    fn outputs(&mut self, function: &mut Function, step: &Step, inputs: &[Term]) -> Option<Vec<Term>> {
        use Kind::{C, F, S, V};
        let missing = Term::new(Kind::None, "");
        let input = |at: usize| inputs.get(at).unwrap_or(&missing);
        let (f, v, c, s) = (|at: usize| input(at).f(), |at: usize| input(at).v(), |at: usize| input(at).c(), |at: usize| input(at).s());
        let unit = |at: usize| if input(at).text == "p.normal" { "p.normal".to_owned() } else { format!("unit_or({}, p.normal)", v(at)) };
        let lobe = |base: String, metallic: &str, roughness: String, transmission: &str, normal: String, reflectance: String| {
            vec![Term::new(S, format!("lobe({base}, {metallic}, {roughness}, {transmission}, {normal}, {reflectance})"))]
        };
        let matt = |at: usize| lobe(format!("{}.rgb", c(0)), "0.0", "1.0".into(), "0.0", unit(at), "vec3f(0.0)".into());
        let base = step.base;
        // A value used more than once is worked out first.
        let mut first = |kind: &str, text: String| {
            let name = format!("t{base}_{kind}");
            let _ = writeln!(function.text, "    let {name} = {text};");
            name
        };
        Some(match &step.op {
            Op::Value => vec![Term::new(F, f(0))],
            Op::Rgb => vec![Term::new(C, c(0))],
            Op::Math { name, clamp, .. } => {
                let text = math(name, &f(0), &f(1), &f(2))?;
                vec![Term::new(F, if *clamp { format!("clamp({text}, 0.0, 1.0)") } else { text })]
            }
            Op::MixColor { blend: kind, clamp_factor, clamp_result } => {
                let factor = if *clamp_factor { format!("clamp({}, 0.0, 1.0)", f(0)) } else { f(0) };
                let text = format!("{}({factor}, {}, {})", blend(*kind)?, c(1), c(2));
                vec![Term::new(C, if *clamp_result { format!("clamp({text}, vec4f(0.0), vec4f(1.0))") } else { text })]
            }
            Op::CombineXyz => vec![Term::new(V, format!("vec3f({}, {}, {})", f(0), f(1), f(2)))],
            Op::SeparateXyz => {
                let value = first("v", v(0));
                ["x", "y", "z"].map(|axis| Term::new(F, format!("{value}.{axis}"))).to_vec()
            }
            Op::Invert => vec![Term::new(C, format!("inverted({}, {}, {} > 0.5, {} > 0.5)", c(0), f(1), f(2), f(3)))],
            Op::HueSaturation => vec![Term::new(C, format!("hue_turned({}, {}, {}, {}, {})", c(0), f(1), f(2), f(3), f(4)))],
            Op::VectorMath { name, .. } => {
                let [a, b, c] = [("a", 0), ("b", 1), ("c", 2)].map(|(kind, at)| first(kind, v(at)));
                let value = first("o", vector_math(name, &a, &b, &c, &f(3))?);
                vec![Term::new(V, value.clone()), Term::new(F, format!("{value}.x"))]
            }
            Op::MapRange { vector, interpolation: kind, clamp } => {
                let kind = interpolation(kind);
                if *vector {
                    let [a, b, c, d, e] = [("a", 6), ("b", 7), ("c", 8), ("d", 9), ("e", 10)].map(|(kind, at)| first(kind, v(at)));
                    let steps = first("s", f(5));
                    let each = ["x", "y", "z"].map(|x| format!("ranged({a}.{x}, {b}.{x}, {c}.{x}, {d}.{x}, {e}.{x}, {steps}, {kind}, {clamp})"));
                    vec![Term::new(F, "0.0"), Term::new(V, format!("vec3f({})", each.join(", ")))]
                } else {
                    let text = format!("ranged({}, {}, {}, {}, {}, {}, {kind}, {clamp})", f(0), f(1), f(2), f(3), f(4), f(5));
                    vec![Term::new(F, text), Term::new(V, "vec3f(0.0)")]
                }
            }
            Op::SceneTime { seconds, frame } => {
                let at = self.number(&[*seconds, *frame]);
                [at, at + 1].map(|at| Term::new(F, format!("number(p.constants + {at}u)"))).to_vec()
            }
            Op::TextureCoordinate => {
                ["generated(p)", "object_normal(p)", "vec3f(p.uv, 0.0)", "object_place(p)", "reflection(p)"].map(|text| Term::new(V, text)).to_vec()
            }
            Op::Attribute(index) => {
                let value = first("v", format!("attribute_of(p, {index}u)"));
                vec![
                    Term::new(C, value.clone()),
                    Term::new(V, format!("{value}.rgb")),
                    Term::new(F, format!("mean({value}.rgb)")),
                    Term::new(F, format!("{value}.a")),
                ]
            }
            Op::Own(index) => {
                let value = first("v", format!("own_of(p, {index}u)"));
                vec![
                    Term::new(C, value.clone()),
                    Term::new(V, format!("{value}.rgb")),
                    Term::new(F, format!("mean({value}.rgb)")),
                    Term::new(F, format!("{value}.a")),
                ]
            }
            Op::ObjectData { color, random } => {
                let own = first("c", format!("own_of(p, {color}u)"));
                let location = Term::new(V, "moved_by(object_to_world(p.record), vec3f(0.0))");
                let random = Term::new(F, format!("own_of(p, {random}u).x"));
                vec![location, Term::new(C, own.clone()), Term::new(F, format!("{own}.a")), random]
            }
            Op::Strand(index) => {
                let value = first("v", format!("attribute_of(p, {index}u)"));
                let parts = ["select(0.0, 1.0, @.w > 0.0)", "@.x", "@.y", "2.0 * @.w", "@.z"];
                parts.map(|part| Term::new(F, part.replace('@', &value))).to_vec()
            }
            Op::GeometryInfo => {
                let tangent = Src::Slot(base + 2);
                self.follows_tangent |= function.program.steps.iter().flat_map(|step| &step.inputs).any(|src| *src == tangent);
                let vectors = ["p.position", "p.normal", "tangent_axis(p)", "p.true_normal", "p.incoming"].map(|text| Term::new(V, text));
                vectors.into_iter().chain([Term::new(F, "select(0.0, 1.0, p.backfacing)")]).collect()
            }
            Op::CameraData => {
                let seen = first("v", "moved_by(world_to_camera(), p.position)".into());
                vec![Term::new(V, format!("unit_or_zero({seen})")), Term::new(F, format!("abs({seen}.z)")), Term::new(F, format!("length({seen})"))]
            }
            // What the GPU draws the camera sees straight.
            Op::LightPath => {
                let texts = ["1.0", "0.0", "0.0", "0.0", "0.0", "0.0", "length(moved_by(world_to_camera(), p.position))", "0.0"];
                texts.map(|text| Term::new(F, text)).to_vec()
            }
            Op::VectorTransform { turn, from, to } => vec![Term::new(V, turned(*turn, *from, *to, &v(0)))],
            Op::Fresnel => vec![Term::new(F, format!("fresnel_node({}, {}, p)", f(0), unit(1)))],
            Op::LayerWeight => {
                let (blend, normal) = (first("b", f(0)), first("n", unit(1)));
                ["weight_fresnel", "weight_facing"].map(|name| Term::new(F, format!("{name}({blend}, {normal}, p)"))).to_vec()
            }
            Op::Principled => {
                let numbers = format!("{}, {}, {}, {}", f(1), f(2), f(3), f(4));
                let light = format!("{}.rgb * {}", c(23), f(24));
                vec![Term::new(S, format!("principled({}.rgb, {numbers}, {}, {}, {}.rgb, {}, {light})", c(0), unit(5), f(9), c(10), f(14)))]
            }
            Op::Diffuse => matt(2),
            Op::Translucent => vec![Term::new(S, format!("coming_through({}.rgb, {})", c(0), unit(1)))],
            Op::Subsurface => matt(3),
            Op::Sheen => matt(2),
            Op::Glossy => lobe(format!("{}.rgb", c(0)), "1.0", format!("clamp({}, 0.0, 1.0)", f(1)), "0.0", unit(4), "vec3f(0.0)".into()),
            Op::Glass => {
                let reflectance = format!("vec3f(normal_reflectance(max({}, 1e-3)))", f(2));
                lobe(format!("{}.rgb", c(0)), "0.0", format!("clamp({}, 0.0, 1.0)", f(1)), "1.0", unit(3), reflectance)
            }
            Op::Hair { by, random } => {
                let random = first("n", random.map_or_else(|| f(12), |index| format!("attribute_of(p, {index}u).z")));
                let rough = first("r", format!("varied({random}, {})", f(11)));
                let radial = first("b", format!("clamp({} * {rough}, 0.0, 1.0)", f(6)));
                let absorption = match by {
                    Pigment::Absorption => format!("max({}, vec3f(0.0))", v(4)),
                    Pigment::Color => format!("absorption_of({}.rgb, {radial})", c(0)),
                    Pigment::Melanin => {
                        let tint = format!("absorption_of({}.rgb, {radial})", c(3));
                        format!("pigments({} * varied({random}, {}), {}) + {tint}", f(1), f(10), f(2))
                    }
                };
                vec![Term::new(S, format!("hair({absorption}, clamp({} * {rough}, 0.0, 1.0), {radial}, {})", f(5), f(8)))]
            }
            Op::Transparent => vec![Term::new(S, format!("letting_through({}.rgb)", c(0)))],
            Op::Emission => vec![Term::new(S, format!("emitting({}.rgb * {})", c(0), f(1)))],
            Op::Sheet => vec![Term::new(S, format!("letting_through(vec3f(1.0 - clamp({}, 0.0, 1.0)))", f(0)))],
            Op::MixShader => {
                let factor = first("f", format!("clamp({}, 0.0, 1.0)", f(0)));
                vec![Term::new(S, format!("added(scaled({}, 1.0 - {factor}), scaled({}, {factor}))", s(1), s(2)))]
            }
            Op::AddShader => vec![Term::new(S, format!("added({}, {})", s(0), s(1)))],
            Op::ShaderToRgb => {
                let closure = first("s", s(0));
                let lit = format!("vec4f({}({closure}, p), 1.0)", function.lit);
                vec![Term::new(C, lit), Term::new(F, format!("coverage({closure})"))]
            }
            Op::Image { picture, extension, interpolation, weighted, projection } => {
                let Some(picture) = picture else {
                    return Some(vec![Term::new(C, "vec4f(1.0, 0.0, 1.0, 1.0)"), Term::new(F, "1.0")]);
                };
                let at = self.picture(picture);
                let read = match interpolation {
                    Interpolation::Closest => "closest",
                    Interpolation::Linear => "linear",
                    Interpolation::Cubic => "cubic",
                };
                let past = match extension {
                    Extension::Repeat => "REPEAT",
                    Extension::Extend => "EXTEND",
                    Extension::Clip => "CLIP",
                    Extension::Mirror => "MIRROR",
                };
                let look = |place: String| format!("picture_{read}(picture_{at}, {place}, {past})");
                let text = match projection {
                    Projection::Flat => look(format!("{}.xy", v(0))),
                    Projection::Globe => look(format!("on_globe(picture_{at}, {})", v(0))),
                    Projection::Box => {
                        let normal = first("n", "object_normal(p)".into());
                        let shares = first("s", format!("box_shares({normal}, {})", f(2)));
                        let side = |axis: usize| {
                            let place = look(format!("box_place({}, {normal}, {axis}u)", v(0)));
                            format!("{place} * {shares}[{axis}]")
                        };
                        format!("{} + {} + {}", side(0), side(1), side(2))
                    }
                };
                let value = first("v", text);
                let part = if *weighted { format!("{value}.rgb * {value}.a") } else { format!("{value}.rgb") };
                vec![Term::new(C, format!("vec4f({part}, 1.0)")), Term::new(F, format!("{value}.a"))]
            }
            // The classic pattern is drawn by the engine alone.
            Op::Noise { classic: true, .. } => return None,
            Op::Noise { dims, kind, normalize, colored, classic: false } => {
                let dims = match dims.as_str() {
                    "1d" => 1,
                    "2d" => 2,
                    _ => 3,
                };
                let kind = match kind.as_str() {
                    "multifractal" => "MULTIFRACTAL",
                    "ridgedMultifractal" => "RIDGED",
                    "hybridMultifractal" => "HYBRID",
                    "heteroTerrain" => "TERRAIN",
                    _ => "FBM",
                };
                let place = first("p", format!("bent_noise({dims}u, {} * {}, {})", v(0), f(1), f(7)));
                let sums = first("f", format!("Fractal({}, {}, {}, {}, {})", f(2), f(3), f(4), f(5), f(6)));
                let noise = |name: &str| format!("{name}({kind}, {dims}u, {place}, {sums}, {normalize})");
                if *colored {
                    let color = first("c", noise("colored_noise"));
                    return Some(vec![Term::new(F, format!("{color}.x")), Term::new(C, format!("vec4f({color}, 1.0)"))]);
                }
                let value = first("v", noise("fractal"));
                let color = format!("vec4f(vec3f({value}), 1.0)");
                vec![Term::new(F, value), Term::new(C, color)]
            }
            Op::Checker => {
                let odd = first("o", format!("checkered({} * {})", v(0), f(3)));
                vec![Term::new(C, format!("select({}, {}, {odd})", c(2), c(1))), Term::new(F, format!("select(0.0, 1.0, {odd})"))]
            }
            Op::Brick => {
                let sizes = format!("vec4f({}, {}, {}, {})", f(8), f(9), f(5), f(6));
                let rows = format!("vec4f({}, {}, {}, {})", f(11), f(10), f(13), f(12));
                let wall = first("w", format!("brick_wall({} * {}, {sizes}, {rows})", v(0), f(4)));
                let brick = format!("mix({}, {}, clamp({wall}.x + {}, 0.0, 1.0))", c(1), c(2), f(7));
                vec![Term::new(C, format!("mix({brick}, {}, {wall}.y)", c(3))), Term::new(F, format!("{wall}.y"))]
            }
            Op::ColorRamp { stops, interpolation } => {
                let at = first("a", f(0));
                let numbers: Vec<f32> = stops.iter().flat_map(|(at, color)| [*at, color.x, color.y, color.z, color.w]).collect();
                let from = self.number(&numbers);
                let kind = match interpolation.as_str() {
                    "constant" => 0,
                    "ease" => 2,
                    _ => 1,
                };
                let value = first("v", format!("ramp(p.constants + {from}u, {}u, {kind}u, {at})", stops.len()));
                vec![Term::new(C, value.clone()), Term::new(F, format!("{value}.a"))]
            }
            Op::SeparateColor { mode } if mode != "hsl" => {
                let value = first("v", if mode == "hsv" { format!("hue_of({}.rgb)", c(0)) } else { format!("{}.rgb", c(0)) });
                ["x", "y", "z"].map(|axis| Term::new(F, format!("{value}.{axis}"))).to_vec()
            }
            Op::CombineColor { mode } if mode != "hsl" => {
                let value = format!("vec3f({}, {}, {})", f(0), f(1), f(2));
                vec![Term::new(C, if mode == "hsv" { format!("vec4f(of_hue({value}), 1.0)") } else { format!("vec4f({value}, 1.0)") })]
            }
            Op::Mapping { kind } => {
                let kind = match kind.as_str() {
                    "texture" => "texture",
                    "vector" => "vector",
                    "normal" => "normal",
                    _ => "point",
                };
                vec![Term::new(V, format!("mapped_{kind}({}, {}, {}, {})", v(0), v(1), v(2), v(3)))]
            }
            Op::NormalMap { space } if space != "object" && space != "world" => {
                self.follows_tangent = true;
                vec![Term::new(V, format!("mapped_tangent_normal({}, {}, p)", c(1), f(0)))]
            }
            _ => return None,
        })
    }
}
