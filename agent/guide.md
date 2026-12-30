# Scene kit

The Scene kit opens, edits and checks 3D scenes (`.kscene`): meshes, curves, texts, lattices,
lights, cameras and empties with their transforms, materials, modifiers and keyframes, plus the
world and the render settings. An agent can make and shape objects, give them materials, light and
frame the scene, key objects and cameras, check the scene, import glTF, FBX, USD, OBJ, STL and
`.blend` files, and export GLB, glTF, OBJ, STL, FBX, USD and PNG renders.

<!-- agent-start -->
## Start here

One rule: name everything by the typed id `scene_inspect` reads (`object:3`, `material:7`,
`modifier:12`), in the command's own `id` (one) or `ids` (a list). A name, a number, a point and
the person's selection name nothing. Each value has one form: points and vectors `[x, y, z]`
(metres, Z up), rotations in degrees (XYZ Euler), colours `{"rgbFloat": [r, g, b]}` (linear, with
`"alpha"` when not opaque), times whole frames (`frame`) but a preview's, which is seconds
(`target.time`).

1. `scene_create` for a new scene (a cube, a light and a camera), or `scene_inspect` for one that
   exists: `details.objects` lists each object's `id`, `location`, `rotation`, `scale`,
   `worldLocation`, and a mesh's `mesh.positions` and `mesh.faces` (what `vertices` and `faces`
   count, from 0).
2. One `scene_run` with your steps, `basis` the last `revision` you read. A step that makes
   something answers its `id`; give that step `as` and later steps write `"$name"` for it.
3. Look with `scene_inspect` `{"preview": true, "target": {"view": "camera", "time": 1}}`, fix
   what `scene_check` reports, and render with `scene_export`.

`location`, `rotation` and `scale` are an object's own values: with a parent they are relative to
the parent as it stood when the object was parented, so they equal the world values until the
parent moves; `worldLocation` reads where it is now.

```json
scene_create {"path": "Shelf.kscene"}
scene_run {"path": "Shelf.kscene", "steps": [
  {"command": "material.new", "params": {"name": "Oak", "baseColor": {"rgbFloat": [0.45, 0.28, 0.12]}, "roughness": 0.6}, "as": "oak"},
  {"command": "mesh.add", "params": {"shape": "cylinder", "radius": 1, "depth": 0.2, "location": [0, 0, 1.1], "material": "$oak", "name": "Top"}, "as": "top"},
  {"command": "mesh.add", "params": {"shape": "uvSphere", "radius": 0.3, "location": [0, 0, 1.5], "parent": "$top", "name": "Ball"}, "as": "ball"},
  {"command": "modifier.add", "params": {"id": "$ball", "kind": "subdivision", "levels": 1}},
  {"command": "light.add", "params": {"lightKind": "sun", "power": 3, "rotation": [40, 0, 30]}},
  {"command": "animation.setKey", "params": {"id": "$ball", "property": "location", "frame": 1, "value": [0, 0, 1.5]}},
  {"command": "animation.setKey", "params": {"id": "$ball", "property": "location", "frame": 24, "value": [0, 0, 2.5]}}
]}
scene_inspect {"path": "Shelf.kscene", "preview": true, "target": {"view": "camera", "time": 1}}
scene_export {"path": "Shelf.kscene", "to": "Shelf.png", "options": {"frame": 24}}
```

### When something is wrong

| You see | Do |
|---|---|
| `is the editor's, not an agent's` | use what the message names |
| `takes an object by its id` | give the `"object:<n>"` `scene_inspect` lists |
| `is no parameter of … for an agent` | write one of the parameters the message lists |
| `` `on` names nothing `` or `` `at.time` `` | put the objects in the command's `ids`, the time in its `frame` |
| `conflict` | others changed the scene: `scene_inspect` again and write from the new values, with the new `revision` |
| `scene.outOfShot` | Check the named frame and any planned entrance or exit before turning the camera. |
<!-- /agent-start -->

## Tools

