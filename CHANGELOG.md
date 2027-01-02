# Changelog

Changes to Kition Scene, newest first. A version is the `version` in `kit.json`.

## Unreleased

## 0.2.2027010117

- Changes since 0.2.2027010100.

## 0.2.2027010100

- A glTF object or joint can stay in place while it grows or turns, then jump at its key. Reading
  and writing a clip now keeps the steps of each transform separate, even when a mesh changes shape.
- Pictures of blossom on trees, grass on a hill and other things that a node group puts in many places need
  a small part of the time and memory: a mesh is kept once with the places it stands in. Each instance has
  its own material and named values there. The editor's viewport shows as many of them as it can draw.
- Reading a scene with many instances no longer makes one mesh of them to tell how large it is, and
  joining many parts takes a time that grows with their number. An agent that brought such a scene in waited
  until the command was given up.
- A picture drawn by the GPU keeps such a mesh once too, and draws the places that follow one another at once:
  one of half a million blossoms takes seconds, where it took minutes and more memory than many machines have.
- Objects that share a mesh are brought in, checked and drawn with one mesh. Each had a copy of its own made,
  measured and written, and an import could take half a minute.
- A view transform for renders that are data or are formed elsewhere: Raw (`view: raw` in `render.set`) shows
  the numbers of the light as they are. A .blend file made with it, or with Khronos PBR Neutral, keeps it.
- Hair is hair in path-traced renders: the new Principled Hair BSDF scatters light along and around each strand,
  by colour, melanin or absorption, and Hair Info tells how far along its strand a point is, how long and
  how thick it is, and a number of its own. Fast renders draw such strands as ribbons.
- A sun can have the width it has in the sky (`angle` in `light.add` and `light.set`, Angle in the side panel):
  its shadows are sharp near what casts them and softer farther away, in fast and path-traced renders, and it
  shows in mirrors as a disc.
- Light that falls on the far side of a leaf, a petal or a sheet of paper with a Translucent BSDF comes
  through in fast renders. They lit it from the front, as paint.
- Two shader nodes: Brick Texture, and Light Path, which tells the camera's rays from those that light the scene.
  Image Texture can lay a picture on an object from all six sides (`box`, with a Blend) and read one of
  everything around it (`equirectangular`).
- An object can have a colour of its own (`color` in `object.set`), which the Object Info node of a
  material reads, so that one material dresses many objects differently.
- A surface that is see-through and gives light, as a glow does, adds its light to what is behind it in
  path-traced renders. It was lost where nothing of the surface was there.
- Path-traced renders of large scenes take down to half the time.
- Opening a .blend file also brings in instances from node groups on points, strands of hair with their
  material, the depth of field of cameras, the width of suns, the colours of objects, brick textures, box and
  environment projections, and Light Path. Objects that share a mesh share it here too.
- A change that writes a value straight to the document is refused when the value is outside its limits, as the
  commands refuse it, for more settings: the `height`, `angle` and `spotBlend` of lights, the world's `surface`,
  the render's `filterScale`, the segments and curve handles of bones, and the children, clumps, roughness and
  strand shape of hair.
- Mirror keeps isolated vertices, pins, weights, sculpt masks and material attributes with their copies
  when it joins the seam. Applying it reflects shape key offsets and custom corner normals along each
  chosen axis. Previously a shape key could disappear or move the reflected side the wrong way.

## 0.2.2026123007

- The render dialog's fast renders are drawn by the GPU where the browser has WebGPU, in a fraction of a
  second instead of many: scenes lit by lamps, with or without ambient occlusion. The picture is the same.
  Other scenes are rendered as before, and so may be the first render of new materials, while the browser gets
  ready for them.
- Pictures and movies that agents and the command line export are drawn by the machine's GPU: pictures of
  larger scenes in a fraction of the time, movies up to ten times as fast. Scenes that the GPU cannot draw the
  same way, small ones, and machines without one are rendered as before. The first picture of new materials
  can take some seconds more.
- Export MP4 in the render dialog draws its frames with the GPU too, shows how many are drawn, and can be
  cancelled. The editor goes on working meanwhile; it stood still until the movie was done.
- Path-traced renders show light under a surface (skin, wax, marble), thin sheets lit from behind,
  coats and fibres of a material's shader nodes. They showed as plain paint.
- Three shader nodes: Subsurface Scattering, Translucent BSDF and Sheen BSDF.
- Fast renders of a ground that reaches from under the camera to the horizon are exact far away, where
  places on it were a little off from one pixel to the next.
- A material whose nodes leave parts of it out by a normal map shows what is behind it there in fast
  renders. The background showed instead.
- Fast renders colour the light that comes back from a stretched or bent surface by the same True Normal that
  the surface itself shows, and a clipped material whose cutoff is 0 has holes where its nodes leave
  everything out. They were black.
- The light that comes back to an upright wall from what is close to it is as smooth in fast renders as on
  other surfaces. It had a fine noise.
- A fast render larger than the memory of a browser tab is refused with a message; it stopped the engine.
- Surfaces that give light light the scene around them without specks, however small they are, and
  path-traced renders have less noise at the same number of samples.
- Opening a .blend file brings in the nodes of its materials, with the node groups inside them, the
  materials of curves and text, and the shape keys of meshes with their values. Node materials came
  in as one colour.
- Meshes keep named values on their vertices (colours, vectors and numbers) through edits, modifiers
  and saving. A material reads them with the new Attribute node, and node groups can store them. They
  come in from .blend files, so a mesh coloured by its vertices is no longer white.
- Bump has a Filter Width: a path-traced render reads the slope a tenth of a pixel to the side
  instead of a fixed millimetre, so wood grain and other fine bumps glint as they should.
- The Noise, Wave and Voronoi textures have their spots and cells where other makers of these textures
  have them, so a .blend file's grain, stains and scales are where they were when it was saved. Scenes
  that already have these textures keep their pattern, which is the `classic` one of the nodes' new Pattern
  setting.
- Smooth surfaces keep their shading beside large faces: each face counts by its angle at a corner, not by
  its size. A narrow bevel next to a long side looked flat.
- Path-traced renders give a material's own fields the exact reflection at a slant that shader nodes have.
  It was a quarter too weak around 60 degrees.
- Rough glass passes all the light on in path-traced renders; frosted glass came out half as bright.
- A lamp mirrored in a polished or lacquered surface is as bright as it is. It was dimmed.
- Denoised path-traced renders have no specks from light that reaches a matt surface through glass or
  off a mirror: such light is softened a little instead.
- Path-traced renders follow the render's pixel filter (`filterScale`), as fast ones do.
- AgX keeps the hue of bright saturated colours and leaves no channel of a deep colour clipped at zero.
- Opening a .blend file brings in whole scenes: the objects of a collection where an empty stands for
  it, hair, the nodes of the world, Targa pictures, the normals and sharp edges of meshes, the other
  materials of a thickness inside and on its rim, the shape of lights, and what an object is hidden
  from. Objects kept for something else to use are hidden, where they stood in the picture.
