//! Fast camera renders drawn by a GPU. The software renderer still decides everything about a
//! picture (its meshes, surfaces and lights, and where shadow maps look) and hands it over as a
//! [`Picture`]; this crate works out its samples as that renderer would, and gives them back. What it
//! cannot draw that way it declines, and the software renderer draws it.
//!
//! A picture is drawn in steps. First the suns see the meshes, in shadow maps. With ambient occlusion
//! every pixel then finds how much of the sky it sees. Then each sample finds which triangle it sees. Then each kind of surface (one way that nodes are linked, with its images)
//! works out what it is where a sample sees it: what is hidden costs nothing. One shader lights all of
//! them. Light that comes back to corners is found by rays, and what they meet is worked out and lit like
//! the rest. See-through surfaces are listed for each sample, take the same two steps, and are laid over that
//! from the farthest to the nearest.

mod cast;
mod corners;
mod device;
mod meshes;
mod panes;
mod shaders;
mod words;

use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glam::{Mat4, Vec3};
use kition_scene_model::{AlphaMode, Scene, parallel};
use kition_scene_raster::draw::NONE;
use kition_scene_raster::shot::{MOST_EVENED, Met, Picture, Shot, Work};
use kition_scene_raster::{Canvas, MeshCache, RenderOptions};
use wgpu::{BufferUsages, TextureUsages};

use cast::{DIM, Shadows};
use corners::{ACROSS, Back, REACH, START, Trees, compute};
use device::{Device, Scratch};
use meshes::{Depths, Look, Shapes, Stops};
use panes::Panes;
use shaders::{COLOR, Corners, DEPTH, Fixed, IDS, KINDS, PACK, Part, Shaders, Written};
use words::Words;

/// The most samples drawn at once: a larger picture is drawn in bands.
const BAND: u64 = 1 << 22;

/// The words of a sample's result: its colour, distance, object and face.
const RESULT: u64 = 7;

/// The bytes of a see-through layer.
const LAYER: u64 = 40;

/// The most pixels of a band whose corners light comes back to.
const BAND_BACK: u64 = 1 << 20;

/// The surfaces of a list are worked out so many rows of it at a time.
const DOWN: u32 = 1024;

/// Whether a GPU draws a picture sooner than the software renderer on a processor with several cores. A few
/// lamps on some thousand triangles, whose materials have no nodes, take that no longer than they take a GPU,
/// and nobody waits for shaders.
pub fn is_heavy(picture: &Picture<'_>) -> bool {
    let triangles: usize = picture.works.iter().map(|work| work.mesh.triangles.len()).sum();
    triangles > 16_000 || picture.lamps.len() > 4 || picture.works.iter().any(|work| work.nodes.is_some())
}

/// The bytes before the samples in what is read back: how many layers and dimmed places there were.
const COUNTS: u64 = 16;

/// A GPU that draws camera renders.
#[derive(Debug)]
pub struct Gpu {
    device: Device,
    fixed: Fixed,
    /// Made for the first picture that needs them.
    corners: OnceLock<Corners>,
    shaders: Mutex<Shaders>,
    shapes: Shapes,
    state: Mutex<State>,
}

/// What is kept from picture to picture.
#[derive(Debug, Default)]
struct State {
    /// Of the see-through layers, and of the places of shadow maps that something dims.
    layers: Crowd,
    dims: Crowd,
    /// Of the places in a pixel that rays start from.
    starts: Crowd,
    /// The shadow maps of lamps.
    panes: Option<Panes>,
    /// What rays can meet.
    trees: Trees,
}

/// How many of something that nobody counts beforehand there are to a place: to a sample, or to a
/// texel of the shadow maps. That is what earlier pictures needed, of whatever size they were.
#[derive(Debug, Default)]
struct Crowd(f64);

impl Crowd {
    /// The fewest layers and dimmed places there is ever room for.
    const LEAST: u64 = 1 << 20;

