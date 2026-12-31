//! Reads `.blend` files into a Kition scene: objects
//! (with their hierarchy, transforms, visibility, and keyframes), meshes, curves, texts,
//! materials (the Principled BSDF's values when the material uses one), cameras, lights,
//! empties, and the modifiers Kition Scene has.
//!
//! The reader follows the file's own structure catalogue (SDNA) for every field it reads, so
//! layouts are looked up by name. Files are 64-bit little-endian, plain or zstd-compressed, in
//! the classic or the newer (large block header) container. Everything is bounds-checked;
//! damaged files are refused with a typed error.
#![forbid(unsafe_code)]

mod action;
mod anim;
mod collections;
mod curves;
mod file;
mod mesh;
mod normals;
mod rig;
mod scatter;
mod shape;
mod strands;
mod surface;

use std::collections::HashMap;

use kition_scene_exchange::{Imported, ImportedObject};
use kition_scene_model::color::{Look, ViewTransform};
use kition_scene_model::glam::{Mat3, Mat4, Quat, Vec3};
use kition_scene_model::modifiers::{ModifierKind, ScrewAxis};
use kition_scene_model::node_tree::NodeGroup;
use kition_scene_model::scene::matrix_euler;
use kition_scene_model::{
    Camera, Id, Image, Light, LightKind, Modifier, ObjectData, RenderSettings, Scene, SceneError, SharedMesh, Timeline, Unseen, World,
};

pub use file::File;
use file::{View, invalid};

/// What a `.blend` file holds, ready to be placed into a scene.
#[derive(Debug, Clone)]
pub struct BlendScene {
    pub imported: Imported,
    /// Each object's modifiers (by index into `imported.objects`).
    pub modifiers: Vec<Vec<Modifier>>,
    /// Hair systems with their own material slots.
    pub coats: Vec<strands::Coat>,
    /// Hidden objects (by index into `imported.objects`).
    pub hidden: Vec<usize>,
    /// Modifiers whose operand is another imported object: (object, modifier, operand).
    pub booleans: Vec<(usize, usize, usize)>,
    /// The node groups of Geometry Nodes modifiers, and the modifiers that run them: (object,
    /// modifier, group).
    pub scatters: Vec<scatter::Scatter>,
    pub scattered: Vec<(usize, usize, usize)>,
    /// Objects with a colour of their own.
    pub colors: Vec<(usize, [f32; 4])>,
    /// Objects that cast no shadow, or that some light does not find.
    pub shown: Vec<(usize, bool, Unseen)>,
    /// The scene camera, as an object index.
    pub camera: Option<usize>,
    pub world: Option<World>,
    /// The shader group that gives the world's light, and the images it needs.
    pub sky: Option<(NodeGroup, Vec<Image>)>,
    pub render: Option<RenderSettings>,
    /// The frames the file plays, their rate, and the frame it was saved at.
    pub timeline: Option<Timeline>,
}

/// The largest number of objects read.
const MAX_OBJECTS: usize = 100_000;

fn list<'a>(owner: View<'a>, field: &str, limit: usize) -> impl Iterator<Item = View<'a>> {
    let first = owner.nested(field).and_then(|list| list.follow("first"));
    std::iter::successors(first, |view| view.follow("next")).take(limit)
}

/// Reads a `.blend` file.
pub fn read(bytes: &[u8]) -> Result<BlendScene, SceneError> {
    read_scene(bytes, None)
}

/// Also import the named, single-slot bone action onto the matching armature's
/// muted track. The saved pose stays visible until the track is enabled.
/// Control curves are local transforms, without evaluation of rig constraints.
pub fn read_with_action(bytes: &[u8], name: &str) -> Result<BlendScene, SceneError> {
    read_scene(bytes, Some(name))
}

