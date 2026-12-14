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
Trace a shot when a mirror needs to reflect objects in the scene.

Adjacent triangles use a common rule for assigning samples on their shared
edge, including on transparent surfaces. The same rule applies to the depth
maps seen from the lights. With a warm mesh cache each active lamp keeps
one shadow projection. Changing its intensity or colour leaves depth alone.
Moving one light invalidates its projection. Moving a caster or changing its
alpha mask invalidates the projections that depend on the caster set.
