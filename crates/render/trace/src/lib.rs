//! The Scene kit's path tracer: progressive, physically based final renders through the scene
//! camera, in watts and W/m² (`lights`). Each pass adds one sample to
//! every pixel; a pass can be split into rows across calls, so a page's worker can render a
//! little at a time. Samples are seeded by render, pixel, and pass, so the same scene and
//! options always give the same picture however the work is split.
//!
//! Cameras focus through a thin lens with a round or bladed opening; motion blur traces each
//! sample at a time while the shutter is open (what moves is kept at evenly spaced times across
//! the shutter, straight between them); media fill the world and closed meshes whose shader
//! group has a Volume (`volume`).
//!
//! The work can also be split across workers: each traces a shard (every `count`-th row, from
//! row `index`) and answers its rows' sums ([`Tracer::sums`]), which a collector without a scene
//! of its own merges ([`Tracer::merge`]). A row's sums are made the same way in a shard as in a
//! whole render, so the merged picture is the single tracer's, bit for bit.
#![forbid(unsafe_code)]

pub mod bsdf;
pub use kition_scene_raster::bvh;
mod denoise;
mod emitters;
pub mod glass;
mod hair;
pub mod lights;
mod lines;
pub mod lobes;
pub mod passes;
mod rays;
pub mod sampling;
mod shared;
mod strands;
mod subsurface;
pub mod volume;

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::node_tree::Tree;
use kition_scene_model::{AlphaMode, Id, ObjectData, Scene};
use kition_scene_raster::cache::Prepared;
use kition_scene_raster::environment::Environment;
use kition_scene_raster::texture::{Texture, TextureCache};
use kition_scene_raster::view::{Projector, camera_view};
use kition_scene_shader::{Closure, Pictures, Point, Program, Ray, RayKind, Reading, Scratch, Space};
use serde::{Deserialize, Serialize};

use bsdf::{Rise, Surface};
use bvh::{Bvh, MotionBvh, Triangle};
use emitters::Emitters;
use glass::{Dielectric, Layered};
use lights::{Lamp, LightSample, Shape};
use lobes::{Lobes, blur_after};
use passes::{Sample, Sums as PassSums};
use rays::Rays;
use sampling::{Frame, Purpose, Rng, power_heuristic};
use volume::Medium;

/// How a render is made.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TraceOptions {
    /// Samples per pixel.
    pub samples: u32,
    /// The longest path, in bounces after the first hit.
    pub bounces: u32,
    /// Smooths the noise away, guided by surface colours and normals, and softens light that
    /// reaches a matt surface through glass or off a mirror ([`lobes::blur_after`]), which leaves
    /// specks otherwise. Without it such light keeps its sharp edges.
    pub denoise: bool,
    pub seed: u64,
    /// The brightest a sample of light that bounced more than once may be (10 by default); 0 leaves it
    /// unclamped.
    pub clamp_indirect: f32,
    /// How often light may scatter in a volume before the path ends; 0 (the default) lights each
    /// scattering point directly only.
    pub volume_bounces: u32,
    /// Keep the light passes (diffuse and glossy direct, indirect, and colour, and emission)
    /// as well as the picture.
    pub passes: bool,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self { samples: 64, bounces: 4, denoise: false, seed: 0, clamp_indirect: 10.0, volume_bounces: 0, passes: false }
    }
}

/// The largest sample count.
pub const MAX_SAMPLES: u32 = 4096;
/// The longest path.
pub const MAX_BOUNCES: u32 = 32;
/// The most triangles a render keeps (a moving triangle counts once per time it is kept at, a mesh
/// that stands in many places once for all of them).
pub const MAX_TRIANGLES: usize = 8_000_000;
/// The times across the shutter that moving objects and cameras are kept at.
pub const MOTION_STEPS: usize = 9;
/// The most surfaces of volumes a path passes through.
const MAX_CROSSINGS: u32 = 128;

/// How far a render has got.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Complete passes (samples every pixel has).
    pub samples: u32,
    pub target: u32,
    /// From 0 to 1.
    pub fraction: f32,
    pub done: bool,
}

#[derive(Debug, Clone)]
struct MaterialData {
    base: Vec3,
    metallic: f32,
    roughness: f32,
    emission: Vec3,
    sheen: kition_scene_shader::Sheen,
    base_texture: Option<Arc<Texture>>,
    metallic_roughness_texture: Option<Arc<Texture>>,
    specular_texture: Option<Arc<Texture>>,
    emission_texture: Option<Arc<Texture>>,
    normal_texture: Option<Arc<Texture>>,
    normal_strength: f32,
    alpha: f32,
    alpha_mode: AlphaMode,
    alpha_cutoff: f32,
    transmission: f32,
    ior: f32,
    /// The shader group, when the material has one: it gives the surface in place of the
    /// values above.
    program: Option<Arc<Program>>,
    /// What passes straight through the group's surface, when some may.
    cover: Option<Arc<Program>>,
    /// Whether the material has a surface; one with only a volume lets light past its boundary.
    surface: bool,
    /// The volume inside the material's closed meshes.
    medium: Option<Medium>,
}

impl MaterialData {
    /// The surface for objects without a material: grey 0.8.
    fn fallback() -> Self {
        Self {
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
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            transmission: 0.0,
            ior: 1.5,
            program: None,
            cover: None,
            surface: true,
            medium: None,
        }
    }