- Opening a .blend file in an empty scene also takes its frame range, its frame rate and the frame it
  was saved at, so what moves stands where it was left. It stood at its first key.
- Lights have more shapes in path-traced renders. An area light has its own `height` and can be `round`;
  a spot has the softness of its edge (`spotBlend`); a point or spot light with `softFalloff` lights
  what is close to it without a harsh edge.
- An object can be hidden from the camera, from matt or glossy surfaces, or from what is behind glass
  in path-traced renders: `unseenBy` in `object.set` and `object.shadow`.
- A shader group can give the world its light from each direction: `surface` in `world.set`.
- Path-traced renders of a mesh that stands in many places keep it once, so a forest fits in memory, and
  scenes with many lights look at the ones that matter to each place.
- Light low over a bumped surface fades instead of ending in a hard line, in path-traced renders.
- Coarse meshes with smooth normals look round in path-traced renders: the light ends in a soft edge
  instead of steps along the triangles, and a shiny side seen at a low angle is no longer dark.
- Meshes can have normals of their own at their corners, kept through moves, joins and saving.
- Solidify can leave out its outer or inner surface (`outer`, `inner`).
- Three shader nodes for drawn looks: Shader to RGB makes a colour of the light on a surface, Vector
  Transform turns directions, places and normals between the world, the object and the camera, and Camera
  Data tells how far a point is. Fast and path-traced renders have them, and .blend files bring them in.
- Fast renders of scenes with many shader nodes take much less time: values that are the same everywhere
  are worked out once, a side of a mix that is not there is left alone, and what is hidden is not shaded. Path-traced renders no longer look for light on surfaces that only give it.
- Light falls through the holes that a material's nodes leave in fast renders.
- A light can shine without shadows: `castsShadow` in `object.set` and `object.shadow` for a light.
- Subdivided meshes and shells keep the named values and the weights of their vertices. They lost them,
  so colours read from them went black.
- A mesh keeps more than one layout of texture coordinates, and the Attribute node reads one by its name.
- OpenEXR pictures come in, as world images (`world.setImage`) and with .blend files. A scene keeps them
  as HDR pictures, which now take less room.
- Image Texture has a smooth `cubic` interpolation. A colour image that is partly transparent gives as
  much of its colour as is there, unless its Alpha is read.
- Math's Ping-Pong starts from zero as it should; it was half a turn off.
- Four more looks (very high, medium high, medium low and very low contrast), and under AgX the contrast
  looks grade the light instead of the display picture.

## 0.2.2026122913

- Changes since 0.2.2026122821.

## 0.2.2026122821

- USD imports keep objects nested under cameras, lights and meshes. A camera on a moving arm follows the turn between keys, its own motion leaves siblings in place, and objects that reset the transform stack no longer follow the parent. A default camera in a file measured in metres no longer prevents the whole rig from opening.
- OBJ export keeps unpainted faces and wires from taking the preceding object's material. Objects and materials keep distinct names even when spaces or number signs become underscores.
- FBX exports keep a child attached when its parent was created later. Moving ancestors now carry their children, and animated children play in the same space as their still pose, including in a selection.
- FBX exports keep loose edges on their own and beside faces, including the outlines of unfilled curves. Reading a line without UVs or normals no longer discards the texture coordinates or shading of neighbouring faces.
- FBX export says that an animation of more than 100,000 frames cannot be written. It was left out silently.
- FBX and USD exports move objects that only follow another by a constraint, and FBX the bones too. They stood still.
- USD export writes the motion of simulated rigid bodies, as FBX and glTF do.
- Water, clouds and the vector pass follow a fractional frame.
- FBX can save a still at frame one when the playback range is too long for the file.
- glTF keeps bone weights beyond the first four on each vertex, including when the file is opened again.
- USD and STL exports name the objects whose loose edges are left out. FBX names the objects whose edges use two-corner polygons that some readers may skip.
- Fast and path-traced renders now time motion blur from the requested frame, including fractions.
- Convert to Mesh asks you to release a curve used by Spline IK before converting it.
- Deleting a translated parent keeps its children’s location keys and strips on the same path.
- Applying Track To keeps the chosen axis on target under uneven scale. Look At and camera moves
  aim through the same parent frame. Camera moves count a Copy Location offset once.
- Extruding and insetting overlapping panels keeps their UV islands, sculpt face sets, hidden faces, seams
  and pins separate. A new inset keeps the weights, shape keys and mask of its own panel.
  A new wall takes its data from the edge that made it. Unwrapping an explicit selection of vertices that
  encloses no face now leaves the mesh alone instead of unwrapping every face.
- Bridge, Bisect and Symmetrize keep overlapping panels' UVs, seams, pins and sculpt data
  separate. A cut interpolates weights and shape offsets along the edge it splits, including
  loose edges. Bisect keeps isolated points unless their side is cleared. Symmetrize
  mirrors those points with their weights, masks and shape keys and keeps points on
  the mirror plane once. Bevelling vertices or edges keeps isolated points and their pins,
  even where two pieces overlap. A bevel now takes weights, shape keys, masks and face
  data from the corners being cut. A Bevel modifier on a weighted mesh could do nothing.
  Naming two faces in Spin, Bridge, Bevel or Dissolve Edges no longer selects
  every edge between them. Spin and Bridge take UVs from the named side of a seam.
  Spin keeps the selected edge's UVs, weights and mask, even where panels overlap.
  Shape offsets rotate with each copy. Spinning a wire no longer flips unrelated faces.
  Spin and Extrude keep adjacent walls facing the same way around corners
  and where a wire joins a panel, regardless of vertex numbering.
  Bisect keeps the cut selected and fills the opening even near an endpoint or
  far from the origin. Repeating an oblique cut preserves its cap and UVs. Fill leaves unrelated
  panels in the cutting plane alone. Repeating Symmetrize keeps each original face in the
  mirror plane once, including a cap made by Bisect. Cutting across a notch now leaves each arm
  as a separate face with its own UVs, so you can edit it on its own. When openings touch at one
  or more vertices, Fill caps each outline with the correct winding and leaves gaps and open
  paths alone. A rejected bridge leaves the mesh untouched.
- During playback, clicking the Timeline ruler or entering a frame number now stops on the chosen frame.
  The playhead could snap back or keep moving. The transport controls and arrow keys also hold their
  destination in both the editor and the viewer. A step starts at the displayed frame even if
  the next playback frame is still on its way.
- Typing a rigid body motor's target speed or maximum impulse keeps up to six decimal places.
  Small impulse limits no longer round to zero. The drag step is unchanged.
- Clicking a material's user count to give one object its own copy now keeps its sheen colour
  and roughness. The copy reuses the scene's images without loading them again. Double-clicking
  the user count or an empty swatch no longer creates an extra unused material.
- The browser checks for editor panels, selections, undo and reopening use the same editor commands
  as a person. The camera and spline checks also verify why a read-only edit was refused.
