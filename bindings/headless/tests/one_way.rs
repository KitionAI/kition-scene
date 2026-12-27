//! One way per thing (the agent interface standard, kition-sdk `docs/standards/agent-interface.md`,
//! tests T1-T6), through the `kition-scene` executable and the kits' MCP server's tools, as an
//! agent drives them:
//!
//! - The guide's start section stays within 3,500 characters, and every example in the guide runs
//!   as written from a new scene; the start example also runs with `basis` on every write.
//! - Each command offered lists the members it takes in one form: written so they are taken; an
//!   editor's spelling (a name, a number, digits, a point, `{x, y, z}`, `#rrggbb`, `[r, g, b]`, a
//!   step's `on` or `at.time`, `objects`, `pick`) is refused, saying the one form, and nothing runs.
//! - Each command kept for a person is refused, naming the kept way.
//! - What an agent reads of an object, written back as it is read, changes nothing.
//! - Two runs of two steps with `basis` are not refused on any scene of the corpus.
//! - A scene of the corpus opened and saved keeps its entries and its object ids.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kition_kit::KitDocument;
use kition_kits::tools::{self, CallOptions, KitToolError, KitToolOutput};
use kition_kits::{KitDefinition, KitManager};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const MANIFEST: &str = include_str!("../../../kit.json");
const GUIDE: &str = include_str!("../../../agent/guide.md");
const AGENT: &str = "agent-one-way";

fn kit() -> &'static KitDefinition {
    KitDefinition::from_manifest_text(MANIFEST).unwrap()
}

/// `agent.editorOnly`: each key with what an agent uses instead.
fn closed() -> Vec<(String, String)> {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["agent"]["editorOnly"].as_object().unwrap().iter().map(|(key, instead)| (key.clone(), instead.as_str().unwrap().to_owned())).collect()
}

/// The scenes of the corpus: the conformance fixtures, the example and the cases' inputs.
fn corpus() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["conformance", "examples/city-build"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|extension| extension == "kscene") {
                files.push(path);
            }
        }
    }
    for case in ["scene.agent.recover/inside-out", "scene.agent.context/three-objects-one-run", "scene.agent.conversation/modifier-stack"] {
        for entry in std::fs::read_dir(root.join("cases").join(case).join("input")).unwrap() {
            files.push(entry.unwrap().path());
        }
    }
    files.sort();
    assert!(files.len() >= 15, "the corpus: {files:?}");
    files
}

/// A workspace served by the kits' MCP server's tools, with the `kition-scene` executable.
struct Workspace {
    kits: KitManager,
    dir: PathBuf,
}

impl Workspace {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kition-scene-one-way-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let kits = KitManager::new(Some(dir.clone()), vec![(kit(), Some(PathBuf::from(env!("CARGO_BIN_EXE_kition-scene"))))]);
        Self { kits, dir }
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.dir.join(name), bytes).unwrap();
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(name)).unwrap()
    }

    async fn call(&self, tool: &str, input: &Value) -> Result<KitToolOutput, KitToolError> {
        tools::call_as(&self.kits, tool, input, CallOptions::default(), AGENT).await.unwrap_or_else(|| panic!("{tool} is no tool"))
    }

    async fn ok(&self, tool: &str, input: Value) -> Value {
        self.call(tool, &input).await.map(|output| output.output).unwrap_or_else(|error| panic!("{tool} {input}: {}", error.structured()))
    }

    /// The refusal's message: the call must not run.
    async fn refused(&self, tool: &str, input: Value) -> String {
        match self.call(tool, &input).await {
            Ok(output) => panic!("{tool} {input} ran: {}", output.output),
            Err(error) => error.message,
        }
    }

    /// One `scene_run` of one step that is refused: the message.
    async fn refused_step(&self, path: &str, command: &str, params: Value) -> String {
        self.refused("scene_run", json!({ "path": path, "steps": [{ "command": command, "params": params }] })).await
    }

    /// The scene as the agent reads it, and its revision.
    async fn inspect(&self, path: &str) -> (Value, String) {
        let seen = self.ok("scene_inspect", json!({ "path": path })).await;
        (seen["details"].clone(), seen["revision"].as_str().unwrap().to_owned())
    }

    /// The parameters `scene_commands` lists for `command`, or `None` when it does not list it.
    async fn listed(&self, path: &str, command: &str) -> Option<Value> {
        let answer = self.ok("scene_commands", json!({ "path": path, "query": command })).await;
        answer["commands"].as_array().unwrap().iter().find(|listed| listed["id"] == command).map(|listed| listed["params"].clone())
    }

    async fn close(self) {
        self.kits.shutdown().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn members(schema: &Value) -> BTreeSet<String> {
    schema["properties"].as_object().map(|properties| properties.keys().cloned().collect()).unwrap_or_default()
}

/// The object `id` of an agent's read.
fn object<'a>(details: &'a Value, id: &str) -> &'a Value {
    details["objects"].as_array().unwrap().iter().find(|object| object["id"] == id).unwrap_or_else(|| panic!("no {id} in {details}"))
}

