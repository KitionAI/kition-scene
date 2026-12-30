//! Feed the display-referred camera frames straight to the SDK's video encoder.
//! Cues use absolute scene frames so an excerpt keeps exactly the same sync.
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

use kition_media_assembly::{self as media, Assembly, RawFrames, Soundtrack};
use serde_json::{Value, json};

use crate::SceneDocument;
use crate::params::{self, bad, schema as s};

const MIB: u64 = 1 << 20;
const MAX_DURATION: u32 = 120;
/// The most frames a movie has, at the highest frame rate.
pub(crate) const MAX_FRAMES: u32 = MAX_DURATION * 240;
const MAX_MOVIE: u64 = 160 * MIB;
const MAX_WORKERS: u32 = 8;

/// As many keep a GPU busy that draws their pictures one after another. More of them only take memory.
#[cfg(not(target_arch = "wasm32"))]
const GPU_WORKERS: u32 = 4;

/// The render workers of a movie whose caller names none: one a processor core, up to
/// [`MAX_WORKERS`], or up to [`GPU_WORKERS`] where a GPU draws its first frame; one on the web.
#[cfg(not(target_arch = "wasm32"))]
fn default_workers(doc: &SceneDocument, order: &Order) -> Result<u32, String> {
    let scene = doc.render_scene_at(Some(order.start as f32), order.scale, None)?;
    let options = kition_scene_raster::RenderOptions { samples: order.samples, ..Default::default() };
    let gpu = crate::machine_gpu::draws(&scene, &options, &mut doc.meshes.borrow_mut(), false)?;
    let most = if gpu { GPU_WORKERS } else { MAX_WORKERS };
    Ok(std::thread::available_parallelism().map_or(1, |cores| u32::try_from(cores.get()).unwrap_or(most).min(most)))
}

#[cfg(target_arch = "wasm32")]
fn default_workers(_: &SceneDocument, _: &Order) -> Result<u32, String> {
    Ok(1)
}

pub(crate) fn audio_schema() -> Value {
    let cue = s::of(vec![
        ("wav", s::string("Base64 WAV recording, instead of data and name")),
        ("data", s::string("Base64 recording, mono or stereo")),
        ("name", s::string("Filename with extension for data, no path")),
        ("offset", s::quantity("Skip this much of the source (0)", "s")),
        ("duration", s::quantity("Limit playback to this interval", "s")),
        ("fadeIn", s::quantity("Fade in at the cue start (0)", "s")),
        ("fadeOut", s::quantity("Fade out at the cue end (0)", "s")),
        ("loop", s::boolean("Repeat the recording (false)")),
        ("frame", s::required(s::integer_quantity("Scene frame at which playback begins", "frame"))),
        ("gain", s::number("Linear amplitude, 0 to 8 (1)")),
    ]);
    json!({"type":"array","description":"Formats: mp4. Up to 128 sound cues, mixed at 48 kHz in stereo.", "items":{"type":"object","properties":cue,"additionalProperties":false}})
}

struct Frames<F> {
    next: F,
    pixels: Cursor<Vec<u8>>,
    left: u32,
}

impl<F: FnMut() -> io::Result<Vec<u8>>> Read for Frames<F> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if dst.is_empty() {
            return Ok(0);
        }
        if self.pixels.position() == self.pixels.get_ref().len() as u64 {
            if self.left == 0 {
                return Ok(0);
            }
            self.pixels = Cursor::new((self.next)()?);
            self.left -= 1;
        }
        self.pixels.read(dst)
    }
}

/// A movie to make, once everything it was asked with is checked.
pub(crate) struct Order {
    raw: RawFrames,
    start: i64,
    samples: u32,
    scale: f32,
    /// Lays the sound under the pictures.
    sound: Box<dyn FnOnce(Movie) -> Result<Movie, String>>,
}

fn encode(raw: RawFrames, next: impl FnMut() -> io::Result<Vec<u8>>) -> Result<Movie, String> {
    let source = Frames { left: raw.count, next, pixels: Cursor::default() };
    let mut dest = Movie::default();
    media::encode_frames(source, &mut dest, raw).map_err(|e| format!("failed: {e}"))?;
    Ok(dest)
}

fn picture(doc: &SceneDocument, frame: i64, scale: f32, samples: u32) -> io::Result<Vec<u8>> {
    let scene = doc.render_scene_at(Some(frame as f32), scale, None).map_err(io::Error::other)?;
    crate::commands_compositor::camera_rgba(doc, &scene, samples).map_err(io::Error::other)
}

