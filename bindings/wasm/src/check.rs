//! `check()`: what is probably wrong with a scene, errors first, each with a stable
//! `cube.<name>` code, the object it is about, and the command that fixes it where one does.

use std::collections::{BTreeSet, HashMap};

use glam::{Mat4, Vec3};
use kition_kit::diagnostics::{Diagnostic, Severity, Target};
use kition_scene_kdm::read::Absent;
use kition_scene_model::node_reads::modifier_reads;
use kition_scene_model::particles::Kind;
use kition_scene_model::physics::BodyKind;
use kition_scene_model::{Bounds, Mesh, ModifierKind, Object, ObjectData, Scene, SocketType, ops};
use serde_json::{Value, json};

/// A diagnostic about object `id`, named by its typed id as every read gives it.
fn on(id: u32) -> Target {
    Target { object_id: Some(format!("object:{id}").into()), ..Default::default() }
}

fn id(id: u32) -> serde_json::Value {
    crate::agent::typed_as(crate::agent::Kind::Object, id)
}

/// The first characters of `missing`, each with its code point (some draw nothing in a message),
/// and how many more there are.
fn listed(missing: &[char]) -> String {
    const SHOWN: usize = 8;
    let named = missing.iter().take(SHOWN).map(|character| {
        let shown = if character.is_control() || character.is_whitespace() { String::new() } else { format!("{character} ") };
        format!("{shown}(U+{:04X})", u32::from(*character))
    });
    let named = named.collect::<Vec<_>>().join(", ");
    if missing.len() > SHOWN { format!("{named} and {} more", missing.len() - SHOWN) } else { named }
}

/// The signed volume of a mesh (positive when its faces point outwards).
fn volume(mesh: &Mesh) -> f32 {
    mesh.faces
        .iter()
        .map(|face| {
            let points = mesh.face_positions(face);
            let first = points.first().copied().unwrap_or(Vec3::ZERO);
            points.windows(2).skip(1).map(|pair| if let [b, c] = pair { first.dot(b.cross(*c)) } else { 0.0 }).sum::<f32>()
        })
        .sum::<f32>()
        / 6.0
}

/// What is amiss with a mesh, whichever object has it.
#[derive(Clone, Copy)]
struct Shape {
    /// How many faces have no area.
    degenerate: usize,
    /// It is closed and its faces point inwards.
    inside_out: bool,
    /// It is closed and some of its faces point the other way from their neighbours.
    mixed: bool,
}

impl Shape {
    fn of(mesh: &Mesh) -> Self {
        let flat = |face: &&Vec<u32>| kition_scene_model::mesh::newell_vector(&mesh.face_positions(face)).length() < 1e-10;
        let closed = !mesh.faces.is_empty() && kition_scene_model::modifiers::boundary_edges(mesh).is_empty();
        let inside_out = closed && volume(mesh) < 0.0;
        let mixed = closed && !inside_out && {
            let mut oriented = mesh.clone();
            ops::recalculate_outside(&mut oriented);
            oriented.faces != mesh.faces
        };
        Self { degenerate: mesh.faces.iter().filter(flat).count(), inside_out, mixed }
    }
}

/// What `name` has that is not here, as a diagnostic says it.
fn missing(name: &str, what: &str, then: &str) -> Diagnostic {
    Diagnostic::new(
        "scene.missingAsset",
        Severity::Error,
        format!("{name}{what} is not on this computer, so {then}; ask for a copy of the scene made with Send a copy"),
    )
}

/// A material may reach faces through Geometry Nodes alone. Keep stored defaults
/// too, since a link or a modifier override can be removed.
fn node_materials(scene: &Scene) -> BTreeSet<u64> {
    let mut used = BTreeSet::new();
    for group in &scene.node_groups {
        for input in &group.inputs {
            if input.kind == SocketType::Material {
                used.extend(input.default.as_u64());
            }
        }
        for node in &group.nodes {
            if node.values.is_empty() {
                continue;
            }
            for (name, kind, _) in group.inputs_of(node, &scene.node_groups) {
                if kind == SocketType::Material {
                    used.extend(node.values.get(&name).and_then(Value::as_u64));
                }
            }
        }
    }
    for modifier in scene.objects.iter().flat_map(|object| &object.modifiers) {
        let ModifierKind::GeometryNodes { group: Some(id), inputs } = &modifier.kind else { continue };
        let Some(group) = scene.node_group(*id) else { continue };
        for input in &group.inputs {
            if input.kind == SocketType::Material {
                used.extend(inputs.get(&input.name).and_then(Value::as_u64));
            }
        }
    }
    used
}