    /// How much of the surface is there, from the alpha at a point (alpha × the image's).
    fn coverage(&self, alpha: f32) -> f32 {
        match self.alpha_mode {
            AlphaMode::Opaque => 1.0,
            AlphaMode::Clip => {
                if alpha >= self.alpha_cutoff {
                    1.0
                } else {
                    0.0
                }
            }
            AlphaMode::Blend => alpha.clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Shading {
    normals: [Vec3; 3],
    uvs: Option<[Vec2; 3]>,
    /// World tangents with the bitangent sign in `w`, for normal maps and surface shaders.
    tangents: Option<[Vec4; 3]>,
    /// The triangle's outward normal (its winding's side).
    geometric: Vec3,
    material: u32,
    /// The object's index in `World::spaces`.
    object: u32,
    /// The triangle's place in `World::reads`; past its end for one whose material reads no
    /// attributes.
    read: u32,
}

/// A triangle whose material reads attributes of the mesh.
#[derive(Debug, Clone, Copy)]
struct Read {
    /// Where its corners begin in `World::attributes`.
    first: u32,
    /// How its second and third corner's shares change with the position, at the frame: in the
    /// world, or for a mesh that is kept once in the mesh's own space.
    across: [Vec3; 2],
    kept_once: bool,
}

/// A thin lens: depth of field for perspective cameras.
#[derive(Debug, Clone, Copy)]
struct Lens {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    /// The opening's radius in metres.
    radius: f32,
    /// Metres along `forward` that are sharp.
    focus: f32,
    /// A polygonal opening's blades (0: round), their turn, and the height-over-width ratio.
    blades: u32,
    rotation: f32,
    ratio: f32,
}

impl Lens {
    /// A point on the opening, relative to its centre in the lens plane (right, up), from two
    /// uniform numbers: evenly spread over the disk or the polygon.
    fn point(&self, u: Vec2) -> Vec2 {
        let unit = if self.blades >= 3 {
            // A polygon with corners on the unit circle at π/n + 2πk/n + rotation: pick one of its n triangles, then a point in it.
            let n = self.blades as f32;
            let pick = u.x * n;
            let k = pick.floor().min(n - 1.0);
            let (s, t) = ((pick - k).min(1.0), u.y);
            let corner = |index: f32| {
                let angle = std::f32::consts::PI / n + std::f32::consts::TAU * index / n + self.rotation;
                Vec2::new(angle.cos(), angle.sin())
            };
            // Uniform in the triangle (centre, corner k, corner k + 1).
            let root = s.sqrt();
            corner(k) * (root * (1.0 - t)) + corner(k + 1.0) * (root * t)
        } else {
            sampling::concentric_disk(u)
        };
        let ratio = if self.ratio.is_finite() && self.ratio > 0.0 { self.ratio } else { 1.0 };
        Vec2::new(unit.x / ratio, unit.y) * self.radius
    }
}

/// The camera at one time: its projection and lens.
#[derive(Debug, Clone)]
struct Eye {
    camera: Projector,
    lens: Option<Lens>,
}

/// What the tracer renders: the scene's surfaces, materials, lights, world, and camera.
#[derive(Debug)]
struct World {
    bvh: Bvh,
    shading: Vec<Shading>,
    materials: Vec<MaterialData>,
    lights: Vec<Lamp>,
    background: Vec3,
    /// The world image, lighting the scene in place of `background`.
    environment: Option<Arc<Environment>>,
    /// Some material lets light past by its alpha, or has only a volume: shadow rays look at
    /// what they hit.
    alpha: bool,
    /// The camera at each time across the shutter (one when it does not move).
    eyes: Vec<Eye>,
    /// Triangles that move while the shutter is open; their shading follows the still ones'
    /// in `shading` (hit indices from `still` on).
    motion: MotionBvh,
    /// The moving triangles at each step (`moving[i * steps + s]`), and their corner normals.
    moving: Vec<Triangle>,
    moving_normals: Vec<[Vec3; 3]>,
    steps: usize,
    /// Meshes that stand in many places, kept once; their triangles are numbered past `shading`.
    shared: shared::Shared,
    /// Fur and hair, its pieces numbered past all triangles.
    strands: strands::Strands,
    /// How many triangles do not move.
    still: u32,
    /// Each object's space, for shader groups, and the object it is.
    spaces: Vec<Space>,
    objects: Vec<Id>,
    /// How each object (by its index in `spaces`) takes part in Freestyle lines.
    line_art: Vec<kition_scene_model::LineArtUsage>,
    /// Whether each object keeps light from what is behind it, and whether any does not.
    casts_shadow: Vec<bool>,
    all_cast: bool,
    /// The rays that do not meet each object, and whether it matters what kind of ray one is.
    unseen: Vec<Rays>,
    some_unseen: bool,
    /// The material each material slot is (none for the fallback surface).
    material_ids: Vec<Option<Id>>,
    /// The world's volume.
    medium: Option<Medium>,
    /// Where lights that are not suns are, for sampling points in media near them.
    light_points: Vec<Vec3>,
    /// Some medium scatters light.
    media: bool,
    /// The still surfaces that give light, for lighting others straight from them.
    emitters: Emitters,
    /// The corners' values of the attributes shader groups read, a triangle's together.
    attributes: Vec<[Vec4; 3]>,
    reads: Vec<Read>,
    /// What shader groups read of each object as a whole, and where that of each begins (by its
    /// index in `spaces`).
    own: Vec<Vec4>,
    own_first: Vec<u32>,
    /// How wide a pixel is at the camera, and how much wider for each metre from it.
    pixel: Vec2,
    /// How many pixels wide the window is that camera samples are spread by (0: the pixel).
    window: f32,
}

/// The first bytes of a shard's sums.
const SUMS_MAGIC: &[u8; 4] = b"KCTS";
/// The layout of the sums.
const SUMS_VERSION: u32 = 2;

/// A render in progress.
#[derive(Debug)]
pub struct Tracer {
    /// What is rendered; `None` for a collector, which only merges shards' sums.
    world: Option<World>,
    options: TraceOptions,
    width: u32,
    height: u32,
    /// Summed radiance per pixel.
    sum: Vec<Vec3>,
    /// The first surface's colour and normal per pixel (summed), to guide the denoiser.
    albedo: Vec<Vec3>,
    normal: Vec<Vec3>,
    /// The light passes' sums, when the options ask for them.
    passes: Option<PassSums>,
    /// The rows this tracer renders (every row, or a shard's), in order.
    rows: Vec<u32>,
    /// Samples each row has.
    counts: Vec<u32>,
    /// Complete passes over `rows`, and the next of them in the pass under way.
    pass: u32,
    cursor: usize,
    /// How the picture's light is shown (the scene's colour management).
    display: kition_scene_model::color::ColorManagement,
    /// Freestyle lines over the finished picture, when the scene draws them.
    freestyle: Option<kition_scene_model::Freestyle>,
    /// How much of each pixel the lines cover, worked out once the render is done.
    line_cover: std::sync::OnceLock<Vec<f32>>,
}

impl Tracer {
    /// Prepares a render of `scene` through its camera at its render size.
    pub fn new(scene: &Scene, options: TraceOptions) -> Result<Self, String> {
        Self::shard(scene, options, 0, 1)
    }

    /// Prepares shard `index` of `count` of a render: every `count`-th row from row `index`.
    pub fn shard(scene: &Scene, options: TraceOptions, index: u32, count: u32) -> Result<Self, String> {
        if count == 0 || index >= count {
            return Err("invalid-params: the shard is not one of the render's".into());
        }
        let mut tracer = Self::final_render(scene, options)?;
        tracer.world = Some(Self::final_world(scene, tracer.width, tracer.height)?);
        tracer.rows = (index..tracer.height).step_by(count as usize).collect();
        Ok(tracer)
    }

    /// A render that traces nothing itself and is made of its shards' sums ([`Tracer::merge`]).
    /// It keeps the scene's geometry only when it draws Freestyle lines over the picture.
    pub fn collector(scene: &Scene, options: TraceOptions) -> Result<Self, String> {
        let mut tracer = Self::final_render(scene, options)?;
        if tracer.freestyle.is_some() {
            tracer.world = Some(Self::final_world(scene, tracer.width, tracer.height)?);
        }
        Ok(tracer)
    }

    /// A final render of `scene` at its render size, its colour management and its lines.
    fn final_render(scene: &Scene, options: TraceOptions) -> Result<Self, String> {
        scene.camera.ok_or("not-allowed: the scene has no camera")?;
        let mut tracer = Self::empty(scene.render.width, scene.render.height, options)?;
        tracer.display = scene.render.color_management;
        tracer.freestyle = scene.render.freestyle.enabled.then_some(scene.render.freestyle);
        Ok(tracer)
    }

    /// The scene through its camera, for a final render `width` × `height`.
    fn final_world(scene: &Scene, width: u32, height: u32) -> Result<World, String> {
        let camera_id = scene.camera.ok_or("not-allowed: the scene has no camera")?;
        let camera = camera_view(scene, camera_id).ok_or("not-allowed: the scene camera is not a camera")?.fit(width, height, width, height);
        compile(scene, camera, Some(camera_id), None, true)
    }

    fn empty(width: u32, height: u32, options: TraceOptions) -> Result<Self, String> {
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 8192 * 8192 {
            return Err("invalid-params: the render size is out of range".into());
        }
        let options = TraceOptions {
            samples: options.samples.clamp(1, MAX_SAMPLES),
            bounces: options.bounces.min(MAX_BOUNCES),
            clamp_indirect: if options.clamp_indirect.is_finite() { options.clamp_indirect.max(0.0) } else { 0.0 },
            ..options
        };
        let count = width as usize * height as usize;
        Ok(Self {
            world: None,
            options,
            width,
            height,
            sum: vec![Vec3::ZERO; count],
            albedo: vec![Vec3::ZERO; count],
            normal: vec![Vec3::ZERO; count],
            passes: options.passes.then(|| PassSums::new(count)),
            rows: Vec::new(),
            counts: vec![0; height as usize],
            pass: 0,
            cursor: 0,
            display: kition_scene_model::color::ColorManagement::default(),
            freestyle: None,
            line_cover: std::sync::OnceLock::new(),
        })
    }

    /// A still viewport through an arbitrary projection, using exactly the viewport's
    /// evaluated meshes. Camera views keep depth of field; orbit views have a pinhole.
    /// Motion blur and compositing belong to final renders, not interactive viewports.
    pub fn viewport(
        scene: &Scene,
        camera: Projector,
        camera_id: Option<Id>,
        options: TraceOptions,
        meshes: &HashMap<Id, Arc<Prepared>>,
    ) -> Result<Self, String> {
        if !camera.view.is_finite() || !camera.projection.is_finite() {
            return Err("invalid-params: the viewport projection must be finite".into());
        }
        let mut tracer = Self::empty(camera.width, camera.height, options)?;
        tracer.display = scene.render.color_management;
        tracer.rows = (0..camera.height).collect();
        tracer.world = Some(compile(scene, camera, camera_id, Some(meshes), false)?);
        Ok(tracer)
    }

    /// Changes the sample target without rebuilding geometry, lights, textures, or the BVH.
    /// Lowering the target starts a new accumulation with the same compiled scene.
    pub fn set_samples(&mut self, samples: u32) {
        let samples = samples.clamp(1, MAX_SAMPLES);
        if samples < self.options.samples {
            self.sum.fill(Vec3::ZERO);
            self.albedo.fill(Vec3::ZERO);
            self.normal.fill(Vec3::ZERO);
            self.counts.fill(0);
            self.pass = 0;
            self.cursor = 0;
            self.passes = self.options.passes.then(|| PassSums::new(self.sum.len()));
        }
        self.options.samples = samples;
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn options(&self) -> TraceOptions {
        self.options
    }

    /// How far the render has got: over its own rows, or for a collector, every row.
    pub fn progress(&self) -> Progress {
        let target = self.options.samples;
        let counts: Vec<u32> = if self.world.is_some() {
            self.rows.iter().map(|y| self.counts.get(*y as usize).copied().unwrap_or(0)).collect()
        } else {
            self.counts.clone()
        };
        let samples = counts.iter().copied().min().unwrap_or(target).min(target);
        let rows: f64 = counts.iter().map(|count| f64::from((*count).min(target))).sum();
        let total = f64::from(target) * counts.len() as f64;
        Progress { samples, target, fraction: (rows / total.max(1.0)).min(1.0) as f32, done: samples >= target }
    }

    /// Renders `rows` more rows of the pass under way (starting the next pass as one ends).
    pub fn step_rows(&mut self, rows: u32) -> Progress {
        for _ in 0..rows {
            if self.pass >= self.options.samples || self.rows.is_empty() {
                break;
            }
            if let Some(y) = self.rows.get(self.cursor).copied() {
                self.trace_row(y);
                if let Some(count) = self.counts.get_mut(y as usize) {
                    *count += 1;
                }
            }
            self.cursor += 1;
            if self.cursor >= self.rows.len() {
                self.cursor = 0;
                self.pass += 1;
            }
        }
        self.progress()
    }

    /// This tracer's rows so far, for a collector to merge: a header ("KCTS", the layout, the
    /// width, height, samples, the number of buffers, and the number of rows), then per row its
    /// index, its samples, and per buffer (radiance, albedo, normal, then the light passes when
    /// kept) its sums (RGB, little-endian f32) per pixel.
    pub fn sums(&self) -> Vec<u8> {
        let width = self.width as usize;
        let buffers = self.buffers();
        let mut out = Vec::with_capacity(28 + self.rows.len() * (8 + width * 12 * buffers.len()));
        out.extend(SUMS_MAGIC);
        for value in [SUMS_VERSION, self.width, self.height, self.options.samples, buffers.len() as u32, self.rows.len() as u32] {
            out.extend(value.to_le_bytes());
        }
        for y in &self.rows {
            out.extend(y.to_le_bytes());
            out.extend(self.counts.get(*y as usize).copied().unwrap_or(0).to_le_bytes());
            let start = *y as usize * width;
            for buffer in &buffers {
                for pixel in buffer.get(start..start + width).unwrap_or(&[]) {
                    for channel in pixel.to_array() {
                        out.extend(channel.to_le_bytes());
                    }
                }
            }
        }
        out
    }

    /// The buffers the sums carry.
    fn buffers(&self) -> Vec<&Vec<Vec3>> {
        let mut out = vec![&self.sum, &self.albedo, &self.normal];
        if let Some(passes) = &self.passes {
            out.extend(passes.buffers.iter());
        }
        out
    }

    /// Takes a shard's sums ([`Tracer::sums`]) in place of what this tracer had for its rows.
    pub fn merge(&mut self, sums: &[u8]) -> Result<Progress, String> {
        let bad = || "invalid-params: these are not this render's sums".to_string();
        let mut at = 0usize;
        let word = |at: &mut usize| -> Result<u32, String> {
            let bytes: [u8; 4] = sums.get(*at..*at + 4).and_then(|bytes| bytes.try_into().ok()).ok_or_else(bad)?;
            *at += 4;
            Ok(u32::from_le_bytes(bytes))
        };
        if sums.get(..4) != Some(SUMS_MAGIC.as_slice()) {
            return Err(bad());
        }
        at += 4;
        let header = [word(&mut at)?, word(&mut at)?, word(&mut at)?, word(&mut at)?, word(&mut at)?];
        let count = self.buffers().len();
        if header != [SUMS_VERSION, self.width, self.height, self.options.samples, count as u32] {
            return Err(bad());
        }
        let rows = word(&mut at)? as usize;
        let width = self.width as usize;
        if rows > self.height as usize || sums.len() != 28 + rows * (8 + width * 12 * count) {
            return Err(bad());
        }
        for _ in 0..rows {
            let y = word(&mut at)? as usize;
            let samples = word(&mut at)?;
            if y >= self.height as usize || samples > self.options.samples {
                return Err(bad());
            }
            if let Some(slot) = self.counts.get_mut(y) {
                *slot = samples;
            }
            let mut buffers = vec![&mut self.sum, &mut self.albedo, &mut self.normal];
            if let Some(passes) = &mut self.passes {
                buffers.extend(passes.buffers.iter_mut());
            }
            for buffer in buffers {
                for x in 0..width {
                    let mut channels = [0.0f32; 3];
                    for channel in &mut channels {
                        *channel = f32::from_bits(word(&mut at)?);
                    }
                    if let Some(pixel) = buffer.get_mut(y * width + x) {
                        *pixel = Vec3::from_array(channels);
                    }
                }
            }
        }
        Ok(self.progress())
    }

    /// The light passes so far, by the Render Layers output that shows each (`Diffuse Direct`,
    /// ...), as linear RGBA per pixel; `None` unless the options asked for them. Direct and
    /// indirect light are divided by their colour.
    pub fn passes(&self) -> Option<std::collections::BTreeMap<String, Vec<[f32; 4]>>> {
        let passes = self.passes.as_ref()?;
        let counts: Vec<f32> = (0..self.width as usize * self.height as usize)
            .map(|index| self.samples_at((index / self.width.max(1) as usize) as u32).max(1) as f32)
            .collect();
        Some(passes.finish(&counts))
    }

    /// Renders for about `budget_ms` milliseconds by the clock `now` (milliseconds), at least
    /// one row.
    pub fn step(&mut self, budget_ms: f64, now: &dyn Fn() -> f64) -> Progress {
        let start = now();
        loop {
            let progress = self.step_rows(1);
            if progress.done || now() - start >= budget_ms {
                return progress;
            }
        }
    }

    /// Advances a viewport until its next complete sample or the cooperative time budget.
    /// Stopping at pass boundaries lets the editor publish whole passes without doing a full
    /// raster composition for every partial row batch.
    pub fn step_preview(&mut self, budget_ms: f64, now: &dyn Fn() -> f64) -> Progress {
        let started = now();
        let samples = self.progress().samples;
        // A row cap also yields when a host clock stalls or moves backwards.
        for _ in 0..32 {
            let progress = self.step_rows(1);
            if progress.done || progress.samples != samples || now() - started >= budget_ms {
                return progress;
            }
        }
        self.progress()
    }

    /// Renders to the end: the pass under way row by row, then each remaining pass's rows on
    /// every core (outside the web page, which has one), each pixel summed in the same order, so
    /// the picture is the one stepping row by row makes.
    pub fn finish(&mut self) -> Progress {
        let threads = if cfg!(target_arch = "wasm32") { 1 } else { std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get) };
        if threads > 1 && self.passes.is_none() && self.world.is_some() {
            while self.cursor != 0 && self.pass < self.options.samples {
                self.step_rows(1);
            }
            while self.pass < self.options.samples && !self.rows.is_empty() {
                self.parallel_pass(threads);
            }
            return self.progress();
        }
        let rows = (self.options.samples.saturating_sub(self.pass)).saturating_mul(self.rows.len() as u32);
        self.step_rows(rows.saturating_add(1))
    }

    /// One whole pass over this tracer's rows, shared out between `threads` threads a row at a
    /// time (rows through the scene take longer than rows of sky).
    fn parallel_pass(&mut self, threads: usize) {
        let Some(world) = &self.world else { return };
        let (options, width, rows, counts) = (&self.options, self.width, &self.rows, &self.counts);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let traced: Vec<(u32, Vec<[Vec3; 3]>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads.min(rows.len()))
                .map(|_| {
                    scope.spawn(|| {
                        let mut done = Vec::new();
                        while let Some(&y) = rows.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            done.push((y, row_samples(world, options, width, y, counts.get(y as usize).copied().unwrap_or(0))));
                        }
                        done
                    })
                })
                .collect();
            workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
        });
        for (y, samples) in traced {
            let row = y as usize * width as usize;
            for (x, [radiance, albedo, normal]) in samples.into_iter().enumerate() {
                if let Some(sum) = self.sum.get_mut(row + x) {
                    *sum += radiance;
                }
                if let Some(stored) = self.albedo.get_mut(row + x) {
                    *stored += albedo;
                }
                if let Some(stored) = self.normal.get_mut(row + x) {
                    *stored += normal;
                }
            }
            if let Some(count) = self.counts.get_mut(y as usize) {
                *count += 1;
            }
        }
        self.pass += 1;
    }

    fn samples_at(&self, y: u32) -> u32 {
        self.counts.get(y as usize).copied().unwrap_or(0)
    }

    /// The picture so far as linear RGB per pixel (denoised when the options ask and the render
    /// is done).
    pub fn linear(&self) -> Vec<Vec3> {
        let mut colour = Vec::with_capacity(self.sum.len());
        let denoise = self.options.denoise && self.progress().done;
        let mut albedo = Vec::with_capacity(if denoise { self.sum.len() } else { 0 });
        let mut normal = Vec::with_capacity(if denoise { self.sum.len() } else { 0 });
        for y in 0..self.height {
            let count = self.samples_at(y).max(1) as f32;
            let row = y as usize * self.width as usize;
            for x in 0..self.width as usize {
                let slot = row + x;
                colour.push(self.sum.get(slot).copied().unwrap_or(Vec3::ZERO) / count);
                if denoise {
                    albedo.push(self.albedo.get(slot).copied().unwrap_or(Vec3::ZERO) / count);
                    normal.push(self.normal.get(slot).copied().unwrap_or(Vec3::ZERO).normalize_or_zero());
                }
            }
        }
        let mut picture = if denoise { denoise::atrous(&colour, &albedo, &normal, self.width, self.height) } else { colour };
        if let (Some(style), Some(world), true) = (&self.freestyle, &self.world, self.progress().done) {
            let cover = self.line_cover.get_or_init(|| lines::coverage(world, self.width, self.height, style));
            let ink = Vec3::from(style.color);
            for (pixel, share) in picture.iter_mut().zip(cover) {
                *pixel = pixel.lerp(ink, share.clamp(0.0, 1.0));
            }
        }
        picture
    }

