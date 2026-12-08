//! Comment threads on a scene (KitModel M23, KitCommon CM-C): the shared `CommentThread` and
//! `Comment` objects of `kition_kit::kdm::comment`, beside the scene's content (nothing in the
//! content points at a thread, and the engine's scene does not hold them).
//!
//! A scene anchor is KitCommon's anchor (CM-C3) in two forms:
//! - on objects: `{ ids: [object, ...], label? }`, the `Object` records' ids; the editor pins the
//!   thread at the first object's origin, so it follows the object when it moves;
//! - on the scene: `{ page: "scene", label? }`, the scene's root: a thread about the whole scene,
//!   in the comments panel without a pin.
//!
//! Every write is one transaction of the session: one undo step of whoever wrote it. A comment is
//! written as its caller ([`Caller`]); only its author changes its text.

use kition_kit::kdm::comment::{self, CommentAnchor, NewComment};
use kition_kit::kdm::{ObjectId, Replica, Tx};
use serde_json::{Value, json};

/// The longest comment, in characters.
pub const MAX_BODY: usize = 10_000;
/// The longest anchor label and display name, in characters.
pub const MAX_LABEL: usize = 200;
/// The most objects one anchor names.
pub const MAX_ANCHOR_IDS: usize = 100;

/// The commands that write threads.
pub const WRITES: &[&str] = &["comment.add", "comment.reply", "comment.edit", "comment.resolve", "comment.move", "comment.delete"];

/// Who runs a comment command and when.
pub struct Caller<'a> {
    /// The caller's principal: a comment is written as them.
    pub principal: &'a str,
    /// The page's own person, whose principal the host knows and passes as `author`.
    pub local: bool,
    /// Now, ISO 8601 UTC, for a comment written without `created`.
    pub now: &'a str,
}

type Result<T> = std::result::Result<T, String>;

fn opt_str<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

/// Runs comment command `id` in the transaction; answers what it wrote.
pub fn write(tx: &mut Tx<'_>, id: &str, params: &Value, caller: &Caller<'_>) -> Result<Value> {
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    let kdm = |error: kition_kit::kdm::KdmError| error.to_string();
    match id {
        "comment.add" => {
            let anchor = anchor(tx, params.get("anchor"))?;
            let new = new_comment(params, caller)?;
            let (thread, first) = comment::add_thread(tx, &anchor, &new).map_err(kdm)?;
            Ok(json!({ "thread": thread.as_str(), "comment": first.as_str() }))
        }
        "comment.reply" => {
            let thread = thread(tx, params)?;
            let new = new_comment(params, caller)?;
            let id = comment::reply(tx, &thread, &new).map_err(kdm)?;
            Ok(json!({ "thread": thread.as_str(), "comment": id.as_str() }))
        }
        "comment.edit" => {
            let thread = thread(tx, params)?;
            let comment = own_comment(tx, &thread, params)?;
            let body = body(params)?;
            let who = author(params, caller)?;
            let written = tx.get(&comment, "author").ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default();
            if written != who {
                return Err(format!("the comment is {written:?}'s; only its author changes it"));
            }
            let length = tx.text_len(&comment, "body").map_err(kdm)?;
            if length > 0 {
                tx.text_delete(&comment, "body", 0, length).map_err(kdm)?;
            }
            tx.text_insert(&comment, "body", 0, &body).map_err(kdm)?;
            Ok(json!({ "thread": thread.as_str(), "comment": comment.as_str() }))
        }
        "comment.resolve" => {
            let thread = thread(tx, params)?;
            let resolved = match params.get("resolved") {
                None | Some(Value::Null) => true,
                Some(Value::Bool(resolved)) => *resolved,
                Some(_) => return Err("`resolved` must be true or false".into()),
            };
            comment::set_resolved(tx, &thread, resolved).map_err(kdm)?;
            Ok(json!({ "thread": thread.as_str(), "resolved": resolved }))
        }
        "comment.move" => {
            let thread = thread(tx, params)?;
            let anchor = anchor(tx, params.get("anchor"))?;
            tx.set(&thread, "anchor", serde_json::to_value(&anchor).map_err(|error| error.to_string())?).map_err(kdm)?;
            Ok(json!({ "thread": thread.as_str() }))
        }
        "comment.delete" => {
            let thread = thread(tx, params)?;
            match opt_str(params, "comment")? {
                Some(_) => {
                    let comment = own_comment(tx, &thread, params)?;
                    comment::delete_comment(tx, &thread, &comment).map_err(kdm)?;
                }
                None => comment::delete_thread(tx, &thread).map_err(kdm)?,
            }
            Ok(json!({ "thread": thread.as_str() }))
        }
        other => Err(format!("{other} is not a comment command")),
    }
}