| Tool | Does |
|---|---|
| `scene_inspect` | The scene as JSON (`details`): objects, materials, images, node groups, the active `camera`, the world, the render settings and the keys (`animation.channels`); with `preview: true`, a picture (Previews) |
| `scene_query` | Reads objects of the scene's object model by id, or by following fields from the root |
| `scene_commands` | Finds commands by keywords, each with every parameter it takes |
| `scene_run` | Runs 1 to 50 command steps `{command, params, as?}` in order, as one step of the scene's history |
| `scene_check` | What is wrong with the scene, as diagnostics (Checks) |
| `scene_create` | Makes a new `.kscene` scene: a 2 m cube, a point light and a camera |
| `scene_export` | Writes the scene to a new file: a model, a PNG or an MP4 (Exporting) |
| `scene_draft_ready`, `scene_draft_reopen` | Asks the person to review your draft, or takes it back to edit |

Every tool takes `path`, the scene's path in the workspace. With `draft: true` your edits go to your
draft of the scene and leave the file as it is.

## Ids and values

- **Ids.** `details.objects[].id` is `object:<n>`, `details.materials[].id` `material:<n>`, a
  modifier's `id` (in its object's `modifiers`) `modifier:<n>`, a node group's `nodeGroup:<n>`, a
  node's (in its group's `nodes`) `node:<n>`; an image is its asset reference
  `kition-asset:<sha256>`. Receipts, answers and diagnostics name them
  the same way. A command that makes something answers `{"id"}` (`edit.duplicate` and
  `file.import` answer `{"ids"}`; `file.import` also a `warning` that names what of the file was
  left out).
- **What a command acts on** is its `id` or `ids` parameter, never the selection, the active object,
  a step's `on` or a world point.
- **Points and vectors** are `[x, y, z]`; a mesh's vertices are in the object's own axes.
- **Lengths** are metres, a camera's `lens` and `sensor` too (`"lens": 0.05` is a 50 mm lens).
- **Groups of values** name their members: per-axis flags `{"x": true, "y": false, "z": true}`
  (a mirror's `axes`), a range `{"min", "max"}` (a Simple Deform's `limits`), a lattice's
  `resolution` `{"u", "v", "w"}`.
- **Colours** are `{"rgbFloat": [r, g, b]}`, linear and not clamped (a light or an emission may go
  above 1), with `"alpha"` 0 to 1 when not opaque; reads give the same.
- **Times** are whole frames (a key's `frame`, an export's `frame`), but a preview's: seconds from
  the first frame (`target.time`, `target.range: {start, duration}`), the frame showing then.
- **What you read, you write back.** An object's `location`, `rotation`, `scale` go back to
  `object.transform`; a mesh's `mesh.positions` and `mesh.faces` to `mesh.setGeometry`; a modifier
  (with its `id`) to `modifier.set`; a light's `light` to `light.set`, a camera's `camera` to
  `camera.set`, a curve's `curve` to `curve.set`, a text's `text` to `text.set`, a material to
  `material.set`; a key of `animation.channels` (`{id, property, keys: [{frame, value}]}`) to
  `animation.setKey`. Each changes nothing written back unchanged. A material's `users` count can
  travel with it. Only object assignments determine that count, so `material.set` ignores its value.

## Commands

`scene_commands` lists each command with every parameter it takes. These are an agent's:

