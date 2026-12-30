//! The Scene kit's renderer: a software rasterizer that draws the viewport (solid, wireframe,
//! or material shading with the overlays a modeller works with) and final renders through the
//! scene camera, and answers what is under a pixel. It runs anywhere the engine runs: in the
//! page's worker as WebAssembly and in the headless kit.
#![forbid(unsafe_code)]

pub mod ao;
pub mod bvh;
pub mod cache;
mod dof;
pub mod draw;
mod emitter;
pub mod environment;
mod filter;
pub mod label;
mod landscape;
mod layers;
mod local;
mod meshes;
mod motion;
mod nodes;
pub mod painter;
pub mod peers;
pub mod shadow;
pub mod texture;
pub mod view;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::{Bounds, Id, LightKind, Mesh, ObjectData, Scene, parallel};
use kition_scene_shader::{Brush, Space, grazing_reflectance};
use serde::{Deserialize, Serialize};

pub use cache::{MeshCache, Prepared};
pub use draw::{Canvas, NONE};
pub use view::{Axis, Projector, ViewState};

use draw::{Corner, Fragment, hex};
use meshes::{Lanes, Placed, Turn, draw_mesh};

/// How surfaces are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shading {
    /// Edges only, seen through.
    Wireframe,
    /// Grey surfaces lit from the viewer's side, so shape reads from any angle.
    #[default]
    Solid,
    /// Materials lit by the scene's lights.
    Material,
    /// Progressive path tracing, composed with the same geometry and overlays.
    Rendered,
}

/// What edit mode shows on the object being edited.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditOverlay {
    pub object: Id,
    pub vertices: BTreeSet<u32>,
    pub faces: BTreeSet<u32>,
}

/// The editor's colour scheme, which the viewport's own colours follow (the host's light or dark
/// scheme): its background, grid floor and the shade outside a camera's frame. They are the
/// editor's, not the scene's, so nothing of the scheme is saved with the file, and object colours,
/// materials and the world are drawn the same in both. Renders, exports and headless pictures draw
/// in the light scheme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scheme {
    #[default]
    Light,
    Dark,
}

impl Scheme {
    /// `light` or `dark`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The viewport's own colours in this scheme, linear RGB.
    pub fn colors(self) -> ViewportColors {
        let [top, bottom, grid, outside] = match self {
            Self::Light => [palette::BACKGROUND_TOP, palette::BACKGROUND_BOTTOM, palette::GRID, palette::OUTSIDE_FRAME],
            Self::Dark => [palette::DARK_BACKGROUND_TOP, palette::DARK_BACKGROUND_BOTTOM, palette::DARK_GRID, palette::DARK_OUTSIDE_FRAME],
        };
        ViewportColors { top: hex(top), bottom: hex(bottom), grid: hex(grid), outside: hex(outside) }
    }
}

/// The viewport's own colours (linear RGB): the background from its top to its bottom, the grid
/// floor's lines, and the shade blended over what lies outside a camera's frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportColors {
    pub top: [f32; 3],
    pub bottom: [f32; 3],
    pub grid: [f32; 3],
    pub outside: [f32; 3],
}

/// The overlays drawn over the viewport.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overlays {
    /// The editor's colour scheme: the background, grid and frame shade follow it.
    pub scheme: Scheme,
    pub grid: bool,
    pub selected: BTreeSet<Id>,
    pub active: Option<Id>,
    pub edit: Option<EditOverlay>,
    /// The armature being edited or posed, and its selected bones.
    pub bones: Option<BoneOverlay>,
    /// Weight paint: the mesh object painted, and one group's weight per vertex.
    pub weights: Option<WeightOverlay>,
    /// Other people's selections (co-editing), outlined in their colours.
    pub peers: Vec<peers::PeerOutline>,
    /// A curve in edit mode: its control points and handles.
    pub curve: Option<CurveOverlay>,
    /// A text in edit mode: where typing goes.
    pub caret: Option<CaretOverlay>,
    /// Sculpt mode: the sculpted mesh as it is, darkened where masked.
    pub sculpt: Option<SculptOverlay>,
    /// The overlays are off: lights, cameras, empties, force fields and origins are not drawn.
    pub hide_extras: bool,
}

/// What sculpt mode shows: the object's own mesh (no modifiers, so dabs land where they are
/// drawn) or the level sculpted, grey, darker where the mask protects it, tinted by face set,
/// and without its hidden faces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SculptOverlay {
    pub object: Id,
    /// The mask per vertex of the mesh drawn; empty when nothing is masked.
    pub mask: Vec<f32>,
    /// The face set of each face drawn (0 for none), coloured; empty when there are none.
    pub face_sets: Vec<u32>,
    /// Whether each face drawn is hidden (not drawn); empty when none is.
    pub hidden: Vec<bool>,
    /// The mesh to draw instead of the object's own (a multiresolution level).
    pub mesh: Option<std::sync::Arc<kition_scene_model::Mesh>>,
}

/// What curve edit mode shows: each control point (and a Bézier point's handles) in the curve
/// object's own space, with what is selected.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CurveOverlay {
    pub object: Id,
    pub points: Vec<CurvePointOverlay>,
}

/// One control point as curve edit mode draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurvePointOverlay {
    pub co: Vec3,
    /// A Bézier point's left and right handles.
    pub handles: Option<(Vec3, Vec3)>,
    /// The point, its left handle, its right handle.
    pub selected: [bool; 3],
}

/// The text edit caret: a vertical bar in the text object's own space.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CaretOverlay {
    pub object: Id,
    pub at: Vec3,
    pub height: f32,
}

/// What weight paint mode shows: an object's surface coloured by one vertex group's weights.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeightOverlay {
    pub object: Id,
    /// One weight per vertex of the object's own mesh.
    pub weights: Vec<f32>,
}

/// What armature edit and pose mode show on their armature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoneOverlay {
    pub object: Id,
    pub selected: BTreeSet<String>,
    pub active: Option<String>,
    /// Pose mode (bones as posed); otherwise edit mode (bones at rest).
    pub pose: bool,
}

/// How a final render is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Lights cast shadows.
    pub shadows: bool,
    /// Creases and covered places get less of the world's light.
    pub ambient_occlusion: bool,
    /// Samples per pixel side, 1 to 4.
    pub samples: u32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { shadows: true, ambient_occlusion: true, samples: 2 }
    }
}

/// Shadow map sizes: final renders, and the material viewport.
const RENDER_SHADOW_SIZE: u32 = 2048;
/// How many samples of it across the edge of a shadow.
const RENDER_SHADOW_TAPS: u32 = 4;
const VIEWPORT_SHADOW_SIZE: u32 = 1024;
/// Shadow filter taps per side in the material viewport.
const VIEWPORT_SHADOW_TAPS: u32 = 2;

/// Viewport colours (sRGB hex).
mod palette {
    pub const BACKGROUND_TOP: u32 = 0xf4_f4_f6;
    pub const BACKGROUND_BOTTOM: u32 = 0xe2_e2_e6;
    pub const GRID: u32 = 0xb4_b4_ba;
    pub const AXIS_X: u32 = 0xff_33_52;
    pub const AXIS_Y: u32 = 0x8b_dc_00;
    pub const SELECTED: u32 = 0xf1_58_00;
    pub const ACTIVE: u32 = 0xff_aa_40;
    pub const WIRE: u32 = 0x1a_1a_1a;
    pub const EDIT_VERTEX: u32 = 0x00_00_00;
    pub const OUTSIDE_FRAME: u32 = 0x9a_9a_a0;
    pub const SHAPE_FILL: u32 = 0xc4_c4_cc;
    /// The dark scheme's background, grid and frame shade: dark greys, so the grey surfaces of
    /// solid shading, the axes and the selection read as they do on the light background.
    pub const DARK_BACKGROUND_TOP: u32 = 0x3d_3d_40;
    pub const DARK_BACKGROUND_BOTTOM: u32 = 0x2b_2b_2e;
    pub const DARK_GRID: u32 = 0x60_60_66;
    pub const DARK_OUTSIDE_FRAME: u32 = 0x16_16_18;
}

/// The colour of a viewport surface.
const SOLID_GREY: f32 = 0.6;

/// Draws the viewport: `view` seen at `width` × `height`.
pub fn render_viewport(scene: &Scene, view: &ViewState, width: u32, height: u32, shading: Shading, overlays: &Overlays) -> Canvas {
    render_viewport_cached(scene, view, width, height, shading, overlays, &mut MeshCache::new())
}

/// [`render_viewport`] with meshes kept in `cache` between pictures.
pub fn render_viewport_cached(
    scene: &Scene,
    view: &ViewState,
    width: u32,
    height: u32,
    shading: Shading,
    overlays: &Overlays,
    cache: &mut MeshCache,
) -> Canvas {
    render_viewport_picture(scene, view, width, height, shading, overlays, cache, None)
}

/// A progressively traced picture in linear RGB, potentially smaller than the viewport.
pub struct ViewportPicture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Vec3>,
}

