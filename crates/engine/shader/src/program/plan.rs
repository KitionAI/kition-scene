//! What of a program is worked out at a point. Values that are the same everywhere are worked out
//! once, when it is compiled. What a mix takes nothing of there (a picture whose share is none) is
//! left alone, with everything only that leads to; so a surface that turns from one look into
//! another costs about as much as the look it has.

use std::collections::HashMap;

use super::{Blend, Op, Program, Scratch, Src, Step, Val, reads_point};
use crate::{Point, Space};

/// How deep mixes may lead to each other and still wait for what they need, and how many steps are
/// looked through to find it. Beyond them a mix has both sides worked out.
const DEEPEST: usize = 256;
const MOST_LOOKED_AT: usize = 4_000_000;

/// An input that is worked out only where another one's value is not `unless`.
#[derive(Debug, Clone)]
struct Later {
    input: usize,
    unless: f32,
    steps: Vec<usize>,
}

/// The input a step reads first, and those that wait for its value.
#[derive(Debug, Clone)]
pub(super) struct Choice {
    pub(super) first: usize,
    /// It counts from 0 to 1.
    pub(super) clamp: bool,
    later: Vec<Later>,
}

impl Choice {
    /// Whether an input waits for the first one's value.
    pub(super) fn waits(&self, input: usize) -> bool {
        self.later.iter().any(|later| later.input == input)
    }

    /// The inputs that wait, each with the value of the first that takes nothing of it.
    pub(super) fn waiting(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.later.iter().map(|later| (later.input, later.unless))
    }
}

/// The input to read first, whether it is held between 0 and 1, and other inputs with the value of
/// the first that takes nothing of them.
type Spares = (usize, bool, Vec<(usize, f32)>);

/// What a step may do without.
fn spares(step: &Step) -> Option<Spares> {
    let linked = |input: &usize| matches!(step.inputs.get(*input), Some(Src::Slot(_)));
    let (first, clamp, others) = match &step.op {
        Op::MixColor { blend: Blend::Mix, clamp_factor, .. } => (0, *clamp_factor, vec![(1, 1.0), (2, 0.0)]),
        Op::MixColor { clamp_factor, .. } => (0, *clamp_factor, vec![(2, 0.0)]),
        Op::MixShader => (0, true, vec![(1, 1.0), (2, 0.0)]),
        _ => return None,
    };
    let others: Vec<(usize, f32)> = others.into_iter().filter(|(input, _)| linked(input)).collect();
    (linked(&first) && !others.is_empty()).then_some((first, clamp, others))
}

/// Whether a step's outputs are values that follow from its inputs alone.
fn gives_values(op: &Op) -> bool {
    let plain = matches!(op, Op::Value | Op::Rgb | Op::MixColor { .. } | Op::Invert | Op::Math { .. } | Op::VectorMath { .. } | Op::MapRange { .. });
    let parts = matches!(op, Op::SeparateXyz | Op::CombineXyz | Op::SeparateColor { .. } | Op::CombineColor { .. } | Op::Mapping { .. });
    let pictures =
        matches!(op, Op::Image { .. } | Op::Noise { .. } | Op::Voronoi { .. } | Op::Gradient { .. } | Op::Checker | Op::Brick | Op::Wave { .. });
    plain || parts || pictures || matches!(op, Op::ColorRamp { .. } | Op::SceneTime { .. } | Op::Unknown)
}

/// The step whose outputs a slot is one of: the steps' slots follow each other.
pub(super) fn owner(steps: &[Step], slot: usize) -> Option<usize> {
    steps.partition_point(|step| step.base <= slot).checked_sub(1)
}

/// The steps that `from` needs whatever the values are, in order.
fn needs(steps: &[Step], from: &Src, looked_at: &mut usize) -> Vec<usize> {
    let mut seen = std::collections::BTreeSet::new();
    let owner_of = |src: &Src| if let Src::Slot(slot) = src { owner(steps, *slot) } else { None };
    let mut stack: Vec<usize> = owner_of(from).into_iter().collect();
    while let Some(index) = stack.pop() {
        if !seen.insert(index) {
            continue;
        }
        *looked_at += 1;
        let Some(step) = steps.get(index) else { continue };
        let waits = |input: usize| step.choice.as_ref().is_some_and(|choice| choice.later.iter().any(|later| later.input == input));
        stack.extend(step.inputs.iter().enumerate().filter(|(input, _)| !waits(*input)).filter_map(|(_, src)| owner_of(src)));
    }
    seen.into_iter().collect()
}

