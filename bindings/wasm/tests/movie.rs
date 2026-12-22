//! The same animation and cue, exported as a whole and as a short pick-up.
use base64::prelude::*;
use kition_kit::KitDocument;
use kition_media_assembly::{Format, Master, SampleOptions, master, samples};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn scene() -> Result<SceneDocument, String> {
    let mut doc = SceneDocument::create("demo.kscene", 96, 64)?;
    for (cmd, args) in [
        ("render.set", json!({"width":96,"height":64})),
        ("frame.range", json!({"start":7,"end":12,"fps":24})),
        ("select.objects", json!({"objects":"Cube"})),
        ("animation.insertKey", json!({"frame":7})),
        ("object.transform", json!({"location":[0,0,30]})),
        ("animation.insertKey", json!({"frame":12})),
    ] {
        doc.execute(cmd, args)?;
    }
    SceneDocument::open("demo.kscene", &doc.save_package()?)
}

fn cue() -> Result<Value, kition_media_assembly::Error> {
    let tone: Vec<u8> = (0..8000).flat_map(|i| ((i as f32 * 0.1).sin() * 0.35).to_le_bytes()).collect();
    let mut wav = Vec::new();
    master(tone.as_slice(), &mut wav, Master { channels: 1, sample_rate: 48000, bits: Some(16), ..Default::default() })?;
    Ok(json!({"frame":10,"wav":BASE64_STANDARD.encode(wav),"gain":0.7}))
}

#[test]
fn camera_and_sound() {
    let mut doc = scene().unwrap();
    doc.execute("frame.set", json!({"frame":9})).unwrap();
    let result = doc.execute("render.animation", json!({"format":"mp4","audio":[cue().unwrap()]})).unwrap();
    assert_eq!(result["mime"], "video/mp4");
    assert_eq!(result["frames"], 6);
    assert_eq!(doc.inspect().unwrap()["animation"]["frame"], 9);
    let mp4 = BASE64_STANDARD.decode(result["base64"].as_str().unwrap()).unwrap();
    let mut pixels = Vec::new();
    let v = samples(&mp4, SampleOptions { format: Format::Rgba, ..Default::default() }, &mut pixels).unwrap();
    assert_eq!((v.frames, v.track_count, v.duration, v.size), (6, 2, 0.25, Some([96, 64])));
    let n = 96 * 64 * 4;
    assert_eq!(pixels.len(), 6 * n);
    assert_ne!(&pixels[..n], &pixels[5 * n..]);
    let mut bytes = Vec::new();
    let audio = SampleOptions { format: Format::F32le, ..Default::default() };
    let a = samples(&mp4, audio, &mut bytes).unwrap();
    assert_eq!((a.frames, a.channels, a.sample_rate), (12000, Some(2), Some(48000)));
    let level = |data: &[u8]| data.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).map(f32::abs).fold(0f32, f32::max);
    assert!(level(&bytes[..4000 * 8]) < 0.01);
    assert!(level(&bytes[7000 * 8..]) > 0.05);
    let excerpt = doc.execute("render.animation", json!({"format":"mp4","audio":[cue().unwrap()],"scale":0.5,"start":11})).unwrap();
    let mp4 = BASE64_STANDARD.decode(excerpt["base64"].as_str().unwrap()).unwrap();
    let v = samples(&mp4, SampleOptions::default(), std::io::sink()).unwrap();
    assert_eq!((v.frames, v.size), (2, Some([48, 32])));
    bytes.clear();
    samples(&mp4, SampleOptions { format: Format::F32le, ..Default::default() }, &mut bytes).unwrap();
    assert!(level(&bytes[..2000 * 8]) > 0.05);
}