/// Composes a path-traced picture with the ordinary viewport's picking and overlays.
/// Sculpt and weight-paint surfaces retain their working colors over the traced scene.
#[allow(clippy::too_many_arguments)]
pub fn render_viewport_picture(
    scene: &Scene,
    view: &ViewState,
    width: u32,
    height: u32,
    shading: Shading,
    overlays: &Overlays,
    cache: &mut MeshCache,
    picture: Option<&ViewportPicture>,
) -> Canvas {
    cache.retain(scene);
    let projector = view.projector(scene, width, height);
    let mut canvas = Canvas::new(width, height, [0.0, 0.0, 0.0, 1.0]);
    let colors = overlays.scheme.colors();
    let (top, bottom) = (colors.top, colors.bottom);
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        let color = [top[0] + (bottom[0] - top[0]) * t, top[1] + (bottom[1] - top[1]) * t, top[2] + (bottom[2] - top[2]) * t, 1.0];
        let row = y as usize * width as usize;
        if let Some(pixels) = canvas.color.get_mut(row..row + width as usize) {
            pixels.fill(color);
        }
    }
    let wires = viewport_meshes(scene, overlays, cache);
    let mut lights = Lights::of(scene, false);
    if shading == Shading::Material {
        lights.cast_shadows(scene, &wires, VIEWPORT_SHADOW_SIZE, VIEWPORT_SHADOW_TAPS, None, cache);
        lights.environment = cache.environment(scene);
        if let Some(environment) = &lights.environment {
            fill_environment(&mut canvas, &projector, environment);
        }
    }
    // Lights and the world image vary across a face (falloff, highlights, reflections, and
    // shadows): the material view lights every pixel then, as the GPU viewport does.
    let lit = shading == Shading::Material && (!lights.lights.is_empty() || lights.environment.is_some());
    let flat_fill = !lights.shadowed() && !lit;
    let studio = Studio::new(&projector);
    let eye = projector.eye();
    let order = if shading == Shading::Material {
        see_through_last(&wires, eye, |index| {
            let material = wires.get(index).and_then(|(id, _, _)| scene.object(*id).ok()).and_then(|object| object.material);
            Surface::of(scene, material, &mut cache.textures).see_through()
        })
    } else {
        (0..wires.len()).collect()
    };
    for (id, prepared, world) in order.into_iter().filter_map(|index| wires.get(index)) {
        let Ok(object) = scene.object(*id) else { continue };
        let world = *world;
        if shading != Shading::Wireframe {
            let surface = Surface::of(scene, object.material, &mut cache.textures);
            let base = match shading {
                Shading::Material => surface.base.into(),
                _ => [SOLID_GREY; 3],
            };
            let edit = overlays.edit.as_ref().filter(|edit| edit.object == object.id);
            // A textured surface changes across a face: shade it per pixel.
            let textured = shading == Shading::Material && (surface.textured() || surface.see_through());
            let flat = !prepared.mesh.smooth && !textured && !lit;
            let mut memo = FaceTerms::default();
            let brush = if shading == Shading::Material { brushing(scene, object.material, world) } else { None };
            let bent = shading == Shading::Material && (surface.normal_texture.is_some() || brush.is_some());
            if let Some(sculpted) = overlays.sculpt.as_ref().filter(|sculpted| sculpted.object == object.id) {
                // A clay grey, lit by the studio light; the mask rides in the texture
                // coordinate's first component and darkens the surface.
                let mask = if sculpted.mask.len() == prepared.mesh.positions.len() {
                    sculpted.mask.clone()
                } else {
                    vec![0.0; prepared.mesh.positions.len()]
                };
                let tints: Vec<[f32; 3]> =
                    sculpted.face_sets.iter().map(|set| kition_scene_model::sculpt::face_sets::color(*set).unwrap_or([1.0; 3])).collect();
                draw_mesh_weights(&mut canvas, &projector, prepared, world, object.id, &mask, &sculpted.hidden, &mut |fragment, face| {
                    let tint = tints.get(face as usize).copied().unwrap_or([1.0; 3]);
                    let light = studio.shade(fragment, [SOLID_GREY * tint[0], SOLID_GREY * tint[1], SOLID_GREY * tint[2]]);
                    let keep = 1.0 - 0.65 * fragment.uv.x.clamp(0.0, 1.0);
                    [light[0] * keep, light[1] * keep, light[2] * keep, 1.0]
                });
                continue;
            }
            if let Some(painted) =
                overlays.weights.as_ref().filter(|painted| painted.object == object.id && painted.weights.len() == prepared.mesh.positions.len())
            {
                // Weight colours, lit by the studio light; the weight rides in the texture
                // coordinate's first component.
                draw_mesh_weights(&mut canvas, &projector, prepared, world, object.id, &painted.weights, &[], &mut |fragment, _| {
                    let light = studio.shade(fragment, [1.0; 3])[0];
                    let [r, g, b] = kition_scene_model::weight_paint::ramp(fragment.uv.x).map(|channel| channel * (0.35 + 0.65 * light));
                    [r, g, b, 1.0]
                });
                continue;
            }
            let placed = Placed::new(&projector, prepared, world, object.id, flat_fill && !textured, bent);
            let mut room = Room::default();
            draw_mesh(&mut canvas, &projector, &placed, &mut |fragment, face| {
                let (lit, coverage) = match shading {
                    Shading::Material => {
                        let mut point = surface.at(&fragment, eye, &mut Around::dark(&mut room));
                        let terms = memo.get(flat, face, |terms| {
                            lights.terms(scene, &studio, eye, surface.bend(fragment, eye, &mut point, 1), &point, terms, None, brush.as_ref())
                        });
                        (lights.resolve(terms, fragment, 1.0), surface.coverage(&point, &fragment, eye))
                    }
                    _ => (studio.shade(fragment, base), 1.0),
                };
                let [r, g, b] = match edit {
                    Some(edit) if edit.faces.contains(&face) => mix(lit, hex(palette::SELECTED), 0.35),
                    _ => lit,
                };
                [r, g, b, coverage]
            });
        }
    }
    if let Some(picture) = picture.filter(|picture| picture.width > 0 && picture.height > 0) {
        for (index, pixel) in canvas.color.iter_mut().enumerate() {
            let object = canvas.object.get(index).copied();
            if overlays.sculpt.as_ref().is_some_and(|overlay| Some(overlay.object) == object)
                || overlays.weights.as_ref().is_some_and(|overlay| Some(overlay.object) == object)
            {
                continue;
            }
            let x = (index % width.max(1) as usize) as u64 * u64::from(picture.width) / u64::from(width.max(1));
            let y = (index / width.max(1) as usize) as u64 * u64::from(picture.height) / u64::from(height.max(1));
            let at = y.saturating_mul(u64::from(picture.width)).saturating_add(x);
            if let Some(color) = usize::try_from(at).ok().and_then(|at| picture.pixels.get(at)) {
                let selected = overlays
                    .edit
                    .as_ref()
                    .is_some_and(|edit| Some(edit.object) == object && canvas.face.get(index).is_some_and(|face| edit.faces.contains(face)));
                // The render's colour management shows in the rendered view.
                let display = &scene.render.color_management;
                let color = if display.is_standard() { color.to_array() } else { display.apply(color.to_array()) };
                let [r, g, b] = if selected { mix(color, hex(palette::SELECTED), 0.35) } else { color };
                *pixel = [r, g, b, 1.0];
            }
        }
    }
    if overlays.grid {
        draw_grid(&mut canvas, &projector, view, colors.grid);
    }
    if shading == Shading::Wireframe {
        for (id, prepared, world) in &wires {
            let color = if overlays.active == Some(*id) {
                hex(palette::ACTIVE)
            } else if overlays.selected.contains(id) {
                hex(palette::SELECTED)
            } else {
                hex(palette::WIRE)
            };
            draw_edges(&mut canvas, &projector, &prepared.mesh, *world, color, 0.8, false);
        }
    } else {
        // Wires without faces (an unbevelled curve, a lone edge) show in the shaded views too.
        for (id, prepared, world) in wires.iter().filter(|(_, prepared, _)| !prepared.mesh.loose_edges.is_empty()) {
            let color = if overlays.active == Some(*id) {
                hex(palette::ACTIVE)
            } else if overlays.selected.contains(id) {
                hex(palette::SELECTED)
            } else {
                [0.0; 3]
            };
            for [a, b] in &prepared.mesh.loose_edges {
                let (Some(pa), Some(pb)) = (prepared.mesh.positions.get(*a as usize), prepared.mesh.positions.get(*b as usize)) else { continue };
                canvas.line(&projector, world.transform_point3(*pa), world.transform_point3(*pb), color, 1.0, 1, true);
            }
        }
        outline(&mut canvas, overlays);
    }
    peers::outline_peers(&mut canvas, &overlays.peers, &overlays.selected);
    for object in scene.objects.iter().filter(|object| !overlays.hide_extras && !object.hidden && !object.has_geometry()) {
        let Ok(world) = scene.world_matrix(object.id) else { continue };
        if view.camera == Some(object.id) {
            continue;
        }
        let color = if overlays.active == Some(object.id) {
            hex(palette::ACTIVE)
        } else if overlays.selected.contains(&object.id) {
            hex(palette::SELECTED)
        } else {
            hex(palette::WIRE)
        };
        let bones = overlays.bones.as_ref().filter(|bones| bones.object == object.id);
        draw_gizmo(&mut canvas, &projector, scene, object.id, &object.data, world, color, bones, shading != Shading::Wireframe);
    }
    // Force fields and rigid body constraints, on any object.
    for object in scene.objects.iter().filter(|object| !overlays.hide_extras && !object.hidden && object.physics.is_some()) {
        let color = if overlays.active == Some(object.id) {
            hex(palette::ACTIVE)
        } else if overlays.selected.contains(&object.id) {
            hex(palette::SELECTED)
        } else {
            hex(palette::WIRE)
        };
        for [a, b] in scene.physics_lines(object.id) {
            canvas.line(&projector, a, b, color, 0.8, 1, true);
        }
    }
    if let Some(edit) = &overlays.edit
        && let (Some((_, prepared, world)), Ok(object)) = (wires.iter().find(|(id, _, _)| *id == edit.object), scene.object(edit.object))
        && !object.hidden
    {
        draw_edit(&mut canvas, &projector, &prepared.mesh, *world, edit);
    }
    if let Some(curve) = &overlays.curve
        && let Ok(world) = scene.world_matrix(curve.object)
    {
        draw_curve_points(&mut canvas, &projector, curve, world);
    }
    if let Some(caret) = &overlays.caret
        && let Ok(world) = scene.world_matrix(caret.object)
    {
        let bottom = world.transform_point3(caret.at - Vec3::new(0.0, caret.height * 0.25, 0.0));
        let top = world.transform_point3(caret.at + Vec3::new(0.0, caret.height * 0.85, 0.0));
        canvas.line(&projector, bottom, top, hex(palette::ACTIVE), 1.0, 2, false);
    }
    for id in &overlays.selected {
        if let Ok(world) = scene.world_matrix(*id) {
            let color = if overlays.active == Some(*id) { hex(palette::ACTIVE) } else { hex(palette::SELECTED) };
            canvas.dot(&projector, world.transform_point3(Vec3::ZERO), color, 4, false);
        }
    }
    if let Some([x0, y0, x1, y1]) = projector.frame {
        dim_outside(&mut canvas, [x0, y0, x1, y1], colors.outside);
    }
    canvas
}

/// The meshes the viewport draws, in scene order: each visible object's mesh as prepared (edit
/// mode and sculpt show the object's own mesh, sculpt a multiresolution level when one is
/// sculpted, and weight paint the mesh its weights belong to), with its world matrix. The GPU
/// viewport draws the same ones.
pub fn viewport_meshes(scene: &Scene, overlays: &Overlays, cache: &mut MeshCache) -> Vec<(Id, Arc<Prepared>, Mat4)> {
    scene
        .objects
        .iter()
        .filter(|object| !object.hidden)
        .filter_map(|object| Some((object.id, viewport_mesh(scene, object, overlays, cache)?, scene.world_matrix(object.id).ok()?)))
        .collect()
}

/// Whether a drawn mesh keeps light from what is behind it: a wire has no surface to do that with,
/// and would only spread the shadow maps over the place it takes.
pub fn casts_shadow(scene: &Scene, id: Id, mesh: &Prepared) -> bool {
    !mesh.triangles.is_empty() && scene.object(id).is_ok_and(|object| object.casts_shadow)
}

/// The drawn meshes that keep light from what is behind them.
fn shadow_casters(scene: &Scene, meshes: &[(Id, Arc<Prepared>, Mat4)]) -> Vec<(Id, Arc<Prepared>, Mat4)> {
    meshes.iter().filter(|(id, mesh, _)| casts_shadow(scene, *id, mesh)).cloned().collect()
}

/// One object's mesh as the viewport draws it (see [`viewport_meshes`]).
pub fn viewport_mesh(scene: &Scene, object: &kition_scene_model::Object, overlays: &Overlays, cache: &mut MeshCache) -> Option<Arc<Prepared>> {
    // Edit mode and sculpt work on the object's own mesh: show that (one cache entry per
    // object, so asking for the evaluated mesh too would rebuild both every frame).
    let raw = overlays.edit.as_ref().is_some_and(|edit| edit.object == object.id)
        || overlays.sculpt.as_ref().is_some_and(|sculpted| sculpted.object == object.id);
    let level = overlays.sculpt.as_ref().filter(|sculpted| sculpted.object == object.id).and_then(|sculpted| sculpted.mesh.clone());
    let mut prepared = match level {
        Some(mesh) => cache.given(object.id, &mesh),
        None => cache.get(scene, object, raw)?,
    };
    // Weights are per vertex of the object's own mesh: painted on the deformed surface while
    // its modifiers keep the vertices (an armature), else on the mesh itself.
    if let Some(painted) = overlays.weights.as_ref().filter(|painted| painted.object == object.id)
        && prepared.mesh.positions.len() != painted.weights.len()
        && let Some(own) = cache.get(scene, object, true)
    {
        prepared = own;
    }
    Some(prepared)
}

/// The shadow maps the material viewport gives its lights (in the scene's order of visible
/// lights), as plans: the GPU viewport draws them itself.
pub fn viewport_shadow_plans(scene: &Scene, casters: &[(Id, Arc<Prepared>, Mat4)]) -> Vec<Option<shadow::ShadowPlan>> {
    let lights = Lights::of(scene, false);
    let casters = &shadow_casters(scene, casters);
    if casters.is_empty() {
        return lights.lights.iter().map(|_| None).collect();
    }
    let bounds = casters.iter().fold(kition_scene_model::Bounds::EMPTY, |bounds, (_, prepared, world)| bounds.union(prepared.mesh.bounds(*world)));
    let posed: Vec<(Arc<Prepared>, Mat4)> = casters.iter().map(|(_, prepared, world)| (Arc::clone(prepared), *world)).collect();
    lights
        .lights
        .iter()
        .map(|light| {
            shadow::ShadowPlan::new(
                light.kind,
                light.position,
                light.direction,
                light.spot_size,
                light.radius,
                if light.kind == LightKind::Sun { shadow::sun_bounds(&posed, light.direction) } else { bounds },
                VIEWPORT_SHADOW_SIZE,
                VIEWPORT_SHADOW_TAPS,
            )
        })
        .collect()
}

/// Curve edit mode's points: handles as lines to small dots, points as larger dots, selected
/// ones orange; drawn over the surface.
fn draw_curve_points(canvas: &mut Canvas, projector: &Projector, curve: &CurveOverlay, world: Mat4) {
    let (selected, wire, handle) = (hex(palette::SELECTED), hex(palette::WIRE), hex(0x7a_7a_82));
    for point in &curve.points {
        let co = world.transform_point3(point.co);
        if let Some((left, right)) = point.handles {
            for (end, chosen) in [(left, point.selected[1]), (right, point.selected[2])] {
                let end = world.transform_point3(end);
                canvas.line(projector, co, end, if chosen { selected } else { handle }, 0.9, 1, false);
                canvas.dot(projector, end, if chosen { selected } else { handle }, 4, false);
            }
        }
        canvas.dot(projector, co, if point.selected[0] { selected } else { wire }, 6, false);
    }
}

/// Renders the scene through its camera at the render size, `samples` × `samples` per pixel,
/// with shadows and ambient occlusion.
pub fn render_camera(scene: &Scene, samples: u32) -> Result<Canvas, String> {
    render_camera_with(scene, &RenderOptions { samples, ..RenderOptions::default() })
}

/// Renders the scene through its camera at the render size.
pub fn render_camera_with(scene: &Scene, options: &RenderOptions) -> Result<Canvas, String> {
    render_camera_cached(scene, options, &mut MeshCache::new())
}

