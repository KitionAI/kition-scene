# Fast camera focus

Use the Depth of Field control on a perspective camera, or write its `dof` with
`camera.set`. Both fast and traced renders use the same camera settings. The
default is off. An orthographic camera keeps everything sharp.

With a focus object the camera tracks its origin along the optical axis, taking
the camera pose and the object's parent transforms at the requested frame. To
switch back to a fixed plane, set `focusObject` to null and supply
`focusDistance` in metres. A focus point behind the eye disables the effect.

The fast renderer derives a signed blur radius from the lens, f-stop, fitted
sensor and visible depth. It spreads linear light over a disc or the rotated
blade opening, respecting the height-to-width ratio. It keeps foreground
coverage separate so a blurred background cannot cover a sharply focused edge.
Colour management follows the blur. The compositor receives linear colour and
the original depth pass. An explicit Defocus node adds its own blur.

The largest radius is 24 output pixels. The fast renderer sees only the nearest
opaque surface at each pixel. Fine transparent detail and surfaces revealed
behind a foreground edge are better resolved with tracing. The material viewport
and agent inspection sheets keep their sharp edges for picking and inspection.
