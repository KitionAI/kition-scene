//! Fast camera renders drawn by a GPU. The software renderer still decides everything about a
//! picture (its meshes, surfaces and lights, and where shadow maps look) and hands it over as a
//! [`Picture`]; this crate works out its samples as that renderer would, and gives them back. What it
//! cannot draw that way it declines, and the software renderer draws it.
//!
//! A picture is drawn in steps. First the suns see the meshes, in shadow maps. Then each sample finds
//! which triangle it sees. Then each kind of surface (one way that nodes are linked, with its images)
//! works out what it is where a sample sees it: what is hidden costs nothing. One shader lights all of
//! them. See-through surfaces are listed for each sample, take the same two steps, and are laid over that
//! from the farthest to the nearest.

mod cast;
mod device;
mod meshes;
mod panes;
mod shaders;
mod words;

use std::ops::Range;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::PoisonError;
use std::sync::{Arc, Mutex};

use glam::{Mat4, Vec3};
use kition_scene_model::{AlphaMode, Scene, parallel};
use kition_scene_raster::draw::NONE;
use kition_scene_raster::shot::{Picture, Shot, Work};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions};
use wgpu::{BufferUsages, TextureUsages};

use cast::{DIM, Shadows};
use device::{Device, Scratch};
use meshes::{Depths, Look, Shapes, Stops};
use panes::Panes;
use shaders::{COLOR, DEPTH, Fixed, IDS, KINDS, PACK, Part, Shaders, Written};
use words::Words;

/// The most samples drawn at once: a larger picture is drawn in bands.
const BAND: u64 = 1 << 22;

/// The words of a sample's result: its colour, distance, object and face.
const RESULT: u64 = 7;

/// The bytes of a see-through layer.
const LAYER: u64 = 40;

/// The surfaces of layers are worked out so many at a time, squared.
const CHUNK: u32 = 1024;

/// The bytes before the samples in what is read back: how many layers and dimmed places there were.
const COUNTS: u64 = 16;

/// A GPU that draws camera renders.
#[derive(Debug)]
pub struct Gpu {
    device: Device,
    fixed: Fixed,
    state: Mutex<State>,
}

/// What is kept from picture to picture.
#[derive(Debug, Default)]
struct State {
    shaders: Shaders,
    shapes: Shapes,
    /// Of the see-through layers, and of the places of shadow maps that something dims.
    layers: Crowd,
    dims: Crowd,
    /// The shadow maps of lamps.
    panes: Option<Panes>,
}

/// How many of something that nobody counts beforehand there are to a place: to a sample, or to a
/// texel of the shadow maps. That is what earlier pictures needed, of whatever size they were.
#[derive(Debug, Default)]
struct Crowd(f64);

impl Crowd {
    /// The fewest there is ever room for.
    const LEAST: u64 = 1 << 20;

    /// How many to have room for at so many places, and never more than `most`.
    fn room(&self, places: u64, most: u64) -> u64 {
        ((self.0 * places as f64) as u64).max(Self::LEAST).min(most)
    }

    /// There were `count` after all: a few more next time. `None` when they are more than `most`.
    fn grow(&mut self, count: u32, places: u64, most: u64) -> Option<()> {
        self.0 = self.0.max(1.25 * f64::from(count) / places.max(1) as f64);
        (u64::from(count) <= most).then_some(())
    }
}

