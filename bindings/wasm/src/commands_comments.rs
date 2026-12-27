//! Comment threads (KitCommon CM-C) through the SDK's one implementation (`kition_kit::comments`):
//! `comment.list`, `comment.add`, `comment.reply`, `comment.edit`, `comment.resolve`,
//! `comment.move` and `comment.delete`, with the ids, answers, author and time the SDK gives every
//! kit. The scene gives only its anchor ([`SceneAnchors`]): a thread is on objects or on the scene
//! itself. Each write is one transaction of its caller and one undo step of their scope; it writes
//! only threads, so the scene the view shows stays as it is.

use std::collections::BTreeMap;

use kition_kit::KitCommand;
use kition_kit::comments::{self, Anchors};
use kition_kit::kdm::comment::CommentAnchor;
use kition_kit::kdm::{ObjectId, OriginKind, Tx, UndoScope};
use kition_kit::session::{KitError, Result};
use kition_scene_model::Id;
use serde_json::{Value, json};

use crate::SceneDocument;

/// The most objects one anchor names.
const MAX_ANCHOR_IDS: usize = 100;
/// The longest anchor label, in characters.
const MAX_LABEL: usize = 200;
/// The label a thread on the whole scene reads back with when it was given none (an agent's,
/// usually), so the panel names its place as it does the person's (plan 5.2 D9).
const SCENE_LABEL: &str = "The whole scene";

/// Where a thread may be on a scene: on objects, `{ ids: ["object:<n>", ...], label? }`, pinned
/// at the first object's origin so it follows it; or on the whole scene, `{ page: "scene", label? }`.
/// Stored as the shared `kdm.CommentAnchor`, its `ids` the objects' records. An agent names the
/// objects by their typed ids; the editor (the person) may also give the records' ids, as its
/// presence reads them.
pub(crate) struct SceneAnchors {
    /// Each object's record, by the object's id.
    objects: BTreeMap<Id, ObjectId>,
    agent: bool,
}

impl SceneAnchors {
    pub(crate) fn of(doc: &SceneDocument) -> Self {
        Self { objects: kition_scene_kdm::read::object_ids(doc.kdm_state.kdm_state()), agent: crate::agent::is_agent(doc) }
    }

    /// The object id (`object:<n>`) of a record, as an agent reads it.
    fn typed(&self, record: &str) -> Option<String> {
        self.objects.iter().find(|(_, id)| id.as_str() == record).map(|(key, _)| format!("object:{key}"))
    }
}

fn invalid(message: impl std::fmt::Display) -> KitError {
    KitError::new(format!("invalid-params: {message}"))
}

const FORM: &str = "{ ids: [\"object:<n>\", ...], label? } on objects, or { page: \"scene\", label? } on the whole scene";

