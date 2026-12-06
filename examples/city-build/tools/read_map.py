"""Reads Kenney's sample map (a Godot 4 binary resource) into map.json: [{x, z, rot, kind}].
Each DataStructure keeps only its non-default properties: position (Vector2i), orientation (int,
a GridMap orthogonal index), structure (int, an index into main.tscn's `structures`)."""
import json, re, struct, sys
from collections import Counter

KINDS = ["road-straight", "road-straight-lightposts", "road-corner", "road-split", "road-intersection",
         "pavement", "pavement-fountain", "building-small-a", "building-small-b", "building-small-c",
         "building-small-d", "building-garage", "grass", "grass-trees", "grass-trees-tall"]
b = open(sys.argv[1], "rb").read()
# The string table: names properties refer to by index.
names_at = b.find(b"resource_local_to_scene") - 4
p = names_at - 4
count = struct.unpack_from("<I", b, p)[0]; p += 4
strings = []
for _ in range(count):
    n = struct.unpack_from("<I", b, p)[0]; p += 4
    strings.append(b[p:p + n].rstrip(b"\0").decode()); p += n
cells = []
for m in re.finditer(rb"local://Resource_\w+\x00", b):
    off = struct.unpack_from("<Q", b, m.end())[0]
    p = off
    n = struct.unpack_from("<I", b, p)[0]; p += 4
    rtype = b[p:p + n].rstrip(b"\0").decode(); p += n
    props = {}
    for _ in range(struct.unpack_from("<I", b, (p := p + 4) - 4)[0]):
        name = strings[struct.unpack_from("<I", b, p)[0]]; p += 4
        vt = struct.unpack_from("<I", b, p)[0]; p += 4
        if vt in (2, 3):
            props[name] = struct.unpack_from("<i", b, p)[0]; p += 4
        elif vt == 45:
            props[name] = list(struct.unpack_from("<ii", b, p)); p += 8
        elif vt == 24:
            p += 8
        else:
            raise SystemExit(f"unknown variant {vt} for {name} at {p}")
    if "position" in props:
        cells.append({"x": props["position"][0], "z": props["position"][1], "rot": props.get("orientation", 0),
                      "kind": KINDS[props.get("structure", 0)]})
json.dump(cells, open(sys.argv[2], "w"), indent=0)
print(len(cells), "cells", Counter(c["kind"] for c in cells))
print("x", min(c["x"] for c in cells), max(c["x"] for c in cells), "z", min(c["z"] for c in cells), max(c["z"] for c in cells))
print("rotations", Counter(c["rot"] for c in cells))
