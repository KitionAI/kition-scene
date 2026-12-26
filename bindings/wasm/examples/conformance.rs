//! Writes the conformance fixtures (KHP `spec/conformance.md`): `basic.kscene`, a new scene that
//! `scene_check` finds clean, and one scene per code of `agent/checks.json` on which the check
//! reports that code, each made from the new scene with the kit's own commands. Each is a package
//! (its meshes' and images' bytes beside the content, `assets/<sha256>`): the process that opens a
//! fixture has no host to keep the assets. Only `check-missingAsset.kscene` leaves one out, its
//! texture. `expected/` holds the previews of `basic.kscene` at scale 1 and 2, as `scene_inspect`
//! draws them without a target.
//!
//! `cargo run -p kition-scene-kit --example conformance -- conformance`

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

/// A 2 m cube's corners and its six faces, wound so they point outwards.
const CORNERS: [[f32; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];
const OUTWARD: [[u32; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];

fn faces(reversed: impl Fn(usize) -> bool) -> Value {
    json!(
        OUTWARD
            .iter()
            .enumerate()
            .map(|(index, face)| {
                let mut face = face.to_vec();
                if reversed(index) {
                    face.reverse();
                }
                face
            })
            .collect::<Vec<_>>()
    )
}

/// A 2 × 2 red PNG, the picture of the textured fixture.
fn red_png() -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().and_then(|mut writer| writer.write_image_data(&[255, 0, 0, 255].repeat(4))).map_err(|error| error.to_string())?;
    Ok(out)
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { char::from(TABLE.get(((n >> shift) & 63) as usize).copied().unwrap_or(b'A')) } else { '=' });
        }
    }
    out
}

/// The new scene (a cube, a camera, a light), changed by `steps`.
fn scene(steps: &[(&str, Value)]) -> Result<Vec<u8>, String> {
    let mut doc = SceneDocument::create("Scene.kscene", 1280, 720)?;
    for (command, params) in steps {
        doc.execute(command, params.clone()).map_err(|error| format!("{command}: {error}"))?;
    }
    doc.save_package()
}

/// The PNG of the four views of the scene in `package`, at `scale`.
fn preview(package: &[u8], scale: u32) -> Result<Vec<u8>, String> {
    let answer = SceneDocument::open("basic.kscene", package)?.execute("file.render", json!({ "scale": scale }))?;
    let text = answer.get("png").and_then(Value::as_str).ok_or("the preview answered no png")?;
    let digit = |c: u8| match c {
        b'A'..=b'Z' => u32::from(c - b'A'),
        b'a'..=b'z' => u32::from(c - b'a') + 26,
        b'0'..=b'9' => u32::from(c - b'0') + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = Vec::new();
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let bits = four.iter().fold(0, |bits, c| (bits << 6) | digit(*c)) << (6 * (4 - four.len()));
        out.extend([(bits >> 16) as u8, (bits >> 8) as u8, bits as u8].iter().take(four.len() - 1));
    }
    Ok(out)
}

fn main() -> Result<(), String> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or("usage: conformance <conformance folder>")?);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let geometry = |faces: Value| ("mesh.setGeometry", json!({ "object": "Cube", "positions": CORNERS, "faces": faces }));
    let fixtures: Vec<(&str, Vec<u8>)> = vec![
        ("basic.kscene", scene(&[])?),
        ("check-zeroScale.kscene", scene(&[("object.transform", json!({ "objects": "Cube", "scale": [1, 1, 0] }))])?),
        ("check-nodesError.kscene", {
            let mut doc = SceneDocument::create("Scene.kscene", 1280, 720)?;
            let made = doc.execute("node.newGroup", json!({ "object": "Cube" }))?;
            doc.execute("node.removeNodes", json!({ "nodes": [made.get("output").cloned().unwrap_or_default()] }))?;
            doc.save_package()?
        }),
        ("check-missingAsset.kscene", {
            // The cube's mesh came with the file and its texture did not.
            let (file, mesh, bytes) = {
                let mut whole = SceneDocument::create("Scene.kscene", 1280, 720)?;
                let texture = json!({ "material": "Material", "base64": base64(&red_png()?), "name": "wood.png" });
                whole.execute("material.setTexture", texture)?;
                let list = whole.asset_list();
                let named = |asset: &&Value| asset.get("name").and_then(Value::as_str) == Some("Cube mesh");
                let cube = list.as_array().into_iter().flatten().find(named).and_then(|asset| asset.get("asset"));
                let mesh = cube.and_then(Value::as_str).ok_or("the cube names no mesh")?.to_owned();
                (whole.save_file(None)?, mesh.clone(), whole.asset_bytes(&mesh))
            };
            // `whole` is gone by now: a scene opened beside it finds the bytes it holds.
            let mut sent = SceneDocument::open("Scene.kscene", &file)?;
            sent.add_asset(&mesh, &bytes)?;
            sent.save_package()?
        }),
        (
            "check-booleanError.kscene",
            scene(&[
                ("object.addPlane", json!({ "name": "Sheet", "size": 1, "location": [0, 0, 1] })),
                ("modifier.add", json!({ "object": "Cube", "kind": "boolean", "operation": "difference", "operand": "Sheet" })),
            ])?,
        ),
        ("check-emptyMesh.kscene", scene(&[("mesh.setGeometry", json!({ "object": "Cube", "positions": [], "faces": [] }))])?),
        (
            "check-degenerateFaces.kscene",
            scene(&[(
                "mesh.setGeometry",
                json!({ "object": "Cube", "positions": [[0, 0, 0], [1, 0, 0], [2, 0, 0], [0, 1, 0]], "faces": [[0, 1, 2], [0, 1, 3]] }),
            )])?,
        ),
        ("check-insideOut.kscene", scene(&[geometry(faces(|_| true))])?),
        ("check-mixedNormals.kscene", scene(&[geometry(faces(|index| index == 0))])?),
        (
            "check-textureWithoutUvs.kscene",
            scene(&[
                ("material.setTexture", json!({ "material": "Material", "base64": base64(&red_png()?) })),
                ("uv.clear", json!({ "objects": "Cube" })),
            ])?,
        ),
        ("check-missingGlyphs.kscene", scene(&[("object.addText", json!({ "text": "Rocket \u{1F680}", "location": [0, 0, 2], "name": "Label" }))])?),
        ("check-noCamera.kscene", scene(&[("edit.delete", json!({ "objects": "Camera" }))])?),
        ("check-noLight.kscene", scene(&[("edit.delete", json!({ "objects": "Light" }))])?),
        ("check-outOfShot.kscene", scene(&[("object.transform", json!({ "objects": "Cube", "location": [0, 0, 200] }))])?),
        ("check-unusedMaterial.kscene", scene(&[("material.new", json!({ "name": "Spare", "assign": false }))])?),
    ];
    for (name, bytes) in fixtures {
        std::fs::write(dir.join(name), bytes).map_err(|error| format!("{name}: {error}"))?;
    }
    let expected = dir.join("expected");
    std::fs::create_dir_all(&expected).map_err(|error| error.to_string())?;
    for (name, scale) in [("basic.png", 1), ("basic-scale-2.png", 2)] {
        std::fs::write(expected.join(name), preview(&scene(&[])?, scale)?).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}