impl Anchors for SceneAnchors {
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "description": format!("Where the thread is: {FORM}"),
            "properties": {
                "ids": { "type": "array", "items": { "type": "string" }, "description": "The objects it is about, by id (\"object:<n>\"); it is pinned at the first one" },
                "page": { "type": "string", "enum": ["scene"], "description": "\"scene\": about the whole scene" },
                "label": { "type": "string", "description": "A short label for the place" }
            }
        })
    }

    fn notation(&self) -> String {
        "{ ids?: [\"object:<n>\", ...], page?: \"scene\", label?: string }".to_owned()
    }

    fn check(&self, tx: &Tx<'_>, value: &Value) -> Result<CommentAnchor> {
        let Value::Object(fields) = value else { return Err(invalid(format!("`anchor` is {value}: {FORM}"))) };
        if let Some(key) = fields.keys().find(|key| !matches!(key.as_str(), "ids" | "page" | "label")) {
            return Err(invalid(format!("`anchor.{key}` is no part of a scene's anchor: {FORM}")));
        }
        let is_object = |id: &ObjectId| tx.exists(id) && tx.object_type(id).ok().as_deref() == Some("Object");
        let mut ids: Vec<String> = Vec::new();
        match fields.get("ids") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.len() <= MAX_ANCHOR_IDS => {
                for item in items {
                    let text = item.as_str().unwrap_or_default();
                    let record = match crate::agent::untyped(text).filter(|_| text.starts_with("object:")) {
                        Some(key) => {
                            self.objects.get(&key).cloned().ok_or_else(|| KitError::new(format!("not-found: the scene has no object {text}")))?
                        }
                        None if !self.agent && is_object(&ObjectId::from_string(text)) => ObjectId::from_string(text),
                        None if !self.agent => return Err(KitError::new(format!("not-found: the scene has no object {text}"))),
                        None => {
                            return Err(invalid(format!(
                                "`anchor.ids` holds {item}: an object's id as scene_inspect reads it, \"object:<n>\"; {FORM}"
                            )));
                        }
                    };
                    if !ids.iter().any(|known| known == record.as_str()) {
                        ids.push(record.as_str().to_owned());
                    }
                }
            }
            Some(_) => return Err(invalid(format!("`anchor.ids` is a list of at most {MAX_ANCHOR_IDS} object ids: {FORM}"))),
        }
        let root = kition_scene_kdm::root_id();
        let page = match fields.get("page") {
            None | Some(Value::Null) => None,
            Some(Value::String(page)) if page == root.as_str() => Some(page.clone()),
            Some(other) => return Err(invalid(format!("`anchor.page` is {other}: the scene is \"{}\"; {FORM}", root.as_str()))),
        };
        if ids.is_empty() && page.is_none() {
            return Err(invalid(format!("`anchor` names no object and not the scene: {FORM}")));
        }
        let label = match fields.get("label") {
            None | Some(Value::Null) => None,
            Some(Value::String(label)) if label.chars().count() <= MAX_LABEL => Some(label.clone()).filter(|label| !label.trim().is_empty()),
            Some(other) => return Err(invalid(format!("`anchor.label` is {other}: text of at most {MAX_LABEL} characters"))),
        };
        Ok(CommentAnchor { ids, page, label, ..CommentAnchor::default() })
    }
}

/// The undo step each write makes, by its title.
const TITLES: &[(&str, &str)] = &[
    ("comment.add", "Add Comment"),
    ("comment.reply", "Reply to Comment"),
    ("comment.edit", "Edit Comment"),
    ("comment.resolve", "Resolve Comment"),
    ("comment.move", "Move Comment"),
    ("comment.delete", "Delete Comment"),
];

pub fn catalogue(doc: &SceneDocument) -> Vec<KitCommand> {
    let mut commands = comments::commands(&SceneAnchors::of(doc));
    // A thread whose objects are gone says so (KitCommon CM-C4).
    for command in commands.iter_mut().filter(|command| command.id == "comment.list") {
        if let Some(members) = command
            .output_schema
            .as_mut()
            .and_then(|schema| schema.pointer_mut("/properties/threads/items/properties"))
            .and_then(Value::as_object_mut)
        {
            members.insert(
                "orphaned".into(),
                json!({ "type": "boolean", "description": "True when every object the thread is on is gone from the scene (a thread on the scene never is)." }),
            );
        }
        command.description.push_str(" A thread whose objects are all gone is `orphaned`.");
    }
    commands.extend(kition_kit::comments::navigation_commands());
    commands
}

pub fn execute(doc: &mut SceneDocument, command: &str, params: &Value) -> Option<Result<Value, String>> {
    match command {
        "comment.list" => Some(list(doc, params)),
        "comment.goto" | "comment.next" | "comment.previous" => {
            Some(list(doc, &json!({})).and_then(|listed| comments::navigate(command, params, &listed).map_err(|error| error.to_string())))
        }
        _ if comments::WRITES.contains(&command) => Some(write(doc, command, params)),
        _ => None,
    }
}

