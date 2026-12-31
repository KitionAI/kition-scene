//! `inspect()`: the scene as an agent or the editor's panels read it. Rotations are in degrees;
//! `selection`, `view`, `mode`, and `tool` describe the session, not the file.

use kition_scene_model::{LightKind, ObjectData};
use kition_scene_raster::Shading;
use serde_json::{Map, Value, json};

use crate::{Mode, SceneDocument, SelectMode};

use crate::short;

fn triple(value: glam::Vec3) -> Value {
    json!([short(value.x), short(value.y), short(value.z)])
}

fn color(value: [f32; 4]) -> Value {
    json!([short(value[0]), short(value[1]), short(value[2]), short(value[3])])
}

/// The document as JSON.
/// An object's mesh after its modifiers, from the viewport's cache: evaluated again only when the
/// object or what it depends on changed (an inspect after every pointer event would otherwise
/// evaluate every modifier of the scene each time).
fn evaluated(doc: &SceneDocument, object: &kition_scene_model::Object) -> Option<std::sync::Arc<kition_scene_raster::Prepared>> {
    doc.meshes.borrow_mut().get(&doc.scene, object, false)
}

/// The whole of `inspect()`: the scene and the session, with what each part of the kit adds.
pub fn whole(doc: &SceneDocument) -> Value {
    let mut inspected = inspect(doc);
    crate::commands_anim::extend_inspect(doc, &mut inspected);
    crate::commands_drivers::extend_inspect(doc, &mut inspected);
    crate::commands_nla::extend_inspect(doc, &mut inspected);
    crate::commands_rig::extend_inspect(doc, &mut inspected);
    crate::commands_constraints::extend_inspect(doc, &mut inspected);
    crate::commands_sculpt::extend_inspect(doc, &mut inspected);
    crate::commands_particles::extend_inspect(doc, &mut inspected);
    crate::commands_curve::extend_inspect(doc, &mut inspected);
    crate::commands_physics::extend_inspect(doc, &mut inspected);
    inspected
}

/// `value` without its members that are null: an absent optional member is left out.
fn without_nulls(mut value: Value) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.retain(|_, member| !member.is_null());
    }
    value
}

