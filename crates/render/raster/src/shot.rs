//! A camera render with its scene worked out: what it shows, before its samples are drawn, and how
//! they become a picture. This crate draws them itself. Someone else may instead, such as a GPU:
//! a [`Picture`] is everything that decides a sample's colour, by reference. There is one only
//! where another can draw as this crate does.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use kition_scene_model::{AlphaMode, AmbientOcclusion, Bounds, Id, LightKind, Object, Scene, parallel};
use kition_scene_shader::Program;

use crate::draw::Fragment;
pub use crate::emitter::Emitter;
pub use crate::local::Tree;
use crate::meshes::{Lanes, Turn};
use crate::nodes::{Cover, Graph};
use crate::shadow::{Outline, ShadowMap, Viewer};
use crate::view::{CameraView, Projector, camera_view};
use crate::{
    Canvas, LightInfo, Lights, MeshCache, Prepared, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS, RenderOptions, Surface, casts_shadow, dof, downsample,
    landscape, local, motion,
};

/// A camera render before its samples are drawn.
pub struct Shot<'a> {
    pub(crate) scene: &'a Scene,
    pub(crate) view: CameraView,
    /// Of the samples, not of the pixels.
    pub(crate) projector: Projector,
    pub(crate) meshes: Vec<Standing<'a>>,
    pub(crate) surfaces: Vec<Surface>,
    pub(crate) casters: Vec<(Id, Arc<Prepared>, Mat4)>,
    pub(crate) lights: Lights,
    /// Where shadow maps are looked at from, when lights cast shadows.
    pub(crate) viewer: Option<Viewer>,
    /// Corners are darker than what is open.
    pub(crate) occluded: bool,
    pub(crate) samples: u32,
    /// Light brighter than white is kept.
    hdr: bool,
}

/// How many faces a picture draws strands with.
const MOST_RIBBONS: usize = 3_000_000;

/// The meshes with their strands as ribbons that face the camera.
fn with_ribbons<'a>(meshes: Vec<Standing<'a>>, projector: &Projector) -> Vec<Standing<'a>> {
    let count = meshes.iter().filter(|(_, prepared, _)| prepared.mesh.strands().is_some()).count();
    if count == 0 {
        return meshes;
    }
    let eye = projector.eye();
    let back = projector.view.inverse().transform_vector3(glam::Vec3::Z).normalize_or_zero();
    let view = kition_scene_model::particles::View { eye: Some(eye), pixel: 0.0, orthographic: (!projector.perspective).then_some(back) };
    let made = parallel::map(&meshes, 1, |(object, prepared, world)| {
        // What stands in many places is turned as the first of them is.
        let place = object.placed.as_ref().and_then(|placed| placed.places.first()).map_or(*world, |place| *world * *place);
        kition_scene_model::strands::ribbons(&prepared.mesh, view.within(place), MOST_RIBBONS / count).map(|mesh| Arc::new(Prepared::new(mesh)))
    });
    let mut out = Vec::with_capacity(meshes.len());
    for ((object, prepared, world), made) in meshes.into_iter().zip(made) {
        if made.is_none() || !prepared.mesh.faces.is_empty() {
            out.push((object, prepared, world));
        }
        out.extend(made.map(|made| (object, made, world)));
    }
    out
}

impl<'a> Shot<'a> {
    /// Works out what a camera render shows. With `hdr` its picture keeps light brighter than white,
    /// as that of [`crate::render_camera_passes`] does.
    pub fn new(scene: &'a Scene, options: &RenderOptions, hdr: bool, cache: &mut MeshCache) -> Result<Self, String> {
        let camera = scene.camera.ok_or("the scene has no camera")?;
        let view = camera_view(scene, camera).ok_or("the scene camera is not a camera")?;
        let samples = options.samples.clamp(1, 4);
        let (width, height) = (scene.render.width, scene.render.height);
        if !Canvas::fits(width.saturating_mul(samples), height.saturating_mul(samples)) {
            return Err(format!("a picture of {width} x {height} pixels with {samples} x {samples} samples each is too large to draw here"));
        }
        let projector = view.fit(width.saturating_mul(samples), height.saturating_mul(samples), width, height);
        cache.retain(scene);
        let shown: Vec<_> =
            scene.objects.iter().filter(|object| !object.hidden).filter_map(|object| Some((object, scene.world_matrix(object.id).ok()?))).collect();
        let objects: Vec<_> = shown.iter().map(|(object, _)| *object).collect();
        let prepared = cache.get_all(scene, &objects);
        let meshes: Vec<Standing> =
            shown.into_iter().zip(prepared).filter_map(|((object, world), prepared)| Some((object, prepared?, world))).collect();
        let camera_at = view.view.inverse();
        let meshes = with_ribbons(meshes, &projector);
        cache.programs.gather(scene, meshes.iter().filter_map(|(object, _, _)| object.material));
        let surfaces: Vec<Surface> =
            meshes.iter().map(|(object, prepared, world)| Surface::drawn(scene, object, prepared, *world, camera_at, cache)).collect();
        let (meshes, surfaces) = every_place(meshes, surfaces, camera_at);
        let mut lights = Lights::of(scene, true);
        lights.sample_grid = samples;
        lights.environment = cache.environment(scene);
        let casters: Vec<(Id, Arc<Prepared>, Mat4)> =
            meshes.iter().map(|(object, prepared, world)| (object.id, Arc::clone(prepared), *world)).collect();
        let occluded = options.ambient_occlusion && scene.render.ambient_occlusion.enabled && !meshes.is_empty();
        let viewer = options.shadows.then(|| {
            let nearest =
                if lights.lights.iter().any(|light| light.kind == LightKind::Sun) { nearest_depth(&view, width, height, &casters) } else { 0.0 };
            Viewer::new(&view.fit(width, height, width, height), height, nearest)
        });
        Ok(Self { scene, view, projector, meshes, surfaces, casters, lights, viewer, occluded, samples, hdr })
    }