#[test]
fn format_and_limits() {
    let mut doc = scene().unwrap();
    let silent = doc.execute("render.animation", json!({"format":"mp4"})).unwrap();
    let bytes = BASE64_STANDARD.decode(silent["base64"].as_str().unwrap()).unwrap();
    assert_eq!(samples(&bytes, SampleOptions::default(), std::io::sink()).unwrap().track_count, 1);
    for args in [
        json!({"format":"mp4","quality":52}),
        json!({"format":"mp4","audio":[{"wav":"AQID","frame":9}]}),
        json!({"format":"mp4","step":2}),
        json!({"format":"mp4","scale":0.3}),
        json!({"format":"mp4","end":1000000}),
        json!({"format":"zip","start":-1000000,"end":1000000}),
        json!({"format":"mp4","audio":[{"frame":9,"wav":"AQID","gain":-1}]}),
        json!({"format":"zip","audio":[cue().unwrap()]}),
        json!({"format":"unknown"}),
    ] {
        assert!(doc.execute("render.animation", args).unwrap_err().starts_with("invalid-params:"));
    }
}

#[test]
fn native_workers_preserve_frame_order() {
    let mut doc = scene().unwrap();
    let mut render = |workers| doc.execute("render.animation", json!({"format":"mp4","workers":workers})).unwrap();
    let serial = render(1);
    let parallel = render(3);
    assert_eq!(serial["base64"], parallel["base64"]);
}

/// A call that names no workers renders on several (one a processor core) and makes the same movie.
#[test]
fn a_movie_without_workers_is_the_same_movie() {
    let mut doc = scene().unwrap();
    let one = doc.execute("render.animation", json!({"format":"mp4","workers":1})).unwrap();
    let unnamed = doc.execute("render.animation", json!({"format":"mp4"})).unwrap();
    assert_eq!(one["base64"], unnamed["base64"]);
}

#[test]
fn movie_export_uses_the_same_camera_and_sound() {
    let mut doc = scene().unwrap();
    let args = json!({"format":"mp4","start":8,"end":11,"audio":[cue().unwrap()],"scale":0.5});
    let direct = doc.execute("render.animation", args.clone()).unwrap();
    let export = doc.execute("file.export", args).unwrap();
    assert_eq!(export["frames"], 4);
    assert_eq!(export["base64"], direct["base64"]);
    for wrong in [
        json!({"format":"mp4","frame":2}),
        json!({"format":"mp4","engine":"trace"}),
        json!({"format":"mp4","start":1.5}),
        json!({"format":"mp4","end":4,"start":5}),
        json!({"format":"mp4","samples":0}),
        json!({"format":"mp4","audio":[{"wav":"AQID","frame":8}]}),
        json!({"format":"png","audio":[cue().unwrap()]}),
        json!({"format":"glb","quality":4}),
    ] {
        assert!(doc.execute("file.export", wrong).is_err());
    }
}

#[test]
fn recording_excerpt_keeps_the_sound_of_a_looping_movie() {
    let mut doc = scene().unwrap();
    let clip = doc.execute("file.export", json!({"format":"mp4","start":10,"end":11,"audio":[cue().unwrap()]})).unwrap();
    let sound = json!({"name":"take.mp4","data":clip["base64"],"frame":6,"loop":true,"duration":0.2,"fadeIn":0.04,"fadeOut":0.02,"offset":0.005});
    let export = doc.execute("file.export", json!({"format":"mp4","start":8,"end":12,"audio":[sound]})).unwrap();
    let bytes = BASE64_STANDARD.decode(export["base64"].as_str().unwrap()).unwrap();
    let mut pcm = Vec::new();
    let info = samples(&bytes, SampleOptions { format: Format::F32le, ..Default::default() }, &mut pcm).unwrap();
    assert_eq!((info.frames, info.channels, info.sample_rate), (10000, Some(2), Some(48000)));
    let level = |bytes: &[u8]| bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).map(f32::abs).fold(0f32, f32::max);
    assert!(level(&pcm[..2000 * 8]) > 0.05);
    assert!(level(&pcm[8000 * 8..]) < 0.01);
    for field in ["wav", "at", "path"] {
        let mut bad = sound.clone();
        bad[field] = json!("x");
        assert!(doc.execute("file.export", json!({"format":"mp4","audio":[bad]})).is_err());
    }
}
