"""Kenney's City Builder tiles, rebuilt from Kition Scene primitives (cubes, cylinders, cones),
from the measurements in parts.txt (glTF coordinates: x right, y up, z towards the tile's front).

A tile recipe returns parts: (kind, name suffix, material, glTF centre, glTF size, extra). `place`
turns them into Scene commands at a grid cell with a yaw: glTF (x, y, z) -> Scene (x, -z, y),
turned about Z, moved to (cell x, -cell z)."""
import math

# Palette (sRGB), from the tiles' colormap.
MATERIALS = {
    "Concrete": "#81869c", "Concrete Dark": "#6a6f86", "Asphalt": "#36363a", "Road Line": "#a0a8c9",
    "Road Dash": "#9aa0bb", "Grass": "#5ac487", "Grass Patch": "#37a076", "Pine": "#2e9872",
    "Pine Top": "#4fb983", "Bark": "#b66545", "Roof": "#bdc6ee", "Roof Inner": "#9da4c4",
    "Trim": "#a9b1d4", "Window": "#3a3a3f", "Frame": "#8d93b1", "Pipe": "#8a90ad",
    "Orange": "#ea9168", "Red": "#fa6b41", "Green": "#4bb580", "Purple": "#9065d9", "Grey": "#81869c",
    "Garage Door": "#ffba4f", "Awning": "#5ac487", "Basin": "#8f95b3", "Water": "#89afe5",
    "Jet": "#c5dffb", "Lamp": "#bdc6ee",
}


def box(material, lo, size, bevel=0.0, name="Box"):
    centre = [l + s / 2 for l, s in zip(lo, size)]
    return ("box", name, material, centre, size, {"bevel": bevel})


def cyl(material, centre_xz, y0, height, radius, vertices=16, name="Cyl"):
    return ("cyl", name, material, [centre_xz[0], y0 + height / 2, centre_xz[1]], [radius * 2, height, radius * 2],
            {"vertices": vertices})


def cone(material, centre_xz, y0, height, radius, vertices=7, name="Cone", top=0.0):
    return ("cone", name, material, [centre_xz[0], y0 + height / 2, centre_xz[1]], [radius * 2, height, radius * 2],
            {"vertices": vertices, "top": top})


def slab(material="Concrete"):
    return [box(material, [-0.5, 0.0, -0.5], [1.0, 0.05, 1.0], name="Slab")]


# ---- Ground tiles ------------------------------------------------------------------------------
def grass():
    patches = [(-0.355, -0.362, 0.086), (-0.333, 0.183, 0.129), (-0.319, 0.33, 0.096), (-0.179, 0.26, 0.086),
               (-0.005, -0.08, 0.086), (0.162, -0.326, 0.144), (0.295, 0.348, 0.086), (0.323, -0.344, 0.086)]
    out = slab("Grass")
    for i, (x, z, s) in enumerate(patches):
        out.append(box("Grass Patch", [x - s / 2, 0.05, z - s / 2], [s, 0.012, s], name="Patch"))
    return out


def pavement():
    out = slab()
    for x, z, s in ((-0.303, 0.18, 0.184), (-0.284, 0.391, 0.137), (-0.084, 0.291, 0.122), (0.296, -0.32, 0.19)):
        out.append(box("Concrete Dark", [x - s / 2, 0.05, z - s / 2], [s, 0.012, s], name="Patch"))
    return out


def fountain():
    return slab() + [
        cyl("Basin", (0, 0), 0.05, 0.2, 0.346, 8, "Basin"),
        cyl("Water", (0, 0), 0.05, 0.25, 0.272, 8, "Water"),
        cyl("Jet", (0, 0), 0.25, 0.25, 0.14, 8, "Jet"),
        cone("Jet", (0, 0), 0.5, 0.05, 0.126, 8, "Jet Top", top=0.08),
    ]


def trees(spec):
    """Pine trees: (x, z, base y, tier width, tier height, trunk) per tree, two tiers each."""
    out = slab("Grass")
    for i, (x, z, y, w, h, trunk) in enumerate(spec):
        if trunk:
            out.append(cyl("Bark", (x, z), 0.05, y - 0.03, 0.045, 6, "Trunk"))
        out.append(cone("Pine", (x, z), y, h, w / 2, 7, "Pine"))
        out.append(cone("Pine Top", (x, z), y + h * 0.75, h * 1.15, w * 0.4, 7, "Pine"))
    return out