/// The id of the object named `name` in an agent's read.
fn id_named(details: &Value, name: &str) -> String {
    details["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

// The guide.

/// The start section, trimmed.
fn start() -> &'static str {
    let from = GUIDE.find("<!-- agent-start -->").unwrap() + "<!-- agent-start -->".len();
    let to = GUIDE.find("<!-- /agent-start -->").unwrap();
    GUIDE[from..to].trim()
}

/// Each `json` block of the guide: its calls (`<tool> <input>`), in order.
fn examples() -> Vec<Vec<(String, Value)>> {
    fn finish(text: &mut String, calls: &mut Vec<(String, Value)>) {
        let call = std::mem::take(text);
        if call.trim().is_empty() {
            return;
        }
        let (tool, input) = call.trim().split_once(' ').unwrap_or_else(|| panic!("a call is `<tool> <input>`: {call}"));
        let input = serde_json::from_str(input).unwrap_or_else(|error| panic!("{tool}'s input is JSON ({error}): {input}"));
        calls.push((tool.to_owned(), input));
    }
    let mut blocks = Vec::new();
    for block in GUIDE.split("```json").skip(1) {
        let block = block.split("```").next().unwrap();
        let (mut calls, mut text) = (Vec::new(), String::new());
        for line in block.lines() {
            if line.starts_with("scene_") {
                finish(&mut text, &mut calls);
                text = line.to_owned();
            } else {
                text.push('\n');
                text.push_str(line);
            }
        }
        finish(&mut text, &mut calls);
        blocks.push(calls);
    }
    blocks
}

#[test]
fn the_start_section_stays_within_its_budget() {
    let length = start().chars().count();
    assert!(length <= 3_500, "the start section is {length} characters");
    for said in ["object:3", "`id`", "`ids`", "rgbFloat", "`frame`", "`as`", "\"$name\"", "basis", "worldLocation", "relative to\nthe parent"] {
        assert!(start().contains(said), "the start section says `{said}`");
    }
    for gone in ["scene_batch", "#rrggbb", "\"on\"", "object.add", "pick"] {
        assert!(!GUIDE.contains(gone), "the guide no longer teaches `{gone}`");
    }
}

/// The guide teaches what an agent can call: every command it names is the agent's, and it names
/// every one of them.
#[test]
fn the_guide_names_the_agents_commands_and_no_other() {
    let named: BTreeSet<&str> = GUIDE.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).map(|word| word.trim_matches('.')).collect();
    let closed: Vec<String> = closed().into_iter().map(|(key, _)| key).filter(|key| named.contains(key.as_str())).collect();
    assert!(closed.is_empty(), "the guide names commands closed to agents: {closed:?}");
    let missing: Vec<&str> = kition_scene_kit::kept_commands().filter(|command| !named.contains(command)).collect();
    assert!(missing.is_empty(), "the guide leaves out commands an agent has: {missing:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_example_in_the_guide_runs_as_written() {
    let blocks = examples();
    assert!(!blocks.is_empty());
    assert_eq!(blocks[0][0].0, "scene_create", "the start section's example starts from a new scene");
    for (n, calls) in blocks.iter().enumerate() {
        let ws = Workspace::new(&format!("example-{n}"));
        for (tool, input) in calls {
            let got = ws.ok(tool, input.clone()).await;
            match tool.as_str() {
                "scene_run" => {
                    let steps = input["steps"].as_array().unwrap();
                    assert_eq!(got["completed"].as_array().map(Vec::len), Some(steps.len()), "example {n}: every step ran: {got}");
                }
                "scene_export" => {
                    let to = input["to"].as_str().unwrap();
                    assert!(ws.bytes(to).starts_with(b"\x89PNG"), "example {n}: {to} is written");
                }
                _ => {}
            }
        }
        // What the start example says it makes.
        if n == 0 {
            let (details, _) = ws.inspect("Shelf.kscene").await;
            let top = id_named(&details, "Top");
            let ball = object(&details, &id_named(&details, "Ball"));
            assert_eq!(ball["parent"], json!(top), "{ball}");
            assert!(ball["modifiers"][0]["id"].as_str().unwrap().starts_with("modifier:"), "{ball}");
            assert!(object(&details, &top)["material"].as_str().unwrap().starts_with("material:"));
            let keys = details["animation"]["channels"].as_array().unwrap();
            let location = keys.iter().find(|channel| channel["id"] == ball["id"] && channel["property"] == "location").unwrap();
            assert_eq!(location["keys"][1], json!({ "frame": 24, "value": [0.0, 0.0, 2.5], "interpolation": "bezier" }), "{location}");
            let oak = details["materials"].as_array().unwrap().iter().find(|material| material["name"] == "Oak").unwrap();
            assert_eq!(oak["baseColor"], json!({ "rgbFloat": [0.45, 0.28, 0.12] }));
        }
        ws.close().await;
    }
}

/// The start section's example with `basis` on every write, as its step 2 says (each `scene_run`
/// given the `revision` the call before it answered): no step is refused, the makes included.
#[tokio::test(flavor = "multi_thread")]
async fn the_start_example_runs_with_basis() {
    let calls = examples().remove(0);
    let ws = Workspace::new("example-basis");
    let mut revision: Option<String> = None;
    for (tool, input) in calls {
        let mut input = input;
        if tool == "scene_run" {
            let basis = match &revision {
                Some(revision) => revision.clone(),
                None => ws.inspect(input["path"].as_str().unwrap()).await.1,
            };
            input["basis"] = json!(basis);
        }
        let got = ws.ok(&tool, input.clone()).await;
        if tool == "scene_run" {
            let steps = input["steps"].as_array().unwrap();
            assert_eq!(got["completed"].as_array().map(Vec::len), Some(steps.len()), "every step ran with basis: {got}");
        }
        revision = got["revision"].as_str().map(str::to_owned).or(revision);
    }
    ws.close().await;
}

// The commands offered and their written forms.

/// The editor's spellings no command offers an agent.
const EDITORS: [&str; 7] = ["object", "objects", "pick", "elements", "index", "rename", "scope"];

/// Section 4 of the standard: the agent check is an allow-list.
#[test]
fn every_engine_command_is_in_exactly_one_of_the_agents_set_the_shared_list_or_editor_only() {
    let doc = SceneDocument::create("Plan.kscene", 320, 180).unwrap();
    let closed: BTreeSet<String> = closed().into_iter().map(|(key, _)| key).filter(|key| !key.contains('#')).collect();
    // The SDK's shared list: closed to agents by default, beside the kit's editorOnly.
    let shared: BTreeSet<String> = ["file.inspect", "file.render", "file.export"].map(str::to_owned).into();
    let kept: BTreeSet<String> = kition_scene_kit::kept_commands().map(str::to_owned).collect();
    for command in doc.commands() {
        let lists = [kept.contains(&command.id), shared.contains(&command.id), closed.contains(&command.id)];
        assert_eq!(lists.iter().filter(|listed| **listed).count(), 1, "{}: in the agent's set, the shared list, editorOnly: {lists:?}", command.id);
    }
    let all: BTreeSet<String> = doc.commands().into_iter().map(|command| command.id).collect();
    for listed in kept.iter().chain(&closed) {
        assert!(all.contains(listed), "{listed} is no command of the kit");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_command_offered_lists_its_members_in_one_form_and_takes_them() {
    let doc = SceneDocument::create("Plan.kscene", 320, 180).unwrap();
    let closed: Vec<String> = closed().into_iter().map(|(key, _)| key).collect();
    let by_default = ["file.inspect", "file.render", "file.export"];
    let offered: BTreeSet<String> =
        doc.commands().into_iter().map(|command| command.id).filter(|id| !closed.contains(id) && !by_default.contains(&id.as_str())).collect();
    let kept: BTreeSet<String> = kition_scene_kit::kept_commands().map(str::to_owned).collect();
    assert_eq!(offered, kept, "the commands an agent is offered are the kept ones");

    let ws = Workspace::new("written-forms");
    ws.ok("scene_create", json!({ "path": "Plan.kscene" })).await;
    for id in &kept {
        if id.starts_with("comment.") {
            continue;
        }
        let params = ws.listed("Plan.kscene", id).await.unwrap_or_else(|| panic!("{id} is listed"));
        let listed = members(&params);
        for editor in EDITORS {
            assert!(!listed.contains(editor), "{id} lists the editor's `{editor}`: {listed:?}");
        }
    }
    // Each command with the members it lists, written in their one form: taken.
    let (details, _) = ws.inspect("Plan.kscene").await;
    let cube = id_named(&details, "Cube");
    let made = ws
        .ok(
            "scene_run",
            json!({ "path": "Plan.kscene", "steps": [
                { "command": "material.new", "params": { "name": "Glass", "baseColor": { "rgbFloat": [0.2, 0.4, 0.9], "alpha": 0.5 }, "metallic": 0.1, "roughness": 0.05, "emission": { "rgbFloat": [2, 1, 0] }, "emissionStrength": 1.5, "transmission": 1, "ior": 1.45, "alphaMode": "blend" }, "as": "glass" },
                { "command": "mesh.add", "params": { "shape": "cone", "radius1": 1, "radius2": 0.2, "depth": 2, "vertices": 12, "fill": "ngon", "name": "Cone", "location": [3, 0, 1], "rotation": [0, 0, 45], "scale": [1, 1, 2], "parent": cube, "material": "$glass" }, "as": "cone" },
                { "command": "light.add", "params": { "lightKind": "spot", "color": { "rgbFloat": [1, 0.9, 0.8] }, "power": 800, "radius": 0.2, "spotSize": 40, "location": [0, -4, 4], "rotation": [45, 0, 0], "scale": [1, 1, 1], "name": "Key", "parent": cube }, "as": "key" },
                { "command": "camera.add", "params": { "lens": 0.035, "location": [0, -8, 2], "rotation": [80, 0, 0], "name": "Side" }, "as": "side" },
                { "command": "empty.add", "params": { "size": 0.5, "location": [0, 0, 3], "name": "Aim" }, "as": "aim" },
                { "command": "curve.add", "params": { "shape": "circle", "radius": 2, "location": [0, 0, 0], "name": "Ring", "material": "$glass" } },
                { "command": "text.add", "params": { "text": "Hi", "fontSize": 0.5, "extrude": 0.05, "location": [0, 0, 2], "name": "Label" } },
                { "command": "lattice.add", "params": { "resolution": { "u": 2, "v": 2, "w": 3 }, "location": [0, 0, 0], "name": "Cage" } },
                { "command": "object.set", "params": { "ids": ["$cone"], "name": "Spike", "hidden": false, "lineArt": "exclude", "smooth": true, "smoothAngle": 30, "material": "$glass" } },
                { "command": "object.transform", "params": { "ids": ["$cone"], "location": [3, 1, 1], "rotation": [10, 0, 45], "scale": [1, 1, 1.5] } },
                { "command": "object.parent", "params": { "ids": ["$cone"], "parent": null } },
                { "command": "object.lookAt", "params": { "id": "$side", "target": [0, 0, 1] } },
                { "command": "object.setCamera", "params": { "id": "$side" } },
                { "command": "edit.duplicate", "params": { "ids": ["$aim"], "delta": [1, 0, 0] } },
                { "command": "modifier.add", "params": { "id": cube, "kind": "bevel", "width": 0.1, "segments": 2 } },
                { "command": "mesh.extrude", "params": { "id": "$cone", "faces": [0], "distance": 0.2 } },
                { "command": "animation.setKey", "params": { "id": "$key", "property": "power", "frame": 1, "value": 500, "interpolation": "linear" } },
                { "command": "animation.setKey", "params": { "id": "$key", "property": "color", "frame": 1, "value": { "rgbFloat": [1, 0.9, 0.8] } } },
                { "command": "animation.setKey", "params": { "id": "$glass", "property": "baseColor", "frame": 10, "value": { "rgbFloat": [1, 0, 0] } } },
                { "command": "animation.setKey", "params": { "id": "$aim", "property": "hidden", "frame": 5, "value": true } },
                { "command": "animation.deleteKey", "params": { "id": "$aim", "property": "hidden", "frame": 5 } },
                { "command": "camera.move", "params": { "id": "$side", "start": 1, "preset": "pushIn", "target": cube } },
                { "command": "object.drop", "params": { "ids": ["$aim"], "start": 1, "height": 1 } }
            ]}),
        )
        .await;
    let answers: Vec<&Value> = made["completed"].as_array().unwrap().iter().map(|step| &step["result"]).collect();
    assert!(answers[0]["id"].as_str().unwrap().starts_with("material:"), "{:?}", answers[0]);
    for made in &answers[1..8] {
        assert!(made["id"].as_str().unwrap().starts_with("object:"), "a made object answers its id: {made}");
        assert_eq!(made.as_object().unwrap().len(), 1, "{made}");
    }
    assert_eq!(answers[13]["ids"].as_array().unwrap().len(), 1, "{:?}", answers[13]);
    assert!(answers[14]["id"].as_str().unwrap().starts_with("modifier:"), "{:?}", answers[14]);
    let (details, _) = ws.inspect("Plan.kscene").await;
    let spike = object(&details, answers[1]["id"].as_str().unwrap());
    assert_eq!(spike["name"], "Spike");
    assert!(spike.get("parent").is_none(), "{spike}");
    assert_eq!(object(&details, answers[2]["id"].as_str().unwrap())["light"]["color"], json!({ "rgbFloat": [1.0, 0.9, 0.8] }));
    assert_eq!(details["camera"], answers[3]["id"]);

    // An editor's spelling: refused, saying the one form; nothing runs.
    let before = ws.bytes("Plan.kscene");
    let refusals: Vec<(&str, Value, &str)> = vec![
        // A bare number is refused by the SDK's type check before the kit (its message does not
        // quote the id's form yet: an SDK item).
        ("object.transform", json!({ "ids": [1], "location": [0, 0, 0] }), "expected a string"),
        ("object.transform", json!({ "ids": ["Cube"], "location": [0, 0, 0] }), "\"object:<n>\""),
        ("object.transform", json!({ "ids": ["1"], "location": [0, 0, 0] }), "\"object:<n>\""),
        ("object.transform", json!({ "ids": [cube], "location": { "x": 0, "y": 0, "z": 0 } }), "[x, y, z]"),
        ("object.transform", json!({ "objects": [cube], "location": [0, 0, 0] }), "`ids`"),
        ("object.transform", json!({ "pick": [0, 0, 0], "location": [0, 0, 0] }), "`ids`"),
        ("object.transform", json!({ "location": [0, 0, 0] }), "`ids` is required"),
        ("light.add", json!({ "color": "#ff0000" }), "rgbFloat"),
        ("light.add", json!({ "color": [1, 0, 0] }), "rgbFloat"),
        ("material.set", json!({ "id": "Glass", "roughness": 1 }), "\"material:<n>\""),
        ("mesh.extrude", json!({ "elements": { "object": cube, "faces": [0] } }), "`id`"),
        ("modifier.set", json!({ "id": cube, "index": 0, "width": 0.2 }), "`index`"),
        ("animation.setKey", json!({ "id": cube, "property": "location", "frame": 1.5, "value": [0, 0, 0] }), "a whole number"),
        ("camera.move", json!({ "id": answers[3]["id"], "preset": "pushIn", "target": cube }), "`start` is required"),
        ("object.parent", json!({ "ids": [cube], "parent": "Camera" }), "\"object:<n>\""),
    ];
    let mut unsaid = Vec::new();
    for (command, params, says) in refusals {
        let refused = ws.refused_step("Plan.kscene", command, params.clone()).await;
        if !refused.contains(says) {
            unsaid.push(format!("{command} {params}: says {says}: {refused}"));
        }
    }
    assert!(unsaid.is_empty(), "{}", unsaid.join("\n"));
    let on = ws
        .refused(
            "scene_run",
            json!({ "path": "Plan.kscene", "steps": [{ "command": "object.set", "params": { "ids": [cube], "hidden": true }, "on": [cube] }] }),
        )
        .await;
    assert!(on.contains("`on`"), "{on}");
    let at = ws
        .refused("scene_run", json!({ "path": "Plan.kscene", "steps": [{ "command": "object.set", "params": { "ids": [cube], "hidden": true }, "at": { "time": 1 } }] }))
        .await;
    assert!(at.contains("at.time") || at.contains("time"), "{at}");
    assert_eq!(ws.bytes("Plan.kscene"), before, "nothing a refused call wrote");
    ws.close().await;
}

// Closed commands.

#[tokio::test(flavor = "multi_thread")]
async fn each_command_kept_for_a_person_is_refused_naming_the_kept_way() {
    let ws = Workspace::new("closed");
    ws.ok("scene_create", json!({ "path": "Plan.kscene" })).await;
    let before = ws.bytes("Plan.kscene");
    let closed = closed();
    assert!(closed.len() > 250, "the person's commands, by family: {}", closed.len());
    for (key, instead) in closed.iter().filter(|(key, _)| !key.contains('#')) {
        let refused = ws.refused_step("Plan.kscene", key, json!({})).await;
        assert!(refused.contains("is the editor's, not an agent's") && refused.contains(instead.as_str()), "{key}: {refused}");
    }
    // A parameter kept for a person: refused, naming the agent's way.
    for (key, instead) in closed.iter().filter(|(key, _)| key.contains('#')) {
        let (command, parameter) = key.split_once('#').unwrap();
        let refused = ws.refused_step("Plan.kscene", command, json!({ parameter: "agent" })).await;
        assert!(refused.contains("is the editor's, not an agent's parameter") && refused.contains(instead.as_str()), "{key}: {refused}");
    }
    assert_eq!(ws.bytes("Plan.kscene"), before);
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_retimes_by_id() {
    let ws = Workspace::new("retime-by-id");
    let path = "Range.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let listed = members(&ws.listed(path, "frame.range").await.unwrap());
    assert!(listed.contains("ids") && !listed.contains("objects"));
    let (details, _) = ws.inspect(path).await;
    let cube = id_named(&details, "Cube");
    let ran = ws
        .ok(
            "scene_run",
            json!({ "path":path, "steps":[
                {"command":"frame.range","params":{"start":1,"end":24}},
                {"command":"animation.setKey","params":{"id":cube,"frame":5,"property":"location","value":[0,0,1]}},
                {"command":"frame.range","params":{"ids":[cube],"scale":2,"start":1,"end":48}}
            ]}),
        )
        .await;
    assert_eq!(ran["completed"].as_array().unwrap().len(), 3);
    let (details, _) = ws.inspect(path).await;
    let track = details["animation"]["channels"].as_array().unwrap().iter().find(|track| track["id"] == cube).unwrap();
    assert_eq!(track["keys"][0]["frame"], 9);
    let before = ws.bytes(path);
    for bad in [json!({"objects":[cube],"scale":2}), json!({"scale":2}), json!({"ids":[cube]}), json!({"ids":["Cube"],"scale":2})] {
        let mut params = bad;
        params["start"] = json!(1);
        params["end"] = json!(48);
        ws.refused_step(path, "frame.range", params).await;
        assert_eq!(ws.bytes(path), before);
    }
    ws.close().await;
}

// What is read, written back.

#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_reads_written_back_changes_nothing() {
    let ws = Workspace::new("read-write");
    ws.ok("scene_create", json!({ "path": "Plan.kscene" })).await;
    let (details, _) = ws.inspect("Plan.kscene").await;
    let cube = id_named(&details, "Cube");
    let ran = ws
        .ok(
            "scene_run",
            json!({ "path": "Plan.kscene", "steps": [
                { "command": "material.new", "params": { "name": "Paint", "baseColor": { "rgbFloat": [0.8, 0.1, 0.1] }, "emission": { "rgbFloat": [0.5, 0.5, 0] } }, "as": "paint" },
                { "command": "object.set", "params": { "ids": [cube], "material": "$paint" } },
                { "command": "modifier.add", "params": { "id": cube, "kind": "array", "count": 3, "relativeOffset": [1.2, 0, 0] } },
                { "command": "animation.setKey", "params": { "id": cube, "property": "location", "frame": 1, "value": [0, 0, 0] } },
                { "command": "animation.setKey", "params": { "id": cube, "property": "location", "frame": 12, "value": [0, 0, 2] } }
            ]}),
        )
        .await;
    assert_eq!(ran["completed"].as_array().unwrap().len(), 5);
    let (details, _) = ws.inspect("Plan.kscene").await;
    let light = id_named(&details, "Light");
    let camera = id_named(&details, "Camera");
    let read_cube = object(&details, &cube).clone();
    let modifier = read_cube["modifiers"][0].clone();
    let material = details["materials"].as_array().unwrap().iter().find(|material| material["name"] == "Paint").unwrap().clone();
    let material_id = material["id"].clone();
    let key = details["animation"]["channels"].as_array().unwrap().iter().find(|channel| channel["id"] == json!(cube)).unwrap()["keys"][1].clone();
    let mut light_read = object(&details, &light)["light"].clone();
    light_read["id"] = json!(light);
    let mut camera_read = object(&details, &camera)["camera"].clone();
    camera_read["id"] = json!(camera);
    let steps = json!([
        { "command": "object.transform", "params": { "ids": [cube], "location": read_cube["location"], "rotation": read_cube["rotation"], "scale": read_cube["scale"] } },
        { "command": "mesh.setGeometry", "params": { "id": cube, "positions": read_cube["mesh"]["positions"], "faces": read_cube["mesh"]["faces"], "smooth": read_cube["mesh"]["smooth"] } },
        { "command": "modifier.set", "params": modifier },
        { "command": "material.set", "params": material },
        { "command": "light.set", "params": light_read },
        { "command": "camera.set", "params": camera_read },
        { "command": "animation.setKey", "params": { "id": cube, "property": "location", "frame": key["frame"], "value": key["value"], "interpolation": key["interpolation"] } }
    ]);
    for step in steps.as_array().unwrap() {
        ws.ok("scene_run", json!({ "path": "Plan.kscene", "steps": [step] })).await;
    }
    let (after, _) = ws.inspect("Plan.kscene").await;
    assert_eq!(after["objects"], details["objects"], "the objects read the same");
    assert_eq!(after["materials"], details["materials"], "the materials read the same");
    assert_eq!(after["animation"]["channels"], details["animation"]["channels"], "the keys read the same");
    assert!(after["materials"].as_array().unwrap().iter().any(|material| material["id"] == material_id));
    ws.close().await;
}

// Two steps with basis on the corpus.

#[tokio::test(flavor = "multi_thread")]
async fn two_runs_of_two_steps_with_basis_are_not_refused_on_the_corpus() {
    for file in corpus() {
        let ws = Workspace::new("basis");
        ws.put("Scene.kscene", &std::fs::read(&file).unwrap());
        let (details, revision) = ws.inspect("Scene.kscene").await;
        let first = details["objects"][0].clone();
        let ran = ws
            .call(
                "scene_run",
                &json!({ "path": "Scene.kscene", "basis": revision, "steps": [
                    { "command": "mesh.add", "params": { "shape": "cube", "size": 0.5, "location": [0, 0, 9] }, "as": "box" },
                    { "command": "object.transform", "params": { "ids": ["$box"], "location": [0, 1, 9] } }
                ]}),
            )
            .await
            .unwrap_or_else(|error| panic!("{}: {}", file.display(), error.structured()));
        let revision = ran.output["revision"].as_str().unwrap().to_owned();
        let ran = ws
            .call(
                "scene_run",
                &json!({ "path": "Scene.kscene", "basis": revision, "steps": [
                    { "command": "object.transform", "params": { "ids": [first["id"]], "location": first["location"] } },
                    { "command": "object.set", "params": { "ids": [first["id"]], "hidden": first.get("hidden").and_then(Value::as_bool).unwrap_or(false) } }
                ]}),
            )
            .await;
        assert!(ran.is_ok(), "{}: {}", file.display(), ran.err().map(|error| error.structured()).unwrap_or_default());
        ws.close().await;
    }
}

/// Each kept write that names no object (a make, the world, the render settings, the frame range,
/// a new thread, an import) runs as one step with `basis` on every scene of the corpus: Kition's
/// guard never refuses it as a write that holds nothing. (A make mints its new id in its writer's
/// own entry of the scene root's register of issued ids, `keys.<slot>`, which no other writer
/// writes.)
#[tokio::test(flavor = "multi_thread")]
async fn each_kept_write_that_names_no_object_runs_with_basis_on_the_corpus() {
    const OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let steps = [
        ("mesh.add", json!({ "shape": "cube", "location": [0, 0, 9] })),
        ("light.add", json!({ "lightKind": "point", "location": [0, 0, 5] })),
        ("camera.add", json!({ "location": [0, -9, 2] })),
        ("empty.add", json!({})),
        ("curve.add", json!({ "shape": "bezier" })),
        ("text.add", json!({})),
        ("lattice.add", json!({})),
        ("material.new", json!({ "name": "Oak" })),
        ("light.studio", json!({ "target": [0, 0, 0] })),
        ("world.set", json!({ "strength": 0.5 })),
        ("render.set", json!({ "width": 640 })),
        ("frame.range", json!({ "start": 1, "end": 48, "fps": 24 })),
        ("comment.add", json!({ "anchor": { "page": "scene" }, "body": "Look here" })),
        ("file.import", json!({ "path": "Tri.obj" })),
    ];
    let mut refused = Vec::new();
    for file in corpus() {
        let ws = Workspace::new("names-nothing");
        ws.put("Scene.kscene", &std::fs::read(&file).unwrap());
        ws.put("Tri.obj", OBJ.as_bytes());
        for (command, params) in &steps {
            let (_, revision) = ws.inspect("Scene.kscene").await;
            let ran = ws
                .call("scene_run", &json!({ "path": "Scene.kscene", "basis": revision, "steps": [{ "command": command, "params": params }] }))
                .await;
            if let Err(error) = ran {
                let name = file.file_name().unwrap().to_string_lossy().into_owned();
                refused.push(format!("{name} {command}: {}", error.structured()["error"]["message"]));
            }
        }
        ws.close().await;
    }
    assert!(refused.is_empty(), "{} refused:\n{}", refused.len(), refused.join("\n"));
}

/// Two steps with `basis` that edit faces of a mesh: one an earlier run made, and one of a scene of
/// the corpus. Kition plans the steps' premises on a copy of the scene, which holds the meshes'
/// faces as the scene does.
#[tokio::test(flavor = "multi_thread")]
async fn two_steps_with_basis_edit_the_faces_of_a_mesh_made_earlier_and_of_a_corpus_mesh() {
    let edit = |id: &Value| {
        json!([
            { "command": "mesh.extrude", "params": { "id": id, "faces": [0], "distance": 0.25 } },
            { "command": "mesh.inset", "params": { "id": id, "faces": [1], "thickness": 0.05 } }
        ])
    };
    let faces = |details: &Value, id: &Value| object(details, id.as_str().unwrap())["mesh"]["faces"].as_array().map_or(0, Vec::len);
    let files = corpus();
    // A mesh an earlier run made.
    let ws = Workspace::new("mesh-basis");
    ws.put("Scene.kscene", &std::fs::read(&files[0]).unwrap());
    ws.ok("scene_run", json!({ "path": "Scene.kscene", "steps": [{ "command": "mesh.add", "params": { "shape": "cube", "size": 1, "name": "Pillar", "location": [0, 0, 7] } }] }))
        .await;
    let (details, revision) = ws.inspect("Scene.kscene").await;
    let pillar = json!(id_named(&details, "Pillar"));
    let before = faces(&details, &pillar);
    ws.ok("scene_run", json!({ "path": "Scene.kscene", "basis": revision, "steps": edit(&pillar) })).await;
    let (details, _) = ws.inspect("Scene.kscene").await;
    assert!(faces(&details, &pillar) > before, "the made mesh's faces: {before} before, {} after", faces(&details, &pillar));
    ws.close().await;
    // A mesh of the corpus, as the file holds it.
    let mut edited = 0;
    for file in &files {
        let ws = Workspace::new("corpus-mesh-basis");
        ws.put("Scene.kscene", &std::fs::read(file).unwrap());
        let (details, revision) = ws.inspect("Scene.kscene").await;
        let mesh =
            details["objects"].as_array().unwrap().iter().find(|object| object["mesh"]["faces"].as_array().is_some_and(|faces| faces.len() >= 2));
        if let Some(mesh) = mesh {
            let id = mesh["id"].clone();
            let before = faces(&details, &id);
            ws.ok("scene_run", json!({ "path": "Scene.kscene", "basis": revision, "steps": edit(&id) })).await;
            let (details, _) = ws.inspect("Scene.kscene").await;
            assert!(faces(&details, &id) > before, "{}: {before} faces before, {} after", file.display(), faces(&details, &id));
            edited += 1;
        }
        ws.close().await;
    }
    assert!(edited > 0, "the corpus has a mesh whose faces an agent reads");
}

// Opened and saved unchanged.

/// A `.kscene` package's entries, by name.
fn entries(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_owned(), content)
        })
        .collect()
}

