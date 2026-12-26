# Shape Inertia

Use **Shape Inertia** for parts of an animated mesh that should keep moving
briefly when the main pose stops. For instance, paint the tips of a pair of
ears at full weight and fade to zero at their bases.

1. Animate one or more shape keys on the mesh. Scrub to confirm the original
   motion before adding the modifier.
2. In **Modifiers**, add **Shape Inertia**. It goes above the first ordinary
   modifier so that the armature receives the changed positions.
3. Choose the vertex group. Leave the group empty to affect the entire mesh,
   or invert a selected group to protect its high-weight area.
4. Compare a change of direction with the modifier enabled and disabled. Raise
   Frequency for quicker tracking. Reduce Damping ratio for more bounce.
   Turn down Factor if the shape moves too far.

| Setting | Default | Range | Effect |
| --- | --- | --- | --- |
| Factor | 0.5 | 0 to 1 | Fraction of the spring displacement to add |
| Frequency | 3 Hz | 0.1 to 120 Hz | Natural frequency of the spring |
| Damping ratio | 0.8 | 0.2 to 1 | At 1 a step settles without overshoot |

Layers read the same original shape animation and add their offsets. Where
groups overlap, both effects contribute. To keep feet planted, give contact
vertices zero weight and leave IK downstream. The modifier does not solve
collisions or constrain limb lengths.

## Playback and editing

The spring starts at rest at the timeline start. Scene reads local shape
key tracks at the scene frame rate. It integrates linear and constant segments
at the actual key times, including fractional keys, and samples Bézier and
modified curves. It recomputes the response for each requested time, so
jumping, reverse playback and rendering out of order need no warm-up or
cache file. Drivers, static keys, bone poses and object transforms do not
excite the spring.

Keep the layer live. Applying it or applying another modifier through an
enabled layer would discard its time dependence. A missing group, missing
keyed shapes, a cloth bake or a preceding ordinary enabled modifier makes
the layer pass its input through. Check the scene for `scene.inertiaError`.
[Pose capture](pose-shape.md) includes the current follow-through when
computing a corrective shape.