fn read_scene(bytes: &[u8], action: Option<&str>) -> Result<BlendScene, SceneError> {
    let file = File::parse(bytes)?;
    let object_blocks: Vec<usize> = file
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| &block.code == b"OB\0\0")
        .filter(|(_, block)| file.view_in("Object", block, 0).and_then(|object| object.nested("id")).is_some_and(|id| id.pointer("lib") == 0))
        .map(|(index, _)| index)
        .take(MAX_OBJECTS)
        .collect();
    let index_of: HashMap<usize, usize> = object_blocks.iter().enumerate().map(|(index, block)| (*block, index)).collect();
    let mut imported = Imported::default();
    let mut material_index: HashMap<usize, usize> = HashMap::new();
    let mut materials = Vec::new();
    let mut coats = strands::Coats::default();
    let mut additional: Vec<(ImportedObject, Option<Sides>)> = Vec::new();
    let mut modifiers = Vec::new();
    let scene = file.blocks.iter().find(|block| &block.code == b"SC\0\0").and_then(|block| file.view_in("Scene", block, 0));
    let shown = scene.and_then(collections::shown);
    let mut booleans = Vec::new();
    // Each Geometry Nodes modifier with the block of its group.
    let mut grouped: Vec<(usize, usize, usize)> = Vec::new();
    let mut colors: Vec<(usize, [f32; 4])> = Vec::new();
    let mut hidden = Vec::new();
    let mut shown_to: Vec<(usize, bool, Unseen)> = Vec::new();
    let fps = frame_rate(&file);
    let read_by_nodes = mesh::names_in_nodes(&file);
    let mut meshes: HashMap<usize, Vec<(usize, SharedMesh)>> = HashMap::new();
    let mut strands_of: HashMap<(usize, bool), SharedMesh> = HashMap::new();
    for (index, block) in object_blocks.iter().enumerate() {
        let Some(block) = file.blocks.get(*block) else { continue };
        let object = file.view_in("Object", block, 0).ok_or_else(|| invalid("the file's objects have no layout"))?;
        let name = id_name(&object);
        // Objects of one mesh share it.
        let mut parts = match (object.int("type"), object.follow("data")) {
            (Some(1), Some(data)) => match meshes.get(&data.block) {
                Some(known) => known.clone(),
                None => {
                    let read = mesh::read(&file, &data, &read_by_nodes).map_err(|error| invalid(format!("{name}: {error}")))?;
                    let read: Vec<(usize, SharedMesh)> = read.into_iter().map(|(slot, mesh)| (slot, mesh.into())).collect();
                    meshes.entry(data.block).or_insert(read).clone()
                }
            },
            (Some(27), Some(data)) => {
                let hair = material_slot(&file, &object, 0).is_some_and(surface::for_hair);
                match strands_of.get(&(data.block, hair)) {
                    Some(known) => vec![(0, known.clone())],
                    None => {
                        let read = curves::read(&file, &data, &read_by_nodes, hair).map_err(|error| invalid(format!("{name}: {error}")))?;
                        vec![(0, strands_of.entry((data.block, hair)).or_insert(read.into()).clone())]
                    }
                }
            }
            _ => Vec::new(),
        }
        .into_iter();
        let (slot, mut data) = match parts.next() {
            Some((slot, mesh)) => (slot, ObjectData::mesh(mesh)),
            None => (0, object_data(&file, &object).map_err(|error| invalid(format!("{name}: {error}")))?),
        };
        let mut material_for = |slot| {
            let material = material_slot(&file, &object, slot)?;
            let next = materials.len();
            Some(*material_index.entry(material.block).or_insert_with(|| {
                materials.push(material);
                next
            }))
        };
        let material = material_for(slot);
        if let ObjectData::Mesh(mesh) = &mut data {
            coats.read(object, index, mesh, &mut material_for)?;
        }
        let mut slots: Vec<(usize, SharedMesh)> = match &data {
            ObjectData::Mesh(mesh) => vec![(slot, mesh.clone())],
            _ => Vec::new(),
        };
        for (slot, part) in parts {
            if object_blocks.len() + additional.len() >= MAX_OBJECTS {
                return Err(invalid("too many mesh parts"));
            }
            slots.push((slot, part.clone()));
            additional.push((part_of(index, format!("{name} · {}", slot + 1), part, material_for(slot)), None));
        }
        let (location, rotation, scale) = transform(&object);
        let parent = object.target("parent").and_then(|block| index_of.get(&block.index)).copied().filter(|parent| *parent != index);
        let parent_inverse = if parent.is_some() { matrix(&object, "parentinv").unwrap_or(Mat4::IDENTITY) } else { Mat4::IDENTITY };
        let (mut list, operands, linings, trees) = read_modifiers(&file, &object, &index_of);
        grouped.extend(trees.into_iter().map(|(slot, tree)| (index, slot, tree)));
        let color = object.floats("color").or_else(|| object.floats("col")).and_then(|color| <[f32; 4]>::try_from(color).ok());
        colors.extend(color.filter(|color| *color != [1.0; 4] && color.iter().all(|value| value.is_finite())).map(|color| (index, color)));
        // A thickness whose inside or edge wears another of the object's materials: those sides
        // are objects of their own.
        if let Some(lining) = linings {
            let last = object.int("totcol").and_then(|count| usize::try_from(count).ok()).unwrap_or(1).saturating_sub(1);
            for (slot, part) in slots {
                let worn = |offset: i64| usize::try_from(slot as i64 + offset).unwrap_or(0).min(last);
                let (inside, edge) = (worn(lining.inside), worn(lining.edge));
                for other in [inside, edge].into_iter().take(if inside == edge { 1 } else { 2 }).filter(|other| *other != slot) {
                    if object_blocks.len() + additional.len() >= MAX_OBJECTS {
                        return Err(invalid("too many mesh parts"));
                    }
                    let sides = Sides { modifier: lining.modifier, outer: false, inner: other == inside, rim: lining.rim && other == edge };
                    let twin = part_of(index, format!("{name} · {} {}", slot + 1, other + 1), part.clone(), material_for(other));
                    additional.push((twin, Some(sides)));
                }
            }
            Sides { modifier: lining.modifier, outer: true, inner: lining.inside == 0, rim: lining.rim && lining.edge == 0 }.keep(&mut list);
        }
        for (slot, operand) in operands {
            booleans.push((index, slot, operand));
        }
        // The scene has one visibility flag. Exclude viewport and render helpers, and what only
        // stands in the file for something else to use.
        if object.int("restrictflag").unwrap_or(0) & 5 != 0 || shown.as_ref().is_some_and(|shown| !shown.contains(&block.index)) {
            hidden.push(index);
        }
        // How it takes part in pictures.
        let flags = object.int("restrictflag").unwrap_or(0);
        let unseen = Unseen { by_camera: flags & 8 != 0, by_diffuse: flags & 16 != 0, by_glossy: flags & 32 != 0, by_transmission: flags & 64 != 0 };
        // A lamp has the say of its own light.
        let lamp = object.follow("data").filter(|_| object.int("type") == Some(10));
        let casts = flags & 256 == 0 && lamp.and_then(|lamp| lamp.int("mode")).is_none_or(|mode| mode & 1 != 0);
        if !casts || !unseen.is_none() {
            shown_to.push((index, casts, unseen));
        }
        modifiers.push(list);
        imported.animation.extend(anim::read(&file, &object, index, fps));
        imported.objects.push(ImportedObject { name, data, location, rotation, scale, parent, parent_inverse, material });
    }
    // Keep original object indices stable. A material part inherits the source object's
    // transform (including animation) and uses the same modifier stack in that space.
    let original_links = booleans.len();
    let mut hidden_parts = Vec::new();
    for (part, sides) in additional {
        let Some(parent) = part.parent else { continue };
        let index = imported.objects.len();
        if hidden.binary_search(&parent).is_ok() {
            hidden_parts.push(index);
        }
        let mut list = modifiers.get(parent).cloned().unwrap_or_default();
        if let Some(sides) = sides {
            sides.keep(&mut list);
        }
        modifiers.push(list);
        let like_parent = shown_to.iter().find(|(object, _, _)| *object == parent).copied();
        shown_to.extend(like_parent.map(|(_, casts, unseen)| (index, casts, unseen)));
        like(&mut grouped, &mut colors, parent, index);
        // Source links are in object order. Only copy this parent's links.
        let links = booleans.get(..original_links).unwrap_or_default();
        let first = links.partition_point(|(source, _, _)| *source < parent);
        let last = links.partition_point(|(source, _, _)| *source <= parent);
        for offset in first..last {
            if let Some(&(_, slot, operand)) = booleans.get(offset) {
                booleans.push((index, slot, operand));
            }
        }
        imported.objects.push(part);
    }
    hidden.extend(hidden_parts);
    // What an empty that stands for a collection shows, there. The copies share their meshes.
    let mut parts_of: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, part) in imported.objects.iter().enumerate().skip(object_blocks.len()) {
        if let Some(parent) = part.parent {
            parts_of.entry(parent).or_default().push(index);
        }
    }
    let groups = collections::Collections::new(&file, &index_of, &imported.objects);
    let (mut scatters, mut scattered) = (Vec::new(), Vec::new());
    let mut read_groups: HashMap<usize, Option<usize>> = HashMap::new();
    let mut unread_groups = Vec::new();
    for (_, _, tree) in &grouped {
        read_groups.entry(*tree).or_insert_with(|| {
            let tree = file.blocks.get(*tree).and_then(|block| file.view_in("bNodeTree", block, 0))?;
            let objects = scatter::Objects { index_of: &index_of, parts_of: &parts_of, worlds: groups.worlds() };
            let Some(read) = scatter::read(tree, &objects) else {
                unread_groups.push(id_name(&tree));
                return None;
            };
            scatters.push(read);
            Some(scatters.len() - 1)
        });
    }
    let mut copies = Vec::new();
    for (index, block) in object_blocks.iter().enumerate() {
        let Some(object) = file.blocks.get(*block).and_then(|block| file.view_in("Object", block, 0)) else { continue };
        if hidden.contains(&index) {
            continue;
        }
        copies.extend(groups.copies(object, index, MAX_OBJECTS.saturating_sub(imported.objects.len() + copies.len())));
    }
    let links = booleans.clone();
    for copy in copies {
        let sources = std::iter::once(copy.of).chain(parts_of.get(&copy.of).into_iter().flatten().copied());
        for source in sources {
            let Some(original) = imported.objects.get(source).filter(|object| collections::shows(&object.data)) else { continue };
            let index = imported.objects.len();
            let twin = ImportedObject {
                name: original.name.clone(),
                data: original.data.clone(),
                location: Vec3::ZERO,
                rotation: Vec3::ZERO,
                scale: Vec3::ONE,
                parent: Some(copy.at),
                parent_inverse: copy.offset,
                material: original.material,
            };
            imported.objects.push(twin);
            modifiers.push(modifiers.get(source).cloned().unwrap_or_default());
            let like_source = shown_to.iter().find(|(object, _, _)| *object == source).copied();
            shown_to.extend(like_source.map(|(_, casts, unseen)| (index, casts, unseen)));
            like(&mut grouped, &mut colors, source, index);
            booleans.extend(links.iter().filter(|(user, _, _)| *user == source).map(|(_, slot, operand)| (index, *slot, *operand)));
        }
    }
    scattered.extend(grouped.iter().filter_map(|(object, slot, tree)| Some((*object, *slot, (*read_groups.get(tree)?)?))));
    // Object-space fields can be baked only when the texture belongs to
    // one surface. Do not imprint the first mesh on other users of a material.
    let mut surfaces = HashMap::new();
    for object in &imported.objects {
        if let Some(slot) = object.material {
            let mesh = match &object.data {
                ObjectData::Mesh(mesh) => Some(&**mesh),
                _ => None,
            };
            surfaces.entry(slot).and_modify(|owner| *owner = None).or_insert(mesh);
        }
    }
    for coat in &coats.items {
        if let Some(slot) = coat.material {
            surfaces.insert(slot, None);
        }
    }
    let mut images = surface::Images::beside(mesh::further_uvs(&file));
    for (slot, material) in materials.into_iter().enumerate() {
        let (material, shader) = images.material(material, surfaces.get(&slot).copied().flatten());
        imported.shaders.extend(shader.map(|shader| (imported.materials.len(), shader)));
        imported.materials.push(material);
    }
    let in_shaders = imported.shaders.iter().flat_map(|(_, shader)| shader.images());
    let used: std::collections::HashSet<&str> = imported.materials.iter().flat_map(|m| m.images()).map(String::as_str).chain(in_shaders).collect();
    imported.images = images.values.iter().filter(|image| used.contains(image.hash.as_str())).cloned().collect();
    for &(index, slot, operand) in &booleans {
        if matches!(modifiers.get(index).and_then(|list| list.get(slot)).map(|m| &m.kind), Some(ModifierKind::Armature { .. }))
            && matches!(imported.objects.get(operand).map(|object| &object.data), Some(ObjectData::Armature(_)))
        {
            imported.deforms.push((index, operand));
        }
    }
    // The scene: its camera, world, and picture size.
    let mut camera = None;
    let mut world = None;
    let mut sky = None;
    let mut render = None;
    let mut timeline = None;
    if let Some(scene) = scene {
        camera = scene.target("camera").and_then(|block| index_of.get(&block.index)).copied();
        if let Some(data) = scene.follow("world") {
            world = surface::world(data);
            sky = images.sky(data);
            // The nodes have the strength in them.
            if let Some(world) = world.as_mut().filter(|_| sky.is_some()) {
                world.strength = 1.0;
            }
        }
        if let Some(settings) = scene.nested("r") {
            timeline = frames(&settings, fps);
            let percent = settings.number("size").filter(|value| *value > 0.0).unwrap_or(100.0) / 100.0;
            if let (Some(width), Some(height)) = (settings.number("xsch"), settings.number("ysch")) {
                let width = (width * percent).round().clamp(1.0, 8192.0) as u32;
                let height = (height * percent).round().clamp(1.0, 8192.0) as u32;
                let filter_scale = settings.f32("gauss").filter(|s| s.is_finite()).unwrap_or(0.).clamp(0., 4.);
                let mut output = RenderSettings { width, height, filter_scale, ..RenderSettings::default() };
                output.ambient_occlusion.enabled = !unshaded(&file, &scene, &settings);
                if let Some(view) = scene.nested("view_settings") {
                    let shown = match view.text("view_transform").as_deref() {
                        Some("AgX") => ViewTransform::Agx,
                        Some("Khronos PBR Neutral") => ViewTransform::KhronosPbrNeutral,
                        Some("Raw") => ViewTransform::Raw,
                        _ => ViewTransform::Standard,
                    };
                    output.color_management.view = shown;
                    // The looks of AgX are named after it, and those of the others all alike.
                    let look = view.text("look").and_then(|look| match shown {
                        ViewTransform::Agx => look_named(look.strip_prefix("AgX - ")?),
                        _ => look_named(&look),
                    });
                    output.color_management.look = look.unwrap_or_default();
                    output.color_management.exposure = view.f32("exposure").filter(|value| value.is_finite()).unwrap_or(0.).clamp(-10., 10.);
                }
                render = Some(output);
            }
        }
    }
    imported.left_out = images.left_out;
    unread_groups.into_iter().for_each(|name| imported.left_out.group(name));
    if let Some(name) = action {
        let clip = action::read(&file, name, &imported.objects, &object_blocks, fps)?;
        imported.clips.push(clip);
    }
    Ok(BlendScene {
        imported,
        coats: coats.items,
        modifiers,
        hidden,
        booleans,
        scatters,
        scattered,
        colors,
        shown: shown_to,
        camera,
        world,
        sky,
        render,
        timeline,
    })
}

