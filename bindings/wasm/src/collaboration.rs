//! Live editor state: the scene graph supplies the host with durable identities and the
//! viewport supplies the geometry. Neither set of answers writes to the KDM state.
use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use kition_kit::kdm::asset::asset_hash_of;
use kition_kit::kdm::{ActorId, ObjectId};
use kition_scene_kdm::{read, root_id};
use kition_scene_model::{Id, ObjectData, Scene};
use serde_json::{Value, json};

use crate::commands_curve::ShapeSession;
use crate::{SceneDocument, commands, params, rests};

const OBJECTS: &str = "scene.objects";
/// Whether `command` acts on the editor state it is given with no table rule of its own: a
/// transform's and a mode's steps, the agent's preview, a pointer event.
fn implicit(command: &str) -> bool {
    command.starts_with("modal.") || command.starts_with("mode.") || command == "object.previewTransform" || command == "pointer"
}
/// Lease scopes as pages and, for an object scope, its id.
type Scopes = BTreeSet<(String, Option<String>)>;
/// The page of comment threads' leases.
const COMMENTS: &str = "comments";

impl SceneDocument {
    /// Importing a batch updates the basis of in-flight previews as well as the displayed
    /// scene. Cancel and confirm must both start from the latest agreed remote changes.
    pub(crate) fn follow_remote(&mut self) {
        let frame = self.scene.animation.timeline.frame;
        let mut fresh = self.kdm_state.model().stored.clone();
        kition_scene_kdm::ids::allocate(self.kdm_state.kdm_state(), self.actor(), &mut fresh);
        fresh.go_to_frame(frame as f32);
        if let Some(ShapeSession::Text(edit)) = self.session.shape.as_mut()
            && let (Some(before), Some(after)) = (body(&self.scene, edit.object), body(&fresh, edit.object))
        {
            edit.caret = follow_caret(before, after, edit.caret);
        }
        let selected = self.session.editor.selected.clone();
        let mut preview = selected.clone();
        // A duplicate modal has objects minted locally that are still absent from the KDM state.
        let copies = self.modal.as_ref().is_some_and(|modal| modal.duplicates());
        let survives = selected.iter().all(|id| fresh.object(*id).is_ok() || copies);
        let mut carry_data = false;
        if survives {
            if let Some(modal) = &mut self.modal {
                modal.refresh_basis(&fresh);
                carry_data = self.session.mode != crate::Mode::Object || self.session.shape.is_some() || self.session.rig.is_some();
            }
            if let Some(step) = &mut self.field_preview {
                preview = self.scene.objects.iter().filter(|o| step.scene.object(o.id).is_ok_and(|b| b != *o)).map(|o| o.id).collect();
                step.scene = fresh.clone();
            }
        } else {
            self.field_preview = None;
            self.modal = None;
        }
        let stroke = self.refresh_stroke_basis(&fresh);
        if let Some(object) = stroke {
            preview = vec![object];
            carry_data = true;
        }
        if self.modal.is_some() || self.field_preview.is_some() || stroke.is_some() {
            for id in preview {
                let Ok(local) = self.scene.object(id) else { continue };
                if let Ok(object) = fresh.object_mut(id) {
                    object.location = local.location;
                    object.rotation = local.rotation;
                    object.scale = local.scale;
                    if carry_data {
                        object.data = local.data.clone();
                    }
                } else if copies {
                    fresh.objects.push(local.clone());
                    fresh.allocator = self.scene.allocator;
                }
            }
        }
        self.tool.check_anchor(&self.scene, &fresh);
        self.scene = fresh;
        self.tidy_session();
        self.content += 1;
        self.touched();
    }

    fn records(&self) -> BTreeMap<Id, (String, String)> {
        let kdm_state = self.kdm_state.kdm_state();
        let mut records = BTreeMap::new();
        for (ty, list) in [("Object", OBJECTS), ("Material", "scene.materials"), ("NodeGroup", "scene.nodeGroups"), ("Node", "scene.nodes")] {
            for id in kdm_state.objects_of_type(ty) {
                if let Some(key) = kdm_state.get(&id, "key").ok().and_then(|v| v.as_u64()).and_then(|i| Id::try_from(i).ok()) {
                    records.insert(key, (list.into(), id.as_str().into()));
                }
            }
        }
        records
    }

