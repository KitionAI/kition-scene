# Motion curves

A scripted driver can move a rig over several obstacles while leaving its limb
keys intact. Use the Drivers panel on the parent object. Open **Motion curves**
under a scripted expression and select the numbered curve to change. Check the
expression preview before choosing **Update curve**. **Add to expression**
keeps the previous result as a base. **Replace expression** discards it.

The fields recognise calls with `frame` and three literal numbers. They also
preserve a parenthesised linear retiming such as `(frame*3-2)`, shown above
the fields. In that case, edit the window in the source frame numbers.
For other time sources or a variable height, use the expression field. In commands, pass the
complete expression to `driver.add` or `driver.set`. An expression drives the
whole value. Include any base height or scale in the expression.

| Call | Value |
| --- | --- |
| `flightArc(frame,12,36,0.4)` | Zero through frame 12, 0.4 at 24, zero from 36 onwards |
| `1-0.08*smoothPulse(frame,34,38,49)` | Scale 1 at 34, 0.92 at 38 and 1 again at 49 |
| `radians(-12*smoothPulse(frame,12,18,24))` | A rotation reaching −12° at frame 18 |

The first argument is the sampling coordinate. When it is `frame`, all times
are frame numbers, including fractional frames. Arguments must be finite.
An arc requires start < end. Inside the interval it gives
`4 * height * u * (1 - u)` with `u = (frame - start) / (end - start)`.
Height is signed and in the driven property's units. Duration and height are
independent. The curve imposes no gravity setting and does not check clearance.

A pulse requires start < peak < end. Either side runs from the nearer endpoint
toward the peak with its own normalised parameter `u` and value
`u * u * (3 - 2 * u)`. At the start, peak and end its slope is zero.
Both functions return zero outside the window. Adding overlapping windows
adds their contributions. Existing variables named `flightArc` or
`smoothPulse` still work when used without a call.

## Keeping the feet attached

Put the armature, mesh, targets and poles under the same moving parent.
Place the compression pivot at ground level. IK brings the world goal and pole
into armature space before solving and blending the chain. This keeps the bend
and rest lengths stable during uneven parent scaling. A singular armature
transform cannot be inverted, so its IK solve is skipped. Spline IK still
follows its world-space path.

If a foot bone copies rotation from an object riding with the rig, choose
**Pose** for the bone and **Local** for the target to follow the parent's
pitch without borrowing its stretch. For a planted paw, check the world
position of its contact patch through the entire support interval.