    /// How many to have room for at so many places: no fewer than `least`, and never more than `most`.
    fn room(&self, places: u64, least: u64, most: u64) -> u64 {
        ((self.0 * places as f64) as u64).max(least).min(most)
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
            None => {
                Ok(Self { device, fixed, corners: OnceLock::new(), shaders: Mutex::default(), shapes: Shapes::default(), state: Mutex::default() })
            }
        }
    }

    /// What went wrong, if something did: it draws nothing from then on.
    pub fn fault(&self) -> Option<&str> {
        self.device.fault()
    }

    /// A camera render, as [`kition_scene_raster::render_camera_cached`] draws it, or with `hdr`
    /// [`kition_scene_raster::render_camera_passes`]. `None` when this GPU cannot draw it that way.
    /// Several threads may ask for pictures at once: the GPU draws one after another, and what the
    /// processor does for each goes on meanwhile.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render(&self, scene: &Scene, options: &RenderOptions, cache: &mut MeshCache, hdr: bool) -> Result<Option<Canvas>, String> {
        let shot = Shot::new(scene, options, hdr, cache)?;
        let canvas = shot.picture(cache).and_then(|picture| self.samples(&picture));
        Ok(canvas.map(|canvas| shot.finish(canvas)))
    }

    /// The samples of a picture. `None` when this GPU cannot draw it as the software renderer does.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn samples(&self, picture: &Picture<'_>) -> Option<Canvas> {
        let looks = device::wait(self.look(picture))?;
        let plan = device::wait(self.plan(looks, picture))?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        device::wait(self.draw(&mut state, &plan))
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
        let Some(looks) = self.look(&picture).await.filter(|_| go_on()) else { return Ok(None) };
        let mut state = self.state.get_mut().map(std::mem::take).unwrap_or_default();
        let canvas = match self.plan(looks, &picture).await {
            Some(plan) => self.draw(&mut state, &plan).await,
            None => None,
        };
        self.state = Mutex::new(state);
        Ok(canvas.map(|canvas| shot.finish(canvas)))
    }
}

/// One kind of surface: those that one shader works out from the same images.
struct Kind {
    paint: Arc<Written>,
    paints: Option<wgpu::RenderPipeline>,
    images: wgpu::BindGroup,
    /// Some sample may see it, it may lie over what one sees, and a ray may meet it.
    seen: bool,
    laid: bool,
    met: bool,
}

/// How much of some surfaces is there, by one shader and the same images.
struct Sheet {
    written: Arc<Written>,
    leaves: Option<wgpu::RenderPipeline>,
    stops: Option<wgpu::RenderPipeline>,
    images: wgpu::BindGroup,
}

/// What the surfaces of a picture look like: their kinds, the shaders they take, and for each work its own
/// look, the number of its kind and what it does.
struct Looks {
    wanted: Vec<(Arc<Written>, Part)>,
    depths: Depths,
    kinds: Vec<Kind>,
    sheets: Vec<Sheet>,
    works: Vec<(shaders::Look, u32, Turn)>,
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

    /// The works that are `shown`, in order: those with one mesh that do the same and come one after another
    /// are drawn at once.
    fn alike(&self, shown: impl Fn(&Work, &Turn) -> bool) -> Vec<(Range<u32>, &Work<'_>, &Turn)> {
        let mut all: Vec<(Range<u32>, &Work, &Turn)> = Vec::new();
        for (index, work, turn) in self.turns().filter(|(_, work, turn)| shown(work, turn)) {
            match all.last_mut() {
                Some((run, first, its)) if run.end == index && Arc::ptr_eq(first.mesh, work.mesh) && *its == turn => run.end += 1,
                _ => all.push((index..index + 1, work, turn)),
            }
        }
        all
    }

    /// What says how much of a work is there, where that is not its side alone.
    fn sheet(&self, turn: &Turn) -> Option<&Sheet> {
        self.sheets.get(turn.sheet?)
    }

    /// What rays can meet, where light comes back to corners.
    fn met(&self) -> Option<&[Met]> {
        self.picture.occlusion.as_ref()?.bounce.as_deref()
    }

    /// How many rows of samples to draw at a time, with `margin` more on either side of them where
    /// that is not all of the picture.
    fn rows(&self, limits: &wgpu::Limits, margin: u32) -> u32 {
        let (width, samples) = (self.picture.width, self.picture.samples.max(1));
        let samples_back = BAND_BACK * u64::from(samples * samples);
        let most = if margin > 0 { BAND.min(samples_back) } else { BAND };
        let rows = u32::try_from(most / u64::from(width)).unwrap_or(u32::MAX).min(limits.max_texture_dimension_2d);
        if rows >= self.picture.height {
            return self.picture.height;
        }
        rows.saturating_sub(2 * margin).max(samples) / samples * samples
    }