| To | Command |
|---|---|
| Make an object | `mesh.add {shape, …}` (`plane`, `cube`, `circle`, `uvSphere`, `icoSphere`, `cylinder`, `cone`, `torus`, `grid`, `backdrop`), `light.add`, `camera.add`, `empty.add`, `curve.add {shape}`, `text.add`, `lattice.add`: each takes `location`, `rotation`, `scale`, `name` and `parent` (and `material` where it has a surface) in the same call |
| Bring in a file | `file.import {path}` → `{ids, warning?}` (`warning`: what of the file was left out) |
| Change objects | `object.set {ids, name?, hidden?, castsShadow?, unseenBy?, material?, lineArt?, smooth?, smoothAngle?}` (`name` with one id; `material: null` takes it off) |
| Place them | `object.transform {ids, location?, rotation?, scale?}` (the values to have), `object.lookAt {id, target}`, `object.parent {ids, parent}` (`parent: null` takes them off), `object.applyTransform`, `object.originToGeometry`, `object.convertToMesh {ids}` (curves and texts) |
| Copy, delete | `edit.duplicate {ids, delta?}` → `{ids}`, `edit.delete {ids}` |
| Shape a mesh | `mesh.setGeometry {id, positions, faces, faceUvs?, smooth?}`; on its elements `{id, vertices?, faces?, …}`: `mesh.extrude`, `mesh.extrudeIndividual`, `mesh.inset`, `mesh.bevel`, `mesh.bevelVertices`, `mesh.loopCut {id, edge}`, `mesh.subdivide`, `mesh.bisect`, `mesh.spin`, `mesh.bridge`, `mesh.fill`, `mesh.merge`, `mesh.flip`, `mesh.deleteFaces`, `mesh.deleteVertices`, `mesh.dissolveVertices`, `mesh.dissolveEdges`, `mesh.dissolveFaces`, `mesh.separate`, `mesh.symmetrize`, `mesh.markSeam`, `mesh.clearSeam`, `mesh.edgeSlide`, `mesh.translate`, `mesh.rotate`, `mesh.scale`, `uv.unwrap`. Without `vertices` and `faces`, every vertex; on whole meshes `{ids}`: `mesh.recalculateNormals`, `uv.smartProject`, `uv.cubeProject {ids, size?}` |
| Modifiers | `modifier.add {id, kind, …settings}` → `{id}`, `modifier.set {id, name?, enabled?, …}`, `modifier.move {id, to}` (from 1), `modifier.apply {id}`, `modifier.remove {id}` |
| Materials | `material.new {name, …}` → `{id}`, `material.set {id, …}`, `material.setTexture {id, slot, path}`, `material.delete {id, force?}` |
| Lights, cameras, world | `light.set {id, …}`, `camera.set {id, …}`, `object.setCamera {id}`, `world.set`, `world.setImage {path}`, `render.set` |
| Node groups | `node.newGroup {tree, world?, material?, values?}` → `{id, node, output}`, `node.addNode {id, kind, values?}` → `{id}`, `node.setValue {id, socket, value}`, `node.link {from, fromSocket, to, toSocket}`, `node.unlink {to, toSocket}`, `node.removeNodes {ids}`, `node.renameGroup {id, name}`, `node.removeGroup {id}`, `node.describe {tree}` or `{kind}`; what a geometry group takes and gives: `node.addInput`, `node.removeInput`, `node.addOutput`, `node.removeOutput` `{id, name, …}`, and its zones `node.addZoneItem`, `node.removeZoneItem` `{id, name, …}` (Air and node groups) |
| Curves, texts, lattices | `curve.set {id, …}`, `text.set {id, …}`, `lattice.set {id, …}` |
| Keys | `animation.setKey {id, property, frame, value, interpolation?}`, `animation.deleteKey {id, property, frame?}`, `frame.range {start, end, fps?, ids?, scale?}`. Include both `ids` and `scale` to retime those objects around `start`. |
| Keyed moves | `object.drop`, `object.hop`, `object.gather`, `object.wave`, `object.pop` `{ids, start, …}`; `camera.move {id, start, preset, …}`, `camera.shake {id, frame}`, `camera.handheld {id, start}`; `light.studio {target}`: each one step |
| Physics | `physics.world.set {gravity?, frameStart?, frameEnd?, …}`; `physics.rigidBody.add {ids, kind, shape?, …}`, `physics.cloth.add {ids, pinGroup?, …}`, `physics.softBody.add {ids, …}`, `physics.collision.add {ids}`; `physics.field.new {kind, strength, …}` → `{id}`, `physics.field.add {ids, …}`; `physics.constraint.connect {ids, kind}` → `{ids}`, `physics.constraint.add {ids, …}`; `physics.bakeToKeys {ids?}` (Physics) |
| Take physics off | `physics.rigidBody.remove`, `physics.cloth.remove`, `physics.softBody.remove`, `physics.collision.remove`, `physics.field.remove`, `physics.constraint.remove` `{ids}`; the keys and shapes of a bake stay |
| Vertex groups | `vertexGroup.assign {id, name, vertices, weight?}`, `vertexGroup.remove {id, name}` |
| Comments, undo | `comment.list`, `comment.add`, `comment.reply`, `comment.edit`, `comment.resolve`, `comment.move`, `comment.delete`; `edit.undo`, `edit.redo` (your own steps) |

`animation.setKey` keys `location`, `rotation` and `scale` (`[x, y, z]`) and `hidden` (true or
false) of an object, `power` and `color` of a light, `lens` of a camera, and `baseColor` of a
material (its `id` is the material's). Every other command of the catalogue (drivers,
shape keys, rigs and their poses among them) is the person's: a step naming one is refused with
what to use instead, if there is anything.

