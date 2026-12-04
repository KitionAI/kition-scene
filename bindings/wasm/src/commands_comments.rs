//! Comment threads (KitCommon CM-C; `kition_scene_kdm::comments`): `comment.list`, `comment.add`,
//! `comment.reply`, `comment.edit`, `comment.resolve`, `comment.move` and `comment.delete`. A thread
//! is on objects (their records' ids) or on the scene itself. Each write is one transaction of its
//! caller, written as them and dated by the clock unless `created` says otherwise, and one undo
//! step of their scope; it writes only threads, so the scene the view shows stays as it is.

use kition_kit::KitCommand;
use kition_kit::kdm::{OriginKind, UndoScope};
use kition_scene_kdm::comments;
use serde_json::{Value, json};

use crate::SceneDocument;
use crate::params::schema as s;

const ANCHOR: &str = "Where the thread is: { ids: [object id, ...], label? } on objects (the ids of their records, as presence and comment.list give them), or { page: \"scene\", label? } on the whole scene";

fn schema(id: &str) -> Value {
    let thread = || ("id", s::required(s::string("The thread's id (comment.list)")));
    let body = || ("body", s::required(s::string("The comment's text")));
    let anchor = |required: bool| {
        let anchor = json!({ "type": "json", "description": ANCHOR });
        ("anchor", if required { s::required(anchor) } else { anchor })
    };
    let written = || {
        vec![
            ("author", s::string("Who writes it: the caller (only the page's own person names themselves)")),
            ("name", s::string("The author's display name")),
            ("created", s::string("When, ISO 8601 UTC; now when left out")),
        ]
    };
    s::of(match id {
        "comment.list" => vec![
            ("resolved", s::boolean("Only resolved (true) or open (false) threads")),
            ("author", s::string("Only threads with a comment by this principal")),
        ],
        "comment.add" => [vec![anchor(true), body()], written()].concat(),
        "comment.reply" => [vec![thread(), body()], written()].concat(),
        "comment.edit" => {
            vec![thread(), ("comment", s::required(s::string("The comment's id"))), body(), ("author", s::string("Who edits it: its author"))]
        }
        "comment.resolve" => vec![thread(), ("resolved", s::boolean("Resolved (true, when left out) or open again"))],
        "comment.move" => vec![thread(), anchor(true)],
        "comment.delete" => vec![
            thread(),
            ("comment", s::string("One comment of the thread; the whole thread when left out")),
            ("author", s::string("Who deletes the comment: its author")),
        ],
        _ => vec![],
    })
}

const TITLES: &[(&str, &str)] = &[
    ("comment.list", "List Comments"),
    ("comment.add", "Add Comment"),
    ("comment.reply", "Reply to Comment"),
    ("comment.edit", "Edit Comment"),
    ("comment.resolve", "Resolve Comment"),
    ("comment.move", "Move Comment"),
    ("comment.delete", "Delete Comment"),
];

pub fn catalogue(_doc: &SceneDocument) -> Vec<KitCommand> {
    TITLES
        .iter()
        .map(|(id, title)| KitCommand {
            id: (*id).into(),
            title: (*title).into(),
            schema: Some(schema(id)),
            mutates: *id != "comment.list",
            enabled: true,
            ..Default::default()
        })
        .collect()
}

pub fn execute(doc: &mut SceneDocument, command: &str, params: &Value) -> Option<Result<Value, String>> {
    if !TITLES.iter().any(|(id, _)| *id == command) {
        return None;
    }
    Some(if command == "comment.list" { list(doc, params) } else { write(doc, command, params) })
}

/// `comment.list { resolved?, author? }` → `{ threads }`, oldest first.
fn list(doc: &SceneDocument, params: &Value) -> Result<Value, String> {
    let resolved = match params.get("resolved") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err("invalid-params: `resolved` must be true or false".into()),
    };
    let author = match params.get("author") {
        None | Some(Value::Null) => None,
        Some(Value::String(author)) => Some(author.as_str()),
        Some(_) => return Err("invalid-params: `author` must be a string".into()),
    };
    let mut all = comments::list(doc.replica.replica())?;
    if let Some(Value::Array(threads)) = all.get_mut("threads") {
        threads.retain(|thread| {
            resolved.is_none_or(|wanted| thread["resolved"].as_bool().unwrap_or(false) == wanted)
                && author.is_none_or(|author| thread["comments"].as_array().is_some_and(|list| list.iter().any(|c| c["author"] == author)))
        });
    }
    Ok(all)
}

/// A comment write: one transaction of the caller, and one undo step of their scope.
fn write(doc: &mut SceneDocument, command: &str, params: &Value) -> Result<Value, String> {
    let now = crate::clock::now();
    let origin = doc.origin.clone();
    // The page's own person (the host passes who they are as `author`).
    let local = origin.kind == OriginKind::Person && origin.principal == crate::person().principal;
    let caller = comments::Caller { principal: &origin.principal, local, now: &now };
    let title = TITLES.iter().find(|(id, _)| *id == command).map_or(command, |(_, title)| *title);
    let labelled = origin.clone().with_label(title);
    let version = doc.replica.version();
    let answer = doc.replica.record(&labelled, |tx| Ok(comments::write(tx, command, params, &caller)?)).map_err(|error| {
        let text = error.to_string();
        if text.starts_with("not-found") { text } else { format!("invalid-params: {text}") }
    })?;
    if doc.replica.version() != version {
        if let Some(scope) = UndoScope::of(origin.kind) {
            let (depth, grouped) = (doc.replica.undo_depth(scope), doc.replica.in_undo_group());
            doc.history.record(scope, title, crate::rests::Touched::default(), depth, grouped);
        }
        doc.content += 1;
        doc.revision += 1;
    }
    Ok(answer)
}
