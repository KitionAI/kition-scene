//! What waits while bytes the scene names are not here: a mesh or groomed hair that reads as empty,
//! an image that reads as no picture ([`Absent`]; the host's store does not have them, or has not
//! handed them over yet).
//!
//! A command that would take the empty reading for the content (edit it, copy it, work something
//! out from it, draw it) is refused before it changes anything, with a sentence naming what is not
//! there; one that leaves the geometry alone (a rename, a move, a delete) runs. Asked in one place
//! ([`crate::commands::execute`]), for a person and an agent alike. What a command reads is what
//! [`crate::rests`] says it rests on, and what the objects' modifiers read; with nothing absent
//! nothing is worked out.

use std::collections::BTreeSet;

use kition_scene_kdm::read::Absent;
use kition_scene_model::modifiers::ModifierKind;
use kition_scene_model::node_tree::{SocketType, groups_used};
use kition_scene_model::{Id, Object, Property, Scene};
use serde_json::Value;

use crate::rests::{self, On};
use crate::{Mode, SceneDocument, commands, params};

/// How a person or an agent gets what is not there.
const HOW: &str = "Ask for a copy of the scene made with Send a copy: it carries them.";
/// How many of them a refusal names.
const NAMED: usize = 3;

/// What a command reads.
#[derive(Clone, Default)]
struct Reads {
    meshes: BTreeSet<Id>,
    hair: BTreeSet<Id>,
    images: BTreeSet<String>,
    materials: BTreeSet<Id>,
    /// The objects and node groups followed already.
    followed: BTreeSet<Id>,
}

fn id_of(value: &Value) -> Option<Id> {
    value.as_u64().and_then(|id| Id::try_from(id).ok())
}

impl Reads {
    /// `id`'s own mesh and hair.
    fn whole(&mut self, id: Id) {
        self.meshes.insert(id);
        self.hair.insert(id);
    }

    /// `id`'s mesh through its modifiers (the ones `only` lists by index, else every enabled one),
    /// with what they read: another object's surface, an image, a node group's objects.
    fn surface(&mut self, scene: &Scene, id: Id, only: Option<&BTreeSet<usize>>) {
        let mut queue = vec![(id, only)];
        while let Some((id, only)) = queue.pop() {
            let Ok(object) = scene.object(id) else { continue };
            self.meshes.insert(id);
            // The first object may be read again whole after a part of its stack.
            if only.is_none() && !self.followed.insert(id) {
                continue;
            }
            let read = object.modifiers.iter().enumerate().filter(|(at, modifier)| only.map_or(modifier.enabled, |only| only.contains(at)));
            for (_, modifier) in read {
                match &modifier.kind {
                    ModifierKind::Displace { image, .. } => self.images.extend(image.clone()),
                    ModifierKind::GeometryNodes { group: Some(group), inputs } => {
                        queue.extend(self.group(scene, *group).into_iter().map(|id| (id, None)));
                        let sockets = scene.node_group(*group).into_iter().flat_map(|group| &group.inputs);
                        for socket in sockets {
                            let Some(id) = inputs.get(&socket.name).and_then(id_of) else { continue };
                            match socket.kind {
                                SocketType::Object => queue.push((id, None)),
                                SocketType::Material => {
                                    self.materials.insert(id);
                                }
                                _ => {}
                            }
                        }
                    }
                    kind => queue.extend(kind.object().map(|id| (id, None))),
                }
            }
        }
    }

    /// The images a node group and the groups it uses read, their materials, and the objects.
    fn group(&mut self, scene: &Scene, id: Id) -> Vec<Id> {
        let mut objects = Vec::new();
        let mut queue = vec![id];
        while let Some(id) = queue.pop() {
            if !self.followed.insert(id) {
                continue;
            }
            let Some(group) = scene.node_group(id) else { continue };
            queue.extend(groups_used(group));
            for node in &group.nodes {
                if matches!(node.kind.as_str(), "image" | "imageTexture") {
                    self.images.extend(node.values.get("Image").and_then(Value::as_str).map(str::to_owned));
                }
                objects.extend(node.values.get("Object").and_then(id_of));
                self.materials.extend(node.values.get("Material").and_then(id_of));
            }
        }
        objects
    }

