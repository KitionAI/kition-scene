# Edit motion on a rig

In **Actions → Motion editing**, select one control to plant it, a mesh to
sculpt or inspect, or the keyed objects that should move together. The
commands below use the editor command interface. Distances are metres and
these animation coordinates are scene frames.

## Match two parts of a take

```json
{
  "command": "animation.insertKey",
  "params": {
    "objects": ["Root", "Rig", "Foot"],
    "root": "Root", "frame": 82,
    "range": {"start": 74, "end": 95, "actionStart": 21, "blendIn": 8, "scale": 0.75, "axis": 1}
  }
}
```

This samples the original curves before writing any keys. Frame 21 of
the original motion falls on frame 82 of the new motion. Each frame
before that advances 0.75 source frames. After the match, advance one
source frame at a time. The weight rises from zero at 74 to one at 82
with a smooth cubic curve. Set `range.interpolation` to `linear` for a constant
rate instead. A zero blend length replaces the range.

The optional unparented root supplies a translation offset to unparented
location tracks on one axis. Children inherit the change. With
`range.follow` true, include the active unparented camera in `objects`.
An existing camera track ending within the range continues along the root
axis after its final key. Its other axes hold their last values.

The range is inclusive, up to 4096 frames and one million new samples.
The operation writes linear keys on whole frames, replacing keys inside
the range. It blends stored components, including Euler angles. Unwrap
angles spanning a full turn first. Drivers continue to evaluate separately.
Apply this operation to directly keyed tracks outside NLA and bake curve
modifiers first. Leave out `properties` and `keyingSet` for range operations.

## Plant a contact and measure its drift

```json
{
  "command": "animation.insertKey",
  "params": {
    "objects": ["Foot target"], "frame": 13, "target": "Body",
    "range": {"start": 12, "end": 18, "contact": true,
      "expression": "x > 0 and z < 0.08", "center": "x > 0 and z < 0.025",
      "threshold": 0.00001}
  }
}
```

Use one unconstrained, directly keyable object, typically the target of
an IK chain. Without a mesh, the object origin stays at the world position
it had on the anchor frame. The reference defaults to the range start.
Parent translation, rotation, scale and parent inverse are evaluated at
each frame.

With a mesh, a positive expression selects vertices by basis coordinates
in local metres. The optional centre is a subset. The horizontal anchor
is its evaluated world centroid. The vertical anchor is the lowest point
in the whole region. The ankle can roll as the supporting vertex changes.
The solver updates the control and re-evaluates the skin up to eight times
per frame. If an anchor is unreachable the whole command fails. Regions
already within tolerance retain their original keys. Check between keys
separately.

```json
{
  "command": "animation.inspectMotion",
  "params": {
    "object": "Body", "start": 1, "end": 32, "samples": 4,
    "floor": 0, "threshold": 0.00001, "objects": ["Step"],
    "groups": [{"name": "Left", "expression": "x > 0 and z < 0.08", "center": "x > 0 and z < 0.025"}]
  }
}
```

The read uses a private timeline. It samples up to 16 times per frame
interval, plus the final frame, up to 4096 samples. It requires stable
mesh connectivity. It reports the minimum signed height, contact intervals
and maximum three-dimensional centroid displacement from the first sample
of each interval. A region touches the floor when its lowest point is within
the threshold. Obstacle clearance is a conservative lower bound from
triangle bounds to obstacle bounds extended down to the floor.

The first sample establishes the set of non-adjacent intersecting triangle
pairs. The report counts distinct new pairs, gives the first offending
sample and lists up to 64 pairs of zero-based triangle indices. Coplanar
contact, neighbouring faces sharing vertices, separate hair geometry and
motion between samples are outside the check.

## Sculpt, layer and retime

```json
[
  {"command":"frame.set","params":{"frame":12}},
  {"command":"shapeKey.add","params":{"object":"Body","name":"Settle","space":"pose","protect":true,
    "expression":{"x":"0.03*x","z":"-0.012","weight":"smoothstep(0.10,0.22,z)"}}},
  {"command":"driver.add","params":{"object":"Body","property":"shapeKey","shapeKey":"Settle","expression":"springPulse(frame,9,12,15,0.6)"}},
  {"command":"driver.set","params":{"object":"Body","property":"shapeKey","shapeKey":"Settle","additive":true,"expression":"0.7*springPulse(frame,34,37,12,0.8)"}},
  {"command":"frame.range","params":{"objects":["Body","Rig","Foot target"],"start":1,"end":25,"scale":0.5}}
]
```

Use `expression` on its own in place of a source mesh or an offset array.
Each component is a displacement in metres. Weight is a number from zero
to one, specified as an expression. The basis coordinates stay fixed as
the skeleton moves. In pose space Scene converts displacements through
the armature stack. Protection backs off offsets on newly crossing faces
at full weight during capture, before later modifiers. Check animated
combinations and overshoot with `animation.inspectMotion`.

An additive driver edit requires a scripted driver and keeps the existing
expression and variables. New variable names must be distinct. Retiming
scales all active keys of the named objects around the specified start
frame, remaps the time variable of scripted drivers, seeks to start and
uses the given end for playback. A factor of 0.5 doubles the speed.
Include the camera and any dependent controls. Physics caches, NLA strips,
material tracks and the timing inside physical modifiers are separate.

## Run a sequence

The `sequence` example reads a JSON array of command objects. It calls the
same document commands, prints a receipt per step and writes the output
package only after the last step succeeds. Pass a dash for the starter
scene or to skip a package output. An optional fourth argument receives
one MP4 from a `render.animation` step.

```sh
cargo run --release -p kition-scene-kit --example sequence -- input.kscene steps.json output.kscene
```
