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
mod file;
mod mesh;
mod rig;
mod shape;
mod strands;
mod surface;

use std::collections::HashMap;

use kition_scene_exchange::{Imported, ImportedObject};
use kition_scene_model::glam::{Mat3, Mat4, Quat, Vec3};
use kition_scene_model::modifiers::{ModifierKind, ScrewAxis};
use kition_scene_model::scene::matrix_euler;
use kition_scene_model::{Camera, Id, Light, LightKind, Modifier, ObjectData, RenderSettings, Scene, SceneError, World};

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
    /// The scene camera, as an object index.
    pub camera: Option<usize>,
    pub world: Option<World>,
    pub render: Option<RenderSettings>,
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
    let mut additional = Vec::new();
    let mut modifiers = Vec::new();
    let mut booleans = Vec::new();
    let mut hidden = Vec::new();
    let fps = frame_rate(&file);
    let read_by_nodes = mesh::names_in_nodes(&file);
    for (index, block) in object_blocks.iter().enumerate() {
        let Some(block) = file.blocks.get(*block) else { continue };
        let object = file.view_in("Object", block, 0).ok_or_else(|| invalid("the file's objects have no layout"))?;
        let name = id_name(&object);
        let mut parts = match (object.int("type"), object.follow("data")) {
            (Some(1), Some(data)) => mesh::read(&file, &data, &read_by_nodes).map_err(|error| invalid(format!("{name}: {error}")))?.into_iter(),
            _ => Vec::new().into_iter(),
        };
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
        for (slot, part) in parts {
            if object_blocks.len() + additional.len() >= MAX_OBJECTS {
                return Err(invalid("too many mesh parts"));
            }
            additional.push(ImportedObject {
                name: format!("{name} · {}", slot + 1),
                data: ObjectData::mesh(part),
                location: Vec3::ZERO,
                rotation: Vec3::ZERO,
                scale: Vec3::ONE,
                parent: Some(index),
                parent_inverse: Mat4::IDENTITY,
                material: material_for(slot),
            });
        }
        let (location, rotation, scale) = transform(&object);
        let parent = object.target("parent").and_then(|block| index_of.get(&block.index)).copied().filter(|parent| *parent != index);
        let parent_inverse = if parent.is_some() { matrix(&object, "parentinv").unwrap_or(Mat4::IDENTITY) } else { Mat4::IDENTITY };
        let (list, operands) = read_modifiers(&file, &object, &index_of);
        for (slot, operand) in operands {
            booleans.push((index, slot, operand));
        }
        // The scene has one visibility flag. Exclude viewport and render helpers.
        if object.int("restrictflag").unwrap_or(0) & 5 != 0 {
            hidden.push(index);
        }
        modifiers.push(list);
        imported.animation.extend(anim::read(&file, &object, index, fps));
        imported.objects.push(ImportedObject { name, data, location, rotation, scale, parent, parent_inverse, material });
    }
    // Keep original object indices stable. A material part inherits the source object's
    // transform (including animation) and uses the same modifier stack in that space.
    let original_links = booleans.len();
    let mut hidden_parts = Vec::new();
    for part in additional {
        let Some(parent) = part.parent else { continue };
        let index = imported.objects.len();
        if hidden.binary_search(&parent).is_ok() {
            hidden_parts.push(index);
        }
        modifiers.push(modifiers.get(parent).cloned().unwrap_or_default());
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
    let mut images = surface::Images::default();
    for (slot, material) in materials.into_iter().enumerate() {
        let (material, shader) = images.material(material, surfaces.get(&slot).copied().flatten());
        imported.shaders.extend(shader.map(|shader| (imported.materials.len(), shader)));
        imported.materials.push(material);
    }
    let in_shaders = imported.shaders.iter().flat_map(|(_, shader)| shader.images());
    let used: std::collections::HashSet<&str> = imported.materials.iter().flat_map(|m| m.images()).map(String::as_str).chain(in_shaders).collect();
    imported.images = images.values.into_iter().filter(|image| used.contains(image.hash.as_str())).collect();
    imported.left_out = images.left_out;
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
    let mut render = None;
    if let Some(scene) = file.blocks.iter().find(|block| &block.code == b"SC\0\0").and_then(|block| file.view_in("Scene", block, 0)) {
        camera = scene.target("camera").and_then(|block| index_of.get(&block.index)).copied();
        world = scene.follow("world").and_then(surface::world);
        if let Some(settings) = scene.nested("r") {
            let percent = settings.number("size").filter(|value| *value > 0.0).unwrap_or(100.0) / 100.0;
            if let (Some(width), Some(height)) = (settings.number("xsch"), settings.number("ysch")) {
                let width = (width * percent).round().clamp(1.0, 8192.0) as u32;
                let height = (height * percent).round().clamp(1.0, 8192.0) as u32;
                let filter_scale = settings.f32("gauss").filter(|s| s.is_finite()).unwrap_or(0.).clamp(0., 4.);
                let mut output = RenderSettings { width, height, filter_scale, ..RenderSettings::default() };
                if let Some(view) = scene.nested("view_settings") {
                    if view.text("view_transform").as_deref() == Some("AgX") {
                        output.color_management.view = kition_scene_model::color::ViewTransform::Agx;
                    }
                    output.color_management.exposure = view.f32("exposure").filter(|value| value.is_finite()).unwrap_or(0.).clamp(-10., 10.);
                }
                render = Some(output);
            }
        }
    }
    if let Some(name) = action {
        let clip = action::read(&file, name, &imported.objects, &object_blocks, fps)?;
        imported.clips.push(clip);
    }
    Ok(BlendScene { imported, coats: coats.items, modifiers, hidden, booleans, camera, world, render })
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

/// Reads a `.blend` file as objects to place (without modifiers; see [`place`]).
pub fn import(bytes: &[u8]) -> Result<Imported, SceneError> {
    read(bytes).map(|file| file.imported)
}

/// Adds a read file's objects to `scene` with their modifiers (a boolean's operand becomes the
/// placed object) and visibility, and makes the file's camera the scene camera when the scene
/// has none. Returns the new top-level object ids.
pub fn place(scene: &mut Scene, file: BlendScene) -> Result<Vec<Id>, SceneError> {
    let before = scene.objects.len();
    let first_material = scene.materials.len();
    let top = kition_scene_exchange::place(scene, file.imported)?;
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

/// The object's modifiers Kition Scene knows, in order, and their operands as object indices.
fn read_modifiers(file: &File, object: &View<'_>, index_of: &HashMap<usize, usize>) -> (Vec<Modifier>, Vec<(usize, usize)>) {
    let mut out = Vec::new();
    let mut operands = Vec::new();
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
            "SolidifyModifierData" => Some(ModifierKind::Solidify {
                thickness: number("offset").unwrap_or(0.01),
                offset: number("offset_fac").unwrap_or(-1.0),
                rim: int("flag").unwrap_or(1) & 1 != 0,
            }),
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
    (out, operands)
}