- Sliding a cut follows the UVs of its own edges, even where two islands meet at one corner.
  Merge at Center keeps each chart separate and averages the selected points' weights, masks and
  shape offsets. Both edits could copy data from another panel at the same position.
- Dissolving a loop restores the full UV outline. Dissolving edges, faces or vertices could stretch a
  texture across a single part of the old face or copy paint and pins from an overlapping panel.
- Loop Cut keeps each panel's UVs and sculpt data through a later extrusion. On a rectangular strip,
  its preview lines stay parallel and the whole cut slides from the same side, even when opposite
  edges are numbered in different directions. The preview follows a twist at the end of a strip.
  Shared corners keep identical UVs so Live Unwrap does not split the island at a cut. When the strip
  crosses a face twice, both cuts now meet at a shared vertex as shown in the preview.
- A comment that another app writes for somebody who may only comment is refused when the scene changed since the app read it. That was dropped on the way to the engine.
- Bisect and Symmetrize open their options from the viewport's Mesh menu and F3 search.
  Previously they could change the whole mesh immediately. The dialog starts on the current
  mesh in Edit Mode. Bisect uses the selection's centre by default, selects the cut and
  lets you adjust it. Changing one coordinate in Adjust Last Operation keeps the other
  coordinates of the cutting plane. You can still name a different mesh.

## 0.2.2026122801

- Meshes and pictures go on loading when the workspace stops answering for one of them: it is waited for a minute, and taken whenever it comes. Nothing else came in until the scene was opened again.
- Origin to Geometry and Apply Transform refuse an object that its constraints or a physics bake would then move, and say what to do first. The object jumped.
- A shape key of an object with modifiers goes on playing in an FBX, glTF or USD file. The keys and their animation were dropped as soon as the object had a modifier.
- An FBX file reads alike every time. Its materials and shape key curves came in in another order each time.
- In an OBJ file a material goes on to the objects after it that name none, as the format says. They came in without one.
- An import names more of what it leaves out: a picture that cannot be drawn, for its damaged pixels, its size or its kind of JPEG, the occlusion and transmission textures of a glTF material, and the extensions a glTF file uses. The Chinese editor says all of it in Chinese.
- An agent gets the file of a large movie. An export over 48 MB never ended.
- An agent can move and delete comments too, by the same rules as everybody: its own, and in a scene it may edit anybody's. It reads and writes them in the one form every kit takes, and always as itself.
- An import of a glTF, OBJ, FBX or USD file says when the edges of an object that belong to no face had another
  material than its faces, and which one they show now, in the editor and in the answer an agent gets. A glTF or OBJ
  file lost that material without a word, and an FBX or USD file called the edges faces.
- Undo or Redo back to the saved scene leaves nothing unsaved. It counted as one more change, so an agent run that
  failed also lost the undo steps of the runs before it.