/// Whether time alone moves something: a keyed or driven value, an NLA track, a node group that
/// reads the scene time, a body or a soft shape under physics, particles that fly.
fn moves(scene: &Scene) -> bool {
    let simulated = |object: &Object| {
        object.physics.as_ref().is_some_and(|physics| {
            physics.rigid_body.as_ref().is_some_and(|body| body.kind == BodyKind::Active) || physics.cloth.is_some() || physics.soft_body.is_some()
        }) || object.particles.iter().any(|system| system.kind == Kind::Emitter || system.dynamics.is_some())
    };
    let timed = |object: &Object| {
        object.modifiers.iter().filter(|modifier| modifier.enabled).any(|modifier| {
            let ModifierKind::GeometryNodes { group: Some(group), inputs } = &modifier.kind else { return false };
            modifier_reads(&scene.node_groups, *group, inputs).timed
        })
    };
    !scene.animation.channels.is_empty() || scene.objects.iter().any(|object| !object.nla.is_empty() || simulated(object) || timed(object))
}

/// The scene's diagnostics; `absent` is what it names and this session has no bytes for.
pub fn check(scene: &Scene, absent: &Absent) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    // Objects can share a mesh: it is looked at once.
    let mut shapes = HashMap::new();
    for object in &scene.objects {
        if object.scale.to_array().iter().any(|value| value.abs() < 1e-8) {
            errors.push(
                Diagnostic::new(
                    "scene.zeroScale",
                    Severity::Error,
                    format!("{} has a scale of zero on an axis, so it is flat or invisible", object.name),
                )
                .on(on(object.id))
                .fix("object.transform", Some(json!({ "ids": [id(object.id)], "scale": [1, 1, 1] }))),
            );
        }
        if let Some(error) = kition_scene_model::modifiers::nodes_error(object, scene) {
            errors.push(
                Diagnostic::new("scene.nodesError", Severity::Error, format!("{}'s geometry nodes cannot run: {error}", object.name))
                    .on(on(object.id)),
            );
        }
        if let Some(error) = kition_scene_model::modifiers::inertia_error(object, scene) {
            warnings.push(
                Diagnostic::new("scene.inertiaError", Severity::Warning, format!("{} skips shape inertia in {error}", object.name)).on(on(object.id)),
            );
        }
        if let Some(error) = kition_scene_model::modifiers::smooth_error(object, scene) {
            warnings.push(
                Diagnostic::new("scene.smoothError", Severity::Warning, format!("{} skips smoothing in {error}", object.name)).on(on(object.id)),
            );
        }
        if let Some(error) = kition_scene_model::modifiers::boolean_error(object, scene) {
            warnings.push(
                Diagnostic::new(
                    "scene.booleanError",
                    Severity::Warning,
                    format!("{}'s boolean cannot be made, so it leaves the mesh as it is: {error}", object.name),
                )
                .on(on(object.id)),
            );
        }
        if let ObjectData::Text(text) = &object.data {
            let missing = text.missing_characters();
            if !missing.is_empty() {
                warnings.push(
                    Diagnostic::new(
                        "scene.missingGlyphs",
                        Severity::Warning,
                        format!("{}'s text has characters no font here has, so they show as ?: {}", object.name, listed(&missing)),
                    )
                    .on(on(object.id)),
                );
            }
        }
        let ObjectData::Mesh(mesh) = &object.data else { continue };
        if absent.hair.contains(&object.id) {
            errors.push(missing(&object.name, "'s groomed hair", "it shows ungroomed and cannot be groomed or exported").on(on(object.id)));
        }
        if absent.meshes.contains(&object.id) {
            errors.push(missing(&object.name, "'s mesh", "it shows as nothing and cannot be edited or exported").on(on(object.id)));
            continue;
        }
        if mesh.positions.is_empty() {
            warnings.push(Diagnostic::new("scene.emptyMesh", Severity::Warning, format!("{} has no geometry", object.name)).on(on(object.id)));
            continue;
        }
        let Shape { degenerate, inside_out, mixed } = *shapes.entry(std::ptr::from_ref::<Mesh>(mesh)).or_insert_with(|| Shape::of(mesh));
        if degenerate > 0 {
            warnings.push(
                Diagnostic::new("scene.degenerateFaces", Severity::Warning, format!("{} has {degenerate} faces with no area", object.name))
                    .on(on(object.id)),
            );
        }
        if inside_out {
            warnings.push(
                Diagnostic::new(
                    "scene.insideOut",
                    Severity::Warning,
                    format!("{}'s faces point inwards, so it shades and exports inside out", object.name),
                )
                .on(on(object.id))
                .fix("mesh.recalculateNormals", Some(json!({ "ids": [id(object.id)] }))),
            );
        } else if mixed {
            warnings.push(
                Diagnostic::new(
                    "scene.mixedNormals",
                    Severity::Warning,
                    format!("Some of {}'s faces point the other way from their neighbours", object.name),
                )
                .on(on(object.id))
                .fix("mesh.recalculateNormals", Some(json!({ "ids": [id(object.id)] }))),
            );
        }
    }
    for image in scene.images.iter().filter(|image| absent.images.contains(&image.hash)) {
        errors.push(missing(&format!("The image {}", image.name), "", "what uses it shows without it and cannot be exported"));
    }
    let visible_meshes: Vec<_> = scene.objects.iter().filter(|object| !object.hidden && object.has_geometry()).collect();
    match scene.camera {
        None if !visible_meshes.is_empty() => warnings.push(
            Diagnostic::new("scene.noCamera", Severity::Warning, "The scene has no camera, so it cannot be rendered")
                .fix("camera.add", Some(json!({ "location": [7.36, -6.93, 4.96], "rotation": [63.6, 0, 46.7] }))),
        ),
        Some(camera) => {
            if let Some(view) = kition_scene_raster::view::camera_view(scene, camera) {
                let projector = view.fit(scene.render.width, scene.render.height, scene.render.width, scene.render.height);
                // Turning the camera changes every frame, including intentional entrances and exits.
                let frame = scene.animation.timeline.frame;
                let still = !moves(scene);
                for object in visible_meshes.iter().filter(|object| !absent.meshes.contains(&object.id)) {
                    let Ok(world) = scene.world_matrix(object.id) else { continue };
                    let bounds = if let Some(mesh) = object.plain_mesh(scene) {
                        mesh.bounds(Mat4::IDENTITY)
                    } else if let Some(extent) = kition_scene_model::placements::extent(scene, object) {
                        extent.bounds
                    } else {
                        let Some(mesh) = object.evaluated_mesh(scene) else { continue };
                        mesh.bounds(Mat4::IDENTITY)
                    };
                    if !in_view(&projector, bounds, world) {
                        let mut note = Diagnostic::new(
                            "scene.outOfShot",
                            Severity::Info,
                            format!("{} is outside the camera's view at frame {frame}", object.name),
                        )
                        .on(on(object.id));
                        if still {
                            let target = world.transform_point3(Vec3::ZERO).to_array();
                            note = note.fix("object.lookAt", Some(json!({ "id": id(camera), "target": target })));
                        }
                        notes.push(note);
                    }
                }
            }
        }
        None => {}
    }
    let lights = scene.objects.iter().any(|object| !object.hidden && matches!(object.data, ObjectData::Light(_)));
    if !lights && !visible_meshes.is_empty() && scene.world.strength * scene.world.color.max_element() < 0.2 {
        warnings.push(
            Diagnostic::new("scene.noLight", Severity::Warning, "Nothing lights the scene, so renders come out dark")
                .fix("light.add", Some(json!({ "lightKind": "sun", "rotation": [40, 0, 30] }))),
        );
    }
    for object in &scene.objects {
        let textured = object.material.and_then(|id| scene.material(id).ok()).is_some_and(|material| material.images().next().is_some());
        if textured && object.mesh().is_some_and(|mesh| !mesh.faces.is_empty() && !mesh.has_uvs()) {
            warnings.push(
                Diagnostic::new(
                    "scene.textureWithoutUvs",
                    Severity::Warning,
                    format!("{} has an image material but no texture coordinates, so the image shows as one colour", object.name),
                )
                .on(on(object.id))
                .fix("uv.smartProject", Some(json!({ "ids": [id(object.id)] }))),
            );
        }
    }
    let in_nodes = node_materials(scene);
    for material in &scene.materials {
        if !in_nodes.contains(&u64::from(material.id)) && !scene.objects.iter().any(|object| object.uses_material(material.id)) {
            notes.push(
                Diagnostic::new("scene.unusedMaterial", Severity::Info, format!("Material {} is not used by any object", material.name))
                    .fix("material.delete", Some(json!({ "id": crate::agent::typed_as(crate::agent::Kind::Material, material.id) }))),
            );
        }
    }
    errors.extend(warnings);
    errors.extend(notes);
    errors
}

/// Whether any corner of the box projects inside the camera's frame (a cheap test that errs
/// towards "in view" for meshes larger than the frame).
fn in_view(projector: &kition_scene_raster::Projector, bounds: Bounds, world: Mat4) -> bool {
    let matrix = projector.view_projection() * world;
    let corners = (0..8).map(|bits| {
        Vec3::new(
            if bits & 1 == 0 { bounds.min.x } else { bounds.max.x },
            if bits & 2 == 0 { bounds.min.y } else { bounds.max.y },
            if bits & 4 == 0 { bounds.min.z } else { bounds.max.z },
        )
    });
    let (mut left, mut right, mut below, mut above, mut behind) = (true, true, true, true, true);
    for corner in corners {
        let clip = matrix * corner.extend(1.0);
        left &= clip.x < -clip.w;
        right &= clip.x > clip.w;
        below &= clip.y < -clip.w;
        above &= clip.y > clip.w;
        behind &= clip.z < 0.0;
    }
    !(left || right || below || above || behind)
}