    /// Draws which triangle each sample sees, of the works that are `shown`.
    fn see(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        fixed: &Fixed,
        common: &wgpu::BindGroup,
        [ids, depth]: [&wgpu::TextureView; 2],
        shown: impl Fn(&Work, &Turn) -> bool,
    ) -> Option<()> {
        let none = wgpu::Color { r: f64::from(NONE), g: f64::from(NONE), b: 0.0, a: 0.0 };
        let mut pass = begin(encoder, "seen", &[(ids, none)], depth, Some(wgpu::LoadOp::Clear(0.0)));
        pass.set_bind_group(0, common, &[]);
        // What is see-through hides what is behind it in places only: it comes last.
        for last in [false, true] {
            let shown = |work: &Work, turn: &Turn| turn.way.laid == last && turn.way.hides != Hides::Never && shown(work, turn);
            for (alike, work, turn) in self.alike(shown) {
                match self.sheet(turn).filter(|_| turn.way.hides == Hides::Nodes) {
                    Some(sheet) => {
                        pass.set_pipeline(sheet.leaves.as_ref()?);
                        pass.set_bind_group(1, &sheet.images, &[]);
                    }
                    None if turn.way.hides == Hides::Whole => pass.set_pipeline(&fixed.whole),
                    None => pass.set_pipeline(&fixed.sided),
                }
                pass.draw(corners(work), alike);
            }
        }
        Some(())
    }
}

/// What points a step works out the surfaces of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Points {
    /// What the samples of a band see.
    Seen,
    /// A list of see-through layers, or of what rays met.
    Laid,
    Met,
}

/// Pictures that surfaces are worked out in, before they are lit.
struct Targets {
    size: [u32; 2],
    sorted: wgpu::TextureView,
    first: wgpu::TextureView,
    second: wgpu::TextureView,
}

impl Targets {
    /// For a picture of `size`, or as much of it as is worked out at a time.
    fn new(device: &Scratch, [width, rows]: [u32; 2]) -> Self {
        let target = |label, format| device.target(label, format, width, rows);
        Self { size: [width, rows], sorted: target("kinds", DEPTH), first: target("first", PACK), second: target("second", PACK) }
    }

    /// For a list of so many.
    fn listed(device: &Scratch, count: u64) -> Self {
        Self::new(device, [ACROSS, u32::try_from(count.div_ceil(u64::from(ACROSS))).unwrap_or(DOWN).min(DOWN)])
    }
}

/// What the steps of a band share.
struct Stage<'s> {
    gpu: &'s Gpu,
    device: &'s Scratch<'s>,
    plan: &'s Plan<'s>,
    shadows: &'s Shadows<'s>,
    common: wgpu::BindGroup,
    /// Its size, which triangle each sample sees, and the light that it sends.
    band: [u32; 2],
    ids: wgpu::TextureView,
    color: wgpu::TextureView,
}