    /// What drawing `object` reads: its surface, its hair, and what its particles show; its
    /// materials' images too with `look`.
    fn drawn(&mut self, scene: &Scene, object: &Object, look: bool) {
        self.surface(scene, object.id, None);
        self.hair.insert(object.id);
        self.materials.extend(object.material);
        for system in &object.particles {
            self.materials.extend(system.material);
            if let Some(shown) = system.instance_object {
                self.surface(scene, shown, None);
                self.materials.extend(scene.object(shown).ok().and_then(|shown| shown.material));
            }
        }
        if look {
            for id in std::mem::take(&mut self.materials) {
                let Ok(material) = scene.material(id) else { continue };
                self.images.extend(material.images().cloned());
                if let Some(shader) = material.shader {
                    self.group(scene, shader);
                }
            }
        }
    }

    /// What the exchange file `format` of `ids` (every visible object, when `None`) reads.
    fn exported(&mut self, scene: &Scene, ids: Option<&[Id]>, format: &str) {
        let look = matches!(format, "glb" | "gltf" | "fbx" | "usdz");
        // Named, a hidden object goes into an FBX or USD file; the others leave its mesh out.
        let whole = format == "fbx" || format.starts_with("usd");
        let written = |object: &&Object| ids.map_or(!object.hidden, |ids| ids.contains(&object.id) && (whole || !object.hidden));
        for object in scene.objects.iter().filter(written) {
            self.drawn(scene, object, look);
        }
    }

    /// What `command` on one modifier reads beside what it rests on; `false` when that is all it
    /// reads. It finds the modifier as the command does, by name or index; when there is none, the
    /// command refuses by itself.
    fn one_modifier(&mut self, doc: &SceneDocument, command: &str, params: &Value) -> bool {
        let Ok((id, index)) = commands::find_modifier(doc, params) else { return false };
        if command == "modifier.apply" {
            let Ok(object) = doc.scene.object(id) else { return false };
            let steps: BTreeSet<usize> = commands::applied(object, index).map(|(slot, _)| slot).collect();
            self.surface(&doc.scene, id, Some(&steps));
            return false;
        }
        true
    }

    /// What `command` reads to change the scene: the fields it rests on that are geometry.
    fn change(&mut self, doc: &SceneDocument, command: &str, params: &Value) {
        if leaves(doc, command, params) {
            return;
        }
        let scene = &doc.scene;
        // They rest on nothing of the mesh, and write it.
        const WRITE_ONLY: [&str; 6] =
            ["uv.clear", "sculpt.maskClear", "sculpt.faceSetsClear", "sculpt.showAllFaces", "sculpt.dyntopo", "sculpt.faceSetVisibility"];
        if WRITE_ONLY.contains(&command) {
            let editor = doc.rests_editor();
            let named = ["objects", "object"].into_iter().find_map(|key| params::objects(scene, params, key).ok().flatten());
            let session = editor.edited.or(editor.sculpt).map(|id| vec![id]);
            let picked = if command == "uv.clear" { editor.selected.to_vec() } else { editor.active.into_iter().collect() };
            self.meshes.extend(named.or(session).unwrap_or(picked));
            return;
        }
        // Every one but `modifier.add` works on a modifier there is.
        if command.strip_prefix("modifier.").is_some_and(|does| does != "add") && !self.one_modifier(doc, command, params) {
            return;
        }
        for (on, need) in rests::rests(scene, doc.rests_editor(), command, params).unwrap_or_default() {
            let On::Id(id) = on else { continue };
            let Some(fields) = &need.fields else {
                // A stroke by screen points rests on everything that could be in front of the
                // sculpted mesh; what is not here is not seen there either.
                if !command.starts_with("sculpt.") {
                    self.whole(id);
                }
                continue;
            };
            let has = |name: &str| fields.contains(name);
            if has("mesh") || has("~topology") {
                self.meshes.insert(id);
            }
            if has("hair") || (command.starts_with("particle") && fields.iter().any(|field| field.starts_with("particles"))) {
                self.hair.insert(id);
            }
            // The multires commands read the stack to find their modifier, not what it makes.
            if (has("mesh") || has("data")) && !command.starts_with("multires.") {
                if has("modifiers") {
                    self.surface(scene, id, None);
                } else {
                    let only: BTreeSet<usize> =
                        fields.iter().filter_map(|field| field.strip_prefix("modifiers.")?.split('.').next()?.parse().ok()).collect();
                    if !only.is_empty() {
                        self.surface(scene, id, Some(&only));
                    }
                }
            }
        }
    }