/// Gives object `to` the node groups and the colour of object `from`.
fn like(grouped: &mut Vec<(usize, usize, usize)>, colors: &mut Vec<(usize, [f32; 4])>, from: usize, to: usize) {
    let same: Vec<_> = grouped.iter().filter(|(object, _, _)| *object == from).map(|(_, slot, tree)| (to, *slot, *tree)).collect();
    grouped.extend(same);
    let same = colors.iter().find(|(object, _)| *object == from).map(|(_, color)| (to, *color));
    colors.extend(same);
}

/// Whether a scene is one that is drawn fast, with its rays off: corners get as much of the world's
/// light there as open places do.
fn unshaded(file: &File, scene: &View<'_>, settings: &View<'_>) -> bool {
    const RAYS: i64 = 1 << 14;
    let fast = file.version >= 402 && settings.text("engine").is_some_and(|engine| engine.starts_with("BLENDER_EEVEE"));
    fast && scene.nested("eevee").and_then(|eevee| eevee.int("flag")).is_some_and(|flags| flags & RAYS == 0)
}

/// The scene's frame rate (24 when the file has none).
fn frame_rate(file: &File) -> f32 {
    let Some(scene) = file.blocks.iter().find(|block| &block.code == b"SC\0\0").and_then(|block| file.view_in("Scene", block, 0)) else {
        return 24.0;
    };
    let Some(settings) = scene.nested("r") else { return 24.0 };
    let fps = settings.f32("frs_sec").unwrap_or(24.0) / settings.f32("frs_sec_base").filter(|base| *base > 0.0).unwrap_or(1.0);
    if fps.is_finite() && fps > 0.0 { fps } else { 24.0 }
}