def grass_trees():
    return trees([(0.28, 0.227, 0.13, 0.262, 0.15, False), (-0.136, 0.242, 0.14, 0.297, 0.16, False),
                  (-0.17, -0.134, 0.155, 0.336, 0.17, False), (0.229, -0.133, 0.166, 0.363, 0.19, False)])


def grass_trees_tall():
    return trees([(-0.222, 0.319, 0.14, 0.298, 0.16, False), (0.08, 0.005, 0.25, 0.322, 0.17, True),
                  (0.411, 0.345, 0.26, 0.322, 0.17, True), (0.222, -0.155, 0.34, 0.327, 0.17, True),
                  (-0.218, -0.211, 0.35, 0.324, 0.17, True)])


# ---- Roads ---------------------------------------------------------------------------------------
def curb(lo, size):
    return box("Concrete", [lo[0], 0.0, lo[1]], [size[0], 0.05, size[1]], name="Curb")


def road_straight():
    return [
        box("Asphalt", [-0.375, 0.0, -0.5], [0.75, 0.004, 1.0], name="Asphalt"),
        box("Road Line", [-0.325, 0.0, -0.5], [0.05, 0.006, 1.0], name="Line"),
        box("Road Line", [0.275, 0.0, -0.5], [0.05, 0.006, 1.0], name="Line"),
        box("Road Dash", [-0.025, 0.0, -0.375], [0.05, 0.006, 0.25], name="Dash"),
        box("Road Dash", [-0.025, 0.0, 0.125], [0.05, 0.006, 0.25], name="Dash"),
        curb([-0.5, -0.5], [0.125, 1.0]),
        curb([0.375, -0.5], [0.125, 1.0]),
    ]


def road_lightposts():
    out = road_straight()
    for s in (-1, 1):
        x = s * 0.45
        out += [
            box("Pipe", [x - 0.05, 0.05, -0.05], [0.1, 0.1, 0.1], 0.015, "Post Foot"),
            cyl("Lamp", (x, 0), 0.1, 0.45, 0.025, 8, "Post"),
            box("Lamp", [min(x, x - s * 0.2), 0.52, -0.025], [0.2, 0.035, 0.05], 0.01, "Post Arm"),
            box("Lamp", [x - s * 0.2 - 0.04, 0.48, -0.04], [0.08, 0.05, 0.08], 0.015, "Lamp"),
        ]
    return out


def road_intersection():
    out = [box("Asphalt", [-0.5, 0.0, -0.5], [1.0, 0.004, 1.0], name="Asphalt")]
    for sx in (-1, 1):
        for sz in (-1, 1):
            out.append(curb([0.375 if sx > 0 else -0.5, 0.375 if sz > 0 else -0.5], [0.125, 0.125]))
            # The curb line rounds the corner: two short lines meeting at it.
            out.append(box("Road Line", [0.275 if sx > 0 else -0.325, 0.0, 0.325 if sz > 0 else -0.5], [0.05, 0.006, 0.175],
                           name="Line"))
            out.append(box("Road Line", [0.325 if sx > 0 else -0.5, 0.0, 0.275 if sz > 0 else -0.325], [0.175, 0.006, 0.05],
                           name="Line"))
    return out


def road_split():
    """A T: the road runs along x; a branch leaves through the front (+z)."""
    out = [box("Asphalt", [-0.5, 0.0, -0.375], [1.0, 0.004, 0.875], name="Asphalt"),
           curb([-0.5, -0.5], [1.0, 0.125]),
           box("Road Line", [-0.5, 0.0, -0.325], [1.0, 0.006, 0.05], name="Line")]
    for sx in (-1, 1):
        out.append(curb([0.375 if sx > 0 else -0.5, 0.375], [0.125, 0.125]))
        out.append(box("Road Line", [0.275 if sx > 0 else -0.325, 0.0, 0.325], [0.05, 0.006, 0.175], name="Line"))
        out.append(box("Road Line", [0.325 if sx > 0 else -0.5, 0.0, 0.275], [0.175, 0.006, 0.05], name="Line"))
    return out


def road_corner():
    """A bend from the left edge (-x) to the front edge (+z), round the corner at (-0.5, 0.5)."""
    return [
        ("corner", "Asphalt", "Asphalt", [0, 0, 0], [1, 1, 1], {}),
        curb([-0.5, 0.375], [0.125, 0.125]),
    ]


# ---- Buildings ---------------------------------------------------------------------------------
def window(x0, y0, name="Window"):
    """A window 0.2 wide on the front face (z = 0.4), its sill at y0."""
    return [
        box("Trim", [x0, y0, 0.4], [0.2, 0.25, 0.03], 0.008, "Window Frame"),
        box("Window", [x0 + 0.035, y0 + 0.05, 0.415], [0.13, 0.165, 0.02], name="Window Glass"),
        box("Frame", [x0 - 0.01, y0, 0.4], [0.22, 0.03, 0.075], 0.006, "Window Sill"),
    ]


