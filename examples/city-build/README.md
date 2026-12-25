# A city, planned by an AI, built in 2,954 commands

An AI agent (Claude) planned this small city as 2,954 Kition Scene commands: it measured the
reference tiles, wrote a recipe for each, and checked the result by building it through
`kition mcp`.
Six cursors replay them in the Scene editor, one district each: they lay the ground tiles, draw
the roads, raise the buildings floor by floor, plant the trees, set up the street lamps and the
fountain. Then the viewport switches to path-traced rendering.

The replay is deterministic: the commands were written once and saved to `city.steps.json`, and
the six cursors take turns at them. They are not six models deciding live.

Everything you see is made of Scene primitives (cubes, cylinders, cones, a torus), bevels and
booleans. No mesh is imported. The whole build is one file of plain commands, `city.steps.json`,
and you can replay it yourself.

The layout follows the sample map of [Kenney's City Builder Starter Kit](https://github.com/KenneyNL/Starter-Kit-City-Builder)
(art CC0). The tiles were rebuilt from measurements of the kit's models.

## Replay it

You need Node 20+ and Kition with its Scene kit. Nothing is built from source:

```sh
npm install -g @kition/cli
kition kit install scene

node replay.mjs city.steps.json
```

`replay.mjs` copies `blank.kscene` into `replay-workspace/`, opens it in your Scene editor in the
browser (through `kition gateway`), waits for you to press Enter, and then sends the build through
`kition mcp`, one action at a time. You watch the city go up live in the editor; the status bar
says it is being edited by the agent. The whole city takes about two minutes.

To see it as in the video, look through the scene camera (the camera button on the right of the
viewport) and turn on Material shading (the globe button) once the setup has run.

| Option | Default | What it does |
| --- | --- | --- |
| first argument | `city.steps.json` | The command file to play |
| `--workspace <dir>` | `replay-workspace` | Where the scene is written (`city.kscene`, `city 2.kscene`, …) |
| `--delay <ms>` | `0` | A pause after each action, to slow the build down |
| `--no-open` | off | Prints the editor's address instead of opening the browser |
| `KITION` | `kition` | Another `kition` executable to use |

Without an editor open, the same commands build the file headless.

### The video's cursors

The video shows six cursors, one per district. They are the editor's multiplayer presence, driven
by `tools/record.mjs` on the editor's development page (a source build of `kition-scene/web`),
which also records the frames. The installed editor (Scene 0.2.2026122601) shows the same six cursors:
each action starts with `presence.agent {name, color}`, so the editor shows its agent's cursor at
what it builds (KitAgent A20). A Scene without `presence.agent` shows the edits live, without
cursors.

## The command file

`city.steps.json` is the whole city as Kition Scene commands, the same `{command, params}` steps
that `scene_run` takes from an agent over MCP, and that the editor runs from its own menus:

```json
{
  "format": "kition-scene-steps/1",
  "agents": [{ "name": "Agent 1", "color": "#ff5a5f" }, ...],
  "setup": [{ "command": "material.new", "params": { "name": "Asphalt", "baseColor": "#36363a" } }, ...],
  "actions": [
    {
      "agent": 2,
      "phase": "buildings",
      "label": "building-small-c (5, -1) floor 2",
      "at": [5.0, 1.0, 0.65],
      "steps": [
        { "command": "object.addCube", "params": { "name": "T041 Floor 2", "size": 1, "location": [5.0, 1.0, 0.85], "scale": [0.8, 0.8, 0.4] } },
        { "command": "modifier.add", "params": { "object": "T041 Floor 2", "kind": "bevel", "width": 0.02, "segments": 2 } },
        { "command": "material.assign", "params": { "material": "Purple", "objects": ["T041 Floor 2"] } }
      ]
    }
  ],
  "finish": [...]
}
```

- **setup**: materials, sun, sky and camera.
- **actions**: 255 of them, 2,954 building commands in all. Each is one agent's job: the tile or floor
  it builds, where its cursor goes (`at`, in scene metres) and the commands it runs, the first of
  them `presence.agent`, which names the agent for its cursor. The phases run in order:
  ground, roads, buildings, trees, lamps, fountain.
- Each action is one `scene_run` call. In an open editor it runs as the agent's edit, so your
  selection and panels stay as they are.

To build the city without the editor (headless), send `setup`, then every action's `steps`, to
`scene_run` through `kition mcp`.

## How the file was made

`tools/` generates it: `python3 tools/make_steps.py` writes `city.steps.json`.

- `city.py` has a recipe for each of the kit's 15 tiles, made only of Scene primitives.
- `make_steps.py` places them on the 121 cells of `map.json` and splits the work into six
  districts of about the same number of actions.
- `read_map.py` decoded `map.json` from the kit's Godot sample map (`sample map/map.res`), and
  `parts.py` measured the kit's models (each part's palette colour and bounding box).