impl Stage<'_> {
    /// Works out the surfaces of points, each kind by its own shader, and then runs `then` for all of them.
    /// Those of a list are as many as `count` at most.
    fn work_out(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        which: Points,
        list: &wgpu::Buffer,
        count: u64,
        targets: &Targets,
        then: &wgpu::ComputePipeline,
    ) -> Option<()> {
        let Self { gpu, device, plan, shadows, common, ids, color, .. } = self;
        let Targets { size, sorted, first, second } = targets;
        let mode = match which {
            Points::Seen => 0,
            Points::Laid => 1,
            Points::Met => 2,
        };
        let at_once = u64::from(size[0]) * u64::from(size[1]);
        for from in (0..if which == Points::Seen { 1 } else { count }).step_by(usize::try_from(at_once).ok()?) {
            let points = device.filled("points", BufferUsages::UNIFORM, &[&[mode, u32::try_from(from).ok()?, size[0], size[1]]])?;
            let listed = gpu.bound(&gpu.fixed.points, &[points.as_entire_binding(), view(ids), list.as_entire_binding()]);
            {
                let mut pass = begin(encoder, "kinds", &[], sorted, Some(wgpu::LoadOp::Clear(0.0)));
                pass.set_pipeline(&gpu.fixed.sorted);
                pass.set_bind_group(0, common, &[]);
                pass.set_bind_group(3, &listed, &[]);
                pass.draw(0..3, 0..1);
            }
            {
                let clear = wgpu::Color::TRANSPARENT;
                let mut pass = begin(encoder, "paint", &[(first, clear), (second, clear)], sorted, None);
                pass.set_bind_group(0, common, &[]);
                pass.set_bind_group(2, &shadows.lights, &[]);
                pass.set_bind_group(3, &listed, &[]);
                let wanted = |kind: &Kind| match which {
                    Points::Seen => kind.seen,
                    Points::Laid => kind.laid,
                    Points::Met => kind.met,
                };
                for (index, kind) in (0u32..).zip(&plan.kinds).filter(|(_, kind)| wanted(kind)) {
                    pass.set_pipeline(kind.paints.as_ref()?);
                    pass.set_bind_group(1, &kind.images, &[]);
                    pass.draw(0..3, index..index + 1);
                }
            }
            let shining = [points.as_entire_binding(), view(ids), view(first), view(second), view(color), list.as_entire_binding()];
            let shining = gpu.bound(&gpu.fixed.shining, &shining);
            compute(encoder, then, &[(0, common), (2, &shadows.lights), (3, &shining)], *size);
        }
        Some(())
    }
}

#[derive(Debug, PartialEq)]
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
    /// More rays start than the software renderer keeps.
    TooMany,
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
    // One that is clipped is there or it is not.
    numbers.push(if work.alpha_mode == AlphaMode::Clip { f32::from(u8::from(work.alpha >= work.alpha_cutoff)) } else { work.alpha });
    numbers.extend(work.emission.to_array());
    numbers.extend([work.transmission, work.through]);
    numbers
}

/// The corners to draw of a mesh.
fn corners(work: &Work) -> Range<u32> {
    0..u32::try_from(3 * work.mesh.triangles.len()).unwrap_or(0)
}

/// How often a picture is drawn again with more room.
const TRIES: usize = 4;

impl Gpu {
    /// How the surfaces of a picture look, with their shaders.
    async fn look(&self, picture: &Picture<'_>) -> Option<Looks> {
        let (width, height) = (picture.width, picture.height);
        if self.device.broken() || width == 0 || height == 0 || width > self.device.limits.max_texture_dimension_2d || picture.works.is_empty() {
            return None;
        }
        let watch = self.device.watch();
        let looks = {
            let mut shaders = self.shaders.lock().unwrap_or_else(PoisonError::into_inner);
            self.looks(&mut shaders, picture).map(|looks| self.with_shaders(&mut shaders, looks))
        };
        if self.device.checked(watch).await { looks } else { None }
    }