/// The threads, oldest first, as `comment.list` answers them: `{ threads: [{ id, anchor, resolved,
/// orphaned, comments: [{ id, author, name?, body, created }] }] }`. A thread whose objects are all
/// gone (and that is not on the scene) is `orphaned`.
pub fn list(replica: &Replica) -> Result<Value> {
    let threads = comment::threads(replica).map_err(|error| error.to_string())?;
    let alive = |id: &str| replica.exists(&ObjectId::from_string(id));
    let out: Vec<Value> = threads
        .into_iter()
        .map(|thread| {
            let anchor = thread.anchor();
            let orphaned = anchor.as_ref().is_none_or(|anchor| !anchor.ids.iter().any(|id| alive(id)) && !anchor.page.as_deref().is_some_and(alive));
            json!({
                "id": thread.id.as_str(),
                "anchor": thread.anchor,
                "resolved": thread.resolved,
                "orphaned": orphaned,
                "comments": thread.comments.iter().map(|c| {
                    let mut comment = json!({ "id": c.id.as_str(), "author": c.author, "body": c.body });
                    if let Some(fields) = comment.as_object_mut() {
                        if let Some(name) = &c.name {
                            fields.insert("name".into(), json!(name));
                        }
                        if let Some(created) = &c.created {
                            fields.insert("created".into(), json!(created));
                        }
                    }
                    comment
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "threads": out }))
}

/// The thread `id` names.
fn thread(tx: &Tx<'_>, params: &Value) -> Result<ObjectId> {
    let id = ObjectId::from_string(opt_str(params, "id")?.ok_or("`id` must be a comment thread's id")?);
    if !tx.exists(&id) || tx.object_type(&id).ok().as_deref() != Some(comment::COMMENT_THREAD_TYPE) {
        return Err(format!("not-found: no comment thread {}", id.as_str()));
    }
    Ok(id)
}

/// The comment `comment` names, one of `thread`'s.
fn own_comment(tx: &Tx<'_>, thread: &ObjectId, params: &Value) -> Result<ObjectId> {
    let id = ObjectId::from_string(opt_str(params, "comment")?.ok_or("`comment` must be a comment's id")?);
    let listed = tx.list_items(thread, "comments").map_err(|error| error.to_string())?;
    if !tx.exists(&id) || !listed.contains(&id) {
        return Err(format!("not-found: no comment {} in thread {}", id.as_str(), thread.as_str()));
    }
    Ok(id)
}

fn body(params: &Value) -> Result<String> {
    let body = opt_str(params, "body")?.ok_or("`body` must be the comment's text")?;
    if body.trim().is_empty() {
        return Err("`body` is empty".into());
    }
    if body.chars().count() > MAX_BODY {
        return Err(format!("`body` is longer than {MAX_BODY} characters"));
    }
    Ok(body.to_owned())
}

/// Whom a comment is written as: the caller. The page's own person names themselves (`author`);
/// any other caller cannot write as someone else.
fn author(params: &Value, caller: &Caller<'_>) -> Result<String> {
    match opt_str(params, "author")? {
        Some(author) if caller.local || author == caller.principal => Ok(author.to_owned()),
        Some(author) => Err(format!("author {author:?} is not the caller ({}); a comment is written as its caller", caller.principal)),
        None => Ok(caller.principal.to_owned()),
    }
}

fn new_comment(params: &Value, caller: &Caller<'_>) -> Result<NewComment> {
    let body = body(params)?;
    let author = author(params, caller)?;
    let name = match opt_str(params, "name")? {
        Some(name) if name.chars().count() > MAX_LABEL => return Err(format!("`name` is longer than {MAX_LABEL} characters")),
        Some(name) if !name.trim().is_empty() => Some(name.to_owned()),
        _ => None,
    };
    let created = Some(opt_str(params, "created")?.unwrap_or(caller.now).to_owned());
    Ok(NewComment { author, name, body, created })
}

/// A scene anchor (see the module): objects, or the scene itself.
fn anchor(tx: &Tx<'_>, value: Option<&Value>) -> Result<CommentAnchor> {
    let Some(Value::Object(fields)) = value else {
        return Err("`anchor` must be { ids, label? } or { page: \"scene\", label? }".into());
    };
    if let Some(key) = fields.keys().find(|key| !matches!(key.as_str(), "ids" | "page" | "label")) {
        return Err(format!("`anchor.{key}` is not part of a scene anchor (ids, page, label)"));
    }
    let is_object = |id: &ObjectId| tx.exists(id) && tx.object_type(id).ok().as_deref() == Some("Object");
    let mut ids: Vec<String> = Vec::new();
    match fields.get("ids") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_ANCHOR_IDS {
                return Err(format!("`anchor.ids` names more than {MAX_ANCHOR_IDS} objects"));
            }
            for item in items {
                let id = item.as_str().ok_or("`anchor.ids` must hold object ids (strings)")?;
                if !is_object(&ObjectId::from_string(id)) {
                    return Err(format!("not-found: no object {id}"));
                }
                if !ids.iter().any(|known| known == id) {
                    ids.push(id.to_owned());
                }
            }
        }
        Some(_) => return Err("`anchor.ids` must be a list of object ids".into()),
    }
    let root = crate::root_id();
    let page = match fields.get("page") {
        None | Some(Value::Null) => None,
        Some(Value::String(page)) if page == root.as_str() => Some(page.clone()),
        Some(Value::String(page)) => return Err(format!("not-found: `anchor.page` is the scene (\"{}\"), not {page}", root.as_str())),
        Some(_) => return Err("`anchor.page` must be the scene's id".into()),
    };
    if ids.is_empty() && page.is_none() {
        return Err("`anchor` names no object and not the scene".into());
    }
    let label = match fields.get("label") {
        None | Some(Value::Null) => None,
        Some(Value::String(label)) if label.chars().count() > MAX_LABEL => {
            return Err(format!("`anchor.label` is longer than {MAX_LABEL} characters"));
        }
        Some(Value::String(label)) => Some(label.clone()).filter(|label| !label.trim().is_empty()),
        Some(_) => return Err("`anchor.label` must be a string".into()),
    };
    Ok(CommentAnchor { ids, page, label, ..CommentAnchor::default() })
}
