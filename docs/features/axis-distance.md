# Drive a shape by axis distance

A leading foot can be just as far from the shoulder as a trailing foot.
**Signed axis distance** distinguishes the two poses. It measures the
displacement from the first point to the second along a local axis of
the first object. The result is in metres in that object's coordinates.
Motion along the positive axis gives a positive value.

## Set up a correction

1. Animate a control past a joint. On the mesh, add a shape key for the
   correction, or [capture one from a posed mesh](pose-shape.md).
2. In Object Mode open **Shape Keys** and choose **Drive by axis distance**.
   Choose a shape that has no animation channel yet.
3. For the first point choose the joint on its armature. For the second,
   choose the control. Choose the axis along which the control moves.
4. Set the distances for zero and full weight. To activate the shape in the
   negative direction, set full weight to a smaller distance than zero
   weight. The two limits must differ.
5. Confirm the binding. Scrub the timeline and watch the weight in Shape
   Keys. In **Drivers** you can change either point, the axis or the
   expression. Remove the driver to key the shape by hand.

Each point is either an object origin or a bone head after constraints,
including IK. A bone on the first object supplies the origin of the
measurement. The axes follow its armature, so twisting the bone does not
rotate the measurement. Translating, rotating or scaling both targets
together with the reference frame preserves the reading.

## Command example

Use `driver.add` with a variable of kind `axisDistance`. The following
parameters reach full weight when the control is 0.12 metres along
negative Y from the joint. At zero displacement the shape has half weight.

```json
{
  "object": "Body",
  "property": "shapeKey",
  "shapeKey": "Reach",
  "expression": "smoothstep(0.12,-0.12,offset)",
  "variables": [
    {
      "name": "offset",
      "kind": "axisDistance",
      "a": { "object": "Rig", "bone": "Shoulder" },
      "b": { "object": "Wrist" },
      "axis": 1
    }
  ]
}
```

Axis 0 is X, 1 is Y and 2 is Z. Omitting the axis selects X. Inspect returns
the variable with object IDs, which `driver.set` also accepts. A missing
endpoint or a singular reference transform leaves the variable unreadable.
Choose another target or restore the first object's scale.