    /// The picture so far, as straight-alpha sRGB RGBA8, through the scene's colour management.
    pub fn image(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.sum.len() * 4);
        for pixel in self.linear() {
            let [r, g, b] = self.display.apply(pixel.to_array()).map(kition_scene_raster::draw::encode);
            out.extend([r, g, b, 255]);
        }
        out
    }

    fn trace_row(&mut self, y: u32) {
        let width = self.width;
        let Some(world) = &self.world else { return };
        let pass = self.counts.get(y as usize).copied().unwrap_or(0);
        if self.passes.is_none() {
            let row = y as usize * width as usize;
            for (x, [radiance, albedo, normal]) in row_samples(world, &self.options, width, y, pass).into_iter().enumerate() {
                if let Some(sum) = self.sum.get_mut(row + x) {
                    *sum += radiance;
                }
                if let Some(stored) = self.albedo.get_mut(row + x) {
                    *stored += albedo;
                }
                if let Some(stored) = self.normal.get_mut(row + x) {
                    *stored += normal;
                }
            }
            return;
        }
        for x in 0..width {
            let pixel = u64::from(y) * u64::from(width) + u64::from(x);
            let mut rng = Rng::for_sample(self.options.seed, pixel, u64::from(pass));
            let (origin, direction, time) = world.camera_sample(x, y, &mut rng);
            let mut sample = self.passes.as_ref().map(|_| Sample::default());
            let (radiance, albedo, normal) = radiance(world, &self.options, origin, direction, time, &mut rng, sample.as_mut());
            if let (Some(passes), Some(sample)) = (self.passes.as_mut(), sample) {
                passes.add(pixel as usize, &sample);
            }
            let slot = pixel as usize;
            if let Some(sum) = self.sum.get_mut(slot) {
                *sum += if radiance.is_finite() { radiance } else { Vec3::ZERO };
            }
            if let Some(stored) = self.albedo.get_mut(slot) {
                *stored += albedo;
            }
            if let Some(stored) = self.normal.get_mut(slot) {
                *stored += normal;
            }
        }
    }
}

/// Sample `pass` of each pixel of row `y`: its radiance (zero when not finite), first-surface
/// colour and normal, as `Tracer::trace_row` adds them up.
fn row_samples(world: &World, options: &TraceOptions, width: u32, y: u32, pass: u32) -> Vec<[Vec3; 3]> {
    (0..width)
        .map(|x| {
            let pixel = u64::from(y) * u64::from(width) + u64::from(x);
            let mut rng = Rng::for_sample(options.seed, pixel, u64::from(pass));
            let (origin, direction, time) = world.camera_sample(x, y, &mut rng);
            let (radiance, albedo, normal) = radiance(world, options, origin, direction, time, &mut rng, None);
            [if radiance.is_finite() { radiance } else { Vec3::ZERO }, albedo, normal]
        })
        .collect()
}

impl Eye {
    /// The ray through picture point (`x`, `y`), through the lens point `lens` (two uniform
    /// numbers) when the camera has depth of field.
    fn ray(&self, x: f32, y: f32, lens_sample: Option<Vec2>) -> (Vec3, Vec3) {
        let (mut origin, mut direction) = self.camera.ray(x, y);
        if let (Some(lens), Some(u)) = (&self.lens, lens_sample) {
            // Through a point on the lens towards where the pinhole ray meets the focal plane.
            let along = direction.dot(lens.forward);
            if along > 1e-6 {
                let focal = lens.eye + direction * (lens.focus / along);
                let at = lens.point(u);
                origin = lens.eye + lens.right * at.x + lens.up * at.y;
                direction = (focal - origin).normalize_or_zero();
            }
        }
        (origin, direction)
    }
}

impl World {
    /// A camera ray for one sample of pixel (`x`, `y`), and its time across the shutter.
    fn camera_sample(&self, x: u32, y: u32, rng: &mut Rng) -> (Vec3, Vec3, f32) {
        let mut jitter = rng.next2();
        if self.window > 0.0 {
            jitter = Vec2::new(sampling::window_offset(jitter.x, self.window), sampling::window_offset(jitter.y, self.window)) + 0.5;
        }
        let lens = self.eyes.iter().any(|eye| eye.lens.is_some()).then(|| rng.next2());
        let time = if self.steps > 1 { rng.uniform() } else { 0.5 };
        let (origin, direction) = self.camera_ray(x as f32 + jitter.x, y as f32 + jitter.y, lens, time);
        (origin, direction, time)
    }

    /// The camera's ray at `time` (0 to 1 across the shutter): between the eyes on either side.
    fn camera_ray(&self, x: f32, y: f32, lens: Option<Vec2>, time: f32) -> (Vec3, Vec3) {
        let first = self.eyes.first().map_or((Vec3::ZERO, Vec3::NEG_Z), |eye| eye.ray(x, y, lens));
        if self.eyes.len() < 2 {
            return first;
        }
        let (index, share) = MotionBvh::bracket(self.eyes.len(), time);
        let (Some(a), Some(b)) = (self.eyes.get(index), self.eyes.get(index + 1)) else { return first };
        let ((oa, da), (ob, db)) = (a.ray(x, y, lens), b.ray(x, y, lens));
        (oa.lerp(ob, share), da.lerp(db, share).normalize_or_zero())
    }

    /// Whether the object of triangle `index` keeps light from what is behind it.
    fn casts_shadow_at(&self, index: u32) -> bool {
        self.all_cast || self.shading_of(index).and_then(|data| self.casts_shadow.get(data.object as usize)).is_none_or(|casts| *casts)
    }

    /// The rays that do not meet the object of triangle `index`.
    fn unseen_at(&self, index: u32) -> Rays {
        if !self.some_unseen {
            return Rays::NONE;
        }
        self.shading_of(index).and_then(|data| self.unseen.get(data.object as usize)).copied().unwrap_or(Rays::NONE)
    }

    /// The nearest triangle the camera sees along a ray, whatever its alpha.
    fn seen_by_camera(&self, mut origin: Vec3, direction: Vec3) -> Option<bvh::Hit> {
        let mut gone = 0.0;
        for _ in 0..MAX_CROSSINGS {
            let hit = self.intersect(origin, direction, f32::INFINITY, false, 0.5)?;
            if !self.unseen_at(hit.triangle).covers(Rays::CAMERA) {
                return Some(bvh::Hit { distance: hit.distance + gone, ..hit });
            }
            let next = offset(origin + direction * hit.distance, direction, direction);
            gone += next.distance(origin);
            origin = next;
        }
        None
    }

    /// Where a ray that goes on past `hit` starts again.
    fn past(&self, hit: &bvh::Hit, origin: Vec3, direction: Vec3, time: f32) -> Vec3 {
        if let Some(spot) = self.strands.spot(hit, direction) {
            return origin + direction * (hit.distance + spot.radius + 1e-6 * spot.centre.abs().max_element());
        }
        let geometric = self.shading_of(hit.triangle).map_or(direction, |data| self.normals_at(hit.triangle, &data, time).0);
        offset(origin + direction * hit.distance, geometric, direction)
    }

    /// The nearest triangle or strand along a ray at `time`.
    fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool, time: f32) -> Option<bvh::Hit> {
        let face = self.meet_faces(origin, direction, far, any, time);
        if self.strands.is_empty() || (any && face.is_some()) {
            return face;
        }
        self.strands.intersect(origin, direction, face.map_or(far, |hit| hit.distance), any).or(face)
    }

    /// The nearest triangle along a ray at `time`, still or moving.
    fn meet_faces(&self, origin: Vec3, direction: Vec3, far: f32, any: bool, time: f32) -> Option<bvh::Hit> {
        let mut still = self.bvh.intersect(origin, direction, 0.0, far, any);
        if !self.shared.is_empty() && !(any && still.is_some()) {
            let far = still.map_or(far, |hit| hit.distance);
            still = self.shared.intersect(origin, direction, far, any).or(still);
        }
        if self.motion.is_empty() || (any && still.is_some()) {
            return still;
        }
        let far = still.map_or(far, |hit| hit.distance);
        let moving = self.motion.intersect(origin, direction, 0.0, far, any, time).map(|hit| bvh::Hit { triangle: hit.triangle + self.still, ..hit });
        moving.or(still)
    }

    /// A moving triangle's corners and normals at `time`.
    fn moving_at(&self, index: usize, time: f32) -> Option<(Triangle, [Vec3; 3])> {
        let steps = self.steps.max(1);
        let base = index * steps;
        if steps == 1 {
            return Some((*self.moving.get(base)?, *self.moving_normals.get(base)?));
        }
        let (first, share) = MotionBvh::bracket(steps, time);
        let (a, b) = (self.moving.get(base + first)?, self.moving.get(base + first + 1)?);
        let (na, nb) = (self.moving_normals.get(base + first)?, self.moving_normals.get(base + first + 1)?);
        let triangle = Triangle { a: a.a.lerp(b.a, share), edge1: a.edge1.lerp(b.edge1, share), edge2: a.edge2.lerp(b.edge2, share) };
        let [a0, a1, a2] = *na;
        let [b0, b1, b2] = *nb;
        Some((triangle, [a0.lerp(b0, share), a1.lerp(b1, share), a2.lerp(b2, share)].map(Vec3::normalize_or_zero)))
    }

    /// The outward normal and corner normals of triangle `index` at `time`.
    fn normals_at(&self, index: u32, data: &Shading, time: f32) -> (Vec3, [Vec3; 3]) {
        let Some(moving) = index.checked_sub(self.still) else { return (data.geometric, data.normals) };
        let Some((triangle, normals)) = self.moving_at(moving as usize, time) else { return (data.geometric, data.normals) };
        let mut geometric = triangle.edge1.cross(triangle.edge2).normalize_or_zero();
        // The still copy's outward normal says which side the winding faces.
        if geometric.dot(data.geometric) < 0.0 {
            geometric = -geometric;
        }
        (if geometric == Vec3::ZERO { data.geometric } else { geometric }, normals)
    }

    /// The ways along the first and the second side of triangle `index` at `time`.
    fn sides_at(&self, index: u32, time: f32) -> Option<[Vec3; 2]> {
        let triangle = match index.checked_sub(self.still) {
            None => self.bvh.triangle(index)?,
            Some(moving) => match self.moving_at(moving as usize, time) {
                Some((triangle, _)) => triangle,
                None => return self.shared.sides(index),
            },
        };
        Some([triangle.edge1, triangle.edge2])
    }

    /// The media a path starts in from the camera: the world's.
    fn medium_of(&self, inside: &[u32]) -> Option<Medium> {
        let mut out = self.medium.clone();
        for slot in inside {
            if let Some(medium) = self.materials.get(*slot as usize).and_then(|material| material.medium.as_ref()) {
                match &mut out {
                    Some(sum) => sum.add(medium),
                    None => out = Some(medium.clone()),
                }
            }
        }
        out
    }
}

/// One object's triangles in world space at one time: corners, corner normals, and outward
/// normals (empty when it has no surface).
struct Posed {
    triangles: Vec<Triangle>,
    normals: Vec<[Vec3; 3]>,
    geometric: Vec<Vec3>,
}

/// An object's surface as a renderer takes it, posed by its world matrix.
fn pose(prepared: &Prepared, world: glam::Mat4) -> Posed {
    let normal_matrix = Mat3::from_mat4(world).inverse().transpose();
    let mirrored = world.determinant() < 0.0;
    let positions: Vec<Vec3> = prepared.mesh.positions.iter().map(|point| world.transform_point3(*point)).collect();
    let vertex_normals: Vec<Vec3> = prepared.vertex_normals.iter().map(|normal| (normal_matrix * *normal).normalize_or_zero()).collect();
    let mut posed = Posed { triangles: Vec::new(), normals: Vec::new(), geometric: Vec::new() };
    for (number, (corners, face)) in prepared.triangles.iter().enumerate() {
        let point = |corner: u32| positions.get(corner as usize).copied();
        let (Some(a), Some(b), Some(c)) = (point(corners[0]), point(corners[1]), point(corners[2])) else {
            // Kept in step with the triangle list, so poses at other times line up.
            posed.triangles.push(Triangle::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO));
            posed.normals.push([Vec3::ZERO; 3]);
            posed.geometric.push(Vec3::ZERO);
            continue;
        };
        let mut geometric = (b - a).cross(c - a).normalize_or_zero();
        let face_normal = prepared.face_normals.get(*face as usize).map_or(geometric, |normal| (normal_matrix * *normal).normalize_or_zero());
        if mirrored {
            geometric = -geometric;
        }
        let normals = if let Some(split) = prepared.split_normals.get(number) {
            split.map(|normal| (normal_matrix * normal).normalize_or_zero())
        } else if vertex_normals.is_empty() {
            [face_normal; 3]
        } else {
            corners.map(|corner| vertex_normals.get(corner as usize).copied().unwrap_or(face_normal))
        };
        posed.triangles.push(Triangle::new(a, b, c));
        posed.normals.push(normals);
        posed.geometric.push(geometric);
    }
    posed
}

/// What the triangles of a posed object are shaded with.
struct Corners<'a> {
    prepared: &'a Prepared,
    posed: &'a Posed,
    tangents: &'a [[Vec4; 3]],
    turn: Mat3,
    mirrored: bool,
}

impl<'a> Corners<'a> {
    fn of(prepared: &'a Prepared, posed: &'a Posed, world: glam::Mat4, tangents: bool) -> Self {
        let tangents = if tangents { prepared.triangle_tangents() } else { &[] };
        Self { prepared, posed, tangents, turn: Mat3::from_mat4(world), mirrored: world.determinant() < 0.0 }
    }