impl Program {
    /// Works out what is the same everywhere, once what several steps work out alike, and lets go of
    /// the steps nothing reads any more. `names`: what tells each step from others that have the
    /// same inputs. `colours`: which slots hold a colour.
    pub(super) fn settled(mut self, names: &[String], colours: &[bool]) -> Self {
        // What a slot stands for: a value, or another slot.
        let mut known: Vec<Option<Src>> = vec![None; self.slots];
        let mut alike: HashMap<&str, Vec<usize>> = HashMap::new();
        let point = Point::at(glam::Vec3::ZERO, glam::Vec3::Z);
        let space = Space::identity();
        for index in 0..self.steps.len() {
            let Some(step) = self.steps.get_mut(index) else { continue };
            for src in &mut step.inputs {
                if let Src::Slot(slot) = src {
                    // A loop of links gives nothing.
                    let known = if *slot >= step.base { Some(Src::Const(Val::None)) } else { known.get(*slot).cloned().flatten() };
                    *src = known.unwrap_or_else(|| src.clone());
                }
            }
            let Some(step) = self.steps.get(index) else { continue };
            let mixed = matches!(step.op, Op::MixShader);
            let whole = |input: usize| {
                let src = step.inputs.get(input)?;
                let colour = match src {
                    Src::Slot(slot) => colours.get(*slot).copied().unwrap_or(false),
                    Src::Const(value) => matches!(value, Val::C(_)),
                    Src::Implicit(_) => false,
                };
                (colour || mixed).then(|| src.clone())
            };
            let same = match &step.op {
                Op::MixShader | Op::MixColor { blend: Blend::Mix, clamp_result: false, .. } => match step.input(0) {
                    Some(0.0) => whole(1),
                    Some(1.0) => whole(2),
                    _ => None,
                },
                _ => None,
            };
            if let Some(src) = same {
                if let Some(slot) = known.get_mut(step.base) {
                    *slot = Some(src);
                }
                continue;
            }
            let fixed = gives_values(&step.op) && !reads_point(&step.op) && step.inputs.iter().all(|src| matches!(src, Src::Const(_)));
            if fixed {
                let (base, count) = (step.base, step.count);
                let mut slots = vec![Val::None; self.slots];
                self.run(index, &point, &space, &mut slots, &mut Vec::new(), &mut Vec::new(), &mut super::unlit);
                for (known, value) in known.iter_mut().zip(slots).skip(base).take(count) {
                    *known = Some(Src::Const(value));
                }
                continue;
            }
            // A surface goes to who reads it: each has its own.
            let Some(name) = names.get(index).filter(|_| gives_values(&step.op) || reads_point(&step.op) && !matches!(step.op, Op::ShaderToRgb))
            else {
                continue;
            };
            let before = alike.entry(name).or_default();
            let (base, count) = (step.base, step.count);
            let twin = before.iter().filter_map(|at| self.steps.get(*at)).find(|other| other.inputs == step.inputs).map(|other| other.base);
            match twin {
                Some(twin) => {
                    for (offset, known) in known.iter_mut().skip(base).take(count).enumerate() {
                        *known = Some(Src::Slot(twin + offset));
                    }
                }
                None => before.push(index),
            }
        }
        let settled = |src: Option<Src>| match src {
            Some(Src::Slot(slot)) => Some(known.get(slot).cloned().flatten().unwrap_or(Src::Slot(slot))),
            src => src,
        };
        (self.surface, self.volume) = (settled(self.surface.take()), settled(self.volume.take()));
        self.trimmed()
    }

    /// Without the steps neither end reads.
    pub(super) fn trimmed(mut self) -> Self {
        let mut needed = vec![false; self.steps.len()];
        let mut stack: Vec<Src> = [&self.surface, &self.volume].into_iter().flatten().cloned().collect();
        while let Some(src) = stack.pop() {
            let Src::Slot(slot) = src else { continue };
            let Some(index) = owner(&self.steps, slot) else { continue };
            if needed.get_mut(index).is_none_or(|needed| std::mem::replace(needed, true)) {
                continue;
            }
            stack.extend(self.steps.get(index).into_iter().flat_map(|step| step.inputs.iter().cloned()));
        }
        let mut needed = needed.into_iter();
        self.steps.retain(|_| needed.next().unwrap_or(false));
        self.planned()
    }

