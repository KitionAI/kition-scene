# Correcting a posed limb

In Pose Mode, put an IK constraint on the lower bone, set the chain length to 2
and choose a target for the wrist or ankle. For a straight pair, place the pole
on the side where the elbow or knee should bend, away from the root-to-target
line. The pole angle rotates that direction around the line. Keep the target
still during contact and move the root to load the limb. A connected child
stays on the parent tip as the IK influence changes. A foot can use Copy
Rotation from the target to keep its own orientation.

## Capture a shape on the bent limb

1. Put the armature first among the mesh's enabled modifiers. Pose the rig and
   set the other shape key values as they should be during the correction.
2. Make the sculpt on a separate mesh with the same vertex order, faces and
   loose edges. Its base positions are the desired surface in the skinned
   object's local axes, just after the armature. Its object transform and its
   own modifiers do not enter the capture.
3. Select the skinned mesh. In Shape Keys choose the posed mesh and use
   **Capture corrective key**. The new key starts at zero.
4. Set the new key to 1 to see the sculpt at that pose. Key its value down to
   zero outside the bend. Later modifiers, including corrective smoothing,
   still act on the result.

The editor uses `shapeKey.add` with `space` set to `pose` and the sculpt as
`from`. Capture inverts the current bone deformation per vertex and subtracts
the existing shape mix. Only the offsets and ordinary key values need saving.
The default `local` mode takes a shape relative to the undeformed basis.

Both linear and dual quaternion blending support capture with fixed vertex
group weights. Envelopes, segmented deform bones, active cloth overrides and
singular deformations cannot be inverted this way. Capture refuses these cases
without adding a key.
