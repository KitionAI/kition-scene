# Gaps

Every known shortfall of Kition Scene, from the feature catalogue: features that are not yet `has`,
then the differences recorded on features that work. Update the feature in `features.yaml` when you
land work, then this list. The comparison with the target application is in
[parity/target-app-parity.md](parity/target-app-parity.md); the order of work is in [roadmap.md](roadmap.md).

## Features not done

- `scene.animation.timeline` (P1, partial): Keyframes, frames, drivers, keying sets, actions, NLA and the graph editor. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.collab.presence` (P1, partial): Presence of other people in the scene. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.compositor.nodes` (P1, partial): Compositor. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.curve.text-lattice` (P1, partial): Curves, text objects and lattices. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.edit.history` (P1, partial): Undo, redo, delete, duplicate and selection. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.file.blend-nodes` (P1, partial): The material nodes, shape keys, curve materials, collections, hair, lights and sky of a .blend file. Paint kept per face or per corner is blurred over the faces that share a vertex. Curves on colours, sky textures, environment images of the world and displacement are left out. A Geometry Nodes group comes in when it only puts things on points; any other is left out whole, and named. Pictures come in when they are packed in the file; an OpenEXR one keeps no alpha and nothing below zero. Keys on a node's value stay behind. Closed strands come in open, and a view's display gamma, a light's temperature and a panel's spread are not read.
- `scene.file.import-export` (P1, partial): Import and export. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.material.manage` (P1, partial): Materials. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.mesh.attributes` (P1, partial): Named values on a mesh's vertices that materials read. They come from imports and node groups; no command or brush paints them, and glTF, FBX, OBJ and USD files neither bring nor take vertex colours. The material viewport does not show them.
- `scene.mesh.edit` (P1, partial): Mesh editing: select modes, extrude, inset, bevel, loop cut and the other Edit Mode tools. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.mesh.own-normals` (P1, partial): Corners that have normals of their own, as a file gives them. They come in from .blend files only, not from glTF, FBX, OBJ or USD. An edit of the faces drops them, and no command sets them.
- `scene.mesh.uv-sets` (P1, partial): More than one layout of texture coordinates on a mesh. They come in from .blend files only, when a material reads them, and an Attribute node with their name reads them. No command makes, edits or renames one, and glTF, FBX, OBJ and USD files take the mesh's own layout alone. An edit of the faces drops them. The material viewport does not show them.
- `scene.mode.switch` (P1, partial): Object, Edit, Pose, Sculpt and Weight Paint modes. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.modifier.stack` (P1, partial): Modifier stack. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.nodes.geometry` (P1, partial): Geometry node groups. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.object.add` (P1, partial): Add meshes, curves, lights, cameras and empties. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.object.transform` (P1, partial): Object transforms, parenting, origins and visibility. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.particles.hair` (P1, partial): Particle systems and grooming. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.physics.simulation` (P1, partial): Rigid bodies, cloth, soft bodies, fields and constraints. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.render.lights-world` (P1, partial): Lights, cameras, world and render settings. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.render.node-materials` (P1, partial): Shader nodes drawn at each point of a fast camera render. One representative surface stands for mixed shaders. A sheet is lit through as if it had no thickness, and a metal mixed into it keeps that light out. Subsurface, coat and sheen show in path-traced renders only, and a fibre has one highlight. The material viewport uses the material's own fields.
- `scene.render.traced-materials` (P1, partial): Layered materials in path-traced renders: light under a surface, thin sheets, coats, fibres, and surfaces that give light. Light under a surface leaves through the same object only and takes no notice of what stands inside. Light focused through glass keeps its specks unless the render is denoised, and is softened when it is. Strands that give light are not looked for, strands in many places turn their light by the first, and they stand still while the shutter is open. Pictures on a surface are not blurred with distance.
- `scene.rigging.armature` (P1, partial): Bones, poses, vertex groups, shape keys and constraints. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.sculpt.paint` (P1, partial): Sculpting, multiresolution and weight painting. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.uv.editing` (P1, partial): UV projections and UV editing. The engine has these commands; no case yet shows the area working end to end in the editor and surviving save and reopen.
- `scene.view.viewport` (P1, partial): Viewport shading, views and overlays. The engine has these commands; the navigation a person does is `scene.editor.navigation` (below); no case yet shows shading and overlays working end to end in the editor and surviving save and reopen.
- `scene.editor.basics` (P1, partial): The viewport's basics by hand. The label drag's live preview covers object transforms only; edit mode draws selected vertices, edges and faces in one colour.
- `scene.editor.modal-transform` (P0, partial): Modal G, R and S. No units or arithmetic in a typed value; no trackball (R R), automatic constraint (middle button) or G G slide; the side panel shows the values only after the confirm; the pointer stops at the screen's edge.
- `scene.editor.modal-operators` (P0, partial): E, I, Ctrl/Cmd+B, Ctrl/Cmd+R as modals; X, M, P menus. Inset is per face, with no Outset, Boundary or Individual; no bevel profile; no loop cut smoothness; the Merge and Separate menus have one row each; object mode's X deletes without asking.
- `scene.editor.adjust-last` (P0, partial): Adjust Last Operation. Only the adjustable commands of `operation.rs`; a field applies on Enter, not while dragged.
- `scene.editor.navigation` (P0, partial): Navigation. No walk or fly, local view, roll, zoom to the pointer; a trackpad is told from a mouse by its events alone and no real trackpad has been tried; a document opens with the engine's view and nothing selected.
- `scene.editor.transform-tools` (P0, partial): The 3D cursor, gizmos, pivot, orientation, snapping. No Cursor or Transform tool, no Scale Cage; snapping moves only and has no grid, edge-centre or perpendicular targets.
- `scene.editor.interface` (P0, partial): The viewport header, menus by mode, Shift+A, right-click menus, F3, Z's pie, T and N. No Shift+A in edit mode; only Z is a pie; the outliner has no collections; Ctrl+P is Control+P on a Mac only.
- `scene.editor.selection` (P0, partial): Selecting by hand. The edit-mode selection is a set of vertices (rings and face loops select the band); no active element; no Select Similar, Random or Mirror.
- `scene.editor.fields-animation` (P0, partial): Number fields and animation basics. Auto-keying keys object transforms only; the timeline's own fields are the frame's; no reverse play.

