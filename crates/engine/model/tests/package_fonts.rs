//! Text objects in a page (Kition platform E9c): a text asks for the font file its characters need and
//! no other, keeps their place until it came, and is then the mesh of an engine that had every file. A
//! test binary of its own, in one test: the faces are the process's.
#![allow(clippy::unwrap_used, clippy::panic)]

use kition_scene_model::Text;
use kition_scene_model::text::{add_font, add_package_font, as_in_a_page, awaits_fonts, font_revision, want_fonts_for, wanted_files};

const DROID: &str = "DroidSansFallbackFull.ttf";
const NANUM: &str = "NanumGothic-Regular.ttf";

fn read(file: &str) -> Option<Vec<u8>> {
    let fonts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../kition-fonts/fonts");
    ["droid-sans-fallback", "nanum-gothic"].iter().find_map(|folder| std::fs::read(fonts.join(folder).join(file)).ok())
}

fn text(body: &str) -> Text {
    Text { body: body.into(), ..Text::default() }
}

#[test]
fn a_text_asks_for_the_file_of_its_characters_and_no_other() {
    let (Some(droid), Some(nanum)) = (read(DROID), read(NANUM)) else {
        eprintln!("skipped: no kition-fonts checkout beside the repository");
        return;
    };
    let (chinese, korean) = (text("A\u{5C71}\u{5DDD}"), text("\u{D55C}\u{AD6D}"));
    assert!(!awaits_fonts() && !chinese.missing_characters().is_empty(), "a program with no such font built in");

    // Latin text and what Inter has need none; a character no font has is still told.
    as_in_a_page();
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
    assert_eq!(add_package_font(NANUM, nanum.clone()), 1);
    assert!(!awaits_fonts());
    let hangul = korean.to_mesh();

    // The files in the other order make the same meshes.
    as_in_a_page();
    assert_eq!((add_package_font(NANUM, nanum), add_package_font(DROID, droid)), (1, 1));
    assert_eq!((chinese.to_mesh().positions, korean.to_mesh().positions), (came.positions, hangul.positions));

    // One that cannot be read: its characters are told and show as ?, as the others' do.
    as_in_a_page();
    assert_eq!((add_package_font(DROID, Vec::new()), add_package_font(DROID, Vec::new())), (0, 0));
    assert_eq!(chinese.missing_characters(), ['\u{5C71}', '\u{5DDD}']);
    assert_eq!(chinese.to_mesh().positions, text("A??").to_mesh().positions);
    assert!(wanted_files().is_empty() && awaits_fonts());
    assert_eq!(add_font(b"no font".to_vec()), 0);
}