/// The frames the scene plays and the one it is at.
fn frames(settings: &View<'_>, fps: f32) -> Option<Timeline> {
    let limit = kition_scene_model::animation::MAX_FRAME;
    let at = |field: &str| settings.int(field).map(|frame| frame.clamp(i64::from(-limit), i64::from(limit)) as i32);
    let (start, end, frame) = (at("sfra")?, at("efra")?, at("cfra")?);
    Some(Timeline { start, end: end.max(start.saturating_add(1)).min(limit), fps: fps.min(1000.0), frame })
}

/// Reads a `.blend` file as objects to place (without modifiers; see [`place`]).
pub fn import(bytes: &[u8]) -> Result<Imported, SceneError> {
    read(bytes).map(|file| file.imported)
}

/// Adds a read file's objects to `scene` with their modifiers (a boolean's operand becomes the
/// placed object) and visibility, and makes the file's camera the scene camera when the scene
/// has none. A scene with nothing in it also takes the file's world, picture settings and
/// frames, so that what moves stands where the file left it. Returns the new top-level object ids.
pub fn place(scene: &mut Scene, file: BlendScene) -> Result<Vec<Id>, SceneError> {
    let before = scene.objects.len();
    let first_material = scene.materials.len();
    // The keys land on the scene's frames, and the objects where its current frame has them.
    let still = scene.animation.channels.is_empty() && scene.animation.actions.is_empty();
    let timeline = file.timeline.filter(|_| before == 0 && still);
    if let Some(timeline) = timeline {
        scene.animation.timeline = timeline;
    }
    let top = kition_scene_exchange::place(scene, file.imported)?;
    if let Some(timeline) = timeline {
        scene.animation.timeline = timeline;
    }
    for coat in file.coats {
        let mut system = coat.system;
        system.material = coat.material.and_then(|slot| scene.materials.get(first_material.checked_add(slot)?)).map(|m| m.id);
        if let Some(object) = scene.objects.get_mut(before.saturating_add(coat.object)) {
            system.name = kition_scene_model::particles::unique_name(object, &system.name);
            object.particles.push(system);
        }
    }
    if before == 0 {
        if let Some(world) = file.world {
            scene.world = world;
        }
        if let Some((mut group, images)) = file.sky {
            for image in images {
                scene.add_image(image);
            }
            group.renumber(|| scene.take_id());
            group.name = kition_scene_model::scene::unique_name(&group.name, |name| scene.node_groups.iter().any(|group| group.name == name));
            group.validate(&scene.node_groups)?;
            scene.world.surface = Some(group.id);
            scene.node_groups.push(group);
        }
        if let Some(render) = file.render {
            scene.render = render;
        }
    }
    let placed: Vec<Id> = scene.objects.iter().skip(before).map(|object| object.id).collect();
    for (index, list) in file.modifiers.into_iter().enumerate() {
        let Some(id) = placed.get(index) else { continue };
        if let Ok(object) = scene.object_mut(*id)
            && object.mesh().is_some()
        {
            object.modifiers = list;
        }
    }
    for (index, slot, operand) in file.booleans {
        let (Some(id), Some(other)) = (placed.get(index), placed.get(operand)) else { continue };
        if let Some(modifier) = scene.object_mut(*id).ok().and_then(|object| object.modifiers.get_mut(slot))
            && let ModifierKind::Boolean { object, .. } | ModifierKind::Armature { object, .. } = &mut modifier.kind
        {
            *object = Some(*other);
        }
    }
    let mut groups = Vec::with_capacity(file.scatters.len());
    for scatter::Scatter { mut group, objects } in file.scatters {
        for (node, object) in objects {
            if let (Some(node), Some(object)) = (group.node_mut(node), placed.get(object)) {
                node.values.insert("Object".into(), serde_json::json!(object));
            }
        }
        group.renumber(|| scene.take_id());
        group.name = kition_scene_model::scene::unique_name(&group.name, |name| scene.node_groups.iter().any(|group| group.name == name));
        group.validate(&scene.node_groups)?;
        groups.push(group.id);
        scene.node_groups.push(group);
    }
    for (index, slot, group) in file.scattered {
        let modifier = placed.get(index).and_then(|id| scene.object_mut(*id).ok()?.modifiers.get_mut(slot));
        if let Some(ModifierKind::GeometryNodes { group: run, .. }) = modifier.map(|modifier| &mut modifier.kind) {
            *run = groups.get(group).copied();
        }
    }
    for (index, color) in file.colors {
        if let Some(id) = placed.get(index) {
            scene.object_mut(*id)?.color = color;
        }
    }
    for (index, casts_shadow, unseen) in file.shown {
        if let Some(id) = placed.get(index) {
            let object = scene.object_mut(*id)?;
            (object.casts_shadow, object.unseen) = (casts_shadow, unseen);
        }
    }
    for index in file.hidden {
        if let Some(object) = placed.get(index).and_then(|id| scene.objects.iter_mut().find(|object| object.id == *id)) {
            object.hidden = true;
        }
    }
    if scene.camera.is_none() {
        scene.camera = file
            .camera
            .and_then(|index| placed.get(index).copied())
            .filter(|id| matches!(scene.object(*id).map(|object| &object.data), Ok(ObjectData::Camera(_))));
    }
    Ok(top)
}