    /// What of it is not here, for a person to read: `the mesh of "Body"`, `the image "wood.png"`.
    fn absent(&self, scene: &Scene, absent: &Absent) -> Vec<String> {
        let name = |id: Id| scene.object(id).map(|object| object.name.clone()).unwrap_or_default();
        let of = |what: &'static str, read: &BTreeSet<Id>, absent: &BTreeSet<Id>| {
            read.intersection(absent).map(|id| format!("the {what} of \"{}\"", name(*id))).collect::<Vec<_>>()
        };
        let mut out = of("mesh", &self.meshes, &absent.meshes);
        out.extend(of("hair", &self.hair, &absent.hair));
        out.extend(self.images.intersection(&absent.images).map(|hash| match scene.image(hash) {
            Some(image) => format!("the image \"{}\"", image.name),
            None => "an image".to_owned(),
        }));
        out
    }
}

/// What the picture drawn at `frames` (`None`: the scene as it stands) lacks at the first of them
/// that lacks something: what the objects shown there read, and with `look` the world's image and
/// the compositing group's. An object is shown as the render finds it at that frame, by keys,
/// strips and drivers alike.
fn pictured(scene: &Scene, absent: &Absent, frames: &[Option<f32>], look: bool) -> Vec<String> {
    let mut around = Reads::default();
    if look {
        around.images.extend(scene.world.image.clone());
        if let Some(group) = scene.render.active_compositor() {
            around.group(scene, group);
        }
    }
    let lacks = |object: &&Object| {
        let mut reads = Reads::default();
        reads.drawn(scene, object, look);
        !reads.absent(scene, absent).is_empty()
    };
    let lacking: BTreeSet<Id> = scene.objects.iter().filter(lacks).map(|object| object.id).collect();
    // With none of them ever shown or hidden by the animation, one frame answers for all.
    let blinks = !lacking.is_empty() && scene.animated_paths().iter().any(|(_, property, ..)| *property == Property::Hidden);
    for frame in frames.iter().take(if blinks { frames.len() } else { 1 }) {
        let posed = frame.filter(|_| blinks).map(|frame| scene.at_frame(frame));
        let mut reads = around.clone();
        for object in posed.as_ref().unwrap_or(scene).objects.iter().filter(|object| !object.hidden && lacking.contains(&object.id)) {
            reads.drawn(scene, object, look);
        }
        let missing = reads.absent(scene, absent);
        if !missing.is_empty() {
            return missing;
        }
    }
    Vec::new()
}

/// The frames a picture command draws and whether it draws materials; `None` for the others.
fn picture(doc: &SceneDocument, command: &str, params: &Value) -> Option<(Vec<Option<f32>>, bool)> {
    let still = || vec![params::number(params, "frame").ok().flatten().filter(|frame| frame.is_finite())];
    let range = || crate::commands_anim::frames_drawn(doc, params).into_iter().map(|frame| Some(frame as f32)).collect();
    match (command, params.get("format").and_then(Value::as_str)) {
        (crate::render::RENDER, _) => {
            let (frames, look) = crate::render::frames_drawn(doc, params).unwrap_or_default();
            Some((frames.into_iter().map(|frame| Some(frame as f32)).collect(), look))
        }
        ("render.image" | "render.trace.start", _) | ("file.export", Some("png")) => Some((still(), true)),
        ("render.animation", _) | ("file.export", Some("mp4")) => Some((range(), true)),
        ("compositor.preview", _) => Some((vec![None], true)),
        ("compositor.pickMatte", _) => Some((vec![None], false)),
        _ => None,
    }
}

