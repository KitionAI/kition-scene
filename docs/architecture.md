# Scene kit design

`kit.scene` is Kition's 3D kit: a modeller for scenes, materials, animation and renders, built as a Kition kit.
It edits `.kscene` files in the page (WebAssembly engine in a worker, the kit's own editor in an
iframe) and serves the agent the same engine headless (`scene_*` tools). This note fixes what
the kit is, how it is built, and which features it has.

## 1. Own code

The kit's code is its own: nothing is copied from another product's code or assets, and no GPL,
AGPL or LGPL code is copied or added as a dependency. The tests hold the kit's own
expected values (the `tests/fixtures/*reference*.json` files of each crate and the numbers in the
tests); the feature comparison with a desktop modeller is in `docs/parity/`.

## 2. Model

- **Units and axes.** Metres; Z up; right-handed. Rotations are XYZ Euler angles (X applied
  first) in degrees, stored, read and written alike; the math converts to radians where it turns.
- **Scene.** Objects in a parent hierarchy; materials; a world (background colour, image or a shader
  group for the light from each direction, its strength, and a shader group whose volume fills it); render settings (picture size, compositing, motion
  blur); the active camera. Ids are stable `u32`s, never reused.
- **Objects.** Location, rotation, scale, parent (with a parent-inverse matrix, so parenting
  never moves a child), hidden, material, modifier stack, and data: a mesh, a light (point, sun,
  spot, area; power in watts), a camera (lens and sensor in millimetres, clipping, orthographic,
  depth of field with a round or bladed, possibly anamorphic, opening), or an empty.
- **Meshes.** Positions, n-gon faces (counter-clockwise from outside), loose edges, and smooth
  or flat shading, smooth optionally by angle (edges sharper than it keep split normals in
  every viewport, render, and export; `object.shadeSmoothByAngle`, 30° by default). Triangles exist only for drawing and export (fan for convex faces, ear
  clipping for concave ones).
- **Modifiers** (non-destructive, in order): mirror, array, subdivision (Catmull–Clark with
  boundary rules), solidify, triangulate, weld, smooth. `modifier.apply` bakes the stack through the
  chosen modifier into the mesh. Mirror reflects shape offsets and corner normals with each copy.
  Within the merge threshold each copy shares its own source vertex on the seam. Isolated vertices
  and the data of overlapping surfaces stay distinct.
- **Mesh operations** (edit mode): region extrude, per-face inset, subdivide, loop cut along an
  edge ring, merge at centre, delete vertices or faces, fill, flip, recalculate outside,
  translate and scale; selection is a vertex set (a face is selected when all its corners are).

- **Armature deformation.** A bone uses one rigid section by default. `bone.set`
  sets `segments` from 1 to 32, with `headEase` and `tailEase` controlling the two
  lengths of the cubic handles. An explicit `headHandle` or `tailHandle` names
  another bone in the same rig. An empty string restores automatic selection.
  A connected parent and a single connected child provide the automatic
  tangents. The end control also supplies the twist. The mesh follows the
  interpolated section transforms, including in preserve-volume mode.
  The pose applies scale, then the three local shears, then rotation and
  translation. For example, `pose.set` with `shearXy` adds that multiple of
  scaled Y to X. A saved pose can cancel shear from a scaled ancestor.
- **Named skeletal actions.** Pass `action` to `file.import` for a .blend
  file to keep a single-slot action on the matching armature's muted NLA
  track. Import leaves the saved pose in place. The reader samples local
  translation, scale and rotation at the source frame rate. For a rotation
  it evaluates each component at its own handle times, then normalizes a
  quaternion or applies the bone's Euler order before conversion to XYZ.
  The action contains control keys. It does not evaluate source constraints,
  drivers, layered mixing or the source NLA stack.
- **Generated hair on a deforming mesh.** Face samples, guide selection and
  the random bends use the rest mesh for shape keys and armature modifiers.
  The same barycentric coordinates place each root in every frame. An
  orthonormal surface frame carries the strand without stretching its length.
  With `useEmitterUv` enabled, face hair takes texture coordinates from
  the emitter triangle's corners at the root. Interpolated children sample
  their own roots and simple children share their guide's sample. Other
  emission modes and meshes without UVs keep the root-to-tip ramp.
  With `useModifierStack` enabled, procedural hair grows on the posed
  normal with velocity in the emitter's space. Face samples and the choice
  of nearby guides stay fixed in rest space. Edited or simulated hair and
  topology-changing stacks use the evaluated surface as before.
- **Area lighting.** The fast camera clips a rectangular lamp against the
  receiving hemisphere and integrates projected solid angle for diffuse
  lighting. It uses quadrature for small or nearly edge-on panels.

## 3. File

`.kscene` is the Kition document file of kition-base's `KitModel` (M25 to M27), read and written by
kition-base's `kition-container` for the scene's format (`crates/formats/kscene`: media type
`application/vnd.kition.scene+zip`, format `kition-scene`, kit `kit.scene`): `mimetype` (stored
first), `meta.json` (`format`, `formatVersion` 1, `kit`, `kdm`, `schemaVersion`, `docId`, in that
order), `content.json` (the scene's content: the KDM content encoding of the KDM state's state,
DEFLATE at a fixed level, no history); nothing of a person's session, no preview image and no
asset bytes: the content names meshes, groomed hair and images by asset references
(`kition-asset:<sha256>`, M30) whose bytes the host keeps (section 7.1). An entry the kit does not
know (another program's part) is kept byte for byte and written back by every save; one whose name
is not safe makes the file damaged. Writing the same parts gives the same bytes. Reading refuses
what the shared container refuses (`not-a-scene`, `damaged`, `too-new`) and, on top of it
(`damaged`), a `meta.json` naming another kit or no document, a `blobs/` entry (asset bytes in the
file), and content naming another document than `meta.json`.

A **package** (`SceneDocument::save_package`) is such a file with the bytes of the assets its
content names beside it, `assets/<sha256>` (`kition_scene_kscene::pack`): a copy for a process
with no host to keep the assets (the conformance fixtures, the case inputs, the editor's sample, a
test's file for the headless kit). Opening a file puts a package's assets in the session's store,
and a scene opened from a package saves as one, with the assets it names then. A file opened again
in the same process finds the assets a session of the process still holds, as it would in the
host's store (`kition_scene_kdm::blobs::recall`). See section 7.5 for the KDM state's file boundary.

## 4. Engine and editor

- **The document is the viewport.** `width`/`height` are the editor's canvas size, set with
  `view.resize`. `render` and `render_area` sample one full software-rendered frame cached per
  revision (contract-exact through `kition_kit::raster`). `revision` moves with view changes;
  `dirty` only with scene changes.
- **Renderer** (`crates/render/raster`): z-buffered triangles with perspective-correct
  attributes and near-plane clipping, depth-tested lines and dots clipped to the picture, object
  and face id buffers for picking. Viewport shading: wireframe, solid (viewer-relative studio
  light), material (scene lights, Lambert diffuse, GGX dielectric highlights, Blinn–Phong metal and brush highlights, world
  ambient: a plain world colour lights diffusely and is reflected, so metals and gloss show it). Overlays: ground grid with coloured X/Y axes, selection outlines, origins, edit-mode
  vertices/edges/selected faces, camera/light/empty gizmos, and the dimmed outside of the camera
  frame. Final renders go through the scene camera at the render size with supersampling.
- **Instances** (`crates/engine/model/src/placements.rs`). What reads an object gets one mesh of all that
  its Geometry Nodes modifier instances. A picture gets a copy of the scene (`realize`) in which each mesh so
  instanced is an object with `placed`: the matrices of its places and the instances' named values there, from
  `crates/engine/nodes/src/scatter.rs`. Both renderers keep its triangles once. An inspection asks for no
  more than how much there is (`extent`), so neither it nor a picture makes the one mesh.
- **Strands** (`crates/engine/model/src/strands.rs`): hair is loose edges with the vertex attribute `.strand` (how
  far along, the length, a number of its own, the radius). The path tracer meets them as cones with a round
  section and scatters light in them by `crates/engine/shader/src/hair.rs`; the software renderer draws ribbons
  that face the camera, never thinner than it can sample, with the coverage they lack.
- **GPU renderer** (`crates/render/gpu`, wgpu): draws the samples of a fast camera render on a GPU. The
  software renderer still prepares the picture (meshes, surfaces, lights, where the shadow maps look)
  and finishes it (pixel filter, focus, shutter, display transform): both are a `Shot`
  (`crates/render/raster/src/shot.rs`), which has a `Picture` of its samples to draw where a GPU can draw
  them the same way. Each sample first finds the triangle it sees; then each way
  that a material's nodes are linked, written as WGSL by `crates/engine/shader/src/program/wgsl.rs`,
  works out what the surface is (its colour, roughness, normal and so on) for only the samples that see
  it; then one shader lights them all. See-through surfaces go the same way, listed for each sample, and are
  laid over that from the farthest to the nearest. The shaders hold no numbers of the materials, so one
  serves all that differ only in those, and moving scenes compile nothing. The picture is the software renderer's: tests
  compare the two pixel by pixel, node by node. It takes scenes lit by lamps of
  every kind and a plain world: it draws the shadow maps of suns itself, and looks up those that the software
  renderer drew of other lamps, which hold more than depths. With ambient occlusion it first finds the
  distance of every sample of the picture, and works out from them how much of the sky each pixel sees; the
  light that comes back to a corner it finds by following rays in a compute shader, through the boxes that
  the software renderer's own rays follow, and what they meet goes through the same two steps as what a
  sample sees. It
  leaves to the software renderer: scenes without a lamp, world images, landscapes, metal
  polished enough to mirror what is around it, the image slots of a material without nodes, fibres,
  brushed metal, the Voronoi, Wave, Gradient and Bump nodes, noise of the classic pattern, normal maps in object or world space,
  HSL, volumes, and the rarer operations of Math and Mix, and a view without perspective of things so far
  apart in depth that the GPU could not tell the near ones apart. The editor's render dialog asks for it
  (`bindings/wasm/src/gpu.rs`, `web/src/pageRender.ts`): the engine in the page's worker draws with the
  browser's WebGPU and answers other requests meanwhile, and `file.export` draws what the GPU leaves, or
  everything where a page has no GPU. A scene of 73 objects and 30 materials at 1280×720 and 2×2 samples
  takes 0.35 s in Chromium on an M4, where the engine alone, on its one thread, takes 20 s. A browser
  compiles a material's shaders the first time it meets them, one after another: 2 s for a new scene, some
  11 s for that one, half of whose materials make something of their own light, and longer on a busy
  machine; the system keeps them on disk. A
  picture waits 3 s for them, then the engine draws it and the next one has them; a movie waits. The page's
  GPU draws one picture at a time, and is sent what it draws rather than having it written to its memory:
  WebKit, which the desktop app has on a Mac, answers such a request only after the shaders, and with
  nothing after 15 s. On macOS 15 that WebKit has no WebGPU, and the engine draws.
  The dialog's movies (`movie::page` in `bindings/wasm/src/movie.rs`) are made the same way, frame by frame
  of a copy of the document, with the software renderer for the frames the GPU leaves. `file.export`
  itself draws with the software renderer in the editor.
  The headless `kition-scene`, which the command line and agents export through, has the machine's own GPU
  draw (Metal, Vulkan or Direct3D 12; `bindings/wasm/src/machine_gpu.rs`): pictures and the frames of movies
  whose scene has more than 16,000 triangles, more than four lamps or a material with nodes. The software
  renderer draws lighter ones as soon on several cores, without shaders to wait for, and everything where
  there is no GPU or a sandbox keeps the kit from it. The workers of a movie share the GPU, four of them where
  nobody says how many: each evaluates its frame, writes its meshes for the GPU and finishes the picture while
  the GPU draws another's. On an M4, at 1280×720 and 2×2 samples, scenes of some 40 objects and 30 materials
  with nodes take 0.35 to 0.5 s a picture instead of 2.1 to 4.2 s, and 24 frames 1.9 to 2.9 s instead of
  16 to 29 s. The first picture of new materials takes some seconds more, until the system has compiled and
  kept their shaders.
- **Commands** (`bindings/wasm/src/commands.rs`): every menu item and agent action, each with a
  JSON parameter schema, a menu path, a shortcut, and an availability rule. Scene changes run on
  the document and become one undo step; failures roll back.
- **Tools**: Select Box (click, Shift toggles, drag for a box: Shift adds, Ctrl/Cmd takes out),
  Select Circle and Select Lasso (W cycles the three), Move, Rotate, Scale (a press starts the
  modal transform of `modal.rs` and the release confirms it; their gizmos keep to an axis or a
  plane), and in edit mode Loop Cut, Knife and Edge Slide. G, R and S start the same modal
  transform from the keyboard. Navigation is the editor's (`web/src/Viewport.tsx`,
  `navigation.ts`, `NavGizmo.tsx`): middle drag orbits (Alt+left drag too), Shift+middle drag
  pans, the wheel and Ctrl+middle drag zoom, a trackpad's two fingers orbit, the keypad's views
  and steps, and the navigation gizmo; the right button during a drag cancels it.
- **What a person's hands get** (checked by
  `web/tests/first-ten-minutes.mjs` against the thirty things a person does first): the
  viewport header with the mode's menus, Shift+A at the 3D cursor, right-click menus by mode,
  F3's search, Z's shading pie, T and N, Adjust Last Operation, selection by rays (box, circle,
  lasso, loops, rings, linked, X-ray), Space to play, I to key. What still differs is listed in
  [gaps.md](gaps.md) under "Interaction".