- An agent can set the physics world and add a force field in one guarded run in any order. With the world first, the
  run failed and nothing was saved (#12).
- A mesh of loose edges alone casts no shadow, so it no longer spreads the shadow maps of the viewport over its place.
  One far away blurred the shadows of everything else.
- Origin to Geometry and Apply Transform refuse a small sideways shift of an animated object that stands far away in
  another direction, where it moved at other frames.
- The note that an object is outside the picture no longer offers to turn the camera when a node group, a simulation
  or flying particles bring motion without keys.
- `scene_inspect` leaves out a material color's alpha only when it is stored as exactly 1, and `material.set` takes
  the derived `users` count written as `2.0`; its refusal names the value it got.
- FBX import moves a sliding bone as far as its scaled parent says, starts a held value at its own key, and keeps an
  arm that only turns on its joint when its parent goes far. FBX export refuses frames later than its times can hold,
  and writes one zero for the timeline and the animation.
- Strong drag slows a particle to a stop. It threw particles back when it took more than all the speed in one time
  step.
- A particle that rises through a collider and falls back within one time step hits it. It died and came back at a
  later frame.
- A simulation whose rigid bodies run out of numbers, as at a frame rate close to zero, fails with a message. It gave
  bodies at an infinite distance.
- A force field that is hidden for some frames pushes again when it comes back. It stayed off for the rest of the
  simulation.
- Seeking while a simulation is computed no longer makes it out of date. It is computed again when a value that a
  driver reads changes, also one without keys, and when the target of a bone constraint moves differently.
- The collision shape of a convex hull with a very thin triangle holds its own corners. The plane of such a triangle
  could be turned, and other bodies fell in.
- A Geometry Nodes modifier is not applied while the mesh of an object it reads is missing, whatever input names the
  object. The object was read as empty.
- An agent that removes a node group or one of its inputs, or deletes a material, is refused when somebody set a value
  for it in the meantime. Applying a modifier and converting particles are refused when an object, a node group or a
  collider they read has changed.
- A value set for an input of a node group goes when the input or the group goes, also when somebody else removed it
  while a draft set the value; one set on a Group Output goes with the output. A new input or output of the same name
  started with the old value.
- A simulation inside a nested node group gets the scene time that is passed in from outside at the frame of each
  step. Every step got the time of the frame shown.
- A Geometry Nodes modifier is computed again when an object it reads through a switch, a group input or a nested
  group changes, and no longer when an object changes that only an unused socket names.
- Edges whose material has a picture are written to glTF with texture coordinates, as the format asks. When the edges
  of one glTF mesh have several materials, the import names the ones they do not show.
- A mesh with joints that a glTF node shows without a skin comes in with its corners joined, and shape keys of
  vertices a mesh does not use no longer take memory that the import limit does not count.
- A glTF camera with a very narrow or very wide angle gets a lens that a camera takes, with the sensor for it. A key
  of the lens changed the frame by up to a tenth.
- A turn of more than 90 degrees between two keys of a glTF file plays about its own axis. It went over all three axes
  and back.
- An agent's edit that names vertices of a wire is refused when somebody took an edge of it away in the meantime. Only
  a change of the vertex count or the faces was noticed.
- A shortest path starts from the clicked vertex only while the mesh has it: an edit that numbers the vertices anew,
  or one of another person, lets go of it. The next path went from another vertex.
- With live unwrap on, moving the coordinates of some faces of an island takes a pinned vertex they share along as one
  point. The move was refused, since the pin was in two places. A drag of selected vertices cannot be confirmed as one
  of faces.
- A Boolean modifier keeps the mesh's vertex groups, shape keys and mask, so an Armature modifier below it still finds
  its bones, and applying a stack with a Boolean in it keeps the texture coordinates the viewport showed. They were
  lost.
- Deleting faces in a node group takes their face sets and hidden flags along. The next edit could hide other faces.
  Subdividing and separating leave no seam where the mesh has no edge.
- Dissolving or deleting faces keeps points elsewhere in the mesh that stood alone, with their weights. They were
  removed too.
- Dissolving vertices where a loose edge meets a face keeps one edge between the ends that are left. It lost the edge
  or left it twice, depending on which vertex was dissolved first.
- Duplicating objects with an offset puts each copy that far from its original at every frame. A copy whose Child Of or
  Copy Location target was copied too went twice as far. Under a Limits or Generator modifier, a strip at part influence, a
  parent that is turned or scaled, or a driver, it went another way or jumped back at the next frame. The copy of an object that
  strips move gets a track of its own, Offset, for the move; the shared action stays as it is.
- Shift+D moves the copy's keys, strips and drivers with it. An animated copy went back onto its original at the next frame.
- `edit.duplicate` refuses an object named twice.
- Auto-keying a move beside a driven axis keys the other axes. It keyed none, and the move was gone at the next frame.
- While an armature's strip action is edited, a bone cannot take the name of a bone that another armature has keys for in that
  action. Leaving tweak mode then dropped those keys for every armature playing it.
- A scene saved with a driver over keys put aside for tweak mode can leave tweak mode: remove the driver first. Neither could go.
- Deleting the last mapping key of a driver keeps the driver.
- Deleting a parent keeps its children in place at every frame, also when the same delete takes the object that the next
  parent up was held to, and when the child is keyed or stands sheared under it.
- In the graph editor a key dropped on another key's frame stays the chosen one. Delete then removed the other key. A key
  dragged straight up keeps its frame, wherever on the key the pointer took it.
- A key moved right beside another one late in the timeline stays behind it. The two were stored out of order.
- A Limits modifier holds its bound exactly for large values too. A curve or a driver whose modifiers run out of numbers leaves the
  property as it was, and the driver shows an error.
- A strip a little short of a whole repeat ends on its own last pose late in the timeline, and shows the next repeat from its
  first moment on.
- `animation.setKey` with a key as inspect read it changes nothing. It gave the other axes keys they did not have,
  which made a repeating curve longer, and set one interpolation on all of them.
- A camera shake leaves the camera's motion beside it as it was, keeps what a trimmed strip does not play of its action, and ends with
  the strip. At a frame that shows no key of the strip being edited it is refused; it wrote keys nobody saw.
- A contact in a motion edit keeps what a key outside it holds, a following camera stays with its root between frames too, and
  retiming by a third keeps the steps of `floor(frame)` on the frames of the keys.
- Splitting the first or last span of a Bezier curve keeps its shape when the end point has an aligned handle beside a
  vector one. A closed curve of two points has one segment to split.
- When one person makes a curve the bevel, the taper or a text's path and another converts it to a mesh, the two merge
  into a scene that lets go of it.
- An agent's camera move, shake, placed copy, bone rename or conversion is refused when somebody changed a strip, a shared
  action, a constraint or a driver it rests on in the meantime. A bone rename reserves the keying sets it changes, not all.
- A comment placed right after New Comment goes on the object pressed, also while the panel opens.
- A key, an NLA strip, a node or a point of RGB Curves lands where the pointer lets it go, however quick the drag.
- A mesh, hair or image whose data has not come is never taken for an empty one. Joining, editing or exporting it worked on nothing, and the next save wrote that. Such a command is refused before it changes anything, naming the object and what to do, a picture only for the frames that show it, and `scene_check` reports `scene.missingAsset`.
- A save waits until the workspace has kept all the meshes and pictures the scene names, and fails with the reason when it refuses one; a scene opened from a sent copy carries them itself and waits for nothing. It answered success, and the meshes were gone the next time.
- A `.gltf` picked in the editor imports with the `.bin` and pictures beside it, up to 256 files and 512 MB. It was refused.
- Triangle strips, triangle fans, line strips and line loops of a glTF file are imported; they were dropped without a word. Nodes that show one mesh share it, so a large file takes less memory. A file whose meshes would take more than 16 GB (3.5 GB in the editor) is refused with the size.
- When another program saves the open file, the scene takes all of it, with meshes and pictures it was missing, and shows no unsaved changes nobody made.
- An FBX or USD export of the selection holds the selection only. The parents it hangs on went out with their meshes and materials, hidden ones too.
- Apply Transform refuses a location, rotation or scale that keys, strips or a driver would play over once it is in the mesh, naming it. The mesh took the shown frame's values, and the animation then applied them a second time.
- A small damaged USD file cannot use up the editor's memory.
- The camera's switch for depth of field no longer says that it is for path tracing: fast renders blur what is out of focus too.
- The commands that read a file tell an agent that `path` is the file's path in the workspace. They said it starts at the
  scene's folder, which found nothing for a scene in a folder of its own.
- glTF files with compressed geometry (`KHR_draco_mesh_compression`) and WebP pictures (`EXT_texture_webp`) come in. The
  first were refused as damaged, and the pictures were left out. A file that needs another extension for its
  geometry, or one Scene does not know, is refused by the extension's name.
- Origin to Geometry refuses an object whose animation would play from the new origin and put it elsewhere, naming
  what is animated. The mesh moved back for a new location that the keys then wrote over, and the object jumped.
- In an FBX file every shape key and every bone plays its own animation when several objects name theirs alike. All
  keys of one name went to the first object that had one, and of two characters one moved for both. A bone hangs on
  its own parent when two bones of a skeleton have one name.
- A place or a bend that an FBX animation holds from its first key to its last is kept when the still file has
  another. The object stood, and the bone bent, as in the still file.
- A mesh with a skeleton that has an animation of its own plays it from where it stands, in an FBX file Scene writes and
  in one it reads, also between its own keys. It jumped away from its skeleton.
- An import says which pictures it left out and why, in the editor and in the answer an agent gets: a damaged one, one
  over 64 MB or in a format Scene does not read, and one the file only names. The model came in without them and
  nothing said so. A `.gltf` that shows only WebP pictures beside it comes in with them in the editor.
- An import of a glTF, FBX, OBJ or USD file says which objects had faces of several materials and show one, how many
  points of a glTF file were left out, which extensions a glTF file requires that Scene comes in without, and which
  objects of a very large FBX file came in without their animation. All went without a word.
- A save fails with the reason when the workspace has not answered for half a minute (longer for a large picture), and
  can be run again. It waited for ever.
- In a scene edited with others, a step of the program that hosts Scene runs in the form the kit's tools list. The
  leases dropped that form, and the step was read and answered as the editor's own.
- A glTF perspective camera without an aspect ratio keeps its vertical field of view at the scene's render size. If the file also omits the far plane, the exported clipping range stays in order even for a distant near plane.
- Exporting a child to glTF or GLB keeps its local axes when a hidden or unselected camera or light
  becomes an empty parent node. The parent's axes and the child's local motion used to turn by 90 degrees.
- Importing glTF or GLB keeps vertices that touch at rest separate when their bones, weights or
  shape key offsets make them move differently. Shared edges stay joined when the same joint weights
  appear in a different order or only zero-weight slots differ.
- GLB and glTF keep the material on a mesh made of loose edges, such as an unfilled circle.
  For a mesh with faces, the surface still determines the imported material. A part whose edges or
  faces all collapse no longer colours the rest of the mesh or adds a warning about extra materials.
- USD export keeps joints and shape keys separate when names such as `Arm.L` and `Arm_L` become the same identifier. Two meshes on one rig can animate same-named shape keys independently.
- FBX and USD exports keep the duration of animations below one frame per second. A scene at 0.5 fps used to play twice as fast.
- An imported FBX animation can move a bone away from its parent's tail. A bone that started there stayed
  pinned to the tail even when its keys moved it.
- Renaming a bone on another armature keeps the active bone and selection of the armature being posed or edited. The guard checks the armature named in `bone.set` even during a pose.
- Moving, rotating or scaling connected siblings in armature edit mode now transforms their shared joint once. It used to move once per selected child when the parent was unselected.
- Deleting a bone removes its paths from custom keying sets and its stashed pose keys during an NLA tweak. A keying set could block deletion.
- Renaming a bone keeps constraints, driver variables and keying sets attached to it. IK poles, weighted Armature targets and the pose keys set aside while tweaking an NLA strip follow the new name too. Bones with the same name on other armatures stay separate.
- Jump to Next Keyframe and Jump to Previous Keyframe move past fractional keys that round
  to the current frame. The playhead could get stuck on that frame.
- Drivers keep reading the same shape key after a rename, even if another key takes its old name.
- The graph editor keeps the selected subframe when clicking a key or dragging its value. Moving, deleting or changing the interpolation of closely spaced keys could edit a neighbour instead.
- Two objects sharing an action can no longer overwrite each other's edits in NLA tweak mode. Finish tweaking that action on one object before opening it on the other.
  Deleting the object or joining it into another mesh also waits for the edit to finish so the other strips keep the new keys.
- F-curve modifiers now affect drivers without keyframes. For example, adding a Limits
  modifier to a driven location caps both the object's movement and the driver readout.
- Scaled NLA strips restart on the first frame of each repeat and hold the final pose at the end. A fractional scale could swap the two poses.
  In tweak mode, deleting or replacing the displayed endpoint key on a long scaled strip now finds the key in either direction.
- New Action and Assign Action keep the F-curve modifiers with the keys. An object given the action used to lose motion such as repeating cycles.
- Adding a driver while tweaking an NLA strip respects the object's own keyframes.
  A driver could take their place and prevent the object from leaving tweak mode.
  Finish tweaking before adding or removing a driver on a channel of the strip's action.
  Otherwise another strip using that action could lose a curve or regain one just cleared.
- Duplicate a Geometry Nodes modifier with the guide picked on it and the copy now reads the new guide. Shared node group defaults stay unchanged.
- Duplicating a parent and child together now attaches the child copy to the parent copy.
  Moving the original parent used to move both children. A copied mesh also follows the pose
  of its copied armature. Object and bone constraints follow the copied targets, including
  IK goals and poles. Boolean, Shrinkwrap and Lattice modifiers and driver variables also
  follow the copies. A camera focuses on the copy of its depth of field target.
  Rigid body joints, particle instances, colliders and boid targets follow their copies too.
  A curve uses the copied bevel and taper objects, and text follows the copied path.
  A copied rig keeps its custom bone shapes when the original controls are deleted.
  Targets outside the selection stay connected. Duplicating an object
  while tweaking an NLA strip keeps the copy playing the action without starting a second
  edit that could overwrite the first.
- `edit.duplicate` keeps the requested offset throughout a keyed move. The copy used to jump back onto
  the original when the frame changed or the scene reopened.
- When several levels of a parent chain are deleted together, the remaining children stay
  in place and keep following the nearest surviving ancestor.
- Extruding a curve carries the end point's radius, tilt and NURBS weight along the new segment.
  Extending a narrow bevel used to flare it back out to full width.
- Subdivide on a curve with several splines splits the selected segments on each. Adding a point on the first spline could move the cut to a different segment on the next spline or skip it.
  Splitting a Bezier segment also keeps its shape and the curves on either side when the handles update.
- Convert to Mesh keeps a curve's bevel and taper and the layout of text along a path even when the same operation converts the profile, taper or path first.
  Converting the input alone clears its link on the remaining curves and text so their
  settings can be edited again. A guarded conversion checks the affected objects too.
- The Lattice modifier keeps fine mesh details far outside the cage and no longer exaggerates the displacement of its outer layers.
- X mirror in Weight Paint no longer changes a different vertex at the same spot on the mirror plane.
- Copy Location, Floor and Transformation mapped to location keep a rotated child's shape
  at partial influence when its parent is scaled unevenly.
- `scene_check` no longer suggests deleting materials used by Geometry Nodes. Applying the suggested
  cleanup could strip the material from faces painted by a Set Material node.
- Removing a Geometry Nodes input or its group clears its values on nested Group nodes and modifiers. Removing a repeat or simulation item clears both ends of the zone. Reusing a name used to bring back old values.
- Deleting an object or material clears Geometry Nodes inputs that refer to it, including custom names on nested groups and modifiers. Numeric inputs called Object or Material keep their values, even when a draft merges after deletion.
- Geometry Nodes refreshes when a guide read by Object Info through Group Input moves, including guides picked on a modifier or a nested Group node. The previous mesh could stay on screen.
- Geometry Nodes simulations keep their last whole step between frames. A Scene Time signal switching Skip on at frame 3.5 could undo the step at frame 3 until frame 4.
- Connect Rigid Bodies rejects a joint from a body to itself before adding any constraints. A chain can still close a loop through other bodies.
- Enabling Collision on cloth no longer launches it away from its own starting shape. Other cloth still collides with the sheet, and Self Collision still uses its moving surface.
- A falling rigid body now lands on a convex stand with a shallow bevel. Some high-sided stands
  developed inward-facing triangles that let the body pass through the top.
- Changing the timeline frame rate restarts the physics bake. Bake Physics to Keyframes could
  otherwise write motion calculated at the old frame rate. Bakes also follow motion pushed
  down to NLA strips and refresh when the keys or actions on a parent or driver input change.
  A field also follows an animated constraint target. A wind parented to a pivot that copied
  another object's rotation used to keep blowing in its first direction.
  Rigid bodies now follow frame rates below 1 fps, too. At 0.5 fps each step lasts two seconds.
- Point and area lights cast continuous shadows across cube-map seams in the material viewport
  and camera preview.
- Particle statistics and renders at a fractional frame now sample emitters and boids at that frame. They used the whole frame at the playhead, which could make live particles disappear.
  Sampling between frames keeps each completed step. Particles under drag could speed up or hit a collider early.
- Object particles keep wire meshes in OBJ and glTF exports and in mesh conversion, and keep the source mesh's smooth shading and angle.
  Converting object particles checks for edits to the source geometry and its material assignment since the scene was read.
  This includes changes to the Boolean operands, Shrinkwrap targets, lattices and rigs used by the source's enabled modifiers.
- Converting hair to a mesh uses the selected system's bake. A second system could lose its pose
  or take the first system's pose instead.
- Changing only a camera's clipping start now checks its existing end distance. The camera could accept a start beyond the end and draw farther than its settings showed.
- Origin to Geometry and Apply Transform also check transform keys put aside while tweaking an NLA strip. A mesh could jump when leaving tweak mode brought its keys back.
- Applying just scale or rotation far from the origin no longer shifts the mesh.
  Applying unit scale leaves the saved file unchanged.
- Applying a modifier below a failed Boolean now reports the failed cut and keeps the mesh and modifiers intact. It used to discard the Boolean.
- Stretching animation with `frame.range` keeps scripted steps such as `floor(frame)` on their intended frames, including the start frame.
- Planting a contact on a keyed control keeps its held position before and after the contact.
  A foot with a single location key could shift for the rest of the shot.
- A camera following the root during a motion blend keeps its distance after the last camera key.
  It used to jump ahead by following the source take at full strength.
- Camera moves keep their world path and aim under an animated parent. Following the parent could apply its motion twice, and a push could turn away from the target as the parent rotated.
- Camera shake now starts at the requested frame. A first shake could move the camera throughout the preceding shot, and a brief hit between frames could disappear over existing keys. In NLA tweak mode, moving, slowing or reversing the strip no longer puts shake keys outside the shot or leaves older keys interrupting the shake.
- Duplicate in Edit Mode keeps selected edges even when no face is copied. An unfilled
  circle now duplicates as a connected ring instead of isolated points.
- Dissolve Vertices keeps a wire connected when you remove a bend. Previously it deleted
  both edges at the bend, leaving a gap or removing the whole wire.
- Merge at Center leaves the merged vertex selected even when the last face or edge disappears.
  Loose points outside the selection stay in place. Losing them could make the next move shift a different corner.
- Flipping or recalculating normals keeps each face's texture coordinates, seams, pins and sculpt data
  on its own surface, even where another surface occupies the same space.
- Extruding a vertex, edge or face copies its vertex weights, shape key offsets and sculpt mask even when it moves closer to another vertex.
- Deleting an overlapping face or vertex keeps the surviving surface's own UVs, seams, pins, weights, shape keys, sculpt mask and face sets.
- Subdivide keeps overlapping faces' texture coordinates, seams, pins and sculpt face sets separate.
  New vertices blend the weights, shape key offsets and sculpt masks of their own edge or face.
- Ctrl/Cmd-click no longer extends a shortest path from the wrong vertex or face after a mesh edit,
  Undo or Redo changes the number of vertices or faces.
- Separating faces, marking seams, stitching and moving UVs respect the exact faces in `elements.faces`.
  Selecting a cube's top and bottom used to include all four sides as well. An explicitly empty
  face list no longer unwraps the entire mesh.
- Writing a key from `scene_inspect` back with `animation.setKey` no longer applies an F-curve
  modifier a second time. The key carries its original value and playback applies the modifier.
- `animation.setKey` refuses a key when a driver controls any component of the property. A driver
  on Y or Z could receive a key meant for the timeline and change how the driver moved the object.
- `scene_check` names the frame where a mesh is outside the shot. It no longer suggests turning
  the camera for an animated scene, where an object can enter the shot later.
- `material.set` accepts a material straight from `scene_inspect`, including the read-only `users`
  count. The scene still counts the objects using the material.

## 0.2.2026122601

- A host's steps through the tools (`origin: "system"`) take the parameters and ids `scene_commands` lists, on a file that is open too, and answer the same ids. The kit read them as its editor's own calls and refused what the guide shows, such as `mesh.add`.
- The summary of a scene says what is in it (`6 objects, 2 materials`). It was the size of the picture.
- The specular level and tint of a material's shader nodes set how much of the world a surface reflects, in fast
  renders and in path-traced ones. They were left out, so a surface with no specular part still took on the colour
  of the sky.
- A large scene keeps its reflections in fast renders, up to 33 million triangles. Above eight million, water and
  metal showed the world alone.
- Water and metal in a landscape reflect see-through things too: mist, foam and blended leaves, over each other and
  over what stands behind them. They were missing from every reflection.
- Motion blur keeps the holes of a moving object open, and a moving floor behind what stands on it. A moving net of
  leaves closed into a sheet.
- The editor reads the font a text object's characters need and no other: 2 MB less for a scene with
  Chinese text, 4 MB less for one with Korean. A character whose font is on its way keeps its place
  empty; it showed as ?.
- The fonts for Chinese, Japanese and Korean text are not in Scene's packages, so an update of Scene does not
  download them again.

## 0.2.8

- An agent can make and change node groups, naming groups and nodes by id: `node.newGroup` with
  `world: true` and a `Density` sets how thick the air of a landscape is, a material takes a shader group,
  and a mesh a geometry group through `modifier.add`. `node.newGroup` takes its first node's `values`.
- An image node added with its image (`node.addNode` with `values: {Image}`) shows it; it showed none.
- What a node does not take is refused with the inputs it has, or the form the value takes.
- An agent can simulate rigid bodies: `physics.world.set`, `physics.rigidBody.add` and
  `physics.rigidBody.remove` take objects by id, and `physics.bakeToKeys` keys the simulated motion, so it is
  read in `animation.channels`, kept in the file and exported. It is "Bake Physics to Keyframes" in the
  editor's command search.
- Text objects have letters for Chinese, Japanese and Korean, and wrap between ideographs in a text box. A
  character no font has still shows as `?`, and `scene_check` now says so (`scene.missingGlyphs`).
- A command no longer takes longer with every mesh in the scene: a new name, a move or a key in a scene of
  twenty large meshes takes about what it takes beside small ones.
- An image on a mesh an agent writes: `mesh.setGeometry` takes `faceUvs`, one [u, v] for each corner of each
  face, and warns when new faces have none; `uv.cubeProject {ids, size}` projects from the sides of a box, the
  image repeating every `size` metres.
- A change of texture coordinates alone (a projection, an unwrap, an edited UV) shows at once in pictures
  and in the viewport; an open scene went on drawing the mesh with the coordinates it had before.
- Landscape: a smooth round surface no longer has steps in its shade, and ground seen at a slant keeps its
  light; both were taken for outlines.
- Motion blur of a moving camera shows in fast renders without the landscape too, with the picture's colours
  as they are. It was left out unless the landscape was on, and nothing said so.
- Motion blur spreads moving objects in fast renders too, over the way they slide, turn or change shape while
  the shutter is open, as path-traced renders do. An object the camera goes along with stays sharp.
- An agent simulates cloth, soft bodies, joints and force fields, not rigid bodies alone:
  `physics.cloth.add`, `physics.softBody.add`, `physics.collision.add`, `physics.field.new`,
  `physics.constraint.connect`, and `vertexGroup.assign` for the vertices that hold.
- `physics.bakeToKeys` keeps the shapes of cloth and soft bodies as keyed shape keys, which are saved, rendered
  and exported; it took rigid bodies alone.
- A rigid body on a finely divided mesh is tested against the few triangles under it, not hundreds: a pile
  of blocks on a hillside bakes several times faster, with the same motion.
- The Graph Editor's modifier commands say that values on a rotation curve are in radians.
- Undo is offered to the person only while they have a step of their own: after an agent's edit alone
  `inspect()` said `canUndo`, and Undo did nothing.
- `light.studio` answers each light by its typed `id` (`object:<n>`), which the next command takes.
- Landscape: the world's volume sets how thick the air is. Without one the air stays as it was; a thin volume
  clears the distance, a thick one hides it, and one that reads the scene's time changes as the scene plays.
- A material's shader nodes can read the scene's time: the Scene Time node, with its seconds and its frame,
  is in shader groups too. A pattern can run, pulse or drift without a key on it, in the fast camera and
  the path tracer.
- Landscape: a see-through surface stands in the air of its own distance. A sheet of mist close by took the
  haze of what lay behind it, and turned into a cloud all at once where it hid more than half.
- Landscape: haze thins with height, so peaks and towers far away keep more of their colour than the land
  at their foot.
- Landscape: a material's surface detail can be `cloud`, for clouds modelled in the scene. They keep their
  colour at any distance, cast no shadow on the land, and the sky behind them is clear.
- Landscape: the edges of meshes mix with the sky behind them; they were jagged. A river whose texture
  coordinates are in metres flows along them (U across, V up the river).
- Landscape: tall waterfalls come down in white ribbons and throw up a cloud of puffs lit by the sun; water
  that runs much further than it falls is drawn as rapids; foliage stands in clumps with a sunny and a shaded
  side; mist settles in low ground, the air close by is clear, outlines fade with distance, and a high
  camera no longer brightens the picture.
- The fast camera's reflections and bounced light reach scenes of up to 8,388,608 triangles outside the
  browser (was 524,288).
- Movies of large scenes render faster: what stands still keeps its place in the reflections' search tree
  while something else moves, a sun's shadow maps fill whole rows at a time, and shader nodes reuse their
  working memory.
- One picture of the fast camera is drawn on every core outside the browser, with the same bits as on one:
  normals, tangents, shadow maps, the reflections' search tree and the picture itself. It was one core to a
  picture, so a still or a turn of an edit took as long on any machine.
- Alpha from a material's shader nodes counts once in the fast camera. It counted twice: mist, thin water and other
  see-through surfaces came out too dark.
- Large files open faster: a package's assets are checked once instead of twice, and assets and meshes are
  read side by side.
- An object can keep light from passing or not: `object.shadow {objects, castsShadow}`, `castsShadow` in an
  agent's `object.set`, and "Cast shadows" in the object panel. An object without a shadow is still drawn,
  lit, reflected and in the shadow of others, in the fast renderer, the path tracer and the viewport.
  Stored as `castsShadow: false`; left out when it casts one.
- The kit claims KHP conformance level `agent-ready`.
- `scene_check` and `scene_inspect` list a stored value the schema does not allow as the warning
  `scene.invalid-value`, with its object, what is stored and what is expected; the file still opens
  and saves the same bytes. A tool call with an argument the tool does not have is refused.
- A `.kscene` whose content is a host's stored snapshot, not a file's content, is refused as damaged.
- A preview without a target (`file.render`) draws its four views at half the render size each, so the
  picture is about one render's size and `scale` 2 doubles it; `maxSize` is 4096 without it (was 1024).
- An MP4 export that names no `workers` renders on one a processor core, at most eight (was one), and
  makes the same movie sooner.
- The descriptions of `driver.add` and `driver.set` and the format page say that a driver's angles are in
  radians.
- `animation.insertKey` names the skinned mesh to plant by its contact region `mesh`; it was `target`.
  What the call rests on includes that mesh and its parents again, so a change of them by someone else
  is noticed.
- The agent guide teaches only commands an agent can call: the parts on drivers and shape keys are gone.

## 0.2.7

- Changes since 0.2.6.

## 0.2.6

- Comments follow kition-sdk's one permission rule by the person's role (KitCommon CM-C12): the
  comment commands run with the session's comment role (`KitSession::comment_caller`), so a
  commenter deletes and moves only their own comments and a viewer changes none.
- A comment keeps the people its text mentions (`mentions`, `kdm.CommentMentions`, KitCommon
  CM-C13): the `Comment` type declares the field; `comment.list` gives them back.
- Development host and draft names follow the SDK's KDM state: `?kdm-state=1`, a draft's `mode`
  `kdmState`.

## 0.2.5

- Changes since 0.2.4.

## 0.2.4

- Changes since 0.2.3.

## 0.2.3

- Comment navigation resolves the current anchor and cycles through open threads with a surviving location.
- The manifest declares KHP 202612. The document format is unchanged.

## 0.2.2

- The editor uses Kition SDK 0.2.2. Agents use the same commands and data types in the editor and in headless sessions.

## 0.2.0

- Version 0.2.0: Kition's vocabulary unification is an incompatible change, so every Kition
  package moves from 0.1.x to 0.2.0 together. Protocol and format versions stay 1.
- The `.kscene` file is kition-sdk's Kition document file (`kition-container`, `KitModel` M25 to
  M27): `meta.json` is written in the shared order, a file is refused as `not-a-scene`, `damaged`
  or `too-new`, and it holds no asset bytes (no `blobs/` entries; a file with one is damaged).
  A package (`save_package`) carries the assets its content names under `assets/<sha256>`; the
  conformance fixtures, the case inputs and the editor's sample are packages, made by the kit's
  own examples. Files of earlier releases are not read, and the repository keeps none.