/// Whether `command` ends the mode the editor is in. That reads nothing, whatever is not here.
fn leaves(doc: &SceneDocument, command: &str, params: &Value) -> bool {
    let session = &doc.session;
    let off = |on: bool| !params::boolean(params, "on").ok().flatten().unwrap_or(!on);
    match command {
        "mode.sculpt" => off(session.sculpt.is_some()),
        "mode.particleEdit" => off(session.particle_edit.is_some()),
        "mode.weightPaint" => {
            let named = params.get("object").filter(|value| !value.is_null()).and_then(|value| params::resolve(&doc.scene, value).ok());
            off(session.paint.as_ref().is_some_and(|paint| named.is_none_or(|named| named == paint.object)))
        }
        "mode.toggle" => matches!(session.mode, Mode::Edit(_)),
        "mode.set" => params.get("mode").and_then(Value::as_str) == Some("object"),
        // Bones, a curve's points and a text's characters are in the scene itself.
        "mode.armature" | "mode.pose" | "mode.shape" => true,
        _ => false,
    }
}

/// `not-allowed` naming what is not here, `None` when all of it is.
fn refusal(missing: &[String], drawing: bool) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let mut list = missing.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    if missing.len() > NAMED {
        list.push_str(&format!(" and {} more", missing.len() - NAMED));
    }
    let (are, them, empty) = if missing.len() == 1 { ("is", "it", "an empty one") } else { ("are", "them", "empty ones") };
    let then = if drawing { format!("the picture or file would be made without {them}") } else { format!("this would work on {empty}") };
    Some(format!(
        "not-allowed: {list} {are} not on this computer (the scene names {them}, and the bytes are missing or have not come yet), so {then}. {HOW}"
    ))
}

/// Refuses `command` when it reads what the scene names and this session has no bytes for.
pub fn refuse(doc: &SceneDocument, command: &str, params: &Value) -> Result<(), String> {
    let absent = doc.absent();
    // Undo and redo put back what the KDM state keeps, by reference.
    if absent.is_empty() || matches!(command, "edit.undo" | "edit.redo") {
        return Ok(());
    }
    let scene = &doc.scene;
    if let Some((frames, look)) = picture(doc, command, params) {
        return refusal(&pictured(scene, absent, &frames, look), true).map_or(Ok(()), Err);
    }
    let mut reads = Reads::default();
    match command {
        "file.export" => {
            let mut ids = params::objects(scene, params, "ids").ok().flatten();
            if let Some(ids) = ids.as_mut()
                && params.get("includeChildren").and_then(Value::as_bool) == Some(true)
            {
                *ids = commands::with_descendants(scene, ids);
            }
            reads.exported(scene, ids.as_deref(), params.get("format").and_then(Value::as_str).unwrap_or_default());
        }
        "physics.bake" => {
            for object in scene.simulated_objects() {
                reads.surface(scene, object.id, None);
                reads.hair.insert(object.id);
            }
        }
        _ => reads.change(doc, command, params),
    }
    refusal(&reads.absent(scene, absent), command == "file.export").map_or(Ok(()), Err)
}

/// Refuses an operation on `object`'s mesh, begun by hand, when the mesh is not here.
pub fn refuse_mesh(doc: &SceneDocument, object: Id) -> Result<(), String> {
    let mut reads = Reads::default();
    reads.meshes.insert(object);
    refusal(&reads.absent(&doc.scene, doc.absent()), false).map_or(Ok(()), Err)
}

/// Whether `after` holds a mesh or hair for an object whose own is not here: a change made without
/// a command's rule must not be written over the one the scene names.
pub fn overwritten(absent: &Absent, stored: &Scene, after: &Scene) -> Option<String> {
    let differ = |id: &Id, of: fn(&Object, &Object) -> bool| match (stored.object(*id), after.object(*id)) {
        (Ok(old), Ok(new)) => of(old, new),
        _ => false,
    };
    let mut reads = Reads::default();
    reads.meshes.extend(absent.meshes.iter().filter(|id| differ(id, |old, new| old.mesh() != new.mesh())));
    reads.hair.extend(absent.hair.iter().filter(|id| differ(id, |_, new| new.particles.iter().any(|system| !system.groomed.is_empty()))));
    refusal(&reads.absent(after, absent), false)
}