/// [`render_camera_with`] with meshes kept in `cache` between pictures.
pub fn render_camera_cached(scene: &Scene, options: &RenderOptions, cache: &mut MeshCache) -> Result<Canvas, String> {
    render_camera_light(scene, options, cache, false, None)
}

/// [`render_camera_cached`], keeping light brighter than white and the depth, object and
/// face of the nearest sample in each pixel. Filtered reconstruction precedes the
/// display transform. The default box average keeps the per-sample display transform.
pub fn render_camera_passes(scene: &Scene, options: &RenderOptions, cache: &mut MeshCache) -> Result<Canvas, String> {
    render_camera_light(scene, options, cache, true, None)
}

/// [`render_camera_cached`] (or, with `hdr`, [`render_camera_passes`]) with the samples drawn by
/// `painter`, where it can.
pub fn render_camera_by(
    scene: &Scene,
    options: &RenderOptions,
    cache: &mut MeshCache,
    hdr: bool,
    painter: &dyn painter::Painter,
) -> Result<Canvas, String> {
    render_camera_light(scene, options, cache, hdr, Some(painter))
}

fn render_camera_light(
    scene: &Scene,
    options: &RenderOptions,
    cache: &mut MeshCache,
    hdr: bool,
    painter: Option<&dyn painter::Painter>,
) -> Result<Canvas, String> {
    let camera = scene.camera.ok_or("the scene has no camera")?;
    let view = view::camera_view(scene, camera).ok_or("the scene camera is not a camera")?;
    let samples = options.samples.clamp(1, 4);
    let (width, height) = (scene.render.width, scene.render.height);
    let (big_width, big_height) = (width.saturating_mul(samples), height.saturating_mul(samples));
    let projector = view.fit(big_width, big_height, width, height);
    let background = scene.world.color * scene.world.strength;
    cache.retain(scene);
    let shown: Vec<_> =
        scene.objects.iter().filter(|object| !object.hidden).filter_map(|object| Some((object, scene.world_matrix(object.id).ok()?))).collect();
    let objects: Vec<_> = shown.iter().map(|(object, _)| *object).collect();
    let prepared = cache.get_all(scene, &objects);
    let meshes: Vec<(&kition_scene_model::Object, Arc<Prepared>, Mat4)> =
        shown.into_iter().zip(prepared).filter_map(|((object, world), prepared)| Some((object, prepared?, world))).collect();
    let camera_at = view.view.inverse();
    cache.programs.gather(scene, meshes.iter().filter_map(|(object, _, _)| object.material));
    let surfaces: Vec<Surface> =
        meshes.iter().map(|(object, prepared, world)| Surface::drawn(scene, object.material, prepared, *world, camera_at, cache)).collect();
    let mut lights = Lights::of(scene, true);
    lights.sample_grid = samples;
    lights.environment = cache.environment(scene);
    let casters: Vec<(Id, Arc<Prepared>, Mat4)> = meshes.iter().map(|(object, prepared, world)| (object.id, Arc::clone(prepared), *world)).collect();
    let settings = scene.render.ambient_occlusion;
    let occluded = options.ambient_occlusion && settings.enabled && !meshes.is_empty();
    let viewer = options.shadows.then(|| {
        let nearest =
            if lights.lights.iter().any(|light| light.kind == LightKind::Sun) { nearest_depth(&view, width, height, &casters) } else { 0.0 };
        shadow::Viewer::new(&view.fit(width, height, width, height), height, nearest)
    });
    let finish = Finish { scene, view: &view, meshes: &meshes, surfaces: &surfaces, samples, hdr };
    if let Some(painter) = painter.filter(|_| !occluded)
        && !local::reflective(scene, &meshes, &surfaces, cache)
        && let Some(picture) = painter::picture(scene, &meshes, &surfaces, &lights, &projector, samples, viewer.as_ref())
        && let Some(canvas) = painter.paint(&picture)
    {
        return Ok(finish.of(canvas, None, None));
    }
    if let Some(viewer) = viewer {
        let clouds = |id: Id| scene.render.landscape && scene.object(id).is_ok_and(|object| landscape::is_cloud(scene, object));
        let grounded: Vec<_> = casters.iter().filter(|(id, _, _)| !clouds(*id)).cloned().collect();
        let worn: HashMap<Id, &Surface> = casters.iter().map(|(id, _, _)| *id).zip(&surfaces).collect();
        lights.cast_shadows(scene, &grounded, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS, Some((&viewer, &worn)), cache);
    }
    let eye = projector.eye();
    let studio = Studio::new(&projector);
    // What the materials' nodes let through counts here.
    let order = see_through_last(&casters, eye, |index| surfaces.get(index).is_some_and(Surface::see_through));
    // The landscape paints its sky last. Until then alpha holds how much of each pixel is covered,
    // so that an edge mixes with that sky.
    let painted_sky = scene.render.landscape && !scene.world.is_pictured();
    let sky = if painted_sky { [0.0; 4] } else { [background.x, background.y, background.z, 1.0] };
    let mut canvas = Canvas::new(big_width, big_height, sky);
    // Ambient occlusion needs the depth picture first: draw depth, estimate, then shade.
    let mut bounce_distance = None;
    // Nodes take longer to work out than which surface is nearest: only that one's are.
    let depth_first = occluded || surfaces.iter().any(|surface| surface.graph.is_some() && !surface.see_through());
    if depth_first {
        let cutout = |surface: &Surface| surface.alpha_mode == kition_scene_model::AlphaMode::Clip;
        let mut lanes = Lanes::new(big_width, big_height, samples, false, |_, _| Room::default());
        // Only what hides the world gives occlusion.
        let hiding = meshes.iter().zip(&surfaces).enumerate().filter(|(_, (_, surface))| !surface.see_through());
        let turns = hiding.map(|(index, ((object, prepared, world), surface))| Turn {
            placed: Placed::new(&projector, prepared, *world, object.id, !cutout(surface) && !surface.one_sided, false),
            index,
            see_through: false,
        });
        lanes.draw(&mut canvas, &projector, turns, |room, index, fragment| {
            let alpha = match surfaces.get(index) {
                Some(surface) if surface.missing(&fragment, eye, room) => 0.0,
                Some(surface) if cutout(surface) => surface.coverage(&surface.at(&fragment, eye, &mut Around::dark(room)), &fragment, eye),
                _ => 1.0,
            };
            [0.0, 0.0, 0.0, alpha]
        });
    }
    let occlusion = if occluded {
        let boxes = parallel::map(&meshes, 1, |(object, prepared, world)| (object.id, prepared.mesh.bounds(*world)));
        let boxes: HashMap<Id, Bounds> = boxes.into_iter().filter(|(_, bounds)| !bounds.is_empty()).collect();
        let radius = settings.distance_for(scene.bounds_with(None, |object, _| boxes.get(&object.id).copied()).size().length());
        let mut occlusion = ao::occlusion(&canvas.depth, &projector, samples, width, height, radius);
        for factor in &mut occlusion.factor {
            *factor = settings.weaken(*factor);
        }
        if options.shadows && occlusion.factor.iter().any(|&factor| factor < 1.0) && lights.lights.iter().any(|light| light.power.max_element() > 0.0)
        {
            bounce_distance = Some(radius);
        }
        Some(occlusion)
    } else {
        None
    };
    // Cloth with a pattern cut out of it, a figure whose outline fades: where such a surface is whole,
    // nothing behind it is worked out either. The air of a landscape stands behind what is see-through.
    let hides = |index: usize| surfaces.get(index).is_some_and(Surface::hides_in_places);
    let whole_places = !scene.render.landscape && (0..meshes.len()).any(hides);
    if whole_places {
        let mut lanes = Lanes::new(big_width, big_height, samples, false, |_, _| Room::default());
        // The nearest first: what it hides is not looked at.
        let nearest = order.iter().rev().copied().filter(|index| hides(*index));
        let turns = nearest.filter_map(|index| Some((index, meshes.get(index)?))).map(|(index, (object, prepared, world))| Turn {
            placed: Placed::new(&projector, prepared, *world, object.id, false, false),
            index,
            see_through: false,
        });
        lanes.draw(&mut canvas, &projector, turns, |room, index, fragment| {
            let graph = surfaces.get(index).and_then(|surface| surface.graph.as_ref());
            let towards = (eye - fragment.position).normalize_or_zero();
            [0.0, 0.0, 0.0, graph.map_or(0.0, |graph| f32::from(u8::from(graph.there(&fragment, towards, &mut room.scratch) >= 1.0)))]
        });
    }
    if depth_first || whole_places {
        // The colour pass tests strictly nearer depths. Admit the winning sample
        // once and reject hidden surfaces before evaluating materials and shadows.
        for z in &mut canvas.depth {
            *z = z.next_up();
        }
        canvas.color.fill(sky);
    }
    if let Some(environment) = &lights.environment {
        fill_environment(&mut canvas, &projector, environment);
    }
    let terrain = scene.render.landscape.then(|| Arc::new(landscape::Terrain::gather(scene, &meshes)));
    let reflections = local::Reflections::build(scene, &meshes, &surfaces, cache, &projector, samples, bounce_distance, terrain.clone());
    let mut rays = reflections.as_ref().map(|near| near.rays(&projector, samples));
    let whole = reflections.as_ref().is_some_and(|near| !near.divisible);
    let mut lanes = Lanes::new(big_width, big_height, samples, whole, |first, rows| Stroke {
        terms: Terms::default(),
        rays: rays.as_ref().map(|rays| rays.strip(first, rows)),
        room: Room::default(),
    });
    let brushes: Vec<_> = meshes.iter().map(|(object, _, world)| brushing(scene, object.material, *world)).collect();
    // Which meshes are lit along their texture coordinates.
    let turned: Vec<bool> = surfaces
        .iter()
        .zip(&brushes)
        .map(|(surface, brush)| {
            surface.normal_texture.is_some() || surface.graph.as_ref().is_some_and(|graph| graph.look.program.follows_tangent()) || brush.is_some()
        })
        .collect();
    let turning: Vec<_> = meshes.iter().zip(&turned).filter(|(_, turned)| **turned).map(|((_, prepared, _), _)| prepared).collect();
    parallel::map(&turning, 1, |prepared| prepared.triangle_tangents().len());
    // The landscape paints its air last too: what is see-through waits for it, each in the air of its own distance.
    let sight = landscape::Sight::new(&view.fit(width, height, width, height), width, height);
    let air = |slot: usize, depth: f32, object: Id, [r, g, b]: [f32; 3]| {
        let (light, across) = (Vec3::new(r, g, b), big_width.max(1) as usize);
        let [x, y] = [slot % across, slot / across].map(|place| (place as f32 + 0.5) / samples as f32);
        terrain.as_deref().map_or(light, |terrain| terrain.before(&sight, x, y, depth, object, light)).to_array()
    };
    let mut veil = (scene.render.landscape && surfaces.iter().any(Surface::see_through)).then(|| Canvas::new(big_width, big_height, [0.0; 4]));
    // A final render lights every pixel: a point light's falloff and angle change across a flat
    // face too (the viewport works a flat face out once).
    let place = |index: usize| {
        let (object, prepared, world) = meshes.get(index)?;
        let placed = Placed::new(&projector, prepared, *world, object.id, false, turned.get(index).copied().unwrap_or(false));
        Some(Turn { placed, index, see_through: surfaces.get(index)?.see_through() })
    };
    let shade = |Stroke { terms, rays, room }: &mut Stroke, index: usize, fragment: Fragment| {
        let (Some(surface), Some((_, prepared, _))) = (surfaces.get(index), meshes.get(index)) else { return [0.0; 4] };
        if surface.absent(&fragment, eye) {
            return [0.0; 4];
        }
        let brush = brushes.get(index).and_then(Option::as_ref);
        let fibre = prepared.mesh.hair_ribbons && surface.normal_texture.is_none() && surface.graph.is_none() && brush.is_none();
        let mut local = rays.as_mut().filter(|_| !surface.see_through());
        let ambient = occlusion.as_ref().map_or(1.0, |occlusion| occlusion.at(fragment.x, fragment.y, samples));
        let lit_by = LitBy { scene, lights: &lights, studio: &studio, ambient };
        let mut point = surface.at(&fragment, eye, &mut Around { lit_by: Some(lit_by), room });
        let covered = surface.coverage(&point, &fragment, eye);
        if covered <= 0.0 {
            return [0.0; 4];
        }
        let shaded = if fibre { rounded_strand(fragment, eye) } else { surface.bend(fragment, eye, &mut point, samples) };
        if ambient < 1.0
            && let Some(rays) = &mut local
        {
            rays.bounce(&lights, eye, shaded, &point, ambient);
        }
        lights.terms(scene, &studio, eye, shaded, &point, terms, local.map(|rays| (rays, ambient)), brush);
        let [r, g, b] = lights.resolve(terms, fragment, ambient);
        [r, g, b, covered]
    };
    for turn in 0.. {
        // What is opaque is drawn once, what is see-through again while samples of it are left.
        let drawn = order.iter().copied().filter(|index| turn == 0 || surfaces.get(*index).is_some_and(Surface::see_through));
        if let Some(rays) = &mut rays {
            for (turn, surface) in drawn.filter_map(|index| place(index).zip(surfaces.get(index))) {
                if turn.see_through {
                    lanes.draw(&mut canvas, &projector, [turn], shade);
                    continue;
                }
                rays.begin(surface);
                for rays in lanes.lanes.iter_mut().filter_map(|lane| lane.state.rays.as_mut()) {
                    rays.begin(surface);
                }
                lanes.draw(&mut canvas, &projector, [turn], shade);
                for strip in lanes.lanes.iter_mut().filter_map(|lane| lane.state.rays.as_mut()) {
                    rays.join(strip);
                }
                rays.finish(&mut canvas);
            }
        } else {
            lanes.draw(&mut canvas, &projector, drawn.filter_map(place), shade);
        }
        if !lanes.resolve(&mut canvas, veil.as_mut(), &air)? {
            break;
        }
    }
    Ok(finish.of(canvas, veil, terrain))
}