- A mesh or groomed hair of several parts is named by its parts list, an asset whose bytes list
  the parts' references, so every reference names bytes the host keeps; a session asks for the
  list, then for its parts.
- An image's id is its asset reference (`kition-asset:<sha256>`) wherever an agent or the editor
  sees it: `details.images` lists `{asset, mime, name, size, format, materials}`, texture slots,
  the world, a Displace modifier and an Image node show the id, and `compositor.setImage`, a
  Displace modifier's `image` and `node.setValue` on an Image node take it.
- One form names bytes everywhere (`KitModel` M30): an `Image` record holds its asset reference's
  members (`asset`, `mime`, `name`, `size`) and its `format`, without a separate `hash`, and its
  tool id is its `asset`; the `mesh` and `hair` registers hold the whole buffer's asset reference
  with `chunks` beside it, `{asset, mime, size, chunks?}`; the engine's `assets` lists asset
  references (`{asset, mime, name, size?}`). Files holding the earlier forms are not read.
- Boolean modifiers stay exact over chains of cuts: six window cutters cut from a drum one by one
  each take their share (the third to sixth took nothing, or the cut failed and left the mesh as it
  was), a cutter in overlapping parts cuts as their union, operands wound inside out or with
  cavities are read as the solid they bound, and the result is welded back into n-gons. A 2D curve
  filled on both sides and extruded is one closed, outward-facing solid, holes included.