    /// Raw batches may address owned records, bind newly created ids and change the context
    /// between commands. Ask the model on a private fork what the entire request writes.
    fn batch_scopes(&self, request: &Value) -> Result<Value, String> {
        if request["ops"].as_array().is_none_or(Vec::is_empty) {
            return Ok(json!([]));
        }
        let mut scopes = self.written_scopes(request)?.map_err(|e| e.to_string())?;
        self.expand_containers(&mut scopes);
        Ok(scope_values(scopes))
    }

    /// What `request` writes, run on a private fork of the KDM state (the trial run): the scope of
    /// every existing record it changes. `Ok(Err(..))` when the request itself fails there (it
    /// writes nothing then); `Err` with `unplanned:` when it changes a record no scope covers, so
    /// the editor refuses the edit rather than write it uncoordinated (lease gap L4).
    fn written_scopes(&self, request: &Value) -> Result<Result<Scopes, Value>, String> {
        let blobs = self.blobs.fork();
        let fork = self.kdm_state.fork(ActorId::random(), Box::new(blobs.clone())).map_err(|e| e.to_string())?;
        let mut draft = Self::attach(fork, blobs, self.session.editor.clone());
        draft.session = self.session.clone();
        let start = draft.kdm_state.version();
        if let Err(error) = kition_kit::session::model::session_batch(&mut draft, request, false) {
            return Ok(Err(error.to_json()));
        }
        let bytes = draft.kdm_state.export_changes(&start).map_err(|e| e.to_string())?;
        let batch: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let mut scopes = BTreeSet::new();
        let kdm_state = self.kdm_state.kdm_state();
        let owners = self.record_owners();
        for op in batch.get("changes").and_then(Value::as_array).into_iter().flatten().flat_map(|c| c["ops"].as_array().into_iter().flatten()) {
            let Some(id) = op["id"].as_str() else { continue };
            let id = ObjectId::from_string(id.to_owned());
            if !kdm_state.exists(&id) || op["field"] == "text" {
                continue;
            }
            if id == root_id() {
                let Some(field) = op["field"].as_str() else { continue };
                if field == "keys" {
                    continue;
                }
                if op["op"] == "listMove" {
                    scopes.insert((format!("scene.{field}"), None));
                } else if op["op"] != "listInsert" && op["op"] != "listRemove" {
                    scopes.insert(("scene".into(), Some(format!("scene.{field}"))));
                }
            } else if let Some((page, owner)) = owners.get(&id) {
                scopes.insert((page.clone(), Some(owner.to_string())));
            } else {
                return Err(format!("unplanned: the edit changes {id}, which no lease scope covers"));
            }
        }
        Ok(Ok(scopes))
    }

    // Top-level assets have independent ids. Stack entries belong to the object, material
    // or action containing them. Shader nodes have their own ids within the group's page.
    fn record_owners(&self) -> BTreeMap<ObjectId, (String, ObjectId)> {
        let kdm_state = self.kdm_state.kdm_state();
        let mut owners = BTreeMap::new();
        for field in ["objects", "materials", "images", "nodeGroups", "actions", "keyingSets"] {
            for id in kdm_state.list(&root_id(), field).unwrap_or_default() {
                owners.insert(id.clone(), (format!("scene.{field}"), id.clone()));
                if field == "nodeGroups" {
                    for node in kdm_state.list(&id, "nodes").unwrap_or_default() {
                        owners.insert(node.clone(), (format!("nodes.{id}"), node));
                    }
                    for link in kdm_state.list(&id, "links").unwrap_or_default() {
                        owners.insert(link, (format!("scene.{field}"), id.clone()));
                    }
                }
            }
        }
        // A thread and its comments are the thread's.
        for thread in kdm_state.objects_of_type(kition_kit::kdm::comment::COMMENT_THREAD_TYPE) {
            for comment in kdm_state.list(&thread, "comments").unwrap_or_default() {
                owners.insert(comment, (COMMENTS.into(), thread.clone()));
            }
            owners.insert(thread.clone(), (COMMENTS.into(), thread));
        }
        for (ty, field, _) in kition_scene_kdm::held::LISTS {
            if ty == "Scene" {
                continue;
            }
            for parent in kdm_state.objects_of_type(ty) {
                if let Some(owner) = owners.get(&parent).cloned() {
                    for child in kdm_state.list(&parent, field).unwrap_or_default() {
                        owners.insert(child, owner.clone());
                    }
                }
            }
        }
        owners
    }