/// What is done to a picture once its samples are drawn.
struct Finish<'a> {
    scene: &'a Scene,
    view: &'a view::CameraView,
    meshes: &'a [(&'a kition_scene_model::Object, Arc<Prepared>, Mat4)],
    surfaces: &'a [Surface],
    samples: u32,
    hdr: bool,
}

impl Finish<'_> {
    /// The picture of these samples, with the see-through layers and the air of a landscape.
    fn of(&self, canvas: Canvas, veil: Option<Canvas>, terrain: Option<Arc<landscape::Terrain>>) -> Canvas {
        let &Self { scene, view, meshes, surfaces, samples, hdr } = self;
        let (width, height) = (scene.render.width, scene.render.height);
        let display = (!hdr).then_some(&scene.render.color_management);
        let lens = dof::Lens::new(scene, view);
        let size = scene.render.filter_scale;
        let shutter = motion::Shutter::open(scene, meshes, |index| surfaces.get(index).is_some_and(Surface::see_through), width, height);
        if !scene.render.landscape && lens.is_none() && shutter.is_none() && size <= 0.0 {
            return downsample(canvas, samples, display, 0.);
        }
        let mut image = downsample(canvas, samples, None, size);
        if let Some(terrain) = terrain.as_deref() {
            let veil = veil.map(|canvas| downsample(canvas, samples, None, size));
            landscape::finish(scene, &mut image, veil.as_ref(), &view.fit(width, height, width, height), terrain);
        }
        if let Some(shutter) = shutter {
            shutter.blur(&mut image, &view.fit(width, height, width, height));
        }
        if let Some(lens) = lens {
            lens.apply(&mut image);
        }
        if let Some(display) = display {
            apply_display(&mut image, display);
        }
        image
    }
}

/// The depth of the nearest thing in a camera's picture, read from a small one.
fn nearest_depth(view: &view::CameraView, width: u32, height: u32, casters: &[(Id, Arc<Prepared>, Mat4)]) -> f32 {
    let scale = (128.0 / width.max(height).max(1) as f32).min(1.0);
    let (across, down) = (((width as f32 * scale) as u32).max(1), ((height as f32 * scale) as u32).max(1));
    let projector = view.fit(across, down, width, height);
    let mut canvas = Canvas::new(across, down, [0.0; 4]);
    let mut lanes = Lanes::new(across, down, 1, false, |_, _| f32::INFINITY);
    let forward = projector.view.row(2);
    let turns = casters.iter().map(|(id, prepared, world)| Turn {
        placed: Placed::new(&projector, prepared, *world, *id, false, false),
        index: 0,
        see_through: false,
    });
    lanes.draw(&mut canvas, &projector, turns, |nearest, _, fragment| {
        *nearest = nearest.min(-forward.dot(fragment.position.extend(1.0)));
        [0.0; 4]
    });
    let nearest = lanes.lanes.iter().map(|lane| lane.state).fold(f32::INFINITY, f32::min);
    if nearest.is_finite() { nearest } else { 0.0 }
}

/// What a strip of the picture needs to light its points, kept so that nothing is allocated for each.
struct Stroke<'a> {
    terms: Terms,
    rays: Option<local::Rays<'a>>,
    room: Room,
}

/// Room to work out a surface's nodes in, kept from point to point.
#[derive(Debug, Default)]
pub(crate) struct Room {
    terms: Terms,
    scratch: kition_scene_shader::Scratch,
}

/// The light nodes ask for when they make a colour of what a surface sends to the viewer.
pub(crate) struct LitBy<'a> {
    scene: &'a Scene,
    lights: &'a Lights,
    studio: &'a Studio,
    ambient: f32,
}

impl LitBy<'_> {
    /// The light the part of a surface that is there sends to `eye` from a fragment.
    fn sent(&self, flat: &kition_scene_shader::Flat, fragment: &Fragment, eye: Vec3, terms: &mut Terms) -> Vec3 {
        let point = SurfacePoint::of(flat, fragment, Default::default());
        let mut shaded = *fragment;
        if point.bent != Vec3::ZERO {
            shaded.normal = turned(fragment.normal, point.bent, eye - fragment.position);
        }
        self.lights.terms(self.scene, self.studio, eye, shaded, &point, terms, None, None);
        Vec3::from(self.lights.resolve(terms, shaded, self.ambient)) * point.alpha
    }
}

/// What is around a point whose nodes are evaluated: the light there (none where only the shape
/// matters) and room to work in.
pub(crate) struct Around<'a> {
    lit_by: Option<LitBy<'a>>,
    room: &'a mut Room,
}

impl<'a> Around<'a> {
    fn dark(room: &'a mut Room) -> Self {
        Self { lit_by: None, room }
    }
}

/// The order to draw objects in: opaque ones first, then those `clear` (blended alpha,
/// glass) from the farthest to the nearest, so each blends over what is behind it.
fn see_through_last(meshes: &[(Id, Arc<Prepared>, Mat4)], eye: Vec3, mut clear: impl FnMut(usize) -> bool) -> Vec<usize> {
    let mut opaque = Vec::new();
    let mut last: Vec<(f32, usize)> = Vec::new();
    for (index, (_, prepared, world)) in meshes.iter().enumerate() {
        if clear(index) {
            let centre = prepared.mesh.bounds(*world).center();
            last.push((centre.distance_squared(eye), index));
        } else {
            opaque.push(index);
        }
    }
    last.sort_by(|a, b| b.0.total_cmp(&a.0));
    opaque.extend(last.into_iter().map(|(_, index)| index));
    opaque
}

/// Paints the world image behind everything: each pixel the world's radiance along its ray.
fn fill_environment(canvas: &mut Canvas, projector: &Projector, environment: &environment::Environment) {
    let inverse = projector.view_projection().inverse();
    let (width, height) = (canvas.width.max(1) as f32, canvas.height.max(1) as f32);
    let Canvas { width: across, color, depth, .. } = canvas;
    let across = *across as usize;
    parallel::rows(color, across, |y, row| {
        for (x, pixel) in row.iter_mut().enumerate() {
            if depth.get(y * across + x).is_some_and(|z| z.is_finite()) {
                continue;
            }
            let ndc_x = (x as f32 + 0.5) / width * 2.0 - 1.0;
            let ndc_y = 1.0 - (y as f32 + 0.5) / height * 2.0;
            let near = inverse * glam::Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
            let far = inverse * glam::Vec4::new(ndc_x, ndc_y, 0.5, 1.0);
            let direction = (far.truncate() / far.w - near.truncate() / near.w).normalize_or_zero();
            let radiance = environment.radiance(direction);
            *pixel = [radiance.x, radiance.y, radiance.z, 1.0];
        }
    });
}

/// What is under pixel (`x`, `y`) of a drawn viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub object: Id,
    pub face: u32,
}

/// The object and face drawn at a pixel, if any.
pub fn hit(canvas: &Canvas, x: u32, y: u32) -> Option<Hit> {
    if x >= canvas.width || y >= canvas.height {
        return None;
    }
    let slot = y as usize * canvas.width as usize + x as usize;
    let object = canvas.object.get(slot).copied().filter(|id| *id != NONE)?;
    Some(Hit { object, face: canvas.face.get(slot).copied().unwrap_or(NONE) })
}

/// The visible object whose origin is drawn nearest pixel (`x`, `y`), within `radius` pixels
/// (Ctrl+click picks by the origin rather than the surface).
pub fn pick_origin(scene: &Scene, projector: &Projector, x: f32, y: f32, radius: f32) -> Option<Id> {
    let mut best: Option<(f32, Id)> = None;
    for object in scene.objects.iter().filter(|object| !object.hidden) {
        let Some((screen, _)) = origin_on_screen(scene, projector, object.id) else { continue };
        let distance = (screen.x - x).hypot(screen.y - y);
        if distance <= radius && best.is_none_or(|(nearest, _)| distance < nearest) {
            best = Some((distance, object.id));
        }
    }
    best.map(|(_, id)| id)
}

/// An object's origin on the screen (and its clip position), unless it is behind the eye.
fn origin_on_screen(scene: &Scene, projector: &Projector, id: Id) -> Option<(Vec3, Vec4)> {
    let world = scene.world_matrix(id).ok()?;
    let clip = projector.view_projection() * world.transform_point3(Vec3::ZERO).extend(1.0);
    if clip.w <= 0.0 || clip.z < 0.0 {
        return None;
    }
    Some((projector.to_screen(clip), clip))
}

/// Draws a mesh with one value per vertex carried in each corner's texture coordinate (x), for
/// weight paint.
fn draw_mesh_weights(
    canvas: &mut Canvas,
    projector: &Projector,
    prepared: &Prepared,
    world: Mat4,
    id: Id,
    values: &[f32],
    hidden: &[bool],
    shade: &mut dyn FnMut(Fragment, u32) -> [f32; 4],
) {
    let mesh = &prepared.mesh;
    let matrix = projector.view_projection() * world;
    let eye_matrix = projector.view * world;
    let normal_matrix = Mat3::from_mat4(world).inverse().transpose();
    let flat_normals: Vec<Vec3> = prepared.face_normals.iter().map(|normal| (normal_matrix * *normal).normalize_or_zero()).collect();
    let smooth_normals: Vec<Vec3> = prepared.vertex_normals.iter().map(|normal| (normal_matrix * *normal).normalize_or_zero()).collect();
    let eye = projector.eye();
    let view_direction = Mat3::from_mat4(projector.view.inverse()) * Vec3::NEG_Z;
    for (number, (triangle, face)) in prepared.triangles.iter().enumerate() {
        if hidden.get(*face as usize).copied().unwrap_or(false) {
            continue;
        }
        let flat = flat_normals.get(*face as usize).copied().unwrap_or(Vec3::Z);
        let corner = |index: u32| -> Option<Corner> {
            let slot = index as usize;
            let point = *mesh.positions.get(slot)?;
            let normal = if mesh.smooth { smooth_normals.get(slot).copied().unwrap_or(flat) } else { flat };
            Some(Corner {
                clip: matrix * point.extend(1.0),
                depth: -eye_matrix.transform_point3(point).z,
                position: world.transform_point3(point),
                normal,
                uv: Vec2::new(values.get(slot).copied().unwrap_or(0.0), 0.0),
                tangent: Vec4::ZERO,
            })
        };
        let (Some(mut a), Some(mut b), Some(mut c)) = (corner(triangle[0]), corner(triangle[1]), corner(triangle[2])) else { continue };
        if let Some(normals) = prepared.split_normals.get(number) {
            let turn = |normal: Vec3| (normal_matrix * normal).normalize_or_zero();
            (a.normal, b.normal, c.normal) = (turn(normals[0]), turn(normals[1]), turn(normals[2]));
        }
        if prepared.closed {
            let toward = if projector.perspective { a.position - eye } else { view_direction };
            if flat.dot(toward) > 0.0 {
                continue;
            }
        }
        let face = *face;
        canvas.triangle(projector, [a, b, c], id, face, false, &mut |fragment| shade(fragment, face));
    }
}

fn draw_edges(canvas: &mut Canvas, projector: &Projector, mesh: &Mesh, world: Mat4, color: [f32; 3], alpha: f32, depth_test: bool) {
    for [a, b] in mesh.edges() {
        let (Some(pa), Some(pb)) = (mesh.positions.get(a as usize), mesh.positions.get(b as usize)) else { continue };
        canvas.line(projector, world.transform_point3(*pa), world.transform_point3(*pb), color, alpha, 1, depth_test);
    }
}

