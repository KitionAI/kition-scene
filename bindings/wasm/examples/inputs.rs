//! Writes the scenes the repository keeps besides the conformance fixtures, each made from the new
//! scene with the kit's own commands and saved as a package (its meshes' bytes beside the content,
//! `assets/<sha256>`: the process that opens it has no host to keep the assets):
//!
//! - `web/public/sample/Sample.kscene`, the editor's sample: the starter scene (Cube, Light, Camera);
//! - `examples/city-build/blank.kscene`, the scene the city replay starts from: the starter scene;
//! - `cases/scene.agent.context/three-objects-one-run/input/scene.kscene`: the starter scene with
//!   two more cubes, `Left` at x -3 and `Right` at x 3.
//!
//! `bindings/wasm/tests/inputs.rs` checks that the committed files are these scenes.
//!
//! `cargo run -p kition-scene-kit --example inputs -- .` (from the repository root)

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::json;

fn main() -> Result<(), String> {
    let root = std::path::PathBuf::from(std::env::args().nth(1).ok_or("usage: inputs <repository root>")?);
    let sample = SceneDocument::create("Sample.kscene", 1280, 720)?.save_package()?;
    let blank = SceneDocument::create("blank.kscene", 1280, 720)?.save_package()?;
    let mut three = SceneDocument::create("scene.kscene", 1280, 720)?;
    for (name, x) in [("Left", -3), ("Right", 3)] {
        three.execute("object.addCube", json!({ "name": name, "location": [x, 0, 0] }))?;
    }
    three.execute("select.objects", json!({ "objects": "Cube" }))?;
    let files = [
        ("web/public/sample/Sample.kscene", sample),
        ("examples/city-build/blank.kscene", blank),
        ("cases/scene.agent.context/three-objects-one-run/input/scene.kscene", three.save_package()?),
    ];
    for (path, bytes) in files {
        std::fs::write(root.join(path), bytes).map_err(|error| format!("{path}: {error}"))?;
        println!("wrote {path}");
    }
    Ok(())
}