fn id_name(view: &View<'_>) -> String {
    let name = view.nested("id").and_then(|id| id.text("name")).unwrap_or_default();
    let name = name.get(2..).unwrap_or_default().to_string();
    if name.is_empty() { "Object".into() } else { name }
}

fn matrix(view: &View<'_>, field: &str) -> Option<Mat4> {
    let values = view.floats(field)?;
    let array: [f32; 16] = values.try_into().ok()?;
    let matrix = Mat4::from_cols_array(&array);
    matrix.is_finite().then_some(matrix)
}

fn vector(view: &View<'_>, field: &str, default: Vec3) -> Vec3 {
    view.floats(field).and_then(|values| <[f32; 3]>::try_from(values).ok()).map(Vec3::from).filter(|value| value.is_finite()).unwrap_or(default)
}

/// Location, XYZ Euler rotation, and scale, whatever rotation mode the object uses.
fn transform(object: &View<'_>) -> (Vec3, Vec3, Vec3) {
    let location = vector(object, "loc", Vec3::ZERO);
    let scale = vector(object, "size", Vec3::ONE);
    let euler = vector(object, "rot", Vec3::ZERO);
    let rotation = match object.int("rotmode").unwrap_or(1) {
        0 => {
            let values = object.floats("quat").unwrap_or_default();
            match values.as_slice() {
                [w, x, y, z] => {
                    let quat = Quat::from_xyzw(*x, *y, *z, *w);
                    if quat.length_squared() > 1e-12 && quat.is_finite() { matrix_euler(Mat3::from_quat(quat.normalize())) } else { Vec3::ZERO }
                }
                _ => Vec3::ZERO,
            }
        }
        -1 => {
            let axis = vector(object, "rotAxis", Vec3::Y);
            let angle = object.f32("rotAngle").unwrap_or(0.0);
            if axis.length_squared() > 1e-12 && angle.is_finite() { matrix_euler(Mat3::from_axis_angle(axis.normalize(), angle)) } else { Vec3::ZERO }
        }
        mode @ 2..=6 => matrix_euler(ordered_rotation(euler, mode)),
        _ => kition_scene_model::scene::degrees(euler),
    };
    (location, rotation, scale)
}

