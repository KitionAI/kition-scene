# World reflections in fast camera renders

Use `world.setImage` to light a scene with a panorama. On a polished metal
surface a narrow bright panel in that image gives a narrow reflection.
Increasing `roughness` with `material.set` spreads the light across the
surface and reduces the peak. Turning the world turns its reflection.
The background stays sharp. These controls work for stills, animations
and the linear camera passes that feed compositing.

The camera builds filtered versions of the linear world image on demand.
Each row contributes according to its solid angle. The horizontal filter
widens near the poles and wraps across the seam. The camera blends levels
using an angular width proportional to squared roughness. The environment
for diffuse light, the material viewport and tracing keep their own sampling.
For multiple bounces or reflections in glass, trace the shot.

## Brushed metal

Connect one Principled BSDF or Glossy BSDF to the Surface of the active
Material Output. Keep the material colour, metal and roughness settings
and their node values in sync when comparing Fast and Trace.

- On Principled, start with Metallic 1, Roughness 0.25 and Anisotropic 0.8.
  Anisotropic Rotation is a fraction of a turn. Changing it from 0 to 0.25
  swaps the long and short axes of the highlight.
- Glossy uses Anisotropy and Rotation. A negative amount swaps the axes.
  Zero on either node restores a round material response.
- Leave Tangent at zero to follow the texture's U direction. Without UVs
  it follows a circle around the object's local Z axis. Set Tangent to a
  world direction to override it. A direction perpendicular to the surface
  has no usable projection and gives a round response.

Fast camera rendering and the software material viewport read constant
direction settings from the BSDF directly connected to Surface. They spread
direct highlights according to the material and lamp shape. The base colour,
textures and roughness still come from the material. World reflections keep
their circular filter. Linked direction controls need Trace.

In a fast camera render, a brushed object seen in a mirror keeps its own
highlight direction. On a brushed mirror, the reflection of a nearby object
spreads along the grain projected into the picture. The two surfaces can
turn independently. The directional filter has the same limits on textures,
coverage and reflection width as the other local reflections below.

Trace evaluates the shader and uses different GGX slope widths along the two
axes for reflection, masking and visible-normal sampling. Their product is
preserved and the wider slope is capped at one. The multiple-scattering
estimate uses the original roughness. Glass and blends of several lobes
keep a round response.

## Nearby objects

Polished metals in fast camera renders also reflect nearby opaque surfaces.
The camera follows one reflected ray against the evaluated triangles, including
objects outside the frame. The closest covered surface replaces incoming world
light in the specular term. The reflected surface uses the scene lights, shadows,
emission, base colour and metal and roughness textures. Its own reflection sees
only the world. The primary surface keeps its depth, object and face.

This approximation fades toward the filtered world as roughness rises from
0.07 to 0.42 or metallic falls from 0.65 to 0.18. On uniform opaque metal
the local reflection also widens with squared roughness. Two tent filters
spread only the change in reflected light, before the display transform.
They stop at the receiver boundary, gaps, creases and depth jumps. Direct
highlights and markings keep their own edges. Broad reflections on a smooth
patch can share a secondary ray among camera samples in one output pixel.
For a perspective camera, a fixed four by four pattern spreads those rays
over the pixel footprint on the tangent plane. It keeps the centres of
moving highlights from following the first subpixel drawn. Grazing views
keep the original ray. The resolved depth, object and face come from the
same nearest primary sample.

The filter estimates width at a representative distance. It is capped at
16 output pixels per axis. It cannot spread a reflection whose sharp image
misses the visible metal altogether. Receivers with textures or alpha masks
keep per-sample rays. The spatial filter is omitted above 2,097,152 covered
pixels on one receiver or 16,777,216 output pixels. Blended and transmitting
surfaces and secondary normal maps are omitted. A ray can cross up to eight intersections when testing cutouts.
Above 8,388,608 evaluated triangles, or 524,288 in the browser, the camera falls
back to world reflections to bound the memory used by the acceleration structure. The material viewport
and traced renders keep their own shading paths.

The camera keeps the hierarchy of scene triangles in the mesh cache, in two
parts: the meshes that stood still since the picture before, and the rest. A
movie sorts only what moves again. A mesh stays in the first part only while its
prepared mesh and its world transform match. Materials, coverage and lighting are read afresh.
The reflection filter retains no image data from earlier frames.

## Diffuse light at contacts

Light a coloured wall beside a pale floor. In fast camera renders with
shadows and ambient occlusion, some of the light falling on the wall
returns to the floor. Use `render.set` with `aoDistance` in metres to
bound the search. Turning off `ao` or setting `aoStrength` to zero also
removes this contact light. Unoccluded pixels receive no extra light.

For uniform opaque receivers the camera traces two short rays at opposite
azimuths, sharing the triangle hierarchy with metal reflections. The first
covered surface contributes its diffuse colour under direct light and
shadows. Emission, highlights and further bounces are excluded. A fixed
sampling pattern, distance falloff and a four-pixel filter on the receiver
keep the result local. Only visible regions identified by the depth-based
occlusion pass receive light, but the hit may be outside the frame.

This estimate is omitted above 4,194,304 output pixels, above 2,097,152
affected pixels on one receiver or beyond the triangle budget. It uses no
previous frames. For light travelling farther or through glass, trace the shot.

## Edge coverage and shadows

Adjacent triangles use a common rule for assigning samples on their shared
edge, including on transparent surfaces. The same rule applies to the depth
maps seen from the lights. With a warm mesh cache each active lamp keeps
one shadow projection. Changing its intensity or colour leaves depth alone.
Moving one light invalidates its projection. Moving a caster or changing its
alpha mask invalidates the projections that depend on the caster set.
