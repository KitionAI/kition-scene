//! Feed the display-referred camera frames straight to the SDK's video encoder.
//! Cues use absolute scene frames so an excerpt keeps exactly the same sync.
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

use kition_media_assembly::{self as media, Assembly, Format, Master, Mix, RawFrames, SampleOptions};
use serde_json::{Value, json};

use crate::SceneDocument;
use crate::params::{self, bad, schema as s};

const HZ: u32 = 48_000;
const MIB: u64 = 1 << 20;
const MAX_DURATION: u32 = 120;
const MAX_MOVIE: u64 = 160 * MIB;

pub(crate) fn audio_schema() -> Value {
    let cue = s::of(vec![
        ("wav", s::required(s::string("Base64 WAV recording, mono or stereo"))),
        ("frame", s::required(s::integer_quantity("Scene frame at which playback begins", "frame"))),
        ("gain", s::number("Linear amplitude, 0 to 8 (1)")),
    ]);
    json!({"type":"array","description":"Formats: mp4. Up to 128 WAV cues, mixed at 48 kHz in stereo.", "items":{"type":"object","properties":cue,"additionalProperties":false}})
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

fn soundtrack(args: &Value, start: i32, frames: u32, fps: u32) -> Result<Option<Mix>, String> {
    let Some(audio) = args.get("audio") else { return Ok(None) };
    let cues = audio.as_array().filter(|a| a.len() <= 128).ok_or_else(|| bad("audio must be an array of at most 128 WAV cues"))?;
    if cues.is_empty() {
        return Ok(None);
    }
    let samples = |f: i64| (f * i64::from(HZ) + i64::from(fps / 2)).div_euclid(i64::from(fps));
    let count = samples(i64::from(frames));
    let mut mix = vec![0f32; count as usize * 2];
    let mut remaining = 64 * MIB;
    let mut budget = i64::from(MAX_DURATION * HZ) * 4;
    for cue in cues {
        let frame =
            cue.get("frame").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok()).ok_or_else(|| bad("expected an integer cue frame"))?;
        let gain = params::number(cue, "gain")?.unwrap_or(1.);
        if !(0.0..=8.0).contains(&gain) {
            return Err(bad("cue gain must be between 0 and 8"));
        }
        let text = params::string(cue, "wav")?.ok_or_else(|| bad("a cue needs a base64 WAV"))?;
        remaining = remaining.checked_sub(text.len() as u64).ok_or_else(|| bad("encoded recordings exceed 64 MiB"))?;
        let wav = crate::commands::unbase64(text)?;
        if !wav.starts_with(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
            return Err(bad("expected a WAV recording"));
        }
        let offset = samples(i64::from(frame) - i64::from(start));
        if offset >= count {
            continue;
        }
        let limit = (count - offset).min(i64::from(HZ * MAX_DURATION));
        if limit + offset <= 0 {
            continue;
        }
        let opts =
            SampleOptions { format: Format::F32le, sample_rate: Some(HZ), channels: Some(2), count: Some(limit as usize), ..Default::default() };
        let mut bytes = Vec::new();
        let info = media::recording("cue.wav", wav.into(), opts, &mut bytes).map_err(bad)?;
        budget -= info.frames as i64;
        if budget < 0 {
            return Err(bad("too much audio to decode at once"));
        }
        let pcm = bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes);
        for (out, x) in mix.iter_mut().skip(offset.max(0) as usize * 2).zip(pcm.skip((-offset).max(0) as usize * 2)) {
            *out += x * gain;
        }
    }
    let mut wav = Vec::new();
    let bytes: Vec<_> = mix.into_iter().flat_map(f32::to_le_bytes).collect();
    media::master(bytes.as_slice(), &mut wav, Master { channels: 2, sample_rate: HZ, bits: Some(16), peak_dbtp: Some(-1.5), ..Default::default() })
        .map_err(bad)?;
    Ok(Some(Mix::Wav { wav: wav.into(), bitrate: None }))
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
    let workers = params::integer(args, "workers")?.unwrap_or(1);
    if !(1..=8).contains(&workers) || (cfg!(target_arch = "wasm32") && workers > 1) {
        return Err(bad("expected 1 to 8 native workers, 1 on the web"));
    }
    let mix = soundtrack(args, start, frames, fps)?;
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