    /// The visible editor panels identify their controls by these values. Owned stack
    /// entries share their owner's affordance even when they have no separate control.
    pub fn panel_ids(&self) -> BTreeMap<String, String> {
        let kdm_state = self.kdm_state.kdm_state();
        let mut tags = BTreeMap::new();
        for (id, (page, owner)) in self.record_owners() {
            let (kind, field) = match page.as_str() {
                OBJECTS => ("object", "key"),
                "scene.materials" => ("material", "key"),
                "scene.nodeGroups" => ("group", "key"),
                "scene.images" => ("image", "asset"),
                "scene.actions" => ("action", "name"),
                "scene.keyingSets" => ("keyingSet", "name"),
                _ => ("node", "key"),
            };
            if let Ok(v) = kdm_state.get(&owner, field) {
                let value = v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
                tags.insert(id.to_string(), format!("{kind}.{value}"));
            }
        }
        tags
    }

    fn expand_containers(&self, scopes: &mut BTreeSet<(String, Option<String>)>) {
        let records = read::object_ids(self.kdm_state.kdm_state());
        let mut todo: Vec<_> =
            records.iter().filter(|(_, id)| scopes.contains(&(OBJECTS.into(), Some(id.to_string())))).map(|(key, _)| *key).collect();
        while let Some(parent) = todo.pop() {
            for child in self.scene.objects.iter().filter(|o| o.parent == Some(parent)) {
                if let Some(record) = records.get(&child.id)
                    && scopes.insert((OBJECTS.into(), Some(record.to_string())))
                {
                    todo.push(child.id);
                }
            }
        }
        for group in self.kdm_state.kdm_state().objects_of_type("NodeGroup") {
            if scopes.contains(&("scene.nodeGroups".into(), Some(group.to_string()))) {
                scopes.insert((format!("nodes.{group}"), None));
            }
        }
    }

