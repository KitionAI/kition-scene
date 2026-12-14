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

## Nearby objects

Polished metals in fast camera renders also reflect nearby opaque surfaces.
The camera follows one reflected ray against the evaluated triangles, including
objects outside the frame. The closest covered surface replaces incoming world
light in the specular term. The reflected surface uses the scene lights, shadows,
emission, base colour and metal and roughness textures. Its own reflection sees
only the world. The primary surface keeps its depth, object and face.

This approximation fades toward the filtered world as roughness rises from
0.07 to 0.42 or metallic falls from 0.65 to 0.18. It samples one direction
per camera sample. It filters reflected textures but does not integrate a full
glossy lobe. Blended and transmitting surfaces and secondary normal maps are
omitted. A ray can cross up to eight intersections when testing cutouts.
Above 524,288 evaluated triangles the camera falls back to world reflections
to bound the memory used by the acceleration structure. The material viewport
and traced renders keep their own shading paths.

Adjacent triangles use a common rule for assigning samples on their shared
edge, including on transparent surfaces. The same rule applies to the depth
maps seen from the lights. With a warm mesh cache each active lamp keeps
one shadow projection. Changing its intensity or colour leaves depth alone.
Moving one light invalidates its projection. Moving a caster or changing its
alpha mask invalidates the projections that depend on the caster set.