/// In each order the first letter acts first.
fn ordered_rotation(angles: Vec3, mode: i64) -> Mat3 {
    let (x, y, z) = (Mat3::from_rotation_x(angles.x), Mat3::from_rotation_y(angles.y), Mat3::from_rotation_z(angles.z));
    match mode {
        2 => y * z * x,
        3 => z * x * y,
        4 => x * z * y,
        5 => y * x * z,
        6 => x * y * z,
        _ => z * y * x,
    }
}

/// The look the file calls this.
fn look_named(name: &str) -> Option<Look> {
    Some(match name {
        "Punchy" => Look::Punchy,
        "Greyscale" => Look::Greyscale,
        "Very High Contrast" => Look::VeryHighContrast,
        "High Contrast" => Look::HighContrast,
        "Medium High Contrast" => Look::MediumHighContrast,
        "Medium Low Contrast" => Look::MediumLowContrast,
        "Low Contrast" => Look::LowContrast,
        "Very Low Contrast" => Look::VeryLowContrast,
        _ => return None,
    })
}

fn object_data(file: &File, object: &View<'_>) -> Result<ObjectData, SceneError> {
    let kind = object.int("type").unwrap_or(0);
    let data = object.follow("data");
    Ok(match (kind, data) {
        (25, Some(data)) if data.info.name == "bArmature" => ObjectData::Armature(rig::read(*object, data)?),
        (2, Some(curve)) => shape::read_curve(file, &curve)?,
        (4, Some(curve)) => shape::read_text(file, &curve)?,
        (10, Some(lamp)) => ObjectData::Light(read_light(&lamp)),
        (11, Some(camera)) => ObjectData::Camera(read_camera(&camera)),
        _ => ObjectData::Empty { size: object.f32("empty_drawsize").filter(|size| size.is_finite() && *size > 0.0).unwrap_or(1.0) },
    })
}

fn read_light(lamp: &View<'_>) -> Light {
    let kind = match lamp.int("type").unwrap_or(0) {
        1 => LightKind::Sun,
        2 => LightKind::Spot,
        4 => LightKind::Area,
        _ => LightKind::Point,
    };
    let mut light = Light::new(kind);
    if let (Some(r), Some(g), Some(b)) = (lamp.f32("r"), lamp.f32("g"), lamp.f32("b"))
        && r.is_finite()
        && g.is_finite()
        && b.is_finite()
    {
        light.color = Vec3::new(r, g, b);
    }
    // Where both fields are present, energy is a converted value. Use the
    // authored wattage, including a deliberately switched-off source.
    let finite = |name| lamp.f32(name).filter(|v| v.is_finite());
    if let Some(watts) = finite("energy_new").or_else(|| finite("energy")) {
        let power = watts.max(0.0) * finite("exposure").unwrap_or(0.).exp2();
        light.power = if power.is_finite() { power } else { watts.max(0.) };
    }
    let radius = if kind == LightKind::Area { lamp.f32("area_size") } else { lamp.f32("radius") };
    if let Some(radius) = radius.filter(|radius| radius.is_finite()) {
        light.radius = radius.max(0.0);
    }
    // A rectangle and an ellipse have two sides.
    if kind == LightKind::Area && matches!(lamp.int("area_shape"), Some(1 | 5)) {
        light.height = finite("area_sizey").map(|side| side.max(0.0));
    }
    if kind == LightKind::Sun {
        light.angle = finite("sun_angle").map_or(0.0, |angle| angle.to_degrees().clamp(0.0, 180.0));
    }
    light.round = kind == LightKind::Area && matches!(lamp.int("area_shape"), Some(4 | 5));
    light.soft_falloff = matches!(kind, LightKind::Point | LightKind::Spot) && lamp.int("mode").unwrap_or(0) & (1 << 21) != 0;
    if let Some(blend) = finite("spotblend") {
        light.spot_blend = blend.clamp(0.0, 1.0);
    }
    if let Some(spot) = lamp.f32("spotsize").filter(|spot| spot.is_finite() && *spot > 0.0) {
        light.spot_size = spot.to_degrees();
    }
    light
}