    /// Each triangle with its number and its shading, for material slot `material` and the object
    /// at `object` in the world, whose reads of attributes begin at `read`.
    fn shadings(&self, material: u32, object: u32, read: Option<usize>) -> impl Iterator<Item = (usize, Triangle, Shading)> {
        self.posed.triangles.iter().zip(&self.posed.normals).zip(&self.posed.geometric).enumerate().map(
            move |(index, ((triangle, normals), geometric))| {
                // World tangents as the fast renderer makes them (a mirror flips the bitangent).
                let tangents = self.tangents.get(index).map(|corners| {
                    corners.map(|tangent| {
                        (self.turn * tangent.truncate()).normalize_or_zero().extend(tangent.w * if self.mirrored { -1.0 } else { 1.0 })
                    })
                });
                let data = Shading {
                    normals: *normals,
                    uvs: self.prepared.triangle_uvs.get(index).copied(),
                    tangents,
                    geometric: *geometric,
                    material,
                    object,
                    read: read.and_then(|first| u32::try_from(first + index).ok()).unwrap_or(u32::MAX),
                };
                (index, *triangle, data)
            },
        )
    }
}

/// Keeps what `program` reads of a mesh's attributes, each triangle's with how its corners' shares
/// change with the position, and answers where the first triangle's is.
fn read_attributes(
    program: &Program,
    prepared: &Prepared,
    posed: &Posed,
    kept_once: bool,
    attributes: &mut Vec<[Vec4; 3]>,
    reads: &mut Vec<Read>,
) -> usize {
    let (first_read, first, each) = (reads.len(), attributes.len(), program.attributes().len());
    attributes.extend(kition_scene_shader::corner_attributes(program, &prepared.mesh, &prepared.triangles));
    reads.extend(posed.triangles.iter().enumerate().map(|(index, triangle)| Read {
        first: u32::try_from(first + index * each).unwrap_or(u32::MAX),
        across: Reading::slopes(triangle.edge1, triangle.edge2),
        kept_once,
    }));
    first_read
}

/// The frames the shutter is open between, when motion blur is on: the scene at each step.
fn shutter_scenes(scene: &Scene) -> Option<Vec<Scene>> {
    let frame = scene.nodes_frame();
    let (open, close) = scene.render.motion_blur.interval(frame)?;
    let span = (MOTION_STEPS - 1) as f32;
    Some((0..MOTION_STEPS).map(|step| scene.at_frame(open + (close - open) * step as f32 / span)).collect())
}

/// The volume a shader group's Material Output gives, evaluated at `point` in `space` (media are
/// homogeneous: one value for the whole volume).
fn medium_of(program: &Program, point: Vec3, space: &Space) -> Option<Medium> {
    if !program.has_volume() {
        return None;
    }
    Medium::of(&program.eval_volume(&Point::at(point, Vec3::Z), space))
}

/// Builds the render's world: every visible mesh after its modifiers in world space (at each
/// time across the shutter for what moves), materials with their decoded images and shader
/// groups, lights, the world image and volume, and the camera's lens.
fn compile(
    scene: &Scene,
    camera: Projector,
    camera_id: Option<Id>,
    meshes: Option<&HashMap<Id, Arc<Prepared>>>,
    motion_blur: bool,
) -> Result<World, String> {
    let seen_from = camera.view.inverse();
    let mut textures = TextureCache::default();
    let mut pictures = Pictures::default();
    let groups =
        scene.objects.iter().filter(|object| !object.hidden).filter_map(|object| scene.node_group(scene.material(object.material?).ok()?.shader?));
    pictures.gather(scene, groups.filter(|group| group.tree == Tree::Shader));
    let mut material_slots: HashMap<Option<Id>, u32> = HashMap::new();
    let mut materials: Vec<MaterialData> = Vec::new();
    let mut triangles = Vec::new();
    let mut shading = Vec::new();
    let mut spaces = Vec::new();
    let mut objects = Vec::new();
    let mut line_art = Vec::new();
    let mut casts_shadow = Vec::new();
    let mut unseen = Vec::new();
    let mut material_ids = Vec::new();
    // Moving triangles, kept apart until the still ones are all in.
    let mut moving_shading: Vec<Shading> = Vec::new();
    let mut attributes: Vec<[Vec4; 3]> = Vec::new();
    let mut reads: Vec<Read> = Vec::new();
    let mut moving: Vec<Triangle> = Vec::new();
    let mut moving_normals: Vec<[Vec3; 3]> = Vec::new();
    let shutter = if motion_blur { shutter_scenes(scene) } else { None };
    let steps = shutter.as_ref().map_or(1, Vec::len);
    // Meshes many objects draw, each prepared once, and the forms made of them (with or without
    // tangents, and by the material when it reads something of the mesh).
    let alike = shared::alike(scene);
    let mut own: Vec<Vec4> = Vec::new();
    let mut own_first: Vec<u32> = Vec::new();
    let mut prepared_alike: HashMap<usize, Arc<Prepared>> = HashMap::new();
    let mut forms: HashMap<(usize, bool, Option<u32>), usize> = HashMap::new();
    let mut shared = shared::Shared::default();
    let mut strands = strands::Strands::default();
    let mut strand_forms: HashMap<(usize, u32), usize> = HashMap::new();
    let mut kept = 0usize;
    for (object_index, object) in scene.objects.iter().enumerate().filter(|(_, object)| !object.hidden) {
        if !object.has_geometry() {
            continue;
        }
        // One that stands in many places is always kept once.
        let kind = if object.placed.is_some() { usize::MAX.checked_sub(object_index) } else { alike.get(&object.id).copied() };
        let known = kind.and_then(|kind| prepared_alike.get(&kind)).map(Arc::clone);
        let prepared = match (known, meshes) {
            (Some(prepared), _) => prepared,
            (None, Some(meshes)) => match meshes.get(&object.id) {
                Some(prepared) => Arc::clone(prepared),
                None => continue,
            },
            (None, None) => match object.evaluated_mesh(scene) {
                Some(mesh) => Arc::new(Prepared::new(mesh)),
                None => continue,
            },
        };
        if let Some(kind) = kind {
            prepared_alike.entry(kind).or_insert_with(|| Arc::clone(&prepared));
        }
        let Ok(world) = scene.world_matrix(object.id) else { continue };
        let space_index = u32::try_from(spaces.len()).unwrap_or(0);
        let local = prepared.mesh.bounds(glam::Mat4::IDENTITY);
        let space = Space::new(world, local.min, local.max).seen_from(seen_from);
        let stands: Vec<Mat4> =
            object.placed.as_ref().map_or_else(|| vec![world], |placed| placed.places.iter().map(|place| world * *place).collect());
        for stand in &stands {
            spaces.push(if *stand == world { space } else { Space::new(*stand, local.min, local.max).seen_from(seen_from) });
            objects.push(object.id);
            line_art.push(object.line_art);
            casts_shadow.push(object.casts_shadow);
            unseen.push(Rays::without(object.unseen));
        }
        let slot = *material_slots.entry(object.material).or_insert_with(|| {
            material_ids.push(object.material);
            let mut data = object.material.and_then(|id| scene.material(id).ok()).map_or_else(MaterialData::fallback, |material| MaterialData {
                base: Vec3::new(material.base_color[0], material.base_color[1], material.base_color[2]),
                metallic: material.metallic,
                roughness: material.roughness,
                emission: material.emission * material.emission_strength,
                sheen: kition_scene_shader::Sheen::new(material),
                base_texture: material.base_color_texture.as_ref().and_then(|hash| textures.get(scene, hash, true)),
                metallic_roughness_texture: material.metallic_roughness_texture.as_ref().and_then(|hash| textures.get(scene, hash, false)),
                specular_texture: material.specular_texture.as_ref().and_then(|hash| textures.get(scene, hash, false)),
                emission_texture: material.emission_texture.as_ref().and_then(|hash| textures.get(scene, hash, true)),
                normal_texture: material.normal_texture.as_ref().and_then(|hash| textures.get(scene, hash, false)),
                normal_strength: material.normal_strength,
                alpha: material.base_color[3],
                alpha_mode: material.alpha_mode,
                alpha_cutoff: material.alpha_cutoff,
                transmission: material.transmission.clamp(0.0, 1.0),
                ior: if material.ior.is_finite() && material.ior > 0.0 { material.ior } else { 1.5 },
                program: material
                    .shader
                    .and_then(|id| scene.node_group(id))
                    .filter(|group| group.tree == Tree::Shader)
                    .map(|group| Arc::new(Program::new(scene, group, &mut pictures))),
                cover: None,
                surface: true,
                medium: None,
            });
            if let Some(program) = data.program.clone() {
                data.surface = program.has_surface() || !program.has_volume();
                data.medium = medium_of(&program, world.transform_point3((local.min + local.max) * 0.5), &space);
                let clear = || program.varying() || program.eval(&Point::at(Vec3::ZERO, Vec3::Z), &space).coverage() < 1.0;
                data.cover = (data.surface && program.passes_light() && clear()).then(|| Arc::new(program.sheet()));
            }
            materials.push(data);
            u32::try_from(materials.len() - 1).unwrap_or(0)
        });
        let wants_tangents = materials.get(slot as usize).is_some_and(|material| material.normal_texture.is_some() || material.program.is_some());
        let program = materials.get(slot as usize).and_then(|material| material.program.clone());
        for place in 0..stands.len() {
            own_first.push(u32::try_from(own.len()).unwrap_or(u32::MAX));
            own.extend(program.iter().flat_map(|program| kition_scene_shader::own_values(program, object, place)));
        }
        if prepared.mesh.strands().is_some() {
            // Strands are kept once for all that have them with the same material.
            let known = kind.and_then(|kind| strand_forms.get(&(kind, slot))).copied();
            let form = known.or_else(|| {
                let (form, pieces) = strands.keep(&prepared, program.as_deref())?;
                kept += pieces;
                Some(form)
            });
            if let Some((kind, form)) = kind.zip(form) {
                strand_forms.insert((kind, slot), form);
            }
            for (object, stand) in (space_index..).zip(&stands) {
                strands.place(form.unwrap_or(usize::MAX), *stand, slot, object);
            }
            if kept > MAX_TRIANGLES {
                return Err("invalid-params: the scene has too many strands to path trace".into());
            }
        }
        if prepared.triangles.is_empty() {
            continue;
        }
        let program = program.filter(|program| !program.attributes().is_empty());
        // A mesh many objects draw is kept once, unless its light is sampled or it moves: those
        // need its triangles where they are. One that stands in many places is not looked for by
        // its light, and stays where the frame has it.
        let plain = || materials.get(slot as usize).is_some_and(|material| !emitters::gives_light(material));
        let rests = || shutter.as_ref().is_none_or(|scenes| scenes.iter().all(|at| shared::rests(object, scene, at.objects.get(object_index), at)));
        if let Some(kind) = kind.filter(|_| object.placed.is_some() || plain() && rests()) {
            // What a material reads of the mesh is kept with it.
            let form_kind = (kind, wants_tangents, program.is_some().then_some(slot));
            let form = match forms.get(&form_kind) {
                Some(form) => *form,
                None => {
                    let posed = pose(&prepared, glam::Mat4::IDENTITY);
                    let first_read = program.as_ref().map(|program| read_attributes(program, &prepared, &posed, true, &mut attributes, &mut reads));
                    let (own, own_shading): (Vec<Triangle>, Vec<Shading>) = Corners::of(&prepared, &posed, glam::Mat4::IDENTITY, wants_tangents)
                        .shadings(0, 0, first_read)
                        .filter(|(_, _, data)| data.geometric != Vec3::ZERO)
                        .map(|(_, triangle, data)| (triangle, data))
                        .unzip();
                    kept += own.len();
                    let form = shared.keep(shared::Form::new(own, own_shading));
                    forms.insert(form_kind, form);
                    form
                }
            };
            for (object, stand) in (space_index..).zip(&stands) {
                shared.place(form, *stand, slot, object);
            }
            if triangles.len() + moving.len() + kept > MAX_TRIANGLES {
                return Err("invalid-params: the scene has too many triangles to path trace".into());
            }
            continue;
        }
        let posed = pose(&prepared, world);
        // The object at each time across the shutter, when it moves and keeps its triangles.
        let poses: Option<Vec<Posed>> = shutter.as_ref().and_then(|scenes| {
            let poses: Vec<Posed> = scenes
                .iter()
                .filter_map(|at| {
                    let other = at.objects.get(object_index).filter(|other| other.id == object.id)?;
                    let mesh = other.evaluated_mesh(at)?;
                    Some(pose(&Prepared::new(mesh), at.world_matrix(object.id).ok()?))
                })
                .collect();
            let fits = poses.len() == scenes.len() && poses.iter().all(|other| other.triangles.len() == posed.triangles.len());
            let moves = poses
                .iter()
                .any(|other| other.triangles.iter().zip(&posed.triangles).any(|(a, b)| a.a != b.a || a.edge1 != b.edge1 || a.edge2 != b.edge2));
            (fits && moves).then_some(poses)
        });
        let first_read = program.as_ref().map(|program| read_attributes(program, &prepared, &posed, false, &mut attributes, &mut reads));
        for (index, triangle, data) in Corners::of(&prepared, &posed, world, wants_tangents).shadings(slot, space_index, first_read) {
            if data.geometric == Vec3::ZERO && poses.is_none() {
                continue;
            }
            match &poses {
                Some(poses) => {
                    moving_shading.push(data);
                    for other in poses {
                        moving.push(other.triangles.get(index).copied().unwrap_or(triangle));
                        moving_normals.push(other.normals.get(index).copied().unwrap_or(data.normals));
                    }
                }
                None => {
                    triangles.push(triangle);
                    shading.push(data);
                }
            }
            if triangles.len() + moving.len() + kept > MAX_TRIANGLES {
                return Err("invalid-params: the scene has too many triangles to path trace".into());
            }
        }
    }
    let still = u32::try_from(triangles.len()).map_err(|_| "invalid-params: the scene has too many triangles to path trace")?;
    shading.extend(moving_shading);
    let pieces = shared.finish(shading.len()).ok_or("invalid-params: the scene has too many triangles to path trace")?;
    strands.finish(pieces).ok_or("invalid-params: the scene has too many strands to path trace")?;
    let background = scene.world.color.max(Vec3::ZERO) * scene.world.strength.max(0.0);
    let environment = Environment::of(scene).map(Arc::new);
    let medium = scene
        .world
        .volume
        .and_then(|id| scene.node_group(id))
        .filter(|group| group.tree == Tree::Shader)
        .and_then(|group| medium_of(&Program::new(scene, group, &mut pictures), Vec3::ZERO, &Space::identity()));
    let alpha = materials.iter().any(|material| material.alpha_mode != AlphaMode::Opaque || material.cover.is_some() || !material.surface);
    let media = medium.is_some() || materials.iter().any(|material| material.medium.is_some());
    // The camera at each time, when it moves.
    let lens = camera_id.and_then(|id| lens_of(scene, id, &camera));
    let (width, height) = (camera.width, camera.height);
    let centre = Eye { camera, lens };
    let mut eyes = Vec::new();
    if let Some(scenes) = &shutter {
        let others: Vec<Eye> = scenes
            .iter()
            .filter_map(|at| {
                let id = camera_id?;
                let camera = camera_view(at, id)?.fit(width, height, width, height);
                let lens = lens_of(at, id, &camera);
                Some(Eye { camera, lens })
            })
            .collect();
        let moves = others.iter().any(|eye| eye.camera.view != centre.camera.view || eye.camera.projection != centre.camera.projection);
        if others.len() == scenes.len() && moves {
            eyes = others;
        }
    }
    if eyes.is_empty() {
        eyes.push(centre);
    }
    let (moving_is_empty, eyes_still) = (moving.is_empty(), eyes.len() < 2);
    let lights = lights::collect(scene);
    let light_points = lights
        .iter()
        .filter_map(|light| match &light.shape {
            Shape::Sphere { centre, .. } | Shape::Rect { centre, .. } => Some(*centre),
            Shape::Sun { .. } => None,
        })
        .collect();
    let gives: Vec<bool> = materials.iter().map(emitters::gives_light).collect();
    let candidates: Vec<(u32, Triangle)> = if gives.contains(&true) {
        let lit = |data: &Shading| gives.get(data.material as usize).copied().unwrap_or(false);
        triangles
            .iter()
            .zip(&shading)
            .enumerate()
            .filter(|(_, (_, data))| lit(data))
            .map(|(index, (triangle, _))| (index as u32, *triangle))
            .collect()
    } else {
        Vec::new()
    };
    let window = scene.render.filter_scale;
    // A pixel in the middle of the picture, at the camera and a metre from it.
    let pixel = eyes.first().map_or(Vec2::ZERO, |eye| {
        let (x, y) = (width as f32 * 0.5, height as f32 * 0.5);
        let ((from, along), (from_next, along_next)) = (eye.camera.ray(x, y), eye.camera.ray(x + 1.0, y));
        Vec2::new(from.distance(from_next), along.distance(along_next))
    });
    // Nodes that ask what ray sees them need to know as well as things some rays do not meet.
    let asked = materials.iter().any(|material| material.program.as_ref().is_some_and(|program| program.reads_ray()));
    let some_unseen = asked || unseen.iter().chain(lights.iter().map(|light| &light.unseen)).any(|rays| *rays != Rays::NONE);
    let mut world = World {
        bvh: Bvh::build(triangles),
        shared,
        strands,
        shading,
        materials,
        lights,
        background,
        environment,
        alpha,
        eyes,
        motion: MotionBvh::build(&moving, steps),
        moving,
        moving_normals,
        steps: if moving_is_empty && eyes_still { 1 } else { steps },
        still,
        spaces,
        objects,
        line_art,
        all_cast: casts_shadow.iter().all(|casts| *casts),
        casts_shadow,
        some_unseen,
        unseen,
        material_ids,
        medium,
        media,
        light_points,
        emitters: Emitters::default(),
        attributes,
        reads,
        own,
        own_first,
        pixel,
        // The setting is how far the filter reaches to each side.
        window: if window.is_finite() { 2.0 * window.clamp(0.0, 4.0) } else { 0.0 },
    };
    world.emitters = Emitters::of(&world, &candidates);
    Ok(world)
}