    /// How far away something makes a corner darker.
    pub(crate) fn occluding_distance(&self) -> f32 {
        let boxes = parallel::map(&self.meshes, 1, |(object, prepared, world)| (object.id, prepared.mesh.bounds(*world)));
        let mut around: HashMap<Id, Bounds> = HashMap::new();
        for (id, bounds) in boxes.into_iter().filter(|(_, bounds)| !bounds.is_empty()) {
            // An object may stand in many places.
            around.entry(id).and_modify(|all| *all = all.union(bounds)).or_insert(bounds);
        }
        let around = self.scene.bounds_with(None, |object, _| around.get(&object.id).copied());
        self.scene.render.ambient_occlusion.distance_for(around.size().length())
    }

    /// The corners that are darker, and the light that comes back there.
    fn occlusion(&self, cache: &mut MeshCache) -> Occlusion {
        let Self { scene, projector, meshes, surfaces, lights, viewer, samples, .. } = self;
        let strength = scene.render.ambient_occlusion.strength;
        let strength = if strength.is_finite() { strength.clamp(0.0, AmbientOcclusion::MAX_STRENGTH) } else { 1.0 };
        let distance = self.occluding_distance();
        let lit = viewer.is_some() && lights.lights.iter().any(|light| light.power.max_element() > 0.0);
        let bounce = (lit && surfaces.iter().any(receives)).then(|| {
            let near = local::Reflections::build(scene, meshes, surfaces, cache, projector, *samples, Some(distance), None)?;
            near.bounces().then(|| near.trees().into_iter().map(|(tree, works)| Met { tree, works }).collect())
        });
        Occlusion { distance, strength, bounce: bounce.flatten() }
    }

    /// Draws the shadow maps of some lights.
    pub(crate) fn cast_shadows(&self, lights: &mut Lights, cache: &mut MeshCache) {
        let Self { scene, surfaces, casters, viewer, .. } = self;
        let Some(viewer) = viewer else { return };
        let clouds = |id: Id| scene.render.landscape && scene.object(id).is_ok_and(|object| landscape::is_cloud(scene, object));
        let grounded = casters.iter().zip(surfaces).filter(|((id, _, _), _)| !clouds(*id));
        let (grounded, worn): (Vec<_>, Vec<&Surface>) = grounded.map(|(caster, surface)| (caster.clone(), surface)).unzip();
        lights.cast_shadows(scene, &grounded, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS, Some((viewer, &worn)), cache);
    }

