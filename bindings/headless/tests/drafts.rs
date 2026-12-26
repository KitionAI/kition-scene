//! The agent's drafts without an open editor (KHP A12 to A15; kition-kits `drafts.rs`, the path
//! `kition mcp` and `kition gateway` take): `kit.json` declares `agent.drafts`, so the kit offers
//! the draft tools, and the `kition-scene` executable holds the draft over the Kit Process
//! Protocol. The draft forks from the file's KDM state (`model.export`, then `model.open`), takes
//! the agent's commands while the file stays as it was, is compared object by object
//! (`model.describe`) with both sides drawn, and is merged (`model.save` of the draft) or
//! discarded; a draft whose file changed since it forked is not merged over that change.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::path::PathBuf;

use common::*;
use kition_kits::tools::{self, CallOptions};
use kition_kits::{KitManager, drafts};
use serde_json::{Value, json};

struct Drafts {
    kits: KitManager,
    workspace: PathBuf,
}

impl Drafts {
    fn new(cubes: usize) -> Self {
        let workspace = std::env::temp_dir().join(format!("kition-scene-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&workspace);
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        std::fs::write(workspace.join(FILE), scene(cubes)).unwrap();
        let kits =
            KitManager::new(Some(workspace.clone()), vec![(kit(), Some(PathBuf::from(env!("CARGO_BIN_EXE_kition-scene"))))]).with_headless_drafts();
        Self { kits, workspace }
    }

    fn file(&self) -> PathBuf {
        self.workspace.join(FILE)
    }

    async fn ok(&self, action: &str, mut input: Value) -> Value {
        input["path"] = json!(FILE);
        match tools::call_as(&self.kits, &format!("scene_{action}"), &input, CallOptions::default(), ME).await {
            Some(Ok(output)) => output.output,
            Some(Err(error)) => panic!("scene_{action}: {}", error.structured()),
            None => panic!("scene_{action} is no tool"),
        }
    }

    /// Moves object `id` up by `dz` metres in the agent's draft.
    /// Raises object `id` by `dz` in the draft: object.transform to where the draft has it, `dz`
    /// higher.
    async fn raise_in_draft(&self, id: &str, dz: f64) -> Value {
        // The draft as it is, or the file when there is no draft yet.
        let mut input = json!({ "draft": true, "path": FILE });
        let seen = match tools::call_as(&self.kits, "scene_inspect", &input, CallOptions::default(), ME).await {
            Some(Ok(output)) => output.output,
            _ => {
                input["draft"] = json!(false);
                self.ok("inspect", input).await
            }
        };
        let at = seen["details"]["objects"].as_array().unwrap().iter().find(|object| object["id"] == id).unwrap()["location"].clone();
        let location = json!([at[0].as_f64().unwrap(), at[1].as_f64().unwrap(), at[2].as_f64().unwrap() + dz]);
        self.ok("run", json!({ "draft": true, "steps": [{ "command": "object.transform", "params": { "ids": [id], "location": location } }] })).await
    }

    async fn compare(&self) -> Value {
        drafts::compare(&self.kits, FILE, true).await.unwrap_or_else(|error| panic!("compare: {}", error.message))
    }
}

fn height(object: &Value) -> f64 {
    object["location"][2].as_f64().unwrap_or_else(|| panic!("a location: {object}"))
}

fn object_named<'a>(details: &'a Value, name: &str) -> &'a Value {
    details["objects"].as_array().unwrap().iter().find(|object| object["name"] == name).unwrap_or_else(|| panic!("no {name} in {details}"))
}