- **Agent**: `scene_inspect` (objects with transforms in degrees, dimensions, materials,
  modifiers, mode, selection, view), `scene_commands`, `scene_run`; `check()` reports
  `scene.*` diagnostics with fixes (zero scale, inside-out meshes, no camera, no light, objects
  out of shot, ...). Objects can be named by id or by name in every command.

### GPU viewport

The editor draws the viewport with WebGL2 (`web/src/gl/`, `web/src/GlViewport.tsx`); the engine
keeps the scene and only describes it (`bindings/wasm/src/gl.rs`):

- **Protocol.** The `glScene` extra answers one frame as JSON: the orbit (and the engine's own
  view and projection matrices), the camera looked through (its view, WebGL projection, and
  render frame), shading, world, the world image's irradiance and turn, lights and each light's
  shadow map as the software viewport plans it, each drawn object (world matrix, material, a
  geometry `key`, paint, selection class, peer), the edit-mode selection, selected origins,
  depth-tested gizmo lines (cameras, lights, empties, lattices, bones and their custom shapes,
  fields, constraints), depth-tested flat `fills` (custom shapes' faces, drawn after the outlines
  and writing depth, as the software viewport does), lines and dots over everything (the armature
  edited or posed, curve and lattice points and handles, the text caret), and `supported`. Both
  viewports take an armature's lines, fills, and dots from one description
  (`kition_scene_raster::armature_marks`). The objects are the ones the software viewport draws
  (`kition_scene_raster::viewport_meshes`): sculpt mode's own mesh or multiresolution level,
  weight paint's mesh, and particles as the meshes made of them for the view. `glMesh(id,
  tangents)` answers one object's geometry as a binary buffer (`KGL1`: per triangle corner
  position, normal, UV, face index, optional tangents, optional paint — the mask or weight and
  the face set's tint — then the mesh's vertices and edges; hidden faces have no triangles),
  fetched only when the object's key changes. `glWorld()` answers the world image as linear
  floats (`KGW1`), fetched when the frame's environment key changes.
- **Drawing.** The software viewport's look, on the GPU: background gradient or the world image,
  studio light, material light with shadow maps (each light's depth pictures drawn into one float
  atlas from the engine's plans and looked up with the same bias, normal offset, and filter) and
  the world image's diffuse and reflected light, sculpt mode's clay (darker where masked, tinted
  by face set) and weight paint's colours, grid, wires, edit-mode faces, edges, and vertices,
  gizmos, points and handles, origins, two-pixel outlines (this person's selection and peers')
  from an id buffer, and the camera's frame with what is outside it dimmed. Lines are clipped at
  the near plane before upload (some GPUs drop a segment that crosses the eye plane whole), and
  depth-tested ones get the software viewport's slack (0.2 % of the eye depth), so the grid shows
  on a floor at the ground plane in both.
- **Navigation.** A drag or the wheel moves the view in the editor at once, with the engine's own
  orbit, pan, and zoom; the engine gets one `view.set` when the gesture ends, so it renders its
  software picture once, not per move.
- **The software viewport stays.** The engine still renders it under the GPU canvas (hidden):
  picking, the tools' overlays, the agent's pictures, and the headless kit use it. It shows
  instead whenever the GPU viewport cannot draw the state (more than eight lights in material
  view; shadows without float render targets), WebGL2 is missing or its context is lost, the GPU is emulated on the CPU (SwiftShader blocks the page for each
  frame), or `localStorage['kition.scene.gl']` is `off`.
- **Numbers** (`web/tests/gl-bench.mjs`, Chromium on an Apple M1 Max, 1440 × 900 at DPR 2, a
  102,412-triangle sphere): 2.6 ms per finished GPU frame (0.35 ms of it on the CPU), every orbit
  move drawn; the software path shows a picture every 139 ms. The GPU picture is within 0.5 to
  2.6 levels (mean per channel) of the software one at the same view; the web flow compares them
  in every state the GPU once left to the software viewport (point, spot, and sun shadows, a
  world image, a camera's view, sculpt masks, face sets, hidden faces, and multiresolution levels,
  weight paint, hair, bones, custom bone shapes filled and as wire, and curve points), within
  0.5 levels in Chromium and WebKit. The
  material view lights every pixel of a flat face in both (lights fall off and highlights move
  across it).

## 5. Feature parity

| Area | Target app | Scene kit now | Later |
| --- | --- | --- | --- |
| Primitives | plane, cube, circle, UV sphere, ico sphere, cylinder, cone, torus, grid, monkey | all but the monkey, with the defaults, counts, and sizes checked in `crates/engine/model/tests/primitives.rs`; a backdrop (`object.addBackdrop`: a cyclorama floor curving into a wall, smooth, for renders without a horizon; Kition's own); curves, text, and NURBS surfaces are covered below | the monkey |
| Curves & Text | Bézier, poly, and NURBS curves with bevel, extrude, offset, and fill; text objects with fonts; curve and text edit modes; convert to mesh | Bézier (automatic, vector, aligned, free handles), poly, and NURBS splines, cyclic, per-spline resolution, 2D (filled: both, front, back) or 3D (full or half profile); bevel depth and resolution, extrude, offset, caps, point radius and tilt; Add ▸ Curve ▸ Bezier, Circle, Path matching the expected vertex, edge, and face counts and bounds (plain, bevelled, extruded, 2D, offset); curve edit mode (select, box select, move, rotate, and scale points and handles, extrude with E, subdivide, toggle cyclic, handle types, delete); text in the bundled Inter (OFL), and Droid Sans Fallback and Nanum Gothic for the Chinese, Japanese and Korean it lacks (files `resources.lock.json` lists, each read once a text needs it; `scene_check` names characters no font has), with size, extrude, bevel, alignment, line, letter, and word spacing, offset, and shear, outlines matching the reference outlines point for point, overlapping strokes merged, holes filled; text edit mode typed in the viewport; bevel and taper objects, text on a curve, text boxes with wrapping (at spaces, and between ideographs), vertical alignment and overflow, and NURBS surfaces, checked against the reference values in `crates/engine/model/tests/curve_objects_reference.rs`; Convert to Mesh; exported as meshes | other fonts |
| Object transforms | G/R/S, numeric fields, apply, origin, parent, join, duplicate, hide | modal G, R and S from the keyboard (no button held; X / Y / Z and Shift+axis keep to an axis or a plane, again for local, typed values with minus, Backspace and Tab, Ctrl steps and Shift slows, the left button or Enter confirms one undo step, the right button or Escape cancels), the Move, Rotate and Scale gizmos, the pivot point, the orientation, snapping to increments, vertices, edges and faces, the 3D cursor; Shift+D moves the copy; Alt+G / R / S clear; number fields with units and arithmetic; apply, origin, parent (Ctrl+P, the outliner's drag), join, duplicate, hide | linked duplicates (Alt+D), the trackball (R R), units and arithmetic in a modal's typed value, constraints |
| Edit mode | extrude, inset, bevel, loop cut, knife, merge, fill, delete, dissolve, bridge, bisect, spin, symmetrize, separate, proportional editing | E, I, Ctrl/Cmd+B and Ctrl/Cmd+R as modals sized by the pointer, with typed values and the wheel's segments or cuts, each one undo step that Adjust Last Operation (F9) changes afterwards; X, M and P open the Delete, Merge and Separate menus; extrude (faces as a region or one by one, vertices, edges), inset (individual), edge and vertex bevel, loop cut, subdivide, merge, fill, delete, dissolve (vertices, edges, faces), bridge edge loops, bisect (clear, fill), spin, symmetrize, separate (P) with weights, shape offsets and UVs retained by index on both meshes, flip, recalculate; vertex, edge, and face select; proportional editing (O) with smooth, sphere, root, linear, sharp, and constant falloffs, connected only (distances along edges), and its radius on the wheel during a drag; knife (K: straight segments over the view, front faces or through; Cmd keeps 45° steps; points inside a face become vertices, splitting it along a bend or leaving a dangling cut as loose edges) and edge slide (Shift+G) | knife cuts snapped to vertices and edge midpoints, edge slide with even spacing |
| Modifiers | ~50 | mirror, array, subdivision, solidify, triangulate, weld, smooth, bevel, boolean, screw, displace (noise, or an image's brightness looked up in local, global, or UV coordinates, bilinear and repeating, from the stored values), decimate (collapse; un-subdivide by half steps, colouring the regular vertices from next to an irregular one; planar, growing flat regions against their mean normal and dropping vertices between straight edges), wireframe, simple deform (twist, bend, taper, stretch), cast (sphere), multiresolution (see Sculpt), shrinkwrap (nearest surface point through a bounding volume hierarchy, projection along angle-weighted vertex normals either way, nearest vertex; an offset back towards where each vertex was), lattice (lattice objects: a U × V × W grid of up to 64 points a side in a unit cube, B-spline with the end points repeating past the grid or linear, resized keeping their shape, points moved in lattice edit mode with Tab, the selection tools, and `lattice.*`; the settings are a lattice object's data in the KDM state, with the `lattice` kind); against the reference values (`crates/engine/model/tests/shrinkwrap_lattice_reference.rs`, every vertex of each case): shrinkwrap and lattice within 2 × 10⁻⁵ m, displace by images exact, un-subdivide counts and positions exact on grids, subdivided cubes (four half steps back to the cube), and the UV sphere, planar exact on a grid, subdivided cube, and cylinder and within 25 % of the reference counts on a UV sphere, where near ties order the joins | decimate's symmetry and delimit options, shrinkwrap's target-normal projection and cull, lattice vertex groups, a lattice's points merging per point between peers (the points are one register) |
| Geometry Nodes | node groups run by a Geometry Nodes modifier, field evaluation per domain, ~300 nodes | a Geometry Nodes modifier naming a node group, the group's inputs as its settings; geometry with a mesh, points, curves, and instances and attributes on points, edges, faces, corners, curves, and instances; fields evaluated lazily on the domain each geometry node reads them on; Group Input and Output, Cube, Grid, UV Sphere, Ico Sphere, Cylinder, Cone, Mesh Line, Mesh Circle, Transform Geometry, Join Geometry, Set Position, Delete Geometry, Merge by Distance, Subdivide Mesh, Subdivision Surface (limit positions), Extrude Mesh (vertices, edges, faces as regions or one by one), Mesh to Points, Distribute Points on Faces, Points to Vertices, Instance on Points, Realize Instances, Set Material, Store Named Attribute (number attributes on points become vertex groups), Capture Attribute, Position, Normal, Index, Value, Vector, Object Info, Separate and Combine XYZ, Math, Vector Math, Random Value, Compare, Switch, Map Range; curves (poly, Bézier, Catmull-Rom and NURBS, evaluated with minimum-twist normals, carried through Join Geometry, Transform Geometry, Set Position, and Realize Instances, drawn as wires when they reach the modifier's output): Curve Line, Curve Circle (by radius or through three points), Bézier Segment, Quadrilateral (five shapes), Spiral, Star, Curve to Mesh (wires, profiles, caps, scale), Mesh to Curve (edges, faces), Curve to Points (count, length, evaluated, with tangent, normal, and rotation), Fill Curve (triangles under even-odd and non-zero rules, N-gons for outlines that neither nest nor cross, group IDs), Resample Curve (count, length, evaluated), Trim Curve (factor, length, Bézier pieces split), Reverse Curve, Set Curve Radius, Set Curve Tilt, Set Spline Cyclic, Set Spline Resolution, Set Spline Type, Set NURBS Order and Set NURBS Weight (see [conversion bounds and tests](features/spline-types.md)), Spline Parameter, Curve Length, Endpoint Selection, each matched against the reference values point for point within 1e-5 (`crates/engine/nodes/tests/curves_reference.rs`, 67 cases); nested groups (a Group node runs another geometry group with its inputs and outputs as sockets, groups have outputs beside the geometry, a group that would use itself is refused, the node editor enters a Group node by its Enter button or Tab and leaves by the group path or Shift+Tab); repeat zones (Iterations, Iteration, carried items) and simulation zones (Delta Time, Skip, carried items; the body runs once a frame from the timeline's start frame, its inputs pass through before it, and it starts again at the start frame), drawn as frames around their nodes in the node editor, added as pairs, with items added and removed on either node; Scene Time, Named Attribute, Domain Size, Attribute Statistic, Accumulate Field, Mesh Boolean (the boolean modifier's solver), Dual Mesh, Flip Faces, Split Edges, Triangulate (five quad methods, clip and beauty n-gons), Scale Elements (faces and edges, uniform and single axis), Mesh Island, Edge Angle, Face Area, Edge Neighbors, Sample Index, Sample Nearest, Raycast, Geometry Proximity, Translate, Rotate, and Scale Instances, Instance Rotation and Scale, Rotate Euler, Rotate Rotation, Rotate Vector, Euler to Rotation, Rotation to Euler, Axis Angle to Rotation, Invert Rotation, and the Cube node in the reference vertex and face order, matched against the reference values within 6e-5 (`crates/engine/nodes/tests/nodes_reference.rs`, 60 cases, Mesh Boolean by its surface only); primitive counts and bounds, extrusion, and subdivision match the reference values, scattering matches its count within Poisson noise (160 against 160 on a 4 × 4 grid at density 10) and random offsets its spread (0.058 against 0.057); groups, nodes, and links are KDM records, so edits of different nodes are separate records, and the repair drops links that no longer fit, lets go of a Group node's group that is gone or would make a group use itself, and of a zone input's output that is gone; a node editor with pan, zoom, linking by drag, a searched add menu, delete, and frame all; `node.*` commands for the agent | the other curve nodes, general NURBS-to-Bézier fitting and custom knot vectors, Fill Curve's extra vertices where outlines cross and its N-gons around holes, volumes, Mesh Boolean's face splitting without T-vertices (the modifier's solver leaves them: 18 vertices and 28 edges where 16 and 26 would do), simulation zones in the physics bake (they are worked out again from the start frame instead, with the scene as it is now apart from Scene Time), per-face materials drawn, the rest of the node catalogue |
| Materials | node-based Principled BSDF | base colour with alpha (opaque, clip with a cutoff, or blend), metallic, roughness, emission, transmission and IOR (glass); images for base colour, specular level, emission, glTF metallic-roughness and tangent-space normals with strength (PNG, JPEG), kept once per scene. Fast renders interpolate adjacent texture levels and include fractional edge texels when reducing odd dimensions. Rectangular lamps sample four directions for sheen. For isotropic dielectrics the fast renderer evaluates the GGX distribution with Smith visibility and projects the light onto the reflection lobe. The length of the filtered normal sets the additional angular spread. MikkTSpace-style tangents; glTF images, emissiveTexture, normalTexture, alphaMode and alphaCutoff, KHR_materials_transmission, and KHR_materials_ior both ways; shader node graphs compiled by `crates/engine/shader`, evaluated as surface and volume closures by the path tracer and, at each point of a camera render, as one representative Principled surface by the fast renderer (a group that sets only a Principled BSDF's brushed direction leaves the material's own fields in place); the material viewport and exports use the material's own fields | subsurface, clearcoat |
| UVs | per-corner UV maps, seams, unwrap, projections, UV editor | primitives with the reference layouts (`crates/engine/model/tests/fixtures/reference-uvs.json`, checked corner by corner), coordinates carried through edits and modifiers; seams and pins (saved, carried through edits); unwrap by seams, angle-based by default (linearized angle-based flattening: the flat angles closest to the surface's under the triangle, vertex, and wheel conditions, then LSCM on the shapes they give) or conformal (LSCM), with packing: a cube cut into a cross and a cylinder cut down a side and round its caps unwrap exactly; on a 16 × 8 sphere cut along a meridian ours measures angle 0.110 rad and area 0.874 (conformal: 0.145 and 0.892); stitching islands along selected edges; smart project, cube/cylinder/sphere/planar projection, reset; a UV editor in sync with the mesh selection (select, box, islands, move, rotate 90°, pin, checker); Minimum Stretch (`minimumStretch`, independently implemented SLIM symmetric-Dirichlet local/global optimization from Rabinovich et al. 2017, determinant-safe line search, 1 to 100 iterations): exact pins, free islands packed around pinned bounds (an adjacent tile when no room remains), atomic refusal of degenerate surfaces or pins without an injective initialization, up to 128 islands and 20,000 chart vertices per operation; eight reference cases in `crates/engine/model/tests/unwrap_reference.rs`, including asymmetric nonplanar charts: a deep hump's normalized distortion energy 5.3080684 against 5.3080684, an open sphere 4.2094220 against 4.2094219, pinned coordinates within 0.0073 UV units; Live Unwrap in the UV editor, with the chosen method: one pin translates its island retaining its frame, two or more relax unpinned UVs, stationary pins and other islands remain fixed; read-only throttled drag previews, cancelled on selection or scene changes, and one undo step for the final move and solve; reference live coordinates within 0.0004 UV units for two pins and 0.000001 for one; live options are local editor preferences saved without dirtying the scene (no KDM schema change) | UV-only selection, minimum-stretch importance weights and optional flips, the 3D viewport's live unwrap after mesh or seam edits |
| Lights | point, sun, spot, area | all four, watts; shadows in both renderers: shadow maps for every kind in fast renders, with camera penumbrae following the projected axes of rectangular lamps (a sun's map covers the casters' box less large floors and backdrops that cannot shadow anything else, so a wide floor does not coarsen it; a camera render of a wide scene adds up to eight finer maps near the camera), with the depth and coverage samples for each wire shadow texel packed together after drawing. A temporary hair mesh keeps its centreline and taper when its strips face each light for shadows. Its camera shading follows a circular cross section. Blended shadow maps keep the nearest crossing inline and pack deeper crossings by texel, testing them against the receiver depth. At the storage limit additional opacity is combined with the front crossing. Clipped and blended alpha let light through ((1 − alpha) per surface: within 0.01 of the reference shares under blended planes and cubes and a clipped checker, `crates/render/raster/tests/shadows_alpha_reference.rs`) and glass casts a solid shadow; traced shadows through alpha and volumes in path tracing; a sun's light on a surface is its strength over π in fast renders too (0.540 against the reference value 0.536 on a 0.8 floor under 3 W/m² at 45°) | light through volumes in fast renders |
| Cameras | perspective, orthographic, sensor fit | perspective, orthographic, lens, sensor width and height, Auto/Horizontal/Vertical sensor fit, clipping; fit determines the frame in final renders, both viewports, camera outlines and picking, with square pixels and one scene render aspect; settings share the existing camera JSON register, with offline reference values and a round trip of a scene saved by an earlier published engine; see [camera framing and exchange boundaries](features/camera-sensor-fit.md); depth of field in fast and path-traced perspective renders: f-stop, focus distance or a focus object, a round opening or 3 to 64 blades with their rotation (corners at π/n + 2πk/n from the right), and an anamorphic ratio (height over width); 0.95 levels from the reference picture of out-of-focus lights through a six-bladed, turned, 1.4-ratio opening focused on an object | [Fast depth of field](features/fast-camera-focus.md) uses visible depth and caps the radius at 24 pixels, non-square pixel aspect, fit policy and original sensor identity in exchange formats |
| Rendering | EEVEE, Cycles | Unresolved fibre shading uses the projected mean reflectance of the sheen layer. Colour management for fast, path-traced, and composited renders and the rendered view (`render.set` `view`: Standard, which clips at white and is the default, AgX by formula: an analytic sigmoid, 40 % of the hue shift it makes, and deep colours lifted into the display's range, or Khronos PBR Neutral; `look`: none, punchy, greyscale, high or low contrast; `exposure` in stops). Fast: software rasterizer with supersampling and optional scene-linear Blackman-Harris filtering (`filterScale` relative to the output pixel pitch, zero for box averaging), ambient occlusion with `render.set` `ao`, `aoDistance` (metres, or automatic: 6 % of the scene's diagonal, 0.05 to 2 m), and `aoStrength`, shadow maps (letting light through clipped and blended alpha), ambient occlusion, clipped alpha, blended alpha and glass with partial coverage sorted by depth at each sample, and a world image as background and light (spherical-harmonic irradiance, reflections); 0.70 levels from the reference picture of the default scene. Path tracing: progressive CPU path tracer, split across workers (one per core but one, at most eight; each opens the scene and traces interleaved rows, and the engine merges their sums into the single tracer's picture bit for bit; the engine's own worker when workers cannot run; starter scene at 960×540 and 64 samples in Chromium on a 10-core machine: 3.9× faster with 4 workers, 5.3× with 8) (BVH, GGX metallic-roughness with multiple scattering, rough glass with refraction, stochastic alpha, normal maps, thin-lens depth of field focused at a distance or on an object, lights in watts (suns in W/m²) with next-event estimation and MIS, surfaces that give light sampled the same way (one point kept of eight), Owen-scrambled Sobol numbers for each decision along a path, an importance-sampled equirectangular world image (Radiance HDR, PNG, JPEG) with rotation, image textures, optional denoiser; motion blur from the render settings (a shutter in frames, centred on, opening at, or closing at the frame): what moves, turns, or deforms (shape keys, armatures, modifiers) and the camera are kept at nine times across the shutter and each sample is traced at its own time (a fast render blurs its one picture: along the camera's own move, up to 0.7% of the width to each side, and over the way each moving object's surface goes through its places at the shutter's opening, the frame and the closing, the nearest surface at each of up to 64 moments showing); volumes from shader nodes, the world's (a shader group's Volume fills space) and materials' (a Material Output's Volume fills their closed meshes; with no Surface linked their boundary lets light past): Volume Absorption ((1 − colour) × density per metre), Volume Scatter (colour × density, Henyey–Greenstein or Rayleigh), Principled Volume (scattering colour × density, absorption (1 − colour)(1 − √absorption colour) × density, and emission), Mix and Add Shader, as homogeneous media with spectral distance sampling mixed with equiangular sampling towards lights, single scattering gathered along each ray by default (zero volume bounces; `volumeBounces` for more), and transmittance on shadow rays; shader groups' surfaces lobe by lobe: diffuse, translucent, glossy and glass, a coat, scattering fibres, and a random walk under the surface for subsurface colour). Against the reference pictures: 0.33 and 0.94 levels on the default and a colour-bleed scene, 1.03 on a glass sphere (Blur Glossy off), 1.26 with depth of field, 0.37 and 0.66 under an HDR sky plain and turned; at 160×90 (`crates/render/trace/tests/bokeh_motion_volumes_reference.rs`, 128 samples against 1024): motion blur 1.37 (sliding and turning cubes) and 1.31 levels (a shape key and a moving camera), a world volume lit by a spot 3.73 (1.79 at 1024 samples: noise), Volume Scatter, Principled Volume, and Volume Absorption inside glass 2.65 (2.47 at 1024 samples: the caustic under the absorbing glass is darker, 0.58 of the clear glass's against the reference 0.84) | GPU tracing, volumes in fast renders without the landscape, motion blur of shadows and reflections in fast renders, textured (varying) volumes, Volume Scatter's Fournier–Forand, Draine, and Mie phases, Principled Volume's blackbody and attributes, motion blur of lights and particles, a Blur Glossy option |
| Compositing | compositing node groups on the scene (Render Layers, Group Output, Viewer, ~80 nodes), applied after each render | a compositing node group renders pass through (Render ▸ New Compositor, the Scene panel's Compositing row, `compositor.*`; on and off in the panel and the render dialog): fast renders (kept brighter than white and with each pixel's depth for it), path-traced renders once done, animations, and PNG exports come out composited; nodes: Render Layers (Image, Alpha, Depth, Normal, Vector, Diffuse and Glossy Direct, Indirect, and Color, Emission, Environment, Ambient Occlusion, and Cryptomatte object, material, and asset layers: the geometric passes traced for every render, the light passes from path-traced renders only, a fast render's black), Image (a scene image, PNG, JPEG, or HDR, at its own size in the middle), RGB, Value, Group Output, Viewer, Alpha Over (over, disjoint, conjoint, straight alpha), Brightness/Contrast, Color Balance (lift/gamma/gain, offset/power/slope, white point by temperature and tint), Exposure, Hue/Saturation/Value, Invert Color, Mix (19 blend modes, clamping), RGB Curves (combined and per channel, black and white levels), Blur (flat, tent, quadratic, cubic, Gaussian, fast Gaussian, Catmull-Rom, Mitchell; Extend Bounds), Defocus (disc or 3 to 8 blades; from the Z buffer and the camera's lens, or a Z scale), Vector Blur (from the vector pass), Kuwahara (classic, anisotropic), Glare (kernel (a picture as the kernel), bloom, fog glow, streaks, ghosts, simple star, sun beams; threshold with a soft knee, clamp, strength, saturation, tint, quality), Denoise (passes the picture through; the path tracer's own denoiser smooths), Ellipse Mask (add, subtract, multiply, not; rotation), Lens Distortion (radial with fit, horizontal, dispersion), Translate, Rotate, Scale (relative, absolute, scene and render size), Transform, Flip, Crop (with alpha crop; nearest, bilinear, bicubic, anisotropic; clip, extend, repeat), Keying (screen matte, edges, clip, garbage and core mattes, blurs, dilate and erode, feather, despill), Chroma Key, Color Key, Difference Key, Distance Key (RGB, YCC), Luminance Key, Cryptomatte (mattes by name, picked from the backdrop with `compositor.pickMatte`, Pick); the group is a node group with a `tree`, edited in the node editor (colour swatches, a curves square, an image picker, a matte picker, a backdrop showing the Viewer); against the reference values (`crates/engine/compositor/tests/compositor_reference.rs`, 82 cases on two 48 × 32 pictures with a hot spot and a one-pixel spike): every node but these exact to float rounding; RGB Curves within 0.001; radial Lens Distortion within 0.01 (0.03 with dispersion alone, 0.25 at worst with distortion and dispersion together); glare highlights exact at high quality, fog glow within 0.002, bloom within 0.07 of a 2.85 peak and 3% of its energy, simple star within 0.06 and 2%, streaks within 0.5 and 6%, ghosts within 0.29 and 11%, sun beams within 1.1 of a 2.2 peak (mean 0.02) and 1%; round 5's nodes against the reference values (`crates/engine/compositor/tests/compositor_nodes_reference.rs`, 83 cases on 48 × 32 pictures): transforms, crop, flip, every key but the Keying node's feather, Kuwahara classic, Extend Bounds, White Point, and the Kernel glare exact to float rounding (the Keying pre-blur within 0.001); the Keying feather within 0.29, anisotropic Kuwahara within 0.11 (0.56 on noise), Defocus within 0.08 at one blur size and 2.2 near a hot spot where sizes vary, Vector Blur within 0.75 (its smear's length and direction match, its falloff only in shape); the passes against the reference values (`crates/render/trace/tests/passes_reference.rs`, 96 × 54): Cryptomatte ids, manifests, and Pick exact, mattes within 0.013 of a block mean, the vector pass within 0.054 px inside moving objects (zero with motion blur on), normal and AO within 0.023, the light passes in shape (diffuse direct within 0.18 of a block and 1.4% of its energy; the glossy colour, an estimate, 21% high) | Keying Screen (it needs motion tracking), a shadow pass, transmission and volume passes, a denoising Denoise node, the video sequence editor |
| Viewport | solid, wireframe, material, rendered; overlays | solid, wireframe, material (shadow maps for every light kind, a world image as background and light); grid, axes, outlines, gizmos; drawn on the GPU (WebGL2) in the editor in every mode (edit, sculpt with masks, face sets, hidden faces, and multiresolution levels, weight paint, armature edit and pose, curve, text, and lattice edit, particle edit) and through a camera, matching the software viewport, which stays the reference and the fallback (more than eight lights, no float render targets); rendered shading uses the path tracer in cooperative worker steps for orbit or camera views, with scene lighting and materials, full-resolution picking and overlays, and input-revision invalidation (32 samples by default, preview at most 512 pixels per side; see `features/rendered-viewport.md`) | ambient occlusion and soft shadows in the material view, more than eight lights on the GPU |
| Animation | keyframes, F-curves and their modifiers, the NLA, timeline, armatures | keyframes on location, rotation, scale, visibility, light power and colour, lens, and material colour; auto-clamped Bézier, linear, constant; timeline with playback, frame range and rate; frame renders and frame-range renders; glTF animation out and in (sampled per frame); drivers on any animatable property (scripted expressions in a safe Python-style subset with `frame`, averaged, summed, smallest, or largest variables; variables reading a property, a location, rotation, or scale channel in world, transform, or local space, a distance, or a rotation difference; keys on a driven channel map the driver's value; drivers settle over a few passes when they read each other and are evaluated after keyframes and after every edit); keying sets (the built-in location, rotation, scale and their mixes, Available, Whole Character, and the scene's own lists of properties, one active for Insert Keyframe); actions (named key sets stashed from an object, assigned to objects or armatures, played by the Action constraint); drivers, actions, and keying sets live in the KDM state (actions and keying sets on the root, drivers in each object's animation), and glTF bakes driven transforms per frame; against the reference values (`crates/engine/model/tests/anim_reference.rs`) eight drivers of every kind and variable type match at four frames within 1e-4; the NLA (`nla.*`, an NLA editor under the viewport): tracks of action strips on each object (Push Down, strips from any action, a strip's frame range, action range, scale, repeat, reversed, blend in and out, auto blend from the neighbouring tracks, hold, hold forward, and nothing extrapolation, replace, combine, add, subtract, and multiply blending, a fixed influence, mute; tracks muted or solo; the object's own keys on top with their own blend, influence, and extrapolation; tweak mode, the strip's action edited in place through its timing, with the lower or the whole stack); F-curve modifiers on any channel (`graph.*Modifier`, the graph editor's modifier stack, which also draws the modified curve): Generator (expanded and factorized), Built-in Function (sine, cosine, tangent, square root, logarithm, normalized sine), Envelope, Cycles (none, repeat, repeat with offset, mirror before and after, counts; cyclic handles), Noise, Stepped (step, offset, start and end), Limits (independent minimum and maximum frames and values), each with a frame range with blends in and out, an influence, and mute; the NLA lives in the KDM state (`nla` on each object) and glTF, FBX, and USD export bake it and the modifiers per frame; against the reference values (`crates/engine/model/tests/nla_reference.rs`, 93 cases sampled frame by frame): 909 values within 1e-4 (largest 3e-5), noise by its spread (Kition's own noise: a standard deviation of 0.124 against 0.124, 0.166 against 0.155 four octaves deep); transition strips span a positive gap between neighboring action or meta strips and interpolate their endpoint evaluations over the same lower stack (each endpoint keeps its blend and influence); nested meta strips group contiguous strips, move/stretch children together through start/end frames, and dissolve without changing their timing or blending. The NLA editor offers Transition to Next, Group with Next, and Ungroup; the graph editor exposes each Limits bound independently. Against the reference values (`crates/engine/model/tests/nla_groups_reference.rs`), 32 transition, meta and Limits cases match within 1e-4, including different channels, endpoint blends and mute, group retiming and dissolve, time/value limits with influence, ranges and modifier order. Settings stay inside the existing NLA and animation JSON registers, with a test on a saved file (`bindings/wasm/tests/nla_groups.rs`); nested groups are bounded to 16 levels and 1024 total strips per track before reading or repairing, and nested strips whose action is gone are repaired | entering/editing child strips or tweaking their actions inside a meta (ungroup first), animated strip time, sync length, noise matching the reference values sample by sample, NLA on materials, lights, cameras, and shape keys apart from their object, .blend import of NLA tracks, driver variables on bones in pose space, FBX and USD export of driven values |
| Promo staging | (Kition's own) | `camera.move` presets (push in, push and hover, orbit, crane rise, reveal, pull back, whip pan, follow, zoom through and pull out in log space) baked as one key per frame, aimed at a target, each starting from the camera as it is so moves chain into one take; `camera.shake` decaying seeded shake and `camera.handheld` float with dead-still holds, on top of the keys; `light.studio` three-point rigs (product, dramatic, soft); `object.drop` and `object.pop` entrances; `object.hop` ballistic hops with a squash on landing; `object.gather` staggered spirals into a ring; `object.wave` scale or base-colour waves timed by distance |  |
| Rigging | armatures (edit and pose mode), vertex groups, weight painting, Armature modifier, automatic weights (bone heat), shape keys, graph editor | armatures with bones (head, tail, roll, parent, connected, deform) built in their edit mode and posed in pose mode with the Select, Move, Rotate, and Scale tools; pose keys per bone; Armature modifier (linear blend skinning); vertex groups; parenting with automatic weights by bone heat (cotangent Laplacian heat diffusion with visibility-tested nearest-bone sources) or empty weights; weight paint mode (blue-to-red weight colours on the deformed surface; Draw, Add, Subtract, and Blur brushes with weight, radius, strength, falloff, and front faces only; one undo step per stroke; Normalize All with the painted group locked; X mirror (`paint.brush` `xMirror`): each touched vertex's new weight goes to its partner across X = 0, found by position within 1.5 × 10⁻⁵ m or, with `topologyMirror`, by the edges (vertex classes refined by their neighbours', each paired with the one of its class nearest its mirror image), into the group of the mirrored name (`mirrorGroups`, made with the stroke if missing; `Arm.L`/`Arm.R`, `_l`, `-R`, ` L`, prefixes `L.`, `Left`/`Right` in any case at either end of names longer than five letters, a `.001` number kept), and where a vertex and its partner are both touched in one group the stronger touch wins both; the Gradient tool, linear or radial (`paint.tool`, `paint.gradient`, dragged live in the viewport, one undo step): the brush's falloff over the share of the way from start to end times the strength, vertices at or past the end left alone, no X mirror; Sample Weight (`paint.sample`, or a click with the tool) sets the brush's weight from the face under the pointer, the weight of its vertex nearest the pointer); shape keys (relative, animatable); a graph editor for moving, retiming, deleting, and re-interpolating keys; glTF skins, morph targets, and their animation out and in; dual-quaternion skinning (the Armature modifier's Preserve Volume) splitting each bone along its posed direction (X squared to Y, Z square to both) and weighting each bone's scale by its rotation relative to the blend (the Armature constraint's axes take the scales averaged plainly); envelopes on bones (head and tail radii, a falloff distance of 1 − (d/distance)² beyond them, a weight, and Multiply, which scales a bone's group weights by its falloff without the weight; `bone.set`, the bone panel in edit mode); the Armature modifier's Vertex Groups and Bone Envelopes (a vertex with a positive weight in a deforming bone's group follows the groups, any other the envelopes), its own vertex group, inverted or not (a missing group lets every vertex move), and Multi Modifier (the input of the Armature modifier above deformed again and mixed over its result by the group; after any other modifier it chains as usual); custom bone shapes (`bone.set` `shape`, the bone panel in pose mode): another object's evaluated mesh at the posed bone, offset, turned, and scaled in the bone's axes and by its length unless told not to, its edges in the bone's colour and its faces filled flat unless drawn as wire (no fill in wireframe shading; never picked; the octahedron in edit mode and when the object is gone), drawn alike by both viewports; against the reference values (`crates/engine/model/tests/armature_options_reference.rs`, : envelopes, groups with envelopes, Multiply, the modifier's group, Multi Modifier stacks, and dual quaternions on three turned and scaled bones (a chain and a uniformly scaled one) within 1e-6 on every vertex of 12 cases (60 and 80 vertices each), the reference tube and Armature constraint of `anim_reference.rs` within 1e-6, six gradients and six mirror cases (position, topology on a mesh jittered by 3 cm, made, one, and unmirrored groups) within 1e-6 on every weight, 78 flipped names exactly, and three custom shapes placed within 0.92 pixels of the reference drawing seen from the top and the front | Sample Weight checked against reference values, group membership at weight 0 (here a zero weight is no membership, so such a vertex takes the envelopes), envelopes drawn as the Envelope display, the custom shape's Override Transform and Wire Width and shading of its faces, Y and Z mirror, Mirror Vertex Group |
| Sculpt | sculpt mode, brushes (Draw, Clay Strips, Smooth, Grab, Inflate, Crease, Flatten, Pinch, Snake Hook, Mask, Draw Face Sets), mask operations, symmetry, voxel remesh, dynamic topology, the Multiresolution modifier, face sets, hiding, box and lasso masks | sculpt mode on one mesh (Object ▸ Sculpt Mode or the status bar switch); the eleven brushes with radius in pixels, strength, falloff, front faces only, auto-smooth, subtract (or Cmd held), X/Y/Z symmetry, spacing, and pen pressure; vertices found through a uniform spatial grid, so a dab on a 200k-vertex mesh takes about 1 to 6 ms natively; a brush circle over the viewport and the mask drawn darkened; Invert, Clear, Fill, and Smooth Mask; voxel remesh (surface nets on a signed distance field) at a chosen voxel size; dynamic topology (`sculpt.dyntopo`: turning it on cuts the mesh into triangles; after each dab, edges passing under the brush longer than the detail size split and edges shorter than two fifths of it collapse where the surface stays a manifold that does not fold, carrying the mask, vertex groups, shape keys, texture coordinates, seams, face sets, and hidden faces; relative detail in pixels, constant detail per metre, or brush detail as a share of the radius; Subdivide Collapse, Subdivide, or Collapse; Detail Flood Fill); the Multiresolution modifier (Subdivide adds a level, sculpt mode sculpts the modifier's sculpt level while the base keeps its vertices, the levels shown and sculpted are its settings, Delete Higher, Apply Base, Reshape from a mesh with the highest level's vertices; Unsubdivide and Rebuild Subdivisions recover complete quad levels and retain all existing visible detail in the mesh blob, with atomic rejection of unsupported topology and data; see [recovery bounds and tests](features/multires-recovery.md); each level is a Catmull–Clark subdivision of the one below on its limit surface plus offsets kept in the surface's own frame, so detail follows when a lower level or the base changes; against the reference values (`crates/engine/model/tests/multires_reference.rs`) levels 1 to 3 of the default cube and UV sphere have the same vertex counts and every vertex within 1.2 µm of the reference values, and the default plane within 1.9 mm (its boundary corners)); face sets (Draw Face Sets, from masked, from visible, by loose parts, clear) tinted in the viewport; H hides the face set under the pointer, Shift+H shows only it, Alt+H shows every face, and hidden faces are neither drawn nor sculpted; Box and Lasso Mask, Hide, and Face Set tools (Cmd: unmask, show), optionally outside the shape or front faces only, and `sculpt.gesture` for the agent; `sculpt.stroke` for the agent with points in world or viewport coordinates; each stroke or operation is one transaction and one undo step; the mask, face sets, hidden faces, and levels are stored with the mesh and saved | dynamic topology checked against reference values, recovery on ambiguous regular components and non-quad bases, nonlinear UV detail and other vertex/face attributes during recovery, render levels, masks and face sets painted at a level above 0, cloth and pose brushes, textured brush alphas, line and polyline gestures |
| Particles & Hair | emitter and hair particle systems, collisions, halo and object rendering, children, Particle Edit grooming, hair dynamics, caching | systems on mesh objects (Particles panel, `particle.*`): emitters (count, frame start and end, lifetime with random, from faces, vertices, or volume, jittered or random from a seed, normal, object, and random velocity, scene gravity with a weight, drag, bounce off or die on collider meshes after modifiers) drawn as halos (small octahedra, at least a pixel wide in the viewport) or as copies of an object with size and random rotation; hair (count, segments, length, simple or interpolated children, a root width tapering to the tip) drawn as ribbons facing the eye in the viewport, renders, and the path tracer; Particle Edit (comb, cut, length, puff, smooth; a stroke is one transaction and one undo step; Delete Edit); the settings live in the KDM state (`particles` on each object, one record per system like modifiers) and groomed strands in a hair blob per object; simulated particles are derived, never saved: a particle at a frame comes from the settings and the seed alone, so any frame shows at once and every KDM state sees the same ones, with recent frames cached for playback; a groom that no longer fits (a peer changed the count) is dropped; exports bake halos, instances, and hair (ribbons across the root normals) to meshes, and Convert makes them a real mesh; against the reference values (`crates/engine/model/tests/particles_reference.rs`): the default emitter on the default plane has 46 and 247 particles alive at frames 10 and 50 with mean heights −0.0344 m and −5.3187 m, and default hair on the default UV sphere has 1000 strands of 6 points with a mean length of 4.0000 m; force fields push emitter particles (integrated with a Runge-Kutta step per frame; an object's own field leaves its own particles alone); a density vertex group (`densityGroup`) weights where particles and strands start (faces by their corners' mean weight, vertices by their own), the count staying; against the reference values (`crates/engine/model/tests/fields_reference.rs`), one particle released beside each kind of field lands within 1 mm and 2 % of the reference positions at frames 10 and 30 (Force 0.672 m, Wind with flow 0.474 m, Vortex (0.470, −0.380) m, Drag 0.865 m), turbulence's mean speeds match within a third (different noise: 0.089 and 0.276 m/s against 0.089 and 0.283), and density groups give a mean x of 0.330 and 0.497 on a ramp and a step (0.335, 0.501); hair dynamics on hair systems (`dynamics` in `particle.set`, the Particles panel): the parent strands baked with the scene's physics (children follow them) as extended position-based dynamics, roots held on the emitter, segments keeping their length, bending back to the rest shape per unit of length (stiffness, damping), air damping, mass, a pin towards the rest shape, force fields and gravity, and collision objects (not the emitter); a frame stands for 1/√1000 s; against the reference values (`crates/engine/physics/tests/hair.rs`): level 1 m strands settle with their tips within 1.3 cm of the reference positions at stiffness 0.05, 0.5, and 5, twice as long, a heavier point, and a pin (0.660 m down at the default against 0.661), their tip paths within 1.3 to 9.4 cm (root mean square) over 200 frames and within 4 mm over the first six, upright strands stand, fields bend them within 2.2 cm, strands on a collision plane rest 3.7 mm higher, and on a sliding emitter the roots follow exactly and the tips trail and swing past within 6.1 cm; airborne boids (`physics: boids`) with Average Goal, Avoid, Separate and Flock rules, current world-space targets, deterministic event-aware replay, bounded neighbor search, typed commands and Particles panel controls; [scope and limits](features/boids.md) | Fuzzy and extra boid rules, hidden seed-dependent boid turn trajectories, ground and collision boids, keyed and fluid physics, the vertex-mode density lean of the reference values (0.394 against 0.434), rendered child clumping and kink, hair as curves in exports |
| Constraints | object and bone constraints, inverse kinematics | stacks on objects and pose bones with influence, on/off, order, apply, and remove: Track To, Damped Track, Copy Location, Copy Rotation, Limit Rotation, Child Of (set and clear inverse; objects), and IK (chain length, target, pole and pole angle, iterations; bones). Evaluated in world space after the owner's own transform, in dependency order; a cycle through targets or parents is refused, and repaired after merges. Track, copy, limit, and Child Of match the reference values within 1e-4; IK matches them within 1e-3 on two-bone chains (pole included) and within 0.05 on three-bone and out-of-reach chains. glTF export bakes constrained objects and bones per frame. Also Stretch To (rest length taken when aimed, volume on XZ, X, Z, or none, bulge, swing or plane rotation), Floor (any signed axis, offset, the target's rotation), Transformation (location, rotation, or scale mapped through ranges onto any channel, axis remapping, extrapolation, every mix), Action (a target channel picks the frame of an action; replace, before, after, full, aligned, and split mixes; a connected bone keeps its head), Armature (weighted bones, linear or dual quaternions), and Spline IK (a bone chain fitted along a curve: fit, none, or original lengths, chain offset, even divisions, curve radius, inverse and volume-preserving thickness); owner and target spaces World, Local, Pose, and Local With Parent on Copy Location, Copy Rotation, Limit Rotation, Transformation, and Action. Against the reference values (`anim_reference.rs`): Stretch To, Floor, Transformation, spaces on objects and bones, and Action match within 1e-4, Spline IK within 2e-3; the Armature constraint with dual quaternions on a turned and scaled bone within 1e-6 (`armature_options_reference.rs`) | Spline IK's curve tilt and bulge limits, Action constraints reading bone-local spaces of other armatures, Child Of with spaces, reading a sheared owner's rotation (a non-uniformly scaled parent) in world space |
| Physics | rigid body world, rigid bodies, cloth, collision objects, point caches and baking | a rigid body world (gravity, substeps, solver iterations, speed, frame range) and rigid bodies (active or passive, dynamic, animated passive bodies pushing active ones, mass, friction, bounciness, linear and angular damping, margin; box, sphere, capsule, cylinder, convex hull, and mesh (passive) shapes, flat meshes given a skin) solved deterministically: convex hulls with SAT face and edge contacts clipped to four-point manifolds, a sequential-impulse solver with warm starting, friction, restitution, and Baumgarte stabilisation; cloth as extended position-based dynamics (stretch, shear, and bending links, air damping, a pin vertex group) colliding with collision objects (thickness, friction); settings in the scene (optional `physics` registers on the root and on objects) with their defaults; the bake is derived data, never saved: each person's KDM state bakes its own, shown while it matches the scene, re-baked when an input changes, stepped a few frames at a time in the engine's worker with progress (Bake, Free Bake); the timeline, renders, and glTF, FBX and USD exports (sampled per frame; USD the rigid bodies only) show it; Bake Physics to Keyframes (`physics.bakeToKeys`, an agent's way) writes the rigid bodies' motion as their objects' own location and rotation keys, straight lines within 0.1 mm and 0.01° of the bake, which are saved, read and exported as any animation, the bodies then passive and moved by them, and the shapes of cloth and soft bodies as their meshes' own shape keys, one for each frame that the line between its neighbours does not give within 0.2% of the mesh's size, the meshes then simulated no more. Against the reference values in brackets (`crates/engine/physics/tests/reference.rs`): a 2 m cube dropped from 4 m rests at 1.0000 (1.0001), settled from frame 20 (27); a stack of five 1 m boxes stands within 1 mm (2 mm); eight dominoes lean 84, 78, 78, 78, 79, 79, 78, 90° (90, 78, 78, 79, 79, 79, 78, 90°); a 3 m cloth draped over a 1 m sphere spans ±1.30 m down to −0.53 m with a mean displacement of 1.17 m (±1.28 m, −0.47 m, 1.12 m). Rigid body constraints on any object (usually an empty; Physics panel, `physics.constraint.*`, Connect makes one per pair of selected bodies at their midpoint): fixed, point, hinge (an angle limit), slider (a distance limit), and generic spring (per axis limits and springs with damping), joining two bodies at the object's origin and axes, with collisions between them off by default and breaking past an impulse threshold, solved as rows beside the contacts; deactivation (bodies fall asleep after 2 s below their speeds and wake when something awake hits them, or start asleep); force fields on any object (`physics.field.*`, New Force Field adds an empty): force, wind, vortex, turbulence, and drag with strength, flow, falloff power, and a maximum distance, pushing particles, cloth (wind across its surface only), and rigid bodies (scaled by the frame's time); cloth self collision (vertices kept a distance from the cloth's own triangles, on the side they came from) and air damping per kilogram; the viewports draw fields and constraints. Against the reference values (`crates/engine/physics/tests/constraints.rs`): a 2 m pendulum on a hinge or a point is within 2 cm of the reference positions over 100 frames (at frame 100 (0.139, −1.996) m against (0.119, −1.997) and (0.137, −1.996)); a hinge limited to ±30° stops at (1.732, −1.001) m (1.732, −1.000); a slider down a 45° axis slides to 14.361 m (14.363) and stops at its 1 m limit; a generic spring bobs to −2.726 m at frame 25 and −1.678 m at frame 100 (−2.730, −1.679); a constraint breaks at a threshold of 0.05 and holds at 0.2; a body asleep hangs and a knocked one falls; fields push a 1 kg box 0.0747 m (0.0747), a 2 kg one 0.0374 m (0.0374), with flow 0.0436 m (0.0436), and cloth 0.0158 m (0.0160). Soft bodies on meshes (Physics panel, `physics.softBody.*`; an object is cloth or a soft body): vertices with a mass on springs along the edges (pull and push below 1 holding p/(1−p) per unit of strain, damping) and between vertices two edges apart (bending), a goal drawing them to the mesh as animated (a goal vertex group scaled between a minimum and a maximum times the default weight, stiffness S/(1−S) with S = stiffness × weight⁴, damping; weight 1 follows the mesh exactly), air friction, gravity and force fields, collision objects (thickness, friction, and a new damping that takes the bounce: 0.58 − 2.2 × damping of the speed is kept), self collision off by default (vertices as balls a share of their edges' mean length across), and their own frame range (at rest before it, held after it), baked with the rest; soft bodies and hair dynamics are settings in the objects' existing `physics` and `particles` registers (no new KDM fields); time runs per frame (1/√1000 s of gravity a frame, whatever the frame rate, with a speed), semi-implicit Euler from ten steps a frame up to 300 for stiff springs. Against the reference values (`crates/engine/physics/tests/soft.rs`): the default cube on its goal follows the reference path within 0.4 mm over 60 frames; a grid hanging from a pinned edge keeps the pinned row exactly, every vertex within 1.3 mm at frame 11 (5.7 mm with bending) and the centroid within 1.1 cm to frame 31, then swings as wide (1.38 m against 1.37) about a centroid 3.5 cm higher and a lowest point 7 cm higher (−1.558 m against −1.628) over frames 60 to 120; chains on a goal settle within 0.1 mm; a dropped cube falls within 0.3 mm, rebounds 0.75 m (0.81) and rests 6 mm higher (0.519 m, lowest 0.020 m, against 0.512 and 0.017); bounces off planes of damping 0, 0.1, and 0.5 reach 0.322, 0.137, and 0.020 m (0.321, 0.134, 0.019) and rest 1.6 mm higher; fields push within 0.2 % (Force, two masses) and 0.4 % (Wind); a frame range of 10 to 30 matches within 0.13 mm; independent cloth and soft-body `effectorWeights` for All, Gravity, Force, Wind, Vortex, Turbulence and Drag (defaults 1, range -200 to 200), gravity independent of All, nonpositive All-times-kind products disabled, settings in existing physics JSON registers; failed divergent bakes clear their derived cache and require an explicit retry. Public-app weight-transfer identities, exact defaults, and atomic edits are covered in `effector_weights` tests; existing absolute trajectory gaps remain | fluids, particles in the simulation, field weights for particles, hair dynamics and the rigid-body world, field collection filtering and unsupported field kinds, cloth caches in exports, soft body edge and face collisions, stiff quads, plasticity, shrinking, aerodynamics, and pinned vertices yielding to their edges |
| Files | .blend; glTF, OBJ, STL, FBX, USD | .kscene; glTF/GLB (with UVs and embedded images), OBJ (with UVs), STL in and out; .blend import (plain or compressed: objects, hierarchy, meshes, curves, texts, Principled materials with packed emission and approximate UV noise bumps and, for a material on a single mesh, object-space noise baked into its normal map. Fine height variation is converted to normals before reducing the map resolution. Also cameras, lights, modifiers, and object keyframes from layered and older actions); FBX in (binary 7.x and ASCII) and out (binary 7.4): hierarchy, pivots and rotation orders, axis and unit conversion, meshes with UVs, materials with embedded textures, cameras, lights, armatures with skin weights, shape keys, and animation; USD in as USDA, binary USDC, and USDZ (either layer first), out as USDA, binary USDC (typed crate 0.8.0), and USDZ (64-byte aligned, images packaged): transforms with time samples, meshes, preview-surface materials with base colour, metallic-roughness, and normal images, cameras, lights, UsdSkel skeletons with skin weights and joint animation, and blend shapes with animated weights; checked against reference values (posed vertices at frames 1, 11, 21 within 2e-3, weights, counts) | USD variants, payloads, and references to other layers |
| Scripting | Python `bpy` | agent commands with JSON schemas | — |

## 6. Platform level

Engine contract 2 (the document is a KDM state, section 7), KHP `basic`, object model
namespace `Scene` (served to the agent as `scene_*`). The headless conformance suite edits
`conformance/basic.kscene`. The KDM is a plain object store with an ordered change log: concurrent
edits are not merged. Its performance mode runs in `bindings/wasm/tests/perf.rs` (section 7.4).

## 7. KDM state

The document is a KDM state (`kition-base` `session`, engine contract 2), schema `kit.scene`
version 1 in `crates/kdm/kdm-model/model/schema.json` (frozen before the first release: an
existing type never gains a container field). A person and agents edit one scene through one
ordered line of changes; another session follows it by taking the changes in order, and a draft
comes back as one step (`mergeChanges`). The choices below say how the scene is laid out in
records.

### 7.1 Schema

| Type | Fields | Notes |
| --- | --- | --- |
| `Scene` (root, id `scene`) | `objects` (list of `Object`), `materials` (list of `Material`), `images` (list of `Image`), `nodeGroups` (list of `NodeGroup`), `world`, `render`, `timeline`, `physics` (json each), `camera` (integer, optional), `actions` (list of `Action`), `keyingSets` (list of `KeyingSet`), `activeKeyingSet` (json, optional), `keys` (map) | The lists keep the outliner's and the panels' order. `timeline` is the frame range and rate, never the current frame. `keys` holds the ids each actor's range has issued. |
| `Object` | `key` (integer), `name`, `kind` (enum), `data` (json), `mesh` (blob-shaped manifest of the mesh's parts, optional), `location`, `rotation`, `scale` (json each), `parent` (integer, optional), `parentInverse` (json, optional), `hidden` (boolean), `material` (integer, optional), `text` (text), `bones` (list of `Bone`), `modifiers` (list of `Modifier`), `constraints` (list of `Constraint`), `physics` (json, optional), `particles` (list of `ParticleSystem`), `hair` (blob-shaped manifest of the groomed strands' parts, optional), `animation` (list of `Channel`), `nla` (list of `NlaTrack`), `nlaAction` (json, optional), `tweak` (json, optional) | `key` is the engine's object id, which commands, inspect, and references use. Location, rotation, and scale are separate registers. `data` is the kind's settings without an armature's bones and a text's body. |
| `Material` | `key`, `name`, `data` (json), `animation` (list of `Channel`) | `data` is everything but the id and name. |
| `Channel` | `property`, `index`, `path` (optional), `keys`, `driver`, `modifiers` (json, optional) | One component of one property; its keys are one register. |
| `Modifier`, `Constraint`, `ParticleSystem`, `NlaStrip` | `name`, `data` (json) | `data` is the item's settings; a meta strip's children are in its `data`. |
| `NlaTrack` | `name`, `muted`, `solo` (boolean, optional), `strips` (list of `NlaStrip`) | |
| `Bone` | `name`, `data` (json), `constraints` (list of `Constraint`) | |
| `Action` | `name`, `channels` (list of `Channel`) | |
| `KeyingSet` | `name`, `paths` (json) | |
| `NodeGroup`, `Node`, `Link` | a group's `key`, `name`, `tree`, `inputs`, `outputs`, `nodes` (list of `Node`), `links` (list of `Link`); a node's `key`, `kind`, `location`, `values` (map) | |
| `CommentThread`, `Comment` | the shared comment types: a thread's `anchor` (on objects, `{ ids: [object record ids], label? }`, or on the scene, `{ page: "scene", label? }`), `resolved`, `comments`; a comment's `author`, `name`, `body` (text), `created`, `mentions` (`kdm.CommentMentions`, the people its text mentions) | Threads stand beside the content (nothing in the scene points at them; the engine's scene does not hold them). `comment.*` writes them, one transaction and one undo step of its caller, written as them, by the one permission rule of the person's role (KitCommon CM-C12: an editor deletes and moves any comment, a commenter only their own, a viewer changes nothing; each changes only their own comments' text; the editor sets the role, `setCommentRole`); they are saved with the content. A thread is leased as `{ type: "object", page: "comments", id: <thread> }` with the comment permission; a new thread takes none. The editor shows them in the frame's comments panel and pins a thread at its first object's top-right corner in the viewport; a press on a pin shows the thread beside it. New comment (the panel, Mod+Alt+M, the viewport's menu) is on the selected objects, in edit, pose and sculpt mode on the object being edited, from the menu on empty space on the whole scene; with nothing selected the field opens without a place and holds its Send until a press on an object puts it there or a press on empty space on the whole scene (`web/src/CommentPins.tsx`). A thread on the whole scene given no label (an agent's) reads back labelled "The whole scene". A person who may only comment selects objects with a press and comments as an editor does (the engine manifest's `commentCommands`). |
| `Image` | the members of its asset reference (`KitModel` M30): `asset` (`kition-asset:<sha256>`, the tool id), `mime`, `name`, `size` (bytes, when the writer had them); and the kit's `format` beside them | Images are attachments (the kit asset standard): the record names the image and never holds its bytes, so no change or blob bundle carries them. The session keeps the bytes; the editor keeps every image in the host's asset store and hands the engine those it lacks (`assets`, `assetBytes`, `wantedAssets`, `addAsset`; web/src/assets.ts); an image a panel reads is kept there first and refused with a notice where the host keeps no assets. The same picture added twice is one record. |

Choices:
- **Geometry is attachments in parts.** A mesh's positions, faces, loose edges, UVs, seams, pins,
  vertex groups, shape keys, shading, mask, face sets and multiresolution levels are one buffer
  (`mesh_blob`, a binary buffer with a JSON tail; groomed hair likewise, `hair_blob`). The buffer is
  cut into parts where its content says (`geometry.rs`: a gear rolling hash over the last 64 bytes,
  parts of 16 to 256 KiB, about 80 KiB on average; a buffer of up to 16 KiB is one part), and each
  part is an attachment the host's asset store keeps, named `kition-asset:<sha256>` (the kit asset
  standard). The `mesh` and `hair` registers (`blob` fields) hold one asset reference (`KitModel`
  M30), and it names bytes the host keeps: a one-part buffer's own bytes, `{asset, mime, size}`;
  a buffer of several parts its **parts list**, an asset of its own
  (`application/vnd.kition.scene.parts+json`) whose bytes are `{mime, size, parts: [<asset
  reference>, ...]}`, the buffer's type and size and its parts in order. A session that lacks the
  list asks for it first, then for the parts it names. An edit-mode operation replaces the
  reference in one register, so a mesh is always one whole mesh, never a mix that breaks faces,
  and edits of different meshes are separate registers; a change carries the reference and no
  bytes. An edit makes new only the parts around what it
  touched: one sculpt stroke on a 203,401-vertex grid (12.97 MB in 155 parts) makes 2 new parts
  (and a new parts list), and the change holds one reference (`bindings/wasm/tests/geometry_assets.rs`). A mesh with a
  part not yet here reads as empty until the part comes; the editor puts new parts in the host's
  store and hands the engine those it lacks (`assets`, `assetBytes`, `wantedAssets`, `addAssets`;
  `web/src/assets.ts`).
- **Stacks are lists of records.** An object's modifiers, constraints, particle systems, NLA
  tracks (and each track's strips) and an armature's bones (and each bone's constraints) are
  records of their own in an ordered list (`held.rs`): adding to a stack or editing one item of
  it leaves the other items' records alone. An item's settings are one `data` register: they
  depend on each other (a modifier's operand, a bone's parent).
- **Animation lives with its target.** An object's keyframe channels are `Channel` records in its
  `animation` list, a material's in the material's, an action's in the action's; each channel's
  keys (with its driver and F-curve modifiers) are one register, so keys on different properties
  of one object are separate registers. An object's NLA tracks are its `nla` list and the blend
  of its own keys its `nlaAction`; tweak mode (the strip, the action it plays, and the keys put
  aside) is its `tweak` register, so tweak mode and its keys always change together.
- **A 3D text's characters are text.** A text object's body is the `text` field of its record:
  typing in it changes the text's characters, not a whole register.
- **The current frame is session state.** It is kept with the editor's view state, not in the
  KDM state. Animated properties hold values evaluated at the local frame,
  so the recorder writes the KDM state's stored values for them, never the evaluated ones; an edit
  of an animated property without a key stays local until the frame changes.
- **Ids never collide.** Engine ids are minted from a range per actor (`ids::range`): 245,696
  ranges of 16,384 ids, so two sessions share one only by a chance of one in 245,696. The
  starter scene's ids are below every range, and the repair's (for a key a merge found twice)
  above.

### 7.2 Commands as transactions

Commands keep running on the engine's `Scene` (the view). After each command the bridge
(`write::write_changes`) diffs the scene before and after and writes what changed as one
transaction of the command's origin: created and deleted records, list moves, changed
registers, new blobs. The view is then the scene the command made. Undo and redo go through the
KDM state (contract 2 E14a): `edit.undo` takes back the last step of its scope (`person` or
`agent`), never the other scope's, and the view is re-read from the KDM state. Changes from another
KDM state are imported the same way. A command that fails writes nothing.

### 7.3 Repair

After an import, a file read again or a model batch (`SceneModel::validate`), deterministic for
every KDM state:
- list entries of deleted records go, records no list names go, and a record listed twice
  keeps its first place (held records too, with what they hold);
- an item of a stack named like an earlier one gets a name of its own (`Mirror.001`); two
  channels of one component become the first, with the keys of both (the first's on a frame both
  keyed);
- a parent, material, or scene camera that no longer exists is cleared (the camera falls back
  to the first camera in the list); a parent cycle is broken at the object with the highest key;
- a material slot or the world image naming an image no record holds is cleared;
- a camera focusing on an object that no longer exists lets go of it (it focuses at its
  distance again);
- a bone drawn by an object that no longer exists (its custom shape) gets its octahedron back;
- an NLA strip whose action no longer exists goes; tweak mode follows its action's strip when
  the strip moved, and when no strip plays that action any more it ends, the keys put aside coming back as the object's own;
- a constraint target or pole that no longer exists is cleared (the constraint stays); a dependency cycle through constraint targets and parents is broken
  at the object with the highest key, whose constraints on the next object in the cycle go.

### 7.4 Performance budgets

Measured by the performance mode of kition-base's `kition_convergence` (`cargo test --release -p
kition-scene-kit --test perf -- --ignored --nocapture`, native release, Apple M-series), on a
scene built from random commands (50 objects, a 30.5 KB snapshot):

| Step | Budget | Scene |
| --- | --- | --- |
| Open a KDM state from a snapshot | < 50 ms | 1.4 ms |
| 1,000 changes from another KDM state, each its own import | < 10 s | 2.6 s |
| Keystroke to paint (a move and the viewport repaint), p50 / p95 | p95 < 50 ms | 15.3 / 19.7 ms |
| Memory per KDM state | < 16 MB | 1.1 MB |

### 7.4a Presence

When the host shares presence (Kit UI protocol section 7e, capability `presence`), the people
who have a scene open see each other.
Each shares its selected objects as their KDM ids, the scene point under its pointer (the surface
there, else the ground plane) and, in edit mode, the mesh it edits and up to 256 of its selected
vertices (`presence.local`). The editor hands the host's `presence/peers` to the engine
(`presence.peers`): the renderer outlines each peer's objects in the peer's colour (never over a
locally selected object), and the engine places each peer's pointer, a name tag at the first
object they selected, and their vertices in this view's pixels for the editor to draw
(`presence.place` again after the view changes). The outliner badges each object with the people
who have it. The agent is a peer like anyone, recognised by its `agent` principal. Presence is
never saved, undone, or part of the KDM state.

#### Live editing and leases

Scene negotiates `live-editing` when the host offers an ordered log and the open engine exposes the live KDM state methods. Each editor opens the agreed snapshot with its blobs, starts at the host sequence, and exports pending transactions. The host delivers remote batches in order and acknowledges the author's exact submitted bytes. Undo produces a new submission for the author's own change. Opening a matching file and snapshot produces an empty export.

Scene has one flat `Scene.objects` list. Parenting is an object property. The following scopes are JSON strings. An object scope has `type: "object"`, `page` and `id`. A container order has `type: "page"` and `page`. The id is the durable KDM record id, so renaming or moving a record keeps its lease.

| Edit | Scope | Lifetime |
| --- | --- | --- |
| Move, rotate, scale, rename, restyle, reparent or delete a scene object | Object in `scene.objects`, including each descendant of an affected parent | Pointer or modal begin through confirm/cancel, field edit through commit/cancel, or the command |
| Reorder the outliner | Page `scene.objects` | The reorder command |
| Add a scene object | None | The new record receives a fresh id |
| Type or erase letters in a text object | None for `Object.text`. Frame and text layout settings use the object's scope | Character operations merge during typing |
| Mesh, sculpt, hair, weight paint, curve or rig editing | The edited object in `scene.objects`; mesh and hair geometry are one manifest each (their parts are attachments) | Mode entry through exit, including brush strokes |
| Material or image changes | Material in `scene.materials` or image in `scene.images`. Changing a texture slot edits its material | Field, gesture or command |
| Animation and owned stack entries | Object or material for its own channels, modifiers, constraints, bones and NLA tracks. Shared actions and keying sets are in `scene.actions` and `scene.keyingSets` | The command and its affected records |
| Node graph | Group in `scene.nodeGroups`; node in `nodes.<group KDM id>`. A group reservation also takes its node page | Drag or command |
| Scene settings | Object `scene.<field>` in page `scene` for world, render, timeline, physics and scene camera settings | The setting change |
| Personal viewport camera, frame navigation and selection | None | Per editor |

The engine plans a command's scopes (`sceneLeaseScopes`) from the table of what the command reads and from a trial run: the command runs on a private fork of the KDM state and every existing record it would change adds its owner's scope, so nothing it writes goes uncoordinated; a change to a record no scope covers is refused with a notice, and nothing is written. The editor acquires every required grant before sending a write and releases earlier grants on refusal. A grant held since a press, a mode, a transform or a field began is confirmed again (`reconfirm`) before the command, release or Enter that writes: when it expired while the connection was down and another editor holds it now, or the host cannot be reached, the edit is cancelled (a transform goes back, a stroke or drag is dropped) and the person is told. The host supplies the holder's name and colour. An incoming submission refreshes the basis of a transform, field preview or stroke. Deleting an edited object ends the edit, removes the missing selection and tells the person. Typing inside its frame can coexist with another editor's frame manipulation.

Presence carries durable selection ids, text positions in Unicode scalar values, and a pointer in scene coordinates. The SDK draws peer marks and history authors over the local projection. Print hides this layer, and model export and thumbnail rendering read the engine independently of it. Hosts serving presence alone use Scene's viewport pointer, selected-vertex marks and outliner badges.

The editor assembles checkpoints. The host stores the file, KDM state snapshot and the agreed sequence together and supplies them on a late join; the blob bundle is empty (`blobs` and `blobsSince` answer no bytes). Meshes, groomed hair and images travel as references, and each editor reads their bytes from the host's asset store.

### 7.5 File

A `.kscene` file (format version 1) holds the scene's content, not its history (kition-base data
model 7.3, rule M16b). It is a ZIP of `mimetype`, `meta.json` (`format`, `formatVersion`, `kit`,
`kdm`, `schemaVersion`, `docId`, and nothing a save changes), `content.json` (the KDM content
encoding, kition-base data model 7.4, DEFLATE at a fixed level: the state with its document id and
object ids, and no version, lineage, actor or origin; no deleted or overwritten content); no
asset bytes (a package carries them under `assets/<sha256>`, section 3) and no preview image. The
history lives with the host (`snapshot()` of the live KDM state and its checkpoints), never in the
file.

The person's view (the viewport's camera, shading, grid and overlays, the current frame, the UV
options) is never in the file either, so two sessions that open
the same file and save it without an edit write the same bytes. It is the person's view state
(Kit UI protocol section 7n): the editor reads it with `readViewState` when a document opens and
puts it back with `view.restore`, and writes the last `view.state` answer to the host a second
after the view stops changing, when the document or the page goes away, and after each save
(`useKitSession`'s `viewState` option); none of it is an edit. A host without the `view-state` capability
keeps none: the scene opens with the default view. The view state holds no selection, as in every
kit (owner, 2026-12-03): a scene always opens with nothing selected, and `view.restore` keeps the
selection as it is. `view.restore` ignores a state whose `v` is not 1 and leaves out what the
scene no longer has. The viewport's size is
the editor's canvas (`view.resize`), not part of the view state. A file without
`content.json`, or whose content names another document than `meta.json`, is damaged; files of
earlier layouts and earlier releases (`replica.kdm`, `content.kdm`, `blobs/` entries, the
`{hash, mime, size}` mesh form) are not read (owner, 2026-12-05).

Saving: `save` writes `KdmState::content_snapshot`, which depends on the state alone, so an
unchanged scene saves to the same bytes and a save writes no change. `SceneDocument::save_file`
is the same, for code that saves a scene itself (tests, sample builders). Every committed sample
opens and saves to its own bytes (`bindings/wasm/tests/samples.rs`).

Opening: a file opened alone is the same document with the same object ids and takes edits. A file
opened on the KDM state the host stored for it goes through `kition_kit::session::take_file`:
nothing when both hold the same state, otherwise the file's state written by object id as one
`system` `import` transaction on the stored KDM state's line of changes. A file another program
saved while the scene is open is taken in the same way (`reconcile_reread`).

Identity and forks (Kit Process Protocol 5.6, KitModel M7a; `kition_scene::SceneFiles`, served as
`file.identity` and `file.fork`): the file embeds its content KDM state, so a byte copy is
the same document. Its identity is the docId of `content.json`; an empty file has none, and other
bytes or damaged content are refused. A fork writes the SDK's copy under a new docId as
`content.json`, sets `meta.json`'s docId to it, keeps the entries the kit does not know (a
package's `assets/`), and nothing else.

### Rigid body motors

The Physics constraint type **Motor** independently enables linear and angular drives along
and about the constraint object's X axis. Both toggles default off, the linear target velocity and
both maximum impulse controls to 1, the angular target velocity to 57.29578 degrees per second (one
radian a second). Positive target velocity drives the first body relative to the second; angular
target velocity is in degrees per second. Other degrees of freedom stay free, so a separate
hinge or slider can guide the motor. The linear impulse acts at the constraint pivot and can
produce torque when that pivot is offset.

The solver bounds each drive's accumulated impulse per substep by the maximum impulse control
multiplied by the substep duration. Solver iterations cannot multiply
that bound. The settings extend the existing object physics JSON register (no new KDM
field), survive undo and saved files, and invalidate a derived bake when edited. Commands
`physics.constraint.add`, `.set`, and `.connect` accept `kind: "motor"`; `.add` and `.set` also
accept `linearMotor`, `angularMotor`, `linearTargetVelocity`, `angularTargetVelocity`,
`linearMaxImpulse`, and `angularMaxImpulse`. The English and Chinese Physics panels expose
these settings with the shared controls.

The reference values are in `crates/engine/physics/tests/fixtures/motors-reference.json`;
`crates/engine/physics/tests/motors.rs` compares evaluated positions within 2 mm and orientation
within 0.003 rad over the reference frames. This covers signed targets, reached
velocities, low caps, unequal masses, rotated axes and body frames, offset pivots, two-body
motion, both drives together, disabled controls and constraints, deactivation, and breakable motors. Motor breaking uses the
maximum individual drive impulse, including an exact threshold, rather than summing both drives.
Animated drive settings are not exposed. These checks cover the reference scenes and do not
claim general equality for arbitrary contact configurations.