/// The camera's thin lens, when depth of field is on (perspective cameras only).
fn lens_of(scene: &Scene, camera_id: Id, projector: &Projector) -> Option<Lens> {
    let ObjectData::Camera(camera) = &scene.object(camera_id).ok()?.data else { return None };
    if !camera.dof.enabled || camera.orthographic || camera.dof.f_stop.is_nan() || camera.dof.f_stop <= 0.0 {
        return None;
    }
    let to_world = projector.view.inverse();
    let eye = to_world.transform_point3(Vec3::ZERO);
    let (right, up, forward) = (
        to_world.transform_vector3(Vec3::X).normalize_or_zero(),
        to_world.transform_vector3(Vec3::Y).normalize_or_zero(),
        to_world.transform_vector3(Vec3::NEG_Z).normalize_or_zero(),
    );
    let focus = match camera.dof.focus_object.and_then(|id| scene.world_matrix(id).ok()) {
        Some(world) => (world.transform_point3(Vec3::ZERO) - eye).dot(forward),
        None => camera.dof.focus_distance,
    };
    // The aperture radius: the focal length (metres) over twice the f-number.
    let radius = camera.lens / (2.0 * camera.dof.f_stop);
    let blades = if camera.dof.blades >= 3 { camera.dof.blades.min(kition_scene_model::scene::MAX_BLADES) } else { 0 };
    (focus > 1e-4 && radius.is_finite()).then_some(Lens {
        eye,
        right,
        up,
        forward,
        radius,
        focus,
        blades,
        rotation: if camera.dof.rotation.is_finite() { camera.dof.rotation.to_radians() } else { 0.0 },
        ratio: camera.dof.ratio,
    })
}

/// The round surface a coarse mesh stands for, near a point of one of its flat triangles.
/// Where light comes in low, the flat triangles stand in the shadow of their own edges though
/// the smooth normals still turn to the light, and the shadow's edge follows the triangles. A
/// shadow ray that starts on the round surface has the edge where the normals have it (Hanika,
/// "Hacking the Shadow Terminator", Ray Tracing Gems II, 2021).
#[derive(Debug, Clone, Copy)]
struct Round {
    /// Which way the round surface faces, on the side it is seen from.
    normal: Vec3,
    /// The point of it over the place on the triangle.
    place: Vec3,
}

/// The cosine of a light to a triangle's flat side under which its shadow rays start higher the
/// lower it is, up to the round surface.
const LOW_LIGHT: f32 = 0.1;

impl Round {
    /// Over `position`, at `u` and `v` of a triangle with these sides and normals (on the side it
    /// is seen from, `facing`). `None` where the triangle is as flat as it looks.
    fn over(position: Vec3, facing: Vec3, [u, v]: [f32; 2], sides: [Vec3; 2], normals: [Vec3; 3]) -> Option<Self> {
        if normals.iter().all(|normal| normal.dot(facing) > 0.9999) {
            return None;
        }
        let shares = [1.0 - u - v, u, v];
        let mut place = position;
        let mut normal = Vec3::ZERO;
        for (number, (corner, share)) in normals.into_iter().zip(shares).enumerate() {
            // From the corner to the position, and how far that is under the corner's own plane.
            let along = [if number == 1 { u - 1.0 } else { u }, if number == 2 { v - 1.0 } else { v }];
            let [first, second] = sides;
            let [a, b] = along;
            let depth = (first * a + second * b).dot(corner).min(0.0);
            place -= corner * (depth * share);
            normal += corner * share;
        }
        Some(Self { normal: normal.try_normalize()?, place })
    }

    /// Whether light from `direction` gets here though it comes from under the flat triangle.
    fn over_edge(&self, geometric: Vec3, direction: Vec3) -> bool {
        direction.dot(geometric) <= 0.0 && direction.dot(self.normal) > 0.0
    }

    /// Where the way towards `direction` starts when that is low over the triangle.
    fn start(&self, position: Vec3, geometric: Vec3, direction: Vec3) -> Option<Vec3> {
        let low = 1.0 - direction.dot(geometric) / LOW_LIGHT;
        (low > 0.0).then(|| offset(position.lerp(self.place, low.min(1.0)), geometric, geometric))
    }
}

struct SurfaceHit {
    position: Vec3,
    geometric: Vec3,
    round: Option<Round>,
    /// The strand it is on.
    strand: Option<strands::Spot>,
    shading: Vec3,
    lobes: Lobes,
    emission: Vec3,
    albedo: Vec3,
    /// The object's index in `World::spaces`.
    object: u32,
}

/// The texture coordinates at a point of a triangle.
fn uv_at(data: &Shading, u: f32, v: f32) -> Option<Vec2> {
    let [t0, t1, t2] = data.uvs?;
    Some(t0 * (1.0 - u - v) + t1 * u + t2 * v)
}

thread_local! {
    /// Room for looking at shader groups.
    static ROOM: std::cell::Cell<Scratch> = std::cell::Cell::default();
}

/// The light a surface has of its own, for a Shader to RGB node where no other matters.
fn own_light(closure: &Closure) -> Vec3 {
    closure.emission
}

/// A place whose look follows the light that falls on it.
struct Lit<'a> {
    world: &'a World,
    position: Vec3,
    /// The normal there, and the way the triangle faces, on the side it is seen from.
    shading: Vec3,
    geometric: Vec3,
    round: Option<Round>,
    strand: Option<strands::Spot>,
    outgoing: Vec3,
    entering: bool,
    /// The volumes it is in.
    inside: &'a Inside,
    step: u32,
    time: f32,
}

impl Lit<'_> {
    /// The light `closure` sends on there: its own, that of every light and that of the world, which
    /// comes from all around with nothing in its way. Nodes that go on from this may do anything with
    /// it, such as a step from dark to bright: so no light is left to chance that need not be.
    fn sends(&self, closure: &Closure, rng: &mut Rng) -> Vec3 {
        let (world, outgoing, geometric) = (self.world, self.outgoing, self.geometric);
        let lobes = Lobes::of(closure, self.shading, geometric, outgoing, self.entering);
        if !lobes.faces(outgoing) {
            return closure.emission;
        }
        let around = world.environment.as_ref().map_or(world.background, |environment| environment.diffuse(self.shading));
        let mut sum = (lobes.diffuse_color(outgoing) + lobes.glossy_color(outgoing)) * around;
        for (number, light) in world.lights.iter().enumerate() {
            rng.turn(self.step, Purpose::Light(number as u32));
            let Some(sample) = light.shape.sample(self.position, rng.next2()) else { continue };
            let direction = sample.direction;
            let over_edge = self.round.is_some_and(|round| round.over_edge(geometric, direction));
            if light.unseen.covers(Rays::DIFFUSE) || direction.dot(geometric) <= 0.0 && !over_edge && !lobes.transmits {
                continue;
            }
            let arriving = lobes.eval(outgoing, direction) * sample.contribution;
            if arriving.max_element() <= 0.0 {
                continue;
            }
            let start = start_of(self.position, geometric, self.round, self.strand, direction);
            sum += arriving * reaching(world, light, start, &sample, self.time, self.inside, rng);
        }
        closure.emission + sum * closure.coverage()
    }
}

/// How much of the light sampled from `light` gets to `start`.
fn reaching(world: &World, light: &Lamp, start: Vec3, sample: &LightSample, time: f32, inside: &Inside, rng: &mut Rng) -> Vec3 {
    if !light.shadows {
        return Vec3::ONE;
    }
    let reach = if sample.distance.is_finite() { sample.distance * (1.0 - 1e-4) } else { f32::INFINITY };
    transmittance(world, start, sample.direction, reach, time, inside, rng)
}

/// A shader group's surface at a point of a triangle, seen along `direction`, where `lit` is the
/// light a surface has.
fn program_closure(
    world: &World,
    program: &Program,
    triangle: u32,
    data: &Shading,
    position: Vec3,
    shading: Vec3,
    geometric: Vec3,
    direction: Vec3,
    u: f32,
    v: f32,
    footprint: f32,
    ray: Ray,
    lit: &mut kition_scene_shader::Lit,
) -> Closure {
    let space = world.spaces.get(data.object as usize).copied().unwrap_or_else(Space::identity);
    let mut point = Point::at(position, shading);
    point.true_normal = geometric;
    point.incoming = -direction;
    point.uv = uv_at(data, u, v).unwrap_or(Vec2::ZERO);
    point.backfacing = data.geometric.dot(direction) > 0.0;
    if let Some([t0, t1, t2]) = data.tangents {
        point.tangent = t0 * (1.0 - u - v) + t1 * u + t2 * v;
    }
    point.footprint = footprint;
    point.ray = ray;
    if let Some(read) = world.reads.get(data.read as usize) {
        let first = read.first as usize;
        let corners = world.attributes.get(first..first + program.attributes().len()).unwrap_or_default();
        let across = if read.kept_once { read.across.map(|slope| space.slope(slope)) } else { read.across };
        point.reading = Reading { corners, weights: Vec2::new(u, v), across, own: &[] };
    }
    let strand = if program.attributes().is_empty() || !world.strands.has(triangle) { Vec::new() } else { world.strands.attributes(triangle) };
    if !strand.is_empty() {
        point.reading = Reading { corners: &strand, weights: Vec2::new(u, 0.0), ..Reading::default() };
    }
    if !program.own().is_empty() {
        let first = world.own_first.get(data.object as usize).map_or(0, |first| *first as usize);
        point.reading.own = world.own.get(first..first + program.own().len()).unwrap_or_default();
    }
    // Looking at one surface may ask for others: those find no room here and make their own.
    let mut room = ROOM.take();
    let closure = program.eval_lit(&point, &space, &mut room, lit);
    ROOM.set(room);
    closure
}

