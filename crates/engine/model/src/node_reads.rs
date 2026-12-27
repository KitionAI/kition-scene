//! What a Geometry Nodes modifier reads of the scene: the groups and nodes that lead to its output,
//! the objects its Object Info nodes get, and whether the frame counts. A node nothing leads on
//! from is not run, and what its sockets name is no part of the result.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use crate::node_tree::{self, GroupSocket, Link, Node, NodeGroup, SocketType};
use crate::scene::Id;

/// What a node group run by a modifier reads, beside the modifier's mesh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeReads {
    /// The groups that are run: the modifier's, and those of the Group nodes met.
    pub groups: BTreeSet<Id>,
    /// The objects Object Info nodes read.
    pub objects: BTreeSet<Id>,
    /// Whether the frame counts: Scene Time or a simulation zone is met.
    pub timed: bool,
}

/// A group with its nodes and links by node.
struct Graph<'a> {
    group: &'a NodeGroup,
    nodes: HashMap<Id, &'a Node>,
    /// The links into each node, in the group's order.
    into: HashMap<Id, Vec<&'a Link>>,
    /// Each zone's input node by its output node.
    zones: HashMap<Id, Id>,
}

impl<'a> Graph<'a> {
    fn of(group: &'a NodeGroup) -> Self {
        let mut into: HashMap<Id, Vec<&Link>> = HashMap::new();
        for link in &group.links {
            into.entry(link.to).or_default().push(link);
        }
        let inputs = group.nodes.iter().filter(|node| node_tree::zone_output_kind(&node.kind).is_some());
        let zones = inputs.filter_map(|node| Some((node_tree::paired_output(node)?, node.id))).collect();
        Self { group, nodes: group.nodes.iter().map(|node| (node.id, node)).collect(), into, zones }
    }

    /// The nodes run for `ends`, those included.
    fn run(&self, ends: impl IntoIterator<Item = Id>) -> BTreeSet<Id> {
        let mut met = BTreeSet::new();
        let mut left: Vec<Id> = ends.into_iter().collect();
        while let Some(at) = left.pop() {
            if met.insert(at) {
                left.extend(self.into.get(&at).into_iter().flatten().map(|link| link.from));
                left.extend(self.zones.get(&at));
            }
        }
        met
    }

    /// The link a socket takes its value from.
    fn link(&self, node: Id, socket: &str) -> Option<&'a Link> {
        self.into.get(&node)?.iter().find(|link| link.to_socket == socket).copied()
    }
}

/// The object input `socket` of `group`.
fn object_input<'a>(group: &'a NodeGroup, socket: &str) -> Option<&'a GroupSocket> {
    group.inputs.iter().find(|input| input.name == socket && input.kind == SocketType::Object)
}

fn object_id(value: &Value) -> Option<Id> {
    value.as_u64().and_then(|id| Id::try_from(id).ok())
}

/// What the group `group` of `groups` reads when a modifier runs it with `inputs`. An object that a
/// Switch may give counts, whichever way the switch is.
pub fn modifier_reads(groups: &[NodeGroup], group: Id, inputs: &BTreeMap<String, Value>) -> NodeReads {
    let mut out = NodeReads::default();
    let mut graphs: HashMap<Id, Graph<'_>> = HashMap::new();
    // The Group nodes that run each group, by the group they are in.
    let mut callers: HashMap<Id, Vec<(Id, Id)>> = HashMap::new();
    // The object sockets still to be followed.
    let mut wanted: Vec<(Id, Id, String)> = Vec::new();
    let mut left = vec![group];
    while let Some(id) = left.pop() {
        if graphs.contains_key(&id) {
            continue;
        }
        let Some(found) = groups.iter().find(|group| group.id == id) else { continue };
        out.groups.insert(id);
        let graph = Graph::of(found);
        for at in graph.run(found.nodes.iter().filter(|node| node.kind == "groupOutput").map(|node| node.id)) {
            let Some(node) = graph.nodes.get(&at) else { continue };
            match node.kind.as_str() {
                "sceneTime" | "simulationInput" | "simulationOutput" => out.timed = true,
                "objectInfo" => wanted.push((id, at, "Object".into())),
                _ => {}
            }
            if let Some(inner) = node_tree::used_group(node) {
                callers.entry(inner).or_default().push((id, at));
                left.push(inner);
            }
        }
        graphs.insert(id, graph);
    }
    let mut followed: BTreeSet<(Id, Id, String)> = BTreeSet::new();
    while let Some(at) = wanted.pop() {
        if !followed.insert(at.clone()) {
            continue;
        }
        let (id, node, socket) = at;
        let Some(graph) = graphs.get(&id) else { continue };
        let Some(link) = graph.link(node, &socket) else {
            let Some(node) = graph.nodes.get(&node) else { continue };
            let own = node.values.get(&socket);
            // A Group node that names nothing takes the group's default.
            let default = || {
                let inner = graphs.get(&node_tree::used_group(node)?)?;
                object_input(inner.group, &socket).map(|input| &input.default)
            };
            out.objects.extend(own.or_else(default).and_then(object_id));
            continue;
        };
        let Some(from) = graph.nodes.get(&link.from) else { continue };
        match from.kind.as_str() {
            "groupInput" => {
                let Some(input) = object_input(graph.group, &link.from_socket) else { continue };
                if id == group {
                    out.objects.extend(object_id(inputs.get(&input.name).unwrap_or(&input.default)));
                }
                let callers = callers.get(&id).into_iter().flatten();
                wanted.extend(callers.map(|(outer, node)| (*outer, *node, input.name.clone())));
            }
            "switch" => wanted.extend(["False", "True"].map(|side| (id, link.from, side.to_owned()))),
            // Nothing else gives an object.
            _ => {}
        }
    }
    out
}

/// Whether the frame counts for what goes into `node` of `group`: Scene Time or a simulation zone
/// leads to it, in this group or in one it runs. `outer`: whether the group's own inputs depend on it.
pub fn inputs_timed(groups: &[NodeGroup], group: &NodeGroup, node: Id, outer: bool) -> bool {
    let graph = Graph::of(group);
    let sources = graph.into.get(&node).into_iter().flatten().map(|link| link.from);
    graph.run(sources).iter().filter_map(|at| graph.nodes.get(at)).any(|node| match node.kind.as_str() {
        "sceneTime" | "simulationInput" | "simulationOutput" => true,
        "groupInput" => outer,
        _ => node_tree::used_group(node).is_some_and(|inner| modifier_reads(groups, inner, &BTreeMap::new()).timed),
    })
}