pub fn inspect(doc: &SceneDocument) -> Value {
    let scene = &doc.scene;
    let empty = kition_scene_model::Mesh::default();
    let objects: Vec<Value> = scene
        .objects
        .iter()
        .map(|object| {
            let mut entry = json!({
                "id": object.id,
                "name": object.name,
                "kind": object.data.kind(),
                "location": triple(object.location),
                "rotation": triple(object.rotation),
                "scale": triple(object.scale),
            });
            let Some(map) = entry.as_object_mut() else { return entry };
            if let Some(parent) = object.parent {
                map.insert("parent".into(), json!(parent));
            }
            if object.hidden {
                map.insert("hidden".into(), json!(true));
            }
            if !object.casts_shadow {
                map.insert("castsShadow".into(), json!(false));
            }
            if !object.unseen.is_none() {
                map.insert("unseenBy".into(), json!(object.unseen));
            }
            if object.color != [1.0; 4] {
                map.insert("color".into(), color(object.color));
            }
            if !object.line_art.is_include() {
                map.insert("lineArt".into(), json!(object.line_art.name()));
            }
            if let Some(material) = object.material {
                map.insert("material".into(), json!(material));
            }
            if let Ok(world) = scene.world_matrix(object.id) {
                map.insert("worldLocation".into(), triple(world.transform_point3(glam::Vec3::ZERO)));
            }
            match &object.data {
                ObjectData::Mesh(mesh) => {
                    let extent = doc.meshes.borrow_mut().extent(&doc.scene, object);
                    let size = extent.map_or(glam::Vec3::ZERO, |extent| extent.size_at(object.scale));
                    map.insert(
                        "mesh".into(),
                        without_nulls(json!({
                            "vertices": mesh.positions.len(),
                            "edges": mesh.edge_count(),
                            "faces": mesh.faces.len(),
                            "smooth": mesh.smooth,
                            "smoothAngle": mesh.smooth_angle.map(short),
                            "uvs": mesh.has_uvs(),
                            "evaluated": { "vertices": extent.map_or(0, |extent| extent.vertices), "faces": extent.map_or(0, |extent| extent.faces) },
                        })),
                    );
                    if let Some(fields) = map.get_mut("mesh").and_then(Value::as_object_mut) {
                        let levels = mesh.multires_levels();
                        if levels > 0 {
                            fields.insert("multiresLevels".into(), json!(levels));
                        }
                        let sets = kition_scene_model::sculpt::face_sets::ids(mesh);
                        if !sets.is_empty() {
                            fields.insert("faceSets".into(), json!(sets.len()));
                        }
                        let hidden = kition_scene_model::sculpt::face_sets::hidden_count(mesh);
                        if hidden > 0 {
                            fields.insert("hiddenFaces".into(), json!(hidden));
                        }
                    }
                    map.insert("dimensions".into(), triple(size));
                    if !object.modifiers.is_empty() {
                        map.insert("modifiers".into(), Value::Array(object.modifiers.iter().map(crate::commands::modifier_json).collect()));
                    }
                }
                ObjectData::Curve(curve) => {
                    let prepared = evaluated(doc, object);
                    let evaluated = prepared.as_deref().map_or(&empty, |prepared| &prepared.mesh);
                    // The stored curve, which curve.set takes back as it is; what is derived from
                    // it (each spline's summary, the evaluated mesh's counts) is beside it.
                    map.insert("curve".into(), crate::commands_curve::curve_json(curve));
                    map.insert("summary".into(), crate::commands_curve::curve_summary(curve));
                    map.insert(
                        "evaluated".into(),
                        json!({ "vertices": evaluated.positions.len(), "edges": prepared.as_deref().map_or(0, |prepared| prepared.edge_count()), "faces": evaluated.faces.len() }),
                    );
                    map.insert("dimensions".into(), triple(prepared.as_deref().map_or(glam::Vec3::ZERO, |prepared| prepared.extent().size_at(object.scale))));
                    if !object.modifiers.is_empty() {
                        map.insert("modifiers".into(), Value::Array(object.modifiers.iter().map(crate::commands::modifier_json).collect()));
                    }
                }
                ObjectData::Text(text) => {
                    let prepared = evaluated(doc, object);
                    let evaluated = prepared.as_deref().map_or(&empty, |prepared| &prepared.mesh);
                    // The stored text, which text.set takes back as it is; the evaluated mesh's
                    // counts are beside it.
                    map.insert("text".into(), crate::commands_curve::text_json(text));
                    map.insert("evaluated".into(), json!({ "vertices": evaluated.positions.len(), "faces": evaluated.faces.len() }));
                    map.insert("dimensions".into(), triple(prepared.as_deref().map_or(glam::Vec3::ZERO, |prepared| prepared.extent().size_at(object.scale))));
                    if !object.modifiers.is_empty() {
                        map.insert("modifiers".into(), Value::Array(object.modifiers.iter().map(crate::commands::modifier_json).collect()));
                    }
                }
                ObjectData::Surface(surface) => {
                    let prepared = evaluated(doc, object);
                    let evaluated = prepared.as_deref().map_or(&empty, |prepared| &prepared.mesh);
                    // Each patch's grid, orders and resolutions; its control points are left out.
                    let patches = surface
                        .patches
                        .iter()
                        .map(|patch| {
                            let mut fields = match serde_json::to_value(patch) {
                                Ok(Value::Object(fields)) => fields,
                                _ => Map::new(),
                            };
                            fields.remove("points");
                            fields.insert("pointCount".into(), json!(patch.points.len()));
                            Value::Object(fields)
                        })
                        .collect();
                    map.insert("surface".into(), json!({ "patches": Value::Array(patches), "smooth": surface.smooth, "faces": evaluated.faces.len() }));
                    map.insert("dimensions".into(), triple(prepared.as_deref().map_or(glam::Vec3::ZERO, |prepared| prepared.extent().size_at(object.scale))));
                    if !object.modifiers.is_empty() {
                        map.insert("modifiers".into(), Value::Array(object.modifiers.iter().map(crate::commands::modifier_json).collect()));
                    }
                }
                ObjectData::Light(light) => {
                    let kind = match light.kind {
                        LightKind::Point => "point",
                        LightKind::Sun => "sun",
                        LightKind::Spot => "spot",
                        LightKind::Area => "area",
                    };
                    // What a new light does not have is read only where it was given.
                    let new = kition_scene_model::Light::new(light.kind);
                    let read = without_nulls(json!({
                        "lightKind": kind,
                        "color": triple(light.color),
                        "power": short(light.power),
                        "radius": short(light.radius),
                        "height": light.height.map(short),
                        "round": light.round.then_some(true),
                        "spotSize": short(light.spot_size),
                        "angle": (light.angle != 0.0).then(|| short(light.angle)),
                        "spotBlend": (light.spot_blend != new.spot_blend).then(|| short(light.spot_blend)),
                        "softFalloff": light.soft_falloff.then_some(true),
                    }));
                    map.insert("light".into(), read);
                }
                ObjectData::Camera(camera) => {
                    map.insert(
                        "camera".into(),
                        json!({
                            "lens": short(camera.lens),
                            "sensor": short(camera.sensor),
                            "sensorHeight": short(camera.sensor_height),
                            "sensorFit": camera.sensor_fit,
                            "clipStart": short(camera.clip_start),
                            "clipEnd": short(camera.clip_end),
                            "orthographic": camera.orthographic,
                            "orthoScale": short(camera.ortho_scale),
                            // As stored, and as camera.set takes it back.
                            "dof": without_nulls(json!({
                                "enabled": camera.dof.enabled,
                                "fStop": short(camera.dof.f_stop),
                                "focusDistance": short(camera.dof.focus_distance),
                                "focusObject": camera.dof.focus_object,
                                "blades": camera.dof.blades,
                                "rotation": short(camera.dof.rotation),
                                "ratio": short(camera.dof.ratio),
                            })),
                        }),
                    );
                }
                ObjectData::Empty { size } => {
                    map.insert("size".into(), json!(short(*size)));
                }
                ObjectData::Lattice(lattice) => {
                    map.insert("lattice".into(), crate::commands_lattice::lattice_json(lattice));
                }
                // Bones are listed by the rigging commands' part of inspect.
                ObjectData::Armature(_) => {}
            }
            entry
        })
        .collect();
    let materials: Vec<Value> = scene
        .materials
        .iter()
        .map(|material| {
            without_nulls(json!({
                "id": material.id,
                "name": material.name,
                "procedural": material.procedural,
                "baseColor": color(material.base_color),
                "metallic": short(material.metallic),
                "roughness": short(material.roughness),
                "sheenColor": triple(material.sheen_color),
                "sheenRoughness":short(material.sheen_roughness),
                "emission": triple(material.emission),
                "emissionStrength": short(material.emission_strength),
                "baseColorTexture": crate::image_id_value(material.base_color_texture.as_deref()),
                "metallicRoughnessTexture": crate::image_id_value(material.metallic_roughness_texture.as_deref()),
                "specularTexture": crate::image_id_value(material.specular_texture.as_deref()),
                "emissionTexture": crate::image_id_value(material.emission_texture.as_deref()),
                "normalTexture": crate::image_id_value(material.normal_texture.as_deref()),
                "normalStrength": material.normal_strength,
                "transmission": short(material.transmission),
                "ior": short(material.ior),
                "alphaMode": match material.alpha_mode {
                    kition_scene_model::AlphaMode::Opaque => "opaque",
                    kition_scene_model::AlphaMode::Clip => "clip",
                    kition_scene_model::AlphaMode::Blend => "blend",
                },
                "alphaCutoff": short(material.alpha_cutoff),
                "shader": material.shader,
                "users": scene.objects.iter().filter(|object| object.uses_material(material.id)).count(),
            }))
        })
        .collect();
    let view = &doc.session.editor.view;
    let mut selection = json!({ "objects": doc.session.editor.selected, "active": doc.session.editor.active });
    if let (Mode::Edit(id), Some(map)) = (doc.session.mode, selection.as_object_mut()) {
        let faces = scene
            .object(id)
            .ok()
            .and_then(|object| object.mesh())
            .map(|mesh| kition_scene_model::ops::faces_within(mesh, &doc.session.vertices))
            .unwrap_or_default();
        map.insert("vertices".into(), json!(doc.session.vertices));
        map.insert("faces".into(), json!(faces));
    }
    let (mode, editing) = match doc.session.mode {
        Mode::Object => ("object", Value::Null),
        Mode::Edit(id) => ("edit", json!(id)),
    };
    json!({
        // The person's own steps, as the labels beside them (E14a); the command list's `enabled`
        // counts the agent's too.
        "canUndo": doc.can_step(Some(kition_kit::kdm::UndoScope::Person), true),
        "canRedo": doc.can_step(Some(kition_kit::kdm::UndoScope::Person), false),
        "undo": doc.step_label(kition_kit::kdm::UndoScope::Person, true),
        "redo": doc.step_label(kition_kit::kdm::UndoScope::Person, false),
        "objects": objects,
        "materials": materials,
        "images": crate::commands_uv::images_json(scene),
        "nodeGroups": scene.node_groups.iter().map(|group| crate::commands_nodes::group_json(group, &scene.node_groups)).collect::<Vec<_>>(),
        "camera": scene.camera,
        "world": without_nulls(json!({
            "color": triple(scene.world.color),
            "strength": short(scene.world.strength),
            "image": crate::image_id_value(scene.world.image.as_deref()),
            "rotation": short(scene.world.rotation),
            "volume": scene.world.volume,
            "surface": scene.world.surface,
        })),
        "render": {
            "width": scene.render.width,
            "height": scene.render.height,
            "landscape": scene.render.landscape,
            "filterScale": short(scene.render.filter_scale),
            "compositor": scene.render.compositor,
            "compositing": scene.render.compositing,
            "motionBlur": scene.render.motion_blur.enabled,
            "shutter": short(scene.render.motion_blur.shutter),
            "shutterPosition": match scene.render.motion_blur.position {
                kition_scene_model::ShutterPosition::Center => "center",
                kition_scene_model::ShutterPosition::Start => "start",
                kition_scene_model::ShutterPosition::End => "end",
            },
            "ao": scene.render.ambient_occlusion.enabled,
            "aoDistance": scene.render.ambient_occlusion.distance.map(short),
            "aoStrength": short(scene.render.ambient_occlusion.strength),
            "view": scene.render.color_management.view.name(),
            "look": scene.render.color_management.look.name(),
            "exposure": short(scene.render.color_management.exposure),
            "freestyle": scene.render.freestyle.enabled,
            "lineThickness": short(scene.render.freestyle.thickness),
            "lineColor": triple(glam::Vec3::from(scene.render.freestyle.color)),
            "creaseAngle": short(scene.render.freestyle.crease_angle),
        },
        "units": "metres, Z up, rotations in degrees (XYZ Euler)",
        "mode": { "mode": mode, "object": editing, "proportional": doc.session.proportional.map(crate::commands_model::proportional_json), "select": match doc.session.select_mode { SelectMode::Vertex => "vertex", SelectMode::Edge => "edge", SelectMode::Face => "face" } },
        "selection": selection,
        "view": {
            "target": triple(view.target),
            "distance": short(view.distance),
            "tilt": short(view.tilt.to_degrees()),
            "turn": short(view.turn.to_degrees()),
            "perspective": view.perspective,
            "lens": short(view.lens),
            "camera": view.camera,
            "cameraZoom": short(view.camera_zoom),
            "cameraOffset": [short(view.camera_offset[0]), short(view.camera_offset[1])],
            "rendered": (doc.session.editor.shading == Shading::Rendered).then(|| doc.viewport_trace.borrow().status(doc.revision)),
            "shading": match doc.session.editor.shading { Shading::Wireframe => "wireframe", Shading::Solid => "solid", Shading::Material => "material", Shading::Rendered => "rendered" },
            "grid": doc.session.editor.grid,
            "overlays": doc.session.editor.overlays,
            "xray": doc.session.editor.xray,
            "width": doc.session.width,
            "height": doc.session.height,
            // The view's projection (column-major, world to clip space), for drawing over the picture.
            "matrix": doc.projector().view_projection().to_cols_array(),
        },
        // The 3D cursor, the pivot point, the orientation, snapping and the gizmo's place.
        "transform": doc.transform_json(),
        "tool": doc.tool_json(),
        // Adjust Last Operation: the person's last operation and its fields, while it lasts.
        "operation": doc.operation_json(),
    })
}
