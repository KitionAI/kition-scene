# Development

## Repository layout

| Path | Contents |
|---|---|
| `crates/` | The engine (Rust), in groups: `engine/` (`model`, the document model; `nodes`, `shader`, `compositor`, `particles`, `physics`), `formats/` (`kscene`, `exchange` for glTF/OBJ/STL, `usd`, `fbx`, `blend`), `render/` (`raster`, the software renderer; `trace`, the path tracer) and `kdm/` (`kdm-model`, the scene as a KDM state) |
| `bindings/` | `wasm`: `kition-scene-kit`, the engine behind Kition's `KitDocument` contract, compiled to WebAssembly for the editor; `headless`: `kition-scene`, the headless kit executable for Kition's agent |
| `web/` | The kit's editor (React, on kition-sdk's `@kition/sdk/editor`); `web/dev.html` is a host for development |
| `kit.json` | The kit manifest (KHP) |
| `agent/` | The agent guide (`guide.md`) and checks |
| `conformance/` | The agent conformance fixtures (`.kscene` scenes) that cases and tests refer to |
| `features.yaml`, `cases/` | The feature catalogue and its cases ([quality.md](quality.md)) |
| `docs/` | These documents: the entry documents, `features/` (one document per feature) and `parity/` (the comparison with the target application) |
| `tools/` | `tools/xtask` (`cargo xtask ci`, `wasm`, `manifest` and `ai`) |

## Build and test

```sh
cargo xtask ci                                            # the full checks; the kit's CI run runs them
cargo build --release -p kition-scene                     # the headless kit executable
cd web && pnpm install && pnpm engine && pnpm test:flow   # the editor
```

