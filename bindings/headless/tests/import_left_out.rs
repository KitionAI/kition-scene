//! An agent that imports a file is told what of it did not come in, through the kits' MCP server's
//! tools and the `kition-scene` executable.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kits::tools::CallOptions;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_import_answers_what_was_left_out() {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    let points = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\n";
    std::fs::write(fx.workspace.join("Chair.obj"), format!("{points}o Chair\nusemtl Wood\nf 1 2 3\nusemtl Steel\nf 2 4 3\n")).unwrap();
    std::fs::write(fx.workspace.join("Table.obj"), format!("{points}o Table\nusemtl Steel\nf 1 2 3\n")).unwrap();
    let import = |path: &str| json!({ "command": "file.import", "params": { "path": path } });
    let ran = fx.ok("run", json!({ "steps": [import("Chair.obj"), import("Table.obj")] })).await;
    let [chair, table] = ran["completed"].as_array().unwrap().as_slice() else { panic!("two steps: {ran}") };
    let (chair, table) = (chair.to_string(), table.to_string());
    assert!(chair.contains("\"ids\"") && chair.contains("\"warning\"") && chair.contains("Chair shows Wood, not Steel"), "{chair}");
    assert!(table.contains("\"ids\"") && !table.contains("warning"), "{table}");
    fx.shutdown().await;
}