## Differences on working features

- `scene.animation.nla-groups`: Editing children inside a meta requires ungrouping it first.
- `scene.camera.sensor-fit`: Square pixels only. Exchange formats preserve the fitted frame at matching output aspect, not the editable fit policy or original sensor identity; FBX import retains its existing focal-length limits. Orthographic apertures are written in native USD units (tenths of a scene unit, as the USD specification defines them).
- `scene.mesh.smooth-by-angle`: The angle is a mesh setting rather than a Smooth by Angle modifier or marked sharp edges; no Keep Sharp Edges option; the sharp edges of a .blend file come in as normals of the corners (scene.mesh.own-normals), those of other files do not.
- `scene.nodes.agent`: Compositing groups are made in the editor; an agent changes the nodes of one there is. Linking into the nodes a new group starts with takes a second call, with the ids the first answers.
- `scene.nodes.spline-types`: NURBS to Bezier requires cubic Bezier knots from a prior Bezier or Catmull-Rom conversion and equal positive weights; other NURBS must be resampled to Poly first. NURBS order is limited to 16, weights to 100000000, and new spline coordinates, radius and tilt to magnitude 1000000000000. No custom knot vectors or object-curve type changes.
- `scene.particles.boids`: Average airborne Goal/Avoid/Separate/Flock only; at-rest births, current target snapshots, bounded neighborhoods and deterministic turns (no seed-dependent turn state); no ground, scene forces, collisions, volume emission or cross-system flocking.
- `scene.physics.agent`: The shapes a bake gives cloth and soft bodies are read as a list of shape keys, not vertex by vertex; an agent replaces them by baking again and cannot take them away. Rigid bodies and cloth do not push each other: cloth stops at collision objects, a keyed body among them.
- `scene.physics.effector-weights`: Cloth and soft bodies only, for the five existing field kinds; weight-transfer identities match the reference values while the existing solvers retain their trajectory and flow limitations. No particle, hair, rigid-world, fluid, collection-filter or unsupported-field weights.
- `scene.physics.motors`: Motor targets are static settings; animated target velocities and maximum impulses are not exposed.
- `scene.render.ambient-occlusion`: Screen-space estimate from the depth picture; the automatic distance (6 % of the scene's diagonal, 0.05 to 2 m) is the default, so existing renders keep their look; no fixed default distance. No bent normals or bounce approximation; path-traced renders ignore these settings.
- `scene.render.camera-blur`: What the camera's own move blurs reaches 0.7% of the picture's width to each side. The shadow, reflection and light of a moving object stay sharp, and so does what shows through mostly clear glass; what an object uncovers, and what is hidden of an object as it comes out, look as they do beside it. A pixel on the edge of a still or see-through object keeps its share of a moving one. A turn is followed through three moments: more than half a turn in one shutter needs a path-traced render.
- `scene.render.color-management`: Standard is the default. AgX is formed for Rec. 709 displays, by formula rather than a table; deep blues and reds are up to 3.5 % of the encoded range from the reference table. Under AgX the contrast looks grade the light; Punchy and Greyscale, and every look of the other views, grade the display picture. Filmic, False Color, ACES, display gamma, white balance and curves are unavailable. Only the rendered viewport and final renders are colour managed, not the material view.
- `scene.render.drawn-look`: Shader to RGB takes the light of lamps and of the world, which nothing keeps off; light from other surfaces is not in it. A path-traced outline of a shell turned inside out keeps the light off what it holds unless the shell casts no shadow. What is there of a surface does not follow the light on it. The material viewport uses the material's own fields.
- `scene.render.finite-lights`: The width of a sun softens its shadows but not its highlights, and the viewport shows it sharp. The specular lobe approximates the projected emitter. Camera shadows project the rectangular emitter with a first-order approximation and limit filter reach to 16–64 map texels according to face resolution.
- `scene.render.light-shapes`: Fast renders and the material view draw a rectangle's height but not an ellipse, a facing disc or the softness of a cone. A light's colour temperature and the spread of a panel are not kept from a .blend file.
- `scene.render.unseen`: Fast renders and the viewport show the object to everything. The editor has no control for it; an agent and a .blend file set it.
- `scene.render.sky-nodes`: The nodes are worked out for 1024 directions around, so finer detail is lost and there is no sun disc; environment images inside the group are left out.
- `scene.render.trace-shared`: Objects with modifiers that are on, shape keys or cloth have their own copy, as have those that move while the shutter is open. Instances of a node group are kept as places where it is the last modifier. The viewport draws them as one mesh.
- `scene.review.comments`: A thread is on objects or on the scene, not on a point in space (KitCommon's anchor point is two-dimensional): a press on empty space puts a new comment on the whole scene.
- `scene.sculpt.multires-recovery`: Complete manifold quad subdivisions with an identifying corner or extraordinary vertex per component only; up to six levels, 100000 base faces and 250000 highest-level faces. Nonlinear UV detail, groups, shape keys, masks, face sets, hiding, seams and pins are refused. Intermediate recovered surfaces are not guaranteed to match the reference levels.
- `scene.text.fonts`: One face per script, regular weight. No emoji and no Arabic, Hebrew, Indic or Thai letters: `scene_check` names what is missing.
- `scene.uv.agent`: Cylinder, sphere and planar projections and editing single UVs are the editor's.
- `scene.uv.live-unwrap`: UV selection remains synchronized with the mesh. Live unwrap is the UV Editor option; automatic seam or mesh-edit unwrapping in the 3D viewport is not implemented.
- `scene.uv.minimum-stretch`: Importance weights and optional flips are not exposed. Nondegenerate orientable charts are required; a noninjective pinned initialization is rejected. At most 128 islands and 20000 chart vertices per operation.
- `scene.viewport.rendered`: CPU previews use at most 512 pixels per side and 256 samples; motion blur and compositing are final-render features.

## Interaction

What still differs in the first steps (`web/tests/first-ten-minutes.mjs` runs the thirty things
a person new to the editor does first):

- Object mode's X deletes at once, without asking (`web/tests/delete-focus.mjs` asserts the deletion).
- G, R and S pick the Move, Rotate and Scale tools while their transform runs; the tool from before comes back when it ends. A press right after the key, before anything moved, is the tool's own drag, and that tool stays picked.
- The main keyboard's `.` opens the pivot menu; framing the selection is keypad `.` (or the View menu).
- Ctrl+P is Control+P on a Mac only; Cmd+P and other systems' Ctrl+P are Kition's.
- A tap of Space plays (under 250 ms); holding it is the frame's hand tool.
- No collections (M), no linked duplicates (Alt+D), one object in edit mode at a time, no R R trackball, no walk or fly, no local view.
- The inset is per face; no Outset, Boundary or Individual; bevel has no profile; loop cut has no smoothness (the headers read "Cuts: n" and "Offset: … m, Segments: n").
- A modal's typed value takes digits, the point, minus, slash, Backspace and Tab only; units and arithmetic work in the number fields, not in G, R, S, E or I.
- The side panel shows a transform's values once it is confirmed, not while it moves.
- The moving object keeps its orange outline; the active outline is #FFAA40; selected vertices, edges and faces are one orange (#F15800), with no colour of their own per element and no see-through selection.
- A document opens with nothing selected and the engine's own view.
- In a browser window (the development host), keys the browser keeps for itself (Cmd+W, Cmd+T, Cmd+Q; Ctrl+Tab in some browsers) may never reach the editor; each has another route (the header's mode drop-down for Ctrl+Tab, the menus for the rest). Cmd+P is not taken by the editor and prints the page there.

## Catalogue

The catalogue has 64 features: 35 `has`, 29 not yet.