#[test]
fn a_scene_of_the_corpus_opened_and_saved_keeps_its_entries_and_ids() {
    for file in corpus() {
        let bytes = std::fs::read(&file).unwrap();
        let doc = SceneDocument::open("Scene.kscene", &bytes).unwrap();
        let saved = doc.save_package().unwrap();
        let (was, now) = (entries(&bytes), entries(&saved));
        assert_eq!(was.keys().collect::<Vec<_>>(), now.keys().collect::<Vec<_>>(), "{}: no entry more or less", file.display());
        assert_eq!(was.get("content.json"), now.get("content.json"), "{}: the content, its ids among it, is as it was", file.display());
        let reopened = SceneDocument::open("Scene.kscene", &saved).unwrap();
        let ids =
            |doc: &SceneDocument| doc.inspect().unwrap()["objects"].as_array().unwrap().iter().map(|object| object["id"].clone()).collect::<Vec<_>>();
        assert_eq!(ids(&reopened), ids(&doc), "{}", file.display());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_material_with_its_user_count_goes_back_unchanged() {
    let ws = Workspace::new("material-users");
    let path = "Material.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (before, basis) = ws.inspect(path).await;
    let material = &before["materials"][0];
    assert_eq!(material["users"], 1);
    let step = json!({ "command": "material.set", "params": material });
    ws.ok("scene_run", json!({ "path": path, "basis": basis, "steps": [step] })).await;
    let (after, revision) = ws.inspect(path).await;
    assert_eq!(revision, basis);
    assert_eq!(after["materials"], before["materials"]);

    let edit = json!({ "command": "material.set", "params": { "id": material["id"], "users": 99, "roughness": 0.25 } });
    ws.ok("scene_run", json!({ "path": path, "basis": revision, "steps": [edit] })).await;
    let (edited, _) = ws.inspect(path).await;
    assert_eq!(edited["materials"][0]["users"], 1);
    assert_eq!(edited["materials"][0]["roughness"], 0.25);
    let error = ws.refused_step(path, "material.set", json!({ "id": material["id"], "users": -1 })).await;
    assert!(error.contains("users") && error.contains("-1"), "{error}");
    // A count is a whole number, however it is written.
    let whole = json!({ "command": "material.set", "params": { "id": material["id"], "users": 1.0, "roughness": 0.5 } });
    ws.ok("scene_run", json!({ "path": path, "steps": [whole] })).await;
    ws.close().await;
}

/// The surface is clipped away at every alpha below 1, so the last digit of it counts.
#[tokio::test(flavor = "multi_thread")]
async fn a_material_just_short_of_opaque_goes_back_unchanged() {
    let ws = Workspace::new("material-alpha");
    let path = "Material.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (before, _) = ws.inspect(path).await;
    let id = &before["materials"][0]["id"];
    let color = json!({ "rgbFloat": [0.5, 0.25, 0.125], "alpha": 0.9999995 });
    let clipped = json!({ "id": id, "baseColor": color, "alphaMode": "clip", "alphaCutoff": 1 });
    ws.ok("scene_run", json!({ "path": path, "steps": [{ "command": "material.set", "params": clipped }] })).await;
    let (read, basis) = ws.inspect(path).await;
    assert_eq!(read["materials"][0]["baseColor"], color);
    let step = json!({ "command": "material.set", "params": read["materials"][0] });
    ws.ok("scene_run", json!({ "path": path, "basis": basis, "steps": [step] })).await;
    let (after, revision) = ws.inspect(path).await;
    assert_eq!((after["materials"].clone(), revision), (read["materials"].clone(), basis));
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_material_creation_leaves_the_selected_surface_alone() {
    let ws = Workspace::new("spare-material");
    let path = "Deck.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (before, basis) = ws.inspect(path).await;
    let made = ws
        .ok(
            "scene_run",
            json!({ "path": path, "basis": basis, "steps": [
        { "command": "material.new", "params": { "name": "Enamel" } }
    ] }),
        )
        .await;
    let (after, _) = ws.inspect(path).await;
    assert_eq!(before["objects"], after["objects"]);
    let id = &made["completed"][0]["result"]["id"];
    assert!(id.as_str().unwrap().starts_with("material:"));
    assert!(after["materials"].as_array().unwrap().iter().any(|m| m["id"] == *id && m["users"] == 0));
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_key_edits_remove_exactly_the_named_frames_and_property() {
    let ws = Workspace::new("remove-keys");
    let path = "Rotor.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (details, basis) = ws.inspect(path).await;
    let id = id_named(&details, "Cube");
    ws.ok(
        "scene_run",
        json!({ "path": path, "basis": basis, "steps": [
        { "command": "animation.setKey", "params": { "id": id, "property": "rotation", "frame": 1, "value": [0, 0, 0] } },
        { "command": "animation.setKey", "params": { "id": id, "property": "rotation", "frame": 10, "value": [0, 0, 180] } },
        { "command": "animation.setKey", "params": { "id": id, "property": "rotation", "frame": 25, "value": [0, 0, 720] } },
        { "command": "animation.setKey", "params": { "id": id, "property": "location", "frame": 10, "value": [0, 0, 1] } }
    ] }),
    )
    .await;
    let (_, basis) = ws.inspect(path).await;
    let one = ws
        .ok(
            "scene_run",
            json!({ "path": path, "basis": basis, "steps": [
        { "command": "animation.deleteKey", "params": { "id": id, "property": "rotation", "frame": 10 } }
    ] }),
        )
        .await;
    assert_eq!(one["completed"][0]["result"]["deleted"], 3);
    let (mid, basis) = ws.inspect(path).await;
    let rotation = mid["animation"]["channels"].as_array().unwrap().iter().find(|c| c["property"] == "rotation").unwrap();
    assert_eq!(rotation["keys"].as_array().unwrap().len(), 2);
    assert_eq!(rotation["keys"][0]["frame"], 1);
    assert_eq!(rotation["keys"][1]["frame"], 25);
    ws.ok(
        "scene_run",
        json!({ "path": path, "basis": basis, "steps": [
        { "command": "animation.deleteKey", "params": { "id": id, "property": "rotation" } }
    ] }),
    )
    .await;
    let (after, _) = ws.inspect(path).await;
    assert_eq!(after["animation"]["channels"].as_array().unwrap().len(), 1);
    assert_eq!(after["animation"]["channels"][0]["property"], "location");
    assert_eq!(after["animation"]["channels"][0]["keys"][0]["frame"], 10);
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_key_edits_address_the_material_even_without_users() {
    let ws = Workspace::new("material-keys");
    let path = "Meter.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (details, basis) = ws.inspect(path).await;
    let cube = id_named(&details, "Cube");
    let made = ws
        .ok(
            "scene_run",
            json!({ "path": path, "basis": basis, "steps": [
        { "command": "material.new", "params": { "name": "Lamp" }, "as": "lamp" },
        { "command": "object.set", "params": { "ids": [cube], "material": null } },
        { "command": "animation.setKey", "params": { "id": "$lamp", "property": "baseColor", "frame": 3, "value": { "rgbFloat": [1, 0, 0] } } },
        { "command": "animation.setKey", "params": { "id": "$lamp", "property": "baseColor", "frame": 8, "value": { "rgbFloat": [0, 1, 0] } } }
    ] }),
        )
        .await;
    let id = &made["completed"][0]["id"];
    let (before, basis) = ws.inspect(path).await;
    let error = ws
        .refused_step(path, "animation.setKey", json!({ "id": id, "property": "baseColor", "frame": 3, "value": { "rgbFloat": [1, "bad", 0, 0] } }))
        .await;
    assert!(error.contains("rgbFloat"), "{error}");
    assert_eq!(ws.inspect(path).await.0["animation"], before["animation"]);
    let removed = ws
        .ok(
            "scene_run",
            json!({ "path": path, "basis": basis, "steps": [
        { "command": "animation.deleteKey", "params": { "id": id, "property": "baseColor", "frame": 3 } },
        { "command": "animation.deleteKey", "params": { "id": id, "property": "baseColor" } }
    ] }),
        )
        .await;
    assert_eq!(removed["completed"][0]["result"]["deleted"], 4);
    assert_eq!(ws.inspect(path).await.0["animation"]["channels"], json!([]));
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_radiance_survives_a_guarded_studio_setup_and_keying() {
    let ws = Workspace::new("radiance");
    let path = "Studio.kscene";
    ws.ok("scene_create", json!({ "path": path })).await;
    let (_, basis) = ws.inspect(path).await;
    let warm = json!({ "rgbFloat": [4.0, 1.5, 0.25] });
    let cool = json!({ "rgbFloat": [0.25, 1.5, 4.0] });
    let made = ws
        .ok(
            "scene_run",
            json!({ "path": path, "basis": basis, "steps": [
        { "command": "world.set", "params": { "color": warm } },
        { "command": "light.add", "params": { "lightKind": "area", "color": warm }, "as": "key" },
        { "command": "material.new", "params": { "name": "Indicator", "emission": warm } }
    ] }),
        )
        .await;
    let (before, basis) = ws.inspect(path).await;
    let key = made["completed"][1]["id"].as_str().unwrap();
    assert_eq!(made["completed"][1]["result"]["id"], key);
    let material = &made["completed"][2]["result"]["id"];
    assert!(material.as_str().unwrap().starts_with("material:"));
    assert_eq!(before["world"]["color"], warm);
    assert_eq!(object(&before, key)["light"]["color"], warm);
    let lamp = before["materials"].as_array().unwrap().iter().find(|m| m["id"] == *material).unwrap();
    assert_eq!(lamp["emission"], warm);
    ws.ok(
        "scene_run",
        json!({ "path": path, "basis": basis, "steps": [
        { "command": "light.set", "params": { "id": key, "color": cool } },
        { "command": "animation.setKey", "params": { "id": key, "property": "color", "frame": 1, "value": cool } },
        { "command": "animation.setKey", "params": { "id": key, "property": "color", "frame": 25, "value": warm } }
    ] }),
    )
    .await;
    let (after, _) = ws.inspect(path).await;
    assert_eq!(object(&after, key)["light"]["color"], cool);
    assert_eq!(after["animation"]["channels"][0]["keys"][1]["value"], warm);
    ws.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn export_camera_movie_through_host() {
    let ws = Workspace::new("camera-movie");
    let path = "Shot.kscene";
    ws.ok("scene_create", json!({"path":path})).await;
    let saved = ws.bytes(path);
    ws.put("Shot.mp4", b"keep");
    ws.ok("scene_export", json!({"path":path,"to":"Shot.mp4","options":{"scale":0.1,"start":1,"end":3}})).await;
    assert_eq!(ws.bytes("Shot.mp4"), b"keep");
    let movie = ws.bytes("Shot 2.mp4");
    assert_eq!(&movie[4..8], b"ftyp");
    assert!(movie.windows(4).any(|w| w == b"avc1"));
    ws.refused("scene_export", json!({"path":path,"to":"Bad.mp4","options":{"start":4,"end":1}})).await;
    assert!(!ws.dir.join("Bad.mp4").exists());
    assert_eq!(ws.bytes(path), saved);
    ws.close().await;
}