#[test]
fn the_kit_offers_the_draft_tools() {
    let names = tools::tool_names(kit());
    for tool in ["scene_draft_ready", "scene_draft_reopen"] {
        assert!(names.iter().any(|name| name == tool), "{tool} in {names:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_forks_compares_merges_and_discards_through_the_headless_kit() {
    let f = Drafts::new(2);
    let seen = f.ok("inspect", json!({})).await;
    let c0 = typed_ids_by_name(&seen["details"])["C0"].clone();
    let original = std::fs::read(f.file()).unwrap();

    // The agent's edit goes to its draft, a KDM state the headless kit forked; the file is as it was.
    let ran = f.raise_in_draft(&c0, 1.0).await;
    assert_eq!(ran["draft"]["state"], "open", "{ran}");
    assert!(ran["draft"]["version"].as_str().is_some_and(|version| !version.is_empty()), "{ran}");
    assert_eq!(std::fs::read(f.file()).unwrap(), original, "a draft leaves the file as it is");
    let listed = drafts::list(&f.workspace);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["mode"], "kdmState", "the draft is a fork of the file's KDM state: {listed:?}");
    assert_eq!(listed[0]["stale"], false, "{listed:?}");
    let in_draft = f.ok("inspect", json!({ "draft": true })).await;
    assert_eq!(height(object_named(&in_draft["details"], "C0")), 1.0, "{in_draft}");
    assert_eq!(height(object_named(&f.ok("inspect", json!({})).await["details"], "C0")), 0.0, "the file's scene is unchanged");

    // The review: object by object, by the ids inspect lists, with both sides drawn.
    let compared = f.compare().await;
    assert_eq!(compared["mode"], "kdmState", "{compared}");
    assert_eq!(compared["stale"], false, "{compared}");
    assert!(compared.get("diffUnavailable").is_none(), "{compared}");
    assert_eq!(ids(&compared["diff"]["changed"]), std::slice::from_ref(&c0), "{compared}");
    for list in ["created", "deleted"] {
        assert!(compared["diff"][list].as_array().is_none_or(Vec::is_empty), "{list}: {compared}");
    }
    let edits = compared["diff"]["changed"][0]["edits"].to_string();
    assert!(edits.contains("location"), "the move is the change: {compared}");
    for side in ["base", "draft"] {
        assert!(compared["previews"][side].as_str().is_some_and(|png| !png.is_empty()), "the {side} is drawn: {}", compared["previews"]);
        assert!(compared["summary"][side].is_string(), "{compared}");
    }

    // Ready for review, then merged: the file holds the draft, and the draft is gone.
    assert_eq!(f.ok("draft_ready", json!({})).await["state"], "ready");
    assert_eq!(f.compare().await["state"], "ready");
    let merged = drafts::merge(&f.kits, FILE, false, None).await.unwrap_or_else(|error| panic!("merge: {}", error.message));
    assert_eq!(merged["merged"], true, "{merged}");
    assert_eq!(height(&typed_object_on_disk(&f.file(), &c0).unwrap()), 1.0, "the merged file holds the draft's move");
    assert!(drafts::list(&f.workspace).is_empty());
    assert_eq!(height(object_named(&f.ok("inspect", json!({})).await["details"], "C0")), 1.0, "the kit reads the merged file");

    // A discarded draft leaves the file as it is.
    let merged_bytes = std::fs::read(f.file()).unwrap();
    f.raise_in_draft(&c0, 2.0).await;
    let discarded = drafts::discard(&f.kits, FILE).await.unwrap_or_else(|error| panic!("discard: {}", error.message));
    assert_eq!(discarded["discarded"], true, "{discarded}");
    assert_eq!(std::fs::read(f.file()).unwrap(), merged_bytes, "discarding changes nothing in the file");
    assert!(drafts::list(&f.workspace).is_empty());

    // A draft whose file another program changed since it forked is not merged over that change.
    f.raise_in_draft(&c0, 3.0).await;
    colleague(&f.file(), &[("object.rename", json!({ "object": c0, "name": "Renamed" }))]);
    let changed = std::fs::read(f.file()).unwrap();
    let refused = drafts::merge(&f.kits, FILE, false, None).await.expect_err("a stale draft is not merged");
    assert_eq!(refused.code, "stale", "{}", refused.message);
    assert_eq!(std::fs::read(f.file()).unwrap(), changed, "the refused merge leaves the file as it is");
    drafts::discard(&f.kits, FILE).await.unwrap_or_else(|error| panic!("discard: {}", error.message));

    f.kits.shutdown().await;
    let _ = std::fs::remove_dir_all(&f.workspace);
}