fn draw_edit(canvas: &mut Canvas, projector: &Projector, mesh: &Mesh, world: Mat4, edit: &EditOverlay) {
    let selected = hex(palette::SELECTED);
    for [a, b] in mesh.edges() {
        let (Some(pa), Some(pb)) = (mesh.positions.get(a as usize), mesh.positions.get(b as usize)) else { continue };
        let on = edit.vertices.contains(&a) && edit.vertices.contains(&b);
        canvas.line(
            projector,
            world.transform_point3(*pa),
            world.transform_point3(*pb),
            if on { selected } else { hex(palette::WIRE) },
            1.0,
            1,
            true,
        );
    }
    for (index, point) in mesh.positions.iter().enumerate() {
        let on = edit.vertices.contains(&u32::try_from(index).unwrap_or(u32::MAX));
        canvas.dot(projector, world.transform_point3(*point), if on { selected } else { hex(palette::EDIT_VERTEX) }, if on { 5 } else { 4 }, true);
    }
}

/// A ground grid on z = 0 whose spacing follows the zoom, with the X and Y axes drawn in colour.
fn draw_grid(canvas: &mut Canvas, projector: &Projector, view: &ViewState, grid: [f32; 3]) {
    let scale = 10f32.powf((view.distance / 4.0).max(0.01).log10().floor());
    let lines = 40;
    let extent = scale * lines as f32;
    let centre = (view.target / scale).round() * scale;
    for step in -lines..=lines {
        let offset = step as f32 * scale;
        let (x, y) = (centre.x + offset, centre.y + offset);
        let fade = 1.0 - (offset.abs() / extent).powi(2);
        let alpha = 0.55 * fade;
        if x.abs() > scale * 0.01 {
            canvas.line(projector, Vec3::new(x, centre.y - extent, 0.0), Vec3::new(x, centre.y + extent, 0.0), grid, alpha, 1, true);
        }
        if y.abs() > scale * 0.01 {
            canvas.line(projector, Vec3::new(centre.x - extent, y, 0.0), Vec3::new(centre.x + extent, y, 0.0), grid, alpha, 1, true);
        }
    }
    canvas.line(projector, Vec3::new(centre.x - extent, 0.0, 0.0), Vec3::new(centre.x + extent, 0.0, 0.0), hex(palette::AXIS_X), 0.9, 1, true);
    canvas.line(projector, Vec3::new(0.0, centre.y - extent, 0.0), Vec3::new(0.0, centre.y + extent, 0.0), hex(palette::AXIS_Y), 0.9, 1, true);
}

/// Line drawings for objects without a surface.
fn draw_gizmo(
    canvas: &mut Canvas,
    projector: &Projector,
    scene: &Scene,
    id: Id,
    data: &ObjectData,
    world: Mat4,
    color: [f32; 3],
    bones: Option<&BoneOverlay>,
    fills: bool,
) {
    if let ObjectData::Armature(armature) = data {
        // Bones are drawn where their constraints put them.
        let posed = kition_scene_model::constraints::bone_matrices(scene, id, 0);
        let mut marks = armature_marks(scene, armature, &posed, world, color, bones);
        if !fills {
            marks.fills.clear();
        }
        draw_marks(canvas, projector, &marks);
        return;
    }
    for [a, b] in gizmo_segments(scene, data) {
        canvas.line(projector, world.transform_point3(a), world.transform_point3(b), color, 1.0, 1, true);
    }
}

/// The lines an object without a surface is drawn with, in its own space: a camera's pyramid to
/// its frame one unit in front with a triangle marking up, a light's three rings (and its direction
/// for a sun, spot or area light), an empty's axes, a lattice's cage. Other objects have none.
pub fn gizmo_segments(scene: &Scene, data: &ObjectData) -> Vec<[Vec3; 2]> {
    let mut lines = Vec::new();
    let mut line = |a: Vec3, b: Vec3| lines.push([a, b]);
    match data {
        ObjectData::Camera(camera) => {
            // A pyramid to the frame one unit in front, with a triangle marking up.
            let aspect = scene.render.width.max(1) as f32 / scene.render.height.max(1) as f32;
            let (w, h) = camera.frame_half_size(aspect);
            let corners = [Vec3::new(-w, -h, -1.0), Vec3::new(w, -h, -1.0), Vec3::new(w, h, -1.0), Vec3::new(-w, h, -1.0)];
            for (index, corner) in corners.iter().enumerate() {
                let next = corners.get((index + 1) % 4).copied().unwrap_or(*corner);
                line(*corner, next);
                let apex = if camera.orthographic { Vec3::new(corner.x, corner.y, 0.0) } else { Vec3::ZERO };
                line(apex, *corner);
            }
            line(Vec3::new(-w * 0.6, h * 1.1, -1.0), Vec3::new(0.0, h * 1.6, -1.0));
            line(Vec3::new(0.0, h * 1.6, -1.0), Vec3::new(w * 0.6, h * 1.1, -1.0));
            line(Vec3::new(w * 0.6, h * 1.1, -1.0), Vec3::new(-w * 0.6, h * 1.1, -1.0));
        }
        ObjectData::Light(light) => {
            let segments = 16;
            let radius = 0.2;
            let axes = [(Vec3::X, Vec3::Y), (Vec3::X, Vec3::Z), (Vec3::Y, Vec3::Z)];
            for (u, v) in axes {
                for step in 0..segments {
                    let a = std::f32::consts::TAU * step as f32 / segments as f32;
                    let b = std::f32::consts::TAU * (step + 1) as f32 / segments as f32;
                    line((u * a.cos() + v * a.sin()) * radius, (u * b.cos() + v * b.sin()) * radius);
                }
            }
            match light.kind {
                LightKind::Sun | LightKind::Spot | LightKind::Area => line(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.5)),
                LightKind::Point => {}
            }
        }
        ObjectData::Empty { size } => {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                line(-axis * *size, axis * *size);
            }
        }
        ObjectData::Lattice(lattice) => {
            for (a, b) in lattice.edges() {
                if let (Some(a), Some(b)) = (lattice.points.get(a), lattice.points.get(b)) {
                    line(*a, *b);
                }
            }
        }
        ObjectData::Mesh(_) | ObjectData::Armature(_) | ObjectData::Curve(_) | ObjectData::Text(_) | ObjectData::Surface(_) => {}
    }
    lines
}

/// Draws an armature's marks: the custom shapes' faces (depth-tested, not picked), then the
/// lines, then the dots over everything.
fn draw_marks(canvas: &mut Canvas, projector: &Projector, marks: &ArmatureMarks) {
    for (corners, shade) in &marks.fills {
        let corners = corners.map(|position| Corner {
            clip: projector.view_projection() * position.extend(1.0),
            depth: -(projector.view.transform_point3(position)).z,
            position,
            normal: Vec3::ZERO,
            uv: Vec2::ZERO,
            tangent: Vec4::ZERO,
        });
        canvas.triangle(projector, corners, draw::KEEP, draw::KEEP, true, &mut |_| [shade[0], shade[1], shade[2], 1.0]);
    }
    for ([a, b], shade) in &marks.lines {
        canvas.line(projector, *a, *b, *shade, 1.0, 1, !marks.front);
    }
    for (point, shade) in &marks.dots {
        canvas.dot(projector, *point, *shade, 4, false);
    }
}

/// What an armature draws, in world space: lines and filled triangles in their colours, and
/// dots at heads and tails while it is edited or posed (`front`: drawn over everything).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArmatureMarks {
    pub lines: Vec<([Vec3; 2], [f32; 3])>,
    /// Faces of custom shapes not drawn as wires, depth-tested.
    pub fills: Vec<([Vec3; 3], [f32; 3])>,
    pub dots: Vec<(Vec3, [f32; 3])>,
    pub front: bool,
}

/// The fill of a custom shape's faces: its line colour over a light grey.
pub fn shape_fill(line: [f32; 3]) -> [f32; 3] {
    mix(line, hex(palette::SHAPE_FILL), 0.7)
}

/// The marks of an armature (object matrix `world`, bones `posed`): octahedra from head to
/// tail, or a bone's custom shape (the shape object's mesh, its edges and, unless drawn as
/// wire, its faces) outside edit mode. `color` is the armature's own colour; the bones of the
/// armature being edited or posed take the selection's colours instead.
pub fn armature_marks(
    scene: &Scene,
    armature: &kition_scene_model::Armature,
    posed: &std::collections::BTreeMap<String, Mat4>,
    world: Mat4,
    color: [f32; 3],
    overlay: Option<&BoneOverlay>,
) -> ArmatureMarks {
    let mut marks = ArmatureMarks { front: overlay.is_some(), ..ArmatureMarks::default() };
    let editing = overlay.is_some_and(|overlay| !overlay.pose);
    for bone in &armature.bones {
        let matrix = if editing { bone.rest_matrix() } else { posed.get(&bone.name).copied().unwrap_or_else(|| bone.rest_matrix()) };
        let length = bone.length();
        let shade = match overlay {
            Some(overlay) if overlay.active.as_deref() == Some(bone.name.as_str()) => hex(palette::ACTIVE),
            Some(overlay) if overlay.selected.contains(&bone.name) => hex(palette::SELECTED),
            Some(_) => hex(palette::WIRE),
            None => color,
        };
        let to_world = world * matrix;
        let point = |x: f32, y: f32, z: f32| to_world.transform_point3(Vec3::new(x, y, z));
        let (head, tail) = (point(0.0, 0.0, 0.0), point(0.0, length, 0.0));
        let shaped =
            bone.shape.as_ref().filter(|_| !editing).and_then(|shape| Some((shape, scene.object(shape.object).ok()?.evaluated_mesh(scene)?)));
        if let Some((shape, mesh)) = shaped {
            let place = world * shape.matrix(matrix, length);
            let at = |vertex: u32| mesh.positions.get(vertex as usize).map(|point| place.transform_point3(*point));
            if !shape.wire {
                let fill = shape_fill(shade);
                for face in &mesh.faces {
                    let Some(first) = face.first().and_then(|vertex| at(*vertex)) else { continue };
                    for pair in face.windows(2).skip(1) {
                        if let [b, c] = pair
                            && let (Some(b), Some(c)) = (at(*b), at(*c))
                        {
                            marks.fills.push(([first, b, c], fill));
                        }
                    }
                }
            }
            for [a, b] in mesh.edges() {
                if let (Some(a), Some(b)) = (at(a), at(b)) {
                    marks.lines.push(([a, b], shade));
                }
            }
        } else {
            let waist = length * 0.1;
            let ring = [point(waist, waist, 0.0), point(0.0, waist, waist), point(-waist, waist, 0.0), point(0.0, waist, -waist)];
            for (index, corner) in ring.iter().enumerate() {
                let next = ring.get((index + 1) % 4).copied().unwrap_or(*corner);
                marks.lines.push(([*corner, next], shade));
                marks.lines.push(([head, *corner], shade));
                marks.lines.push(([*corner, tail], shade));
            }
        }
        if overlay.is_some() {
            marks.dots.push((head, shade));
            marks.dots.push((tail, shade));
        }
    }
    marks
}

/// Draws a two-pixel outline around selected objects, outside their silhouette and over
/// whatever is behind.
fn outline(canvas: &mut Canvas, overlays: &Overlays) {
    if overlays.selected.is_empty() {
        return;
    }
    let (width, height) = (canvas.width as usize, canvas.height as usize);
    // 0 nothing selected, 1 selected, 2 active, per pixel; and the box they cover.
    let mut mask = vec![0u8; width * height];
    let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0usize, 0usize);
    for (slot, object) in canvas.object.iter().enumerate() {
        if *object != NONE && overlays.selected.contains(object) {
            if let Some(cell) = mask.get_mut(slot) {
                *cell = if overlays.active == Some(*object) { 2 } else { 1 };
            }
            let (x, y) = (slot % width.max(1), slot / width.max(1));
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
    }
    if left > right {
        return;
    }
    let reach = 2usize;
    let at = |x: usize, y: usize| mask.get(y * width + x).copied().unwrap_or(0);
    let mut marks: Vec<(usize, usize, bool)> = Vec::new();
    for y in top.saturating_sub(reach)..(bottom + reach + 1).min(height) {
        for x in left.saturating_sub(reach)..(right + reach + 1).min(width) {
            if at(x, y) != 0 {
                continue;
            }
            let mut found = 0u8;
            for dy in -2i64..=2 {
                for dx in -2i64..=2 {
                    if dx * dx + dy * dy > 5 {
                        continue;
                    }
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    found = found.max(at(nx as usize, ny as usize));
                }
            }
            if found != 0 {
                marks.push((x, y, found == 2));
            }
        }
    }
    let (selected, active) = (hex(palette::SELECTED), hex(palette::ACTIVE));
    for (x, y, is_active) in marks {
        canvas.blend(x as i64, y as i64, if is_active { active } else { selected }, 1.0);
    }
}