    /// Finds the steps each point needs, and for which it depends on the values there.
    fn planned(mut self) -> Self {
        // Who is alone in reading a surface may have it instead of a copy.
        let mut readers = vec![0usize; self.slots];
        for src in self.steps.iter().flat_map(|step| &step.inputs).chain(&self.surface).chain(&self.volume) {
            if let Src::Slot(slot) = src
                && let Some(readers) = readers.get_mut(*slot)
            {
                *readers += 1;
            }
        }
        for step in &mut self.steps {
            step.alone = step.inputs.iter().all(|src| !matches!(src, Src::Slot(slot) if readers.get(*slot).is_some_and(|readers| *readers > 1)));
        }
        // Bump nodes run what their Height reads again at nearby points.
        for index in 0..self.steps.len() {
            let height = match self.steps.get(index) {
                Some(Step { op: Op::Bump { .. }, inputs, .. }) => inputs.get(3).map_or_else(Vec::new, |src| needs(&self.steps, src, &mut 0)),
                _ => Vec::new(),
            };
            if let Some(step) = self.steps.get_mut(index) {
                (step.height, step.choice) = (height, None);
            }
        }
        let mut looked_at = 0;
        let mut depths: Vec<usize> = Vec::with_capacity(self.steps.len());
        for index in 0..self.steps.len() {
            let Some(step) = self.steps.get(index) else { continue };
            let depth_of =
                |src: &Src| if let Src::Slot(slot) = src { owner(&self.steps, *slot).and_then(|at| depths.get(at)).copied() } else { None };
            let depth = step.inputs.iter().filter_map(depth_of).max().unwrap_or(0) + 1;
            let choice = spares(step).filter(|_| depth < DEEPEST && looked_at < MOST_LOOKED_AT).map(|(first, clamp, others)| {
                let later = others.into_iter().filter_map(|(input, unless)| {
                    let steps = needs(&self.steps, step.inputs.get(input)?, &mut looked_at);
                    Some(Later { input, unless, steps })
                });
                Choice { first, clamp, later: later.collect() }
            });
            depths.push(if choice.is_some() { depth } else { depth - 1 });
            if let Some(step) = self.steps.get_mut(index) {
                step.choice = choice;
            }
        }
        let all = |end: &Option<Src>| end.as_ref().map_or_else(Vec::new, |src| needs(&self.steps, src, &mut 0));
        (self.surface_steps, self.volume_steps) = (all(&self.surface), all(&self.volume));
        self
    }

