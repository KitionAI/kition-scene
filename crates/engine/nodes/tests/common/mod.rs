//! Building node groups in tests, and running them on a mesh.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;

use kition_scene_model::modifiers::NodesCall;
use kition_scene_model::{Id, Link, Mesh, Modifier, ModifierKind, Node, NodeGroup, Object, ObjectData, Scene};
use serde_json::Value;

pub const GROUP: Id = 50;
pub const INPUT: Id = 51;
pub const OUTPUT: Id = 52;

/// A node group under construction.
pub struct Tree {
    pub group: NodeGroup,
    next: Id,
}

impl Tree {
    /// A group with only its Group Input and Group Output, not linked.
    pub fn new() -> Self {
        let mut group = NodeGroup::new(GROUP, "Geometry Nodes", INPUT, OUTPUT);
        group.links.clear();
        Self { group, next: 100 }
    }

    /// Another group (for Group nodes): its id, its Group Input and Output at `id + 1` and
    /// `id + 2`, its nodes from `id * 10`.
    pub fn other(id: Id, name: &str) -> Self {
        let mut group = NodeGroup::new(id, name, id + 1, id + 2);
        group.links.clear();
        Self { group, next: id * 10 }
    }

    /// The group's Group Input and Group Output.
    pub fn ends(&self) -> (Id, Id) {
        (self.group.id + 1, self.group.id + 2)
    }

    /// Adds a node of `kind` with `values` (a JSON object of socket and setting values).
    pub fn add(&mut self, kind: &str, values: Value) -> Id {
        let id = self.next;
        self.next += 1;
        let values: BTreeMap<String, Value> = match values {
            Value::Object(map) => map.into_iter().collect(),
            _ => BTreeMap::new(),
        };
        self.group.nodes.push(Node { id, kind: kind.into(), location: [0.0, 0.0], values });
        id
    }

    pub fn link(&mut self, from: Id, from_socket: &str, to: Id, to_socket: &str) {
        self.group.links.push(Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() });
    }

    /// Links `from`'s `socket` to the group's output.
    pub fn output(&mut self, from: Id, socket: &str) {
        self.link(from, socket, OUTPUT, "Geometry");
    }

    /// A scene holding the group and one object (with `mesh`) using it.
    pub fn scene(&self, mesh: Mesh) -> (Scene, Id) {
        let mut scene = Scene::empty();
        scene.node_groups.push(self.group.clone());
        let object = scene.add_object("Object", ObjectData::Mesh(mesh));
        (scene, object)
    }

    /// Runs the group on `mesh`.
    pub fn run(&self, mesh: Mesh) -> Result<Mesh, String> {
        self.run_with(mesh, &BTreeMap::new())
    }

    /// Runs the group on `mesh` with modifier inputs.
    pub fn run_with(&self, mesh: Mesh, inputs: &BTreeMap<String, Value>) -> Result<Mesh, String> {
        let (scene, id) = self.scene(mesh.clone());
        let object: &Object = scene.object(id).unwrap();
        kition_scene_nodes::evaluate(&NodesCall { mesh: &mesh, object, scene: &scene, group: GROUP, inputs, depth: 0 })
    }

    /// Runs the group on `mesh` with `others` in the scene too, at `frame` (the scene's frame
    /// when none), and returns its output geometry as it is.
    pub fn run_in(&self, mesh: Mesh, others: &[NodeGroup], frame: Option<i32>) -> Result<kition_scene_nodes::geometry::Geometry, String> {
        let (mut scene, id) = self.scene(mesh.clone());
        scene.node_groups.extend(others.iter().cloned());
        if let Some(frame) = frame {
            scene.animation.timeline.frame = frame;
        }
        let object: &Object = scene.object(id).unwrap();
        let inputs = BTreeMap::new();
        let call = NodesCall { mesh: &mesh, object, scene: &scene, group: GROUP, inputs: &inputs, depth: 0 };
        let input = kition_scene_nodes::geometry::Geometry::from_mesh(mesh.clone());
        kition_scene_nodes::eval::Evaluator::new(&call, &self.group, input).run()
    }

    /// Runs the group on `mesh` and returns its output geometry as it is (curves, points, and
    /// instances not turned into a mesh).
    pub fn run_geometry(&self, mesh: Mesh) -> Result<kition_scene_nodes::geometry::Geometry, String> {
        let (scene, id) = self.scene(mesh.clone());
        let object: &Object = scene.object(id).unwrap();
        let inputs = BTreeMap::new();
        let call = NodesCall { mesh: &mesh, object, scene: &scene, group: GROUP, inputs: &inputs, depth: 0 };
        let input = kition_scene_nodes::geometry::Geometry::from_mesh(mesh.clone());
        kition_scene_nodes::eval::Evaluator::new(&call, &self.group, input).run()
    }
}

