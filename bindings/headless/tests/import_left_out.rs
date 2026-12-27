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

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_import_answers_which_material_the_edges_take() {
    let fx = Fixture::from_bytes(&scene(0), CallOptions::default());
    let points = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\n";
    std::fs::write(fx.workspace.join("Kite.obj"), format!("{points}o Kite\nusemtl Silk\nf 1 2 3\nusemtl Cord\nl 3 4\n")).unwrap();
    std::fs::write(fx.workspace.join("Flag.obj"), format!("{points}o Flag\nusemtl Silk\nf 1 2 3\nl 3 4\n")).unwrap();
    let import = |path: &str| json!({ "command": "file.import", "params": { "path": path } });
    let ran = fx.ok("run", json!({ "steps": [import("Kite.obj"), import("Flag.obj")] })).await;
    let [kite, flag] = ran["completed"].as_array().unwrap().as_slice() else { panic!("two steps: {ran}") };
    let (kite, flag) = (kite.to_string(), flag.to_string());
    let said = "\"warning\":\"An object here has one material, so its edges without a face show that of its faces: Kite shows Silk, not Cord. ";
    assert!(kite.contains("\"ids\"") && kite.contains(said), "{kite}");
    assert!(flag.contains("\"ids\"") && !flag.contains("warning"), "{flag}");
    fx.shutdown().await;
}