#[cfg(not(target_arch = "wasm32"))]
fn parallel(doc: &SceneDocument, raw: RawFrames, start: i64, scale: f32, samples: u32, workers: u32) -> Result<Movie, String> {
    use kition_kit::KitDocument;
    use std::{sync::mpsc, thread};
    // Each worker has its own document and mesh cache. A rendezvous per worker bounds
    // memory and gives the encoder the original frame order even when a render stalls.
    let package = doc.save_package()?;
    let count = raw.count;
    thread::scope(|scope| {
        let mut receivers = Vec::new();
        let mut handles = Vec::new();
        for i in 0..workers.min(count) {
            let (tx, rx) = mpsc::sync_channel(0);
            let bytes = &package;
            let worker = thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let scene = match SceneDocument::open("animation.kscene", bytes) {
                        Ok(value) => value,
                        Err(err) => {
                            let _ = tx.send(Err(io::Error::other(err)));
                            return;
                        }
                    };
                    for n in (i..count).step_by(workers as usize) {
                        if tx.send(picture(&scene, start + i64::from(n), scale, samples)).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| format!("failed: {e}"))?;
            handles.push(worker);
            receivers.push(rx);
        }
        let mut order = receivers.iter().cycle();
        let result = encode(raw, || {
            let rx = order.next().ok_or_else(|| io::Error::other("no render workers"))?;
            rx.recv().map_err(io::Error::other)?
        });
        drop(receivers);
        for h in handles {
            h.join().map_err(|_| "failed: camera worker stopped")?;
        }
        result
    })
}

// Bound the compressed result too. The muxer seeks back to patch its headers.
#[derive(Default)]
pub(crate) struct Movie(Cursor<Vec<u8>>);
impl Write for Movie {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.0.position().saturating_add(b.len() as u64) > MAX_MOVIE {
            return Err(io::Error::other("movie exceeds 160 MiB"));
        }
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Read for Movie {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl Seek for Movie {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

/// A movie of `frames` frames from `start` on, `size` pixels large, as `args` ask for it.
pub(crate) fn order(doc: &SceneDocument, args: &Value, start: i32, frames: u32, samples: u32, scale: f32, size: [u32; 2]) -> Result<Order, String> {
    let rate = doc.scene.animation.timeline.fps;
    if !(1.0..=240.0).contains(&rate) || rate.fract() != 0.0 {
        return Err(bad("MP4 needs a whole frame rate from 1 to 240"));
    }
    let fps = rate as u32;
    let quality = params::integer(args, "quality")?.unwrap_or(18);
    if quality > 51 {
        return Err(bad("quality must be between 0 and 51"));
    }
    let [width, height] = size;
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(bad("MP4 needs even dimensions"));
    }
    let pixels = u64::from(width) * u64::from(height) * u64::from(samples * samples);
    if frames > MAX_DURATION * fps || pixels > 16_777_216 || pixels.saturating_mul(u64::from(frames)) > 2_500_000_000 {
        return Err(bad("movie too long or large, use a shorter range or smaller scale"));
    }
    let mix = Soundtrack::from_frames(frames, fps, start, args).and_then(Soundtrack::finish).map_err(bad)?;
    let sound = Box::new(|pictures: Movie| {
        if mix.is_none() {
            return Ok(pictures);
        }
        let mut dest = Movie::default();
        media::assemble(vec![pictures.0.into_inner()], &mut dest, Assembly { mix, ..Default::default() }).map_err(|e| format!("failed: {e}"))?;
        Ok(dest)
    });
    let raw = RawFrames { size, fps, count: frames, quality: quality as u8, rgba: true };
    Ok(Order { raw, start: i64::from(start), samples, scale, sound })
}

pub(crate) fn render(doc: &SceneDocument, args: &Value, order: Order) -> Result<Value, String> {
    let workers = match params::integer(args, "workers")? {
        Some(workers) => workers,
        None => default_workers(doc, &order)?,
    };
    let Order { raw, start, samples, scale, sound } = order;
    let RawFrames { size: [width, height], fps, count: frames, .. } = raw;
    if !(1..=MAX_WORKERS).contains(&workers) || (cfg!(target_arch = "wasm32") && workers > 1) {
        return Err(bad("expected 1 to 8 native workers, 1 on the web"));
    }
    let pictures = if workers == 1 {
        let mut frame = start;
        encode(raw, || {
            let rgba = picture(doc, frame, scale, samples)?;
            frame += 1;
            Ok(rgba)
        })?
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            parallel(doc, raw, start, scale, samples, workers)?
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(bad("parallel rendering requires a native host"));
        }
    };
    let dest = sound(pictures)?;
    Ok(
        json!({"frames":frames,"fps":fps,"width":width,"height":height,"mime":"video/mp4","extension":"mp4","base64":crate::commands::base64(dest.0.get_ref())}),
    )
}

/// A movie that the page makes while its engine goes on answering.
#[cfg(target_arch = "wasm32")]
pub(crate) mod page {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use kition_kit::KitDocument;
    use kition_media_assembly::MovieWriter;
    use kition_scene_raster::RenderOptions;
    use serde_json::{Value, json};