- A boolean that cannot be made says why and what to do (an open operand, too many pieces or
  triangles, a result that does not close): `modifier.add` and `modifier.set` answer it as
  `warning`, `scene_check` reports `scene.booleanError`, `modifier.apply` refuses it (it applied it
  as no change), and the Mesh Boolean node's error names the reason.
- A glTF file's animations come in as actions, one per object each animates, named after the
  animation and stashed on the object's NLA as muted tracks; the first plays and the others wait
  (they were mixed into one set of keys, the last animation of each node winning, and their names
  lost). `file.import` answers them (`actions`), `action.assign` plays another (shape key keys
  too), and a scene with no animation takes the frames of the one that plays. Bones an animation
  leaves alone hold at rest in it; each keeps its own steps and turns.
- glTF export writes each stashed action as an animation of its own, by name and over its own
  frames, beside the keys that play (`Animation`); a character's five animations go out as five.
  Linear keys go out at their own times (constant ones stepped) instead of on every frame, a
  property that holds still as two keys or none, corners alike in vertex, normal and texture
  coordinate share one vertex, and indices and joints take 16 and 8 bits where they fit: a 4.08 MB
  skinned character went out at 10.36 MB, now 4.11 MB.
- glTF import reads a smooth mesh whose seam vertices' normals differ by less than a degree as
  smooth (it read it as flat-shaded, and wrote every face corner out as a vertex of its own).