    pub fn lease_scopes(&self, command: &str, params: &Value) -> Result<Value, String> {
        if command == "modelBatch" {
            return self.batch_scopes(params);
        }
        // A comment thread is its own object, leased with the comment permission; a new thread
        // takes no lease (a fresh record), and the list reads.
        if command.starts_with("comment.") {
            // `thread:<record>` names the thread; `comment:<record>` one of its comments, leased by
            // its thread.
            let id = params.get("id").and_then(Value::as_str).filter(|_| command != "comment.add" && command != "comment.list");
            let thread = id.and_then(|id| match id.split_once(':') {
                Some(("thread", record)) => Some(record.to_owned()),
                Some(("comment", record)) => {
                    let kdm_state = self.kdm_state.kdm_state();
                    let comment = kition_kit::kdm::ObjectId::from_string(record);
                    kdm_state
                        .objects_of_type(kition_kit::kdm::comment::COMMENT_THREAD_TYPE)
                        .into_iter()
                        .find(|thread| kdm_state.list(thread, "comments").unwrap_or_default().contains(&comment))
                        .map(|thread| thread.as_str().to_owned())
                }
                _ => None,
            });
            return Ok(match thread {
                Some(thread) => json!([{"type":"object","page":COMMENTS,"id":thread}]),
                None => json!([]),
            });
        }
        // Moving in the outliner and parenting name their objects themselves, whatever the mode:
        // decided before the table, whose look at the editor state they do not need.
        if command == "object.order" {
            return self.table_scopes(command, params, |doc, params, scopes| {
                // The moved object (`object` else the active one) and the scene's list of objects.
                scopes.insert((OBJECTS.into(), None));
                Ok(match (params.get("object"), doc.session.editor.active) {
                    (Some(object), _) => BTreeSet::from([params::resolve(&doc.scene, object)?]),
                    (None, Some(active)) => BTreeSet::from([active]),
                    (None, None) => doc.session.editor.selected.iter().copied().collect(),
                })
            });
        }
        if command == "object.parent" {
            return self.table_scopes(command, params, |doc, params, _| {
                // The children (`objects` else the selection) and the parent (`parent` else the
                // active object): only their own records, not their siblings' parent.
                let mut ids: BTreeSet<Id> =
                    params::objects(&doc.scene, params, "objects")?.unwrap_or_else(|| doc.session.editor.selected.clone()).into_iter().collect();
                match params.get("parent") {
                    Some(parent) => {
                        ids.insert(params::resolve(&doc.scene, parent)?);
                    }
                    None => ids.extend(doc.session.editor.active),
                }
                Ok(ids)
            });
        }
        let active = self.session.editor.active;
        let typing = matches!(self.session.shape, Some(ShapeSession::Text(_)));
        let free = command.starts_with("object.add")
            || matches!(command, "text.insert" | "text.delete" | "text.caret")
            || (command == "text.set"
                && params.get("body").is_some()
                && params.as_object().is_some_and(|o| o.keys().all(|k| k == "body" || k == "object")))
            || (command == "edit.delete" && typing && params.get("objects").is_none())
            || (command == "mode.shape" && active.is_some_and(|id| body(&self.scene, id).is_some()));
        if free {
            return Ok(json!([]));
        }
        // These operations update references outside their named assets (an action
        // rename, for instance, follows users' strips and bone constraints). Use the
        // model's actual writes instead of locking every reference which it scanned.
        if matches!(
            command,
            "action.rename"
                | "action.remove"
                | "action.assign"
                | "action.new"
                | "material.delete"
                | "material.assign"
                | "node.removeGroup"
                | "nla.pushDown"
                | "nla.tweak"
                | "nla.tweakExit"
                | "keyingSet.addPaths"
        ) {
            return self.batch_scopes(&json!({"ops":[{"op":"command","id":command,"params":params}]}));
        }
        self.table_scopes(command, params, |doc, params, scopes| doc.planned_ids(command, params, scopes))
    }

    /// The scopes of `command` with `original` parameters: the records of the objects `plan`
    /// names (given the parameters resolved, it may add scene lists to the scopes), and what the
    /// trial run finds it writes.
    fn table_scopes(
        &self,
        command: &str,
        original: &Value,
        plan: impl FnOnce(&Self, &Value, &mut Scopes) -> Result<BTreeSet<Id>, String>,
    ) -> Result<Value, String> {
        let schema = commands::schema_of(self, command);
        let params = crate::place::resolve_pick(&self.scene, schema, original)?;
        let params = params::ids_as_numbers(&self.scene, schema, &params);
        let mut scopes = BTreeSet::new();
        let mut ids = plan(self, &params, &mut scopes)?;
        if matches!(command, "node.moveNodes" | "node.setValue")
            && let Some(group) = params.get("group").and_then(Value::as_u64).and_then(|i| Id::try_from(i).ok())
        {
            ids.remove(&group);
        }
        let records = self.records();
        for id in ids {
            if let Some((page, record)) = records.get(&id) {
                if page == "scene.nodes" {
                    for group in self.kdm_state.kdm_state().objects_of_type("NodeGroup") {
                        if self.kdm_state.kdm_state().list(&group, "nodes").unwrap_or_default().iter().any(|n| n.as_str() == record) {
                            scopes.insert((format!("nodes.{group}"), Some(record.clone())));
                        }
                    }
                } else {
                    scopes.insert((page.clone(), Some(record.clone())));
                }
            }
        }
        if !implicit(command) {
            // The trial run: what the command writes on a fork joins what the table above names,
            // so no record it changes goes uncoordinated (L4). A command that fails there writes
            // nothing; it keeps the scene's own scope, as one whose writes cannot be told.
            match self.written_scopes(&json!({"ops":[{"op":"command","id":command,"params":original}]}))? {
                Ok(written) => scopes.extend(written),
                Err(_) if scopes.is_empty() => {
                    scopes.insert(("scene".into(), Some("scene".into())));
                }
                Err(_) => {}
            }
        }
        self.expand_containers(&mut scopes);
        Ok(scope_values(scopes))
    }

