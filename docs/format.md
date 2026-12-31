# The scene file format

What a Kition Scene file holds. The sections outside the generated part are written by hand; see
kition-base's `docs/platform/kit-format-page.md` for what each holds, and
`docs/platform/data-architecture.md` for the layers they build on.

## The file and its entries

Kition Scene edits one kind of file, **`.kscene`**, media type `application/vnd.kition.scene+zip`
(`kit.json` format `kscene`, role `edit`; a new file is "Untitled scene.kscene"). It is the Kition
document file of `KitModel` M25 to M27, read and written by kition-base's `kition-container`
(`crates/formats/kscene` holds this format's parameters). A ZIP whose entries are, in this order:

| Entry | Compression | Content |
| --- | --- | --- |
| `mimetype` | stored, first, no extra field | `application/vnd.kition.scene+zip` |
| `meta.json` | DEFLATE | `format` (`kition-scene`), `formatVersion` (1), `kit` (`kit.scene`), `kdm` (1), `schemaVersion` (the document's minimum schema version), `docId`, in that order |
| `content.json` | DEFLATE, level 6 | the scene's content in the KDM content encoding: the objects below, their state and nothing else |

The file holds no history, nothing of a person's session (the view, the selection, the mode, the
current frame, the physics bake) and, unless it is a package, no asset bytes. It names bytes by asset references
(`{"asset": "kition-asset:<sha256>", "mime": …, "size": …}`, `KitModel` M30), and the host keeps
the bytes (a package, below, carries them too).

| Asset | Where | Media type |
| --- | --- | --- |
| a mesh's geometry | `Object.mesh` | `application/vnd.kition.scene.mesh` |
| an object's groomed hair | `Object.hair` | `application/vnd.kition.scene.hair` |
| a geometry cut into several parts: the list of its parts' references, in order | `Object.mesh`, `Object.hair` | `application/vnd.kition.scene.parts+json` |
| an image | `Image.asset`, with `Image.mime`, `name` and `size` | `image/png`, `image/jpeg`, `image/vnd.radiance` |

A geometry small enough to be one part is named by its own reference; a larger one is cut where its
bytes say (so an edit changes only the parts around it), and the reference names the parts list,
`{"mime": …, "size": …, "parts": [<asset reference>, …]}`.

A **package** is such a file with the bytes of the assets its content names beside it, one entry
`assets/<sha256>` each: a copy for a process with no host to keep the assets (the conformance
files, the case inputs, the editor's sample, and every file the headless `kition-scene` that
`kition mcp` runs saves). A scene opened from a package saves as one, and the editor puts its
assets in the host's store when it opens it. Any other entry with a safe name is kept byte for
byte and written back after these. The same content is the same bytes.

A reader refuses a file, opening nothing, with one of three codes: `not-a-scene` (no stored
`mimetype` first entry naming the scene's media type, or a `meta.json` that names another format),
`too-new` (a newer `formatVersion`, or a minimum schema version newer than the kit's) and `damaged`
(a missing entry, an unsafe or repeated entry name, encryption, ZIP64, a size or count over the
limits, a `meta.json` naming another kit or no document or another document than the content, or a
`blobs/` entry: asset bytes are the host's, never the file's).

The kit reads glTF, GLB, OBJ, STL, FBX, USD (`.usd`, `.usda`, `.usdc`, `.usdz`) and `.blend` files
into a scene and writes the interchange formats and PNG renders (under "Round trip"); none of them
is a scene file of its own.

## The kit's own value types

The values that are not shared types, with an example of each. Every member is lower camel case
and a member that is not set is left out (`KitModel` M28), apart from the departures listed under
"Units".

An object's **data** (`Object.data`) says what the object is, told apart by `kind`, the same word as
the object's `kind`. A mesh's geometry is its `mesh` asset, an armature's bones are its `bones`
records and a text's letters its `text` field, so their data is `{"kind": "mesh"}`,
`{"kind": "armature"}` or the text's settings. A light tells which light it is by `lightKind`:

```json
{ "kind": "light", "lightKind": "spot", "color": [1, 0.9, 0.8], "power": 500, "radius": 0.25, "spotSize": 45 }
{ "kind": "camera", "lens": 50, "sensor": 36, "sensorHeight": 24, "sensorFit": "auto", "clipStart": 0.1, "clipEnd": 100,
  "orthographic": false, "orthoScale": 6 }
{ "kind": "empty", "size": 1 }
```

The **stacks** of an object are records of their own, so two people adding to one stack or editing
two of its items both keep their edits: `Object.modifiers`, `constraints`, `particles`,
`animation` (keyframe channels), `nla` (tracks, each holding its strips) and `bones` (each holding
its constraints), a material's `animation`, and the scene's `actions` and `keyingSets`. Each record
holds its `name` as a field and the rest of the item in `data`, told apart by `kind`:

```json
{ "$type": "Modifier", "name": "Bevel", "data": { "kind": "bevel", "enabled": true, "width": 0.1, "segments": 1, "angleLimit": 30 } }
{ "$type": "Constraint", "name": "Track To", "data": { "kind": "trackTo", "enabled": true, "influence": 1,
  "target": { "object": 3 }, "trackAxis": "negZ", "upAxis": "y" } }
```

A **keyframe channel** (`Channel`) is one component of one property: `property`, `index`, `path`
(the bone or shape key) and its `keys`, `driver` and F-curve `modifiers`:

```json
{ "$type": "Channel", "property": "location", "index": 2,
  "keys": [{ "frame": 1, "value": 0, "interpolation": "bezier" }, { "frame": 24, "value": 1.5, "interpolation": "bezier" }] }
```

A **reference to another object, material or node group** inside a value is that record's `key`, the
integer id the kit's tools give it (`"object": 3`, `"shader": 12`); a bone is named by its name with
its armature's key. An **image** is named by the asset reference its record's `asset` holds,
`kition-asset:<sha256>` (`Material.data.baseColorTexture`, `Scene.world.image`, a Displace
modifier's `image`, an Image or Image Texture node's `Image`): the same id the tools give and take.

A **node group** (`NodeGroup`) holds its nodes and links as records of their own; a node's
`values` map holds the values of its unlinked inputs and its settings, keyed by the socket's or
setting's id, so two people setting two values of one node both keep theirs:

```json
{ "$type": "Node", "key": 21, "kind": "math", "location": [-120, 40], "values": { "operation": "multiply", "Value_001": 2 } }
{ "$type": "Link", "from": 20, "fromSocket": "Value", "to": 21, "toSocket": "Value" }
```

A Noise, Voronoi or Wave Texture's `pattern` says where its spots and cells are: `standard` (where other
makers of the same textures have them) or `classic` (where Scene first had them). The kit always writes
it. A record without it is `classic`: it is from before there were two.

A **rigid body constraint**'s per-axis limits and springs (`Object.physics.rigidConstraint`) hold
only the axes that have one: `"linearLimits": { "x": [0, 0.5] }`, `"angularSprings": { "z": 2.5 }`.

The scene's **`keys`** map holds, for each session's range of ids, the next id the range mints, so
an id is never minted twice even after the object that had it is deleted.

## Units

The scene's domain has its own units, which the stored values keep (`KitModel` M29 lets a 3-D
scene use them):

- lengths, positions and distances are in **metres** (Z up, right-handed), a camera's focal
  length (`lens`) and sensor size too (0.05 is a 50 mm lens; the editor shows millimetres);
- angles are in **degrees**: rotations (XYZ Euler angles, X applied first; right-handed, so a
  positive angle turns the next axis toward the one after it: +X toward +Y about Z), a spot's
  cone, a camera's blade turn, a bone's roll, a curve point's tilt, a bevel's angle limit,
  constraint limits, a keyframe of a rotation, a node's angle and rotation socket values (and a
  rotation group input's default), which the node graph converts to radians where it computes;
- times are in **frames** at the timeline's `fps`: the timeline's range (whole frames), keyframes
  and NLA strips (fractional frames), particle frames and lifetimes, a motion blur's shutter; a
  particle system's simulated time per frame (`timestep`) is in **milliseconds**;
- colours are kition-base's `kdm.Color` with the `rgbFloat` base: **linear** red, green and blue
  fractions, 1 being full (`{"rgbFloat": [r, g, b]}`, with `alpha` 0 to 1 when not opaque); a
  light's or an emission's colour may go above 1;
- a light's power is in **watts** (a sun's in watts
  per square metre), masses in **kilograms**, speeds in metres or degrees per second, gravity and
  force field strengths in metres per second squared, a rigid body constraint's springs in newtons
  per metre or newton metres per radian and its breaking threshold in newton seconds;
- the render size (`Scene.render.width`, `height`) is in **pixels**;
- a node's `location` is in the node editor's own units.

The kit stores no file format's internal units.