- `file.export` takes `includeChildren` to export the descendants of the objects `ids` names, and
  refuses `ids` naming only empties (it answered a file with nothing in it). `object.parent` says
  that a bone is followed with a `childOf` constraint and `targetBone`.
- While the GPU viewport shows the picture, a tool's event answers no pixel to repaint (it
  answered an area off the picture, for which a page in the middle of a render drew the whole
  software picture again).
- Backspace outside a text field is the editor's: it no longer takes a viewer's page Back in
  WebKit (and the editor with it).
- Meshes and groomed hair are attachments too: their bytes are cut into parts where the content
  says (16 to 256 KiB), each a `kition-asset:<sha256>` the host's asset store keeps, and the `mesh`
  and `hair` registers hold the parts' manifest. A change carries references only (`blobs` and
  `blobsSince` answer no bytes); an edit makes new only the parts it touched (one sculpt stroke on a
  203,401-vertex grid: 2 new parts, 294 KB to put, a 25.5 KB change, where it sent the whole 13 MB
  mesh before). The editor puts new parts in the store 8 at a time and hands the engine those it
  lacks in batches (`addAssets`). The `.kscene` file still holds the parts' bytes.
- The person's view is written to the host a second after it stops changing, when the document or
  the page goes away, and after each save (it was written after saves only).
