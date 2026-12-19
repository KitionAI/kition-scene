# Correcting a posed limb

In Pose Mode, put an IK constraint on the lower bone, set the chain length to 2
and choose a target for the wrist or ankle. For a straight pair, place the pole
on the side where the elbow or knee should bend, away from the root-to-target
line. The pole angle rotates that direction around the line. Keep the target
still during contact and move the root to load the limb. A connected child
stays on the parent tip as the IK influence changes. A foot can use Copy
Rotation from the target to keep its own orientation.

## Capture a shape on the bent limb

1. Place the armatures together at the start of the stack or immediately after
   [Shape Inertia](shape-inertia.md). Pose the rigs and set the other
   shape key values as they should be during the correction.
2. Make the sculpt on a separate mesh with the same vertex order, faces and
   loose edges. Its base positions are the desired surface in the skinned
   object's local axes, just after the last consecutive armature. Its object transform and its
   own modifiers do not enter the capture.
3. Select the skinned mesh. In Shape Keys choose the posed mesh and use
   **Capture corrective key**. The new key starts at zero.
4. Set the new key to 1 to see the sculpt at that pose. Key its value down to
   zero outside the bend. Later modifiers, including corrective smoothing,
   still act on the result.

The editor uses `shapeKey.add` with `space` set to `pose` and the sculpt as
`from`. Capture inverts the current bone deformation per vertex and subtracts
the existing shape mix, including any live inertia offsets. Only the offsets and ordinary key values need saving.
The default `local` mode takes a shape relative to the undeformed basis.

Both linear and dual quaternion blending support capture with fixed vertex
group weights. Envelopes, segmented deform bones, active cloth overrides and
singular deformations cannot be inverted this way. The editor lists the
participating layers when more than one rig acts on the mesh. Disabled layers
are skipped. The first enabled surface modifier ends the group. Masks and
shared input with Multi Modifier are evaluated as they are during playback.

## Adjust part of an existing correction

In Edit Mode select the vertices to adjust. In Shape Keys choose the key,
enable **Move in current pose** and enter the displacement in object axes.
Use **Move in Shape Key**. For example, entering 0.004 m along Z lifts the
selection 4 mm at weight 1, or 2 mm at weight 0.5, before smoothing. Undo
reverts the edit. A collapsed joint elsewhere does not block this operation.

The command is `shapeKey.offset` with `space` set to `pose`. To make a new
key from displacements, pass `shapeKey.add` an `offsets` array with a vector
per vertex in mesh order and set `space` to `pose`. Use zero for each
component on untouched vertices. Omit `from` when supplying displacements.
Both operations store ordinary offsets on the undeformed mesh, so the key
continues to follow the rigs when the pose changes.

## Soften the edge of a correction

For a fold in a sleeve, select a few vertices on the crease. In Shape Keys,
enable **Proportional shape edit**, set **Influence radius** to 0.05 m
and choose **Smooth**. Keep **Connected only** on so a nearby hand stays
fixed. With **Move in current pose** on, the distances follow the bent
sleeve after skinning. With it off, distances use the basis mesh.

The equivalent `shapeKey.offset` parameters for a 3 mm lift are

```json
{
  "object": "Sleeve",
  "name": "Elbow",
  "vertices": [14, 15],
  "space": "pose",
  "offset": [0, 0, 0.003],
  "radius": 0.05,
  "connected": true,
  "falloff": "smooth"
}
```

Each selected vertex receives the full edit once. For the rest, the nearest
selected vertex determines the weight. The default measures the shortest
path along edges, including loose edges. Set `connected` to false to measure
straight-line distance across gaps. A vertex at the radius stays fixed.
The radius is in object-local metres. Choose `smooth`, `sphere`, `root`,
`linear`, `sharp` or `constant` for the falloff.

The receipt counts selected vertices and followers. Undo restores the whole
edit. The key stores the resulting offsets, so its influence region travels
with the surface on later frames. These controls are independent of the
status bar's proportional transform settings.

## Make a correction follow the joint

In Object Mode select the mesh. In Shape Keys, choose **Drive by joint bend**.
Pick an unkeyed, undriven shape and the child bone at the joint. The picker
shows the rig, the parent and the child. Set the angles where the weight is
zero and one. A straight joint measures 0°, a right angle 90° and a full
fold 180°. The weight changes smoothly between the two limits and stays
constant outside them. Swap the limits to apply the correction on extension.

This creates an ordinary driver. Edit its expression or change its joint in
Drivers. Remove the driver there to key the shape by hand. The editor's
`driver.add` parameters for a correction that starts at 30° and peaks at 90°
look like this.

```json
{
  "object": "Sleeve",
  "property": "shapeKey",
  "shapeKey": "Elbow",
  "expression": "smoothstep(30,90,degrees(bend))",
  "variables": [
    {"name": "bend", "kind": "bendAngle", "target": {"object": "Rig", "bone": "Forearm"}}
  ]
}
```

The variable reads the angle between the two bone directions in armature
space after constraints, including IK. Expressions receive radians.
Rolling either bone about its length leaves the reading unchanged.
It measures the unsigned angle in the current pose, including any bend
in the rest pose. A root has no parent and cannot be the target.