/// A Geometry Nodes modifier using the test group.
pub fn modifier() -> Modifier {
    Modifier {
        key: None,
        name: "GeometryNodes".into(),
        enabled: true,
        kind: ModifierKind::GeometryNodes { group: Some(GROUP), inputs: BTreeMap::new() },
    }
}

/// Setting words as the recorded reference files spell them, and as the kit spells them: the
/// recordings write some words with underscores, the kit writes every setting word in camelCase.
const RECORDED_WORDS: &[(&str, &str)] = &[
    ("float_vector", "floatVector"),
    ("multiply_add", "multiplyAdd"),
    ("greater_than", "greaterThan"),
    ("greater_equal", "greaterEqual"),
    ("less_than", "lessThan"),
    ("less_equal", "lessEqual"),
    ("not_equal", "notEqual"),
    ("axis_angle", "axisAngle"),
    ("single_axis", "singleAxis"),
    ("shortest_diagonal", "shortestDiagonal"),
    ("longest_diagonal", "longestDiagonal"),
    ("fixed_alternate", "fixedAlternate"),
    ("non_zero", "nonZero"),
    ("even_odd", "evenOdd"),
];

/// A recorded reference file as the kit reads it: the file stays as it was recorded, and the
/// node groups it holds (every `nodes[].values`) are converted here to the kit's setting words and
/// to the kit's angles (the recordings write angle inputs in radians, the scene stores degrees).
/// Nothing else in the file (the recorded results) is touched.
pub fn recorded(text: &str) -> Value {
    let mut value: Value = serde_json::from_str(text).expect("a recorded reference is JSON");
    to_kit_words(&mut value);
    value
}

fn to_kit_words(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Array(nodes)) = map.get_mut("nodes") {
                for node in nodes.iter_mut() {
                    if let Ok(mut parsed) = serde_json::from_value::<Node>(node.clone())
                        && !parsed.values.is_empty()
                    {
                        kition_scene_model::node_tree::angles_to_degrees(&mut parsed);
                        node["values"] = serde_json::to_value(&parsed.values).expect("node values are JSON");
                    }
                    if let Some(Value::Object(values)) = node.get_mut("values") {
                        for setting in values.values_mut() {
                            let word = setting.as_str().and_then(|word| RECORDED_WORDS.iter().find(|(old, _)| *old == word));
                            if let Some((_, new)) = word {
                                *setting = Value::String((*new).to_owned());
                            }
                        }
                    }
                }
            }
            map.values_mut().for_each(to_kit_words);
        }
        Value::Array(items) => items.iter_mut().for_each(to_kit_words),
        _ => {}
    }
}

/// An angle in degrees, the scene's unit, given in radians: the exact degrees of a recorded case.
pub fn degrees(radians: f64) -> f64 {
    radians.to_degrees()
}

/// XYZ Euler angles in degrees, given in radians.
pub fn euler_degrees(radians: [f64; 3]) -> [f64; 3] {
    radians.map(f64::to_degrees)
}
