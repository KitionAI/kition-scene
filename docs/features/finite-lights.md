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

For a narrow mesh the camera can integrate the area of the projected
triangles within each texel. This keeps a wire casting between texel centres
without thickening it. The material is sampled at the covered area's
centroid. Adjacent triangles add their areas. Different objects keep
separate depth tests, with fractional transmission combined as independent
layers. A closed wire with uniform alpha transmits through both sides.

The area calculation covers meshes up to 1.75 texels wide along their
minor axis, fully in front of the near plane. It uses sparse storage in
the affected tiles. Once the number of partial layers reaches one eighth
of a face's texel count, additional meshes use ordinary samples. A closed
mesh with blended texture alpha also uses ordinary samples to preserve
independent entry and exit opacity.

For camera renders the filter compares depths at 32 positions on a disc.
At two or four samples per axis, each group of four neighbouring subpixels
shares the pattern. Each visits eight positions, including on a reflected
ray. At one or three samples per axis each visits the full disc. The
positions stay fixed in light space across frames. A sun uses a fixed
filter width with the same continuous coverage interpolation.

The estimate uses a fixed pattern and a radius of at most 16 shadow texels.
For shadows a rectangular light uses a square of equal world area. A thin
part of a wider mesh can still fall between samples. Use tracing when
the exact shape of a reflected light or its occlusion matters. The interactive
material viewport keeps its two-by-two filter. The fast camera model
applies to stills, animation and the linear input to compositing.