    /// The names of the actions or keying sets (`field`) `command` works on, when it tells: the one
    /// it names, or the sets holding the paths of the bones it renames or deletes. A `name` of any
    /// other command is that of something else (a bone's new one).
    fn planned_records<'a>(&'a self, command: &str, params: &'a Value, field: &str) -> Vec<&'a str> {
        let given = |key: &str| params.get(key).and_then(Value::as_str);
        if field == "actions" {
            return given("action").or_else(|| given("name").filter(|_| command.starts_with("action."))).into_iter().collect();
        }
        if command.starts_with("keyingSet.") {
            return given("name").into_iter().collect();
        }
        let session = self.session.rig.as_ref();
        let named: Option<Id> = params.get("object").and_then(|value| params::resolve(&self.scene, value).ok());
        let Some(rig) = named.or_else(|| session.map(|rig| rig.object)) else { return Vec::new() };
        let session = session.filter(|session| session.object == rig);
        let bones: BTreeSet<&str> = match command {
            "bone.set" => given("bone").or_else(|| session.and_then(|session| session.active.as_deref())).into_iter().collect(),
            "edit.delete" => session.into_iter().flat_map(|session| session.selected.iter().map(String::as_str)).collect(),
            _ => return Vec::new(),
        };
        let holds = |set: &&kition_scene_model::animation::KeyingSet| {
            set.paths.iter().any(|path| path.target == rig && path.property.named() && bones.contains(path.path.as_str()))
        };
        self.scene.animation.keying_sets.sets.iter().filter(holds).map(|set| set.name.as_str()).collect()
    }

    /// What the lease table names for `command` (its parameters resolved): the objects it acts
    /// on, the editor state standing in for those left out (the selection, the active object,
    /// each mode's session object, what is under the pointer), and the scene's lists it writes
    /// into `scopes`.
    fn planned_ids(&self, command: &str, params: &Value, scopes: &mut Scopes) -> Result<BTreeSet<Id>, String> {
        let mut ids = BTreeSet::new();
        let roots = rests::rests(&self.scene, self.rests_editor(), command, params);
        if let Some(roots) = roots {
            for (on, need) in roots {
                match on {
                    rests::On::Id(id) => {
                        ids.insert(id);
                    }
                    rests::On::Scene => {
                        for field in need.fields.into_iter().flatten().filter(|f| f != "objects") {
                            if matches!(field.as_str(), "actions" | "keyingSets") {
                                let kdm_state = self.kdm_state.kdm_state();
                                let list = format!("scene.{field}");
                                let records = kdm_state.list(&root_id(), &field).unwrap_or_default();
                                let mut whole = true;
                                for name in self.planned_records(command, params, &field) {
                                    let record =
                                        records.iter().find(|id| kdm_state.get(id, "name").ok().as_ref().and_then(Value::as_str) == Some(name));
                                    scopes.insert((list.clone(), record.map(|id| id.as_str().to_owned())));
                                    whole = false;
                                }
                                // Which of them is not known: the list.
                                if whole {
                                    scopes.insert((list, None));
                                }
                            } else {
                                scopes.insert(("scene".into(), Some(format!("scene.{field}"))));
                            }
                        }
                    }
                }
            }
        }
        let implicit = implicit(command);
        if implicit || (ids.is_empty() && scopes.is_empty()) {
            if let Some(named) = params::objects(&self.scene, params, "objects")? {
                ids.extend(named);
            } else if let Some(value) = params.get("object") {
                ids.insert(params::resolve(&self.scene, value)?);
            } else if implicit || crate::acts::reads(command).contains(&kition_kit::EditorState::Selection) {
                ids.extend(self.session.editor.selected.iter().copied());
            }
        }
        if command == "pointer"
            && ids.is_empty()
            && let (Some(x), Some(y)) = (params.get("x").and_then(Value::as_f64), params.get("y").and_then(Value::as_f64))
        {
            ids.extend(crate::commands_particles::owners(self, self.object_by_ray(x as f32, y as f32, false).into_iter().collect()));
        }
        // Moving siblings shares their parent's transform as a read dependency. Only the
        // moved objects and their own descendants participate in the gesture.
        if matches!(command, "object.translate" | "object.rotate" | "object.transform" | "object.scale" | "object.clearParent") {
            ids = params::objects(&self.scene, params, "objects")?.unwrap_or_else(|| self.session.editor.selected.clone()).into_iter().collect();
        }
        Ok(ids)
    }