    /// The samples to draw, when another can draw them as this crate does.
    pub fn picture(&self, cache: &mut MeshCache) -> Option<Picture<'_>> {
        let Self { scene, projector, meshes, surfaces, lights, .. } = self;
        if lights.environment.is_some() || lights.lights.is_empty() || scene.render.landscape {
            return None;
        }
        let shown = || lights.lights.iter().filter(|light| light.power != Vec3::ZERO);
        // Light that comes back from what stands in many places is only worked out here.
        if local::reflective(scene, meshes, surfaces, cache) || (self.occluded && meshes.iter().any(|(object, _, _)| object.placed.is_some())) {
            return None;
        }
        let viewer = self.viewer.as_ref();
        let casting = |object: &Object, mesh: &Prepared| viewer.is_some() && casts_shadow(scene, object.id, mesh);
        let casters: Vec<_> =
            meshes.iter().filter(|(object, mesh, _)| casting(object, mesh)).map(|(_, mesh, world)| (Arc::clone(mesh), *world)).collect();
        let shadow = |light: &LightInfo| match viewer.filter(|_| light.casts && light.kind == LightKind::Sun) {
            Some(viewer) => Outline::of_sun(light.direction, [light.radius, light.angle], &casters, viewer, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS),
            None => Outline::default(),
        };
        let works = meshes.iter().zip(surfaces).map(|((object, mesh, world), surface)| {
            let brushed = crate::brushing(scene, object.material, *world).is_some();
            let plain = !(brushed || mesh.mesh.hair_ribbons || surface.textured() || surface.sheen.is_some());
            let nodes = surface.graph.as_ref().map(nodes);
            plain.then_some(Work {
                object: object.id,
                mesh,
                bounds: mesh.bounds,
                world: *world,
                base: surface.base,
                through: surface.through,
                metallic: surface.metallic,
                roughness: surface.roughness,
                emission: surface.emission,
                reflectance: surface.reflectance,
                alpha: surface.alpha,
                transmission: surface.transmission,
                alpha_mode: surface.alpha_mode,
                alpha_cutoff: surface.alpha_cutoff,
                one_sided: surface.one_sided,
                casts: casting(object, mesh),
                receives: receives(surface),
                nodes,
            })
        });
        let works = works.collect::<Option<Vec<_>>>()?;
        // The maps of lamps are drawn here: they keep more than depths. That takes a while, so it is last.
        let near = shown().filter(|light| light.kind != LightKind::Sun).cloned().collect();
        let mut near = Lights { lights: near, ..Lights::default() };
        self.cast_shadows(&mut near, cache);
        let map = |light: &LightInfo| near.lights.iter().find(|own| own.id == light.id)?.shadow.clone();
        let lamps = shown().map(|light| Lamp {
            kind: light.kind,
            position: light.position,
            direction: light.direction,
            power: light.power,
            spot_size: light.spot_size,
            emitter: light.emitter,
            shadow: shadow(light),
            map: map(light),
        });
        let lamps = lamps.collect();
        Some(Picture {
            width: projector.width,
            height: projector.height,
            samples: self.samples,
            view: projector.view,
            projection: projector.projection,
            perspective: projector.perspective,
            eye: projector.eye(),
            background: scene.world.color * scene.world.strength,
            occlusion: self.occluded.then(|| self.occlusion(cache)),
            works,
            lamps,
        })
    }

    /// The picture of the samples of [`Shot::picture`].
    pub fn finish(&self, canvas: Canvas) -> Canvas {
        self.finished(canvas, None, None)
    }

    /// The picture of these samples, with the see-through layers and the air of a landscape.
    pub(crate) fn finished(&self, canvas: Canvas, veil: Option<Canvas>, terrain: Option<Arc<landscape::Terrain>>) -> Canvas {
        let Self { scene, view, meshes, surfaces, samples, hdr, .. } = self;
        let (scene, samples) = (*scene, *samples);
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
            crate::apply_display(&mut image, display);
        }
        image
    }
}

/// A mesh of an object, and where it stands.
type Standing<'a> = (&'a Object, Arc<Prepared>, Mat4);

/// The meshes and their surfaces, those of an object that stands in many places once for each.
fn every_place(meshes: Vec<Standing<'_>>, surfaces: Vec<Surface>, camera_at: Mat4) -> (Vec<Standing<'_>>, Vec<Surface>) {
    if meshes.iter().all(|(object, _, _)| object.placed.is_none()) {
        return (meshes, surfaces);
    }
    let (mut all, mut worn) = (Vec::new(), Vec::new());
    for ((object, prepared, world), surface) in meshes.into_iter().zip(surfaces) {
        let Some(placed) = &object.placed else {
            all.push((object, prepared, world));
            worn.push(surface);
            continue;
        };
        let places: Vec<(usize, Mat4)> = placed.places.iter().map(|place| world * *place).enumerate().collect();
        worn.extend(parallel::map(&places, parallel::GRAIN, |(place, stand)| surface.placed(object, *place, &prepared, *stand, camera_at)));
        all.extend(places.into_iter().map(|(_, stand)| (object, Arc::clone(&prepared), stand)));
    }
    (all, worn)
}

/// The depth of the nearest thing in a camera's picture, read from a small one.
fn nearest_depth(view: &CameraView, width: u32, height: u32, casters: &[(Id, Arc<Prepared>, Mat4)]) -> f32 {
    let scale = (128.0 / width.max(height).max(1) as f32).min(1.0);
    let (across, down) = (((width as f32 * scale) as u32).max(1), ((height as f32 * scale) as u32).max(1));
    let projector = view.fit(across, down, width, height);
    let mut canvas = Canvas::new(across, down, [0.0; 4]);
    let mut lanes = Lanes::new(across, down, 1, false, |_, _| f32::INFINITY);
    let forward = projector.view.row(2);
    let turns = casters.iter().map(|(id, prepared, world)| Turn {
        prepared,
        world: *world,
        id: *id,
        flat_fill: false,
        tangents: false,
        index: 0,
        see_through: false,
    });
    lanes.draw(&mut canvas, &projector, turns, |nearest: &mut f32, _, fragment: Fragment| {
        *nearest = nearest.min(-forward.dot(fragment.position.extend(1.0)));
        [0.0; 4]
    });
    let nearest = lanes.lanes.iter().map(|lane| lane.state).fold(f32::INFINITY, f32::min);
    if nearest.is_finite() { nearest } else { 0.0 }
}