/// `comment.list { resolved?, author? }` → `{ threads }`, oldest first; an agent reads an anchor's
/// objects by their typed ids, as it wrote them; a thread on the whole scene given no label reads
/// back labelled "The whole scene".
fn list(doc: &SceneDocument, params: &Value) -> std::result::Result<Value, String> {
    let mut answer = comments::list(doc.kdm_state.kdm_state(), params).map_err(|error| error.to_string())?;
    // A thread whose objects are all gone (and that is not on the scene) is `orphaned`.
    let kdm_state = doc.kdm_state.kdm_state();
    let alive = |id: &str| kdm_state.exists(&ObjectId::from_string(id));
    for thread in answer.get_mut("threads").and_then(Value::as_array_mut).into_iter().flatten() {
        let anchor = thread.get("anchor");
        let on_objects =
            anchor.and_then(|anchor| anchor.get("ids")).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).any(alive);
        let on_scene = anchor.and_then(|anchor| anchor.get("page")).and_then(Value::as_str).is_some_and(alive);
        // A thread on the whole scene without a label is named so.
        let unnamed_scene = anchor.is_some_and(|anchor| {
            anchor.get("page").is_some_and(Value::is_string)
                && anchor.get("ids").and_then(Value::as_array).is_none_or(Vec::is_empty)
                && anchor.get("label").and_then(Value::as_str).is_none_or(|label| label.trim().is_empty())
        });
        if let Some(fields) = thread.as_object_mut() {
            fields.insert("orphaned".into(), Value::Bool(!on_objects && !on_scene));
            if unnamed_scene && let Some(anchor) = fields.get_mut("anchor").and_then(Value::as_object_mut) {
                anchor.insert("label".into(), Value::String(SCENE_LABEL.to_owned()));
            }
        }
    }
    if crate::agent::is_agent(doc) {
        let anchors = SceneAnchors::of(doc);
        for thread in answer.get_mut("threads").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(ids) = thread.get_mut("anchor").and_then(|anchor| anchor.get_mut("ids")).and_then(Value::as_array_mut) {
                for id in ids.iter_mut() {
                    if let Some(typed) = id.as_str().and_then(|record| anchors.typed(record)) {
                        *id = Value::String(typed);
                    }
                }
            }
        }
    }
    Ok(answer)
}

/// A comment write: one transaction of the caller, and one undo step of their scope.
fn write(doc: &mut SceneDocument, command: &str, params: &Value) -> std::result::Result<Value, String> {
    let origin = doc.origin.clone();
    // The session's comment role (KitCommon CM-C12): what the host lets the person do.
    let mut caller = doc.kdm_state.comment_caller(&origin);
    caller.now = crate::clock::now();
    // The page's own person names themselves (`author`); every other person is written as who
    // they are.
    caller.person = origin.kind == OriginKind::Person && origin.principal == crate::person().principal;
    let anchors = SceneAnchors::of(doc);
    let title = TITLES.iter().find(|(id, _)| *id == command).map_or(command, |(_, title)| *title).to_owned();
    let labelled = origin.clone().with_label(title.clone());
    let version = doc.kdm_state.version();
    let answer = doc.kdm_state.record(&labelled, |tx| comments::write(tx, command, params, &caller, &anchors)).map_err(|error| {
        let text = error.to_string();
        // The refusals of kition-sdk's comment commands begin with their reason.
        let reasoned = ["not-found", "invalid-params", "read-only"].iter().any(|reason| text.starts_with(reason));
        if reasoned { text } else { format!("invalid-params: {text}") }
    })?;
    if doc.kdm_state.version() != version {
        if let Some(scope) = UndoScope::of(origin.kind) {
            let (depth, grouped) = (doc.kdm_state.undo_depth(scope), doc.kdm_state.in_undo_group());
            doc.history.record(scope, &title, crate::rests::Touched::default(), depth, grouped);
        }
        doc.content_changed();
        doc.revision += 1;
    }
    Ok(answer)
}
