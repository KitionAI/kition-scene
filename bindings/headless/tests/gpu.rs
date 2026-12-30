//! `scene_export` of pictures and movies that the machine's GPU draws for the `kition-scene` executable, as
//! the engine draws them by itself, in the kits' sandbox too. Where there is no GPU the engine draws both.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use std::path::Path;

use common::{FILE, kit};
use kition_kit::KitDocument;
use kition_kits::KitManager;
use kition_kits::tools::{self, CallOptions};
use kition_scene_kit::SceneDocument;
use kition_scene_model::pixels::decode_rgba8;
use kition_scene_model::{Image, ImageFormat};
use serde_json::{Value, json};

/// Twelve balls over a floor, which move until frame 6: too much for the GPU to leave it to the engine.
fn balls() -> SceneDocument {
    let mut doc = SceneDocument::create(FILE, 320, 180).unwrap();
    doc.execute("render.set", json!({ "width": 480, "height": 270 })).unwrap();
    doc.execute("mesh.add", json!({ "shape": "plane", "size": 30, "name": "Floor", "location": [0, 0, -1] })).unwrap();
    for at in 0..12 {
        let place = |up: f64| json!([1.6 * f64::from(at % 4) - 2.4, 1.6 * f64::from(at / 4) - 1.6, up]);
        let ball = json!({ "shape": "uvSphere", "segments": 48, "rings": 24, "radius": 0.7, "name": format!("Ball {at}"), "location": place(0.0) });
        doc.execute("mesh.add", ball).unwrap();
        let ball = common::typed(doc.scene().objects.last().unwrap().id.into());
        for (frame, up) in [(1, 0.0), (6, 0.2 * f64::from(at))] {
            doc.execute("animation.setKey", json!({ "id": ball, "property": "location", "frame": frame, "value": place(up) })).unwrap();
        }
    }
    doc
}

fn pixels(png: Vec<u8>) -> Vec<u8> {
    let image = Image { hash: String::new(), name: String::new(), format: ImageFormat::Png, bytes: png.into() };
    decode_rgba8(&image).unwrap().2
}

async fn export(kits: &KitManager, folder: &Path, to: &str, options: Value) -> Vec<u8> {
    let input = json!({ "path": FILE, "to": to, "options": options });
    tools::call_as(kits, "scene_export", &input, CallOptions::default(), "agent-me").await.unwrap().unwrap();
    std::fs::read(folder.join(to)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_are_drawn_by_the_gpu_as_the_engine_draws_them() {
    let doc = balls();
    let folder = std::env::temp_dir().join(format!("kition-scene-gpu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let folder = std::fs::canonicalize(folder).unwrap();
    std::fs::write(folder.join(FILE), doc.save_package().unwrap()).unwrap();
    // This process has not asked for the GPU.
    let own = pixels(doc.render_png(2).unwrap());
    let far = |png: Vec<u8>, name: &str| {
        let drawn = pixels(png);
        assert_eq!(drawn.len(), own.len(), "{name}");
        let steps = drawn.chunks(4).zip(own.chunks(4)).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0));
        let steps: Vec<u8> = steps.collect();
        let more = steps.iter().filter(|step| **step > 1).count();
        assert!(1000 * more <= steps.len(), "{name}: {more} of {} pixels are more than a step off", steps.len());
        steps.iter().filter(|step| **step > 0).count()
    };

    let kits = |sandboxed: bool| {
        let program = std::path::PathBuf::from(env!("CARGO_BIN_EXE_kition-scene"));
        let kits = KitManager::new(Some(folder.clone()), vec![(kit(), Some(program))]);
        if sandboxed { kits.with_sandbox() } else { kits }
    };
    let free = kits(false);
    let apart = far(export(&free, &folder, "Balls.png", json!({})).await, "a picture");
    match kition_scene_gpu::Gpu::open() {
        // It rounds a little differently here and there: the same picture is the engine's.
        Ok(_) => assert!(apart > 0, "the engine drew the picture, not the GPU"),
        Err(why) => assert_eq!(apart, 0, "there is no GPU: {why}"),
    }
    let one = export(&free, &folder, "One.mp4", json!({ "start": 1, "end": 6, "workers": 1 })).await;
    let many = export(&free, &folder, "Many.mp4", json!({ "start": 1, "end": 6 })).await;
    assert!(one == many, "the movie is the same however many draw it");
    free.shutdown().await;
    // The sandbox of a Mac keeps the GPU from the kit: the engine draws, and the export is as good.
    if cfg!(target_os = "macos") {
        let sandboxed = kits(true);
        far(export(&sandboxed, &folder, "Sandboxed.png", json!({})).await, "a picture in the sandbox");
        sandboxed.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(&folder);
}