    pub fn collaboration_places(&self, targets: Vec<Value>) -> Value {
        let objects = read::object_ids(self.kdm_state.kdm_state()).into_iter().map(|(key, id)| (id, key)).collect::<BTreeMap<_, _>>();
        let projector = self.session.editor.view.projector(&self.scene, self.session.width, self.session.height);
        let screen = |point: Vec3| {
            let clip = projector.view_projection() * point.extend(1.);
            (clip.w > 0. && clip.z >= 0.).then(|| {
                let p = projector.to_screen(clip);
                [p.x, p.y]
            })
        };
        let rect = |points: Vec<[f32; 2]>| -> Option<Value> {
            let first = points.first()?;
            let (mut x0, mut y0, mut x1, mut y1) = (first[0], first[1], first[0], first[1]);
            for [x, y] in points {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            Some(json!({"x":x0,"y":y0,"width":(x1-x0).max(2.),"height":(y1-y0).max(3.)}))
        };
        let locate = |v: &Value| -> Option<Value> {
            if let Some(p) = v.get("pointer").and_then(Value::as_array) {
                let [x, y, z] = p.as_slice() else { return None };
                let [x, y] = screen(Vec3::new(x.as_f64()? as f32, y.as_f64()? as f32, z.as_f64()? as f32))?;
                return Some(json!({"x":x,"y":y,"width":2,"height":14}));
            }
            let a = v.get("anchor").unwrap_or(v);
            let b = v.get("focus").unwrap_or(v);
            let scope = v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
            let id =
                scope.as_ref().and_then(|s| s.get("id").or_else(|| s.get("page"))).and_then(Value::as_str).or(v.as_str()).or(a["object"].as_str())?;
            let key = objects.get(&ObjectId::from_string(id.to_owned())).copied();
            if let Some(key) = key {
                let object = self.scene.object(key).ok()?;
                if object.hidden {
                    return None;
                }
                if !v.is_string() {
                    if a["field"] != "text" || b["object"] != a["object"] {
                        return None;
                    }
                    let ObjectData::Text(text) = &object.data else { return None };
                    let world = self.scene.world_matrix(key).ok()?;
                    let mut points = Vec::new();
                    for at in [a["offset"].as_u64()?, b["offset"].as_u64()?] {
                        let p = kition_scene_model::text::caret_position(text, usize::try_from(at).ok()?);
                        points.extend(screen(world.transform_point3(p)));
                        points.extend(screen(world.transform_point3(p + Vec3::Y * text.size * 0.75)));
                    }
                    let mut box_ = rect(points)?;
                    if a == b
                        && let Some(width) = box_.get_mut("width")
                    {
                        *width = json!(2);
                    }
                    return Some(box_);
                }
            }
            let keys: Vec<_> = if let Some(key) = key {
                vec![key]
            } else if scope.as_ref().is_some_and(|s| s["page"] == OBJECTS && s["type"] == "page") || id == "scene" {
                objects.values().copied().collect()
            } else {
                self.visible_owners(id)
            };
            if keys.is_empty() {
                return None;
            }
            let bounds = self.scene.bounds(Some(&keys));
            if bounds.is_empty() {
                return None;
            }
            let corners = (0..8)
                .filter_map(|i| {
                    screen(Vec3::new(
                        if i & 1 == 0 { bounds.min.x } else { bounds.max.x },
                        if i & 2 == 0 { bounds.min.y } else { bounds.max.y },
                        if i & 4 == 0 { bounds.min.z } else { bounds.max.z },
                    ))
                })
                .collect();
            rect(corners)
        };
        json!(targets.iter().map(locate).collect::<Vec<_>>())
    }

    fn visible_owners(&self, id: &str) -> Vec<Id> {
        let kdm_state = self.kdm_state.kdm_state();
        let names = kdm_state.tool_ids();
        let Ok(target) = names.resolve(id, |k| kdm_state.exists(k)) else { return vec![] };
        let owners = self.record_owners();
        let Some((page, owner)) = owners.get(&target) else { return vec![] };
        let key = |id: &ObjectId| kdm_state.get(id, "key").ok().and_then(|v| v.as_u64()).and_then(|k| Id::try_from(k).ok());
        let mut group = (page == "scene.nodeGroups").then(|| key(owner)).flatten();
        if let Some(parent) = page.strip_prefix("nodes.") {
            group = key(&ObjectId::from_string(parent.to_owned()));
        }
        let asset = kdm_state.get(owner, "asset").ok();
        let hash = asset.as_ref().and_then(Value::as_str).and_then(asset_hash_of);
        let action = kdm_state.get(owner, "name").ok();
        self.scene
            .objects
            .iter()
            .filter(|o| {
                if o.hidden {
                    return false;
                }
                match page.as_str() {
                    OBJECTS => key(owner) == Some(o.id),
                    "scene.actions" => action
                        .as_ref()
                        .and_then(Value::as_str)
                        .is_some_and(|name| o.nla.tracks.iter().flat_map(|t| &t.strips).any(|s| s.action == name)),
                    _ => {
                        o.material.and_then(|id| self.scene.material(id).ok()).is_some_and(|m| {
                            (page == "scene.materials" && key(owner) == Some(m.id))
                                || (page == "scene.images" && m.images().any(|h| Some(h.as_str()) == hash))
                                || (group.is_some() && m.shader == group)
                        }) || group.is_some_and(|id| {
                            o.modifiers
                                .iter()
                                .any(|m| matches!(m.kind, kition_scene_model::modifiers::ModifierKind::GeometryNodes{group: Some(g), ..} if g == id))
                        })
                    }
                }
            })
            .map(|o| o.id)
            .collect()
    }
}

fn body(scene: &Scene, id: Id) -> Option<&str> {
    match &scene.object(id).ok()?.data {
        ObjectData::Text(text) => Some(&text.body),
        _ => None,
    }
}

fn follow_caret(old: &str, new: &str, at: usize) -> usize {
    if old == new {
        return at;
    }
    let prefix = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
    let (old_len, new_len) = (old.chars().count(), new.chars().count());
    let suffix = old.chars().rev().zip(new.chars().rev()).take(old_len.min(new_len) - prefix).take_while(|(a, b)| a == b).count();
    if at < prefix { at } else { (new_len - suffix) + at.saturating_sub(old_len - suffix) }
}

fn scope_values(scopes: BTreeSet<(String, Option<String>)>) -> Value {
    Value::Array(
        scopes
            .into_iter()
            .map(|(page, id)| match id {
                Some(id) => json!({"type":"object","page":page,"id":id}),
                None => json!({"type":"page","page":page}),
            })
            .collect(),
    )
}
