# Surface Relax

A joint that folds can compress one strip of a texture and stretch the next.
**Surface Relax** slides vertices along the surface to distribute the stretch
more evenly. The UV coordinates stay attached to their vertices.

1. Pose the joint where the stretching is most visible.
2. In **Modifiers**, add **Surface Relax**. Move it below the armature and any
   corrective smoothing, above subdivision or other changes to the mesh topology.
3. Choose a vertex group covering the fold. Fade the weights to zero near
   contact points. Leave the group empty to include the whole surface.
4. Start with Factor 0.5 and four iterations. Toggle the modifier while
   comparing both ends of the motion. Increase the iterations to reach
   neighbouring vertices. Reduce Factor if the texture seems to slide.

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| Factor | 0.5 | 0 to 1 | Fraction of the computed step to take on each pass |
| Iterations | 1 | 0 to 100 | Number of passes. Zero leaves the input unchanged |
| Vertex group | Empty | A group on this mesh | Multiplies each step by the vertex weight |
| Invert | Off | On or off | Uses one minus the weight of a selected group |

Each pass compares the lengths of the edges around each vertex to their
lengths on the original mesh. It reduces differences between the logarithms
of the ratios. A uniform scale produces no correction. A vertex can move only
in the tangent plane of its input pose. Travel is limited by the heights
of the adjacent corners to protect narrow triangles. Open boundaries,
disconnected fans and collapsed corners stay fixed.

The calculation starts from the current pose on every frame. There is no
simulation to bake. Keep the modifier live when the mesh has shape keys.
A missing group or a change to vertex count, faces or loose edges leaves
the input unchanged and raises a warning. This modifier cannot separate
intersecting limbs. Adjust the pose or add a corrective shape for those.