For a strip reflection, use `light.add` with `{"lightKind":"area","radius":1,
"scale":[3,0.25,1],"location":[0,0,4]}`. The light faces local −Z and measures
3 m by 0.25 m. Turn it about local Z to turn the highlight. Use `light.set`
with its `id` and `radius` to change the unscaled side length. For point and
spot lights `radius` is the sphere radius. Check the result in a fast camera
export. In this render, lifting a part from a surface softens its shadow.

## Images on a mesh

`material.setTexture` puts an image on a material; where it lies on a mesh is in the mesh's texture
coordinates (UVs), one [u, v] for each corner of each face: [0, 0] is the image's lower left corner,
[1, 1] its upper right, and past them it repeats. The shapes `mesh.add` makes have them.
`mesh.setGeometry` keeps them while `faces` stay the same; new faces have the ones `faceUvs` gives,
or none, and then an image shows as one colour (`mesh.uvs` reads false, and `scene_check` says so).
To have them made:

- `uv.cubeProject {ids, size}`: from the side of a box each face looks to, the image repeating every
  `size` metres. For walls, floors and steps under brick, wood or tiles.
- `uv.unwrap {id}`: flat pieces, cut along the edges `mesh.markSeam` marked. For a drawn image.
- `uv.smartProject {ids}`: flat pieces cut by angle, nothing to mark.

## Air and node groups

A landscape (`render.set {"landscape": true}`) has thin air of its own, so far hills pale. The world's
volume sets how thick it is: a node group whose first node has a `Density`, what a metre of air takes
from the light. 0 is none, 0.001 about the landscape's own, 0.004 a misty morning:

```json
scene_create {"path": "Valley.kscene"}
scene_run {"path": "Valley.kscene", "steps": [
  {"command": "render.set", "params": {"landscape": true}},
  {"command": "node.newGroup", "params": {"tree": "shader", "world": true, "name": "Air", "values": {"Density": 0.004}}, "as": "air"},
  {"command": "material.new", "params": {"name": "Rust", "roughness": 0.8}, "as": "rust"},
  {"command": "node.newGroup", "params": {"tree": "shader", "material": "$rust", "name": "Rust"}, "as": "look"},
  {"command": "node.addNode", "params": {"id": "$look", "kind": "colorRamp", "values": {"ramp": {"stops": [
    {"position": 0.3, "color": {"rgbFloat": [0.1, 0.03, 0.01]}}, {"position": 0.7, "color": {"rgbFloat": [0.5, 0.2, 0.08]}}]}}}, "as": "ramp"},
  {"command": "node.addNode", "params": {"id": "$look", "kind": "noiseTexture", "values": {"Scale": 6}}, "as": "noise"},
  {"command": "node.link", "params": {"from": "$noise", "fromSocket": "Fac", "to": "$ramp", "toSocket": "Fac"}}
]}
```

- Change the air later with `node.setValue {id, "socket": "Density", "value": 0}`, `id` the `node` that
  `node.newGroup` answered. `node.removeGroup {id}` gives the landscape its own air back. The path
  tracer fills the whole scene with the same volume.
- `details.nodeGroups` lists each group's `nodes` and `links`. A node's `inputs` and `settings` have the
  `id`, `kind` and default or `choices` that `node.addNode`'s `values` and `node.setValue`'s `socket`
  take; its `outputs` are for `fromSocket`. `values` holds what is set, in the form it is written.
- A group's own nodes come with it. To link into them (a colour into the Principled BSDF's
  `Base Color`), take their ids from the answer, in the next `scene_run`.
- `node.describe {"tree": "shader"}` lists the kinds of node, `node.describe {"kind": "noiseTexture"}`
  one kind's sockets. A material's nodes show in camera pictures of both engines; a volume of its own
  only in the path tracer's.
- A `geometry` group changes a mesh: `modifier.add {id, "kind": "geometryNodes", group, inputs}`.

## Physics

Rigid bodies fall, slide, knock into each other and pile up. Make what stands still `passive`
(`shape` `mesh` follows uneven ground; the default, `convexHull`, spans its hollows) and what moves
`active`, then `physics.bakeToKeys` simulates them and keys each active body's `location` and
`rotation`:

