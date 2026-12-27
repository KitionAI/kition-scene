//! The seven comment commands as an agent runs them, in every kit alike (KitCommon CM-C2a), through
//! kition-sdk's shared contract (`kition_headless::comments_ready`) against the backend
//! `kition-scene` serves: a thread on an object, moved to another, and `orphaned` once its object is
//! gone (case `scene.review.comments/agent`).
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::Path;
use std::sync::Arc;

use kition_headless::comments_ready::{self, CommentPlace, CommentPlaces, Comments, Orphan, Selection};
use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_kit::KitDocument;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

const MANIFEST: &str = include_str!("../../../kit.json");

/// The cube and the lamp of `conformance/basic.kscene`: the ids an agent names them by, and their
/// records' ids, as the editor does.
const CUBE: [&str; 2] = ["object:2", "aaa7138d-517a-753a-9c1d-ab0dc49b47e2"];
const LAMP: [&str; 2] = ["object:3", "79e2d06f-1b89-7718-9cad-eb128c6d24aa"];

fn kit() -> Headless<SceneDocument> {
    let info = KitInfo::from_manifest(MANIFEST, kition_scene_kit::SANDBOXED, kition_scene_kit::EDITOR_STATE).unwrap();
    Headless::<SceneDocument>::with_kdm_state_port(info)
        .with_file_identity(FileIdentity::Embedded(Arc::new(kition_scene::SceneFiles)))
        .with_document_data()
}

fn places() -> CommentPlaces {
    let on = |[agent, editor]: [&str; 2], label: &str| {
        let anchor = |id: &str| json!({ "ids": [id], "label": label });
        CommentPlace { editor: Some(anchor(editor)), ..CommentPlace::new(anchor(agent)) }
    };
    CommentPlaces {
        anchor: on(CUBE, "On the cube"),
        elsewhere: on(LAMP, "On the lamp"),
        orphan: Orphan::After(vec![("edit.delete".to_owned(), json!({ "ids": [CUBE[0]] }))]),
    }
}

/// Selects what an anchor is on as the person does in the editor.
fn select(doc: &mut SceneDocument, anchor: &Value) -> Result<(), String> {
    let id = |record: &Value| {
        [CUBE, LAMP].into_iter().find(|[_, editor]| record == editor).and_then(|[agent, _]| agent.strip_prefix("object:")?.parse::<u64>().ok())
    };
    let ids = anchor["ids"].as_array().into_iter().flatten().map(|record| id(record).ok_or_else(|| format!("no object {record}")));
    doc.execute("select.objects", json!({ "objects": ids.collect::<Result<Vec<_>, _>>()? })).map(drop)
}

#[test]
fn an_agents_comments_are_as_in_every_kit() {
    // As the executable: packages that carry their assets.
    kition_scene_kit::saves_packages(true);
    let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let comments = Comments {
        file: "basic.kscene",
        places: |_| Ok(places()),
        select: Selection::By(select),
        role: |doc: &mut SceneDocument, role| doc.session_mut().set_comment_role(role),
        undoes: true,
    };
    if let Err(failures) = comments_ready::check(MANIFEST, repo, kit, comments) {
        panic!("{failures:#?}");
    }
}