fn read_camera(camera: &View<'_>) -> Camera {
    let mut out = Camera::default();
    let positive = |value: Option<f32>| value.filter(|value| value.is_finite() && *value > 0.0);
    // A .blend states the lens and the sensor in millimetres; the scene keeps metres.
    if let Some(lens) = positive(camera.f32("lens")) {
        out.lens = lens / 1000.0;
    }
    if let Some(sensor) = positive(camera.f32("sensor_x")) {
        out.sensor = sensor / 1000.0;
    }
    if let Some(height) = positive(camera.f32("sensor_y")) {
        out.sensor_height = height / 1000.0;
    }
    out.sensor_fit = match camera.int("sensor_fit") {
        Some(1) => kition_scene_model::scene::SensorFit::Horizontal,
        Some(2) => kition_scene_model::scene::SensorFit::Vertical,
        _ => kition_scene_model::scene::SensorFit::Auto,
    };
    if let Some(start) = positive(camera.f32("clipsta")) {
        out.clip_start = start;
    }
    if let Some(end) = positive(camera.f32("clipend")) {
        out.clip_end = end.max(out.clip_start * 2.0);
    }
    out.orthographic = camera.int("type") == Some(1);
    if let Some(scale) = positive(camera.f32("ortho_scale")) {
        out.ortho_scale = scale;
    }
    if let Some(dof) = camera.nested("dof") {
        out.dof.enabled = dof.int("flag").unwrap_or(0) & 1 != 0;
        out.dof.f_stop = positive(dof.f32("aperture_fstop")).unwrap_or(out.dof.f_stop);
        out.dof.focus_distance = positive(dof.f32("focus_distance")).unwrap_or(out.dof.focus_distance);
        out.dof.ratio = positive(dof.f32("aperture_ratio")).unwrap_or(1.0);
        out.dof.rotation = dof.f32("aperture_rotation").filter(|turn| turn.is_finite()).map_or(0.0, f32::to_degrees);
        out.dof.blades =
            dof.int("aperture_blades").and_then(|blades| u32::try_from(blades).ok()).unwrap_or(0).min(kition_scene_model::scene::MAX_BLADES);
    }
    out
}

/// Object-linked slots override the material on the mesh, curve, or text.
fn material_slot<'a>(file: &'a File, object: &View<'a>, slot: usize) -> Option<View<'a>> {
    let resolve = |owner: &View<'a>| {
        let table = owner.target("mat")?;
        let start = slot.checked_mul(8)?;
        let bytes = file.bytes(table).get(start..start.checked_add(8)?)?;
        let block = file.block(u64::from_le_bytes(bytes.try_into().ok()?), table.index)?;
        file.view_in("Material", block, 0)
    };
    if object.target("matbits").and_then(|table| file.bytes(table).get(slot)).is_some_and(|bit| *bit != 0)
        && let Some(material) = resolve(object)
    {
        return Some(material);
    }
    resolve(&object.follow("data")?)
}

/// A thickness that wears other materials: which modifier it is, and how many slots on from the
/// surface's own material those of its inside and its edge are.
#[derive(Debug, Clone, Copy)]
struct Lining {
    modifier: usize,
    inside: i64,
    edge: i64,
    /// Whether it has a rim at all.
    rim: bool,
}

/// The sides of a thickness one object is made of.
#[derive(Debug, Clone, Copy)]
struct Sides {
    modifier: usize,
    outer: bool,
    inner: bool,
    rim: bool,
}

impl Sides {
    fn keep(self, list: &mut [Modifier]) {
        if let Some(ModifierKind::Solidify { rim, outer, inner, .. }) = list.get_mut(self.modifier).map(|modifier| &mut modifier.kind) {
            (*rim, *outer, *inner) = (self.rim, self.outer, self.inner);
        }
    }
}

/// A further object of the one at `index`, where it is, for faces of another material.
fn part_of(index: usize, name: String, mesh: SharedMesh, material: Option<usize>) -> ImportedObject {
    ImportedObject {
        name,
        data: ObjectData::mesh(mesh),
        location: Vec3::ZERO,
        rotation: Vec3::ZERO,
        scale: Vec3::ONE,
        parent: Some(index),
        parent_inverse: Mat4::IDENTITY,
        material,
    }
}

/// An object's modifiers Kition Scene knows, in order; their operands as object indices; how a
/// thickness is lined; and the blocks of the node groups of Geometry Nodes modifiers.
type Modifiers = (Vec<Modifier>, Vec<(usize, usize)>, Option<Lining>, Vec<(usize, usize)>);

