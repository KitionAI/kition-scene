//! Text objects in the fonts the kit brings (Kition platform E9c): a text asks for the font file its
//! characters need and no other, keeps their place until it came, and is then the mesh of an engine that
//! had every file. A test binary of its own, in one test: the faces are the process's.
#![allow(clippy::unwrap_used, clippy::panic)]

use kition_scene_model::Text;
use kition_scene_model::text::{add_font, add_package_font, awaits_fonts, font_revision, fonts_from_package, want_fonts_for, wanted_files};

const DROID: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";
const NANUM: &str = "nanum-gothic/NanumGothic-Regular.ttf";

fn read(file: &str) -> Option<Vec<u8>> {
    let beside = || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../kition-resources");
    let fonts = std::env::var_os("KITION_RESOURCES_DIR").map_or_else(beside, std::path::PathBuf::from);
    std::fs::read(fonts.join("fonts").join(file)).ok()
}

fn text(body: &str) -> Text {
    Text { body: body.into(), ..Text::default() }
}

#[test]
fn a_text_asks_for_the_file_of_its_characters_and_no_other() {
    let (Some(droid), Some(nanum)) = (read(DROID), read(NANUM)) else {
        eprintln!("skipped: no kition-resources checkout beside the repository");
        return;
    };
    let (chinese, korean) = (text("A\u{5C71}\u{5DDD}"), text("\u{D55C}\u{AD6D}"));
    assert!(!awaits_fonts() && !chinese.missing_characters().is_empty(), "a program that has no such font");

    // Latin text and what Inter has need none; a character no font has is still told.
    fonts_from_package();
    assert!(!text("Caf\u{E9} \u{416}\u{3A9}?").to_mesh().positions.is_empty());
    assert!(want_fonts_for("Caf\u{E9} \u{416}").is_empty() && wanted_files().is_empty());
    assert_eq!(text("\u{5C71}\u{905}").missing_characters(), ['\u{905}']);

    // The letters have their place, an em each, and no shape.
    let latin = text("A").to_mesh();
    let coming = chinese.to_mesh();
    assert_eq!(coming.positions, latin.positions, "only the Latin letter is drawn");
    assert_eq!(wanted_files(), [DROID]);
    let revision = font_revision();
    assert_eq!(add_package_font(DROID, droid.clone()), 1);
    assert_eq!(add_package_font(DROID, droid.clone()), 0, "once");
    assert!(font_revision() > revision, "a mesh made before is made again");
    let came = chinese.to_mesh();
    assert!(came.positions.len() > latin.positions.len() && wanted_files().is_empty());
    assert_eq!(want_fonts_for("\u{D55C}").into_iter().collect::<Vec<_>>(), ["NanumGothic"]);
    assert_eq!(wanted_files(), [NANUM]);
    // What follows a letter whose font is on its way stands where it will: a Korean one is not a whole em.
    let end = |text: &Text| text.to_mesh().positions.iter().map(|at| at.x).fold(f32::MIN, f32::max);
    let followed = text("\u{D55C}A");
    let before = end(&followed);
    assert_eq!(add_package_font(NANUM, nanum.clone()), 1);
    assert!((end(&followed) - before).abs() < 2e-3, "{before} {}", end(&followed));
    assert!(!awaits_fonts());
    let hangul = korean.to_mesh();

    // The files in the other order make the same meshes.
    fonts_from_package();
    assert_eq!((add_package_font(NANUM, nanum), add_package_font(DROID, droid)), (1, 1));
    assert_eq!((chinese.to_mesh().positions, korean.to_mesh().positions), (came.positions, hangul.positions));

    // One that cannot be read: its characters are told and show as ?, as the others' do.
    fonts_from_package();
    assert_eq!((add_package_font(DROID, Vec::new()), add_package_font(DROID, Vec::new())), (0, 0));
    assert_eq!(chinese.missing_characters(), ['\u{5C71}', '\u{5DDD}']);
    assert_eq!(chinese.to_mesh().positions, text("A??").to_mesh().positions);
    assert!(wanted_files().is_empty() && awaits_fonts());
    assert_eq!(add_font(b"no font".to_vec()), 0);
}
