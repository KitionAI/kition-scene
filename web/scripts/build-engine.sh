#!/bin/sh
# Builds the Scene engine (bindings/wasm) to WebAssembly into public/engine, where the
# editor loads it from its own package. Needs wasm-pack.
set -eu
web="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$web/.." && pwd)"
if toolchain="$(rustc --print sysroot 2>/dev/null)" && [ -d "$toolchain/lib" ]; then
  export DYLD_FALLBACK_LIBRARY_PATH="$toolchain/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target}"
# Source paths end up in the module's panic locations; keep the build machine's out of it.
sysroot="$(rustc --print sysroot 2>/dev/null || echo /nonexistent)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$sysroot=/rust --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$repo=/kition-scene"
cd "$repo"
wasm-pack build bindings/wasm --target web --release --no-typescript --out-dir "$web/public/engine"
rm -f "$web/public/engine/.gitignore" "$web/public/engine/package.json"
# The engine carries Inter for text objects; it asks for Droid Sans Fallback (Chinese and
# Japanese) or Nanum Gothic (Korean) once a scene's text has such characters. Both come from the
# kition-fonts checkout next to the repository (or KITION_FONTS_DIR).
fonts="${KITION_FONTS_DIR:-$repo/../kition-fonts}/fonts"
rm -rf "$web/public/resources/fonts"
if [ -f "$fonts/droid-sans-fallback/DroidSansFallbackFull.ttf" ] && [ -f "$fonts/nanum-gothic/NanumGothic-Regular.ttf" ]; then
  mkdir -p "$web/public/resources/fonts"
  cp "$fonts/droid-sans-fallback/DroidSansFallbackFull.ttf" "$web/public/resources/fonts/"
  cp "$fonts/droid-sans-fallback/NOTICE" "$web/public/resources/fonts/DroidSansFallback-NOTICE.txt"
  cp "$fonts/nanum-gothic/NanumGothic-Regular.ttf" "$web/public/resources/fonts/"
  cp "$fonts/nanum-gothic/OFL.txt" "$web/public/resources/fonts/NanumGothic-OFL.txt"
else
  echo "warning: no kition-fonts checkout at $fonts; Chinese, Japanese and Korean text objects show as ?" >&2
fi
