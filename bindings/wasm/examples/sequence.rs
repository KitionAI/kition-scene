//! Run a list of Scene commands on a package. Only paths passed on the
//! command line may receive output. A dash skips the package or movie.
use base64::{Engine, engine::general_purpose::STANDARD};
use kition_scene_kdm::kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde::Deserialize;
use serde_json::Value;
use std::{
    env, fs,
    io::{self, Write},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    command: String,
    #[serde(default)]
    params: Value,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let input = args.next().ok_or("expected input.kscene steps.json [output.kscene|-] [output.mp4|-]")?;
    let steps: Vec<Step> = serde_json::from_slice(&fs::read(args.next().ok_or("expected steps.json")?)?)?;
    let package = args.next().filter(|path| path != "-");
    let movie = args.next().filter(|path| path != "-");
    if args.next().is_some() || package.as_ref() == Some(&input) || movie.as_ref() == Some(&input) || (movie.is_some() && movie == package) {
        return Err("choose distinct input and output paths".into());
    }
    let mut doc =
        if input == "-" { SceneDocument::create("input.kscene", 640, 360)? } else { SceneDocument::open("input.kscene", &fs::read(input)?)? };
    let mut video = None;
    let mut output = io::stdout().lock();
    for (i, Step { command, params }) in steps.into_iter().enumerate() {
        let mut receipt = doc.execute(&command, params).map_err(|error| format!("step {} ({command}): {error}", i + 1))?;
        if command == "render.animation" && receipt.get("extension").and_then(Value::as_str) == Some("mp4") {
            if video.is_some() || movie.is_none() {
                return Err("supply one movie path for one MP4 export".into());
            }
            let data = receipt.get_mut("base64").ok_or("no movie in receipt")?.take();
            video = Some(STANDARD.decode(data.as_str().ok_or("invalid movie")?)?);
        }
        writeln!(output, "{}", serde_json::json!({"command":command,"result":receipt}))?;
    }
    if movie.is_some() && video.is_none() {
        return Err("expected render.animation with format mp4".into());
    }
    if let Some(path) = package {
        fs::write(path, doc.save_package()?)?;
    }
    if let (Some(path), Some(bytes)) = (movie, video) {
        fs::write(path, bytes)?;
    }
    Ok(())
}