impl Gpu {
    /// Opens the machine's GPU, or says why there is none that can draw.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open() -> Result<Self, String> {
        device::wait(Self::opened())
    }

    /// Opens the browser's GPU, or says why there is none that can draw.
    #[cfg(target_arch = "wasm32")]
    pub async fn open() -> Result<Self, String> {
        Self::opened().await
    }

    async fn opened() -> Result<Self, String> {
        let device = Device::open().await?;
        let watch = device.watch();
        let fixed = Fixed::new(&device);
        device.checked(watch).await;
        match device.fault() {
            Some(fault) => Err(fault.to_owned()),
            None => Ok(Self { device, fixed, state: Mutex::default() }),
        }
    }

    /// What went wrong, if something did: it draws nothing from then on.
    pub fn fault(&self) -> Option<&str> {
        self.device.fault()
    }

    /// A camera render, as [`kition_scene_raster::render_camera_cached`] draws it, or with `hdr`
    /// [`kition_scene_raster::render_camera_passes`]. `None` when this GPU cannot draw it that way.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render(&self, scene: &Scene, options: &RenderOptions, cache: &mut MeshCache, hdr: bool) -> Result<Option<Canvas>, String> {
        let shot = Shot::new(scene, options, hdr, cache)?;
        let Some(picture) = shot.picture(cache) else { return Ok(None) };
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(device::wait(self.draw(&mut state, &picture, || true)).map(|canvas| shot.finish(canvas)))
    }

    /// The same in a browser, which goes on with other things while its GPU draws: `cache` is free
    /// meanwhile. The GPU is not: reading a picture back must not have to wait for the shaders of
    /// another, some browsers give up on that. `go_on` is asked once this picture's shaders are
    /// compiled, which takes a browser many seconds where it meets them for the first time; they are
    /// kept even when it says no.
    #[cfg(target_arch = "wasm32")]
    pub async fn render(
        &mut self,
        scene: &Scene,
        options: &RenderOptions,
        cache: &std::cell::RefCell<MeshCache>,
        hdr: bool,
        go_on: impl Fn() -> bool,
    ) -> Result<Option<Canvas>, String> {
        let shot = Shot::new(scene, options, hdr, &mut cache.borrow_mut())?;
        let Some(picture) = shot.picture(&mut cache.borrow_mut()) else { return Ok(None) };
        let mut state = self.state.get_mut().map(std::mem::take).unwrap_or_default();
        let canvas = self.draw(&mut state, &picture, go_on).await;
        self.state = Mutex::new(state);
        Ok(canvas.map(|canvas| shot.finish(canvas)))
    }
}

/// One kind of surface: those that one shader works out from the same images.
struct Kind {
    paint: Arc<Written>,
    images: wgpu::BindGroup,
    /// Some sample may see it, and it may lie over what one sees.
    seen: bool,
    laid: bool,
}

/// How much of some surfaces is there, by one shader and the same images.
struct Sheet {
    written: Arc<Written>,
    images: wgpu::BindGroup,
}

/// A picture ready to be drawn: its kinds of surface, and what each of its works does.
struct Plan<'a> {
    _held: Scratch<'a>,
    picture: &'a Picture<'a>,
    depths: Depths,
    kinds: Vec<Kind>,
    sheets: Vec<Sheet>,
    turns: Vec<Turn>,
    words: wgpu::Buffer,
    records: wgpu::Buffer,
    names: wgpu::Buffer,
}

impl Plan<'_> {
    /// The works with their numbers among the records and what they do.
    fn turns(&self) -> impl Iterator<Item = (u32, &Work<'_>, &Turn)> {
        (0u32..).zip(self.picture.works.iter().zip(&self.turns)).map(|(index, (work, turn))| (index, work, turn))
    }

    /// What says how much of a work is there, where that is not its side alone.
    fn sheet(&self, turn: &Turn) -> Option<&Sheet> {
        self.sheets.get(turn.sheet?)
    }
}

struct Turn {
    sheet: Option<usize>,
    way: Way,
    stops: Stops,
}

/// How a part of a picture came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawn {
    Well,
    /// There were more see-through layers than room for them.
    Crowded,
    /// There were more dimmed places in the shadow maps than room for them.
    Dim,
}

/// How a work's samples are found, and whether it is laid over what is behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Way {
    hides: Hides,
    laid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hides {
    /// Nothing behind it anywhere.
    Never,
    Whole,
    /// By its side or its alpha.
    Sided,
    /// Where its nodes say so.
    Nodes,
}

impl Way {
    fn of(work: &Work) -> Self {
        let nodes = work.nodes.is_some_and(|nodes| nodes.sheet.is_some());
        let sides = work.nodes.map_or([work.alpha; 2], |nodes| nodes.sides);
        let part = if nodes { Hides::Nodes } else { Hides::Sided };
        match work.alpha_mode {
            _ if work.transmission > 0.0 => Self { hides: Hides::Never, laid: true },
            AlphaMode::Opaque => Self { hides: if work.one_sided { part } else { Hides::Whole }, laid: false },
            AlphaMode::Clip => Self { hides: part, laid: false },
            AlphaMode::Blend if nodes => Self { hides: part, laid: true },
            AlphaMode::Blend => {
                let whole = sides.map(|side| side >= 0.999);
                Self { hides: if whole.contains(&true) { part } else { Hides::Never }, laid: whole.contains(&false) }
            }
        }
    }
}