def door(x0=-0.325):
    return [
        box("Trim", [x0, 0.05, 0.4], [0.25, 0.3, 0.03], 0.008, "Door Frame"),
        box("Window", [x0 + 0.05, 0.05, 0.415], [0.15, 0.25, 0.02], name="Door"),
    ]


def building(floors, ground="Orange", extras=()):
    """Floors from y 0.05: the ground floor 0.4 high, each upper floor of `floors` 0.4 high."""
    out = slab()
    top = 0.45 + 0.4 * len(floors)
    out.append(box(ground, [-0.4, 0.05, -0.4], [0.8, 0.4, 0.8], 0.02, "Ground Floor"))
    for i, colour in enumerate(floors):
        out.append(box(colour, [-0.4, 0.45 + 0.4 * i, -0.4], [0.8, 0.4, 0.8], 0.02, "Floor"))
        out += window(-0.3, 0.5 + 0.4 * i) + window(0.1, 0.5 + 0.4 * i)
    out += door() + window(0.1, 0.1)
    out.append(box("Roof", [-0.45, 0.4, 0.35], [0.9, 0.1, 0.1], 0.03, "Ledge"))
    out.append(box("Roof", [-0.45, top - 0.05, -0.45], [0.9, 0.12, 0.9], 0.045, "Roof"))
    out.append(box("Roof Inner", [-0.35, top + 0.02, -0.35], [0.7, 0.06, 0.7], 0.01, "Roof Inner"))
    out.append(cyl("Pipe", (-0.425, -0.325), 0.1, top - 0.1, 0.022, 8, "Drainpipe"))
    out += list(extras)
    return out, top


def building_a():
    out, top = building(["Red"])
    out.append(box("Roof", [0.4, 0.45, -0.277], [0.1, 0.2, 0.2], 0.02, "AC Unit"))
    return out + roof_tiles(top, [(0.1, -0.25, 0.12), (-0.2, 0.15, 0.1)])


def building_b():
    out, top = building(["Green", "Green"])
    out.append(cyl("Pipe", (0.221, -0.225), top + 0.03, 0.3, 0.022, 8, "Antenna"))
    return out + roof_tiles(top, [(-0.203, 0.115, 0.18), (0.016, 0.227, 0.12)])


def building_c():
    out, top = building(["Purple", "Purple", "Purple"], ground="Grey")
    return out + roof_tiles(top, [(-0.23, 0.2, 0.12), (0.134, -0.166, 0.18), (0.2, 0.03, 0.12)])


def building_d():
    out, top = building(["Grey"])
    out.append(box("Awning", [-0.42, 0.33, 0.4], [0.84, 0.06, 0.18], 0.02, "Awning"))
    out.append(cyl("Roof", (0.169, -0.159), top, 0.1, 0.11, 10, "Chimney"))
    out.append(cyl("Window", (0.169, -0.159), top + 0.08, 0.03, 0.07, 10, "Chimney Hole"))
    return out + roof_tiles(top, [(-0.04, 0.21, 0.12), (0.14, 0.227, 0.14)])


def building_garage():
    out = slab()
    out.append(box("Grey", [-0.4, 0.05, -0.4], [0.8, 0.4, 0.8], 0.02, "Garage"))
    out.append(box("Window", [-0.225, 0.05, 0.4], [0.45, 0.3, 0.025], 0.008, "Garage Frame"))
    out.append(box("Garage Door", [-0.175, 0.05, 0.41], [0.35, 0.25, 0.025], name="Garage Door"))
    out.append(box("Roof", [-0.45, 0.42, -0.45], [0.9, 0.12, 0.9], 0.045, "Roof"))
    out.append(box("Roof Inner", [-0.35, 0.49, -0.35], [0.7, 0.06, 0.7], 0.01, "Roof Inner"))
    return out + roof_tiles(0.47, [(0.14, -0.2, 0.12), (0.21, -0.06, 0.14)])


def roof_tiles(top, spots):
    return [box("Roof", [x - s / 2, top + 0.07, z - s / 2], [s, 0.025, s], name="Roof Vent") for x, z, s in spots]


