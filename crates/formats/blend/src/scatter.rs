//! The node groups of Geometry Nodes modifiers, of the kind that puts many of one thing in many
//! places: points, what stands on them, and the named values that turn, size and choose it. A
//! group with any other node in it is left out whole.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use kition_scene_model::Id;
use kition_scene_model::glam::Mat4;
use kition_scene_model::node_tree::{self, Link, Node, NodeGroup, NodeKind, Socket, SocketType, Tree};
use kition_scene_model::scene::matrix_euler;
use serde_json::{Value, json};

use crate::file::{File, View};
use crate::{collections, id_name, list};

/// The most nodes read from one group.
const MAX_NODES: usize = 4096;
/// The name of the geometry a group is given and gives here, which it has without saying so.
const GEOMETRY: &str = "Geometry";

/// A group read, with the objects its nodes name by their place among the file's.
#[derive(Debug, Clone)]
pub struct Scatter {
    /// Its ids count from 1 and are given anew when it is placed.
    pub group: NodeGroup,
    /// The Object Info nodes and the object each gets.
    pub objects: Vec<(Id, usize)>,
}

/// What a group's nodes name.
pub struct Objects<'a> {
    pub index_of: &'a HashMap<usize, usize>,
    /// The further objects a mesh of several materials came in as.
    pub parts_of: &'a HashMap<usize, Vec<usize>>,
    pub worlds: &'a [Mat4],
}

struct Reader<'a, 'o> {
    links: Vec<View<'a>>,
    objects: &'o Objects<'o>,
    made: HashMap<usize, Id>,
    /// The Object Info nodes made for one there, by the object each reads.
    infos: HashMap<(usize, usize), Id>,
    out: Scatter,
}

/// The kept value of a socket as the socket here takes it.
fn kept(socket: View<'_>, kind: &Socket) -> Option<Value> {
    let value = socket.follow("default_value")?;
    let one = || value.f32("value").filter(|number| number.is_finite());
    Some(match kind.kind {
        SocketType::Bool => json!(value.int("value")? != 0),
        SocketType::Int => json!(value.int("value")?),
        SocketType::Float => json!(one()?),
        SocketType::String => json!(value.text("value")?),
        SocketType::Vector | SocketType::Rotation => {
            let numbers = value.floats("value").and_then(|values| <[f32; 3]>::try_from(values.get(..3)?).ok());
            let numbers = numbers.or_else(|| Some([one()?; 3]))?;
            if numbers.iter().any(|number| !number.is_finite()) {
                return None;
            }
            json!(if kind.is_angle() || kind.kind == SocketType::Rotation { numbers.map(f32::to_degrees) } else { numbers })
        }
        _ => return None,
    })
}

fn inputs(node: View<'_>) -> impl Iterator<Item = View<'_>> {
    list(node, "inputs", 1024)
}

fn socket<'a>(node: View<'a>, name: &str) -> Option<View<'a>> {
    inputs(node).find(|socket| socket.text("identifier").as_deref() == Some(name))
}

/// Names in the order a list shows them: numbers in them by their size, capitals like small letters.
fn by_name(a: &str, b: &str) -> Ordering {
    fn pieces(name: &str) -> Vec<(u64, String)> {
        let mut out: Vec<(u64, String)> = Vec::new();
        let mut digits = String::new();
        for letter in name.to_lowercase().chars().chain(std::iter::once('\0')) {
            if letter.is_ascii_digit() {
                digits.push(letter);
                continue;
            }
            if !digits.is_empty() {
                out.push((digits.parse().unwrap_or(u64::MAX), String::new()));
                digits.clear();
            }
            out.push((u64::MAX, letter.to_string()));
        }
        out
    }
    pieces(a).cmp(&pieces(b)).then_with(|| a.cmp(b))
}