/// The values of a material without nodes, as its shader reads them.
fn plain(work: &Work) -> Vec<f32> {
    let mut numbers = work.base.to_array().to_vec();
    numbers.extend([work.metallic, work.roughness]);
    numbers.extend(work.reflectance.to_array());
    numbers.push(work.alpha);
    numbers.extend(work.emission.to_array());
    numbers.push(work.transmission);
    numbers
}

/// The corners to draw of a mesh.
fn corners(work: &Work) -> Range<u32> {
    0..u32::try_from(3 * work.mesh.triangles.len()).unwrap_or(0)
}

/// How often a picture is drawn again with more room.
const TRIES: usize = 4;

impl Gpu {
    /// The samples of a picture.
    async fn draw(&self, state: &mut State, picture: &Picture<'_>, go_on: impl Fn() -> bool) -> Option<Canvas> {
        let (width, height) = (picture.width, picture.height);
        if self.device.broken() || width == 0 || height == 0 || width > self.device.limits.max_texture_dimension_2d || picture.works.is_empty() {
            return None;
        }
        let watch = self.device.watch();
        let plan = self.plan(state, picture)?;
        if !self.device.checked(watch).await || !go_on() {
            return None;
        }
        let samples = picture.samples.max(1);
        let rows = u32::try_from(BAND / u64::from(width)).ok()?.min(self.device.limits.max_texture_dimension_2d) / samples * samples;
        let rows = rows.max(samples).min(height);
        let mut canvas = Canvas::new(width, height, [0.0; 4]);
        for _ in 0..TRIES {
            let watch = self.device.watch();
            let shadows = self.cast(state, &plan)?;
            if !self.device.checked(watch).await {
                return None;
            }
            let mut first = 0;
            let mut drawn = Drawn::Well;
            let mut tries = 0;
            while first < height && drawn != Drawn::Dim && tries < TRIES {
                let end = (first + rows).min(height);
                drawn = self.band(state, &plan, &shadows, first..end, &mut canvas).await?;
                if drawn == Drawn::Well {
                    first = end;
                } else {
                    tries += 1;
                }
            }
            if drawn == Drawn::Well {
                return Some(canvas);
            }
        }
        None
    }

    fn plan<'a>(&'a self, state: &mut State, picture: &'a Picture) -> Option<Plan<'a>> {
        // The filter of a camera render's sun.
        if picture.lamps.iter().any(|lamp| !lamp.shadow.sheets.is_empty() && lamp.shadow.taps < 4) {
            return None;
        }
        let depths = Depths::of(picture)?;
        state.shaders.write(picture.works.iter().filter_map(|work| work.nodes.as_ref()));
        let written = picture.works.iter().map(|work| match &work.nodes {
            Some(nodes) => state.shaders.of(nodes),
            None => Some(shaders::Look::plain(plain(work))),
        });
        let written = written.collect::<Option<Vec<_>>>()?;
        let shadowed = picture.lamps.iter().any(|lamp| !lamp.shadow.sheets.is_empty());
        let mut wanted = Vec::new();
        let (mut kinds, mut sheets): (Vec<Kind>, Vec<Sheet>) = Default::default();
        let mut looks = Vec::with_capacity(written.len());
        let mut turns = Vec::with_capacity(written.len());
        for (work, own) in picture.works.iter().zip(&written) {
            let way = Way::of(work);
            let stops = if shadowed { Stops::of(work) } else { Stops::Nothing };
            let sheet = match &own.sheet {
                None => None,
                Some(written) => Some(match sheets.iter().position(|sheet| sheet.written.same(written)) {
                    Some(sheet) => sheet,
                    None => {
                        sheets.push(Sheet { written: Arc::clone(written), images: state.shaders.images(&self.device, written)? });
                        sheets.len() - 1
                    }
                }),
            };
            if let Some(written) = &own.sheet {
                let parts = [(Part::Leaves, way.hides == Hides::Nodes), (Part::Stops, matches!(stops, Stops::Parts { .. }))];
                wanted.extend(parts.into_iter().filter(|(_, needed)| *needed).map(|(part, _)| (Arc::clone(written), part)));
            }
            wanted.push((Arc::clone(&own.paint), Part::Paints));
            let kind = match kinds.iter().position(|kind| kind.paint.same(&own.paint)) {
                Some(kind) => kind,
                None => {
                    let images = state.shaders.images(&self.device, &own.paint)?;
                    kinds.push(Kind { paint: Arc::clone(&own.paint), images, seen: false, laid: false });
                    kinds.len() - 1
                }
            };
            if let Some(kind) = kinds.get_mut(kind) {
                kind.seen |= way.hides != Hides::Never;
                kind.laid |= way.laid;
            }
            looks.push(Look {
                numbers: &own.paint.numbers,
                sheet: own.sheet.as_ref().map_or(&[], |sheet| &sheet.numbers),
                follows_tangent: own.paint.follows_tangent || own.sheet.as_ref().is_some_and(|sheet| sheet.follows_tangent),
                kind: kind as u32,
            });
            turns.push(Turn { sheet, way, stops });
        }
        if kinds.len() > KINDS {
            return None;
        }
        state.shaders.compile(&self.device, &self.fixed, &wanted);
        let (meshes, records, names) = meshes::lay_out(&picture.works, &looks, &depths, &mut state.shapes)?;
        let storage = BufferUsages::STORAGE;
        let device = Scratch::new(&self.device);
        let words = device.filled("words", storage, &meshes.all())?;
        let records = device.filled("records", storage, &[records.run()])?;
        let names = device.filled("names", storage, &[names.run()])?;
        Some(Plan { _held: device, picture, depths, kinds, sheets, turns, words, records, names })
    }

