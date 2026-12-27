//! Follow the caret through character operations, including rebased local typing. Two equal
//! letters on either side of the caret have distinct origins, even after a cold checkpoint.
use kition_kit::kdm::live_port::LiveRequest;
use kition_kit::session::Damage;
use serde_json::Value;

use crate::{SceneDocument, commands_curve::ShapeSession};

#[derive(Clone, Copy)]
struct Splice {
    index: usize,
    insert: usize,
    delete: usize,
}

fn splices(bytes: &[u8], id: &str) -> Option<Vec<Splice>> {
    let batch: Value = serde_json::from_slice(bytes).ok()?;
    let mut result = Vec::new();
    for change in batch.get("changes")?.as_array()? {
        for op in change["ops"].as_array()? {
            if op["id"] != id || op["field"] != "text" {
                continue;
            }
            let (insert, delete) = match op["op"].as_str()? {
                "textInsert" => (op["text"].as_str()?.chars().count(), 0),
                "textDelete" => (0, usize::try_from(op["count"].as_u64()?).ok()?),
                _ => continue,
            };
            result.push(Splice { index: usize::try_from(op["index"].as_u64()?).ok()?, insert, delete });
        }
    }
    Some(result)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Letter {
    Base(usize),
    Local(usize),
    Remote(usize),
}

fn apply(letters: &mut Vec<Letter>, ops: &[Splice], identity: fn(usize) -> Letter) -> Option<()> {
    let mut inserted = 0;
    for op in ops {
        let end = op.index.checked_add(op.delete)?;
        if end > letters.len() {
            return None;
        }
        letters.splice(op.index..end, (inserted..inserted + op.insert).map(identity));
        inserted += op.insert;
    }
    Some(())
}

struct Anchor {
    id: String,
    at: usize,
    length: usize,
    pending: Vec<Splice>,
    incoming: Vec<Splice>,
}

impl Anchor {
    fn capture(doc: &SceneDocument, bytes: &[u8]) -> Option<Self> {
        let Some(ShapeSession::Text(edit)) = &doc.session.shape else { return None };
        let id = kition_scene_kdm::read::object_ids(doc.kdm_state.kdm_state()).remove(&edit.object)?;
        let incoming = splices(bytes, id.as_str())?;
        if incoming.is_empty() {
            return None;
        }
        let pending = splices(&doc.kdm_state.export_live().ok()?, id.as_str())?;
        let length = doc.kdm_state.kdm_state().text(&id, "text").ok()?.chars().count();
        Some(Self { id: id.to_string(), at: edit.caret, length, pending, incoming })
    }

    fn position(&self, new_pending: &[Splice]) -> Option<usize> {
        let mut length = self.length;
        for op in self.pending.iter().rev() {
            length = length.checked_sub(op.insert)?.checked_add(op.delete)?;
        }
        let mut fresh: Vec<_> = (0..length).map(Letter::Base).collect();
        let mut old = fresh.clone();
        apply(&mut old, &self.pending, Letter::Local)?;
        apply(&mut fresh, &self.incoming, Letter::Remote)?;
        apply(&mut fresh, new_pending, Letter::Local)?;
        let indices: std::collections::HashMap<_, _> = fresh.iter().enumerate().map(|(i, c)| (c, i)).collect();
        // Stay just before the first surviving character to the right, or at the end.
        Some(old.get(self.at..)?.iter().find_map(|key| indices.get(key).copied()).unwrap_or(fresh.len()))
    }
}

impl SceneDocument {
    pub(crate) fn import_live(&mut self, request: LiveRequest) -> Result<Damage, String> {
        let anchor = match &request {
            LiveRequest::Receive(_, bytes, _) => Anchor::capture(self, bytes),
            _ => None,
        };
        let damage = request.through(|key| self.kdm_state.import_changes(key).map_err(|e| e.to_string()), str::to_owned)?;
        if damage != Damage::None {
            self.follow_remote();
            self.saved.stepped(self.kdm_state.kdm_state());
            if let Some(anchor) = anchor
                && let Some(ShapeSession::Text(edit)) = &mut self.session.shape
                && let Some(pending) = self.kdm_state.export_live().ok().and_then(|b| splices(&b, &anchor.id))
                && let Some(at) = anchor.position(&pending)
            {
                edit.caret = at;
            }
        }
        Ok(damage)
    }
}