`cargo xtask` is an alias in `.cargo/config.toml` for `cargo run --package xtask --`. The design
of the engine is in [architecture.md](architecture.md); the rules for every change are in
[Rules](#rules) below and in [quality.md](quality.md).

By default `pnpm install` in `web/` installs the published `@kition/sdk` and `@kition/tessera`
packages from npm, at the versions the committed `web/pnpm-lock.yaml` pins, so the editor needs no
other checkout. The editor imports them by subpath (`@kition/sdk/editor`, `/host`, `/protocol`,
`/dev-host`; `@kition/tessera/icons`). To work against local checkouts instead, run
`KITION_LINK=1 pnpm install` in `web/`: `web/.pnpmfile.cjs` then links `@kition/sdk` from the
kition-sdk checkout's `packages/sdk` and `@kition/tessera` from the kition-tessera checkout's
`packages` next to this repository (or the ones `KITION_SDK` and `KITION_TESSERA` name),
each one whose package is there. Both packages' `exports` point at their built `dist/`, so build
them in the checkouts first. The linked install rewrites `web/pnpm-lock.yaml`; do not commit that
lockfile.

`pnpm engine` (`web/scripts/build-engine.sh`) builds the engine to WebAssembly into
`web/public/engine/`; `pnpm dev` serves the editor in the development host (`web/dev.html`).

The headless executable serves the kit's tools to any MCP client through `kition mcp`, the MCP
server of the Kition SDK's command line (`npm install -g @kition/cli`):

```sh
cargo build --release -p kition-scene                  # target/release/kition-scene
kition mcp --workspace <folder> --kit <kition-scene>/target/release/kition-scene
```

[agent/guide.md](../agent/guide.md) explains the tools, and [writing-format.md](writing-format.md)
lists every command.

### The viewport and the file

The editor draws solid, wireframe and material views on the GPU (WebGL2), with the engine's
software viewport as reference and fallback (`localStorage['kition.scene.gl'] = 'off'` keeps the
software one). Rendered shading progressively traces scene lighting in the worker, reusing the
prepared scene between samples while keeping picking and overlays at full resolution.

A `.kscene` file is kition-sdk's Kition document file (`kition-container`): `mimetype`,
`meta.json` (format, kit, KDM and schema versions, document id) and `content.json` (the scene's
content, no history: the history stays with the host). It holds no asset bytes: meshes and images
are asset references the host's store keeps. A package (`SceneDocument::save_package`) carries
them under `assets/<sha256>`; so does every file the headless `kition-scene` saves
(`kition_scene_kit::saves_packages`: no host keeps that process's assets, and a mesh an agent made
would otherwise open in the editor with no geometry). The committed fixtures are packages, made by
`cargo run -p kition-scene-kit --example conformance -- conformance` and
`cargo run -p kition-scene-kit --example inputs -- .`. The view and current frame
are the person's view state (it holds no selection), which the host keeps (Kit UI protocol section 7n), not the file's.
The engine contract is 2: the scene is a KDM state.

## Rules

- `bindings/wasm` keeps passing `kition_kit::testing::check_contract`, and `kit.json` passes
  kition-sdk's `tools/check-manifest.mjs` (`cargo xtask manifest`).
- The editor (`web/`) draws on `@kition/sdk/editor` with the host's theme tokens; files go only
  through the host, and the engine never runs on the page's thread.

### Never crash

- No panics in non-test code: no `unwrap()`, `expect()`, `panic!`, `unreachable!`,
  `unimplemented!`, and no slice indexing (`get()` instead); `todo!` and `dbg!` warn. No
  `unsafe` (`unsafe_code = "forbid"`). The workspace lints in `Cargo.toml` deny them; tests may
  use them (`.clippy.toml`).
- Errors are `Result`s with typed reasons (`invalid-params`, `not-found`, `not-allowed`, ...).
  Input-derived numbers are hostile: finite checks, checked arithmetic, size caps.
- Every crash fix lands with a regression test.

## Take the README pictures

The pictures under `assets/readme/` are taken by `web/scripts/readme-shots.mjs` on kition-sdk's
shared runner (`tools/readme-shots`): it opens the showcase sample `glazed-donut-sprinkles` from a
[kition-showcase](https://github.com/KitionAI/kition-showcase) checkout next to this repository
(or the one `KITION_SHOWCASE` names) in the development host, in Classic display mode at
1440 × 900 and device scale 2, and changes it only through the editor. Headless Chromium has no
GPU, so the viewport would step aside for the software one; `CHROME` names a browser to use
instead. A wrapper that starts Playwright's headless Chromium on the machine's GPU, as
`web/tests/flow.mjs` does (macOS; `<chrome-headless-shell>` is the executable Playwright installed
under its cache folder, `~/Library/Caches/ms-playwright/chromium_headless_shell-<build>/` on macOS):

```sh
cat > /tmp/chrome-gl.sh <<'SH'
#!/bin/sh
exec "<chrome-headless-shell>" --use-angle=metal --enable-gpu --ignore-gpu-blocklist "$@"
SH
chmod +x /tmp/chrome-gl.sh
cd web
CHROME=/tmp/chrome-gl.sh node scripts/readme-shots.mjs           # hero, see-1 … see-4
CHROME=/tmp/chrome-gl.sh node scripts/readme-shots.mjs see-3     # only the named ones
```

Run it with the engine built in `web/public/engine/` and no HTTP proxy set. see-1 waits until the
rendered viewport has all its samples. When `pngquant` is installed the script shrinks each
picture with `--quality 70-90 --nofs` (a README picture is at most 400 KB; without dithering, the
path tracer's noise stays small). `made-1.png` … `made-4.png` are copies of showcase samples'
`thumb.png`.

## Publish

The kit is published on npm as `@kition/scene` (the editor package: the folder `scene-ui/`, with
the editor, the engine, the fonts and `kit.json`) and `@kition/scene-<platform>` (`kit.json`
and the headless executable `kition-scene` for darwin-arm64, darwin-x64, linux-arm64, linux-x64
and win32-x64). The packages are built on GitHub, never on a developer machine, and only a
maintainer starts the build: the Package workflow (`.github/workflows/package.yml`, which calls Kition's
reusable `kit-package.yml`) builds the commit it is started on (`gh workflow run package.yml -R
KitionAI/kition-scene`) at the `version` in `kit.json`, and publishes the packages npm does not
have yet. A version is published once: a change is published under a new `version` in `kit.json`.
The input `scope` publishes a rehearsal under another npm scope, and `platforms` limits a run to
the platforms it names.

## Rendering a movie

**Export MP4 (Fast)** in the Render dialog saves the camera animation for the timeline range.
It uses fast shading and the scene's compositor. Exporting does not change the current frame.
Use **Add sound to MP4** to mix music and narration. Choose a recording or a movie with
sound. Set the first frame, gain, loop, source offset and fades in the dialog. Closing the dialog drops the recordings. The editor and
the host export tool call `file.export` with `format: "mp4"`. The engine's `render.animation`
also takes these options and defaults to a ZIP of PNGs when the format is omitted.

```json
{
  "format": "mp4",
  "start": 25,
  "end": 72,
  "scale": 0.5,
  "quality": 18,
  "audio": [{ "frame": 37, "wav": "<base64 WAV bytes>", "gain": 0.8 }]
}
```

Start and end are inclusive. The encoder consumes one camera frame at a time at the scene's
whole frame rate (1–240 fps). Dimensions after scaling must be even. Scale is greater than
zero and at most one. Quality is the quantizer (0–51, smaller gives more detail).
Native hosts may set `workers` to 1–8 (default 1) to render camera frames in parallel.
The web engine uses one worker. The result includes `base64`, `mime`, `extension`, `width`, `height`, `frames` and `fps`.
The SDK mixes mono or stereo recordings at their scene frame, including sound already
playing at the start of an excerpt. Gain is linear (0–8, default 1). Supply either `wav` or
base64 `data` with a `name` such as `take.flac`. A cue can set `loop` and the times `offset`,
`duration`, `fadeIn` and `fadeOut` in seconds. Give a duration for a fade that ends at a
specific scene time. Otherwise the fade ends at the export boundary. Cue bytes belong to
the export request. Keep them beside the project for repeat exports.

A single export is limited to 120 seconds, 16,777,216 sampled pixels per frame, 2.5 billion
sampled pixels in all, and 160 MiB compressed. Up to 128 cues can supply 64 MiB of base64
and eight minutes of decoded sound in total. The mixer reads at most the first 120 seconds
of each cue and encodes stereo AAC at 48 kHz.

## Landscape in the fast camera

Turn on **Landscape** in Render settings, then choose **Surface detail** for each
material. Use the Render dialog's **Fast** option to preview the active camera.
The same camera pass feeds PNGs, the compositor and MP4 frames. Modelling views
and path tracing continue to show the underlying materials.

The corresponding commands are `render.set` with `{"landscape":true}` and
`material.set` with, for example, `{"material":"Stream","procedural":"river"}`.
Switching landscape off retains the material choices. New scenes start with it off.

- Rock, masonry, tiles, cloth, grass, foliage, flowers and mountain add detail in
  world space. A material set to `none` retains its base shading under the same
  sky and atmosphere. Clouds drift across the sky and shade one another.
  An environment image takes precedence over the sky. Grass has a moving
  highlight pattern that fades as individual blades become smaller than a pixel.
- Use separate meshes for a river, waterfall, boulder or arch. The flow runs
  along negative Y, with Z up. The renderer derives spray, wakes and overhead
  shade from the evaluated world bounds of the source meshes. For bounded
  per-pixel work the first 8 waterfalls, 32 boulders and 8 arches in draw-list
  order affect their surroundings. The other meshes still receive their surface detail.
  A boulder's width and length shape its bow wave and two trailing wakes.
  Foam fades as the boulder leaves the water. Small highlights follow
  the current, strongest in broken water. They fade as their spacing
  approaches a pixel. A waterfall's broad streaks follow
  the change in width and centre between its crest and foot. Model the
  sheet across X with the foot below the lip. The bottom edge locates
  the spray and foam, and the drop limits how high the spray rises.
  The renderer measures both edges again after deformation.
- On smooth reflective materials, local reflections show the animated sky,
  surface detail and spray, including objects outside the camera frame.
  A reflected ray stops at its first visible surface, so a pier in front of a
  waterfall hides the spray behind it. The fast camera traces one reflection
  for scenes of up to 524,288 triangles. Larger scenes use the world lighting.
- Animation uses the scene frame rate. The shutter interval controls camera
  motion blur and the camera's own depth of field controls focus. The blur
  weights samples by relative camera depth to preserve silhouettes. Sky pixels
  sample only the sky. The effects are procedural shading. Animate the geometry
  separately for waves or droplets.