- Comments: threads on objects or on the whole scene (`comment.list`, `comment.add`, `comment.reply`,
  `comment.edit`, `comment.resolve`, `comment.move`, `comment.delete`), the shared `CommentThread`
  and `Comment` types beside the content, one undo step each, saved with the scene; the frame's
  comments button and panel, pins over the viewport, and a thread leased by its own id.
- A `.kscene` entry the kit does not know is kept byte for byte and written back by every save (and
  a fork); an entry whose name is not safe makes the file damaged.
- Images are attachments: an `Image` record names `kition-asset:<sha256>` and its MIME type, and no
  change or blob bundle carries image bytes. The editor keeps every image in the host's asset store
  and hands the engine those it lacks (`assets`, `assetBytes`, `wantedAssets`, `addAsset`); a panel
  refuses an image where the host keeps no assets. The `.kscene` file still holds the images' bytes,
  so a headless session that opens it alone renders and exports them.
- Leases cover every write: the engine plans a command's scopes from a trial run on a fork as well
  as from its table, and refuses (with a notice) a change it cannot coordinate; a grant held since a
  press, a mode, a transform or a field is confirmed again before the edit writes, and a lost one
  cancels the edit; "cannot be reached" refusals say so and are not reported twice.
- The editor's frame follows the redesign: the top bar holds the save state, Ask Agent and More
  (Render Image is in the Render menu, F12); every row of the frame's menus has an icon and the
  rows of a menu differ (object, edit, curve, armature, pose, weight paint and sculpt modes); the
  Chinese menus name X-Ray, Overlays and the edge-loop selections in Chinese; an edit saves itself
  (not in a read-only scene). `tests/frame-ui.mjs` checks it.
- Agents export with `scene_export`: the manifest declares `agent.export`, so a model or a render
  goes straight to a workspace file instead of base64 in an answer.
- A PNG export can be path-traced (`engine: "trace"`, `traceSamples`, `denoise`), the picture
  rendered shading shows, instead of the viewport's rasteriser; `traceBounces` (8) lets light pass
  glass inside glass.
- Freestyle lines over path-traced renders (`render.set {freestyle, lineThickness, lineColor,
  creaseAngle}`, Blender's defaults: 1 px, black, 134.43°): silhouettes, borders against the
  background, an object passing in front of itself, and creases, found from the geometry through
  2 × 2 points a pixel and widened to the thickness, before compositing. A sharded render draws the
  same lines as a whole one. `object.lineArt {objects, usage}` sets an object's Line Art usage:
  `include`, `occlusionOnly` (it hides lines and gets none: skies, clouds) or `exclude`; it is
  saved, undone and carried in the replica (`lineArt`).
- The Layer Weight shader node works: its Fresnel and Facing outputs were never evaluated (it was
  in the add menu, and gave 0), so ink rims and facing ratios came out flat.
- The denoiser tells emissive surfaces apart: one that only emits had a black albedo guide like
  every other, so the filter averaged across their edges (flat, toon or sign-like materials came
  out smeared). Its guide is now its base colour plus its emission, up to white.
- The manifest's `exports` entries no longer name a command (K5); `agent.export.command` does.
- The path tracer's denoiser no longer keeps lone dark or bright speckles: a pixel far off its
  neighbourhood's median is averaged away at the finest level only, so thin shadows (under a sill,
  beside a pipe) stay sharp. Seen through glass at low samples.
- The rendered viewport sharpens: after its quick preview (512 px on the longest side), it traces
  the viewport again at full resolution, denoised, as Blender's does; any change starts over from
  the quick preview. A large viewport used to keep the enlarged preview, blocky, for good.
- The agent is a peer of its own while it edits (KitAgent A20): a cursor named Agent at the top of
  what its last change wrote, also where the host serves no presence (Kition's gateway page, the
  desktop app). `presence.agent {name, color}` names the agent whose steps follow, so several
  agents on one scene each get a cursor of their own. The cursors fade together 8 s after the last
  agent change, a person's change takes them away at once, and a host that shows the agent itself
  gets no second one.
- glTF import reads a file's separate buffers and images (`scene.gltf` with `scene.bin`, a .glb
  whose texture is `Textures/colormap.png`) from its folder when imported by `path`; URIs are
  percent-decoded, and absolute paths, `..` and URL schemes are refused. Bytes given as `base64`
  still need them embedded.

## 0.1.0

- The first public version of Kition Scene.