Groups of values whose order is only a convention are objects with named members: per-axis flags
are `{"x", "y", "z"}`, a range is `{"min", "max"}`, a lattice's resolution is `{"u", "v", "w"}`, a
Transformation constraint's `mapping` names the target axis each owner axis reads
(`{"x": "z", "y": "y", "z": "x"}`), and a matrix is its three axes and its translation
(`{"xAxis", "yAxis", "zAxis", "translation"}`). A point or a vector stays `[x, y, z]`.

## Kept members

None. Every member is the scene's own, and an editor or an agent reads and writes it.

## What can be linked to

A link to a `.kscene` names the whole scene: the kit understands no `view` member in a link
(`KitLinks` LR-S2) and stores no links. Inside the scene, objects, materials and node groups are
named by their `key` (their tool id), which stays the same for an object's life and on every
KDM state.

## Round trip

The `.kscene` file round-trips everything above. The interchange formats are read into a scene
(placed into the scene open) and written from it; what is not under a format's row is lost on the
way. An import says what it left out: the pictures and why, a glTF file's points, the glTF
extensions a file requires that say only how it looks and are not read, and the materials an
object's faces, and its edges without a face, had beyond its one (a scene's object has one
material). The editor shows it, and the answer of `file.import` has it as `warning`.

| Format | Read | Written |
| --- | --- | --- |
| glTF, GLB | meshes with UVs, materials with their embedded images (base colour, metallic-roughness, normal map), alpha mode and cutoff, transmission and IOR, animation sampled per frame; geometry compressed with `KHR_draco_mesh_compression` and WebP images (`EXT_texture_webp`), and a file that requires another extension that packs or adds geometry, or one Scene does not know, is refused by its name | the same, not compressed; driven transforms are baked per frame |
| OBJ | meshes with UVs, loose edges and material names | the same, without a separate material library. Objects without a material come first. Spaces, control characters, number signs and backslashes in names become underscores, with a numeric suffix where names would coincide |
| STL | meshes | meshes |
| FBX (binary 7.x and ASCII in, binary 7.4 out) | hierarchy, pivots and rotation orders, meshes with face UVs and loose edges (two-corner polygons), materials with embedded textures, cameras, lights, armatures with skin weights, shape keys, animation | the same |
| USD (`.usda`, `.usdc`, `.usdz`) | transforms with time samples, meshes, preview-surface materials with their images, cameras, lights, skeletons with skin weights and joint animation, blend shapes with animated weights | the same, as USDA, binary USDC or USDZ with its images packaged; variants, payloads and references to other layers are not read |
| `.blend` | objects, hierarchy, meshes, curves, texts, principled materials, cameras, lights, modifiers, object keyframes | not written |
| PNG | images for materials and the world (with JPEG and Radiance HDR) | a render of the scene |

Modifiers, constraints, physics, particles, node groups and the NLA are the scene's own: an
interchange file carries their result (the evaluated mesh, baked animation), not the settings.

<!-- kition-format:begin (generated by kition-base tools/format-page.mjs from the schema; edit the schema, not this text) -->

## Object types

Generated from the kit's `model/schema.json` (`kit.scene`, schema version 1). The root type is `Scene`. A field left out of an object is empty (KitModel M5); a value's kinds are KitModel's field kinds, and a described value has the shape given here (KitModel M31).

