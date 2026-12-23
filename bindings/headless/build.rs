//! Builds into `kition-scene` the faces the editor loads for characters Inter (compiled into the
//! engine) lacks: Droid Sans Fallback for Chinese and Japanese, then Nanum Gothic for Korean, from
//! the kition-fonts checkout the web build copies them from (`web/scripts/build-engine.sh`):
//! `KITION_FONTS_DIR`, else `kition-fonts` beside this repository. The executable then sets text
//! objects in them wherever it runs. Without the checkout the build warns, and those characters show
//! as `?`, which `scene_check` reports.

use std::fmt::Write as _;
use std::path::PathBuf;

/// What the editor gives the engine once a scene's text wants it (`lazyFonts` in `web/src/engine.ts`).
const FONTS: &[&str] = &["fonts/droid-sans-fallback/DroidSansFallbackFull.ttf", "fonts/nanum-gothic/NanumGothic-Regular.ttf"];

fn main() {
    println!("cargo::rerun-if-env-changed=KITION_FONTS_DIR");
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let dir = std::env::var_os("KITION_FONTS_DIR").map(PathBuf::from).unwrap_or_else(|| manifest.join("../../../kition-fonts"));
    let mut src = String::from("/// The faces text objects are set in after Inter, built in.\nconst SHIPPED: &[&[u8]] = &[\n");
    for font in FONTS {
        let path = dir.join(font);
        match std::fs::canonicalize(&path) {
            Ok(path) => {
                println!("cargo::rerun-if-changed={}", path.display());
                let _ = writeln!(src, "    include_bytes!({:?}),", path.display().to_string());
            }
            Err(_) => {
                println!(
                    "cargo::warning=no {} (KITION_FONTS_DIR, or kition-fonts beside the repository): kition-scene sets no Chinese, Japanese or Korean text",
                    path.display()
                );
                if let Some(folder) = path.parent().filter(|folder| folder.is_dir()) {
                    println!("cargo::rerun-if-changed={}", folder.display());
                }
            }
        }
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("shipped_fonts.rs");
    if let Err(error) = std::fs::write(&out, src) {
        println!("cargo::error=writing {}: {error}", out.display());
    }
}