/// How much of a triangle's surface is there at a point (alpha); 0 for a material with only a
/// volume.
fn coverage_at(world: &World, hit: &bvh::Hit, origin: Vec3, direction: Vec3, ray: Ray) -> f32 {
    let bvh::Hit { triangle, u, v, distance } = *hit;
    let Some(data) = world.shading_of(triangle) else { return 1.0 };
    let data = &*data;
    let Some(material) = world.materials.get(data.material as usize) else { return 1.0 };
    if !material.surface {
        return 0.0;
    }
    if material.program.is_some() {
        let Some(cover) = &material.cover else { return 1.0 };
        let position = origin + direction * distance;
        let geometric = if data.geometric == Vec3::ZERO { -direction } else { data.geometric };
        return program_closure(world, cover, triangle, data, position, geometric, geometric, direction, u, v, 0.0, ray, &mut own_light).coverage();
    }
    if material.alpha_mode == AlphaMode::Opaque {
        return 1.0;
    }
    let mut alpha = material.alpha;
    if let (Some(texture), Some(uv)) = (&material.base_texture, uv_at(data, u, v)) {
        alpha *= texture.sample(uv, 0.0).w;
    }
    material.coverage(alpha)
}

/// Where a path is: the volumes (material slots) it is inside, beyond the world's.
type Inside = Vec<u32>;

/// Crossing triangle `triangle` along `direction`: entering or leaving its material's volume.
fn cross(world: &World, inside: &mut Inside, triangle: u32, direction: Vec3, time: f32) {
    let Some(data) = world.shading_of(triangle) else { return };
    if !bounds_medium(world, triangle) {
        return;
    }
    let (outward, _) = world.normals_at(triangle, &data, time);
    if outward.dot(direction) < 0.0 {
        if inside.len() < 16 {
            inside.push(data.material);
        }
    } else if let Some(at) = inside.iter().rposition(|slot| *slot == data.material) {
        inside.remove(at);
    }
}

/// The nearest surface along one of `rays` that is there: surfaces such rays do not meet are
/// passed through, and those with alpha as often as they are not there. A volume's boundary that
/// is not there stops the search too (the medium changes there), and so does one that gives light
/// (which is as bright where it is clear): the answer says to pass it. Answers the hit, where its
/// ray started, and whether to pass it.
fn nearest(world: &World, mut origin: Vec3, direction: Vec3, rays: Rays, ray: Ray, time: f32, rng: &mut Rng) -> Option<(bvh::Hit, Vec3, bool)> {
    let begin = origin;
    for _ in 0..MAX_CROSSINGS {
        let hit = world.intersect(origin, direction, f32::INFINITY, false, time)?;
        let met = !world.unseen_at(hit.triangle).covers(rays);
        let ray = Ray { length: hit.distance + begin.distance(origin), ..ray };
        if met && (!world.alpha || rng.uniform() < coverage_at(world, &hit, origin, direction, ray)) {
            return Some((hit, origin, false));
        }
        if world.media && bounds_medium(world, hit.triangle) || met && glows(world, hit.triangle) {
            return Some((hit, origin, true));
        }
        origin = world.past(&hit, origin, direction, time);
    }
    None
}

/// Whether a triangle's material gives light where light passes through it as well.
fn glows(world: &World, triangle: u32) -> bool {
    world.alpha
        && world
            .shading_of(triangle)
            .and_then(|data| world.materials.get(data.material as usize))
            .is_some_and(|material| material.cover.is_some() && material.program.as_ref().is_some_and(|program| program.emits()))
}

/// Whether a triangle's material has a volume.
fn bounds_medium(world: &World, triangle: u32) -> bool {
    // A strand has no inside.
    !world.strands.has(triangle)
        && world.shading_of(triangle).and_then(|data| world.materials.get(data.material as usize)).is_some_and(|material| material.medium.is_some())
}

/// How much light gets from `origin` along `direction` for `reach` metres, through the volumes
/// it starts `inside` and those it passes.
fn transmittance(world: &World, mut origin: Vec3, direction: Vec3, reach: f32, time: f32, inside: &Inside, rng: &mut Rng) -> Vec3 {
    if !world.alpha && !world.media && world.all_cast {
        return if world.intersect(origin, direction, reach, true, time).is_none() { Vec3::ONE } else { Vec3::ZERO };
    }
    let mut inside = inside.clone();
    let mut through = Vec3::ONE;
    let mut left = reach;
    for _ in 0..MAX_CROSSINGS {
        let found = world.intersect(origin, direction, left, false, time);
        let segment = found.map_or(left, |hit| hit.distance);
        if world.media
            && let Some(medium) = world.medium_of(&inside)
        {
            through *= medium.transmittance(segment);
            if through.max_element() <= 0.0 {
                return Vec3::ZERO;
            }
        }
        let Some(hit) = found else { return through };
        let casts = world.casts_shadow_at(hit.triangle);
        if casts && rng.uniform() < coverage_at(world, &hit, origin, direction, Ray { length: hit.distance, ..Ray::new(RayKind::Shadow) }) {
            return Vec3::ZERO;
        }
        if casts {
            cross(world, &mut inside, hit.triangle, direction, time);
        }
        let next = world.past(&hit, origin, direction, time);
        left -= next.distance(origin);
        origin = next;
        if left <= 0.0 {
            return through;
        }
    }
    Vec3::ZERO
}

#[allow(clippy::too_many_arguments)]
fn surface_at(
    world: &World,
    triangle: u32,
    u: f32,
    v: f32,
    origin: Vec3,
    direction: Vec3,
    distance: f32,
    footprint: f32,
    ray: Ray,
    time: f32,
    inside: &Inside,
    step: u32,
    rng: &mut Rng,
) -> Option<SurfaceHit> {
    let data = &*world.shading_of(triangle)?;
    let material = world.materials.get(data.material as usize)?;
    let w = 1.0 - u - v;
    let strand = world.strands.spot(&bvh::Hit { distance, triangle, u, v }, direction);
    let (outward, [n0, n1, n2]) = strand.map_or_else(|| world.normals_at(triangle, data, time), |spot| (spot.normal, [spot.normal; 3]));
    let mut shading = (n0 * w + n1 * u + n2 * v).normalize_or_zero();
    if shading == Vec3::ZERO {
        shading = outward;
    }
    let position = strand.map_or(origin + direction * distance, |spot| spot.centre + spot.normal * spot.radius);
    // Two-sided: the side the ray arrives on is the front.
    let entering = strand.is_some() || outward.dot(direction) < 0.0;
    let geometric = if entering { outward } else { -outward };
    // The normals go with the side, however far a model's own lean from its faces.
    let seen = if entering { shading } else { -shading };
    let corners = [n0, n1, n2].map(|normal| if entering { normal } else { -normal });
    let round = world.sides_at(triangle, time).and_then(|sides| Round::over(position, geometric, [u, v], sides, corners));
    if let Some(program) = &material.program {
        let place = Lit { world, position, shading: seen, geometric, round, strand, outgoing: -direction, entering, inside, step, time };
        let mut lit = |closure: &Closure| place.sends(closure, rng);
        let closure = program_closure(world, program, triangle, data, position, seen, geometric, direction, u, v, footprint, ray, &mut lit);
        let lobes = Lobes::of(&closure, seen, geometric, -direction, entering);
        // The light it gives is all of it, whether the ray stops here or goes on through.
        let emission = closure.emission;
        let flat = closure.flatten();
        let shading = if flat.normal == Vec3::ZERO { seen } else { flat.normal };
        let albedo = albedo_guide(flat.base, emission);
        return Some(SurfaceHit { position, geometric, round, strand, shading, lobes, emission, albedo, object: data.object });
    }
    let uv = uv_at(data, u, v);
    let mut base = material.base;
    let (mut metallic, mut roughness) = (material.metallic, material.roughness);
    let mut mapped = false;
    let mut emission = material.emission;
    if let Some(uv) = uv {
        if let Some(texture) = &material.base_texture {
            base *= texture.sample(uv, 0.0).truncate();
        }
        if let Some(texture) = &material.emission_texture {
            emission *= texture.sample(uv, 0.0).truncate();
        }
        if let Some(texture) = &material.metallic_roughness_texture {
            let sample = texture.sample(uv, 0.0);
            roughness *= sample.y;
            metallic *= sample.z;
        }
        // The normal map bends the shading normal in its tangent frame, as the fast renderer does.
        if let (Some(texture), Some([t0, t1, t2])) = (&material.normal_texture, data.tangents) {
            let tangent = t0 * w + t1 * u + t2 * v;
            let along = tangent.truncate();
            if along.length_squared() > 1e-12 {
                let tangent_axis = (along - shading * shading.dot(along)).normalize_or_zero();
                let bitangent = shading.cross(tangent_axis) * if tangent.w < 0.0 { -1.0 } else { 1.0 };
                let sample = texture.sample(uv, 0.0);
                let x = (sample.x * 2.0 - 1.0) * material.normal_strength;
                let y = (sample.y * 2.0 - 1.0) * material.normal_strength;
                let z = sample.z * 2.0 - 1.0;
                let bent = (tangent_axis * x + bitangent * y + shading * z).normalize_or_zero();
                if bent != Vec3::ZERO {
                    (shading, mapped) = (bent, true);
                }
            }
        }
    }
    let leaning = if entering { shading } else { -shading };
    let shading = lobes::seen_normal(leaning, geometric, -direction);
    let metallic = metallic.clamp(0.0, 1.0);
    let mut reflectance = Vec3::splat(kition_scene_model::scene::dielectric_reflectance(material.ior));
    if let Some(texture) = &material.specular_texture {
        let level = texture.sample(uv.unwrap_or_default(), 0.0).truncate();
        reflectance = (reflectance * level * 2.0).min(Vec3::ONE);
    }
    let surface = Surface {
        sheen: material.sheen,
        reflectance,
        base: base.clamp(Vec3::ZERO, Vec3::ONE),
        metallic,
        roughness: roughness.clamp(0.0, 1.0),
        aspect: 1.0,
        rise: Rise::Fresnel,
    };
    // Glass is the dielectric part's transmission, tinted by the base colour.
    let eta = if entering { material.ior } else { 1.0 / material.ior };
    let glass = Dielectric { eta, roughness: surface.roughness, tint: surface.base };
    let share = (material.transmission * (1.0 - metallic)).clamp(0.0, 1.0);
    let albedo = albedo_guide(surface.base, emission);
    let lobes = Lobes::one(Frame::new(shading), Layered { surface, glass, share }).lit_by(leaning);
    let lobes = if mapped { lobes.bent_from(seen) } else { lobes };
    Some(SurfaceHit { position, geometric, round, strand, shading, lobes, emission, albedo, object: data.object })
}

/// The colour the denoiser tells surfaces apart by: the base colour, and an emissive surface's
/// own light (its emission, up to white). A surface that only emits reflects nothing, so by its
/// base colour every one of them would be black alike, and the filter would average across them.
fn albedo_guide(base: Vec3, emission: Vec3) -> Vec3 {
    (base + emission).min(Vec3::ONE)
}

/// Whether a triangle is seen from inside its object: `facing` is not its outward side.
fn inside_out(world: &World, triangle: u32, facing: Vec3, time: f32) -> bool {
    world.shading_of(triangle).is_some_and(|data| world.normals_at(triangle, &data, time).0.dot(facing) < 0.0)
}

/// A point just off a surface, on the side `towards` points.
fn offset(point: Vec3, normal: Vec3, towards: Vec3) -> Vec3 {
    let scale = 1e-4 * point.abs().max_element().max(1.0);
    point + normal * if normal.dot(towards) >= 0.0 { scale } else { -scale }
}

/// Where the way towards `direction` starts from a place on a surface or a strand.
fn start_of(position: Vec3, geometric: Vec3, round: Option<Round>, strand: Option<strands::Spot>, direction: Vec3) -> Vec3 {
    if let Some(spot) = strand {
        return spot.start(direction);
    }
    round.and_then(|round| round.start(position, geometric, direction)).unwrap_or_else(|| offset(position, geometric, direction))
}

fn clamp_sample(value: Vec3, limit: f32) -> Vec3 {
    let peak = value.max_element();
    if limit > 0.0 && peak > limit { value * (limit / peak) } else { value }
}