fn dim_outside(canvas: &mut Canvas, frame: [f32; 4], shade: [f32; 3]) {
    let [x0, y0, x1, y1] = frame;
    for y in 0..canvas.height {
        for x in 0..canvas.width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if px < x0 || px > x1 || py < y0 || py > y1 {
                canvas.blend(i64::from(x), i64::from(y), shade, 0.5);
            }
        }
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Viewer-relative studio lighting: a key light from the upper left of the view, a soft fill,
/// and ambient, on both sides of a surface.
struct Studio {
    rotation: Mat3,
    view: Mat4,
    perspective: bool,
    key: Vec3,
    fill: Vec3,
}

impl Studio {
    fn new(projector: &Projector) -> Self {
        Self {
            rotation: Mat3::from_mat4(projector.view),
            view: projector.view,
            perspective: projector.perspective,
            key: Vec3::new(-0.35, 0.55, 0.76).normalize(),
            fill: Vec3::new(0.6, -0.2, 0.4).normalize(),
        }
    }

    fn shade(&self, fragment: Fragment, base: [f32; 3]) -> [f32; 3] {
        let mut normal = (self.rotation * fragment.normal).normalize_or_zero();
        let toward_eye = if self.perspective { -self.view.transform_point3(fragment.position) } else { Vec3::Z };
        if normal.dot(toward_eye) < 0.0 {
            normal = -normal;
        }
        let light = 0.22 + 0.68 * normal.dot(self.key).max(0.0) + 0.18 * normal.dot(self.fill).max(0.0);
        base.map(|channel| channel * light)
    }
}

/// One light, ready for shading.
struct LightInfo {
    id: Id,
    kind: LightKind,
    position: Vec3,
    direction: Vec3,
    power: Vec3,
    spot_size: f32,
    radius: f32,
    emitter: emitter::Emitter,
    /// Something in its way keeps its light from what is behind.
    casts: bool,
    shadow: Option<Arc<shadow::ShadowMap>>,
}

impl LightInfo {
    /// The centre of a broad emitter can be at the zero of a fibre
    /// lobe while the rest of its surface is visible. Integrate the
    /// projected lobe at two Gauss points on each axis of a rectangle.
    fn fibre_response(&self, sheen: kition_scene_shader::Sheen, normal: Vec3, eye: Vec3, to_light: Vec3, distance_squared: f32) -> Vec3 {
        let outgoing = normal.dot(eye).clamp(0., 1.);
        let projected = |direction: Vec3| {
            let cosine = normal.dot(direction).max(0.);
            if cosine <= 0. {
                return Vec3::ZERO;
            }
            sheen.response(outgoing, cosine, eye.dot(direction)) * cosine
        };
        let emitter::Emitter::Rectangle { u, v } = self.emitter else { return projected(to_light) };
        let centre = to_light * distance_squared.sqrt();
        if normal.dot(centre) + normal.dot(u).abs() + normal.dot(v).abs() <= 0. {
            return Vec3::ZERO;
        }
        // The emitter cosine contributes an extra inverse distance.
        // Bound a sample by the projected hemisphere of its quarter panel.
        let floor = (u.cross(v).length() / std::f32::consts::PI).max(1e-6);
        let a = (u + v) / 3_f32.sqrt();
        let b = (u - v) / 3_f32.sqrt();
        let mut sum = Vec3::ZERO;
        for d in [centre + a, centre - a, centre + b, centre - b] {
            let ratio = distance_squared / d.length_squared().max(floor);
            sum += projected(d.normalize_or_zero()) * (ratio * ratio.sqrt());
        }
        sum * 0.25
    }

    /// Direction, irradiance and squared distance before surface and shadow terms.
    fn incident(&self, position: Vec3) -> (Vec3, Vec3, f32) {
        match self.kind {
            LightKind::Sun => (-self.direction, self.power / std::f32::consts::PI, 0.0),
            kind => {
                let offset = self.position - position;
                let distance_squared = offset.length_squared().max(1e-4);
                let to_light = offset / distance_squared.sqrt();
                let mut strength = self.power / (4.0 * std::f32::consts::PI * std::f32::consts::PI * distance_squared);
                if kind == LightKind::Spot {
                    let cosine = (-to_light).dot(self.direction);
                    let edge = (self.spot_size / 2.0).cos();
                    strength *= ((cosine - edge) / (1.0 - edge).max(1e-3)).clamp(0.0, 1.0);
                }
                if kind == LightKind::Area {
                    // A one-sided diffuse emitter distributes its power over a projected
                    // hemisphere (π), while an isotropic source covers a sphere (4π).
                    strength *= 4.0 * (-to_light).dot(self.direction).max(0.0);
                }
                (to_light, strength, distance_squared)
            }
        }
    }
}

/// The scene's lights, ready for shading.
struct Lights {
    camera: bool,
    sample_grid: u32,
    lights: Vec<LightInfo>,
    /// The world image, lighting surfaces in place of the world colour.
    environment: Option<Arc<environment::Environment>>,
}

impl Lights {
    fn of(scene: &Scene, camera: bool) -> Self {
        let mut lights = Vec::new();
        for object in scene.objects.iter().filter(|object| !object.hidden) {
            let ObjectData::Light(light) = &object.data else { continue };
            let Ok(world) = scene.world_matrix(object.id) else { continue };
            // Material views share the centre-light model with the GPU viewport.
            let emitter = if camera { emitter::Emitter::new(light.kind, light.radius, light.height, world) } else { emitter::Emitter::Centre };
            lights.push(LightInfo {
                id: object.id,
                kind: light.kind,
                position: world.transform_point3(Vec3::ZERO),
                direction: world.transform_vector3(Vec3::NEG_Z).normalize_or_zero(),
                power: light.color * light.power,
                spot_size: light.spot_size.to_radians(),
                radius: emitter.shadow_size(light.radius),
                emitter,
                casts: object.casts_shadow,
                shadow: None,
            });
        }
        Self { lights, camera, sample_grid: 1, environment: None }
    }

    /// Gives every light a shadow map of `casters`, `size` texels per side, reusing the maps in
    /// `cache` when neither the lights nor the casters moved.
    /// Draws each light's shadow map. For a `viewer` (final renders), casters with clipped or
    /// blended alpha let light through by it (transparent shadows), and suns get finer maps near
    /// the camera; the viewport's maps (which the GPU viewport draws the same way) keep every
    /// caster solid and one map to a sun.
    fn cast_shadows(
        &mut self,
        scene: &Scene,
        casters: &[(Id, Arc<Prepared>, Mat4)],
        size: u32,
        taps: u32,
        viewer: Option<(&shadow::Viewer, &HashMap<Id, &Surface>)>,
        cache: &mut MeshCache,
    ) {
        let casters = &shadow_casters(scene, casters);
        let (viewer, worn) = (viewer.map(|(viewer, _)| viewer), viewer.map(|(_, worn)| worn));
        let worn = |(id, prepared, world): &(Id, Arc<Prepared>, Mat4)| {
            let surface = worn?.get(id)?;
            let cutoff = (surface.alpha_mode == kition_scene_model::AlphaMode::Clip).then_some(surface.alpha_cutoff);
            let gauze = surface.graph.as_ref().filter(|_| surface.one_sided || surface.alpha_mode != kition_scene_model::AlphaMode::Opaque);
            let gauze = gauze.map(|graph| nodes::Gauze::new(graph.clone(), Arc::clone(prepared), *world, cutoff));
            let plain = gauze.is_none() && surface.alpha_mode != kition_scene_model::AlphaMode::Opaque;
            Some((plain.then(|| shadow::CasterAlpha { alpha: surface.alpha, texture: surface.base_texture.clone(), cutoff }), gauze))
        };
        let (alphas, gauzes): (Vec<_>, Vec<_>) = casters.iter().map(|caster| worn(caster).unwrap_or_default()).unzip();
        let through = shadow::Through { alphas: &alphas, gauzes: &gauzes };
        let mut key = cache::Fnv::new();
        key.word(size);
        key.word(taps);
        for (caster, (id, _, _)) in alphas.iter().zip(casters) {
            let Some(caster) = caster else { continue };
            key.word(*id);
            key.word(caster.alpha.to_bits());
            key.word(caster.cutoff.map_or(u32::MAX, f32::to_bits));
            let image = scene
                .object(*id)
                .ok()
                .and_then(|object| object.material)
                .and_then(|id| scene.material(id).ok())
                .and_then(|m| m.base_color_texture.as_deref());
            key.bytes(image.unwrap_or("").as_bytes());
        }
        for (gauze, (id, _, _)) in gauzes.iter().zip(casters) {
            let Some(gauze) = gauze else { continue };
            key.word(*id);
            gauze.name(&mut key);
        }
        for (id, _, world) in casters {
            key.word(*id);
            key.long(cache.key(*id).unwrap_or(0));
            for value in world.to_cols_array() {
                key.word(value.to_bits());
            }
        }
        // Power and colour affect lighting, not depth. Changing a single
        // lamp should not rebuild the maps of every other lamp in a shot.
        let caster_key = key.finish();
        let mut previous = std::mem::take(&mut cache.shadows);
        let mut previous_near = std::mem::take(&mut cache.near_shadows);
        let mut geometry = None;
        for light in &mut self.lights {
            if light.power == Vec3::ZERO || !light.casts {
                continue;
            }
            let mut key = cache::Fnv::new();
            key.long(caster_key);
            key.word(light.kind as u32);
            for value in [light.position, light.direction].into_iter().flat_map(|v| v.to_array()).chain([light.spot_size, light.radius]) {
                key.word(value.to_bits());
            }
            // A lamp can turn about its normal without changing its area, direction or centre.
            let rectangle = if let emitter::Emitter::Rectangle { u, v } = light.emitter {
                for component in u.to_array().into_iter().chain(v.to_array()) {
                    key.word(component.to_bits());
                }
                Some([u, v])
            } else {
                None
            };
            let key = key.finish();
            let reusable = previous.remove(&light.id).filter(|(stored, _)| *stored == key);
            let mut posed = || {
                let meshes: Vec<_> = casters.iter().map(|(_, prepared, world)| (Arc::clone(prepared), *world)).collect();
                let bounds = shadow::caster_bounds(&meshes);
                (meshes, bounds)
            };
            let map = match reusable {
                Some((_, map)) => map,
                None => {
                    let (meshes, bounds) = geometry.get_or_insert_with(&mut posed);
                    let region = if light.kind == LightKind::Sun { shadow::sun_bounds(meshes, light.direction) } else { *bounds };
                    let Some(mut map) = shadow::ShadowMap::build_through(
                        light.kind,
                        light.position,
                        light.direction,
                        light.spot_size,
                        light.radius,
                        region,
                        meshes,
                        through,
                        size,
                        taps,
                    ) else {
                        continue;
                    };
                    map.rectangle = rectangle;
                    Arc::new(map)
                }
            };
            cache.shadows.insert(light.id, (key, Arc::clone(&map)));
            let near = viewer.filter(|_| light.kind == LightKind::Sun).and_then(|viewer| {
                let (meshes, _) = geometry.get_or_insert_with(&mut posed);
                let mut kept = previous_near.remove(&light.id).unwrap_or_default();
                let near = map.nearer(viewer, meshes, through, key, &mut kept);
                cache.near_shadows.insert(light.id, kept);
                near
            });
            light.shadow = Some(near.map_or(map, Arc::new));
        }
    }

    /// Whether any light casts shadows (shading then varies across a face).
    fn shadowed(&self) -> bool {
        self.lights.iter().any(|light| light.shadow.is_some())
    }

    /// Diffuse plus a glossy highlight from every light, with world light as ambient. Point
    /// and spot power spread as `power / (4π² d²)`, area power as `power cos(θ) / (π² d²)`.
    /// A sun's strength is irradiance, which
    /// a Lambertian surface sends back as `strength / π` per unit albedo.
    /// These are a point's lighting before shadows and occlusion: what varies slowly across a flat face,
    /// so it can be worked out once per face.
    fn terms(
        &self,
        scene: &Scene,
        studio: &Studio,
        eye: Vec3,
        fragment: Fragment,
        point: &SurfacePoint,
        terms: &mut Terms,
        local: Option<(&mut local::Rays, f32)>,
        brush: Option<&(Brush, Space)>,
    ) {
        let SurfacePoint { base, metallic, roughness, emission, .. } = *point;
        terms.lights.clear();
        if self.lights.is_empty() && self.environment.is_none() {
            terms.ambient = Vec3::from(studio.shade(fragment, base.into())) * 1.4;
            terms.emission = emission;
            return;
        }
        let to_eye = (eye - fragment.position).normalize_or_zero();
        let mut normal = fragment.normal;
        if normal.dot(to_eye) < 0.0 {
            normal = -normal;
        }
        let axes = brush.and_then(|(brush, space)| {
            let fallback = space.surface_tangent(fragment.position, normal, fragment.tangent.truncate());
            brush.axes(normal, fallback, roughness)
        });
        let cos_o = normal.dot(to_eye).clamp(0., 1.);
        let broad = if point.scatter > 0. { point.sheen.diffuse_albedo() } else { Vec3::ZERO };
        let fibre = point.sheen.albedo(cos_o).lerp(broad, point.scatter);
        let through = point.sheen.leaves(fibre);
        let unperturbed = if point.unperturbed.dot(to_eye) < 0. { -point.unperturbed } else { point.unperturbed };
        let diffuse_color = base * (1.0 - metallic);
        let specular_color = point.reflectance.lerp(base, metallic);
        let edge = Vec3::splat(grazing_reflectance(point.reflectance, metallic));
        let shininess = 2.0 / (roughness.clamp(0.03, 1.0).powi(4)) - 2.0;
        let ambient = match &self.environment {
            // The world image: diffuse light from all around, and the world seen in the surface
            // (sharper the smoother it is).
            Some(environment) => {
                let reflected = (-to_eye).reflect(normal);
                let gloss = (1.0 - roughness.clamp(0.0, 1.0)).powi(2);
                let diffuse_light = environment.diffuse(normal);
                let specular_light = if self.camera {
                    let image = environment.reflection(reflected, roughness);
                    diffuse_light.lerp(image, 1.0 - roughness.clamp(0.0, 1.0).powi(2))
                } else {
                    diffuse_light.lerp(environment.radiance(reflected), gloss)
                };
                let cosine = normal.dot(to_eye).max(0.0);
                let fresnel = specular_color + (edge - specular_color).max(Vec3::ZERO) * (1.0 - cosine).powi(5) * gloss;
                let specular_light = match local {
                    Some((local, ambient)) => {
                        local.incident(scene, self, studio, fragment, normal, reflected, point, specular_light, fresnel * ambient, axes)
                    }
                    None => specular_light,
                };
                through * (diffuse_color * diffuse_light + fresnel * specular_light) + fibre * diffuse_light
            }
            // A plain world colour is the same light from every direction: diffuse light, and
            // the same colour seen in the surface (so metals reflect it and plastics have their
            // sheen at grazing angles).
            None => {
                let light = scene.world.color * scene.world.strength;
                let gloss = (1.0 - roughness.clamp(0.0, 1.0)).powi(2);
                let cosine = normal.dot(to_eye).max(0.0);
                let fresnel = specular_color + (edge - specular_color).max(Vec3::ZERO) * (1.0 - cosine).powi(5) * gloss;
                match local {
                    Some((local, ambient)) => {
                        let incident =
                            local.incident(scene, self, studio, fragment, normal, (-to_eye).reflect(normal), point, light, fresnel * ambient, axes);
                        through * (diffuse_color * light + fresnel * incident) + fibre * light
                    }
                    None => (through * (diffuse_color + fresnel) + fibre) * light,
                }
            }
        };
        terms.ambient = ambient;
        terms.emission = emission;
        for (index, light) in self.lights.iter().enumerate() {
            if light.power == Vec3::ZERO {
                continue;
            }
            let (to_light, irradiance, distance_squared) = light.incident(fragment.position);
            let cosine = normal.dot(to_light).max(0.);
            let lambert = if metallic < 1. { light.emitter.diffuse(normal, to_light, distance_squared) } else { 0. };
            let mut direct = if fibre == Vec3::ZERO {
                Vec3::ZERO
            } else {
                let response = light.fibre_response(point.sheen, normal, to_eye, to_light, distance_squared);
                if point.scatter > 0. {
                    let soft = light.emitter.diffuse(unperturbed, to_light, distance_squared);
                    response.lerp(broad * soft, point.scatter)
                } else {
                    response
                }
            };
            if lambert > 0. || cosine > 0. {
                // The gloss models already integrate the lamp's spread. Only
                // the diffuse term uses the projected area of the panel.
                let reflected = if axes.is_none() && metallic < 1. {
                    let specular = light.emitter.dielectric(normal, to_eye, to_light, distance_squared, roughness);
                    let dielectric = (Vec3::ONE - point.reflectance) * base * lambert + point.reflectance * (specular * cosine);
                    if metallic == 0. {
                        dielectric
                    } else {
                        let gloss = light.emitter.gloss(normal, to_light + to_eye, distance_squared, shininess, None);
                        dielectric.lerp(base * (gloss * cosine), metallic)
                    }
                } else {
                    diffuse_color * lambert
                        + specular_color * (light.emitter.gloss(normal, to_light + to_eye, distance_squared, shininess, axes) * cosine)
                };
                direct += reflected * through;
            }
            if direct != Vec3::ZERO {
                terms.lights.push((index, direct * irradiance, to_light));
            }
        }
    }

    /// The colour at a point from its terms: each light as far as its shadow lets it through,
    /// and the world's light as far as `ambient` (occlusion) does.
    fn resolve(&self, terms: &Terms, fragment: Fragment, ambient: f32) -> [f32; 3] {
        let mut total = terms.ambient * ambient + terms.emission;
        let phase = shadow_phase(self.sample_grid, fragment.x, fragment.y);
        for (index, contribution, to_light) in &terms.lights {
            let visible = self
                .lights
                .get(*index)
                .and_then(|light| light.shadow.as_ref())
                .map_or(1.0, |map| map.sample(fragment.position, fragment.normal, *to_light, phase));
            total += *contribution * visible;
        }
        total.into()
    }
}

/// Distribute the light samples within a camera pixel. On an odd grid the
/// centre sees the whole light. Each quarter gets one edge and one corner
/// so it also has equal weight under separable, symmetric pixel filtering.
fn shadow_phase(grid: u32, x: u32, y: u32) -> Option<usize> {
    match grid {
        2 | 4 => Some(((x & 1) + 2 * (y & 1)) as usize),
        3 => match (x % 3, y % 3) {
            (1, 0) | (2, 2) => Some(0),
            (2, 1) | (0, 2) => Some(1),
            (1, 2) | (0, 0) => Some(2),
            (0, 1) | (2, 0) => Some(3),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn balanced_shadow_phases_cover_corners_and_edges_equally() {
    let grid = shadow_phase;
    assert_eq!(grid(1, 0, 0), None);
    for base in [0, 3, 6, 9] {
        assert_eq!(grid(3, base + 1, base + 1), None);
        for ring in [[(0, 0), (0, 2), (2, 0), (2, 2)], [(1, 0), (0, 1), (2, 1), (1, 2)]] {
            let mut phases = ring.map(|(x, y)| grid(3, base + x, base + y));
            phases.sort_unstable();
            assert_eq!(phases, [Some(0), Some(1), Some(2), Some(3)]);
        }
    }
    for samples in [2, 4] {
        for x in 0..samples {
            for y in 0..samples {
                assert_eq!(grid(samples, x, y), Some(((x % 2) + 2 * (y % 2)) as usize));
            }
        }
    }
}

// The projected cross section of a fibre is a circle. Recover its
// surface normal without adding vertices to the camera silhouette.
fn rounded_strand(mut sample: Fragment, eye: Vec3) -> Fragment {
    let view = eye - sample.position;
    let front = if sample.normal.dot(view) < 0. { -sample.normal } else { sample.normal };
    let side = sample.tangent.truncate();
    let side = (side - front * front.dot(side)).normalize_or_zero();
    let u = sample.tangent.w.clamp(-1., 1.);
    sample.normal = (front * (1. - u * u).sqrt() + side * u).normalize_or(front);
    sample
}

#[test]
fn strand_section_uses_opposite_slopes_and_a_round_centre() {
    let sample = |x| {
        rounded_strand(
            Fragment {
                position: Vec3::ZERO,
                normal: Vec3::NEG_Z,
                x: 0,
                y: 0,
                uv: Vec2::ZERO,
                uv_per_pixel: 0.,
                face: Vec3::NEG_Z,
                tangent: Vec3::X.extend(x),
                triangle: 0,
            },
            Vec3::Z,
        )
        .normal
    };
    assert_eq!(sample(0.), Vec3::Z);
    assert!((sample(-0.6) - Vec3::new(-0.6, 0., 0.8)).length() < 1e-6);
    assert!((sample(0.6) - Vec3::new(0.6, 0., 0.8)).length() < 1e-6);
    assert!(sample(1.00001).is_finite());
}

/// Compile the constant direction once per object. Colour, textures and roughness
/// still come from the fast material. Only the object's transform is used here.
fn brushing(scene: &Scene, material: Option<Id>, world: Mat4) -> Option<(Brush, Space)> {
    let group = scene.node_group(scene.material(material?).ok()?.shader?)?;
    Some((Brush::from_group(group)?, Space::new(world, Vec3::ZERO, Vec3::ONE)))
}

/// What a material gives a point: its colour, metal and roughness, and light.
#[derive(Debug, Clone, Copy)]
struct SurfacePoint {
    scatter: f32,
    unperturbed: Vec3,
    sheen: kition_scene_shader::Sheen,
    reflectance: Vec3,
    base: Vec3,
    metallic: f32,
    roughness: f32,
    emission: Vec3,
    /// The base colour's alpha times the image's.
    alpha: f32,
    transmission: f32,
    /// The normal the material's nodes give (zero without).
    bent: Vec3,
}

impl SurfacePoint {
    /// What nodes give a point of a surface.
    fn of(flat: &kition_scene_shader::Flat, fragment: &Fragment, sheen: kition_scene_shader::Sheen) -> Self {
        Self {
            scatter: 0.0,
            unperturbed: fragment.normal,
            sheen,
            reflectance: flat.reflectance,
            base: flat.base.clamp(Vec3::ZERO, Vec3::ONE),
            metallic: flat.metallic.clamp(0.0, 1.0),
            roughness: flat.roughness.clamp(0.0, 1.0),
            emission: flat.emission,
            alpha: flat.alpha,
            transmission: flat.transmission.clamp(0.0, 1.0),
            bent: flat.normal,
        }
    }
}

/// An object's material, with its images decoded.
#[derive(Clone)]
struct Surface {
    base: Vec3,
    metallic: f32,
    roughness: f32,
    emission: Vec3,
    sheen: kition_scene_shader::Sheen,
    base_texture: Option<Arc<texture::Texture>>,
    metallic_roughness_texture: Option<Arc<texture::Texture>>,
    specular_texture: Option<Arc<texture::Texture>>,
    emission_texture: Option<Arc<texture::Texture>>,
    normal_texture: Option<Arc<texture::Texture>>,
    normal_strength: f32,
    alpha: f32,
    alpha_mode: kition_scene_model::AlphaMode,
    alpha_cutoff: f32,
    transmission: f32,
    reflectance: Vec3,
    /// Nodes that give every value above point by point.
    graph: Option<nodes::Graph>,
    /// One of its sides is not there at all, and what is there hides what is behind it.
    one_sided: bool,
}

impl Surface {
    /// The surface in a camera render: what the material's nodes give, if it has any.
    fn drawn(scene: &Scene, material: Option<Id>, prepared: &Prepared, world: Mat4, camera: Mat4, cache: &mut MeshCache) -> Self {
        let own = Self::of(scene, material, &mut cache.textures);
        let Some(look) = cache.programs.of(scene, material) else { return own };
        let refracts = look.program.refracts();
        // A side that is not there leaves the other whole: such a surface is drawn like any solid one.
        let one_sided =
            look.program.varying() && matches!(look.cover, nodes::Cover::Sides([front, back]) if front + back == 1.0 && front * back == 0.0);
        let passes = !one_sided && !matches!(look.cover, nodes::Cover::Whole);
        let graph = nodes::Graph::new(look, prepared, world, camera);
        let flat = graph.constant();
        let clear = flat.map_or(passes, |flat| flat.alpha < 1.0);
        let alpha_mode = match own.alpha_mode {
            _ if !clear => kition_scene_model::AlphaMode::Opaque,
            kition_scene_model::AlphaMode::Clip => kition_scene_model::AlphaMode::Clip,
            _ => kition_scene_model::AlphaMode::Blend,
        };
        let shown = flat.unwrap_or_default();
        Self {
            base: shown.base,
            metallic: shown.metallic,
            roughness: shown.roughness,
            emission: shown.emission,
            sheen: Default::default(),
            base_texture: None,
            metallic_roughness_texture: None,
            specular_texture: None,
            emission_texture: None,
            normal_texture: None,
            normal_strength: 1.0,
            alpha: shown.alpha,
            alpha_mode,
            alpha_cutoff: own.alpha_cutoff,
            transmission: if flat.is_some() { shown.transmission } else { f32::from(u8::from(refracts)) },
            reflectance: shown.reflectance,
            graph: flat.is_none().then_some(graph),
            one_sided,
        }
    }

    /// Whether the surface mirrors what is around it.
    fn glossy_metal(&self) -> bool {
        self.metallic > local::MIN_METAL && self.roughness < local::MAX_ROUGHNESS
    }

    fn of(scene: &Scene, material: Option<Id>, textures: &mut texture::TextureCache) -> Self {
        let material = material.and_then(|id| scene.material(id).ok());
        let Some(material) = material else {
            return Self {
                base: Vec3::splat(0.8),
                metallic: 0.0,
                roughness: 0.5,
                emission: Vec3::ZERO,
                sheen: Default::default(),
                base_texture: None,
                metallic_roughness_texture: None,
                specular_texture: None,
                emission_texture: None,
                normal_texture: None,
                normal_strength: 1.0,
                alpha: 1.0,
                alpha_mode: kition_scene_model::AlphaMode::Opaque,
                alpha_cutoff: 0.5,
                transmission: 0.0,
                reflectance: Vec3::splat(0.04),
                graph: None,
                one_sided: false,
            };
        };
        Self {
            base: Vec3::new(material.base_color[0], material.base_color[1], material.base_color[2]),
            metallic: material.metallic,
            roughness: material.roughness,
            emission: material.emission * material.emission_strength,
            sheen: kition_scene_shader::Sheen::new(material),
            base_texture: material.base_color_texture.as_deref().and_then(|hash| textures.get(scene, hash, true)),
            metallic_roughness_texture: material.metallic_roughness_texture.as_deref().and_then(|hash| textures.get(scene, hash, false)),
            specular_texture: material.specular_texture.as_deref().and_then(|hash| textures.get(scene, hash, false)),
            emission_texture: material.emission_texture.as_deref().and_then(|hash| textures.get(scene, hash, true)),
            normal_texture: material.normal_texture.as_deref().and_then(|hash| textures.get(scene, hash, false)),
            normal_strength: material.normal_strength,
            alpha: material.base_color[3],
            alpha_mode: material.alpha_mode,
            alpha_cutoff: material.alpha_cutoff,
            transmission: material.transmission.clamp(0.0, 1.0),
            reflectance: Vec3::splat(material.reflectance()),
            graph: None,
            one_sided: false,
        }
    }

    /// Whether the surface lets what is behind it show (drawn after opaque surfaces, back to
    /// front): blended alpha, or glass.
    fn see_through(&self) -> bool {
        self.alpha_mode == kition_scene_model::AlphaMode::Blend || self.transmission > 0.0
    }

    /// Whether nothing of the surface is there at a fragment seen from `eye`, for one whose nodes
    /// leave parts of it out.
    ///
    /// [`Surface::absent`] says so from the side alone.
    fn missing(&self, fragment: &Fragment, eye: Vec3, room: &mut Room) -> bool {
        let Some(graph) = self.graph.as_ref().filter(|_| self.one_sided || self.alpha_mode != kition_scene_model::AlphaMode::Opaque) else {
            return false;
        };
        graph.there(fragment, (eye - fragment.position).normalize_or_zero(), &mut room.scratch) <= 0.0
    }

    /// Whether the side of the surface that `eye` sees is one its nodes leave out.
    fn absent(&self, fragment: &Fragment, eye: Vec3) -> bool {
        let graph = self.graph.as_ref().filter(|_| self.one_sided || self.alpha_mode != kition_scene_model::AlphaMode::Opaque);
        graph.is_some_and(|graph| graph.side_is_there(fragment, (eye - fragment.position).normalize_or_zero()).is_some_and(|there| there <= 0.0))
    }

    /// Whether the surface is see-through and yet may hide all that is behind it in places, which
    /// its nodes tell without its light.
    fn hides_in_places(&self) -> bool {
        self.graph.is_some() && self.alpha_mode == kition_scene_model::AlphaMode::Blend && self.transmission <= 0.0
    }

    /// How much of a pixel the surface covers at `point` seen from `eye`: its alpha by the
    /// material's mode, less what glass lets through (Fresnel keeps grazing glass reflective).
    fn coverage(&self, point: &SurfacePoint, fragment: &Fragment, eye: Vec3) -> f32 {
        let coverage = match self.alpha_mode {
            kition_scene_model::AlphaMode::Opaque => 1.0,
            kition_scene_model::AlphaMode::Clip => {
                if point.alpha >= self.alpha_cutoff {
                    1.0
                } else {
                    0.0
                }
            }
            kition_scene_model::AlphaMode::Blend => point.alpha.clamp(0.0, 1.0),
        };
        if point.transmission <= 0.0 {
            return coverage;
        }
        let cosine = fragment.normal.dot((eye - fragment.position).normalize_or_zero()).abs();
        let f0 = if self.graph.is_some() { point.reflectance.x } else { self.reflectance.x };
        let fresnel = f0 + (1.0 - f0) * (1.0 - cosine).powi(5);
        coverage * (1.0 - point.transmission * (1.0 - fresnel) * 0.9)
    }

    fn textured(&self) -> bool {
        self.base_texture.is_some()
            || self.specular_texture.is_some()
            || self.emission_texture.is_some()
            || self.metallic_roughness_texture.is_some()
            || self.normal_texture.is_some()
    }

    /// The fragment with its normal bent by the normal map (tangent space: X along the tangent,
    /// Y along the bitangent, Z along the normal; the strength scales X and Y, as glTF's
    /// `scale`). Unchanged without a map or a tangent.
    fn bend(&self, mut fragment: Fragment, eye: Vec3, point: &mut SurfacePoint, samples: u32) -> Fragment {
        if point.bent != Vec3::ZERO {
            fragment.normal = turned(fragment.normal, point.bent, eye - fragment.position);
            return fragment;
        }
        let Some(texture) = &self.normal_texture else { return fragment };
        let tangent = fragment.tangent.truncate();
        if tangent.length_squared() < 1e-12 {
            return fragment;
        }
        let normal = fragment.normal;
        let tangent = (tangent - normal * normal.dot(tangent)).normalize_or_zero();
        let bitangent = normal.cross(tangent) * if fragment.tangent.w < 0.0 { -1.0 } else { 1.0 };
        // The filter measures a whole output pixel, even with a
        // finer coverage grid. The sample position still varies per ray.
        let sample = texture.sample(fragment.uv, fragment.uv_per_pixel * samples as f32);
        // A mean of opposing unit normals is short. Conserve the spread
        // when normalizing the mean, so distant grooves cannot turn into
        // a mirror. Allow for the half-step error of an 8-bit normal.
        let length = (sample.truncate() * 2. - Vec3::ONE).length();
        let mut tilt = 1.;
        let spread = 1. - length - 3_f32.sqrt() / 255.;
        if spread > 0. && self.normal_strength != 0. {
            let variance = spread / length.max(1e-4) * self.normal_strength.powi(2);
            // A spherical Gaussian with first moment r attenuates its
            // second and third angular bands by r³ and r⁶. Let the
            // directional fibre term tend to its diffuse albedo.
            let coherence = (1. + variance).recip();
            point.scatter = 1. - coherence.powi(6);
            tilt = coherence.powi(3);
            point.roughness = (point.roughness.powi(4) + variance).min(1.).sqrt().sqrt();
        }
        let x = (sample.x * 2.0 - 1.0) * self.normal_strength;
        let y = (sample.y * 2.0 - 1.0) * self.normal_strength;
        let z = sample.z * 2.0 - 1.0;
        let bent = normal.lerp((tangent * x + bitangent * y + normal * z).normalize_or_zero(), tilt).normalize_or_zero();
        if bent != Vec3::ZERO {
            fragment.normal = turned(normal, bent, eye - fragment.position);
        }
        fragment
    }

    /// The material at a fragment seen from `eye`: what its nodes give in the light `around` it, or
    /// images multiplying the material's values.
    fn at(&self, fragment: &Fragment, eye: Vec3, around: &mut Around) -> SurfacePoint {
        if let Some(graph) = &self.graph {
            return SurfacePoint::of(&graph.at(fragment, eye, around), fragment, self.sheen);
        }
        let mut point = SurfacePoint {
            scatter: 0.,
            unperturbed: fragment.normal,
            sheen: self.sheen,
            reflectance: self.reflectance,
            base: self.base,
            metallic: self.metallic,
            roughness: self.roughness,
            emission: self.emission,
            alpha: self.alpha,
            transmission: self.transmission,
            bent: Vec3::ZERO,
        };
        if let Some(texture) = &self.base_texture {
            let sample = texture.sample(fragment.uv, fragment.uv_per_pixel);
            point.base *= sample.truncate();
            point.alpha *= sample.w;
        }
        if let Some(texture) = &self.emission_texture {
            point.emission *= texture.sample(fragment.uv, fragment.uv_per_pixel).truncate();
        }
        if let Some(texture) = &self.specular_texture {
            let level = texture.sample(fragment.uv, fragment.uv_per_pixel).truncate();
            point.reflectance = (2.0 * level * self.reflectance).min(Vec3::ONE);
        }
        if let Some(texture) = &self.metallic_roughness_texture {
            let sample = texture.sample(fragment.uv, fragment.uv_per_pixel);
            point.roughness *= sample.y;
            point.metallic *= sample.z;
        }
        point
    }
}

/// A normal bent from `normal` as the viewer along `view` sees it. Only a change of the geometric
/// side can turn the surface over: a perturbation that crossed the horizon folds back towards
/// the viewer, preserving its tangential component on either side.
fn turned(normal: Vec3, bent: Vec3, view: Vec3) -> Vec3 {
    let view = view.normalize_or_zero();
    let cosine = bent.dot(view);
    if cosine * normal.dot(view) < 0. { bent - 2. * cosine * view } else { bent }
}

/// A point's lighting before shadows and occlusion.
#[derive(Debug, Clone, Default)]
struct Terms {
    /// The world's light (scaled by occlusion).
    ambient: Vec3,
    emission: Vec3,
    /// Each light that reaches the point unshadowed: its index, contribution, and direction.
    lights: Vec<(usize, Vec3, Vec3)>,
}

/// The terms of the face last shaded, reused while the same flat face is drawn.
#[derive(Default)]
struct FaceTerms {
    face: Option<u32>,
    terms: Terms,
}

impl FaceTerms {
    /// The terms at `fragment` on `face`: worked out once per face of a flat mesh, at every pixel
    /// of a smooth one.
    fn get(&mut self, flat: bool, face: u32, work: impl FnOnce(&mut Terms)) -> &Terms {
        if !flat || self.face != Some(face) {
            self.face = Some(face);
            work(&mut self.terms);
        }
        &self.terms
    }
}

/// A single sample still needs the display transform. Standard clips at white,
/// even when averaging and depth of field are both off.
fn apply_display(canvas: &mut Canvas, display: &kition_scene_model::color::ColorManagement) {
    parallel::rows(&mut canvas.color, parallel::GRAIN, |_, pixels| {
        for pixel in pixels {
            let [r, g, b, a] = *pixel;
            let [r, g, b] = display.apply([r, g, b]);
            *pixel = [r, g, b, a];
        }
    });
}

/// A picture `samples` times as large averaged down. With `display`, each sample goes through
/// the render's colour management first (Standard clips it at white), so the average is of what
/// is shown; without it, light brighter than white is kept (the passes compositing reads).
fn downsample(mut canvas: Canvas, samples: u32, display: Option<&kition_scene_model::color::ColorManagement>, filter_scale: f32) -> Canvas {
    let filtered = filter_scale > 0.;
    if samples <= 1 && !filtered {
        if let Some(display) = display {
            apply_display(&mut canvas, display);
        }
        return canvas;
    }
    let standard = display.is_none_or(kition_scene_model::color::ColorManagement::is_standard);
    let most = if display.is_none() { f32::MAX } else { 1.0 };
    let (width, height) = (canvas.width / samples, canvas.height / samples);
    let mut out = Canvas::new(width, height, [0.0; 4]);
    if filtered {
        filter::reconstruct(&canvas, &mut out, samples, filter_scale);
    }
    // Only the colour is filtered. Picking and Z keep the nearest sample within the pixel.
    let count = (samples * samples) as f32;
    parallel::each(&mut out.strips(1), |y, out| {
        let y = y as u32;
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            let mut nearest = f32::INFINITY;
            let mut visible = None;
            for sy in 0..samples {
                for sx in 0..samples {
                    if !filtered && let Some(pixel) = canvas.pixel(x * samples + sx, y * samples + sy) {
                        let pixel = match display {
                            Some(display) if !standard => {
                                let [r, g, b] = display.apply([pixel[0], pixel[1], pixel[2]]);
                                [r, g, b, pixel[3]]
                            }
                            _ => pixel,
                        };
                        for (index, (total, value)) in sum.iter_mut().zip(pixel).enumerate() {
                            *total += if value.is_finite() { value.clamp(0.0, if index == 3 { 1.0 } else { most }) } else { 0.0 };
                        }
                    }
                    let at = (y * samples + sy) as usize * canvas.width as usize + (x * samples + sx) as usize;
                    if let Some(&depth) = canvas.depth.get(at)
                        && depth < nearest
                    {
                        nearest = depth;
                        visible = Some(at);
                    }
                }
            }
            let slot = x as usize;
            if !filtered && let Some(pixel) = out.color.get_mut(slot) {
                *pixel = sum.map(|value| value / count);
            }
            if let Some(depth) = out.depth.get_mut(slot) {
                *depth = nearest;
            }
            if let Some(at) = visible {
                if let (Some(id), Some(source)) = (out.object.get_mut(slot), canvas.object.get(at)) {
                    *id = *source;
                }
                if let (Some(face), Some(source)) = (out.face.get_mut(slot), canvas.face.get(at)) {
                    *face = *source;
                }
            }
        }
    });
    out
}