impl<'a> Reader<'a, '_> {
    fn add(&mut self, kind: &str, from: Option<View<'a>>, values: impl IntoIterator<Item = (&'static str, Value)>) -> Option<Id> {
        if self.out.group.nodes.len() >= MAX_NODES {
            return None;
        }
        let id = Id::try_from(self.out.group.nodes.len() + 1).ok()?;
        let place = from.and_then(|node| node.floats("location")).filter(|at| at.iter().all(|value| value.is_finite()));
        let location = place.and_then(|at| <[f32; 2]>::try_from(at).ok()).unwrap_or_default();
        let values = values.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        self.out.group.nodes.push(Node { id, kind: kind.into(), location, values });
        Some(id)
    }

    fn link(&mut self, (from, from_socket): (Id, &str), (to, to_socket): (Id, &str)) {
        self.out.group.links.push(Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() });
    }

    /// The outputs that link into a socket, in their order, past reroutes.
    fn feeds(&self, node: View<'a>, name: &str) -> Vec<(View<'a>, String)> {
        let into = |node: View<'a>, name: Option<&str>| {
            let of = move |link: &&View<'a>| {
                link.follow("tonode").is_some_and(|to| to.block == node.block)
                    && name.is_none_or(|name| link.follow("tosock").and_then(|to| to.text("identifier")).as_deref() == Some(name))
            };
            let mut links: Vec<&View<'a>> = self.links.iter().filter(of).collect();
            // The topmost of a socket that takes many comes first.
            links.sort_by_key(|link| std::cmp::Reverse(link.int("multi_input_sort_id").unwrap_or(0)));
            links.into_iter().filter_map(|link| Some((link.follow("fromnode")?, link.follow("fromsock")?.text("identifier")?))).collect::<Vec<_>>()
        };
        let mut out = into(node, Some(name));
        for feed in &mut out {
            for _ in 0..1024 {
                if feed.0.text("idname").as_deref() != Some("NodeReroute") {
                    break;
                }
                let Some(next) = into(feed.0, None).into_iter().next() else { break };
                *feed = next;
            }
        }
        out
    }

    /// Links what feeds the sockets of `node` into those of node `id` here, and keeps the values of
    /// the others. `None` when something there has no counterpart.
    fn fill(&mut self, id: Id, kind: &'static NodeKind, node: View<'a>) -> Option<()> {
        for theirs in inputs(node) {
            let Some(name) = theirs.text("identifier") else { continue };
            let feeds = self.feeds(node, &name);
            let Some(ours) = kind.inputs.iter().find(|socket| socket.id == name) else {
                if feeds.is_empty() {
                    continue;
                }
                return None;
            };
            if feeds.is_empty() {
                // What stands in for coordinates or an index is no value to keep.
                if ours.implicit.is_none()
                    && let Some(value) = kept(theirs, ours).filter(|value| *value != ours.default.json())
                    && let Some(own) = self.out.group.node_mut(id)
                {
                    own.values.insert(name.clone(), value);
                }
                continue;
            }
            for (from, output) in feeds {
                let (from, output) = self.output(from, &output)?;
                self.link((from, output), (id, ours.id));
            }
        }
        Some(())
    }

    /// The node here for one there, and the name of its output there.
    fn output(&mut self, node: View<'a>, output: &str) -> Option<(Id, &'static str)> {
        let name = node.text("idname")?;
        if node.int("flag").unwrap_or(0) & 512 != 0 {
            return None;
        }
        let stored = node.follow("storage");
        let field = |field: &str| stored.and_then(|view| view.int(field)).or_else(|| node.int("custom1"));
        if name == "NodeGroupInput" {
            // Only the geometry: what else a modifier is given has no counterpart.
            let first = list(node, "outputs", 1024).next()?;
            return (first.text("identifier").as_deref() == Some(output)).then_some((1, GEOMETRY));
        }
        if name == "GeometryNodeCollectionInfo" {
            let known = self.made.get(&node.block).copied();
            return Some((known.or_else(|| self.collection(node))?, GEOMETRY));
        }
        let (kind, settings): (&'static str, Vec<(&'static str, Value)>) = match name.as_str() {
            "GeometryNodeInstanceOnPoints" => ("instanceOnPoints", Vec::new()),
            "GeometryNodeRealizeInstances" => ("realizeInstances", Vec::new()),
            "GeometryNodeJoinGeometry" => ("joinGeometry", Vec::new()),
            "GeometryNodeGeometryToInstance" => ("geometryToInstance", Vec::new()),
            "GeometryNodeTransform" => ("transform", Vec::new()),
            "GeometryNodeInputIndex" => ("index", Vec::new()),
            "GeometryNodeInputPosition" => ("position", Vec::new()),
            "GeometryNodeInputNormal" => ("normal", Vec::new()),
            "ShaderNodeSeparateXYZ" => ("separateXyz", Vec::new()),
            "ShaderNodeCombineXYZ" => ("combineXyz", Vec::new()),
            "GeometryNodeInputNamedAttribute" => {
                let kind = match field("data_type") {
                    Some(10) => "float",
                    Some(11) => "int",
                    Some(50) => "boolean",
                    Some(47 | 48) => "floatVector",
                    _ => return None,
                };
                ("namedAttribute", vec![("dataType", json!(kind))])
            }
            "GeometryNodeObjectInfo" => {
                let space = if field("transform_space") == Some(1) { "relative" } else { "original" };
                ("objectInfo", vec![("transformSpace", json!(space))])
            }
            _ => return None,
        };
        let spec = node_tree::node_kind(kind)?;
        let output = spec.outputs.iter().find(|socket| socket.id == output)?.id;
        let settings = settings.into_iter().filter(|(id, value)| spec.settings.iter().any(|known| known.id == *id && *value != json!(known.default)));
        let settings: Vec<_> = settings.collect();
        if kind == "objectInfo" {
            return self.object_info(node, spec, &settings, output);
        }
        if let Some(known) = self.made.get(&node.block) {
            return Some((*known, output));
        }
        let id = self.add(kind, Some(node), settings)?;
        self.made.insert(node.block, id);
        self.fill(id, spec, node)?;
        Some((id, output))
    }

    /// An Object Info node. One of an object that came in as several, for its materials, gives the
    /// geometry of all of them.
    fn object_info(
        &mut self,
        node: View<'a>,
        spec: &'static NodeKind,
        settings: &[(&'static str, Value)],
        output: &'static str,
    ) -> Option<(Id, &'static str)> {
        let object = socket(node, "Object")?.follow("default_value")?.target("value")?;
        let index = *self.objects.index_of.get(&object.index)?;
        let others = self.objects.parts_of.get(&index).filter(|_| output == GEOMETRY);
        let mut shapes = Vec::new();
        for part in std::iter::once(index).chain(others.into_iter().flatten().copied()) {
            let known = self.infos.get(&(node.block, part)).copied();
            let id = match known {
                Some(known) => known,
                None => {
                    let id = self.add(spec.id, Some(node), settings.iter().cloned())?;
                    self.infos.insert((node.block, part), id);
                    self.out.objects.push((id, part));
                    self.fill(id, spec, node)?;
                    id
                }
            };
            shapes.push(id);
        }
        if let [alone] = shapes[..] {
            return Some((alone, output));
        }
        if let Some(known) = self.made.get(&node.block) {
            return Some((*known, GEOMETRY));
        }
        let joined = self.add("joinGeometry", None, [])?;
        self.made.insert(node.block, joined);
        for shape in shapes {
            self.link((shape, GEOMETRY), (joined, GEOMETRY));
        }
        Some((joined, GEOMETRY))
    }

    /// An object of the file as geometry: with all its materials, as an instance, at `place` from
    /// where the group's object is.
    fn object(&mut self, index: usize, place: Mat4) -> Option<Id> {
        let parts: Vec<usize> = std::iter::once(index).chain(self.objects.parts_of.get(&index).into_iter().flatten().copied()).collect();
        let still = place == Mat4::IDENTITY;
        let alone = parts.len() == 1 && still;
        let mut shapes = Vec::with_capacity(parts.len());
        for part in parts {
            let id = self.add("objectInfo", None, alone.then_some(("As Instance", json!(true))))?;
            self.out.objects.push((id, part));
            shapes.push(id);
        }
        if alone {
            return shapes.first().copied();
        }
        let joined = self.add("joinGeometry", None, [])?;
        for shape in shapes {
            self.link((shape, GEOMETRY), (joined, GEOMETRY));
        }
        let mut whole = joined;
        if !still {
            let (scale, turn, at) = place.to_scale_rotation_translation();
            let turn = matrix_euler(kition_scene_model::glam::Mat3::from_quat(turn));
            let values = [("Translation", json!(at.to_array())), ("Rotation", json!(turn.to_array())), ("Scale", json!(scale.to_array()))];
            whole = self.add("transform", None, values)?;
            self.link((joined, GEOMETRY), (whole, GEOMETRY));
        }
        Some(whole)
    }

    /// The objects of a collection, each an instance, or with their parts in one.
    fn collection(&mut self, node: View<'a>) -> Option<Id> {
        let flag = |name: &str| socket(node, name).and_then(|socket| socket.follow("default_value")?.int("value")).is_some_and(|value| value != 0);
        let (separate, reset) = (flag("Separate Children"), flag("Reset Children"));
        if ["Collection", "Separate Children", "Reset Children"].iter().any(|name| !self.feeds(node, name).is_empty()) {
            return None;
        }
        let collection = socket(node, "Collection")?.follow("default_value")?.follow("value")?;
        let (file, index_of, worlds) = (node.file, self.objects.index_of, self.objects.worlds);
        let place = |index: usize| if reset && separate { Mat4::IDENTITY } else { worlds.get(index).copied().unwrap_or(Mat4::IDENTITY) };
        // The collection's own objects and each collection in it, by name.
        let mut children: Vec<(String, Vec<usize>)> = Vec::new();
        for item in list(collection, "gobject", crate::MAX_OBJECTS) {
            let Some(object) = item.target("ob") else { continue };
            let Some(index) = index_of.get(&object.index).copied() else { continue };
            children.push((file.view_in("Object", object, 0).map(|object| id_name(&object)).unwrap_or_default(), vec![index]));
        }
        for child in list(collection, "children", 10_000).filter_map(|child| child.follow("collection")) {
            let mut blocks = Vec::new();
            collections::members(child, 0, &mut HashSet::new(), &mut blocks);
            children.push((id_name(&child), blocks.iter().filter_map(|block| index_of.get(block).copied()).collect()));
        }
        children.sort_by(|a, b| by_name(&a.0, &b.0));
        let mut instances = Vec::new();
        if !separate {
            children = vec![(String::new(), children.into_iter().flat_map(|(_, objects)| objects).collect())];
        }
        for (_, objects) in children {
            let single = objects.len() == 1;
            let mut shapes = Vec::with_capacity(objects.len());
            for index in objects {
                shapes.push(self.object(index, place(index))?);
            }
            let instanced = |reader: &Self, id: Id| reader.out.group.node(id).is_some_and(|node| node.kind == "objectInfo");
            match shapes.first().copied().filter(|shape| single && instanced(self, *shape)) {
                Some(shape) => instances.push((shape, GEOMETRY)),
                None => {
                    let joined = self.add("joinGeometry", None, [])?;
                    for shape in shapes {
                        self.link((shape, GEOMETRY), (joined, GEOMETRY));
                    }
                    let instance = self.add("geometryToInstance", None, [])?;
                    self.link((joined, GEOMETRY), (instance, GEOMETRY));
                    instances.push((instance, "Instances"));
                }
            }
        }
        let all = self.add("joinGeometry", Some(node), [])?;
        for (instance, output) in instances {
            self.link((instance, output), (all, GEOMETRY));
        }
        self.made.insert(node.block, all);
        Some(all)
    }
}

/// Reads a Geometry Nodes modifier's node group; `None` when some of it has no counterpart here.
pub fn read(tree: View<'_>, objects: &Objects<'_>) -> Option<Scatter> {
    let ends = || list(tree, "nodes", 10_000).filter(|node| node.text("idname").as_deref() == Some("NodeGroupOutput"));
    let end = ends().find(|node| node.int("flag").unwrap_or(0) & 64 != 0).or_else(|| ends().next())?;
    let group = NodeGroup {
        id: 0,
        name: id_name(&tree),
        tree: Tree::Geometry,
        inputs: Vec::new(),
        outputs: Vec::new(),
        nodes: Vec::new(),
        links: Vec::new(),
    };
    let links = list(tree, "links", 100_000).collect();
    let mut reader = Reader { links, objects, made: HashMap::new(), infos: HashMap::new(), out: Scatter { group, objects: Vec::new() } };
    reader.add("groupInput", None, [])?;
    let out = reader.add("groupOutput", Some(end), [])?;
    let first = inputs(end).next()?.text("identifier")?;
    for (from, output) in reader.feeds(end, &first) {
        let (from, output) = reader.output(from, &output)?;
        reader.link((from, output), (out, GEOMETRY));
    }
    (!reader.out.group.links.is_empty() && reader.out.group.validate(&[]).is_ok()).then_some(reader.out)
}

/// The names the file's geometry nodes read or write values by.
pub fn names_in_nodes(file: &File) -> impl Iterator<Item = String> {
    file.all("bNodeSocketValueString").filter_map(|value| value.text("value")).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_by_the_numbers_in_them() {
        let mut names = vec!["leaf 10", "Leaf 2", "leaf", "bud 3", "leaf 02"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(names, ["bud 3", "leaf", "Leaf 2", "leaf 02", "leaf 10"]);
    }
}
