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

/// The render workers of a movie whose caller names none: one a processor core, up to
/// [`MAX_WORKERS`]; one on the web. The movie is the same bytes however many draw it.
fn default_workers() -> u32 {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |cores| u32::try_from(cores.get()).unwrap_or(MAX_WORKERS).min(MAX_WORKERS))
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
struct Movie(Cursor<Vec<u8>>);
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

pub(crate) fn render(doc: &SceneDocument, args: &Value, start: i32, frames: u32, samples: u32, scale: f32, size: [u32; 2]) -> Result<Value, String> {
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
    let workers = params::integer(args, "workers")?.unwrap_or_else(default_workers);
    if !(1..=MAX_WORKERS).contains(&workers) || (cfg!(target_arch = "wasm32") && workers > 1) {
        return Err(bad("expected 1 to 8 native workers, 1 on the web"));
    }
    let mix = Soundtrack::from_frames(frames, fps, start, args).and_then(Soundtrack::finish).map_err(bad)?;
    let mut frame = i64::from(start);
    let raw = RawFrames { size, fps, count: frames, quality: quality as u8, rgba: true };
    let mut dest = if workers == 1 {
        encode(raw, || {
            let rgba = picture(doc, frame, scale, samples)?;
            frame += 1;
            Ok(rgba)
        })?
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            parallel(doc, raw, frame, scale, samples, workers)?
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(bad("parallel rendering requires a native host"));
        }
    };
    if mix.is_some() {
        let video = std::mem::take(&mut dest).0.into_inner();
        media::assemble(vec![video], &mut dest, Assembly { mix, ..Default::default() }).map_err(|e| format!("failed: {e}"))?;
    }
    Ok(
        json!({"frames":frames,"fps":fps,"width":width,"height":height,"mime":"video/mp4","extension":"mp4","base64":crate::commands::base64(dest.0.get_ref())}),
    )
}
