//! `scene_export` of a movie longer than one message of the Kit Process Protocol (64 MiB, 48 MB of a
//! file in base64), through the kits' MCP server's tools and the `kition-scene` executable: the answer
//! comes in parts (the feature `answer.parts`), and the file is a whole movie. The host skipped such an
//! answer, and the export never ended (case `regressions/issue-large-movie-in-one-message`).
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::Duration;

use kition_kits::control::Limits;
use kition_kits::tools::{self, CallOptions};
use kition_kits::{KitDefinition, KitManager};
use serde_json::{Value, json};

const MANIFEST: &str = include_str!("../../../kit.json");
/// In base64 this is more than a message holds.
const MORE_THAN_A_MESSAGE: usize = 48 << 20;
/// The points along a side of the noise, and the pictures of the movie.
const SIDE: u32 = 512;
const FRAMES: u32 = 24;

/// A picture of `side` x `side` points in black, white and the six colours between, in no order: what a
/// movie holds least well.
fn noise(side: u32) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let points = (0..side * side).flat_map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let part = |bit: u32| if state >> (40 + bit) & 1 == 1 { 255 } else { 0 };
        [part(0), part(1), part(2), 255]
    });
    let rgba: Vec<u8> = points.collect();
    kition_scene_kit::encode_png(side, side, &rgba).unwrap()
}

/// The names of the boxes an MP4 file consists of; `None` when the last one does not end with the file.
fn boxes(movie: &[u8]) -> Option<Vec<String>> {
    let (mut at, mut names) = (0, Vec::new());
    while at < movie.len() {
        let size = u32::from_be_bytes(movie.get(at..at + 4)?.try_into().ok()?);
        names.push(String::from_utf8_lossy(movie.get(at + 4..at + 8)?).into_owned());
        at += usize::try_from(size).ok().filter(|size| *size >= 8)?;
    }
    (at == movie.len()).then_some(names)
}

async fn ok(kits: &KitManager, tool: &str, input: Value) -> Value {
    match tools::call_as(kits, tool, &input, CallOptions::default(), "agent-me").await {
        Some(Ok(output)) => output.output,
        Some(Err(error)) => panic!("{tool}: {}", error.structured()),
        None => panic!("{tool} is no tool"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_movie_larger_than_a_message_arrives_whole() {
    let kit = KitDefinition::from_manifest_text(MANIFEST).unwrap();
    let dir = std::env::temp_dir().join(format!("kition-scene-large-movie-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    std::fs::write(dir.join("Noise.png"), noise(SIDE)).unwrap();
    let program = PathBuf::from(env!("CARGO_BIN_EXE_kition-scene"));
    // How long a build without optimization takes to make the movie is not what is asked here.
    let limits = Limits { call_timeout: Duration::from_secs(900), ..Limits::default() };
    let kits = KitManager::new(Some(dir.clone()), vec![(kit, Some(program))]).with_limits(limits).unwrap();

    ok(&kits, "scene_create", json!({ "path": "Noise.kscene" })).await;
    let details = ok(&kits, "scene_inspect", json!({ "path": "Noise.kscene" })).await["details"].clone();
    let named = |name: &str| details["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap()["id"].clone();
    // A floor of noise that lights itself, a point of it to a point of the picture, under a camera that
    // looks straight down; it is somewhere else in every picture of the movie.
    let key = |frame: u32, to: Value| json!({ "command": "animation.setKey", "params": { "id": "$floor", "property": "location", "frame": frame, "value": to, "interpolation": "linear" } });
    let steps = json!([
        { "command": "edit.delete", "params": { "ids": [named("Cube")] } },
        { "command": "object.transform", "params": { "ids": [named("Camera")], "location": [0, 0, 4], "rotation": [0, 0, 0] } },
        { "command": "material.new", "as": "noise", "params": { "name": "Noise", "baseColor": { "rgbFloat": [0, 0, 0] }, "emission": { "rgbFloat": [1, 1, 1] }, "emissionStrength": 1 } },
        { "command": "material.setTexture", "params": { "id": "$noise", "slot": "emission", "path": "Noise.png" } },
        { "command": "mesh.add", "as": "floor", "params": { "shape": "plane", "size": 40, "material": "$noise", "name": "Floor" } },
        { "command": "uv.cubeProject", "params": { "ids": ["$floor"], "size": 0.75 } },
        key(1, json!([0, 0, 0])),
        key(FRAMES, json!([13.1, 5.7, 0])),
    ]);
    ok(&kits, "scene_run", json!({ "path": "Noise.kscene", "steps": steps })).await;

    let options = json!({ "start": 1, "end": FRAMES, "quality": 0 });
    let answer = ok(&kits, "scene_export", json!({ "path": "Noise.kscene", "to": "Noise.mp4", "options": options })).await;
    let movie = std::fs::read(dir.join("Noise.mp4")).unwrap();
    assert!(movie.len() > MORE_THAN_A_MESSAGE, "{} bytes are one message", movie.len());
    assert_eq!(answer["bytes"], json!(movie.len()), "{answer}");
    let boxes = boxes(&movie).unwrap();
    for name in ["ftyp", "moov", "mdat"] {
        assert!(boxes.iter().any(|found| found == name), "{name} is in {boxes:?}");
    }

    kits.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