RECIPES = {
    "road-straight": road_straight, "road-straight-lightposts": road_lightposts, "road-corner": road_corner,
    "road-split": road_split, "road-intersection": road_intersection, "pavement": pavement,
    "pavement-fountain": fountain, "building-small-a": building_a, "building-small-b": building_b,
    "building-small-c": building_c, "building-small-d": building_d, "building-garage": building_garage,
    "grass": grass, "grass-trees": grass_trees, "grass-trees-tall": grass_trees_tall,
}

# Godot GridMap orthogonal index -> turn about the up axis, in degrees.
YAW = {0: 0, 16: 90, 10: 180, 22: -90}


def parts_of(kind):
    made = RECIPES[kind]()
    return made[0] if isinstance(made, tuple) else made


def place(kind, cell, rot, prefix):
    """Scene steps building tile `kind` at grid `cell` (x, z) turned by Godot orientation `rot`;
    returns (steps, {material: [object names]}, [object names in build order])."""
    yaw = YAW[rot]
    c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    cx, cy = cell[0], -cell[1]

    def world(p):
        x, y = p[0], -p[2]
        return [round(cx + x * c - y * s, 4), round(cy + x * s + y * c, 4), round(p[1], 4)]

    steps, by_material, names = [], {}, []
    for i, (shape, label, material, centre, size, extra) in enumerate(parts_of(kind)):
        name = f"{prefix} {label} {i}"
        sx, sy, sz = size[0], size[2], size[1]
        if shape == "box":
            steps.append({"command": "object.addCube", "params": {"name": name, "size": 1, "location": world(centre),
                                                                  "scale": [sx, sy, sz], "rotation": [0, 0, yaw]}})
            if extra.get("bevel"):
                steps.append({"command": "modifier.add", "params": {"object": name, "kind": "bevel", "width": extra["bevel"],
                                                                    "segments": 2}})
        elif shape == "cyl":
            steps.append({"command": "object.addCylinder", "params": {"name": name, "radius": sx / 2, "depth": sz,
                                                                      "vertices": extra["vertices"], "location": world(centre),
                                                                      "rotation": [0, 0, yaw + 22.5]}})
        elif shape == "cone":
            steps.append({"command": "object.addCone", "params": {"name": name, "radius1": sx / 2, "radius2": extra.get("top", 0.0) / 2,
                                                                  "depth": sz, "vertices": extra["vertices"], "location": world(centre),
                                                                  "rotation": [0, 0, yaw + 13]}})
        elif shape == "corner":
            # The curb slab with a quarter disc of radius 0.875 cut out round the tile's corner at
            # glTF (-0.5, +0.5), the road's disc laid in it, and the curb line along the bend; each
            # cut to the tile by a boolean whose cutter is deleted once applied.
            base, line, cut = f"{name} Base", f"{name} Line", f"{name} Cut"
            corner = world([-0.5, 0.0, 0.5])

            def cut_with(target, cutter_steps, operation):
                return cutter_steps + [
                    {"command": "modifier.add", "params": {"object": target, "kind": "boolean", "operation": operation, "operand": cut}},
                    {"command": "modifier.apply", "params": {"object": target, "index": 0}},
                    {"command": "edit.delete", "params": {"objects": [cut]}},
                ]

            tile_cutter = [{"command": "object.addCube", "params": {"name": cut, "size": 1, "location": world([0, 0.0, 0]),
                                                                     "scale": [1, 1, 0.3], "rotation": [0, 0, yaw]}}]
            disc_cutter = [{"command": "object.addCylinder", "params": {"name": cut, "radius": 0.875, "depth": 0.3, "vertices": 64,
                                                                         "location": corner}}]
            steps += [{"command": "object.addCube", "params": {"name": base, "size": 1, "location": world([0, 0.025, 0]),
                                                                "scale": [1, 1, 0.05], "rotation": [0, 0, yaw]}}]
            steps += cut_with(base, disc_cutter, "difference")
            steps += [{"command": "object.addCylinder", "params": {"name": name, "radius": 0.875, "depth": 0.004, "vertices": 64,
                                                                    "location": [corner[0], corner[1], 0.002]}}]
            steps += cut_with(name, tile_cutter, "intersect")
            steps += [{"command": "object.addTorus", "params": {"name": line, "majorRadius": 0.8, "minorRadius": 0.025,
                                                                 "majorSegments": 64, "minorSegments": 4,
                                                                 "location": [corner[0], corner[1], 0.004], "scale": [1, 1, 0.12]}}]
            steps += cut_with(line, tile_cutter, "intersect")
            by_material.setdefault("Concrete", []).append(base)
            by_material.setdefault("Road Line", []).append(line)
            names += [base, line]
        by_material.setdefault(material, []).append(name)
        names.append(name)
    return steps, by_material, names