```json
scene_create {"path": "Slide.kscene"}
scene_run {"path": "Slide.kscene", "steps": [
  {"command": "mesh.add", "params": {"shape": "grid", "size": 12, "rotation": [0, 20, 0], "location": [0, 0, -3], "name": "Slope"}, "as": "slope"},
  {"command": "mesh.add", "params": {"shape": "cube", "size": 0.6, "location": [-3, 0, 0], "name": "Brick"}, "as": "brick"},
  {"command": "physics.world.set", "params": {"gravity": [0, 0, -9.81], "frameStart": 1, "frameEnd": 72}},
  {"command": "physics.rigidBody.add", "params": {"ids": ["$slope"], "kind": "passive", "shape": "mesh", "friction": 0.2}},
  {"command": "physics.rigidBody.add", "params": {"ids": ["$brick"], "kind": "active", "mass": 2, "friction": 0.2}},
  {"command": "physics.bakeToKeys", "params": {}}
]}
scene_inspect {"path": "Slide.kscene", "preview": true, "target": {"view": "front", "time": 2}}
```

- The simulation runs over the physics world's frames (1 to 250 at first), not the timeline's: give
  `frameEnd` the last frame you show. It starts from where the objects stand at `frameStart`.
- The keys are the motion: `animation.channels` reads each body's place at its keys, straight
  lines between them (within 0.1 mm and 0.01 degrees of the simulation), and the model formats and
  the MP4 export them. They stay when the file is saved and opened again.
- A baked body is `passive` and moved by its keys, and still pushes active ones baked later. To
  simulate it again, `physics.rigidBody.add {ids, "kind": "active"}`: it starts
  from its first key, and `physics.bakeToKeys` replaces its keys.
- `physics.constraint.connect {ids, kind}` joins bodies one to the next: `fixed`, `point` (a ball
  joint), `hinge` (turns about its Z), `slider` (along its X), `genericSpring`, `motor`. Each joint is
  an empty halfway between two bodies: place and turn it with `object.transform {ids}`, and set its
  limits with `physics.constraint.add {ids, …}`. The first body may be `passive`: a wall, a hook.
- `details.physics` lists the world's settings and each body's.

Cloth falls, folds and lies on what has `physics.collision.add`; `physics.bakeToKeys` keeps its
shapes in the mesh:

```json
scene_create {"path": "Cover.kscene"}
scene_run {"path": "Cover.kscene", "steps": [
  {"command": "mesh.add", "params": {"shape": "uvSphere", "radius": 0.6, "location": [0, 0, 0], "name": "Ball"}, "as": "ball"},
  {"command": "mesh.add", "params": {"shape": "grid", "size": 2, "xSubdivisions": 16, "ySubdivisions": 16, "location": [0, 0, 0.9], "name": "Sheet"}, "as": "sheet"},
  {"command": "physics.world.set", "params": {"frameStart": 1, "frameEnd": 48}},
  {"command": "physics.collision.add", "params": {"ids": ["$ball"]}},
  {"command": "physics.cloth.add", "params": {"ids": ["$sheet"], "quality": 6}},
  {"command": "physics.bakeToKeys", "params": {}}
]}
scene_inspect {"path": "Cover.kscene", "preview": true, "target": {"view": "camera", "time": 1.9}}
```

- Cloth bends only at its vertices: a `grid` of 16 to 32 faces a side, with a `subdivision` modifier
  over it for a smooth look. More `quality` holds fast or tightly folded cloth better.
- To hold some of it, `vertexGroup.assign {id, name: "Pins", vertices}` and
  `physics.cloth.add {ids, "pinGroup": "Pins"}`: a flag's edge, a curtain's rail.
- `physics.field.new` adds wind, a vortex, turbulence or a push at a place. Wind blows along the
  field's Z: `rotation` `[0, 90, 0]` sends it along X. Fields act on rigid bodies too.
- `physics.softBody.add {ids}` makes a mesh wobble round its place; `"goal": false` lets it fall.
- Cloth and soft bodies end as plain meshes whose shape keys, one for each frame that needs it, are
  keyed. For a still picture, show the last frame. To simulate one again, add it as cloth or a soft
  body again with its settings: it starts from its first shape, and the new shapes replace the old.

## Previews

`scene_inspect` with `preview: true` draws the scene without changing it. `target` says what:

