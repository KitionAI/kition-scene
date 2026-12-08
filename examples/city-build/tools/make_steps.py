"""Writes city.steps.json: Kenney's sample city as Kition Scene commands, in actions six agents
take turns at (ground, roads, buildings floor by floor, trees, lamps, the fountain).

  {"format": "kition-scene-steps/1", "agents": [...], "setup": [steps], "actions": [
     {"agent": 0, "phase": "roads", "label": "road-corner (3, -2)", "at": [x, y, z], "steps": [...]}, ...],
   "finish": [steps]}

Every step is a {command, params} that `scene_run` and the editor's command runner take."""
import json, math, os, re, sys
from collections import defaultdict, deque
sys.path.insert(0, os.path.dirname(__file__))
from city import MATERIALS, place

HERE = os.path.dirname(os.path.abspath(__file__))
cells = json.load(open(os.path.join(HERE, "map.json")))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "city.steps.json")
AGENTS = [{"name": f"Agent {i + 1}", "color": c} for i, c in
          enumerate(["#ff5a5f", "#ffb400", "#00c2a8", "#4f7cff", "#b45cff", "#ff7ab6"])]
CENTRE = (1.0, 1.0)

# Camera, sun and sky of the reference (Godot: 30 m along (0.58, 0.57, 0.58), FOV 20 deg),
# framed on the map as in city-scene.png.
target, d = [1.73, -2.61, 0.0], 27.3
camera = [round(target[0] + d * 0.579228, 3), round(target[1] - d * 0.579228, 3), round(d * 0.573576, 3)]
sun = [0.582563, 0.271654, 0.766044]
setup = [
    {"command": "edit.delete", "params": {"objects": ["Cube", "Light"]}},
    {"command": "material.delete", "params": {"material": "Material"}},
] + [{"command": "material.new", "params": {"name": n, "baseColor": c, "roughness": 0.75, "assign": False}} for n, c in MATERIALS.items()] + [
    {"command": "render.set", "params": {"width": 1920, "height": 1080, "view": "standard"}},
    {"command": "object.addLight", "params": {"name": "Sun", "lightKind": "sun", "power": 3.0, "color": "#fff6ea", "location": [s * 20 for s in sun]}},
    {"command": "object.lookAt", "params": {"object": "Sun", "target": [0, 0, 0]}},
    {"command": "world.set", "params": {"color": "#b4bbcd", "strength": 1.25}},
    {"command": "object.transform", "params": {"objects": ["Camera"], "location": camera}},
    {"command": "object.lookAt", "params": {"object": "Camera", "target": target}},
    {"command": "camera.set", "params": {"object": "Camera", "lens": 57.42, "clipEnd": 200}},
]


def owner(step):
    p = step["params"]
    name = p.get("name") or p.get("object") or (p.get("objects") or [""])[0]
    return re.sub(r" (Cut|Base|Line)$", "", name)


def objects_of(steps, by_material):
    """The tile's objects in build order: (name, label, [steps], material)."""
    material_of = {o: m for m, objs in by_material.items() for o in objs}
    groups, order = defaultdict(list), []
    for step in steps:
        key = owner(step)
        if key not in groups:
            order.append(key)
        groups[key].append(step)
    out = []
    for key in order:
        made = [s["params"]["name"] for s in groups[key] if s["command"].startswith("object.add")
                and not s["params"]["name"].endswith(" Cut")]
        assigns = defaultdict(list)
        for name in made:
            assigns[material_of[name]].append(name)
        label = re.match(r"T\d{3} (.+?)( \d+)?$", key).group(1)
        out.append((key, label, groups[key] + [{"command": "material.assign", "params": {"material": m, "objects": o}}
                                               for m, o in assigns.items()]))
    return out


def world(cell, z=0.0):
    return [float(cell["x"]), float(-cell["z"]), z]


def agent_of(cell):
    """Six districts, by the direction from the centre."""
    a = math.atan2(-(cell["z"] - CENTRE[1]), cell["x"] - CENTRE[0])
    return int(((a + math.pi) / (2 * math.pi)) * 6) % 6


def dist(cell):
    return math.hypot(cell["x"] - CENTRE[0], cell["z"] - CENTRE[1])


actions = []


def act(phase, i, label, at, steps, rank):
    actions.append({"agent": agent_of(cells[i]), "phase": phase, "label": label, "at": [round(v, 3) for v in at],
                    "steps": steps, "_rank": rank})


PHASES = ["ground", "roads", "buildings", "trees", "lamps", "fountain"]
tiles = {}
for i, cell in enumerate(cells):
    steps, by_material, _ = place(cell["kind"], (cell["x"], cell["z"]), cell["rot"], f"T{i:03d}")
    tiles[i] = objects_of(steps, by_material)