    /// Resources in the order of a layout's bindings.
    fn bound(&self, layout: &wgpu::BindGroupLayout, resources: &[wgpu::BindingResource]) -> wgpu::BindGroup {
        let entries: Vec<_> = (0..).zip(resources).map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource: resource.clone() }).collect();
        self.device.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }

    /// Draws some rows of a picture; `None` when that failed.
    async fn band(&self, state: &mut State, plan: &Plan<'_>, shadows: &Shadows<'_>, band: Range<u32>, canvas: &mut Canvas) -> Option<Drawn> {
        let (device, picture, depths) = (&Scratch::new(&self.device), plan.picture, &plan.depths);
        let (width, height) = (picture.width, band.end - band.start);
        let samples = u64::from(width) * u64::from(height);
        let laid = plan.turns.iter().any(|turn| turn.way.laid);
        let room = if laid { state.layers.room(samples, device.most(LAYER)) } else { 0 };
        let length = samples * RESULT * 4;
        if !device.holds(length) {
            return None;
        }
        let watch = device.watch();
        let frame = device.filled("frame", BufferUsages::UNIFORM, &[frame(picture, &band, room, 0).run()])?;
        let mut words = Words::default();
        words.wholes([width, height]).number(depths.near).whole(u32::from(picture.perspective)).vector(picture.background).number(depths.far);
        let place = device.filled("band", BufferUsages::UNIFORM, &[words.run()])?;
        let heads = device.room("heads", BufferUsages::STORAGE | BufferUsages::COPY_SRC, 8 + 4 * samples);
        let layers = device.room("layers", BufferUsages::STORAGE, room * LAYER);
        let out = device.room("out", BufferUsages::STORAGE | BufferUsages::COPY_SRC, length);
        let answer = device.room("answer", BufferUsages::MAP_READ | BufferUsages::COPY_DST, COUNTS + length);

        let ids = device.target("ids", IDS, width, height);
        let depth = device.target("depth", DEPTH, width, height);
        let drawn = device.targets("color", COLOR, width, height, 1, TextureUsages::STORAGE_BINDING);
        let color = drawn.create_view(&wgpu::TextureViewDescriptor::default());

        let common = [&frame, &plan.words, &plan.records, &shadows.sheets].map(wgpu::Buffer::as_entire_binding);
        let common = self.bound(&self.fixed.frame, &common);
        let [place, heads_all, layers_all, out_all, names, words] =
            [&place, &heads, &layers, &out, &plan.names, &plan.words].map(wgpu::Buffer::as_entire_binding);
        let laying = self.bound(&self.fixed.laying, &[view(&depth), heads_all.clone(), layers_all.clone()]);
        let resolving = [place, view(&color), view(&ids), view(&depth), heads_all, layers_all, out_all, names, words];
        let resolving = self.bound(&self.fixed.resolving, &resolving);

        let mut encoder = device.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let none = wgpu::Color { r: f64::from(NONE), g: f64::from(NONE), b: 0.0, a: 0.0 };
            let mut pass = begin(&mut encoder, "seen", &[(&ids, none)], &depth, Some(wgpu::LoadOp::Clear(0.0)));
            pass.set_bind_group(0, &common, &[]);
            // What is see-through hides what is behind it in places only: it comes last.
            for last in [false, true] {
                for (index, work, turn) in plan.turns().filter(|(_, _, turn)| turn.way.laid == last && turn.way.hides != Hides::Never) {
                    match plan.sheet(turn).filter(|_| turn.way.hides == Hides::Nodes) {
                        Some(sheet) => {
                            pass.set_pipeline(state.shaders.pipeline(&sheet.written, Part::Leaves)?);
                            pass.set_bind_group(1, &sheet.images, &[]);
                        }
                        None if turn.way.hides == Hides::Whole => pass.set_pipeline(&self.fixed.whole),
                        None => pass.set_pipeline(&self.fixed.sided),
                    }
                    pass.draw(corners(work), index..index + 1);
                }
            }
        }
        let light = |encoder: &mut wgpu::CommandEncoder, layers_from: Option<u32>, [width, height]: [u32; 2]| {
            let points = [u32::from(layers_from.is_some()), layers_from.unwrap_or(0), width, height];
            let points = device.filled("points", BufferUsages::UNIFORM, &[&points])?;
            let sorted = device.target("kinds", DEPTH, width, height);
            let [first, second] = ["first", "second"].map(|label| device.target(label, PACK, width, height));
            let listed = self.bound(&self.fixed.points, &[points.as_entire_binding(), view(&ids), layers.as_entire_binding()]);
            {
                let mut pass = begin(encoder, "kinds", &[], &sorted, Some(wgpu::LoadOp::Clear(0.0)));
                pass.set_pipeline(&self.fixed.sorted);
                pass.set_bind_group(0, &common, &[]);
                pass.set_bind_group(3, &listed, &[]);
                pass.draw(0..3, 0..1);
            }
            {
                let clear = wgpu::Color::TRANSPARENT;
                let mut pass = begin(encoder, "paint", &[(&first, clear), (&second, clear)], &sorted, None);
                pass.set_bind_group(0, &common, &[]);
                pass.set_bind_group(2, &shadows.lights, &[]);
                pass.set_bind_group(3, &listed, &[]);
                let wanted = |kind: &Kind| if layers_from.is_some() { kind.laid } else { kind.seen };
                for (index, kind) in (0u32..).zip(&plan.kinds).filter(|(_, kind)| wanted(kind)) {
                    pass.set_pipeline(state.shaders.pipeline(&kind.paint, Part::Paints)?);
                    pass.set_bind_group(1, &kind.images, &[]);
                    pass.draw(0..3, index..index + 1);
                }
            }
            let shining = [points.as_entire_binding(), view(&ids), view(&first), view(&second), view(&color), layers.as_entire_binding()];
            let shining = self.bound(&self.fixed.shining, &shining);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.fixed.shine);
            pass.set_bind_group(0, &common, &[]);
            pass.set_bind_group(2, &shadows.lights, &[]);
            pass.set_bind_group(3, &shining, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
            Some(())
        };
        light(&mut encoder, None, [width, height])?;
        if laid {
            {
                let mut pass = begin(&mut encoder, "layers", &[], &depth, None);
                pass.set_pipeline(&self.fixed.lay);
                pass.set_bind_group(0, &common, &[]);
                pass.set_bind_group(3, &laying, &[]);
                for (index, work, _) in plan.turns().filter(|(_, _, turn)| turn.way.laid) {
                    pass.draw(corners(work), index..index + 1);
                }
            }
            let chunk = CHUNK * CHUNK;
            for from in (0..u32::try_from(room).ok()?).step_by(chunk as usize) {
                light(&mut encoder, Some(from), [CHUNK; 2])?;
            }
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.fixed.resolve);
            pass.set_bind_group(0, &resolving, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&heads, 0, &answer, 0, 8);
        encoder.copy_buffer_to_buffer(&shadows.lists, 0, &answer, 8, 4);
        encoder.copy_buffer_to_buffer(&out, 0, &answer, COUNTS, length);
        device.queue.submit([encoder.finish()]);
        if !device.checked(watch).await {
            return None;
        }
        let first = band.start as usize * width as usize;
        let read = device.read(&answer, |bytes| {
            let (counts, bytes) = bytes.split_at_checked(COUNTS as usize)?;
            let [count, full, dims, _] = *bytemuck::cast_slice::<u8, u32>(counts) else { return None };
            if full != 0 {
                return None;
            }
            if u64::from(dims) > shadows.room {
                return state.dims.grow(dims, shadows.texels, device.most(DIM)).map(|()| Drawn::Dim);
            }
            if u64::from(count) > room {
                return state.layers.grow(count, samples, device.most(LAYER)).map(|()| Drawn::Crowded);
            }
            fill(canvas, first, samples as usize, bytes)?;
            Some(Drawn::Well)
        });
        read.await?
    }
}

