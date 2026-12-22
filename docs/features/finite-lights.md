# Local lights in fast camera renders

A point or spot light uses `radius` in metres. An area light uses the same
field for its side length in metres, before the object's local X and Y scales.
The light shines along local −Z. Turning a long area light about this axis
turns the highlight on polished metal. The parent transform also affects
the area light's shape. With fixed power a broader light spreads the
highlight and reduces its peak without changing the material.

Fast camera renders estimate the angular extent of the emitter. The two
axes of a rectangle project onto the plane perpendicular to the half vector
between the eye and the light. The projected spread broadens the material's
specular lobe separately along the two axes. A sphere broadens it equally
in every direction. Diffuse falloff and the spotlight cone still use the
light centre. A zero radius keeps the centre highlight.

Local shadow maps estimate blocker depth near each receiver. The filter
is narrow at contact and widens with the separation between caster and
receiver. It interpolates coverage after comparing depths at each texel,
including the slope of the receiving surface. Overlapping cube faces keep
the filter on the map at seams. A shared edge of two translucent triangles
attenuates the light once. A triangle crossing a local light's near plane
still casts a shadow from its visible portion, including its alpha mask.
A mesh entirely outside one face is skipped on that face.

For a local light with a nonzero radius, the shadow map records depth
bounds for each 16 × 16 tile and its neighbours. These bounds let the
camera skip filtering on fully lit or fully shadowed patches. If a thin
caster passes between the blocker search points, the nearest layer supplies
a candidate filter width. Each comparison still checks actual coverage
and transmission. A nearby surface can only block taps within reach of
its own shadow, so an elevated strip cannot stretch a contact shadow.

For a narrow part the camera integrates the area of the projected
triangles within each texel. This keeps a wire casting between texel centres
without thickening it. The material is sampled at the covered area's
centroid. Adjacent triangles add their areas. Parts with no shared vertices
keep separate widths, depth tests and transmission, even within one mesh.
A closed wire with uniform alpha transmits through both sides. Face
connectivity is cached across light motion and position-only mesh edits.

The integration square spans the full texel for parts up to 2.5 texels
wide along their minor axis. It contracts smoothly towards the centre as
the width approaches three texels. Below a square side of 1/64 texel the
ordinary centre sample takes over. Parts crossing the near plane or closed
shells with blended texture alpha also use ordinary samples.

Only affected tiles store partial layers. Once their number reaches one
eighth of a face's texel count, additional parts use ordinary samples.
Meshes with more than 8192 disconnected parts are treated as one caster.

For camera renders the filter compares depths at 32 positions on a disc.
At two or four samples per axis, each group of four neighbouring subpixels
shares the pattern. Each visits eight positions, including on a reflected
ray. At one or three samples per axis each visits the full disc. The
positions stay fixed in light space across frames. A sun uses a fixed
filter width with the same continuous coverage interpolation.

A sun has one map over the whole scene. In a camera render of a scene so
wide that a texel of this map is larger than a pixel, the sun gets up to
eight finer maps. Each covers the picture from the camera to a distance
that is half the one before, and a point reads the finest map that holds
it, blended into the next one near the border. A ledge close to the camera
therefore keeps its shadow in a landscape a kilometre wide. Map positions
move by whole texels and their sizes by fixed steps, so shadow edges stay
still while the camera moves. The nearest depth in the picture sets the
finest map. The material viewport keeps the single map.

The estimate uses a fixed pattern and a radius of at most 16 shadow texels.
For shadows a rectangular light uses a square of equal world area. A thin
part of a wider mesh can still fall between samples. Use tracing when
the exact shape of a reflected light or its occlusion matters. The interactive
material viewport keeps its two-by-two filter. The fast camera model
applies to stills, animation and the linear input to compositing.
