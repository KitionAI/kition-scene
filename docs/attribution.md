# Attribution

The Scene kit is Kition's own code (Apache-2.0, [LICENSE](../LICENSE)).
The fast camera adapts procedural shading from Rivergate under its MIT licence ([NOTICE](../NOTICE)).
The engine links these libraries; every one is shipped inside the kit's WebAssembly module and the
headless `kition-scene` executable.

| Library | Licence | Through |
|---|---|---|
| Kition SDK (`kition-kit`, `kition-headless`, `kition-kit-server`; in tests also `kition-convergence`, `kition-kit-host`, `kition-kits`) | Apache-2.0 | direct, pinned by commit in `Cargo.toml` |
| glam | MIT OR Apache-2.0 | direct (vectors and matrices) |
| serde, serde_json | MIT OR Apache-2.0 | direct |
| zip | MIT | direct (the `.kscene` container) |
| png | MIT OR Apache-2.0 | direct (rendered images) |
| thiserror | MIT OR Apache-2.0 | direct |
| sha2 | MIT OR Apache-2.0 | direct (content addresses of blobs) |
| zune-jpeg | MIT OR Apache-2.0 OR Zlib | direct (JPEG images) |
| image-webp | MIT OR Apache-2.0 | direct (WebP pictures of glTF files) |
| exr | BSD-3-Clause | direct (OpenEXR pictures) |
| draco-core | Apache-2.0 | direct (compressed geometry of glTF files) |
| ruzstd | MIT | direct (zstd-compressed `.blend` files) |
| miniz_oxide | MIT OR Zlib OR Apache-2.0 | direct (FBX's zlib arrays) |

The GPU renderer (`crates/render/gpu`), in the engine that the editor loads and in the headless `kition-scene`, links these as well:

| Library | Licence | Through |
|---|---|---|
| wgpu | MIT OR Apache-2.0 | direct (WebGPU in a page; Metal, Vulkan and Direct3D 12, with wgpu-core, wgpu-hal and naga, in the headless kit) |
| bytemuck | Zlib OR Apache-2.0 OR MIT | direct (numbers as bytes) |
| futures-util | MIT OR Apache-2.0 | direct (one picture at a time in a page) |

No code of another application is in this kit, and no GPL, AGPL or LGPL code.

## Bundled fonts

| Font | Licence | Used for |
|---|---|---|
| Inter (`crates/engine/model/fonts/inter/Inter-Variable.ttf`), copyright 2020 The Inter Project Authors (https://github.com/rsms/inter), from kition-resources | OFL-1.1 (`crates/engine/model/fonts/inter/OFL.txt`) | text objects' letters, compiled into the engine |
| Droid Sans Fallback (`DroidSansFallbackFull.ttf`), copyright 2005-2008 The Android Open Source Project, from kition-resources | Apache-2.0 | text objects in Chinese and Japanese: not in the kit's packages; `resources.lock.json` lists it and the host lends it once a scene has some |
| Nanum Gothic (`NanumGothic-Regular.ttf`), copyright 2010 NHN Corporation (http://www.nhncorp.com), from kition-resources | OFL-1.1 | text objects in Korean, the same way |

| Library | Licence | Through |
|---|---|---|
| ttf-parser | MIT OR Apache-2.0 | direct (glyph outlines for text objects) |

## Drawn in the editor

| What | Made by | Notes |
|---|---|---|
| The navigation gizmo (`web/src/NavGizmo.tsx`: axis balls, rings, arms and the hover disc) | Kition, drawn as SVG in the editor | Axis colours #ff3352, #8bdc00 and #2890ff; its buttons use Tessera's icons |
| The transform gizmos, the 3D cursor and the snap mark (`web/src/TransformGizmo.ts`: Move's arrows, squares and middle ring, Rotate's axis rings and view ring, Scale's box-ended axes; the red and white cursor ring with its cross) | Kition, drawn on a 2D canvas over the viewport | 75 px across, in the navigation gizmo's axis colours; the snapping toggle uses Tessera's magnet icon |
| The shading pie (`web/src/PieMenu.tsx`: four items round a ring with a notch) | Kition, drawn as CSS in the editor | The viewport header's select-mode, shading and overlays buttons and the toolbar's operation buttons use Tessera's icons |