    /// Runs those of `steps` that this point has not run yet, and what they turn out to need.
    pub(super) fn run_all(&self, steps: &[usize], point: &Point, space: &Space, scratch: &mut Scratch, lit: &mut super::Lit) {
        for &index in steps {
            if scratch.ran(index) {
                continue;
            }
            let Some(step) = self.steps.get(index) else { continue };
            if let Some(choice) = &step.choice {
                let value = step.inputs.get(choice.first).map_or(0.0, |src| self.read(src, point, space, &scratch.slots).f());
                let value = if choice.clamp { value.clamp(0.0, 1.0) } else { value };
                for later in &choice.later {
                    if value != later.unless {
                        self.run_all(&later.steps, point, space, scratch, lit);
                    } else if let Some(Src::Slot(slot)) = step.inputs.get(later.input)
                        && !owner(&self.steps, *slot).is_some_and(|index| scratch.ran(index))
                        && let Some(slot) = scratch.slots.get_mut(*slot)
                    {
                        // Whatever another point left there.
                        *slot = Val::None;
                    }
                }
            }
            let Scratch { slots, closures, outputs, .. } = scratch;
            self.run(index, point, space, slots, closures, outputs, lit);
            scratch.mark(index);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glam::{Vec2, Vec3};
    use kition_scene_model::Scene;
    use kition_scene_model::node_tree::{self, Link, Node, NodeGroup, SocketType, Tree};
    use serde_json::json;

    use super::*;
    use crate::{Closure, Pictures};

    /// Numbers that look random and are the same every time.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }

        fn below(&mut self, count: usize) -> usize {
            (self.next() % count as u64) as usize
        }

        fn one<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.below(of.len())]
        }
    }

    const VALUES: &[&str] = &[
        "math",
        "mixColor",
        "mapRange",
        "combineXyz",
        "separateXyz",
        "noiseTexture",
        "checkerTexture",
        "textureCoordinate",
        "geometryInfo",
        "value",
        "vectorMath",
        "layerWeight",
        "mixColor",
        "math",
        "invert",
        "bump",
    ];
    const SURFACES: &[&str] = &["emission", "diffuseBsdf", "transparentBsdf", "shaderToRgb"];

    /// A group of `count` nodes linked at random, each to ones before it.
    fn tangle(dice: &mut Dice, count: u32) -> NodeGroup {
        let mut group = NodeGroup {
            id: 1,
            name: "Tangle".into(),
            tree: Tree::Shader,
            inputs: Vec::new(),
            outputs: Vec::new(),
            nodes: Vec::new(),
            links: Vec::new(),
        };
        for id in 1..=count {
            let kind = match (id == count, id + 6 >= count) {
                (true, _) => "materialOutput",
                (_, true) => dice.one(&["mixShader", "mixShader", "addShader"]),
                _ => {
                    if dice.below(4) == 0 {
                        dice.one(SURFACES)
                    } else {
                        dice.one(VALUES)
                    }
                }
            };
            let known = node_tree::node_kind(kind).unwrap();
            let mut node = Node { id, kind: kind.into(), location: [0.0; 2], values: Default::default() };
            for socket in known.inputs {
                let shader = socket.kind == SocketType::Shader;
                if socket.id == "Volume" {
                    continue;
                }
                let fits: Vec<(u32, &str)> = group
                    .nodes
                    .iter()
                    .flat_map(|node| node_tree::node_kind(&node.kind).unwrap().outputs.iter().map(move |out| (node.id, out)))
                    .filter(|(_, out)| (out.kind == SocketType::Shader) == shader)
                    .map(|(id, out)| (id, out.id))
                    .collect();
                if !fits.is_empty() && (shader || dice.below(5) < 3) {
                    // Near ones first, so that what is made is also read.
                    let (from, from_socket) = fits[fits.len() - 1 - dice.below(fits.len()).min(dice.below(fits.len()))];
                    group.links.push(Link { from, from_socket: from_socket.into(), to: id, to_socket: socket.id.into() });
                } else if socket.kind == SocketType::Float && !socket.is_angle() {
                    node.values.insert(socket.id.into(), json!(dice.one(&[0.0, 1.0, 1.0, 0.0, 0.5, 2.0])));
                }
            }
            if kind == "math" {
                node.values.insert("operation".into(), json!(dice.one(&["add", "multiply", "minimum", "greaterThan", "pingpong", "subtract"])));
            }
            group.nodes.push(node);
        }
        group.validate(&[]).unwrap();
        group
    }

    fn node(id: u32, kind: &str, values: serde_json::Value) -> Node {
        Node { id, kind: kind.into(), location: [0.0; 2], values: values.as_object().unwrap().clone().into_iter().collect() }
    }

    fn link(from: u32, from_socket: &str, to: u32, to_socket: &str) -> Link {
        Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() }
    }

    fn by_hand(nodes: Vec<Node>, links: Vec<Link>) -> NodeGroup {
        let group = NodeGroup { id: 1, name: "Shader".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links };
        group.validate(&[]).unwrap();
        group
    }

    /// Every step in turn, whatever is read of it.
    fn all_of_it(draft: &Program, point: &Point, space: &Space) -> Closure {
        let (mut slots, mut closures) = (vec![Val::None; draft.slots], Vec::new());
        for index in 0..draft.steps.len() {
            draft.run(index, point, space, &mut slots, &mut closures, &mut Vec::new(), &mut |closure: &Closure| closure.emission + Vec3::splat(0.25));
        }
        match draft.surface {
            Some(Src::Slot(slot)) => match slots[slot] {
                Val::S(index) => closures[index].clone(),
                _ => Closure::default(),
            },
            _ => Closure::default(),
        }
    }

    #[test]
    fn a_program_gives_what_all_its_nodes_give() {
        let scene = Scene::default();
        let mut dice = Dice(7);
        let mut scratch = Scratch::default();
        let (mut fewer, mut seen) = (0, 0);
        for _ in 0..400 {
            let count = 12 + dice.below(30) as u32;
            let group = tangle(&mut dice, count);
            let (mut draft, names, colours) = Program::drafted(&scene, &group, &mut Pictures::default());
            let steps = draft.steps.len();
            for index in 0..steps {
                let height = match &draft.steps[index] {
                    Step { op: Op::Bump { .. }, inputs, .. } => needs(&draft.steps, &inputs[3], &mut 0),
                    _ => Vec::new(),
                };
                draft.steps[index].height = height;
            }
            let program = Program::drafted(&scene, &group, &mut Pictures::default()).0.settled(&names, &colours);
            // What passes straight through is told by the sheet alone, unless it follows the light.
            let sheet = (!program.follows_light()).then(|| program.sheet());
            fewer += steps - program.steps.len();
            for _ in 0..6 {
                let uv = Vec2::new(dice.below(1000) as f32 / 1000.0, dice.below(1000) as f32 / 1000.0);
                let mut point = Point::at((uv * 2.0 - 1.0).extend(0.3), Vec3::new(0.3, uv.x, 1.0).normalize());
                (point.uv, point.incoming) = (uv, Vec3::new(uv.y, 0.1, 1.0).normalize());
                (point.footprint, point.backfacing) = (0.01, dice.below(2) == 1);
                let expected = all_of_it(&draft, &point, &Space::identity());
                let mut lit = |closure: &Closure| closure.emission + Vec3::splat(0.25);
                let found = program.eval_lit(&point, &Space::identity(), &mut scratch, &mut lit);
                let told = |closure: &Closure| (closure.emission, closure.coverage(), closure.flatten().base);
                let ((light, there, base), (light_2, there_2, base_2)) = (told(&expected), told(&found));
                let reach = 1e-4 * (1.0 + light.abs().max_element());
                let same = light.abs_diff_eq(light_2, reach) && (there - there_2).abs() < 1e-4 && base.abs_diff_eq(base_2, 1e-4);
                assert!(same || !light.is_finite(), "{:?} for {:?} in {group:#?}", told(&found), told(&expected));
                seen += usize::from(light != Vec3::ZERO);
                if let Some(sheet) = &sheet {
                    let covers = sheet.eval(&point, &Space::identity()).coverage();
                    assert!((covers - there).abs() < 1e-4, "{covers} for {there} in {group:#?}");
                    if let Some([front, back]) = sheet.sides() {
                        let side = if point.backfacing { back } else { front };
                        assert!((side - there).abs() < 1e-4, "{side} for {there} in {group:#?}");
                    }
                }
            }
        }
        assert!(fewer > 400 && seen > 400, "{fewer} steps less, {seen} points with light");
    }

    #[test]
    fn a_side_that_is_not_there_is_left_alone_and_leaves_nothing_of_the_last_point() {
        // One half of the plane is a checker, the other a plain colour that stays as it is.
        let group = by_hand(
            vec![
                node(1, "textureCoordinate", json!({})),
                node(2, "separateXyz", json!({})),
                node(3, "math", json!({ "operation": "greaterThan", "Value_001": 0.5 })),
                node(4, "checkerTexture", json!({ "Scale": 8.0 })),
                node(5, "mixColor", json!({ "B": [0.25, 0.5, 0.75, 1.0] })),
                node(6, "emission", json!({})),
                node(7, "materialOutput", json!({})),
            ],
            vec![
                link(1, "UV", 2, "Vector"),
                link(2, "X", 3, "Value"),
                link(3, "Value", 5, "Factor"),
                link(1, "UV", 4, "Vector"),
                link(4, "Color", 5, "A"),
                link(5, "Result", 6, "Color"),
                link(6, "Emission", 7, "Surface"),
            ],
        );
        let program = Program::new(&Scene::default(), &group, &mut Pictures::default());
        let checker = program.steps.iter().position(|step| matches!(step.op, Op::Checker)).unwrap();
        let mut scratch = Scratch::default();
        for (u, looked) in [(0.2, true), (0.7, false), (0.3, true), (0.9, false)] {
            let mut point = Point::at(Vec3::ZERO, Vec3::Z);
            point.uv = Vec2::new(u, 0.4);
            let light = program.eval_lit(&point, &Space::identity(), &mut scratch, &mut super::super::unlit).emission;
            assert_eq!(scratch.ran(checker), looked, "at {u}");
            assert_eq!(light == Vec3::new(0.25, 0.5, 0.75), !looked, "{light} at {u}");
        }
    }
    #[test]
    fn what_is_there_on_one_side_alone_is_known_without_looking() {
        let ink = |share: serde_json::Value| -> NodeGroup {
            by_hand(
                vec![
                    node(1, "geometryInfo", json!({})),
                    node(2, "noiseTexture", json!({})),
                    node(3, "emission", json!({})),
                    node(4, "transparentBsdf", json!({})),
                    node(5, "mixShader", share),
                    node(6, "materialOutput", json!({})),
                ],
                vec![
                    link(2, "Color", 3, "Color"),
                    link(1, "Backfacing", 5, "Fac"),
                    link(3, "Emission", 5, "Shader"),
                    link(4, "BSDF", 5, "Shader_001"),
                    link(5, "Shader", 6, "Surface"),
                ],
            )
        };
        let mut group = ink(json!({}));
        let sides = |group: &NodeGroup| Program::new(&Scene::default(), group, &mut Pictures::default()).sheet().sides();
        // The noise colours the ink and has no say in where it is.
        assert_eq!(sides(&group), Some([1.0, 0.0]));
        group.links[1] = link(2, "Fac", 5, "Fac");
        assert_eq!(sides(&group), None);
        group.links.remove(1);
        group.nodes[4] = node(5, "mixShader", json!({ "Fac": 0.25 }));
        assert_eq!(sides(&group), Some([0.75, 0.75]));
    }
}