    /// The meshes of a picture and their surfaces, where the GPU reads them.
    async fn plan<'a>(&'a self, looks: Looks, picture: &'a Picture<'a>) -> Option<Plan<'a>> {
        let watch = self.device.watch();
        let plan = self.laid_out(looks, picture);
        if self.device.checked(watch).await { plan } else { None }
    }

    /// The samples of a picture.
    async fn draw(&self, state: &mut State, plan: &Plan<'_>) -> Option<Canvas> {
        let picture = plan.picture;
        let (width, height) = (picture.width, picture.height);
        let margin = if plan.met().is_some() { REACH * picture.samples.max(1) } else { 0 };
        let rows = plan.rows(&self.device.limits, margin);
        let mut canvas = Canvas::new(width, height, [0.0; 4]);
        let watch = self.device.watch();
        let open = self.look_around(plan)?;
        if !self.device.checked(watch).await {
            return None;
        }
        for _ in 0..TRIES {
            let watch = self.device.watch();
            let shadows = self.cast(state, plan, &open.view)?;
            if !self.device.checked(watch).await {
                return None;
            }
            let mut first = 0;
            let mut drawn = Drawn::Well;
            let mut tries = 0;
            // The places that rays started from, of whichever mesh.
            let mut started = 0;
            while first < height && drawn != Drawn::Dim && tries < TRIES {
                let end = (first + rows).min(height);
                let around = first.saturating_sub(margin)..(end + margin).min(height);
                drawn = self.band(state, plan, &shadows, &open.view, [&around, &(first..end)], &mut canvas, &mut started).await?;
                if drawn == Drawn::TooMany {
                    return None;
                }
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

    fn looks(&self, shaders: &mut Shaders, picture: &Picture) -> Option<Looks> {
        // The filter of a camera render's sun.
        if picture.lamps.iter().any(|lamp| !lamp.shadow.sheets.is_empty() && lamp.shadow.taps < 4) {
            return None;
        }
        let depths = Depths::of(picture)?;
        shaders.write(picture.works.iter().filter_map(|work| work.nodes.as_ref()));
        let written = picture.works.iter().map(|work| match &work.nodes {
            Some(nodes) => shaders.of(nodes),
            None => Some(shaders::Look::plain(plain(work))),
        });
        let written = written.collect::<Option<Vec<_>>>()?;
        let shadowed = picture.lamps.iter().any(|lamp| !lamp.shadow.sheets.is_empty());
        let mut wanted = Vec::new();
        let (mut kinds, mut sheets): (Vec<Kind>, Vec<Sheet>) = Default::default();
        let mut works = Vec::with_capacity(written.len());
        for (work, own) in picture.works.iter().zip(written) {
            let way = Way::of(work);
            let stops = if shadowed { Stops::of(work) } else { Stops::Nothing };
            let sheet = match &own.sheet {
                None => None,
                Some(written) => Some(match sheets.iter().position(|sheet| sheet.written.same(written)) {
                    Some(sheet) => sheet,
                    None => {
                        sheets.push(Sheet {
                            written: Arc::clone(written),
                            leaves: None,
                            stops: None,
                            images: shaders.images(&self.device, written)?,
                        });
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
                    let images = shaders.images(&self.device, &own.paint)?;
                    kinds.push(Kind { paint: Arc::clone(&own.paint), paints: None, images, seen: false, laid: false, met: false });
                    kinds.len() - 1
                }
            };
            if let Some(kind) = kinds.get_mut(kind) {
                kind.seen |= way.hides != Hides::Never;
                kind.laid |= way.laid;
                kind.met |= !work.see_through();
            }
            works.push((own, kind as u32, Turn { sheet, way, stops }));
        }
        if kinds.len() > KINDS {
            return None;
        }
        Some(Looks { wanted, depths, kinds, sheets, works })
    }

    fn with_shaders(&self, shaders: &mut Shaders, mut looks: Looks) -> Looks {
        shaders.compile(&self.device, &self.fixed, &looks.wanted);
        for kind in &mut looks.kinds {
            kind.paints = shaders.pipeline(&kind.paint, Part::Paints).cloned();
        }
        for sheet in &mut looks.sheets {
            [sheet.leaves, sheet.stops] = [Part::Leaves, Part::Stops].map(|part| shaders.pipeline(&sheet.written, part).cloned());
        }
        looks
    }

    fn laid_out<'a>(&'a self, looks: Looks, picture: &'a Picture<'a>) -> Option<Plan<'a>> {
        let Looks { depths, kinds, sheets, works, .. } = looks;
        let looks = works.iter().map(|(own, kind, _)| Look {
            numbers: &own.paint.numbers,
            sheet: own.sheet.as_ref().map_or(&[], |sheet| &sheet.numbers),
            follows_tangent: own.paint.follows_tangent || own.sheet.as_ref().is_some_and(|sheet| sheet.follows_tangent),
            kind: *kind,
        });
        let looks: Vec<_> = looks.collect();
        let (meshes, records, names) = meshes::lay_out(&picture.works, &looks, &depths, &self.shapes)?;
        let storage = BufferUsages::STORAGE;
        let device = Scratch::new(&self.device);
        let words = device.filled("words", storage, &meshes.all())?;
        let records = device.filled("records", storage, &[records.run()])?;
        let names = device.filled("names", storage, &[names.run()])?;
        let turns = works.into_iter().map(|(_, _, turn)| turn).collect();
        Some(Plan { _held: device, picture, depths, kinds, sheets, turns, words, records, names })
    }

    /// Resources in the order of a layout's bindings.
    fn bound(&self, layout: &wgpu::BindGroupLayout, resources: &[wgpu::BindingResource]) -> wgpu::BindGroup {
        let entries: Vec<_> = (0..).zip(resources).map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource: resource.clone() }).collect();
        self.device.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }

    /// Draws the rows `band` of a picture and keeps the rows `kept`; `None` when that failed.
    #[allow(clippy::too_many_arguments)]
    async fn band(
        &self,
        state: &mut State,
        plan: &Plan<'_>,
        shadows: &Shadows<'_>,
        open: &wgpu::TextureView,
        [band, kept]: [&Range<u32>; 2],
        canvas: &mut Canvas,
        started: &mut usize,
    ) -> Option<Drawn> {
        let (device, picture, depths) = (&Scratch::new(&self.device), plan.picture, &plan.depths);
        let (width, height) = (picture.width, band.end - band.start);
        let samples = u64::from(width) * u64::from(height);
        let laid = plan.turns.iter().any(|turn| turn.way.laid);
        let room = if laid { state.layers.room(samples, Crowd::LEAST, device.most(LAYER)) } else { 0 };
        let pixels = samples / u64::from(picture.samples.max(1).pow(2));
        // Most pixels show one mesh, and one side of it.
        let starts_room =
            plan.met().map_or(0, |_| state.starts.room(pixels, pixels + pixels / 4 + 1024, device.most(START.max(2 * corners::HIT)) - 1));
        let length = samples * RESULT * 4;
        if !device.holds(length) {
            return None;
        }
        let watch = device.watch();
        let frame = device.filled("frame", BufferUsages::UNIFORM, &[frame(picture, band, [room, 0, starts_room]).run()])?;
        let mut words = Words::default();
        words.wholes([width, height]).number(depths.near).whole(u32::from(picture.perspective)).vector(picture.background).number(depths.far);
        words.wholes([u32::from(starts_room > 0), 0, 0, 0]);
        let place = device.filled("band", BufferUsages::UNIFORM, &[words.run()])?;
        let heads = device.room("heads", BufferUsages::STORAGE | BufferUsages::COPY_SRC, 8 + 4 * samples);
        let layers = device.room("layers", BufferUsages::STORAGE, room * LAYER);
        let out = device.room("out", BufferUsages::STORAGE | BufferUsages::COPY_SRC, length);
        let answer = device.room("answer", BufferUsages::MAP_READ | BufferUsages::COPY_DST, COUNTS + length);
        let back = Back::new(device, starts_room, samples);

        let depth = device.target("depth", DEPTH, width, height);
        let drawn = device.targets("color", COLOR, width, height, 1, TextureUsages::STORAGE_BINDING);
        let common = [&frame, &plan.words, &plan.records, &shadows.sheets].map(wgpu::Buffer::as_entire_binding);
        let stage = Stage {
            gpu: self,
            device,
            plan,
            shadows,
            common: self.bound(&self.fixed.frame, &common),
            band: [width, height],
            ids: device.target("ids", IDS, width, height),
            color: drawn.create_view(&wgpu::TextureViewDescriptor::default()),
        };
        let Stage { common, ids, color, .. } = &stage;

        let mut encoder = device.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        plan.see(&mut encoder, &self.fixed, common, [ids, &depth], |_, _| true)?;
        if let Some(met) = plan.met() {
            back.find(&stage, &mut encoder, &mut state.trees, met, open)?;
        }
        stage.work_out(&mut encoder, Points::Seen, &layers, 0, &Targets::new(device, [width, height]), &self.fixed.shine)?;
        if laid {
            let laying = self.bound(&self.fixed.laying, &[view(&depth), heads.as_entire_binding(), layers.as_entire_binding()]);
            {
                let mut pass = begin(&mut encoder, "layers", &[], &depth, None);
                pass.set_pipeline(&self.fixed.lay);
                pass.set_bind_group(0, common, &[]);
                pass.set_bind_group(3, &laying, &[]);
                for (alike, work, _) in plan.alike(|_, turn| turn.way.laid) {
                    pass.draw(corners(work), alike);
                }
            }
            stage.work_out(&mut encoder, Points::Laid, &layers, room, &Targets::listed(device, room), &self.fixed.shine)?;
        }
        let [place, heads_all, layers_all, out_all, names, words, partners, starts] =
            [&place, &heads, &layers, &out, &plan.names, &plan.words, &back.partners, &back.starts].map(wgpu::Buffer::as_entire_binding);
        let resolving = [place, view(color), view(ids), view(&depth), heads_all, layers_all, out_all, names, words, partners, starts];
        compute(&mut encoder, &self.fixed.resolve, &[(0, &self.bound(&self.fixed.resolving, &resolving))], [width, height]);
        encoder.copy_buffer_to_buffer(&heads, 0, &answer, 0, 8);
        encoder.copy_buffer_to_buffer(&shadows.lists, 0, &answer, 8, 4);
        encoder.copy_buffer_to_buffer(&back.starts, 0, &answer, 12, 4);
        encoder.copy_buffer_to_buffer(&out, 0, &answer, COUNTS, length);
        device.queue.submit([encoder.finish()]);
        if !device.checked(watch).await {
            return None;
        }
        let read = device.read(&answer, |bytes| {
            let (counts, bytes) = bytes.split_at_checked(COUNTS as usize)?;
            let [count, full, dims, starts] = *bytemuck::cast_slice::<u8, u32>(counts) else { return None };
            if full != 0 {
                return None;
            }
            if u64::from(dims) > shadows.room {
                return state.dims.grow(dims, shadows.texels, device.most(DIM)).map(|()| Drawn::Dim);
            }
            if u64::from(count) > room {
                return state.layers.grow(count, samples, device.most(LAYER)).map(|()| Drawn::Crowded);
            }
            if u64::from(starts) > starts_room {
                return state.starts.grow(starts, pixels, device.most(START.max(2 * corners::HIT)) - 1).map(|()| Drawn::Crowded);
            }
            // The software renderer shows no such light on a mesh where it would be more than this.
            *started += starts as usize;
            if u64::from(picture.height) * pixels / u64::from(height) > MOST_EVENED as u64 && *started > MOST_EVENED {
                return Some(Drawn::TooMany);
            }
            fill(canvas, width as usize, [band, kept], bytes)?;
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
fn frame(picture: &Picture, band: &Range<u32>, rooms: [u64; 3]) -> Words {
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
    words.wholes(rooms.map(|room| u32::try_from(room).unwrap_or(u32::MAX))).whole(u32::from(picture.occlusion.is_some()));
    words.number(picture.occlusion.as_ref().map_or(0.0, |occlusion| occlusion.distance)).whole(0);
    words
}

/// Puts the rows `kept` of a band's samples into the picture.
fn fill(canvas: &mut Canvas, width: usize, [band, kept]: [&Range<u32>; 2], bytes: &[u8]) -> Option<()> {
    let words: &[u32] = bytemuck::cast_slice(bytes);
    let all = width * (band.end - band.start) as usize;
    let own = width * (kept.start - band.start) as usize..width * (kept.end - band.start) as usize;
    // One value for each sample of the band after another: four for its colour, then its distance and so on.
    let part = |from: usize| words.get(from * all..)?.get(own.clone());
    let colors = words.get(4 * own.start..4 * own.end)?;
    let (depths, objects, faces) = (part(4)?, part(5)?, part(6)?);
    let (first, end) = (width * kept.start as usize, width * kept.end as usize);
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
        assert_eq!(crowd.room(1000, Crowd::LEAST, most), Crowd::LEAST);
        // Nearly all there can be room for: the next picture has room for all of it, and no more.
        assert_eq!(crowd.grow(3_900_000, 2_000_000, most), Some(()));
        assert_eq!(crowd.room(2_000_000, Crowd::LEAST, most), most);
        // A small one needs little, though it be as crowded.
        assert_eq!(crowd.room(1000, Crowd::LEAST, most), Crowd::LEAST);
        assert_eq!(crowd.grow(4_000_001, 2_000_000, most), None);
        assert_eq!(crowd.room(1000, Crowd::LEAST, most), Crowd::LEAST);
    }
}