/// A picture to draw.
#[derive(Debug)]
pub struct Picture<'a> {
    /// Its size in samples, and how many of them a pixel has each way.
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub view: Mat4,
    pub projection: Mat4,
    pub perspective: bool,
    pub eye: Vec3,
    /// Behind everything, and the light that comes from all around.
    pub background: Vec3,
    /// Corners get less of that light.
    pub occlusion: Option<Occlusion>,
    pub works: Vec<Work<'a>>,
    pub lamps: Vec<Lamp>,
}

/// The most pixels of one mesh whose light from close by is evened out: more of them show none.
pub const MOST_EVENED: usize = local::MOST_EVENED;

/// What makes corners darker than what is open.
#[derive(Debug)]
pub struct Occlusion {
    /// How far away something does, in metres, and how strongly.
    pub distance: f32,
    pub strength: f32,
    /// Light comes back from what is as close as that: what its rays can meet. `None` when it does not.
    pub bounce: Option<Vec<Met>>,
}

/// Meshes that rays can meet, sorted for them.
#[derive(Debug)]
pub struct Met {
    pub tree: Arc<Tree>,
    /// The work that each of its meshes is.
    pub works: Vec<u32>,
}

/// Whether light that comes back from what is close shows on a surface: on one that is the same all over.
fn receives(surface: &Surface) -> bool {
    surface.alpha_mode == AlphaMode::Opaque
        && surface.transmission <= 0.0
        && surface.graph.is_none()
        && !surface.textured()
        && surface.metallic < 1.0
        && surface.base.max_element() > 0.0
}

/// The nodes of a surface.
#[derive(Debug, Clone, Copy)]
pub struct Nodes<'a> {
    /// Tells the nodes from any others.
    pub key: u64,
    pub program: &'a Program,
    /// The program that gives how much is there, where that changes from point to point.
    pub sheet: Option<&'a Program>,
    /// How much is there on the front and on the back otherwise.
    pub sides: [f32; 2],
    /// The mesh's attributes that the program reads, each triangle's together.
    pub attributes: &'a [[Vec4; 3]],
    /// What the program reads of the object as a whole.
    pub own: &'a [Vec4],
}

/// A mesh to draw, with its surface.
#[derive(Debug, Clone, Copy)]
pub struct Work<'a> {
    pub object: Id,
    pub mesh: &'a Arc<Prepared>,
    /// The mesh's box in its own space.
    pub bounds: Bounds,
    pub world: Mat4,
    pub base: Vec3,
    /// How much of what the base gives is light that falls on the other side and comes through.
    pub through: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub emission: Vec3,
    pub reflectance: Vec3,
    pub alpha: f32,
    pub transmission: f32,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    /// One of its sides is not there at all, and the other hides what is behind it.
    pub one_sided: bool,
    /// It keeps light from what is behind it.
    pub casts: bool,
    /// Light that comes back from what is close shows on it.
    pub receives: bool,
    /// What gives the values above point by point.
    pub nodes: Option<Nodes<'a>>,
}

impl Work<'_> {
    /// Whether the surface may leave parts of itself out where a ray meets it.
    pub fn may_be_missing(&self) -> bool {
        self.one_sided || self.alpha_mode == AlphaMode::Clip
    }

    /// Whether what is behind the surface may show through it.
    pub fn see_through(&self) -> bool {
        self.alpha_mode == AlphaMode::Blend || self.transmission > 0.0
    }
}

/// A light.
#[derive(Debug)]
pub struct Lamp {
    pub kind: LightKind,
    pub position: Vec3,
    pub direction: Vec3,
    pub power: Vec3,
    /// How wide a spot's cone is, in radians.
    pub spot_size: f32,
    pub emitter: Emitter,
    /// The depth pictures to draw for a sun. Without any, nothing keeps its light away.
    pub shadow: Outline,
    /// The shadow map of any other light, unless nothing keeps its light away.
    pub map: Option<Arc<ShadowMap>>,
}

fn nodes(graph: &Graph) -> Nodes<'_> {
    let look = &graph.look;
    let (sheet, sides) = match &look.cover {
        Cover::Whole => (None, [1.0; 2]),
        Cover::Sides(sides) => (None, *sides),
        Cover::Nodes(sheet) => (Some(sheet), [1.0; 2]),
    };
    Nodes { key: look.key, program: &look.program, sheet, sides, attributes: graph.attributes(), own: graph.own() }
}