fn read_modifiers(file: &File, object: &View<'_>, index_of: &HashMap<usize, usize>) -> Modifiers {
    let mut out = Vec::new();
    let mut trees = Vec::new();
    let mut operands = Vec::new();
    let mut lining = None;
    let mut next = object.nested("modifiers").and_then(|list| list.target("first"));
    let mut guard = 0;
    while let Some(block) = next {
        guard += 1;
        if guard > 1000 {
            break;
        }
        let kind_name = file.struct_of(block).to_string();
        let Some(view) = file.view_in(&kind_name, block, 0) else { break };
        let header = view.nested("modifier");
        next = header.and_then(|header| header.target("next"));
        let name = header.and_then(|header| header.text("name")).unwrap_or_default();
        // Shown in the viewport: the first mode bit.
        let enabled = header.and_then(|header| header.int("mode")).is_none_or(|mode| mode & 1 != 0);
        let number = |field: &str| view.f32(field).filter(|value| value.is_finite());
        let int = |field: &str| view.int(field);
        if kind_name == "SolidifyModifierData" && enabled && lining.is_none() {
            let (inside, edge) = (int("mat_ofs").unwrap_or(0), int("mat_ofs_rim").unwrap_or(0));
            lining = (inside != 0 || edge != 0).then_some(Lining { modifier: out.len(), inside, edge, rim: int("flag").unwrap_or(1) & 1 != 0 });
        }
        let kind = match kind_name.as_str() {
            "MirrorModifierData" => {
                let flag = int("flag").unwrap_or(8);
                Some(ModifierKind::Mirror {
                    axes: [flag & 8 != 0, flag & 16 != 0, flag & 32 != 0],
                    merge: flag & 128 == 0,
                    merge_threshold: number("tolerance").unwrap_or(0.001),
                })
            }
            "ArrayModifierData" => {
                let offset_type = int("offset_type").unwrap_or(2);
                let relative = if offset_type & 2 != 0 { vector(&view, "scale", Vec3::X) } else { Vec3::ZERO };
                let constant = if offset_type & 1 != 0 { vector(&view, "offset", Vec3::ZERO) } else { Vec3::ZERO };
                let count = int("count").unwrap_or(2).clamp(1, 1000) as u32;
                Some(ModifierKind::Array { count, relative_offset: relative, constant_offset: constant, merge: int("flags").unwrap_or(0) & 1 != 0 })
            }
            "SubsurfModifierData" => Some(ModifierKind::Subdivision { levels: int("levels").unwrap_or(1).clamp(0, 6) as u32 }),
            "SolidifyModifierData" => {
                let flags = int("flag").unwrap_or(1);
                // Turned inside out, the shell is the one grown the other way: the two walls
                // change places, and with them what faces out.
                let side = if flags & 32 != 0 { -1.0 } else { 1.0 };
                Some(ModifierKind::Solidify {
                    thickness: side * number("offset").unwrap_or(0.01),
                    offset: side * number("offset_fac").unwrap_or(-1.0),
                    rim: flags & 1 != 0,
                    outer: true,
                    inner: true,
                })
            }
            "TriangulateModifierData" => Some(ModifierKind::Triangulate),
            "WeldModifierData" => Some(ModifierKind::Weld { distance: number("merge_dist").unwrap_or(0.001) }),
            "SmoothModifierData" | "CorrectiveSmoothModifierData" => {
                let corrective = kind_name == "CorrectiveSmoothModifierData";
                let flags = int("flag").unwrap_or(0);
                let preserve_volume = corrective && flags & 2 == 0;
                let factor = number(if corrective { "lambda" } else { "fac" }).unwrap_or(0.5);
                // A separate bind mesh, length weights, boundary pins and scaled detail
                // cannot be represented by a rest-mesh correction.
                if corrective
                    && (int("smooth_type").unwrap_or(0) != 0
                        || flags & 4 != 0
                        || (preserve_volume
                            && (int("rest_source").unwrap_or(0) != 0 || number("scale").unwrap_or(1.0) != 1.0 || !(0.0..=1.0).contains(&factor))))
                {
                    continue;
                }
                Some(ModifierKind::Smooth {
                    factor,
                    iterations: int("repeat").unwrap_or(if corrective { 5 } else { 1 }).clamp(0, 100) as u32,
                    preserve_volume,
                    vertex_group: view.text("defgrp_name").filter(|name| !name.is_empty()),
                    invert_vertex_group: flags & 1 != 0,
                })
            }
            "BevelModifierData" => {
                // Limited by angle (limit bit 8), else every edge.
                let angle = if int("lim_flags").unwrap_or(8) & 8 != 0 { number("bevel_angle").map_or(30.0, f32::to_degrees) } else { 0.0 };
                Some(ModifierKind::Bevel {
                    width: number("value").unwrap_or(0.1),
                    segments: int("res").unwrap_or(1).clamp(1, 64) as u32,
                    angle_limit: angle,
                })
            }
            "ArmatureModifierData" => {
                let Some(operand) = view.target("object").and_then(|block| index_of.get(&block.index)) else { continue };
                let flags = int("deformflag").unwrap_or(1);
                let group = view.text("defgrp_name").filter(|name| !name.is_empty());
                operands.push((out.len(), *operand));
                Some(ModifierKind::Armature {
                    object: None,
                    preserve_volume: flags & 4 != 0,
                    deform: kition_scene_model::ArmatureDeform {
                        vertex_groups: flags & 1 != 0,
                        envelopes: flags & 2 != 0,
                        vertex_group: group,
                        invert_vertex_group: flags & 16 != 0,
                        multi_modifier: int("multi").unwrap_or(0) != 0,
                    },
                })
            }
            "BooleanModifierData" => {
                let operation = match int("operation").unwrap_or(2) {
                    0 => kition_scene_model::csg::Operation::Intersect,
                    1 => kition_scene_model::csg::Operation::Union,
                    _ => kition_scene_model::csg::Operation::Difference,
                };
                if let Some(operand) = view.target("object").and_then(|block| index_of.get(&block.index)) {
                    operands.push((out.len(), *operand));
                }
                Some(ModifierKind::Boolean { operation, object: None })
            }
            "NodesModifierData" => {
                let Some(tree) = view.target("node_group") else { continue };
                trees.push((out.len(), tree.index));
                Some(ModifierKind::GeometryNodes { group: None, inputs: Default::default() })
            }
            "ScrewModifierData" => Some(ModifierKind::Screw {
                steps: int("steps").unwrap_or(16).clamp(1, 1000) as u32,
                angle: number("angle").map_or(360.0, f32::to_degrees),
                screw_offset: number("screw_ofs").unwrap_or(0.0),
                axis: match int("axis").unwrap_or(2) {
                    0 => ScrewAxis::X,
                    1 => ScrewAxis::Y,
                    _ => ScrewAxis::Z,
                },
            }),
            other => kition_scene_model::modifiers_reshape::from_blend(other, &|field, index| view.number_at(field, index)),
        };
        let Some(kind) = kind else { continue };
        if kind.check().is_err() {
            if operands.last().is_some_and(|(slot, _)| *slot == out.len()) {
                operands.pop();
            }
            continue;
        }
        let mut modifier = Modifier::new(kind);
        if !name.is_empty() {
            modifier.name = name;
        }
        modifier.enabled = enabled;
        out.push(modifier);
    }
    (out, operands, lining, trees)
}