/// A texture as a shader is given it.
fn view(view: &wgpu::TextureView) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::TextureView(view)
}

/// Begins a pass that draws into `colors`, each cleared to a value, and tests against `depth`, which is
/// kept as it is without `clear`.
fn begin<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    colors: &[(&wgpu::TextureView, wgpu::Color)],
    depth: &wgpu::TextureView,
    clear: Option<wgpu::LoadOp<f32>>,
) -> wgpu::RenderPass<'e> {
    let colors = colors.iter().map(|&(view, clear)| wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
    });
    let colors: Vec<_> = colors.map(Some).collect();
    let depth = wgpu::RenderPassDepthStencilAttachment {
        view: depth,
        depth_ops: clear.map(|load| wgpu::Operations { load, store: wgpu::StoreOp::Store }),
        stencil_ops: None,
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &colors,
        depth_stencil_attachment: Some(depth),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// The frame as the shaders read it.
fn frame(picture: &Picture, band: &Range<u32>, room: u64, dims_room: u64) -> Words {
    // The camera's space, whose Z goes ahead.
    let ahead = picture.view.inverse() * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
    let inverse = ahead.inverse();
    let (ahead, inverse) = if inverse.is_finite() { (ahead, inverse) } else { (Mat4::IDENTITY, Mat4::IDENTITY) };
    let rows = (band.end - band.start).max(1) as f32;
    let times = picture.height as f32 / rows;
    let mut words = Words::default();
    words.matrix(ahead).matrix(inverse);
    words.numbers([1.0, times, 0.0, 1.0 - times + 2.0 * band.start as f32 / rows]);
    words.vector(picture.eye).whole(u32::from(picture.perspective));
    words.vector(picture.view.inverse().transform_vector3(Vec3::NEG_Z)).whole(picture.lamps.len() as u32);
    words.vector(picture.background).whole(picture.samples);
    words.wholes([picture.width, picture.height, 0, band.start, picture.width, band.end - band.start]);
    words.wholes([room, dims_room].map(|room| u32::try_from(room).unwrap_or(u32::MAX)));
    words
}

/// Puts a band's samples into the picture, from the sample `first` on.
fn fill(canvas: &mut Canvas, first: usize, samples: usize, bytes: &[u8]) -> Option<()> {
    let words: &[u32] = bytemuck::cast_slice(bytes);
    let (colors, rest) = words.split_at_checked(4 * samples)?;
    let (depths, rest) = rest.split_at_checked(samples)?;
    let (objects, rest) = rest.split_at_checked(samples)?;
    let faces = rest.get(..samples)?;
    let end = first + samples;
    let Canvas { color, depth, object, face, .. } = canvas;
    let (color, depth, object, face) =
        (color.get_mut(first..end)?, depth.get_mut(first..end)?, object.get_mut(first..end)?, face.get_mut(first..end)?);
    let colors: &[[f32; 4]] = bytemuck::cast_slice(colors);
    parallel::rows(color, parallel::GRAIN, |row, part| {
        let from = row * parallel::GRAIN;
        if let Some(own) = colors.get(from..from + part.len()) {
            part.copy_from_slice(own);
        }
    });
    let depths: &[f32] = bytemuck::cast_slice(depths);
    for (depth, own) in depth.iter_mut().zip(depths) {
        *depth = if *own < 0.0 { f32::INFINITY } else { *own };
    }
    object.copy_from_slice(objects);
    face.copy_from_slice(faces);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::Crowd;

    #[test]
    fn a_crowded_picture_leaves_room_for_the_next() {
        let (mut crowd, most) = (Crowd::default(), 4_000_000);
        assert_eq!(crowd.room(1000, most), Crowd::LEAST);
        // Nearly all there can be room for: the next picture has room for all of it, and no more.
        assert_eq!(crowd.grow(3_900_000, 2_000_000, most), Some(()));
        assert_eq!(crowd.room(2_000_000, most), most);
        // A small one needs little, though it be as crowded.
        assert_eq!(crowd.room(1000, most), Crowd::LEAST);
        assert_eq!(crowd.grow(4_000_001, 2_000_000, most), None);
        assert_eq!(crowd.room(1000, most), Crowd::LEAST);
    }
}