- `{"view": "camera"}` is the scene's active camera (`details.camera`; `object.setCamera` changes
  it); `{"camera": "object:<n>"}` looks through another camera. `front`, `back`, `left`, `right`,
  `top` and `bottom` look along an axis without perspective, `persp` from the front right, above;
  each is framed to fit the visible meshes, or the object `id` names (`"object:<n>"`). A
  `scene_check` diagnostic's `target` (`{"objectId": "object:<n>"}`) previews as it is: it frames
  that object, as `id` does.
- `{"views": [...]}` draws 2 to 6 views in one picture.
- `"time"`: seconds from the first frame; the frame showing then is drawn (the first frame
  without it).
- `"range": {"start", "duration"}` (seconds) with `"frames"` (2 to 12, 6 without it): one picture
  of that many times from one view.
- `"pass"`: `color` (the default), `id` (a flat colour per object, with a `legend`), `depth` or
  `wireframe`.
- `scale` (up to 2) and `maxSize` (16 to 4096, the default) size the picture: at scale 1 a view is the
  render size, and each of the four views without a target half of it.

Previews use the fast rasteriser: no noise, the same call answers the same picture.

## Exporting

For a movie use `scene_export {"path":"Shot.kscene","to":"Shot.mp4","options":{"start":1,"end":48,"scale":0.5}}`.
Omit the range for the entire timeline. The active camera renders through the compositor at
the scene rate. Both end frames are included. Use even output dimensions and up to 120 seconds.
For music or narration give `options.audio` an array of cues, for example
`scene_export {"path":"Shot.kscene","to":"Mix.mp4","options":{"audio":[{"frame":1,"path":"music.flac","gain":0.5,"loop":true,"fadeIn":0.3},{"frame":37,"path":"voice.m4a"}]}}`.
Each cue starts at its absolute scene `frame`, even when exporting an excerpt. Use a workspace
`path` to a recording or a video with sound. Inline recordings take base64 `data` with a
filename in `name`, or a base64 WAV in `wav`. Set linear `gain` (0–8, default 1), `loop`, and
`offset`, `duration`, `fadeIn` and `fadeOut` in seconds. Set `duration` to place the fade at
the cue end. Otherwise it ends at the export boundary. Cues apply to that export only.

`scene_export {"path", "to", "options"}` writes a new workspace file: `glb`, `gltf`, `obj`, `stl`,
`fbx`, `usda`, `usdc`, `usdz`, `png` or `mp4`. For a model, `ids` exports only those objects
(`includeChildren: true` adds their descendants). A `png` renders at the render size times `scale`
through the active camera, or `camera` (`"object:<n>"`), at `frame`; `engine` is `fast` (`samples`
1 to 4) or `trace`, the path tracer (`traceSamples`, `traceBounces`, `denoise`), for the final
picture. An option that does not apply to the format or the engine is refused.

For a close-up, set `camera.set` with `{"id": "object:4", "dof": {"enabled": true, "fStop": 1.4,
"focusObject": "object:2"}}`, using the camera and subject ids from inspect. An animated
subject moves the focus plane at each frame. Set `focusObject` to null and give
`focusDistance` in metres to hold a distance instead. Fast perspective exports estimate
blur from visible depth up to a radius of 24 pixels. Use tracing to see past a blurred edge.
The viewport, id and depth previews stay sharp.

## Comments

`comment.list {}` reads the threads and their ids. `comment.add {"anchor", "body"}` starts a thread
on objects (`anchor: {"ids": ["object:<n>"]}`) or on the scene (`anchor: {"page": "scene"}`) and
answers its `id`; `comment.reply {"id", "body"}`, `comment.resolve {"id"}` and
`comment.move {"id", "anchor"}` take the thread's id, `comment.edit {"id", "body"}` your comment's.
`comment.delete {"id"}` takes a comment's id, or a thread's to delete it with all of its comments. A
comment is written as you, dated now.

## Timing a jump and its landing

`object.hop {ids, start, to, duration?, height?, impact?}` keys an arc to a point, or onto an object,
and the squash as it lands, in one step. For your own timing, key an empty on the ground that is the
`parent` of everything that jumps: its `location` with `animation.setKey` at the take-off, the peak
and the landing, then its `scale`, for example `[1, 1, 1]` at frame 34, `[1, 1, 0.92]` at 38 and
`[1, 1, 1]` at 49 to compress on landing. A key set again on its frame is replaced; to move one,
`animation.deleteKey` it and set it on the new frame. Check the endpoints, the peak and the
neighbouring frames in one picture with a preview's `range` and `frames`.

