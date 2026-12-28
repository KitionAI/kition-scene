<div align="center">

# Kition Scene

**Kition Scene: a 3D scene editor, for people and AI agents**

Modeling and modifiers · Materials · Rendered viewport · Keyframes · glTF, FBX and USD export · MCP tools for agents

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-5645d4)](LICENSE)
[![npm: @kition/sdk](https://img.shields.io/npm/v/@kition/sdk?label=%40kition%2Fsdk&color=5645d4)](https://www.npmjs.com/package/@kition/sdk)
[![KHP 202612](https://img.shields.io/badge/KHP-202612-5645d4)](https://github.com/kitharness/kitharness)
[![Engine: Rust](https://img.shields.io/badge/engine-Rust%20%2B%20WebAssembly-5645d4)](bindings/wasm)

[Use it in Kition](https://kition.ai) · [Embed it](#embed-it-in-your-app) · [Give it to your agent](#give-it-to-your-agent) · [Showcase](https://github.com/KitionAI/kition-showcase/tree/main/scene) · [Developer docs](https://developer.kition.ai) · [KHP](https://github.com/kitharness/kitharness)

</div>

A 3D scene usually lives in a large file that only the application which made it can open. An AI
agent can look at a render of it, but it can't reach inside. It can't move the light, change a
material, or tell you that an object has slipped out of the shot.

Kition Scene keeps a scene in an open `.kscene` file: objects, meshes, modifiers, materials,
lights, cameras and animation. The editor you work in and the tools an agent calls run the same
Rust engine and the same commands. An agent reads every object, changes what you ask for, checks
the shot, and looks at a preview from the camera. You see the same scene in your viewport.

<img src="assets/readme/hero.png" alt="The Scene editor on a glazed donut with sprinkles on a plate, in material preview, with the outliner listing the camera, the table, the plate, the dough, the icing and the lights." width="100%" />

## What it does

### Why Scene

- **Model with the basics, let modifiers do the rest.** Add cubes, cylinders and spheres; place,
  turn and size them; inset and extrude faces. Stack subdivision, bevel and mirror modifiers and
  change them at any time.
- **Materials you can see as you work.** Make, name and color materials with roughness,
  transmission and index of refraction, and assign them to objects. Material preview shows them in
  the viewport.
- **A viewport that renders.** Switch the viewport to rendered shading and it traces the scene's
  light and shadow, sample by sample.
- **Animate with keyframes.** Key objects on the timeline, and the motion eases between the keys.
  The graph editor shows the curves.
- **Built for agents.** An agent names the objects and the frame it acts on, sees a preview from
  the camera or any view, and fixes what the check reports. Your selection, mode and view stay as
  they were.
- **Open source, in the browser.** Apache-2.0, engine and editor. The engine is Rust, compiled to
  WebAssembly and run in a Web Worker; the viewport draws on the GPU.

### See it

<table>
<tr>
<td width="50%"><img src="assets/readme/see-1.png" alt="The donut in rendered shading after 32 samples, lit softly by a window, with its shadow on the plate." /><br /><b>Rendered shading</b>: the viewport traces light and shadow, sample by sample.</td>
<td width="50%"><img src="assets/readme/see-2.png" alt="The Icing object selected in the outliner and outlined in the viewport, with its name, location, rotation, scale and dimensions in the properties." /><br /><b>Outliner and properties</b>: pick an object, then set where it is and how big.</td>
</tr>
<tr>
<td width="50%"><img src="assets/readme/see-3.png" alt="The Pink Icing material in the properties, its base color open in a color picker beside the pink donut." /><br /><b>Materials</b>: color, roughness, transmission and index of refraction.</td>
<td width="50%"><img src="assets/readme/see-4.png" alt="The donut lifted and tilted at frame 50, between keys on frames 1 and 120, with the location and rotation curves in the graph editor." /><br /><b>Keyframes</b>: key objects on the timeline and see the motion in the graph editor.</td>
</tr>
</table>

### Made with Scene

<table>
<tr>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/scene/chess-endgame-study"><img src="assets/readme/made-1.png" alt="Ivory and ebony chess pieces mid-game on a wooden board, shot low." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/scene/isometric-study-room"><img src="assets/readme/made-2.png" alt="An isometric study with a desk, a lamp, a bookshelf, a rug and a plant." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/scene/low-poly-island"><img src="assets/readme/made-3.png" alt="A low-poly island with pine trees, a rock and a lighthouse in a turquoise sea." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/scene/amber-perfume-bottle"><img src="assets/readme/made-4.png" alt="A glass perfume bottle with amber liquid and a gold cap on a stone plinth." /></a></td>
</tr>
</table>

Every sample is built with Scene's own commands. [See all of them](https://github.com/KitionAI/kition-showcase/tree/main/scene).

### Formats

| Opens | Creates | Exports |
| --- | --- | --- |
| `.kscene` | `.kscene` | `.glb`, `.gltf`, `.obj`, `.stl`, `.fbx`, `.usda`, `.usdc`, `.usdz`, `.png`, `.mp4` |

Scene also places models into a scene from `.glb`, `.gltf`, `.obj`, `.stl`, `.fbx`, `.usd`,
`.usda`, `.usdc`, `.usdz` and `.blend` files. A `.png` export is a render of the scene. Import and
export are partly there: see [Maturity](#maturity).

## Quick start

### Use it in Kition

Open a `.kscene` file in Kition and it opens in this editor. Kition's agent edits the same file
with the kit's `scene_*` tools. [Download Kition](https://github.com/KitionAI/kition/releases/latest).

### Embed it in your app

Scene's editor is a static package you host yourself, mounted into your page with the Kition SDK's
[`@kition/sdk/embed`](https://www.npmjs.com/package/@kition/sdk). You keep the files and the users;
the editor reads and writes through the functions you give it.

1. Install the editor's package from npm (`npm install @kition/scene`) and serve its
   `scene-ui/` folder as static files on its own origin, with the headers in the
   [embed reference](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/reference/embed.md).
2. Install the SDK and mount the editor:

```sh
npm install @kition/sdk
```

```ts
import { KitionEmbed } from '@kition/sdk/embed'

const editor = await KitionEmbed.mount(document.getElementById('scene')!, {
  kit: { id: 'kit.scene', url: 'https://kits.example.com/scene-ui/' }, // the package you host
  file: { id: 'donut', name: 'Donut.kscene' },
  storage: {
    read: async (id) => api.read(id),                    // { bytes, version }
    write: async (id, bytes, { expectedVersion }) =>     // refuse a stale version
      api.write(id, bytes, expectedVersion),             // { version }
  },
})
```

Every save carries the version it read, so an edit made elsewhere is never written over. The
[embed guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/embed.md) covers identity,
checks and the rest.

### Give it to your agent

The engine also runs headless, and `kition`, the Kition SDK's command line, serves it as MCP tools
(`scene_inspect`, `scene_run`, `scene_check`, ...) on a folder of scenes, for any MCP client.
Nothing is compiled: you need neither Rust nor the Kition app. Install `kition`, then connect your
agent in the folder:

```sh
npm install -g @kition/cli        # Node.js 20 or later; gives the kition command
kition agent add claude           # or codex, cursor: registers kition's MCP server
```

Without installing it:
`claude mcp add kition -- npx -y @kition/cli mcp --workspace "$PWD"`. Without Node.js, install
`kition` with `curl -fsSL https://unpkg.com/@kition/cli/dist/install.sh | sh`
(Windows: `irm https://unpkg.com/@kition/cli/dist/install.ps1 | iex`)
and run the same `kition agent add`.

`kition` holds no kit. The first time the agent opens a `.kscene` file, through the `kit_inspect`
tool the server offers until Scene is installed, `kition` downloads Scene's headless executable into
`~/.kition/kits` and the scene tools appear. `kition kit install scene` downloads it ahead of time,
and `kition kit upgrade` moves it to the newest version. Claude Desktop, Cursor, Codex and the other
commands are in the SDK's
[agent guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/agent.md#connect-your-agent)
and [`kition` guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/cli.md). To run a
build of your own (working on the kit itself), see
[docs/development.md](docs/development.md#build-and-test).

A real session on a copy of the donut sample, abridged. The agent turns the pink icing into a
chocolate glaze, checks the scene, and looks at it:

```text
> scene_inspect {"path":"donut.kscene"}
Opened `donut.kscene`: 1024 × 576
{…,"details":{…,"materials":[…,{…,"id":2664431623,…,"name":"Pink Icing",…},…],
  "objects":[{…,"id":4,…,"name":"Camera",…},{…,"name":"Table",…},{…,"name":"Plate",…},
  {…,"name":"Dough",…},{…,"name":"Icing",…},…],…},…,"revision":"kco0",…}

> scene_run {"path":"donut.kscene","basis":"kco0","steps":[{"command":"material.set","params":
    {"material":"Pink Icing","name":"Chocolate Glaze","baseColor":"#5a3420","roughness":0.25}}]}
Ran 1 commands on `donut.kscene` (saved): 1024 × 576 Changes: objects 1 changed.
{"changes":{"changed":[{"edits":[{"after":0.10224174708127975,"before":0.8879231810569763,
  "field":"data.baseColor.0"},…,{"after":"Chocolate Glaze","before":"Pink Icing","field":"name"}],
  …,"id":2664431623,"type":"Material"}],…},…,"revision":"kco1","saved":true}

> scene_check {"path":"donut.kscene","basis":"kco1"}
Checked `donut.kscene`: the kit found nothing wrong.

> scene_inspect {"path":"donut.kscene","preview":true}
Preview of `donut.kscene` from Scene.
{…,"preview":{"columns":2,"frames":[{"camera":4,"frame":1,"label":"camera",…},{…,"label":"front",…},
  {…,"label":"right",…},{…,"label":"top",…}],…,"mimeType":"image/png","rows":2,…},…}
[image image/png]
```

Every write names the revision it read (`basis`), and its answer lists each change with the value
before and after. The check also finds zero scales, inside-out meshes, a missing camera or light,
and objects outside the shot. The agent's guide is [agent/guide.md](agent/guide.md).

## Maturity

Version 0.2.2026122821 · KHP 202612, conformance level `agent-ready`.

| Works today | Partly there | Not yet |
| --- | --- | --- |
| Adding, placing, turning and sizing objects | Importing and exporting other 3D formats | Motion blur and compositing in the viewport (they are in final renders) |
| Inset and extrude; subdivision, bevel and mirror modifiers | Drivers, actions, the NLA and keying sets | Automatic UV seams in the viewport |
| Materials, and rendered shading in the viewport | Rigid bodies, cloth and soft bodies | Color looks beyond Standard and AgX: no white balance or curves |
| Keyframes on the timeline | Sculpting and weight painting | Boids on the ground, with collisions |

"Partly there" means the engine has the commands, but no test yet shows them working end to end
in the editor and surviving save and reopen.

Known gaps: [docs/gaps.md](docs/gaps.md). What's next: [docs/roadmap.md](docs/roadmap.md).

## Build and contribute

Build and test instructions are in [docs/development.md](docs/development.md). Read
[CONTRIBUTING.md](.github/CONTRIBUTING.md) before opening a pull request, and ask questions in
[Discussions](https://github.com/KitionAI/kition/discussions) or on [Discord](https://discord.gg/xKu4UZp3q8).

<!-- kition-family:begin (generated by kition-base from templates/community/repositories.json, its family; edit the data there, not this text) -->
## The Kition family

Kition is the open pro suite for AI: 16 kits, editors that people and AI agents use on the same files, and the products around them ([all repositories](https://github.com/KitionAI)).

| Product | What it is | Links |
| --- | --- | --- |
| Kition Desktop | The open pro suite for AI: 16 editors and an agent in one desktop app | [GitHub](https://github.com/KitionAI/kition) · [kition.ai](https://kition.ai) |
| Kition Showcase | Sample files for every kit | [GitHub](https://github.com/KitionAI/kition-showcase) · [kition.ai/showcase](https://kition.ai/showcase) |
| Kition SDK | Put Kition's editors in your product, and give the same files to your AI agent | [GitHub](https://github.com/KitionAI/kition-sdk) · [developer.kition.ai](https://developer.kition.ai) |
| `kition` command line | Install kits on demand and run them for your agent: `npx @kition/cli` | [developer.kition.ai](https://developer.kition.ai) · [Guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/cli.md) |
| Kition One | A self-hosted team workspace built on Kition's kits, with real-time co-editing; in development | [one.kition.ai](https://one.kition.ai) |
| Kit Harness Protocol (KHP) | The open protocol by which an AI agent uses a kit | [GitHub](https://github.com/kitharness/kitharness) · [kitharness.org](https://kitharness.org) |
| Kition Base | What Kition's kits are built on: the engine contract, the data model, the protocols and the editor | [GitHub](https://github.com/KitionPkg/kition-base) |
| Kition Tessera | The design system for kits | [GitHub](https://github.com/KitionAI/kition-tessera) · [tessera.kition.ai](https://tessera.kition.ai) |
| Kition Universe | A 3D map of the kits and what they make | [GitHub](https://github.com/KitionAI/kition-universe) · [universe.kition.ai](https://universe.kition.ai) |
| Kition Resources | The open fonts and the recordings of instruments the editors use | [GitHub](https://github.com/KitionAI/kition-resources) |

| Product line | Kits |
| --- | --- |
| Office | [Note](https://github.com/KitionAI/kition-note) · [Table](https://github.com/KitionAI/kition-table) · [Board](https://github.com/KitionAI/kition-board) · [Doc](https://github.com/KitionAI/kition-doc) · [Sheet](https://github.com/KitionAI/kition-sheet) · [Slide](https://github.com/KitionAI/kition-slide) · [PDF](https://github.com/KitionAI/kition-pdf) · [HTML](https://github.com/KitionAI/kition-html) |
| Design | [Photo](https://github.com/KitionAI/kition-photo) · [Vector](https://github.com/KitionAI/kition-vector) · [Layout](https://github.com/KitionAI/kition-layout) · [Design](https://github.com/KitionAI/kition-design) |
| Media | [Film](https://github.com/KitionAI/kition-film) · [Motion](https://github.com/KitionAI/kition-motion) |
| Engineering | [CAD](https://github.com/KitionAI/kition-cad) · **Scene** |
<!-- kition-family:end -->

## License

Apache-2.0 ([LICENSE](LICENSE)). Third-party licenses and notices are listed in [NOTICE](NOTICE).