# Roads in breadth-first order from the crossing.
roads = {(c["x"], c["z"]): i for i, c in enumerate(cells) if c["kind"].startswith("road")}
start = next(i for i, c in enumerate(cells) if c["kind"] == "road-intersection")
depth, queue = {start: 0}, deque([start])
while queue:
    i = queue.popleft()
    x, z = cells[i]["x"], cells[i]["z"]
    for n in ((x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)):
        j = roads.get(n)
        if j is not None and j not in depth:
            depth[j] = depth[i] + 1
            queue.append(j)

for i, cell in enumerate(cells):
    kind, objs = cell["kind"], tiles[i]
    name = f"{kind} ({cell['x']}, {cell['z']})"
    pick = lambda *labels: [s for key, label, steps in objs if label in labels for s in steps]
    rest = lambda *labels: [s for key, label, steps in objs if label not in labels for s in steps]
    if kind.startswith("road"):
        lamps = ("Post Foot", "Post", "Post Arm", "Lamp")
        act("roads", i, name, world(cell, 0.05), rest(*lamps), depth.get(i, 99))
        if kind == "road-straight-lightposts":
            act("lamps", i, name + " lamps", world(cell, 0.5), pick(*lamps), dist(cell))
    elif kind.startswith("building"):
        act("ground", i, name, world(cell, 0.05), pick("Slab"), dist(cell))
        floors = [(key, steps) for key, label, steps in objs if label in ("Ground Floor", "Floor", "Garage")]
        for f, (key, steps) in enumerate(floors):
            act("buildings", i, f"{name} floor {f + 1}", world(cell, 0.25 + 0.4 * f), steps, dist(cell) * 10 + f)
        top = 0.45 + 0.4 * (len(floors) - 1)
        act("buildings", i, f"{name} roof", world(cell, top + 0.4), pick("Ledge", "Roof", "Roof Inner"), dist(cell) * 10 + 5)
        act("buildings", i, f"{name} windows", world(cell, 0.6), pick("Window Frame", "Window Glass", "Window Sill", "Door Frame",
                                                                       "Door", "Garage Frame", "Garage Door", "Awning"), dist(cell) * 10 + 6)
        act("buildings", i, f"{name} details", world(cell, top + 0.5), pick("Drainpipe", "AC Unit", "Antenna", "Chimney",
                                                                             "Chimney Hole", "Roof Vent"), dist(cell) * 10 + 7)
    elif kind.startswith("grass-trees"):
        act("ground", i, name, world(cell, 0.05), pick("Slab", "Patch"), dist(cell))
        act("trees", i, name + " trees", world(cell, 0.35), rest("Slab", "Patch"), dist(cell))
    elif kind == "pavement-fountain":
        act("ground", i, name, world(cell, 0.05), pick("Slab"), dist(cell))
        act("fountain", i, name + " fountain", world(cell, 0.3), rest("Slab"), 0)
    else:
        act("ground", i, name, world(cell, 0.05), [s for key, label, steps in objs for s in steps], dist(cell))

actions = [a for a in actions if a["steps"]]
# Districts of equal work: the tiles in order round the centre, cut into six runs with about
# the same number of actions each.
tile_of = {}
for a in actions:
    tile_of.setdefault(a["label"].split(")")[0] + ")", []).append(a)
angle = lambda label: math.atan2(-(int(label.split(", ")[1].rstrip(")")) - CENTRE[1]),
                                 int(label.split("(")[1].split(",")[0]) - CENTRE[0])
ordered = sorted(tile_of, key=angle)
total, done = len(actions), 0
for label in ordered:
    for a in tile_of[label]:
        a["agent"] = min(5, int(done * 6 / total))
    done += len(tile_of[label])
actions.sort(key=lambda a: (PHASES.index(a["phase"]), a["_rank"]))
for a in actions:
    del a["_rank"]
    # Each action names its agent first, so the person's editor shows one cursor per agent.
    who = AGENTS[a["agent"]]
    a["steps"].insert(0, {"command": "presence.agent", "params": {"name": who["name"], "color": who["color"]}})
finish = [{"command": "edit.deselectAll", "params": {}}]
doc = {"format": "kition-scene-steps/1",
       "title": "A city, planned by an AI, built in 2,954 commands",
       "source": "Kenney's City Builder Kit sample map (CC0), rebuilt from Scene primitives",
       "agents": AGENTS, "setup": setup, "actions": actions, "finish": finish}
os.makedirs(os.path.dirname(OUT), exist_ok=True)
json.dump(doc, open(OUT, "w"), indent=1)
count = sum(len(a["steps"]) for a in actions) + len(setup)
print(f"{len(actions)} actions, {count} commands, per agent {[sum(a['agent'] == k for a in actions) for k in range(6)]}")
