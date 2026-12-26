//! A scene asks for the font files its text objects need (Kition platform E9c), and a command waits for
//! them: "Convert to Mesh" stores the letters. A test binary of its own, in one test: the
//! faces are the process's.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::text::fonts_from_package;
use serde_json::{Value, json};

const DROID: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";

/// The font files a document needs of the kit's package, by name.
trait FontsWanted {
    fn fonts_wanted(&self) -> Vec<String>;
}

impl FontsWanted for SceneDocument {
    fn fonts_wanted(&self) -> Vec<String> {
        font_files(self.package_resources())
    }
}

fn font_files(paths: Vec<String>) -> Vec<String> {
    paths.iter().map(|path| kition_kit::resources::file_of(kition_kit::resources::FONTS, path).unwrap_or_default().to_owned()).collect()
}

/// Gives the engine a font file of the kit's package: whether it has something new.
fn give_font(file: &str, bytes: Vec<u8>) -> bool {
    SceneDocument::add_package_resource(&format!("{}/{file}", kition_kit::resources::FONTS), bytes)
}

fn read(file: &str) -> Option<Vec<u8>> {
    let beside = || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../kition-resources");
    let fonts = std::env::var_os("KITION_RESOURCES_DIR").map_or_else(beside, std::path::PathBuf::from);
    std::fs::read(fonts.join("fonts").join(file)).ok()
}

fn families(doc: &SceneDocument, command: &str, params: &Value) -> Vec<String> {
    doc.command_fonts(command, params).into_iter().map(|font| font.font_family).collect()
}

#[test]
fn a_command_waits_for_the_fonts_of_the_text_it_works_on() {
    let Some(droid) = read(DROID) else {
        eprintln!("skipped: no kition-resources checkout beside the repository");
        return;
    };
    fonts_from_package();
    let mut doc = SceneDocument::create("Text.kscene", 0, 0).unwrap();
    let latin = json!({ "text": "Harbour" });
    assert!(families(&doc, "object.addText", &latin).is_empty());
    doc.execute("object.addText", latin).unwrap();
    assert!(doc.fonts_wanted().is_empty(), "a scene in Latin needs none");
    // A batch's steps are asked about one by one: the text's own step names its font.
    let chinese = json!({ "text": "\u{5C71}\u{5DDD}" });
    assert_eq!(families(&doc, "object.addText", &chinese), ["Droid Sans Fallback"]);
    doc.execute("object.addText", chinese).unwrap();
    assert_eq!(families(&doc, "object.convertToMesh", &json!({})), ["Droid Sans Fallback"]);
    assert_eq!(doc.fonts_wanted(), [DROID]);

    // Saved and opened again, the scene names it before it is drawn.
    let file = doc.save(None).unwrap();
    fonts_from_package();
    let opened = SceneDocument::open("Text.kscene", &file).unwrap();
    assert_eq!(opened.fonts_wanted(), [DROID]);
    assert!(give_font(DROID, droid));
    assert!(opened.fonts_wanted().is_empty() && families(&opened, "object.convertToMesh", &json!({})).is_empty());
}