    use super::{Movie, Order};
    use crate::SceneDocument;

    /// A document's movie being made, or its last one until the editor takes it. It is given up once
    /// another takes its place or the document is closed.
    #[derive(Default)]
    pub(crate) struct Movies(RefCell<Held>);

    #[derive(Default)]
    struct Held(Rc<Making>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.give_up();
        }
    }

    #[derive(Default)]
    struct Making {
        /// Tells it from the movies before it.
        number: u32,
        drawn: Cell<u32>,
        frames: u32,
        given_up: Cell<bool>,
        made: Cell<Option<Result<Vec<u8>, String>>>,
    }

    impl Making {
        /// Nobody wants it: no more frames are drawn, and its file is not kept.
        fn give_up(&self) {
            self.given_up.set(true);
            self.made.take();
        }

        /// Whether it is still wanted.
        fn goes_on(&self) -> Result<(), String> {
            if self.given_up.get() { Err("cancelled".into()) } else { Ok(()) }
        }
    }

    impl SceneDocument {
        /// Makes the movie that `file.export` writes with these parameters, frame by frame, of the
        /// document as it is now, and answers its number. One of this document under way is given up.
        pub(crate) fn movie_start(&self, params: &Value) -> Result<u32, String> {
            let order = crate::commands::movie_order(self, params)?;
            // The movie has a document of its own, as a worker of the headless engine has.
            let doc = Self::open("animation.kscene", &self.save_package()?)?;
            let number = crate::gpu::numbered();
            let making = Rc::new(Making { number, frames: order.raw.count, ..Making::default() });
            self.movies.0.replace(Held(Rc::clone(&making)));
            wasm_bindgen_futures::spawn_local(async move {
                let made = make(&doc, order, &making).await;
                if making.goes_on().is_ok() {
                    making.made.set(Some(made));
                }
            });
            Ok(number)
        }

        /// How many of the frames of its last movie are drawn.
        pub(crate) fn movie_progress(&self) -> Value {
            let making = &self.movies.0.borrow().0;
            json!({ "drawn": making.drawn.get(), "frames": making.frames })
        }

        /// The file of a movie, once it is made; a later one took the place of one given up.
        pub(crate) fn movie_file(&self, number: u32) -> Option<Result<Vec<u8>, String>> {
            let making = &self.movies.0.borrow().0;
            if making.number == number && making.goes_on().is_ok() { making.made.take() } else { Some(Err("cancelled".into())) }
        }

        /// Gives up a movie, whether it is being made or made.
        pub(crate) fn movie_give_up(&self, number: u32) {
            let making = &self.movies.0.borrow().0;
            if making.number == number {
                making.give_up();
            }
        }
    }

    async fn make(doc: &SceneDocument, order: Order, making: &Making) -> Result<Vec<u8>, String> {
        let Order { raw, start, samples, scale, sound } = order;
        let failed = |error| format!("failed: {error}");
        let options = RenderOptions { samples, ..RenderOptions::default() };
        let mut pictures = Movie::default();
        let mut writer = MovieWriter::new(&mut pictures, &raw, None).map_err(failed)?;
        for frame in 0..raw.count {
            // Between two frames the worker answers the page.
            crate::gpu::pause(0).await;
            making.goes_on()?;
            let scene = doc.render_scene_at(Some((start + i64::from(frame)) as f32), scale, None)?;
            let pixels = match crate::gpu::canvas(&scene, &options, &doc.meshes, || true).await? {
                Some(canvas) => crate::commands_compositor::developed(&scene, &canvas)?,
                None => crate::commands_compositor::camera_rgba(doc, &scene, samples)?,
            };
            writer.push(&pixels).map_err(failed)?;
            making.drawn.set(frame + 1);
        }
        making.goes_on()?;
        writer.finish().map_err(failed)?;
        Ok(sound(pictures)?.0.into_inner())
    }
}
