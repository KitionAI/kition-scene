//! Text objects outside Latin through the `kition-scene` executable, as an agent works: Chinese,
//! Japanese and Korean are set in fonts the kit brings, files its lock lists that the executable reads
//! beside itself or in the machine's folder for all kits and holds none of, and a character no face has
//! is told by `scene_check` with its code point. Drawn as `?`, two words of one length were the same
//! picture, and nothing said so.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kits::tools::CallOptions;
use serde_json::{Value, json};

/// A scene with one text object holding `text`, facing the camera: its picture, the size the agent
/// reads and what `scene_check` says of the text.
async fn drawn(text: &str) -> (Vec<u8>, [f64; 3], Vec<Value>) {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    let added = json!({ "steps": [{ "command": "text.add", "params": { "text": text, "fontSize": 1, "extrude": 0.05, "location": [-1, 0, 1.5], "rotation": [90, 0, 45], "name": "Label" } }] });
    fx.ok("run", added).await;
    fx.ok("export", json!({ "to": "Label.png" })).await;
    let picture = std::fs::read(fx.workspace.join("Label.png")).unwrap();
    let (details, _) = fx.inspect().await;
    let label = details["objects"].as_array().unwrap().iter().find(|object| object["name"] == "Label").unwrap().clone();
    let size = std::array::from_fn(|axis| label["dimensions"][axis].as_f64().unwrap_or_else(|| panic!("dimensions: {label}")));
    let checked = fx.ok("check", json!({})).await;
    let found = checked["diagnostics"].as_array().unwrap().iter().filter(|found| found["code"] == "scene.missingGlyphs").cloned().collect();
    fx.shutdown().await;
    (picture, size, found)
}

#[tokio::test(flavor = "multi_thread")]
async fn chinese_japanese_and_korean_have_their_letters() {
    // Two words of one length in each script.
    for (one, other) in [("\u{5C71}\u{5DDD}", "\u{6D77}\u{7A7A}"), ("\u{3042}\u{3044}", "\u{30AB}\u{30AD}"), ("\u{D55C}\u{AD6D}", "\u{AC00}\u{B098}")]
    {
        let ((first, size, told), (second, _, also)) = tokio::join!(drawn(one), drawn(other));
        assert!(told.is_empty() && also.is_empty(), "{one} and {other}: {told:?} {also:?}");
        assert!(first != second, "{one} and {other} are the same picture");
        assert!(size[0] > 1.0 && size[0] < 2.2, "{one} is two letters about an em wide: {size:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_character_no_font_has_is_told() {
    let (_, _, told) = drawn("Go \u{1F680} \u{1F680}\u{0905}").await;
    let [found] = told.as_slice() else { panic!("one warning for the text: {told:?}") };
    let message = found["message"].as_str().unwrap();
    assert_eq!(found["severity"], "warning");
    assert!(message.contains("Label") && message.contains("U+1F680") && message.contains("U+0905"), "{message}");
    assert_eq!(message.matches("U+1F680").count(), 1, "each once: {message}");
    assert!(found["target"]["objectId"].as_str().unwrap().starts_with("object:"), "{found}");
    let (_, _, told) = drawn("Go \u{416}\u{3A9} caf\u{E9}").await;
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn the_executable_holds_no_font_of_the_lock() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_kition-scene")).unwrap();
    let files = kition_resources::RepositoryFiles::of(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    for path in files.paths() {
        let font = files.read(path).unwrap();
        // A stretch from its middle, where outlines are: no other file has the same.
        let part = &font[font.len() / 2..font.len() / 2 + 64];
        assert!(!program.windows(part.len()).any(|window| window == part), "{path} is compiled in");
    }
}