### `Scene`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `actions` | list | `Action` |  |
| `activeKeyingSet` | json | object that is one of `builtin`, `custom` | optional, The active keying set: one every scene has (`builtin`) or one of the scene's own, by name (`custom`). |
| `camera` | integer |  | optional, ≥ 1, ≤ 4294967295 |
| `images` | list | `Image` |  |
| `keyingSets` | list | `KeyingSet` |  |
| `keys` | map | entries `*` | The ids each session's range has issued, so an id is never minted twice. |
| `materials` | list | `Material` |  |
| `nodeGroups` | list | `NodeGroup` |  |
| `objects` | list | `Object` |  |
| `physics` | json | [`PhysicsWorld`](#physicsworld); members `substeps`, `iterations`, `timeScale`, `frameStart`, `frameEnd` | optional, The rigid body world; left out at its defaults. |
| `render` | json | [`RenderSettings`](#rendersettings); members `width`, `height`, `filterScale`, `compositor` | The render settings. |
| `timeline` | json | [`Timeline`](#timeline); members `start`, `end`, `fps` | The frame range and rate (the current frame is each person's own and is not stored). |
| `world` | json | [`World`](#world); members `strength`, `volume`, `surface` | What is behind everything and the light it gives. |

`Scene.activeKeyingSet` variants:

Told apart by the one member it holds:
- `builtin`: `builtin`: one of `location`, `rotation`, `scale`, `locRot`, `locScale`, `locRotScale`, `rotScale`, `available`, `wholeCharacter`
- `custom`: `custom`: string

`Scene.keys` entries:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `*` | integer |  | required | Keyed by the range's slot: the next id the range mints. |

`Scene.physics` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `substeps` | number (≥ 1, ≤ 100, multiple of 1) |  | required |  |
| `iterations` | number (≥ 1, ≤ 100, multiple of 1) |  | required |  |
| `timeScale` | number (≥ 0, ≤ 100) |  | required |  |
| `frameStart` | number (≥ -2147483648, ≤ 2147483647, multiple of 1) |  | required |  |
| `frameEnd` | number (≥ -2147483648, ≤ 2147483647, multiple of 1) |  | required |  |

`Scene.render` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `width` | number (≥ 1, ≤ 8192, multiple of 1) |  | required |  |
| `height` | number (≥ 1, ≤ 8192, multiple of 1) |  | required |  |
| `filterScale` | number (≥ 0, ≤ 4) |  |  |  |
| `compositor` | number (≥ 1, ≤ 4294967295, multiple of 1) |  |  |  |

`Scene.timeline` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `start` | number (≥ -1048574, ≤ 1048574, multiple of 1) |  | required |  |
| `end` | number (≥ -1048574, ≤ 1048574, multiple of 1) |  | required |  |
| `fps` | number (≥ 1.401298464324817e-45, ≤ 1000) |  | required |  |

`Scene.world` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `strength` | number (≥ 0) |  | required |  |
| `volume` | number (≥ 1, ≤ 4294967295, multiple of 1) |  |  |  |
| `surface` | number (≥ 1, ≤ 4294967295, multiple of 1) |  |  |  |

### `Action`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `channels` | list | `Channel` |  |
| `name` | string |  |  |

### `Bone`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `constraints` | list | `Constraint` |  |
| `data` | json | [`BoneData`](#bonedata); members `segments`, `headEase`, `tailEase` |  |
| `name` | string |  |  |

`Bone.data` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `segments` | number (≥ 1, ≤ 32, multiple of 1) |  |  |  |
| `headEase` | number (≥ 0, ≤ 5) |  |  |  |
| `tailEase` | number (≥ 0, ≤ 5) |  |  |  |

### `Channel`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `driver` | json | [`Driver`](#driver) | optional, Works the value out from other values instead of the frame. |
| `index` | number |  | ≥ 0, ≤ 255 |
| `keys` | json | array of [`Keyframe`](#keyframe) | optional, The keyframes, by frame, one per frame; a driven channel's keys map the driver's value. |
| `modifiers` | json | array of [`FModifier`](#fmodifier) | optional, F-curve modifiers, in stack order. |
| `path` | string |  | optional |
| `property` | string |  |  |

### `Comment`

tool id `comment:` + `$id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `author` | string |  |  |
| `body` | text | plain text |  |
| `created` | string |  |  |
| `mentions` | json | [`kdm.CommentMentions`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentmentions) | optional, The people the comment's text mentions, each where its body says `@` and their name; left out: none. |
| `name` | string |  | optional |

### `CommentThread`

tool id `thread:` + `$id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `anchor` | json | [`kdm.CommentAnchor`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentanchor) | On objects, `ids` (the `Object` records' ids; the pin follows the first object's origin); on the whole scene, `page` `scene`. `label` names the place. |
| `comments` | list | `Comment` |  |
| `resolved` | boolean |  | optional |

### `Constraint`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `data` | json | [`ConstraintData`](#constraintdata) |  |
| `name` | string |  |  |

### `Image`

tool id `` + `asset`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `asset` | string |  | read-only |
| `format` | string |  |  |
| `mime` | string |  | read-only |
| `name` | string |  |  |
| `size` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |

### `KeyingSet`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `name` | string |  |  |
| `paths` | json | array of [`KeyingPath`](#keyingpath) | optional, The properties the set keys. |

### `Link`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `from` | integer |  | ≥ 1, ≤ 4294967295 |
| `fromSocket` | string |  |  |
| `to` | integer |  | ≥ 1, ≤ 4294967295 |
| `toSocket` | string |  |  |

### `Material`

tool id `material:` + `key`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `animation` | list | `Channel` |  |
| `data` | json | [`MaterialData`](#materialdata); members `metallic`, `roughness`, `sheenRoughness`, `transmission`, `alphaCutoff`, `ior`, `normalStrength`, `emissionStrength` and 1 more | A metallic-roughness surface. An image slot names an `Image` of the scene by the asset reference its `asset` holds (`kition-asset:<sha256>`). |
| `key` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `name` | string |  |  |

`Material.data` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `metallic` | number (≥ 0, ≤ 1) |  | required |  |
| `roughness` | number (≥ 0, ≤ 1) |  | required |  |
| `sheenRoughness` | number (≥ 0, ≤ 1) |  |  |  |
| `transmission` | number (≥ 0, ≤ 1) |  |  |  |
| `alphaCutoff` | number (≥ 0, ≤ 1) |  |  |  |
| `ior` | number (≥ 1, ≤ 10) |  |  |  |
| `normalStrength` | number (≥ -10, ≤ 10) |  |  |  |
| `emissionStrength` | number (≥ 0) |  | required |  |
| `shader` | number (≥ 1, ≤ 4294967295, multiple of 1) |  |  |  |

### `Modifier`

tool id `modifier:` + `key`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `data` | json | [`ModifierData`](#modifierdata) |  |
| `key` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `name` | string |  |  |

### `NlaStrip`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `data` | json | [`NlaStripValue`](#nlastripvalue) | The strip without its name (the record's `name`). |
| `name` | string |  |  |

### `NlaTrack`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `muted` | boolean |  | optional, "muted" |
| `name` | string |  |  |
| `solo` | boolean |  | optional, "solo" |
| `strips` | list | `NlaStrip` |  |

### `Node`

tool id `node:` + `key`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `key` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `kind` | string |  |  |
| `location` | json | [number, number] | Where the node sits in the node editor, x and y in the editor's units. |
| `values` | map | entries `*` | The values of the node's unlinked inputs and its settings. |

`Node.values` entries:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `*` | any |  | required | Keyed by the socket's or setting's id (`Vertices X`, `operation`): a number, a boolean, a string or setting word, an array of numbers (a vector, a colour), an object or material key, an image's asset reference (`kition-asset:<sha256>`, an Image or Image Texture node's `Image`), or a compositing curve's, colour ramp's or zone's items. |

### `NodeGroup`

tool id `nodeGroup:` + `key`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `inputs` | json | array of [`GroupSocket`](#groupsocket) | optional, The group's inputs beside the geometry, in order: a Geometry Nodes modifier's settings, a Group node's inputs. |
| `key` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `links` | list | `Link` |  |
| `name` | string |  |  |
| `nodes` | list | `Node` |  |
| `outputs` | json | array of [`GroupSocket`](#groupsocket) | optional, The group's outputs beside the geometry, in order, which a Group node using the group gives. |
| `tree` | string |  | optional |

### `Object`

tool id `object:` + `key`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `animation` | list | `Channel` |  |
| `bones` | list | `Bone` |  |
| `castsShadow` | boolean |  | optional, `false` when the object keeps no light from what is behind it; it is still drawn, lit and in the shadow of others. Of a light, `false` when nothing casts a shadow in its light. Left out when it casts a shadow. |
| `color` | json | [`Rgba`](#rgba) | optional, The object's own colour, which a material's Object Info node reads; left out when it is white. |
| `constraints` | list | `Constraint` |  |
| `data` | json | object tagged by `kind`: `mesh`, `light`, `camera`, `empty`, `armature`, `curve`, `text`, `lattice`, `surface`; members `power`, `radius`, `height`, `spotSize`, `angle`, `spotBlend`, `lens`, `sensor` and 19 more | What the object is, told apart by `kind` (the same word as the object's `kind`). A mesh's geometry is the `mesh` asset, an armature's bones are its `bones` records and a text's letters its `text` field, so their data holds only `kind`. |
| `hair` | blob | [`kdm.AssetRef`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmassetref) | optional |
| `hidden` | boolean |  | "hidden" |
| `key` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `kind` | enum | one of `mesh`, `light`, `camera`, `empty`, `armature`, `curve`, `text`, `lattice`, `surface` | read-only |
| `lineArt` | string |  | optional |
| `location` | json | [`Vector`](#vector) | position, Where the object is, in metres, in its parent's space. |
| `material` | integer |  | optional, read-only, ≥ 1, ≤ 4294967295 |
| `mesh` | blob | [`kdm.AssetRef`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmassetref) | optional |
| `modifiers` | list | `Modifier` |  |
| `name` | string |  |  |
| `nla` | list | `NlaTrack` |  |
| `nlaAction` | json | [`ActionBlend`](#actionblend) | optional, How the object's own keys go on top of its NLA tracks; left out at its defaults (replace, influence 1, hold). |
| `parent` | integer |  | optional, read-only, position, ≥ 1, ≤ 4294967295 |
| `parentInverse` | json | [`Matrix`](#matrix) | optional, position, The inverse of the parent's world matrix when the parent was set, so parenting does not move the object; left out when it is the identity. |
| `particles` | list | `ParticleSystem` |  |
| `physics` | json | [`ObjectPhysics`](#objectphysics) | optional, Rigid body, cloth, soft body, collision, force field and rigid body constraint settings. |
| `rotation` | json | [`Vector`](#vector); in degrees | position, XYZ Euler angles, X applied first; right-handed (a positive angle turns the next axis toward the one after it). |
| `scale` | json | [`Vector`](#vector) | position, The scale along each local axis, 1 being the object's own size. |
| `text` | text | plain text |  |
| `tweak` | json | [`Tweak`](#tweak); members `track`, `strip` | optional, The NLA strip being tweaked: its action's keys are the object's own until tweaking ends. |
| `unseenBy` | json | array of one of `camera`, `diffuse`, `glossy`, `transmission` | optional, What does not see the object in path-traced renders, as if it were not there: the camera, matt surfaces (they get no light from it), glossy ones (they do not reflect it), what is behind glass. Left out when everything does. |

`Object.data` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `power` | number (≥ 0) |  |  |  |
| `radius` | number (≥ 0) |  |  |  |
| `height` | number (≥ 0) |  |  |  |
| `spotSize` | number (≥ 1, ≤ 180) |  |  |  |
| `angle` | number (≥ 0, ≤ 180) |  |  |  |
| `spotBlend` | number (≥ 0, ≤ 1) |  |  |  |
| `lens` | number (≥ 0.001, ≤ 5) |  |  |  |
| `sensor` | number (≥ 0.001, ≤ 0.20000000298023224) |  |  |  |
| `sensorHeight` | number (≥ 1.401298464324817e-45) |  |  |  |
| `clipStart` | number (≥ 0.00009999999747378752) |  |  |  |
| `clipEnd` | number (≥ 0.00019999999494757503) |  |  |  |
| `orthoScale` | number (≥ 0.0010000000474974513) |  |  |  |
| `size` | number (≥ 1.401298464324817e-45) |  |  |  |
| `extrude` | number (≥ 0, ≤ 1000000) |  |  |  |
| `bevelDepth` | number (≥ 0, ≤ 1000000) |  |  |  |
| `bevelResolution` | number (≥ 0, ≤ 64, multiple of 1) |  |  |  |
| `offset` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `lineSpacing` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `characterSpacing` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `wordSpacing` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `offsetX` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `offsetY` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `shear` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `boxWidth` | number (≥ 0, ≤ 1000000) |  |  |  |
| `boxHeight` | number (≥ 0, ≤ 1000000) |  |  |  |
| `boxX` | number (≥ -1000000, ≤ 1000000) |  |  |  |
| `boxY` | number (≥ -1000000, ≤ 1000000) |  |  |  |

`Object.data` variants:

Told apart by `kind`:
- `mesh`: no further members
- `light`: `lightKind`: one of `point`, `sun`, `spot`, `area`; `color`: [`Rgb`](#rgb); `power`: number; `radius`: number; `height`: number (≥ 0) (optional); `round`: boolean (optional); `spotSize`: number; `angle`: number (≥ 0, ≤ 180) (optional); `spotBlend`: number (≥ 0, ≤ 1) (optional); `softFalloff`: boolean (optional)
- `camera`: `lens`: number; `sensor`: number; `sensorHeight`: number; `sensorFit`: one of `auto`, `horizontal`, `vertical`; `clipStart`: number; `clipEnd`: number; `orthographic`: boolean; `orthoScale`: number; `dof`: object: `enabled`, `fStop`, `focusDistance`, `focusObject`, `blades`, `rotation`, `ratio` (optional)
- `empty`: `size`: number
- `armature`: no further members
- `curve`: `splines`: array of [`Spline`](#spline); `dimensions`: one of `2d`, `3d`; `fillMode`: one of `full`, `half`, `both`, `front`, `back`, `none`; `bevelDepth`: number; `bevelResolution`: integer; `extrude`: number; `offset`: number; `fillCaps`: boolean; `resolution`: integer; `bevelObject`: integer (optional); `taperObject`: integer (optional); `taperRadius`: one of `override`, `multiply`, `add` (optional)
- `text`: `fontSize`: number; `extrude`: number; `bevelDepth`: number; `bevelResolution`: integer; `align`: one of `left`, `center`, `right`, `justify`, `flush`; `lineSpacing`: number; `characterSpacing`: number; `wordSpacing`: number; `offsetX`: number; `offsetY`: number; `shear`: number; `resolution`: integer; `fontFamily`: string; `verticalAlign`: one of `topBaseline`, `top`, `center`, `bottom`, `bottomBaseline` (optional); `boxWidth`: number (optional); `boxHeight`: number (optional); `boxX`: number (optional); `boxY`: number (optional); `overflow`: one of `none`, `scale`, `truncate` (optional); `followCurve`: integer (optional)
- `lattice`: `resolution`: object: `u`, `v`, `w`; `points`: array of [`Vector`](#vector); `interpolation`: one of `bspline`, `linear`
- `surface`: `patches`: array of [`Patch`](#patch); `smooth`: boolean

`Object.data.dof` members (variant `camera`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `enabled` | boolean |  | required |  |
| `fStop` | number |  | required | The aperture as an f-number. |
| `focusDistance` | number | metres | required | How far in front of the camera is sharp. |
| `focusObject` | integer |  |  | An object (`Object.key`) kept in focus instead. |
| `blades` | integer |  | required | The opening's blades: 0 for round, 3 to 64 for a polygon. |
| `rotation` | number | degrees | required | The blades' turn. |
| `ratio` | number | fraction | required | The opening's height over its width. |

`Object.data.resolution` members (variant `lattice`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `u` | integer |  | required |  |
| `v` | integer |  | required |  |
| `w` | integer |  | required |  |

`Object.tweak` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `track` | number (≥ 0, ≤ 255, multiple of 1) |  | required |  |
| `strip` | number (≥ 0, ≤ 1023, multiple of 1) |  | required |  |

### `ParticleSystem`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `data` | json | [`ParticleSettings`](#particlesettings); members `childLengthFactor`, `childLengthThreshold`, `clumpShape`, `clumpNoiseScale`, `strandRoughness`, `roughnessScale`, `tipWidth`, `strandShape` |  |
| `name` | string |  |  |

`ParticleSystem.data` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `childLengthFactor` | number (≥ 0, ≤ 1) |  |  |  |
| `childLengthThreshold` | number (≥ 0, ≤ 1) |  |  |  |
| `clumpShape` | number (≥ -1, ≤ 1) |  |  |  |
| `clumpNoiseScale` | number (≥ 0) |  |  |  |
| `strandRoughness` | number (≥ 0) |  |  |  |
| `roughnessScale` | number (≥ 9.999999974752427e-7) |  |  |  |
| `tipWidth` | number (≥ 0) |  |  |  |
| `strandShape` | number (≥ -1, ≤ 1) |  |  |  |

## Definitions

The value shapes the schema defines once and names by `type` (KitModel M31):

### `ActionBlend`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `blend` | [`BlendType`](#blendtype) |  | required |  |
| `influence` | number | fraction | required |  |
| `extrapolation` | [`Extrapolation`](#extrapolation) |  | required |  |

### `ActionChannel`

One component of a property in an action.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `property` | [`AnimatedProperty`](#animatedproperty) |  | required |  |
| `index` | integer |  | required | The component. |
| `path` | string |  |  | The bone or shape key. |
| `keys` | array of [`Keyframe`](#keyframe) |  | required |  |
| `modifiers` | array of [`FModifier`](#fmodifier) |  |  |  |

### `AnimatedProperty`

What a channel animates; a bone's and a shape key's properties name the bone or the key in `path`.

Value: one of `location`, `rotation`, `scale`, `hidden`, `power`, `color`, `lens`, `baseColor`, `boneLocation`, `boneRotation`, `boneScale`, `shapeKey`.

### `Axes`

A flag per axis.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `x` | boolean |  | required |  |
| `y` | boolean |  | required |  |
| `z` | boolean |  | required |  |

### `AxisRanges`

Per axis, lower and upper; an axis left out is free.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `x` | [`Range`](#range) |  |  |  |
| `y` | [`Range`](#range) |  |  |  |
| `z` | [`Range`](#range) |  |  |  |

### `AxisValues`

Per axis, a value; an axis left out has none.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `x` | number |  |  |  |
| `y` | number |  |  |  |
| `z` | number |  |  |  |

### `BlendType`

Value: one of `replace`, `combine`, `add`, `subtract`, `multiply`.

### `BoneData`

A bone without its name and constraints (the record's `name` and `constraints`).

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `head` | [`Vector`](#vector) |  | required | In metres: where the bone starts, in the armature's space at rest. |
| `tail` | [`Vector`](#vector) |  | required | In metres: where the bone ends. |
| `roll` | number | degrees | required | The turn about the bone's own axis. |
| `parent` | string |  |  | The parent bone's name. |
| `connected` | boolean |  | `false` |  |
| `deform` | boolean |  | required |  |
| `pose` | object: `location`, `rotation`, `shearXy`, `shearXz`, `shearYz`, `scale` |  |  | The bone's pose in its rest space; left out at rest. |
| `segments` | integer (≥ 1, ≤ 32) |  | `1` | Number of deformation segments along the bone. |
| `headHandle` | string |  |  | Bone controlling the tangent at the head. |
| `tailHandle` | string |  |  | Bone controlling the tangent and twist at the tail. |
| `headEase` | number (≥ 0, ≤ 5) |  | `1` | Relative curve handle length at the bone head. |
| `tailEase` | number (≥ 0, ≤ 5) |  | `1` | Relative curve handle length at the bone tail. |
| `headRadius` | number | metres | `0.1` |  |
| `tailRadius` | number | metres | `0.05` |  |
| `envelopeDistance` | number | metres | `0.25` |  |
| `envelopeWeight` | number |  | `1` |  |
| `envelopeMultiply` | boolean |  | `false` |  |
| `shape` | object: `object`, `translation`, `rotation`, `scale`, `boneSize`, `wire` |  |  | An object whose mesh draws the bone. |

`BoneData.pose` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `location` | [`Vector`](#vector) |  | required | Metres. |
| `rotation` | [`Vector`](#vector) | degrees | required | XYZ Euler angles. |
| `shearXy` | number |  | `0` | Shear along X per unit of scaled Y before rotation. |
| `shearXz` | number |  | `0` | Shear along X per unit of scaled Z before rotation. |
| `shearYz` | number |  | `0` | Shear along Y per unit of scaled Z before rotation. |
| `scale` | [`Vector`](#vector) |  | required |  |

`BoneData.shape` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `object` | integer |  | required | `Object.key`. |
| `translation` | [`Vector`](#vector) |  | `[0,0,0]` | Metres. |
| `rotation` | [`Vector`](#vector) | degrees | `[0,0,0]` | XYZ Euler angles. |
| `scale` | [`Vector`](#vector) |  | `[1,1,1]` |  |
| `boneSize` | boolean |  | `true` |  |
| `wire` | boolean |  | `false` |  |

### `ConstraintData`

A constraint without its name (the record's `name`), told apart by `kind`. Angles are in degrees.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `enabled` | boolean |  | required |  |
| `influence` | number | fraction | required |  |

Told apart by `kind`:

- `trackTo`: `target`: [`Target`](#target) (optional); `trackAxis`: [`TrackAxis`](#trackaxis); `upAxis`: one of `x`, `y`, `z`
- `dampedTrack`: `target`: [`Target`](#target) (optional); `trackAxis`: [`TrackAxis`](#trackaxis)
- `copyLocation`: `target`: [`Target`](#target) (optional); `axes`: [`Axes`](#axes); `invert`: [`Axes`](#axes); `offset`: boolean; `ownerSpace`: [`Space`](#space) (optional); `targetSpace`: [`Space`](#space) (optional)
- `copyRotation`: `target`: [`Target`](#target) (optional); `axes`: [`Axes`](#axes); `invert`: [`Axes`](#axes); `ownerSpace`: [`Space`](#space) (optional); `targetSpace`: [`Space`](#space) (optional)
- `limitRotation`: `limit`: [`Axes`](#axes); `min`: [`Vector`](#vector); `max`: [`Vector`](#vector); `space`: [`Space`](#space)
- `childOf`: `target`: [`Target`](#target) (optional); `inverse`: [`Matrix`](#matrix); `location`: [`Axes`](#axes); `rotation`: [`Axes`](#axes); `scale`: [`Axes`](#axes)
- `ik`: `target`: [`Target`](#target) (optional); `pole`: [`Target`](#target) (optional); `poleAngle`: number; `chain`: integer; `iterations`: integer
- `stretchTo`: `target`: [`Target`](#target) (optional); `restLength`: number; `bulge`: number; `volume`: one of `xzx`, `x`, `z`, `none`; `keepAxis`: one of `swingY`, `planeX`, `planeZ`
- `floor`: `target`: [`Target`](#target) (optional); `axis`: [`TrackAxis`](#trackaxis); `offset`: number; `useRotation`: boolean
- `transform`: `target`: [`Target`](#target) (optional); `mapFrom`: [`TransformChannel`](#transformchannel); `mapTo`: [`TransformChannel`](#transformchannel); `fromMin`: [`Vector`](#vector); `fromMax`: [`Vector`](#vector); `toMin`: [`Vector`](#vector); `toMax`: [`Vector`](#vector); `mapping`: object: `x`, `y`, `z`; `extrapolate`: boolean; `mix`: one of `add`, `replace`, `before`, `after`, `multiply` (optional); `ownerSpace`: [`Space`](#space) (optional); `targetSpace`: [`Space`](#space) (optional)
- `action`: `target`: [`Target`](#target) (optional); `action`: string (optional); `channel`: [`TransformChannel`](#transformchannel); `axis`: integer; `min`: number; `max`: number; `frameStart`: number; `frameEnd`: number; `mix`: one of `replace`, `beforeFull`, `before`, `beforeSplit`, `afterFull`, `after`, `afterSplit`; `targetSpace`: [`Space`](#space) (optional)
- `armature`: `targets`: array of object: `object`, `bone`, `weight`; `preserveVolume`: boolean
- `splineIk`: `target`: [`Target`](#target) (optional); `chain`: integer; `evenDivisions`: boolean; `chainOffset`: boolean; `curveRadius`: boolean; `yScale`: one of `none`, `fitCurve`, `boneOriginal`; `xzScale`: one of `none`, `boneOriginal`, `inversePreserve`, `volumePreserve`; `bulge`: number

`ConstraintData.mapping` members (variant `transform`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `x` | one of `x`, `y`, `z` |  | required |  |
| `y` | one of `x`, `y`, `z` |  | required |  |
| `z` | one of `x`, `y`, `z` |  | required |  |

`ConstraintData.targets[]` members (variant `armature`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `object` | integer |  | required | An armature object (`Object.key`). |
| `bone` | string |  |  |  |
| `weight` | number | fraction | required |  |

### `ControlPoint`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `co` | [`Vector`](#vector) |  | required | Metres. |
| `weight` | number |  | `1` |  |
| `radius` | number |  | `1` |  |
| `tilt` | number | degrees | `0` |  |

### `Driver`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | one of `average`, `sum`, `min`, `max`, `scripted` |  | required | How the driver combines its variables. |
| `expression` | string |  |  | A scripted driver's expression. Angles are in radians here, though the scene stores them in degrees: a variable that reads a rotation or an angle enters in radians, and a value that drives a rotation is radians. |
| `variables` | array of [`DriverVariable`](#drivervariable) |  |  |  |

### `DriverVariable`

A driver's variable, told apart by `kind`. One that reads a rotation or an angle gives the driver radians.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `name` | string |  | required |  |

Told apart by `kind`:

- `singleProperty`: `target`: integer (optional); `property`: [`AnimatedProperty`](#animatedproperty); `index`: integer; `path`: string (optional)
- `transform`: `target`: [`Target`](#target) (optional); `channel`: [`TransformChannel`](#transformchannel); `axis`: integer; `space`: one of `world`, `transform`, `local`
- `bendAngle`: `target`: [`Target`](#target) (optional)
- `axisDistance`: `a`: [`Target`](#target) (optional); `b`: [`Target`](#target) (optional); `axis`: integer
- `rotationDifference`: `a`: [`Target`](#target) (optional); `b`: [`Target`](#target) (optional)
- `distance`: `a`: [`Target`](#target) (optional); `b`: [`Target`](#target) (optional)

### `EffectorWeights`

How strongly each kind of force field acts; gravity does not follow `all`.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `all` | number | fraction | required |  |
| `gravity` | number | fraction | required |  |
| `force` | number | fraction | required |  |
| `wind` | number | fraction | required |  |
| `vortex` | number | fraction | required |  |
| `turbulence` | number | fraction | required |  |
| `drag` | number | fraction | required |  |

### `Extrapolation`

Value: one of `hold`, `holdForward`, `nothing`.

### `FModifier`

An F-curve modifier, told apart by `kind`. Angles are stored in degrees; animation evaluation computes in radians, so on a rotation channel a modifier's values (coefficients, amplitude, offsets, limits, strength) are radians.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `muted` | boolean |  | `false` |  |
| `influence` | number | fraction |  | Scales the modifier's effect; left out: full. |
| `range` | [`FrameRange`](#framerange) |  |  | Limits the modifier to a frame range; left out: everywhere. |

Told apart by `kind`:

- `generator`: `mode`: one of `expanded`, `factorized`; `coefficients`: array of number; `additive`: boolean
- `function`: `function`: one of `sin`, `cos`, `tan`, `sqrt`, `ln`, `sinc`; `amplitude`: number; `phaseMultiplier`: number; `phaseOffset`: number; `valueOffset`: number; `additive`: boolean
- `envelope`: `reference`: number; `min`: number; `max`: number; `points`: array of object: `frame`, `min`, `max`
- `cycles`: `before`: one of `none`, `repeat`, `repeatOffset`, `mirror`; `after`: one of `none`, `repeat`, `repeatOffset`, `mirror`; `beforeCount`: integer; `afterCount`: integer
- `noise`: `blend`: one of `replace`, `add`, `subtract`, `multiply`; `scale`: number; `strength`: number; `phase`: number; `offset`: number; `depth`: integer; `lacunarity`: number; `roughness`: number
- `limits`: `minX`: number (optional); `maxX`: number (optional); `minY`: number (optional); `maxY`: number (optional)
- `stepped`: `step`: number; `offset`: number; `start`: number (optional); `end`: number (optional)

`FModifier.points[]` members (variant `envelope`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `frame` | number | [`frame`](#domain-units) | required |  |
| `min` | number |  | required |  |
| `max` | number |  | required |  |

### `FrameRange`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `start` | number | [`frame`](#domain-units) | required | A frame. |
| `end` | number | [`frame`](#domain-units) | required | A frame. |
| `blendIn` | number | [`frame`](#domain-units) | required | Frames. |
| `blendOut` | number | [`frame`](#domain-units) | required | Frames. |

### `GroupSocket`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `name` | string |  | required |  |
| `kind` | one of `geometry`, `float`, `int`, `bool`, `vector`, `rotation`, `object`, `material`, `string`, `color`, `curves`, `ramp` and 2 more |  | required |  |
| `default` | any |  |  | The value a modifier or a Group node uses when it sets none; left out for an output and a socket without one. |

### `HandleType`

Value: one of `free`, `aligned`, `vector`, `auto`.

### `Keyframe`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `frame` | number | [`frame`](#domain-units) | required | The frame, on the timeline's frames. |
| `value` | number |  | required | The property's value, in its unit (metres, degrees, a fraction). |
| `interpolation` | one of `bezier`, `linear`, `constant` |  | required | How the curve runs to the next key. |

### `KeyingPath`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `target` | integer |  | required | An object or a material (`Object.key`, `Material.key`). |
| `property` | [`AnimatedProperty`](#animatedproperty) |  | required |  |
| `path` | string |  |  | The bone or shape key. |

### `Knots`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `cyclic` | boolean |  | required |  |
| `endpoint` | boolean |  | required |  |
| `bezier` | boolean |  | required |  |

### `MaterialData`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `baseColor` | [`Rgba`](#rgba) |  | required | The base colour, linear, with its alpha. |
| `metallic` | number (≥ 0, ≤ 1) | fraction | required |  |
| `roughness` | number (≥ 0, ≤ 1) | fraction | required |  |
| `sheenColor` | [`Rgb`](#rgb) |  |  | Linear fibre colour including its weight. Black disables sheen. |
| `sheenRoughness` | number (≥ 0, ≤ 1) | fraction | `0.5` | Roughness of the fibre layer. |
| `emission` | [`Rgb`](#rgb) |  | required | The emitted colour, linear. |
| `emissionStrength` | number (≥ 0) |  | required |  |
| `baseColorTexture` | string |  |  | The base colour image (sRGB), multiplied by `baseColor`: an `Image` of the scene by its asset reference (`kition-asset:<sha256>`). |
| `metallicRoughnessTexture` | string |  |  | Roughness in the green channel and metallic in the blue one, multiplying `roughness` and `metallic`: an `Image` of the scene by its asset reference. |
| `specularTexture` | string |  |  | Linear RGB specular levels by image asset reference. Each channel scales dielectric reflectance from zero to twice its value at the material's index of refraction. |
| `emissionTexture` | string |  |  | Image asset reference. Its colour multiplies the emitted light in linear RGB. |
| `normalTexture` | string |  |  | A tangent-space normal map: an `Image` of the scene by its asset reference. |
| `normalStrength` | number (≥ -10, ≤ 10) |  | `1` | How strongly the normal map bends the surface. |
| `transmission` | number (≥ 0, ≤ 1) | fraction | `0` | How much light passes through the surface. |
| `ior` | number (≥ 1, ≤ 10) |  | `1.5` | The index of refraction. |
| `procedural` | one of `none`, `rock`, `masonry`, `tiles`, `cloth`, `grass`, `foliage`, `flowers`, `mountain`, `waterfall`, `river`, `lake` and 3 more |  | `"none"` | Surface detail and interactions in fast landscape renders. |
| `alphaMode` | one of `opaque`, `clip`, `blend` |  | `"opaque"` | How the base colour's alpha is used. |
| `alphaCutoff` | number (≥ 0, ≤ 1) | fraction | `0.5` | With `clip`, the alpha below which the surface is not there. |
| `shader` | integer (≥ 1, ≤ 4294967295, multiple of 1) |  |  | A shader node group (`NodeGroup.key`) that gives the surface in place of the values above. |

### `Matrix`

An affine 4×4 matrix: where it takes the X, Y and Z axes, and its translation (its bottom row is 0, 0, 0, 1).

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `xAxis` | [`Vector`](#vector) |  | required |  |
| `yAxis` | [`Vector`](#vector) |  | required |  |
| `zAxis` | [`Vector`](#vector) |  | required |  |
| `translation` | [`Vector`](#vector) |  | required | Metres. |

### `ModifierData`

A modifier without its name (the record's `name`), told apart by `kind`. Angles are in degrees.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `enabled` | boolean |  | required | Shown in the viewport and renders. |

Told apart by `kind`:

- `mirror`: `axes`: [`Axes`](#axes); `merge`: boolean; `mergeThreshold`: number
- `array`: `count`: integer; `relativeOffset`: [`Vector`](#vector); `constantOffset`: [`Vector`](#vector); `merge`: boolean
- `subdivision`: `levels`: integer
- `solidify`: `thickness`: number; `offset`: number; `rim`: boolean; `outer`: boolean (optional); `inner`: boolean (optional)
- `triangulate`: no further members
- `weld`: `distance`: number
- `inertia`: `factor`: number; `frequency`: number; `damping`: number; `vertexGroup`: string (optional); `invertVertexGroup`: boolean (optional)
- `relax`: `factor`: number; `iterations`: integer; `vertexGroup`: string (optional); `invertVertexGroup`: boolean (optional)
- `smooth`: `factor`: number; `iterations`: integer; `preserveVolume`: boolean (optional); `vertexGroup`: string (optional); `invertVertexGroup`: boolean (optional)
- `bevel`: `width`: number; `segments`: integer; `angleLimit`: number
- `boolean`: `operation`: one of `difference`, `union`, `intersect`; `operand`: integer (optional)
- `armature`: `operand`: integer (optional); `preserveVolume`: boolean (optional); `vertexGroups`: boolean (optional); `envelopes`: boolean (optional); `vertexGroup`: string (optional); `invertVertexGroup`: boolean (optional); `multiModifier`: boolean (optional)
- `screw`: `steps`: integer; `angle`: number; `screwOffset`: number; `axis`: one of `x`, `y`, `z`
- `displace`: `strength`: number; `midLevel`: number; `direction`: one of `normal`, `x`, `y`, `z`; `noiseScale`: number; `image`: string (optional); `coordinates`: one of `local`, `global`, `uv`
- `decimate`: `mode`: one of `collapse`, `unsubdivide`, `planar`; `ratio`: number; `iterations`: integer; `angleLimit`: number
- `shrinkwrap`: `operand`: integer (optional); `wrapMethod`: one of `nearestSurface`, `project`, `nearestVertex`; `offset`: number; `positive`: boolean; `negative`: boolean
- `lattice`: `operand`: integer (optional); `strength`: number
- `wireframe`: `thickness`: number; `offset`: number
- `simpleDeform`: `mode`: one of `twist`, `bend`, `taper`, `stretch`; `axis`: one of `x`, `y`, `z`; `angle`: number; `factor`: number; `limits`: object: `min`, `max`
- `geometryNodes`: `group`: integer (optional); `inputs`: object of any (optional)
- `multires`: `levels`: integer; `sculptLevels`: integer
- `cast`: `factor`: number; `axes`: [`Axes`](#axes)

`ModifierData.limits` members (variant `simpleDeform`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `min` | number | fraction | required |  |
| `max` | number | fraction | required |  |

`ModifierData.inputs` members (variant `geometryNodes`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `*` | any |  | required |  |

### `NlaStripValue`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `name` | string |  |  | A meta strip's child's name (a track's strip has its name in its record). |
| `kind` | one of `action`, `transition`, `meta` |  | `"action"` |  |
| `children` | array of [`NlaStripValue`](#nlastripvalue) |  |  | A meta strip's strips. |
| `action` | string |  | required | The action played (`Action.name`). |
| `start` | number | [`frame`](#domain-units) | required | The scene frame the strip starts at. |
| `actionStart` | number | [`frame`](#domain-units) | required | The first of the action's frames the strip plays. |
| `actionEnd` | number | [`frame`](#domain-units) | required | The last of the action's frames the strip plays. |
| `scale` | number |  | `1` |  |
| `repeat` | number |  | `1` |  |
| `reversed` | boolean |  | `false` |  |
| `blendIn` | number | [`frame`](#domain-units) | `0` | Frames. |
| `blendOut` | number | [`frame`](#domain-units) | `0` | Frames. |
| `autoBlend` | boolean |  | `false` |  |
| `extrapolation` | [`Extrapolation`](#extrapolation) |  | `"hold"` |  |
| `blend` | [`BlendType`](#blendtype) |  | `"replace"` |  |
| `influence` | number | fraction |  | A fixed influence, in place of the blends in and out. |
| `muted` | boolean |  | `false` |  |

### `ObjectPhysics`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `rigidBody` | object: `kind`, `enabled`, `animated`, `mass`, `friction`, `restitution`, `linearDamping`, `angularDamping` and 6 more |  |  |  |
| `cloth` | object: `effectorWeights`, `quality`, `mass`, `airDamping`, `tension`, `compression`, `shear`, `bending` and 4 more |  |  |  |
| `softBody` | object: `effectorWeights`, `mass`, `friction`, `speed`, `goal`, `goalGroup`, `goalDefault`, `goalMin` and 12 more |  |  |  |
| `collision` | object: `thickness`, `friction`, `damping` |  |  |  |
| `field` | object: `kind`, `strength`, `flow`, `falloffPower`, `maxDistance`, `minDistance`, `size`, `seed` and 2 more |  |  | A force field around the object. |
| `rigidConstraint` | object: `kind`, `enabled`, `object1`, `object2`, `disableCollisions`, `breakable`, `breakingThreshold`, `angleLimit` and 12 more |  |  | A rigid body constraint joining two bodies at this object's origin, along its axes. |

`ObjectPhysics.rigidBody` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | one of `active`, `passive` |  | required |  |
| `enabled` | boolean |  | required |  |
| `animated` | boolean |  | required |  |
| `mass` | number |  | required | Kilograms. |
| `friction` | number |  | required |  |
| `restitution` | number | fraction | required |  |
| `linearDamping` | number | fraction | required |  |
| `angularDamping` | number | fraction | required |  |
| `shape` | one of `box`, `sphere`, `capsule`, `cylinder`, `convexHull`, `mesh` |  | required |  |
| `margin` | number | metres | required |  |
| `deactivation` | boolean |  | required |  |
| `startDeactivated` | boolean |  | required |  |
| `deactivateLinear` | number | [`mPerSecond`](#domain-units) | required | Metres per second. |
| `deactivateAngular` | number | [`degPerSecond`](#domain-units) | required |  |

`ObjectPhysics.cloth` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `effectorWeights` | [`EffectorWeights`](#effectorweights) |  | required |  |
| `quality` | integer |  | required | Steps per frame. |
| `mass` | number |  | required | Kilograms per vertex. |
| `airDamping` | number |  | required |  |
| `tension` | number |  | required |  |
| `compression` | number |  | required |  |
| `shear` | number |  | required |  |
| `bending` | number |  | required |  |
| `pinGroup` | string |  |  | A vertex group whose vertices stay where the mesh puts them. |
| `collisionDistance` | number | metres | required |  |
| `selfCollision` | boolean |  | required |  |
| `selfDistance` | number | metres | required |  |

`ObjectPhysics.softBody` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `effectorWeights` | [`EffectorWeights`](#effectorweights) |  | required |  |
| `mass` | number |  | required | Kilograms per vertex. |
| `friction` | number |  | required |  |
| `speed` | number | fraction | required |  |
| `goal` | boolean |  | required |  |
| `goalGroup` | string |  |  |  |
| `goalDefault` | number | fraction | required |  |
| `goalMin` | number | fraction | required |  |
| `goalMax` | number | fraction | required |  |
| `goalStiffness` | number |  | required |  |
| `goalDamping` | number |  | required |  |
| `edges` | boolean |  | required |  |
| `pull` | number |  | required |  |
| `push` | number |  | required |  |
| `damping` | number |  | required |  |
| `bending` | number |  | required |  |
| `selfCollision` | boolean |  | required |  |
| `ballSize` | number | fraction | required |  |
| `frameStart` | integer | [`frame`](#domain-units) | required |  |
| `frameEnd` | integer | [`frame`](#domain-units) | required |  |

`ObjectPhysics.collision` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `thickness` | number | metres | required |  |
| `friction` | number |  | required |  |
| `damping` | number |  | required |  |

`ObjectPhysics.field` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | one of `force`, `wind`, `vortex`, `turbulence`, `drag` |  | required |  |
| `strength` | number |  | required | Metres per second squared on a particle at the origin. |
| `flow` | number |  | required |  |
| `falloffPower` | number |  | required |  |
| `maxDistance` | number | metres |  |  |
| `minDistance` | number | metres |  |  |
| `size` | number | metres | required |  |
| `seed` | integer |  | required |  |
| `linearDrag` | number |  | required |  |
| `quadraticDrag` | number |  | required |  |

`ObjectPhysics.rigidConstraint` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | one of `fixed`, `point`, `hinge`, `slider`, `genericSpring`, `motor` |  | required |  |
| `enabled` | boolean |  | required |  |
| `object1` | integer |  |  | A body joined (`Object.key`). |
| `object2` | integer |  |  |  |
| `disableCollisions` | boolean |  | required |  |
| `breakable` | boolean |  | required |  |
| `breakingThreshold` | number |  | required | An impulse in newton seconds. |
| `angleLimit` | object: `min`, `max` |  |  | Hinge: lower and upper turn about Z. |
| `distanceLimit` | object: `min`, `max` |  |  | Slider: lower and upper slide along X. |
| `linearLimits` | [`AxisRanges`](#axisranges) |  |  | Generic spring: the range each axis moves in, in metres. |
| `angularLimits` | [`AxisRanges`](#axisranges) | degrees |  | Generic spring: the range each axis turns in. |
| `linearSprings` | [`AxisValues`](#axisvalues) |  |  | Generic spring: a spring's stiffness along each axis, in newtons per metre. |
| `angularSprings` | [`AxisValues`](#axisvalues) |  |  | Generic spring: a spring's stiffness about each axis, in newton metres per radian. |
| `springDamping` | number |  | required |  |
| `linearMotor` | boolean |  | required |  |
| `angularMotor` | boolean |  | required |  |
| `linearTargetVelocity` | number | [`mPerSecond`](#domain-units) | required | Metres per second. |
| `angularTargetVelocity` | number | [`degPerSecond`](#domain-units) | required |  |
| `linearMaxImpulse` | number |  | required |  |
| `angularMaxImpulse` | number |  | required |  |

### `ParticleSettings`

A particle system without its name (the record's `name`). Velocities in metres per second, frames on the timeline's frames.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | one of `emitter`, `hair` |  | required |  |
| `physics` | one of `newtonian`, `boids` |  | required |  |
| `boids` | object: `airSpeedMax`, `airAccMax`, `airAngularMax`, `airPersonalSpace`, `rules` |  | required |  |
| `seed` | integer |  | required |  |
| `count` | integer |  | required |  |
| `frameStart` | number | [`frame`](#domain-units) | required |  |
| `frameEnd` | number | [`frame`](#domain-units) | required |  |
| `lifetime` | number | [`frame`](#domain-units) | required | Frames a particle lives. |
| `lifetimeRandom` | number | fraction | required |  |
| `emitFrom` | one of `faces`, `verts`, `volume` |  | required |  |
| `distribution` | one of `jittered`, `random` |  | required |  |
| `normalVelocity` | number |  | required |  |
| `objectVelocity` | [`Vector`](#vector) |  | required | Velocity in emitter space. A generated hair tip follows this velocity for four seconds of growth, scaled by its length group. |
| `randomVelocity` | number |  | required |  |
| `gravity` | number | fraction | required | How strongly the scene's gravity pulls. |
| `drag` | number | fraction | required | The share of speed lost per second. |
| `timestep` | number | milliseconds | required | Simulated time per frame (40 by default). |
| `colliders` | array of integer |  |  | Objects particles bounce off (`Object.key`). |
| `bounce` | number | fraction | required |  |
| `dieOnCollision` | boolean |  | required |  |
| `renderAs` | one of `halo`, `object`, `none` |  | required |  |
| `instanceObject` | integer |  |  | The object (`Object.key`) copied at each particle. |
| `size` | number | metres | required |  |
| `sizeRandom` | number | fraction | required |  |
| `rotationRandom` | number | fraction | required |  |
| `hairLength` | number | metres | required |  |
| `segments` | integer |  | required |  |
| `children` | one of `none`, `simple`, `interpolated` |  | required |  |
| `childCount` | integer |  | required |  |
| `childRadius` | number | metres | required |  |
| `clump` | number | fraction | `0` | Fraction by which child tips gather toward their guide. |
| `tipSpread` | number | metres | `0` | Maximum random displacement at a child tip. |
| `tipShape` | number |  | `1` | Exponent of tip spread along the strand. |
| `useModifierStack` | boolean |  | `false` | Grow procedural hair on the deformed surface with velocity in emitter space. |
| `useEmitterUv` | boolean |  | `false` | Use the emitter UV at each face hair root instead of a lengthwise ramp. |
| `showParents` | boolean |  | `true` | Show guide strands together with their children. |
| `childLengthFactor` | number (≥ 0, ≤ 1) | fraction | `1` | Fraction of guide length retained by shorter children. |
| `childLengthThreshold` | number (≥ 0, ≤ 1) | fraction | `0` | Fraction of children left at full length. |
| `clumpShape` | number (≥ -1, ≤ 1) |  | `0` | Guide attraction along the strand. Negative values concentrate it near the tip. |
| `clumpNoiseScale` | number (≥ 0) | metres | `0` | Spatial scale of the noise that varies guide attraction. Zero disables variation. |
| `strandRoughness` | number (≥ 0) | metres | `0` | Amplitude of coherent bends in child strands. |
| `roughnessScale` | number (≥ 0.000001) | metres | `1` | Spatial scale of the bends in emitter space. |
| `tipWidth` | number (≥ 0) | metres | `0` | Strand width at its tip before closing. |
| `closeTip` | boolean |  | `true` | Taper the last segment to a point. |
| `strandShape` | number (≥ -1, ≤ 1) |  | `0` | Width profile from root to tip. Negative values narrow the strand earlier. |
| `strandWidth` | number | metres | required |  |
| `material` | integer |  |  | Strand material (Material.key). Omit to use the emitter material. |
| `lengthGroup` | string |  |  | Vertex group scaling strand length at the root. |
| `densityGroup` | string |  |  | The vertex group whose weights set how densely particles start. |
| `dynamics` | object: `quality`, `mass`, `stiffness`, `damping`, `airDamping`, `pinStiffness`, `collision`, `collisionDistance` |  |  | Hair dynamics. |

`ParticleSettings.boids` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `airSpeedMax` | number | [`mPerSecond`](#domain-units) | required | Metres per second. |
| `airAccMax` | number | fraction | required |  |
| `airAngularMax` | number | fraction | required |  |
| `airPersonalSpace` | number |  | required |  |
| `rules` | array of object: `kind`, `target` |  | required |  |

`ParticleSettings.dynamics` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `quality` | integer |  | required | Steps per frame. |
| `mass` | number |  | required | Kilograms per point. |
| `stiffness` | number |  | required |  |
| `damping` | number |  | required |  |
| `airDamping` | number |  | required |  |
| `pinStiffness` | number |  | required |  |
| `collision` | boolean |  | required |  |
| `collisionDistance` | number | metres | required |  |

### `Patch`

One NURBS patch of a surface.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `points` | array of [`ControlPoint`](#controlpoint) |  | required | countU × countV points, U changing fastest. |
| `countU` | integer |  | required |  |
| `countV` | integer |  | required |  |
| `orderU` | integer |  | required |  |
| `orderV` | integer |  | required |  |
| `resolutionU` | integer |  | required |  |
| `resolutionV` | integer |  | required |  |
| `knotsU` | [`Knots`](#knots) |  | required |  |
| `knotsV` | [`Knots`](#knots) |  | required |  |

### `PhysicsWorld`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `gravity` | [`Vector`](#vector) |  | required | Gravity in metres per second squared. |
| `substeps` | integer (≥ 1, ≤ 100, multiple of 1) |  | required | Solver steps per frame. |
| `iterations` | integer (≥ 1, ≤ 100, multiple of 1) |  | required | Constraint solver iterations per step. |
| `timeScale` | number (≥ 0, ≤ 100) | fraction | required | How fast simulated time runs against the timeline. |
| `frameStart` | integer (≥ -2147483648, ≤ 2147483647, multiple of 1) | [`frame`](#domain-units) | required | The first frame the bake covers. |
| `frameEnd` | integer (≥ -2147483648, ≤ 2147483647, multiple of 1) | [`frame`](#domain-units) | required | The last frame the bake covers. |

### `Range`

A range's lower and upper ends.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `min` | number |  | required |  |
| `max` | number |  | required |  |

### `RenderSettings`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `landscape` | boolean |  | `false` | Fast camera landscape lighting, animated sky and procedural surfaces. |
| `filterScale` | number (≥ 0, ≤ 4) | fraction | `0` | Camera filter radius divided by output pixel pitch. Zero keeps the box average. |
| `width` | integer (≥ 1, ≤ 8192, multiple of 1) | pixels | required |  |
| `height` | integer (≥ 1, ≤ 8192, multiple of 1) | pixels | required |  |
| `compositor` | integer (≥ 1, ≤ 4294967295, multiple of 1) |  |  | The compositing node group (`NodeGroup.key`) renders pass through. |
| `compositing` | boolean |  | `true` | Renders pass through the compositing group. |
| `sequencer` | boolean |  | `true` | Renders show the sequencer's strips. |
| `motionBlur` | object: `enabled`, `shutter`, `position` |  |  | Motion blur; left out when it is off with its default shutter. |
| `ambientOcclusion` | object: `enabled`, `distance`, `strength` |  |  | Ambient occlusion in fast renders; left out at its defaults (on, automatic distance, strength 1). |
| `colorManagement` | object: `view`, `look`, `exposure` |  |  | How a final render's light becomes the picture; left out at its defaults. |

`RenderSettings.motionBlur` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `enabled` | boolean |  | required |  |
| `shutter` | number | [`frame`](#domain-units) | required | How long the shutter is open, in frames. |
| `position` | one of `center`, `start`, `end` |  | required | Where the shutter's opening sits around the frame. |

`RenderSettings.ambientOcclusion` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `enabled` | boolean |  | required |  |
| `distance` | number | metres |  | How far around a point other surfaces occlude it; left out: worked out from the scene's size. |
| `strength` | number |  | required | How much of the occlusion shows: 0 none, 1 all of it, up to 4. |

`RenderSettings.colorManagement` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `view` | one of `standard`, `agx`, `khronosPbrNeutral`, `raw` |  | required | The view transform. |
| `look` | one of `none`, `punchy`, `greyscale`, `veryHighContrast`, `highContrast`, `mediumHighContrast`, `mediumLowContrast`, `lowContrast`, `veryLowContrast` |  | required | The grade after the view transform. |
| `exposure` | number |  | required | Stops: light is scaled by 2 to this power. |

### `Rgb`

An opaque colour: kition-sdk's `kdm.Color` with the `rgbFloat` base.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `rgbFloat` | [number, number, number] | fraction | required | Red, green and blue, linear, 1 being full (a light's or an emission's colour may go above). |

### `Rgba`

A colour with its opacity: kition-sdk's `kdm.Color` with the `rgbFloat` base.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `rgbFloat` | [number, number, number] | fraction | required | Red, green and blue, linear. |
| `alpha` | number | fraction |  | Opacity, 0 to 1; left out when 1. |

### `Space`

The space a constraint reads its owner or target in.

Value: one of `world`, `local`, `pose`, `localWithParent`.

### `Spline`

One spline of a curve, told apart by `kind`; points in the curve's own space, in metres.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `cyclic` | boolean |  | required |  |

Told apart by `kind`:

- `bezier`: `points`: array of object: `co`, `left`, `right`, `leftKind`, `rightKind`, `radius`, `tilt`; `resolution`: integer
- `poly`: `points`: array of [`ControlPoint`](#controlpoint)
- `nurbs`: `points`: array of [`ControlPoint`](#controlpoint); `order`: integer; `endpoint`: boolean; `resolution`: integer

`Spline.points[]` members (variant `bezier`):

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `co` | [`Vector`](#vector) |  | required | Metres. |
| `left` | [`Vector`](#vector) |  | required | Metres. |
| `right` | [`Vector`](#vector) |  | required | Metres. |
| `leftKind` | [`HandleType`](#handletype) |  | required |  |
| `rightKind` | [`HandleType`](#handletype) |  | required |  |
| `radius` | number |  | `1` | Scales the bevel at this point. |
| `tilt` | number | degrees | `0` |  |

### `Target`

An object, or a bone of an armature object.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `object` | integer |  | required | An object (`Object.key`). |
| `bone` | string |  |  | A bone of that armature, by name. |

### `Timeline`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `start` | integer (≥ -1048574, ≤ 1048574, multiple of 1) | [`frame`](#domain-units) | required | The first frame. |
| `end` | integer (≥ -1048574, ≤ 1048574, multiple of 1) | [`frame`](#domain-units) | required | The last frame. |
| `fps` | number (≥ 1.401298464324817e-45, ≤ 1000) |  | required | Frames per second. |

### `TrackAxis`

Value: one of `x`, `y`, `z`, `negX`, `negY`, `negZ`.

### `TransformChannel`

Value: one of `location`, `rotation`, `scale`.

### `Tweak`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `track` | integer (≥ 0, ≤ 255, multiple of 1) |  | required | The track's place in `nla`, from 0. |
| `strip` | integer (≥ 0, ≤ 1023, multiple of 1) |  | required | The strip's place in the track, from 0. |
| `action` | string |  | required | The action the strip plays (`Action.name`). |
| `upperStack` | boolean |  | `false` | The tracks above are evaluated too. |
| `stash` | array of [`ActionChannel`](#actionchannel) |  |  | The object's own keys, put aside. |

### `Vector`

x, y and z.

Value: [number, number, number].

### `World`

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `color` | [`Rgb`](#rgb) |  | required | The background colour, linear. |
| `strength` | number (≥ 0) |  | required | How strongly the colour (or the image) lights the scene. |
| `image` | string |  |  | An equirectangular image the world shows and lights with instead of its colour: an `Image` of the scene by its asset reference (`kition-asset:<sha256>`, its `asset`). |
| `rotation` | number | degrees | `0` | The image's turn about the up axis. |
| `volume` | integer (≥ 1, ≤ 4294967295, multiple of 1) |  |  | A shader node group (`NodeGroup.key`) whose Material Output's volume fills the space between surfaces. |
| `surface` | integer (≥ 1, ≤ 4294967295, multiple of 1) |  |  | A shader node group (`NodeGroup.key`) whose Material Output's surface is the light from each direction, in place of the colour and the image. Its coordinates are the direction; `strength` and `rotation` act on it as on an image. |

## Domain units

The units of the kit's domain the schema declares (`units`), beside KitModel M29's; a `unit` names one of them:

| Unit | What it is |
| --- | --- |
| `degPerSecond` | degrees per second (an angular speed) |
| `frame` | frames of the scene's timeline: a frame number, or a count or span of frames |
| `hz` | per second (a frequency or a rate) |
| `mPerSecond` | metres per second (a speed) |

## Shared types

The shared types this format stores, defined in kition-base:

- [`kdm.CommentAnchor`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentanchor)
- [`kdm.CommentMentions`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentmentions)

## Not yet described

The schema describes every value.

<!-- kition-format:end -->
## A minimal file

The content of a scene holding one empty, as the kit stores it (a test checks that this is what it
stores, its minted ids aside: the document's id and the empty's object id):

```json
{
  "kdm": 1,
  "kit": "kit.scene",
  "docId": "01a24b0f-6c1e-7a3d-9e2b-4f5a6b7c8d90",
  "schemaVersion": 1,
  "objects": {
    "01a24b0f-6c1e-7a3d-9e2b-4f5a6b7c8d91": {
      "$type": "Object",
      "data": { "kind": "empty", "size": 1 },
      "hidden": false,
      "key": 1,
      "kind": "empty",
      "location": [0, 0, 0],
      "name": "Empty",
      "rotation": [0, 0, 0],
      "scale": [1, 1, 1]
    },
    "scene": {
      "$type": "Scene",
      "objects": ["01a24b0f-6c1e-7a3d-9e2b-4f5a6b7c8d91"],
      "render": { "height": 1080, "width": 1920 },
      "timeline": { "end": 250, "fps": 24, "start": 1 },
      "world": { "color": { "rgbFloat": [0.05087999999523163, 0.05087999999523163, 0.05087999999523163] }, "strength": 1 }
    }
  }
}
```

- `kdm`, `kit`, `docId`, `schemaVersion`: the KDM version, the kit, the document's id (the one
  `meta.json` names) and its minimum schema version.
- `objects`: every object by its id; `scene` is the root.
- The empty: its `data` (`kind` `empty`, drawn with axes 1 m long), not hidden, its tool id
  `key` 1, its `kind`, and its transform: at the origin in metres, not turned (degrees), at its own
  size. Its empty stacks (modifiers, constraints, animation, ...) are left out, as are its parent,
  material and physics, which it has none of.
- The scene: its `objects` in order; the render size in pixels; the timeline from frame 1 to 250 at
  24 frames a second; the world's linear grey and its strength. The scene has no camera, materials,
  images, node groups, actions or keying sets, so those are left out, and its physics world and
  its render settings beyond the size hold their defaults, so they are left out too.