/// The nearest light along one of `rays` closer than `far`: how far it is, its radiance, and how
/// densely the place the ray comes from, which looked at the lights by `picks`, drew that direction.
fn light_hit(world: &World, origin: Vec3, direction: Vec3, rays: Rays, picks: &lights::Picks, far: f32) -> Option<(f32, Vec3, f32)> {
    let met = world.lights.iter().enumerate().filter(|(_, light)| !light.unseen.covers(rays));
    met.filter_map(|(number, light)| Some((light.shape.hit(origin, direction)?, picks.chance(number))))
        .map(|((distance, radiance, pdf), chance)| (distance, radiance, pdf * chance))
        .filter(|(distance, _, _)| *distance < far)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The suns along one of `rays` that escapes the scene: their light, each weighted against how
/// densely the place it comes from, which looked at the lights by `picks`, drew that direction.
fn suns(world: &World, direction: Vec3, rays: Rays, picks: &lights::Picks, last_pdf: f32) -> Vec3 {
    let shown = world.lights.iter().enumerate().filter(|(_, light)| matches!(light.shape, Shape::Sun { .. }) && !light.unseen.covers(rays));
    shown
        .filter_map(|(number, light)| Some((light.shape.hit(Vec3::ZERO, direction)?, picks.chance(number))))
        .map(|((_, radiance, pdf), chance)| radiance * power_heuristic(last_pdf, pdf * chance))
        .sum()
}

/// The world's light along a direction that escapes the scene.
fn world_light(world: &World, direction: Vec3, seen: bool) -> Vec3 {
    let along = |environment: &Arc<Environment>| if seen { environment.background(direction) } else { environment.radiance(direction) };
    world.environment.as_ref().map_or(world.background, along)
}

/// What happened along a stretch of ray through a medium.
enum Passage {
    /// The ray got through, its throughput weighted for that.
    Through,
    /// The ray scattered this far along, its throughput weighted for that.
    Scattered(f32),
    /// The ray got through, its throughput weighted for that, and the light scattered towards it
    /// at a point this far along is to be gathered with this weight.
    Lit(f32, Vec3),
}

/// Equiangular sampling (Kulla and Fajardo, "Importance Sampling Techniques for Path Tracing
/// in Participating Media", 2012): distances along a ray spread evenly in the angle they are seen
/// at from a light, over [0, `distance`].
#[derive(Debug, Clone, Copy)]
struct Equiangular {
    /// Where along the ray the light is nearest, and how far it is from the ray there.
    along: f32,
    gap: f32,
    /// The angles the stretch's ends are seen at from the light, as the first and the span.
    start: f32,
    span: f32,
    distance: f32,
}

impl Equiangular {
    fn new(centre: Vec3, origin: Vec3, direction: Vec3, distance: f32) -> Option<Self> {
        let along = (centre - origin).dot(direction);
        let gap = (centre - (origin + direction * along)).length();
        if !(gap > 1e-6 && along.is_finite()) {
            return None;
        }
        let start = (-along / gap).atan();
        let end = if distance.is_finite() { ((distance - along) / gap).atan() } else { std::f32::consts::FRAC_PI_2 };
        (end > start).then_some(Self { along, gap, start, span: end - start, distance })
    }

    fn sample(&self, u: f32) -> f32 {
        self.along + self.gap * (self.start + u * self.span).tan()
    }

    fn pdf(&self, t: f32) -> f32 {
        if !(0.0..=self.distance).contains(&t) {
            return 0.0;
        }
        let off = t - self.along;
        self.gap / (self.span * (self.gap * self.gap + off * off))
    }
}

/// A distance along a stretch through a medium where light scatters, and its density: half the
/// time following transmittance (on one colour channel picked at random; the channels' mean is
/// the density), half the time equiangular towards a light picked at random, the two mixed by
/// their summed densities. With `within`, transmittance sampling stays within the stretch;
/// otherwise it may pass its end (then the distance is past `distance`).
fn scatter_distance(world: &World, sigma: Vec3, origin: Vec3, direction: Vec3, distance: f32, within: bool, rng: &mut Rng) -> (f32, f32) {
    let targets: Vec<Equiangular> = world.light_points.iter().filter_map(|centre| Equiangular::new(*centre, origin, direction, distance)).collect();
    let share = if targets.is_empty() { 1.0 } else { 0.5 };
    let by_distance = targets.is_empty() || rng.uniform() < share;
    // The share of each channel's transmittance sampling that lands within the stretch.
    let reach = |sigma: f32| if within && distance.is_finite() { -(-sigma * distance).exp_m1() } else { 1.0 };
    let t = if by_distance {
        let pick = ((rng.uniform() * 3.0) as usize).min(2);
        let channel = sigma[pick];
        let u = rng.uniform();
        if channel > 0.0 { -(-u * reach(channel)).ln_1p() / channel } else { f32::INFINITY }
    } else {
        let pick = ((rng.uniform() * targets.len() as f32) as usize).min(targets.len() - 1);
        let u = rng.uniform();
        targets.get(pick).map_or(f32::INFINITY, |target| target.sample(u))
    };
    if !(t.is_finite() && t >= 0.0 && t < distance) {
        return (t, 0.0);
    }
    let by_transmittance = [sigma.x, sigma.y, sigma.z]
        .iter()
        .map(|sigma| if *sigma > 0.0 { sigma * (-sigma * t).exp() / reach(*sigma).max(1e-30) } else { 0.0 })
        .sum::<f32>()
        / 3.0;
    let towards: f32 = if targets.is_empty() { 0.0 } else { targets.iter().map(|target| target.pdf(t)).sum::<f32>() / targets.len() as f32 };
    (t, share * by_transmittance + (1.0 - share) * towards)
}

/// Light along a `distance` metre stretch from `origin` through `medium`: the medium's own light
/// (answered), and how the ray goes on. With `bounce` the ray may scatter there and go on from
/// that point (or get through), its throughput weighted for which; otherwise it gets through
/// weighted by the transmittance, and a point within the stretch is picked to gather the light
/// scattered towards the ray (single scattering, the default of no volume bounces).
#[allow(clippy::too_many_arguments)]
fn pass(
    world: &World,
    medium: &Medium,
    origin: Vec3,
    direction: Vec3,
    distance: f32,
    bounce: bool,
    throughput: &mut Vec3,
    rng: &mut Rng,
) -> (Passage, Vec3) {
    let emitted = *throughput * medium.emitted(distance);
    let sigma = medium.extinction();
    if medium.scattering.max_element() <= 0.0 {
        *throughput *= medium.transmittance(distance);
        return (Passage::Through, emitted);
    }
    if !bounce {
        let (t, pdf) = scatter_distance(world, sigma, origin, direction, distance, true, rng);
        let before = *throughput;
        *throughput *= medium.transmittance(distance);
        if pdf <= 0.0 || !pdf.is_finite() {
            return (Passage::Through, emitted);
        }
        return (Passage::Lit(t, before * medium.scattering * medium.transmittance(t) / pdf), emitted);
    }
    let (t, pdf) = scatter_distance(world, sigma, origin, direction, distance, false, rng);
    if t < distance {
        if pdf <= 0.0 || !pdf.is_finite() {
            *throughput = Vec3::ZERO;
            return (Passage::Through, emitted);
        }
        *throughput *= medium.scattering * medium.transmittance(t) / pdf;
        (Passage::Scattered(t), emitted)
    } else {
        // Only transmittance sampling gets through, half the time when equiangular shares.
        let transmittance = medium.transmittance(distance);
        let share = if world.light_points.is_empty() { 1.0 } else { 0.5 };
        let survive = share * transmittance.element_sum() / 3.0;
        *throughput = if survive > 0.0 { *throughput * transmittance / survive } else { Vec3::ZERO };
        (Passage::Through, emitted)
    }
}

/// The light from every light (and a world image) scattered by `medium` at `point` towards a ray
/// going `direction`, through what lies between, weighted by `weight`; with `mis`, shared with
/// phase sampling.
#[allow(clippy::too_many_arguments)]
fn medium_light(
    world: &World,
    medium: &Medium,
    point: Vec3,
    direction: Vec3,
    weight: Vec3,
    mis: bool,
    time: f32,
    inside: &Inside,
    rng: &mut Rng,
) -> Vec3 {
    let mut total = Vec3::ZERO;
    for light in &world.lights {
        let Some(sample) = light.shape.sample(point, rng.next2()) else { continue };
        let phase = medium.phase(direction, sample.direction);
        let through = reaching(world, light, point, &sample, time, inside, rng);
        if through.max_element() <= 0.0 {
            continue;
        }
        let share = if mis && sample.pdf > 0.0 { power_heuristic(sample.pdf, phase) } else { 1.0 };
        total += weight * through * sample.contribution * phase * share;
    }
    if let Some(environment) = &world.environment
        && let Some(sample) = environment.sample(rng.next2())
    {
        let phase = medium.phase(direction, sample.direction);
        let through = transmittance(world, point, sample.direction, f32::INFINITY, time, inside, rng);
        if through.max_element() > 0.0 {
            let share = if mis { power_heuristic(sample.pdf, phase) } else { 1.0 };
            total += weight * through * sample.radiance * phase / sample.pdf * share;
        }
    }
    total
}

/// The radiance arriving along a camera ray at `time`, with the first surface's albedo and
/// normal; with `passes`, the sample's share of each light pass too.
#[allow(clippy::too_many_arguments)]
fn radiance(
    world: &World,
    options: &TraceOptions,
    mut origin: Vec3,
    mut direction: Vec3,
    time: f32,
    rng: &mut Rng,
    mut passes: Option<&mut Sample>,
) -> (Vec3, Vec3, Vec3) {
    // The share of the path's light the first bounce's diffuse lobe carries (per channel).
    let mut diffuse_share = Vec3::ONE;
    let mut total = Vec3::ZERO;
    let mut throughput = Vec3::ONE;
    let mut first = (Vec3::ZERO, Vec3::ZERO);
    let mut last_pdf = 0.0f32;
    // The least density a bounce of the path was drawn with: how far its light has been spread.
    let mut least_pdf = f32::INFINITY;
    // How far the path has come from the camera.
    let mut travelled = 0.0f32;
    // The last bounce was off a surface that was lit straight from the emitters too.
    let mut met_emitters = false;
    let mut inside: Inside = Vec::new();
    // What the ray is to what does not meet every kind of ray.
    let mut rays = Rays::CAMERA;
    // Which lights the last bounce looked at.
    let mut picks = lights::Picks::default();
    // Bounces off surfaces and scatterings in volumes so far.
    let (mut depth, mut scatterings) = (0u32, 0u32);
    let mut crossings = 0;
    for step in 0..(options.bounces + options.volume_bounces + 3 + MAX_CROSSINGS) {
        rng.turn(step, Purpose::Travel);
        let indirect = depth > 0 || scatterings > 0;
        // An emitter `met` by the first bounce lights the first surface straight, as one sampled
        // from there does: a lamp mirrored in glass is as bright as it is.
        let bounced = depth + scatterings;
        let limited = |value: Vec3, met: bool| if bounced > u32::from(met) { clamp_sample(value, options.clamp_indirect) } else { value };
        let add = |total: &mut Vec3, value: Vec3, met: bool| *total += limited(value, met);
        // Light reaching the camera from a bounce off the first surface: direct when an emitter
        // is found right after the first bounce, indirect otherwise.
        let credit = |passes: &mut Option<&mut Sample>, value: Vec3, emitter: bool| {
            let Some(sample) = passes.as_deref_mut() else { return };
            if depth == 0 || scatterings > 0 {
                return;
            }
            let value = limited(value, emitter);
            let (diffuse, glossy) = (value * diffuse_share, value * (Vec3::ONE - diffuse_share));
            if emitter && depth == 1 {
                sample.diffuse_direct += diffuse;
                sample.glossy_direct += glossy;
            } else {
                sample.diffuse_indirect += diffuse;
                sample.glossy_indirect += glossy;
            }
        };
        let kind = if !indirect {
            RayKind::Camera
        } else if rays.covers(Rays::GLOSSY) {
            RayKind::Glossy
        } else {
            RayKind::Diffuse
        };
        let ray = Ray { kind, through: rays.covers(Rays::TRANSMISSION), length: 0.0, depth: depth + scatterings };
        let found = nearest(world, origin, direction, rays, ray, time, rng);
        let mut surface_distance = found.as_ref().map_or(f32::INFINITY, |(hit, start, _)| hit.distance + start.distance(origin));
        let light = if indirect { light_hit(world, origin, direction, rays, &picks, surface_distance) } else { None };
        if let Some((distance, _, _)) = light {
            surface_distance = distance;
        }
        // The volume the stretch to the surface (or light) passes through.
        if world.media
            && let Some(medium) = world.medium_of(&inside)
        {
            let bounce = scatterings < options.volume_bounces;
            let (passage, emitted) = pass(world, &medium, origin, direction, surface_distance, bounce, &mut throughput, rng);
            add(&mut total, emitted, false);
            match passage {
                Passage::Through => {}
                Passage::Lit(t, weight) => {
                    let gathered = medium_light(world, &medium, origin + direction * t, direction, weight, false, time, &inside, rng);
                    add(&mut total, gathered, false);
                }
                Passage::Scattered(t) => {
                    let point = origin + direction * t;
                    scatterings += 1;
                    let gathered = medium_light(world, &medium, point, direction, throughput, true, time, &inside, rng);
                    add(&mut total, gathered, false);
                    let (next, pdf) = medium.sample_phase(direction, rng.uniform(), rng.next2());
                    if next == Vec3::ZERO || pdf <= 0.0 {
                        break;
                    }
                    last_pdf = pdf;
                    least_pdf = least_pdf.min(pdf);
                    met_emitters = false;
                    rays = Rays::DIFFUSE;
                    picks.all();
                    travelled += origin.distance(point);
                    origin = point;
                    direction = next;
                    if depth + scatterings >= 3 {
                        let survive = throughput.max_element().min(0.95);
                        if survive <= 0.0 || rng.uniform() > survive {
                            break;
                        }
                        throughput /= survive;
                    }
                    continue;
                }
            }
            if throughput.max_element() <= 0.0 {
                break;
            }
        }
        // Lights are not seen by the camera; later bounces find them and share the work with
        // light sampling.
        if let Some((_, light_radiance, light_pdf)) = light {
            let value = throughput * light_radiance * power_heuristic(last_pdf, light_pdf);
            add(&mut total, value, true);
            credit(&mut passes, value, true);
            break;
        }
        let Some((hit, start, pass_through)) = found else {
            let light = world_light(world, direction, !indirect);
            // A world image is also sampled directly: share bounces' finds with that.
            let weight = match &world.environment {
                Some(environment) if indirect => power_heuristic(last_pdf, environment.pdf(direction)),
                _ => 1.0,
            };
            let suns = if indirect { suns(world, direction, rays, &picks, last_pdf) } else { Vec3::ZERO };
            let value = throughput * (light * weight + suns);
            add(&mut total, value, true);
            credit(&mut passes, value, true);
            if !indirect {
                first = (light, Vec3::ZERO);
            }
            break;
        };
        // A bounce that meets an emitter shares the work with sampling the emitters.
        let shared = |last_pdf: f32| {
            let drawn = if met_emitters { world.emitters.pdf(world, hit.triangle, direction, surface_distance) } else { 0.0 };
            if drawn > 0.0 { power_heuristic(last_pdf, drawn) } else { 1.0 }
        };
        if pass_through {
            // A veil of light, or a volume's boundary: into or out of its medium, and on along the
            // same ray.
            if glows(world, hit.triangle) && !world.unseen_at(hit.triangle).covers(rays) {
                let ray = Ray { length: surface_distance, ..ray };
                let point = surface_at(world, hit.triangle, hit.u, hit.v, start, direction, hit.distance, 0.0, ray, time, &inside, step, rng);
                let value = point.map_or(Vec3::ZERO, |point| throughput * point.emission * shared(last_pdf));
                add(&mut total, value, true);
                credit(&mut passes, value, true);
            }
            crossings += 1;
            if crossings > MAX_CROSSINGS {
                break;
            }
            cross(world, &mut inside, hit.triangle, direction, time);
            travelled += surface_distance;
            origin = world.past(&hit, start, direction, time);
            continue;
        }
        let footprint = world.pixel.x + world.pixel.y * (travelled + surface_distance);
        let point = surface_at(
            world,
            hit.triangle,
            hit.u,
            hit.v,
            start,
            direction,
            hit.distance,
            footprint,
            Ray { length: surface_distance, ..ray },
            time,
            &inside,
            step,
            rng,
        );
        let Some(point) = point else { break };
        let mut outgoing = -direction;
        if !indirect {
            first = (point.albedo, point.shading);
            if let Some(sample) = passes.as_deref_mut() {
                sample.emission += point.emission;
                sample.diffuse_color += point.lobes.diffuse_color(outgoing);
                sample.glossy_color += point.lobes.glossy_color(outgoing);
            }
        }
        if point.emission != Vec3::ZERO {
            let value = throughput * point.emission * shared(last_pdf);
            add(&mut total, value, true);
            credit(&mut passes, value, true);
        }
        if depth > options.bounces || point.lobes.black {
            break;
        }
        let SurfaceHit { mut position, mut geometric, mut round, mut strand, mut lobes, object, .. } = point;
        let blur = blur_after(least_pdf);
        if options.denoise && blur > 0.0 {
            lobes.soften(blur, outgoing);
        }
        if let Some(beneath) = lobes.beneath {
            // Some paths go in under the surface and on from where they come out.
            rng.turn(step, Purpose::Under);
            if rng.uniform() < beneath.chance {
                throughput *= beneath.weight / beneath.chance;
                let outward = if inside_out(world, hit.triangle, geometric, time) { -geometric } else { geometric };
                let exit = subsurface::walk(world, object, &beneath, position, outward, outgoing, time, rng);
                throughput *= exit.weight;
                if throughput.max_element() <= 0.0 {
                    break;
                }
                (position, geometric, round, strand) = (exit.position, exit.geometric, None, None);
                lobes = Lobes::matt(exit.shading);
                outgoing = exit.shading;
            } else {
                throughput /= 1.0 - beneath.chance;
            }
        }
        if !lobes.faces(outgoing) {
            break;
        }
        let through_surface = lobes.transmits;
        let round = round.filter(|_| !through_surface);
        // Where the way towards a light, or on, starts.
        let start_to = |direction: Vec3| start_of(position, geometric, round, strand, direction);
        // Light from under the triangle that gets over its edge: no bounce goes that way.
        let over_edge = |direction: Vec3| round.is_some_and(|round| round.over_edge(geometric, direction));
        let weigh = |pdf: f32, direction: Vec3| if over_edge(direction) { 1.0 } else { power_heuristic(pdf, lobes.pdf(outgoing, direction)) };
        // A lit place's light, counted into the picture and its passes.
        let light_up = |total: &mut Vec3, passes: &mut Option<&mut Sample>, direction: Vec3, response: Vec3, unseen: Rays, arriving: Vec3| {
            let value = throughput * response * arriving;
            add(total, value, false);
            if depth == 0 {
                if let Some(passes) = passes.as_deref_mut() {
                    let diffuse = if unseen.covers(Rays::DIFFUSE) { Vec3::ZERO } else { lobes.diffuse(outgoing, direction) };
                    let diffuse = throughput * diffuse * arriving;
                    passes.diffuse_direct += diffuse;
                    passes.glossy_direct += value - diffuse;
                }
            } else {
                credit(passes, value, false);
            }
        };
        // What the surface sends towards the viewer of light from a direction it can be lit from,
        // by something the `unseen` rays do not meet.
        let response_to = |direction: Vec3, unseen: Rays| {
            let crosses = direction.dot(geometric) <= 0.0 && !over_edge(direction);
            if crosses && !through_surface {
                return None;
            }
            let mut response = lobes.eval(outgoing, direction);
            if unseen != Rays::NONE {
                let (diffuse, glossy) = (Rays::DIFFUSE.through(crosses), Rays::GLOSSY.through(crosses));
                let part = lobes.diffuse(outgoing, direction).min(response);
                response = match (unseen.covers(diffuse), unseen.covers(glossy)) {
                    (false, false) => response,
                    (true, false) => response - part,
                    (false, true) => part,
                    (true, true) => Vec3::ZERO,
                };
            }
            (response.max_element() > 0.0).then_some(response)
        };
        // Light sampling: one sample of every light, or of many only of those picked by how much
        // they may bring here.
        let sides = [geometric, round.map_or(geometric, |round| round.normal)];
        // How much of light from a direction leaves towards the viewer, against a matt white
        // surface; never much less than of light from all around, as a lamp has a width.
        let around = lights::brightness(lobes.diffuse_color(outgoing) + lobes.glossy_color(outgoing));
        let sends = |direction: Vec3| {
            let [flat, round] = sides;
            let cos = if through_surface { flat.dot(direction).abs() } else { flat.dot(direction).max(round.dot(direction)) };
            let sent = lights::brightness(lobes.eval(outgoing, direction)) * std::f32::consts::PI / cos.max(0.05);
            sent.max(0.25 * around).max(1e-3)
        };
        let place = lights::Place { from: position, facing: (!through_surface).then_some(sides), depth };
        picks.choose(&world.lights, &place, sends);
        for (number, light) in world.lights.iter().enumerate() {
            rng.turn(step, Purpose::Light(number as u32));
            let Some(chance) = picks.draw(number, rng) else { continue };
            let Some(sample) = light.shape.sample(position, rng.next2()) else { continue };
            let Some(response) = response_to(sample.direction, light.unseen) else { continue };
            let through = reaching(world, light, start_to(sample.direction), &sample, time, &inside, rng);
            if through.max_element() <= 0.0 {
                continue;
            }
            let weight = if sample.pdf > 0.0 { weigh(sample.pdf * chance, sample.direction) } else { 1.0 };
            light_up(&mut total, &mut passes, sample.direction, response, light.unseen, through * sample.contribution * weight / chance);
        }
        // World image sampling.
        rng.turn(step, Purpose::World);
        if let Some(environment) = &world.environment
            && let Some(sample) = environment.sample(rng.next2())
            && let Some(response) = response_to(sample.direction, Rays::NONE)
        {
            let start = start_to(sample.direction);
            let through = transmittance(world, start, sample.direction, f32::INFINITY, time, &inside, rng);
            if through.max_element() > 0.0 {
                let weight = weigh(sample.pdf, sample.direction);
                light_up(&mut total, &mut passes, sample.direction, response, Rays::NONE, through * sample.radiance / sample.pdf * weight);
            }
        }
        // Surfaces that give light.
        met_emitters = !world.emitters.is_empty();
        if met_emitters {
            rng.turn(step, Purpose::Emitter);
            if let Some(sample) = world.emitters.sample(world, position, sides, through_surface, sends, rng)
                && let unseen = world.unseen_at(sample.triangle)
                && let Some(response) = response_to(sample.direction, unseen)
            {
                let start = start_to(sample.direction);
                let reach = sample.distance * (1.0 - 1e-3);
                let through = transmittance(world, start, sample.direction, reach, time, &inside, rng);
                if through.max_element() > 0.0 {
                    let weight = weigh(sample.pdf, sample.direction);
                    light_up(&mut total, &mut passes, sample.direction, response, unseen, through * sample.contribution * weight);
                }
            }
        }
        // The next bounce.
        rng.turn(step, Purpose::Bounce);
        let Some(next) = lobes.sample(outgoing, rng.uniform(), rng.next2(), rng.uniform()) else { break };
        let new_direction = next.direction;
        // A reflection stays on the arriving side, a transmission crosses to the other.
        let crossing = new_direction.dot(geometric) <= 0.0;
        if crossing && (!through_surface || new_direction.dot(point.shading) > 0.0) {
            break;
        }
        if crossing {
            cross(world, &mut inside, hit.triangle, new_direction, time);
        }
        if depth == 0 {
            let whole = lobes.eval(outgoing, new_direction);
            let part = lobes.diffuse(outgoing, new_direction);
            let share = |part: f32, whole: f32| if whole > 1e-12 { (part / whole).clamp(0.0, 1.0) } else { 0.0 };
            diffuse_share = Vec3::new(share(part.x, whole.x), share(part.y, whole.y), share(part.z, whole.z));
        }
        throughput *= next.weight;
        if world.some_unseen {
            // The ray goes on as a diffuse or a glossy one, as often as the light it brings is.
            let (whole, part) = (lobes.eval(outgoing, new_direction), lobes.diffuse(outgoing, new_direction));
            let share = if whole.max_element() > 0.0 { (part.element_sum() / whole.element_sum()).clamp(0.0, 1.0) } else { 1.0 };
            let diffuse = rng.uniform() < share;
            let (kept, chance) = if diffuse { (part, share) } else { (whole - part, 1.0 - share) };
            let level = |kept: f32, whole: f32| if whole > 0.0 { (kept / (whole * chance)).max(0.0) } else { 0.0 };
            throughput *= Vec3::new(level(kept.x, whole.x), level(kept.y, whole.y), level(kept.z, whole.z));
            rays = if diffuse { Rays::DIFFUSE } else { Rays::GLOSSY }.through(crossing);
        }
        last_pdf = next.pdf;
        least_pdf = least_pdf.min(next.pdf);
        depth += 1;
        if depth + scatterings >= 3 {
            let survive = throughput.max_element().min(0.95);
            if survive <= 0.0 || rng.uniform() > survive {
                break;
            }
            throughput /= survive;
        }
        travelled += surface_distance;
        origin = start_to(new_direction);
        direction = new_direction;
    }
    (total, first.0, first.1)
}

/// Renders a scene to the end: RGBA8, its width and height.
pub fn render(scene: &Scene, options: TraceOptions) -> Result<(Vec<u8>, u32, u32), String> {
    let mut tracer = Tracer::new(scene, options)?;
    tracer.finish();
    Ok((tracer.image(), tracer.width, tracer.height))
}

#[cfg(test)]
mod lens_tests {
    use super::*;

    /// A bladed opening is covered evenly: each of its triangles gets its share.
    #[test]
    fn a_bladed_opening_is_covered_evenly() {
        let lens = Lens {
            eye: Vec3::ZERO,
            right: Vec3::X,
            up: Vec3::Y,
            forward: Vec3::NEG_Z,
            radius: 1.0,
            focus: 1.0,
            blades: 6,
            rotation: 0.0,
            ratio: 1.0,
        };
        let mut bins = [0u32; 12];
        let mut rng = Rng::for_sample(0, 5, 7);
        for _ in 0..120_000 {
            let p = lens.point(rng.next2());
            assert!(p.length() <= 1.0 + 1e-5);
            let angle = p.y.atan2(p.x).rem_euclid(std::f32::consts::TAU);
            if let Some(bin) = bins.get_mut((angle / std::f32::consts::TAU * 12.0) as usize % 12) {
                *bin += 1;
            }
        }
        assert!(bins.iter().all(|count| (9_000..11_000).contains(count)), "{bins:?}");
        // The corners sit at π/n + 2πk/n, so the opening reaches its radius at 30° and only
        // cos 30° of it at 0°.
        let corner = lens.point(Vec2::new(0.0, 0.0) + Vec2::new(1e-6, 0.0));
        assert!(corner.length() < 1e-2);
        let edge_point = lens.point(Vec2::new(0.999_999, 1.0));
        assert!((edge_point.y.atan2(edge_point.x).to_degrees() - 30.0).abs() < 0.1, "{edge_point}");
    }
}