## Adding follow-through to a shape animation

Use `modifier.add` with `kind` set to `inertia` on a mesh with keyed shapes.
Choose `vertexGroup` to restrict the effect. A null group covers the entire mesh.
Set `invertVertexGroup` to use the complement of a selected group. Start with
`factor` 0.5, `frequency` 3 Hz and `damping` 0.8. Lower frequency gives more lag.
A damping ratio of 1 removes overshoot after a step. The new layer goes above
ordinary modifiers. Use the returned `id` for `modifier.set`. Keep
the layer live. Each layer reads keyed local offsets independently, before
the rig or other modifiers. The spring starts at rest at the timeline start.

## Relieving stretch around a joint

On the posed mesh use `modifier.add` with `kind: "relax"`, `factor: 0.5` and
`iterations: 4`. Put Surface Relax after deformation and before subdivision.
It slides vertices along the posed surface where adjacent edges stretch by
different proportions. Limit the passes to a painted `vertexGroup`. A zero
weight pins a vertex. Use `invertVertexGroup` to reverse those weights.
Compare the folded and extended poses with the modifier enabled and disabled.
A missing group or changed topology produces `scene.smoothError`.

## Smoothing an animated mesh

Add a `smooth` modifier after the armature and before subdivision. Set `preserveVolume` to
`true` to restore detail from the object's undeformed mesh. Start with `factor` 0.5 and
`iterations` 3. In this mode the factor must be between 0 and 1. More iterations reach
farther across a joint. The correction is limited by local edge lengths and does not enforce
exact volume or prevent intersections.

Set `vertexGroup` to a group name to blend the result once by its weights, or to `null` for
the entire mesh. `invertVertexGroup` uses the complementary weights. Keep the modifier live
on meshes with shape keys. Applying it would remove the correction from the animated poses.

## Checks

`scene_check` lists what is wrong with the scene. Each diagnostic has a stable `code`, a `severity`
(`error`, `warning` or `info`), a `message`, a `target` (`objectId`, an object's id) and, for some,
a `fix`: a step to run as it is, when it is what the person asked for.

- `scene.zeroScale` (error): a scale of 0 on an axis; fix `object.transform {ids, scale}`.
- `scene.inertiaError` (warning) means a shape inertia layer was skipped. Check its group,
  keyed shapes and stack position. An active cloth bake overrides the shape animation.
- `scene.smoothError` (warning) means the modifier skipped smoothing. Choose an existing vertex
  group or move the correction above steps that change the original mesh's connectivity.
- `scene.nodesError` (error): a Geometry Nodes group cannot run, so the modifier leaves the mesh as
  it is.
- `scene.missingAsset` (error): the scene names a mesh, groomed hair or an image whose bytes are not
  on this computer. It shows as nothing; what reads or changes it, a render and an export are
  refused (a rename, a move and a delete run). No command brings it back: tell the person to ask for
  a copy made with Send a copy.
- `scene.booleanError` (warning): a Boolean modifier cannot be made (no operand, an operand that is
  open or in too many pieces, too many triangles); `modifier.add` and `modifier.set` answer the same
  message as `warning`, and `modifier.apply` refuses it. An operand must be a closed solid.
- `scene.emptyMesh`, `scene.degenerateFaces`, `scene.insideOut`, `scene.mixedNormals`: a mesh with
  nothing, with faces of no area, or facing inwards; fix `mesh.recalculateNormals {ids}`.
- `scene.missingGlyphs` (warning): a text has characters no font here has (an emoji, Arabic, …), so
  they show as `?`; the message lists them. Latin, Greek, Cyrillic, Chinese, Japanese and Korean
  are there.
- `scene.textureWithoutUvs` (warning): an image material on a mesh without UVs, so it shows as one
  colour; fix `uv.smartProject {ids}`, or see Images on a mesh.
- `scene.noCamera` (warning), `scene.noLight` (warning): fix `camera.add`, `light.add`.
- `scene.outOfShot` (info): a mesh outside the camera's view at the named frame. Only a still scene
  offers `object.lookAt {id, target}`, since turning the camera affects the whole shot.
- `scene.unusedMaterial` (info): fix `material.delete {id}`.
