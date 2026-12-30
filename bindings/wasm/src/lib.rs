//! The Scene kit's engine behind Kition's `KitDocument` contract, on engine contract 2: a `.kscene`
//! document is a KDM state (`kition-scene-kdm`) with the editing session (view, selection,
//! mode), rendered by the software viewport, driven by commands (people's menus and the agent
//! alike) and by engine tools (the viewport's pointer). Commands run on the scene (the view) and
//! each becomes one transaction of its origin; undo, redo, and a collaborator's changes come back
//! through the KDM state (`docs/architecture.md` section 7).
#![forbid(unsafe_code)]

mod absent;
pub mod acts;
mod agent;
mod check;
mod clock;
mod collab;
mod collaboration;
mod commands;
mod commands_anim;
mod commands_boids;
mod commands_comments;
mod commands_compositor;
mod commands_constraints;
mod commands_curve;
mod commands_drivers;
mod commands_field_weights;
mod commands_lattice;
mod commands_model;
mod commands_multires;
mod commands_nla;
mod commands_nodes;
mod commands_particles;
mod commands_physics;
mod commands_presence;
mod commands_promo;
mod commands_render;
mod commands_rig;
mod commands_sculpt;
mod commands_sculpt_topology;
mod commands_uv;
mod commands_uvedit;
mod commands_world;
mod context;
mod cursor;
pub mod described;
pub mod file_state;
mod files;
mod formats;
pub mod gl;
#[cfg(target_arch = "wasm32")]
mod gpu;
mod inspect;
#[cfg(not(target_arch = "wasm32"))]
mod machine_gpu;
mod modal;
mod movie;
mod operation;
pub mod params;
mod place;
mod ray;
mod render;
mod rests;
mod select;
mod snap;
mod text_anchor;
mod tools;
mod viewport_trace;

use std::cell::RefCell;
use std::collections::BTreeSet;

use kition_kit::kdm::{ActorId, DocId, KdmState, Origin, UndoScope};
use kition_kit::session::{Damage, KitSession, KitSessionDocument, SavedState};
use kition_kit::{KitCommand, KitDocument};
use kition_scene_kdm::blobs::SharedBlobs;
use kition_scene_kdm::{SceneModel, ids, read, write};
use kition_scene_model::{Id, ObjectData, Scene};
use kition_scene_raster::{Canvas, EditOverlay, Overlays, Shading, ViewState};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use agent::{agent_reads, kept_commands, shared_commands};
/// Has the headless kit set text in the fonts the kit brings, read once text needs them, as a page does
/// by itself (engine contract E9c).
pub use kition_scene_model::text::fonts_from_package;
#[cfg(not(target_arch = "wasm32"))]
pub use machine_gpu::draws_with_gpu;
pub use tools::ToolState;

/// Whether every save of this process is a package ([`saves_packages`]).
static SAVES_PACKAGES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes every save of this process a package ([`SceneDocument::save_package`]): for a process
/// that no host with an asset store serves, as the headless `kition-scene` that `kition mcp` runs
/// and an editor's page in a host that keeps none.
/// Its saves otherwise name meshes, hair and images whose bytes leave with the process, and the
/// editor opens the file with none of them.
pub fn saves_packages(on: bool) {
    SAVES_PACKAGES.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Commands whose parameters name files the engine reads through lent files.
pub const SANDBOXED: &[&str] = &["compositor.setImage", "file.import", "material.setTexture", "modifier.setImage", "world.setImage"];
/// The places in [`KitDocument::inspect`] that are the editor's state, not the scene's, as JSON
/// Pointers: the viewport (`/view`), the mode and what it edits (`/mode`), the selection
/// (`/selection`: objects, the active one, the edited mesh's vertices and faces), the active tool,
/// the 3D cursor and the transform's settings (`/transform`), the current frame
/// (`/animation/frame`) and the selected objects' key frames; and by name, each
/// animated object's `keyedNow` (which properties have a key on the current frame), the one
/// name in an object's entry that is editor state. They are no part of what `view.describe`
/// answers an agent (`scene_inspect`'s details), so orbiting, selecting, entering edit mode or
/// going to another frame changes nothing the agent reads of the scene, while the scene's own
/// fields of the same names (the render's colour `view`, a modifier's `mode`, a key's `frame`)
/// stay. `kition-scene` passes them to kition-headless as its volatile keys.
pub const EDITOR_STATE: &[&str] =
    &["/selection", "/view", "/mode", "/transform", "/tool", "/animation/frame", "/animation/selectedKeyFrames", "keyedNow"];

/// The viewport size a document opens with when it is made without one, or opened, until the
/// editor says how large its canvas is.
pub const DEFAULT_VIEWPORT: (u32, u32) = (1280, 720);
/// The largest viewport side.
const MAX_VIEWPORT: u32 = 4096;

/// The undo label of a draft merged into the scene (the editor translates it like a command's).
pub const MERGE_DRAFT_LABEL: &str = "Merge Draft";

/// The undo label of an earlier version written over the scene (a checkpoint restored).
pub const RESTORE_VERSION_LABEL: &str = "Restore Version";

/// The undo label of an object-model batch (`model/batch`): one step of the KDM state's, however
/// many commands and raw writes it ran.
pub const MODEL_BATCH_LABEL: &str = "Batch Edit";
/// The origin of the host's own person (contract 1's `execute`).
pub fn person() -> Origin {
    Origin::person("person:local")
}

/// Object or edit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Object,
    /// Editing this mesh object's vertices and faces.
    Edit(Id),
}

/// What clicks select in edit mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelectMode {
    #[default]
    Vertex,
    /// An edge is selected when both its ends are.
    Edge,
    Face,
}

/// The person's editor state: never part of the scene or the file, never dirtying it. The editor
/// keeps it with the host as the person's view state (Kit UI protocol section 7n, `view.state` and
/// `view.restore`); without a host that keeps view state it lasts as long as the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Editor {
    /// UV options are local editor preferences, saved without dirtying the KDM state.
    #[serde(default)]
    pub uv_live_unwrap: bool,
    #[serde(default)]
    pub uv_unwrap_method: kition_scene_model::unwrap::Method,
    #[serde(default = "uv_iterations")]
    pub uv_unwrap_iterations: u32,
    #[serde(default)]
    pub view: ViewState,
    #[serde(default)]
    pub shading: Shading,
    #[serde(default = "yes")]
    pub grid: bool,
    /// Every overlay (grid, lights, cameras, empties, origins, outlines, edit marks).
    #[serde(default = "yes")]
    pub overlays: bool,
    #[serde(default)]
    pub selected: Vec<Id>,
    #[serde(default)]
    pub active: Option<Id>,
    /// The current frame: each person's own, never part of the KDM state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i32>,
    /// The 3D cursor's place: where new objects go and a pivot point (the world origin at first).
    #[serde(default)]
    pub cursor: glam::Vec3,
    /// The point transforms turn and scale about.
    #[serde(default)]
    pub pivot: cursor::PivotPoint,
    /// Whose axes the axis keys and the gizmo follow first.
    #[serde(default)]
    pub orientation: modal::Orientation,
    /// Whether transforms snap (Ctrl inverts it while held), and to what.
    #[serde(default)]
    pub snap: bool,
    #[serde(default)]
    pub snap_target: cursor::SnapTarget,
    /// X-ray: the surfaces see-through, and a region selects what is hidden too.
    #[serde(default)]
    pub xray: bool,
    /// Auto-keying (the timeline's record button): a confirmed transform keys what it changed at
    /// the current frame, in its own undo step.
    #[serde(default)]
    pub auto_key: bool,
}

/// The version of the view state `view.state` answers (its `v`): `view.restore` ignores another.
pub const VIEW_STATE_VERSION: u64 = 1;

fn uv_iterations() -> u32 {
    30
}

fn yes() -> bool {
    true
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            uv_live_unwrap: false,
            uv_unwrap_method: Default::default(),
            uv_unwrap_iterations: uv_iterations(),
            view: ViewState::default(),
            shading: Shading::Solid,
            grid: true,
            overlays: true,
            selected: Vec::new(),
            active: None,
            frame: None,
            cursor: glam::Vec3::ZERO,
            pivot: cursor::PivotPoint::default(),
            orientation: modal::Orientation::default(),
            snap: false,
            snap_target: cursor::SnapTarget::default(),
            xray: false,
            auto_key: false,
        }
    }
}

/// The editing session.
#[derive(Debug, Clone)]
pub struct Session {
    pub editor: Editor,
    pub width: u32,
    pub height: u32,
    pub mode: Mode,
    pub select_mode: SelectMode,
    /// Selected vertices of the mesh in edit mode; a face is selected when all its vertices are.
    pub vertices: BTreeSet<u32>,
    /// The faces a command's `elements.faces` names, for that one command: then exactly these are
    /// the selected faces (the vertex selection holds their corners). `None` otherwise.
    pub faces: Option<BTreeSet<u32>>,
    /// Vertices named alongside explicit faces, before adding the faces' corners.
    pub named_vertices: BTreeSet<u32>,
    /// Proportional editing in edit mode, when on.
    pub proportional: Option<kition_scene_model::proportional::Proportional>,
    /// An armature in edit or pose mode (the document is otherwise in object mode).
    pub rig: Option<commands_rig::RigSession>,
    /// A mesh in weight paint mode (the document is otherwise in object mode).
    pub paint: Option<commands_constraints::PaintSession>,
    /// Co-editing presence: the other people, and this person's pointer.
    pub presence: commands_presence::PresenceSession,
    /// A curve's points or a text's letters being edited (the document is otherwise in object
    /// mode).
    pub shape: Option<commands_curve::ShapeSession>,
    /// A mesh in sculpt mode (the document is otherwise in object mode).
    pub sculpt: Option<commands_sculpt::SculptSession>,
    /// The physics bake this person shows, and one under way (never saved).
    pub physics: commands_physics::PhysicsSession,
    /// A hair system being groomed (the document is otherwise in object mode).
    pub particle_edit: Option<commands_particles::ParticleEditSession>,
    /// The host's colour scheme, which the viewport's background and grid follow (`view.scheme`).
    /// The editor's, never the file's: it is not saved and leaves the document as it is.
    pub scheme: kition_scene_raster::Scheme,
}

/// The state a command started from, to put back if it fails (the KDM state keeps the history).
#[derive(Debug, Clone)]
struct Step {
    scene: Scene,
    selected: Vec<Id>,
    active: Option<Id>,
    mode: Mode,
    vertices: BTreeSet<u32>,
    label: String,
}

struct Cached {
    revision: u64,
    width: u32,
    height: u32,
    canvas: Canvas,
    rgba: Vec<u8>,
}

/// The evaluated meshes a document keeps. A page's are shared with the render its GPU draws while the
/// engine goes on; the headless engine draws one thing at a time and moves between threads.
#[cfg(target_arch = "wasm32")]
type Meshes = std::rc::Rc<RefCell<kition_scene_raster::MeshCache>>;
#[cfg(not(target_arch = "wasm32"))]
type Meshes = RefCell<kition_scene_raster::MeshCache>;

/// An open scene.
pub struct SceneDocument {
    /// The view: the KDM state's scene at the local frame, as the last command left it.
    scene: Scene,
    session: Session,
    /// The scene's KDM state (engine contract 2); its model is the scene as stored.
    kdm_state: KitSession<SceneModel>,
    /// The bytes of the attachments the KDM state references (images, the parts of meshes and
    /// hair), shared with the KDM state's store.
    blobs: SharedBlobs,
    /// The opened file's entries the kit does not know, written back by every save.
    extra: Vec<(String, Vec<u8>)>,
    /// Who the running command acts for: the person, or an agent through `execute_as`.
    origin: Origin,
    /// The labels of the steps each scope can undo and redo, newest last.
    history: History,
    /// Moves with every change, the view's included (it asks for a new picture).
    revision: u64,
    /// Moves with changes to the scene only (they need saving).
    content: u64,
    /// What the file holds, and whether the scene is that (engine contract E4).
    saved: SavedState,
    /// The host writes the bytes of a save after [`KitDocument::save`] returned them, while the person
    /// goes on: a page's does. The headless host writes and marks a save within one call, so there
    /// bytes that no mark followed were asked for alone, or their write failed: no file holds them.
    writes_later: bool,
    cache: RefCell<Option<Cached>>,
    /// Evaluated meshes and shadow maps kept between pictures (orbiting reuses them).
    meshes: Meshes,
    /// The render and the movie that the page's GPU draws while the engine goes on (never saved).
    #[cfg(target_arch = "wasm32")]
    render: gpu::Render,
    #[cfg(target_arch = "wasm32")]
    movies: movie::page::Movies,
    /// The drawn meshes' ray hierarchies kept between rays (the cursor, snapping; never saved).
    rays: RefCell<ray::Rays>,
    /// The drawn meshes for picking, as of a revision (never saved).
    ray_cache: RefCell<Option<(u64, std::sync::Arc<ray::RayScene>)>>,
    /// The editor's GPU viewport draws the picture: a tool's event then owes the software picture
    /// nothing (it is drawn when asked for, as for the agent's screenshot).
    gl_shown: bool,
    /// How many software pictures were drawn (for tests: picking draws none).
    frames_drawn: std::cell::Cell<u64>,
    tool: ToolState,
    /// A number field's drag under way (`object.previewTransform`): the scene and selection as
    /// they were before it, put back when it ends or before any other change (never saved).
    field_preview: Option<Step>,
    /// The transform under way (`modal.begin`): what it moves as it was, and how far it went
    /// (never saved; the scene shows it, without an undo step, until it is confirmed).
    modal: Option<modal::Modal>,
    /// The person's last operation, for Adjust Last Operation (never saved).
    last_operation: Option<operation::LastOperation>,
    /// The path-traced render under way (session state, never saved).
    trace: Option<kition_scene_trace::Tracer>,
    /// The progressive viewport, independent of the final render and never saved.
    viewport_trace: RefCell<viewport_trace::State>,
    /// Particles worked out for pictures (never saved).
    particles: RefCell<commands_particles::Derived>,
    /// The other modes' sessions of the editor states `editor_state` answered lately, for
    /// `restore_editor_state` (never saved).
    kept_modes: RefCell<Vec<(Value, context::Modes)>>,
    /// The editor states `editor_state` answered lately: `restore_editor_state` puts one of them
    /// back as it is, and checks any other against the scene first (never saved).
    answered: RefCell<Vec<Value>>,
    /// The agents as peers of their own (KitAgent A20): who the agent is now (`presence.agent`)
    /// and what each one's last change wrote, where `presence.place` puts their cursors; a
    /// person's change clears them. Kept outside the session, which an agent's call context swaps
    /// (never saved).
    pub(crate) agents: commands_presence::AgentPeers,
}

/// One undo step as the kit recorded it: its label, and what it wrote.
#[derive(Debug, Clone, Default)]
struct Recorded {
    label: String,
    touched: rests::Touched,
}

/// The undo and redo steps of one scope, newest last.
#[derive(Debug, Clone, Default)]
struct Labels {
    undo: Vec<Recorded>,
    redo: Vec<Recorded>,
}

/// The steps per undo scope (the KDM state keeps the steps; inspect names them, and an undo's
/// premises are what they wrote).
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    person: Labels,
    agent: Labels,
    /// The KDM state keeps a step the kit recorded nothing of (a model batch's): what an undo or a
    /// redo takes back is not known.
    untold: bool,
}

impl History {
    fn of(&mut self, scope: UndoScope) -> &mut Labels {
        match scope {
            UndoScope::Agent => &mut self.agent,
            _ => &mut self.person,
        }
    }

    /// Names the step a change recorded in `scope` as `label`, with what it wrote, keeping the
    /// labels in step with the KDM state's steps (`depth`, the scope's `undo_depth` after the
    /// change). In an undo group (`grouped`: a `model/batch` running) the step is the batch's,
    /// named [`MODEL_BATCH_LABEL`]: the change that started it adds the label, every later one
    /// joins it. Like any new step, it clears the scope's redo labels.
    fn record(&mut self, scope: UndoScope, label: &str, touched: rests::Touched, depth: usize, grouped: bool) {
        let labels = self.of(scope);
        let label = if grouped { MODEL_BATCH_LABEL } else { label };
        // In a group, a change that added no step joined the group's step: the top one.
        let joins = grouped && labels.undo.len() >= depth;
        match labels.undo.last_mut() {
            Some(top) if joins => {
                top.label = label.to_owned();
                top.touched.ids.extend(touched.ids);
                top.touched.root.extend(touched.root);
            }
            _ => labels.undo.push(Recorded { label: label.to_owned(), touched }),
        }
        labels.redo.clear();
        // Steps the KDM state no longer keeps (its oldest) leave their labels too.
        let excess = labels.undo.len().saturating_sub(depth);
        labels.undo.drain(..excess);
    }

    /// What every step of `scope` an undo (`undo`) or a redo may take back wrote, newest first;
    /// `None` when it is not known.
    pub(crate) fn steps(&self, scope: UndoScope, undo: bool) -> Option<Vec<&rests::Touched>> {
        if self.untold {
            return None;
        }
        let labels = match scope {
            UndoScope::Agent => &self.agent,
            _ => &self.person,
        };
        Some((if undo { &labels.undo } else { &labels.redo }).iter().rev().map(|step| &step.touched).collect())
    }
}

impl SceneDocument {
    /// A document over a KDM state and its blobs, with `editor` as the person's editor state.
    fn attach(kdm_state: KitSession<SceneModel>, blobs: SharedBlobs, mut editor: Editor) -> Self {
        kition_scene_nodes::install();
        let saved = SavedState::opened(kdm_state.kdm_state());
        let mut doc = Self {
            scene: Scene::empty(),
            session: Session {
                editor: Editor::default(),
                width: DEFAULT_VIEWPORT.0,
                height: DEFAULT_VIEWPORT.1,
                mode: Mode::Object,
                select_mode: SelectMode::Vertex,
                vertices: BTreeSet::new(),
                faces: None,
                named_vertices: BTreeSet::new(),
                proportional: None,
                rig: None,
                paint: None,
                presence: commands_presence::PresenceSession::default(),
                shape: None,
                sculpt: None,
                physics: commands_physics::PhysicsSession::default(),
                particle_edit: None,
                scheme: kition_scene_raster::Scheme::Light,
            },
            kdm_state,
            blobs,
            extra: Vec::new(),
            origin: person(),
            history: History::default(),
            revision: 0,
            content: 0,
            saved,
            writes_later: cfg!(target_arch = "wasm32"),
            cache: RefCell::new(None),
            meshes: Meshes::default(),
            #[cfg(target_arch = "wasm32")]
            render: gpu::Render::default(),
            #[cfg(target_arch = "wasm32")]
            movies: movie::page::Movies::default(),
            rays: RefCell::default(),
            ray_cache: RefCell::default(),
            gl_shown: false,
            frames_drawn: std::cell::Cell::new(0),
            tool: ToolState::default(),
            field_preview: None,
            modal: None,
            last_operation: None,
            trace: None,
            viewport_trace: RefCell::default(),
            particles: RefCell::default(),
            kept_modes: RefCell::default(),
            answered: RefCell::default(),
            agents: commands_presence::AgentPeers::default(),
        };
        let frame = editor.frame.take();
        doc.session.editor = editor;
        doc.view_from_kdm_state(frame);
        doc
    }

    /// The scene changed: its file does not hold this.
    fn content_changed(&mut self) {
        self.content += 1;
        self.saved.changed();
    }

    /// The person's view state (`view.state`, kept by the host, Kit UI protocol section 7n): the
    /// viewport's camera, shading, grid and overlays, the current frame and the UV options,
    /// versioned (`v`). Never in the file. It keeps no selection, as no kit's view state does
    /// (owner, 2026-12-03): a scene opened again has nothing selected.
    pub fn view_state(&self) -> Value {
        let editor = Editor { frame: Some(self.scene.animation.timeline.frame), selected: Vec::new(), active: None, ..self.session.editor.clone() };
        let mut state = serde_json::to_value(&editor).unwrap_or(Value::Null);
        if let Some(object) = state.as_object_mut() {
            object.remove("selected");
            object.remove("active");
            object.insert("v".into(), Value::from(VIEW_STATE_VERSION));
        }
        state
    }

    /// Puts back a view state [`SceneDocument::view_state`] answered, in this session or another
    /// one, leaving out what the scene no longer has (a camera view of a camera that is gone). The
    /// selection stays as it is: a view state names none (a `selected` or `active` in it is not
    /// taken). A state of another version, or one that does not read, changes nothing (Kit UI
    /// protocol UI-S1). No edit: the document stays clean. Answers whether it was put back.
    pub fn restore_view_state(&mut self, state: &Value) -> bool {
        if state.get("v").and_then(Value::as_u64) != Some(VIEW_STATE_VERSION) {
            return false;
        }
        let Ok(mut restored) = serde_json::from_value::<Editor>(state.clone()) else { return false };
        let frame = restored.frame.take().filter(|frame| frame.unsigned_abs() <= kition_scene_model::animation::MAX_FRAME.unsigned_abs());
        // The selection is carried over as the session has it, never looked at (nor taken from
        // the state): restoring a view does not depend on what is selected.
        let Editor { selected, active, .. } = std::mem::replace(&mut self.session.editor, restored);
        self.session.editor = Editor { selected, active, ..self.session.editor.clone() };
        if let Some(frame) = frame {
            self.scene.go_to_frame(frame as f32);
        }
        self.tidy_session();
        self.touched();
        true
    }

    /// This scene's file (saved as [`SceneDocument::save_file`] saves it) opened in a new session
    /// that, as the editor does, sizes its viewport to this one's and takes this session's view
    /// state back ([`SceneDocument::view_state`], which a host keeps apart from the file), then
    /// selects what this session has selected, so the code goes on where it was (a view state names
    /// no selection: a person's reopened scene has nothing selected). For code that saves and
    /// reopens a scene (tests).
    pub fn reopen(&mut self, name: &str) -> Result<SceneDocument, String> {
        let bytes = self.save_file(Some(name))?;
        let mut opened = SceneDocument::open(name, &bytes)?;
        opened.session.width = self.session.width;
        opened.session.height = self.session.height;
        opened.restore_view_state(&self.view_state());
        opened.session.editor.selected = self.session.editor.selected.clone();
        opened.session.editor.active = self.session.editor.active;
        opened.tidy_session();
        Ok(opened)
    }

    /// The file as a host saves it ([`KitDocument::save`]). For code that saves the document
    /// itself (tests, the sample builders).
    pub fn save_file(&mut self, name: Option<&str>) -> Result<Vec<u8>, String> {
        self.save(name)
    }

    /// The file of the scene as it is now ([`KitDocument::save`]), for whoever writes no save.
    pub(crate) fn file_bytes(&self) -> Result<Vec<u8>, String> {
        let kdm_state = self.kdm_state.kdm_state();
        let content = kdm_state.content_snapshot().map_err(|error| error.to_string())?;
        let meta = kition_scene_kscene::Meta {
            kdm: kition_kit::kdm::KDM_VERSION,
            schema_version: kdm_state.schema().schema_version,
            doc_id: kdm_state.doc_id().to_string(),
            ..Default::default()
        };
        let mut container = kition_scene_kscene::Container { meta, content, extra: self.extra.clone() };
        if self.carries_assets() {
            self.pack(&mut container);
        }
        kition_scene_kscene::write(&container).map_err(|error| error.to_string())
    }

    /// Makes this document one whose host writes a save after taking its bytes, as a page's does.
    #[doc(hidden)]
    pub fn set_writes_later(&mut self) {
        self.writes_later = true;
    }

    /// Makes the view the KDM state's scene again, at `frame` (the current one when `None`), with
    /// this KDM state's ids to mint, and drops session state that no longer applies.
    fn view_from_kdm_state(&mut self, frame: Option<i32>) {
        let frame = frame.unwrap_or(self.scene.animation.timeline.frame);
        // The KDM state's scene replaces the view: a number field's preview and a transform are over.
        self.field_preview = None;
        self.modal = None;
        let mut scene = self.kdm_state.model().stored.clone();
        let actor = self.kdm_state.kdm_state().actor();
        ids::allocate(self.kdm_state.kdm_state(), actor, &mut scene);
        scene.go_to_frame(frame as f32);
        self.tool.check_anchor(&self.scene, &scene);
        self.scene = scene;
        self.tidy_session();
    }

    /// The KDM state changed under the view (an undo, a redo, a collaborator's changes, late
    /// blobs): the view follows.
    ///
    /// The selection stays: the objects that are still there (by id), and the edited mesh's
    /// selected elements when its vertices and faces are as many as they were (by index; else none).
    fn kdm_state_changed(&mut self) {
        let kept = match self.session.mode {
            Mode::Edit(id) => tools::element_counts(&self.scene, id).map(|before| (id, before, self.session.vertices.clone())),
            Mode::Object => None,
        };
        self.view_from_kdm_state(None);
        if let Some((id, before, vertices)) = kept
            && self.session.mode == Mode::Edit(id)
        {
            self.session.vertices = if tools::element_counts(&self.scene, id) == Some(before) { vertices } else { BTreeSet::new() };
        }
        self.content_changed();
        self.revision += 1;
    }

    /// The KDM state's actor.
    pub fn actor(&self) -> ActorId {
        self.kdm_state.kdm_state().actor()
    }

    /// The scene.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Whether a save carries the bytes of the attachments the scene names (a package,
    /// [`Self::save_package`]) instead of naming them alone: a scene opened from a package saves as
    /// one, and in a process with no host to keep them ([`saves_packages`]) every scene does.
    pub fn carries_assets(&self) -> bool {
        SAVES_PACKAGES.load(std::sync::atomic::Ordering::Relaxed) || self.extra.iter().any(|(name, _)| name.starts_with(kition_scene_kscene::PACKED))
    }

    /// What the scene names and this session has no bytes for: it reads as empty.
    pub fn absent(&self) -> &read::Absent {
        self.kdm_state.model().absent()
    }

    /// The session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// What a call falls back to when it leaves its object parameter out ([`rests::Editor`]): the
    /// selection, the active object, and each mode's session object.
    fn rests_editor(&self) -> rests::Editor<'_> {
        let session = &self.session;
        rests::Editor {
            selected: &session.editor.selected,
            active: session.editor.active,
            edited: match session.mode {
                Mode::Edit(id) => Some(id),
                Mode::Object => None,
            },
            sculpt: session.sculpt.as_ref().map(|sculpt| sculpt.object),
            shape: session.shape.as_ref().map(|shape| match shape {
                commands_curve::ShapeSession::Curve(edit) => edit.object,
                commands_curve::ShapeSession::Text(edit) => edit.object,
                commands_curve::ShapeSession::Lattice(edit) => edit.object,
            }),
            rig: session.rig.as_ref().map(|rig| rig.object),
            active_bone: session.rig.as_ref().and_then(|rig| rig.active.as_deref()),
            selected_bones: session.rig.as_ref().map(|rig| &rig.selected),
            posed: session.rig.as_ref().filter(|rig| rig.pose).map(|rig| (rig.object, rig.active.is_some())),
            paint: session.paint.as_ref().map(|paint| paint.object),
            groom: session.particle_edit.as_ref().map(|groom| (groom.object, groom.system)),
            history: Some(&self.history),
        }
    }

    fn step(&self, label: &str) -> Step {
        Step {
            scene: self.scene.clone(),
            selected: self.session.editor.selected.clone(),
            active: self.session.editor.active,
            mode: self.session.mode,
            vertices: self.session.vertices.clone(),
            label: label.to_string(),
        }
    }

    fn restore(&mut self, step: Step) -> Step {
        let current = self.step(&step.label);
        self.scene = step.scene;
        self.session.editor.selected = step.selected;
        self.session.editor.active = step.active;
        self.session.mode = step.mode;
        self.session.vertices = step.vertices;
        self.tidy_session();
        current
    }

    /// Records the change the running command made (from `before` to the view) as one
    /// transaction of its origin. A change the KDM state refuses is put back and fails the command.
    fn committed(&mut self, before: Step) -> Result<(), String> {
        self.committed_at(before, None)
    }

    fn committed_at(&mut self, before: Step, text_start: Option<(Id, usize)>) -> Result<(), String> {
        // Driven values follow what the command changed.
        let frame = self.scene.animation.timeline.frame as f32;
        self.scene.apply_drivers(frame);
        // A new, imported or copied modifier gets a key of its own: what names it (`modifier:<key>`).
        self.scene.key_modifiers();
        // Multiresolution offsets that no longer fit their mesh (its topology changed) are none:
        // the file stores none for them, and the scene in memory is the scene its file opens as.
        for object in &mut self.scene.objects {
            if let kition_scene_model::ObjectData::Mesh(mesh) = &mut object.data
                && !mesh.multires.is_empty()
                && mesh.multires_levels() == 0
            {
                mesh.multires.clear();
            }
        }
        let stored = self.kdm_state.model().stored.clone();
        // The actor's `keys` register moves only when the command minted ids: an actor that
        // minted none (a rename, a move) writes nothing there, so receipts and others' `others`
        // name only what the command changed.
        let unminted = ids::next(self.kdm_state.kdm_state(), self.actor(), &stored);
        let next = self.scene.allocator.0.map(|(next, _)| next).filter(|next| *next != unminted);
        let after = write::stored_form(&self.scene, &stored);
        if let Some(refused) = absent::overwritten(self.absent(), &stored, &after) {
            self.restore(before);
            self.touched();
            return Err(refused);
        }
        let key = ids::key_of(self.actor());
        let origin = self.origin.clone().with_label(before.label.clone());
        let label = before.label.clone();
        let version = self.kdm_state.version();
        // What the step writes, for an undo's premises.
        let touched = UndoScope::of(origin.kind).map(|_| rests::Touched::between(&stored, &after));
        // Where the agent works: the objects its change writes, shown to the person as its cursor.
        let agent_wrote: Option<BTreeSet<Id>> = match origin.kind {
            kition_kit::kdm::OriginKind::Agent => {
                touched.as_ref().map(|touched| touched.ids.iter().copied().filter(|id| after.object(*id).is_ok()).collect())
            }
            _ => None,
        };
        let recorded =
            self.kdm_state.record(&origin, |tx| Ok(write::write_changes_at(tx, &stored, &after, next.map(|next| (key.as_str(), next)), text_start)?));
        match recorded {
            Ok(written) => {
                // Images and the parts of meshes and hair are attachments: the session keeps their
                // bytes (the editor puts the new ones in the host's asset store), no change carries them.
                for asset in written.assets {
                    self.blobs.insert(&asset.hash, &asset.bytes)?;
                }
                self.tool.check_anchor(&before.scene, &self.scene);
                self.kdm_state.model_mut().adopt(after);
                match agent_wrote {
                    Some(objects) if !objects.is_empty() => self.agents.wrote(objects),
                    Some(_) => {}
                    None if origin.kind == kition_kit::kdm::OriginKind::Person => self.agents.focus.clear(),
                    None => {}
                }
                commands_physics::tidy(self);
                if self.kdm_state.version() != version
                    && let Some(scope) = UndoScope::of(origin.kind)
                {
                    let (depth, grouped) = (self.kdm_state.undo_depth(scope), self.kdm_state.in_undo_group());
                    self.history.record(scope, &label, touched.unwrap_or_default(), depth, grouped);
                }
                // A command that wrote nothing (Apply Transform on an object with nothing to apply)
                // leaves the file as it was: it is not an unsaved change.
                if self.kdm_state.version() != version {
                    self.content_changed();
                }
                self.revision += 1;
                Ok(())
            }
            Err(error) => {
                self.restore(before);
                self.touched();
                Err(format!("failed: the scene's KDM state refused the change ({error})"))
            }
        }
    }

    /// Undoes (or redoes) the last step of `scope`; answers whether there was one.
    ///
    /// The KDM state passes over a step with nothing left to change (say an agent deleted the
    /// object the person's last step moved) and takes back the one below in the same call
    /// (`UndoOutcome`): every step it took off its stack leaves the labels too, and the ones it
    /// took back together become one step on the other stack, named by the one taken back and
    /// writing what all of them wrote. So the labels stay in line with the KDM state's steps.
    fn step_history(&mut self, scope: UndoScope, undo: bool) -> Result<bool, String> {
        // A transform under way ends first (an undo takes back steps, not a preview).
        self.modal_cancel()?;
        let (outcome, _) =
            if undo { self.kdm_state.undo_in_outcome(scope) } else { self.kdm_state.redo_in_outcome(scope) }.map_err(|error| error.to_string())?;
        let labels = self.history.of(scope);
        let (from, to) = if undo { (&mut labels.undo, &mut labels.redo) } else { (&mut labels.redo, &mut labels.undo) };
        let mut joined: Option<Recorded> = None;
        for _ in 0..outcome.steps() {
            let Some(step) = from.pop() else { break };
            joined = Some(match joined {
                None => step,
                Some(mut above) => {
                    above.label = step.label;
                    above.touched.ids.extend(step.touched.ids);
                    above.touched.root.extend(step.touched.root);
                    above
                }
            });
        }
        if outcome.is_done() {
            if let Some(step) = joined {
                to.push(step);
            }
            self.kdm_state_changed();
            self.saved.stepped(self.kdm_state.kdm_state());
        }
        Ok(outcome.is_done())
    }

    /// Names a step the KDM state recorded in `scope` outside a command (a merged draft, a restored
    /// version) as `label`, with what it wrote: the stored scene's change from `before`. Like a
    /// command's step, it clears the scope's redo steps; without it the labels would lag one step
    /// behind the KDM state's, and every later undo would be named by the step above it.
    ///
    /// A draft whose merge the repair takes back whole records no step (no
    /// scope, no damage), so it is never named here.
    fn recorded_outside(&mut self, scope: UndoScope, label: &str, before: &Scene) {
        let touched = rests::Touched::between(before, &self.kdm_state.model().stored);
        let (depth, grouped) = (self.kdm_state.undo_depth(scope), self.kdm_state.in_undo_group());
        self.history.record(scope, label, touched, depth, grouped);
    }

    /// Whether `scope` (either, when `None`) has a step to undo or redo.
    fn can_step(&self, scope: Option<UndoScope>, undo: bool) -> bool {
        match (scope, undo) {
            (None, true) => self.kdm_state.can_undo_in(UndoScope::Person) || self.kdm_state.can_undo_in(UndoScope::Agent),
            (None, false) => self.kdm_state.can_redo_in(UndoScope::Person) || self.kdm_state.can_redo_in(UndoScope::Agent),
            (Some(scope), true) => self.kdm_state.can_undo_in(scope),
            (Some(scope), false) => self.kdm_state.can_redo_in(scope),
        }
    }

    /// The label of the step `scope` would undo (or redo) next.
    fn step_label(&self, scope: UndoScope, undo: bool) -> Option<String> {
        let labels = match scope {
            UndoScope::Agent => &self.history.agent,
            _ => &self.history.person,
        };
        if undo { labels.undo.last() } else { labels.redo.last() }.map(|step| step.label.clone())
    }

    /// Tells the document whether the editor's GPU viewport draws the picture now (the software
    /// picture is then drawn only when asked for).
    pub fn set_gl_shown(&mut self, on: bool) {
        self.gl_shown = on;
    }

    /// How many software pictures the document has drawn.
    pub fn software_frames(&self) -> u64 {
        self.frames_drawn.get()
    }

    /// Something only the picture depends on changed (view, selection, mode).
    fn touched(&mut self) {
        self.revision += 1;
    }

    /// Drops session references to objects and vertices that no longer exist.
    fn tidy_session(&mut self) {
        let scene = &self.scene;
        self.session.editor.selected.retain(|id| scene.object(*id).is_ok());
        if self.session.editor.active.is_some_and(|id| scene.object(id).is_err()) {
            self.session.editor.active = self.session.editor.selected.last().copied();
        }
        if let Mode::Edit(id) = self.session.mode {
            match scene.object(id).ok().and_then(|object| object.mesh()) {
                Some(mesh) => {
                    let count = mesh.vertex_count();
                    self.session.vertices.retain(|vertex| *vertex < count);
                }
                None => {
                    self.session.mode = Mode::Object;
                    self.session.vertices.clear();
                }
            }
        }
        if self.session.editor.view.camera.is_some_and(|id| !matches!(scene.object(id).map(|object| &object.data), Ok(ObjectData::Camera(_)))) {
            self.session.editor.view.camera = None;
        }
        commands_rig::tidy(self);
        commands_constraints::tidy(self);
        commands_curve::tidy(self);
        commands_sculpt::tidy(self);
        commands_physics::tidy(self);
        commands_particles::tidy(self);
    }

    fn overlays(&self) -> Overlays {
        if !self.session.editor.overlays {
            return Overlays { scheme: self.session.scheme, hide_extras: true, ..Overlays::default() };
        }
        let edit = match self.session.mode {
            Mode::Edit(object) => {
                let faces = self
                    .scene
                    .object(object)
                    .ok()
                    .and_then(|object| object.mesh())
                    .map(|mesh| kition_scene_model::ops::faces_within(mesh, &self.session.vertices))
                    .unwrap_or_default();
                Some(EditOverlay { object, vertices: self.session.vertices.clone(), faces })
            }
            Mode::Object => None,
        };
        Overlays {
            scheme: self.session.scheme,
            grid: self.session.editor.grid,
            selected: self.session.editor.selected.iter().copied().collect(),
            active: self.session.editor.active,
            edit,
            bones: crate::commands_rig::bone_overlay(self),
            weights: crate::commands_constraints::weight_overlay(self),
            peers: crate::commands_presence::outlines(self),
            curve: crate::commands_curve::curve_overlay(self),
            caret: crate::commands_curve::caret_overlay(self),
            sculpt: crate::commands_sculpt::overlay(self),
            hide_extras: false,
        }
    }

    /// Runs `draw` with the viewport picture for the current revision, rendering it first if
    /// needed.
    fn with_frame<T>(&self, draw: impl FnOnce(&Cached) -> T) -> T {
        let mut cache = self.cache.borrow_mut();
        let fresh = cache
            .as_ref()
            .is_some_and(|cached| cached.revision == self.revision && cached.width == self.session.width && cached.height == self.session.height);
        if !fresh {
            let shown = commands_particles::viewport_scene(self);
            if self.session.editor.shading != Shading::Rendered {
                self.viewport_trace.borrow_mut().current = None;
            }
            let viewport = self.viewport_trace.borrow();
            let picture = viewport.picture(self.revision);
            let canvas = kition_scene_raster::render_viewport_picture(
                shown.as_ref().unwrap_or(&self.scene),
                &self.session.editor.view,
                self.session.width,
                self.session.height,
                self.session.editor.shading,
                &self.overlays(),
                &mut self.meshes.borrow_mut(),
                picture,
            );
            let rgba = canvas.to_rgba8();
            self.frames_drawn.set(self.frames_drawn.get().saturating_add(1));
            *cache = Some(Cached { revision: self.revision, width: self.session.width, height: self.session.height, canvas, rgba });
        }
        match cache.as_ref() {
            Some(cached) => draw(cached),
            None => draw(&Cached { revision: 0, width: 0, height: 0, canvas: Canvas::new(0, 0, [0.0; 4]), rgba: Vec::new() }),
        }
    }

    /// A PNG of the scene rendered through its camera (and its compositing group, when
    /// compositing is on).
    pub fn render_png(&self, samples: u32) -> Result<Vec<u8>, String> {
        let scene = commands_particles::render_scene(self, self.scene.clone());
        commands_compositor::camera_png(self, &scene, samples)
    }
}

/// A stored `f32` as the `f64` of the shortest decimal that gives it back (`0.4`, not
/// `0.4000000059604645`), as reads give numbers: a value read and written back is the stored one.
/// Not finite: 0.
pub(crate) fn short(value: f32) -> f64 {
    let value = if value.is_finite() { value } else { 0.0 };
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// An image's id wherever an agent or the editor sees it (parameters, answers, inspect): its asset
/// reference, `kition-asset:<sha256>`, the `Image` type's tool id. The scene's own records name an
/// image by the hash alone.
pub(crate) fn image_id(hash: &str) -> String {
    kition_kit::kdm::asset::asset_ref(hash)
}

/// [`image_id`] of an image the scene may name, `null` for none.
pub(crate) fn image_id_value(hash: Option<&str>) -> Value {
    hash.map_or(Value::Null, |hash| Value::String(image_id(hash)))
}

/// The hash an image id names; refused unless it is `kition-asset:<sha256>`.
pub(crate) fn image_hash(id: &str) -> Result<String, String> {
    kition_kit::kdm::asset::asset_hash_of(id)
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid-params: {id:?} is not an image id (`kition-asset:<sha256>`, as `image.list` and inspect give it)"))
}

/// An image of the scene as a PNG at most `side` pixels on its longer side (a high dynamic range
/// image clipped to what a screen shows), for thumbnails; `None` when there is no such image.
pub fn image_preview(scene: &kition_scene_model::Scene, id: &str, side: u32) -> Option<Vec<u8>> {
    let image = scene.image(&image_hash(id).ok()?)?;
    let (width, height, rgba) = kition_scene_raster::texture::decode_rgba(image)?;
    let side = side.clamp(1, 1024) as usize;
    let step = width.max(height).div_ceil(side).max(1);
    let (out_width, out_height) = (width.div_ceil(step), height.div_ceil(step));
    let mut out = Vec::with_capacity(out_width * out_height * 4);
    for y in 0..out_height {
        for x in 0..out_width {
            let at = ((y * step).min(height - 1) * width + (x * step).min(width - 1)) * 4;
            out.extend(rgba.get(at..at + 4).unwrap_or(&[0, 0, 0, 255]));
        }
    }
    encode_png(u32::try_from(out_width).ok()?, u32::try_from(out_height).ok()?, &out).ok()
}

/// RGBA8 as a PNG file.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| format!("failed: {error}"))?;
        writer.write_image_data(rgba).map_err(|error| format!("failed: {error}"))?;
    }
    Ok(out)
}

/// Asks for the package's fonts that the strings in `value` need, and adds their families.
fn want_fonts_for_strings(value: &Value, families: &mut BTreeSet<&'static str>) {
    match value {
        Value::String(text) => families.extend(kition_scene_model::text::want_fonts_for(text)),
        Value::Array(items) => items.iter().for_each(|item| want_fonts_for_strings(item, families)),
        Value::Object(fields) => fields.values().for_each(|item| want_fonts_for_strings(item, families)),
        _ => {}
    }
}

impl SceneDocument {
    /// The families of the package's fonts that the scene's text objects need and whose files have
    /// not come; it asks for those.
    fn fonts_to_come(&self) -> BTreeSet<&'static str> {
        if !kition_scene_model::text::awaits_fonts() {
            return BTreeSet::new();
        }
        let texts = self.scene().objects.iter().filter_map(|object| if let ObjectData::Text(text) = &object.data { Some(text) } else { None });
        texts.flat_map(|text| kition_scene_model::text::want_fonts_for(&text.body)).collect()
    }
}

impl KitDocument for SceneDocument {
    /// Opens a `.kscene` file: its content (the same document, the same object ids) as a KDM state
    /// on a new line of changes.
    fn open(_name: &str, bytes: &[u8]) -> Result<Self, String> {
        let blobs = SharedBlobs::default();
        let (file, kdm_state) = open_file(bytes, &blobs)?;
        let mut doc = Self::attach(kdm_state, blobs, Editor::default());
        doc.extra = file.extra;
        Ok(doc)
    }

    /// A new document: the starter scene, written in the KDM state's creating transaction.
    fn create(_name: &str, width: u32, height: u32) -> Result<Self, String> {
        let scene = Scene::starter();
        let blobs = SharedBlobs::default();
        let (kdm_state, written) =
            KdmState::create_with(kition_scene_kdm::schema(), DocId::new(), ActorId::random(), &Origin::system("create"), |tx| {
                write::write_scene(tx, &scene)
            })
            .map_err(|error| error.to_string())?;
        for blob in written.assets {
            blobs.insert(&blob.hash, &blob.bytes)?;
        }
        let kdm_state = KitSession::from_kdm_state(kdm_state, Box::new(blobs.clone())).map_err(|error| error.to_string())?;
        let cube = scene.object_named("Cube").map(|object| object.id);
        let editor = Editor { selected: cube.into_iter().collect(), active: cube, ..Editor::default() };
        let mut doc = Self::attach(kdm_state, blobs, editor);
        // The size the host asks for, until the editor says how large its canvas is.
        if (1..=MAX_VIEWPORT).contains(&width) && (1..=MAX_VIEWPORT).contains(&height) {
            doc.session.width = width;
            doc.session.height = height;
        }
        Ok(doc)
    }

    fn width(&self) -> u32 {
        self.session.width
    }

    fn height(&self) -> u32 {
        self.session.height
    }

    /// What is in the scene: its objects (cameras and lights among them) and materials, `empty`
    /// with no object.
    fn summary(&self) -> String {
        let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        match self.scene.objects.len() {
            0 => "empty".to_owned(),
            objects => format!("{}, {}", count(objects, "object"), count(self.scene.materials.len(), "material")),
        }
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn dirty(&self) -> bool {
        self.saved.unsaved()
    }

    fn render(&self, x: f64, y: f64, scale: f64, width: u32, height: u32) -> Result<Vec<u8>, String> {
        if !(x.is_finite() && y.is_finite() && scale.is_finite() && scale > 0.0)
            || width > kition_kit::MAX_RENDER_SIDE
            || height > kition_kit::MAX_RENDER_SIDE
        {
            return Err("invalid-params: the render area is out of range".into());
        }
        Ok(self.with_frame(|cached| {
            kition_kit::raster::render(
                kition_kit::raster::Frame { rgba: &cached.rgba, width: cached.width, height: cached.height },
                x,
                y,
                scale,
                width,
                height,
            )
        }))
    }

    fn render_area(&self, x0: i32, y0: i32, x1: i32, y1: i32, width: u32, height: u32) -> Result<Vec<u8>, String> {
        if width > kition_kit::MAX_RENDER_SIDE || height > kition_kit::MAX_RENDER_SIDE {
            return Err("invalid-params: the render area is too large".into());
        }
        Ok(self.with_frame(|cached| {
            kition_kit::raster::render_area(
                kition_kit::raster::Frame { rgba: &cached.rgba, width: cached.width, height: cached.height },
                x0,
                y0,
                x1,
                y1,
                width,
                height,
            )
        }))
    }

    fn execute(&mut self, command: &str, params: Value) -> Result<Value, String> {
        if agent::in_agent_form(self, command, &params) {
            return agent::execute(self, command, &params).map_err(typed);
        }
        commands::execute(self, command, &params).map_err(typed)
    }

    fn inspect(&self) -> Result<Value, String> {
        let inspected = inspect::whole(self);
        Ok(if agent::reads_for_agent() { agent::reads(self, inspected) } else { inspected })
    }

    /// The scene as an agent reads it, in the headless kit and through the person's open editor
    /// alike (`ai/inspect`): typed ids, `kdm.Color` colours, keys by property, no person's undo
    /// labels ([`agent::reads`]). The editor's own reads stay [`KitDocument::inspect`].
    fn agent_inspect(&self) -> Result<Value, String> {
        Ok(agent::reads(self, inspect::whole(self)))
    }

    fn package_resources(&self) -> Vec<String> {
        self.fonts_to_come();
        kition_kit::resources::paths(kition_kit::resources::FONTS, kition_scene_model::text::wanted_files())
    }

    fn add_package_resource(path: &str, bytes: Vec<u8>) -> bool {
        kition_kit::resources::file_of(kition_kit::resources::FONTS, path)
            .is_some_and(|file| kition_scene_model::text::add_package_font(file, bytes) > 0)
    }

    /// Only the kit's own fonts: a command may store what it reads of a text's letters
    /// (their mesh, an origin, a bake; also of the text a step before it in a batch adds), so it waits
    /// for the fonts the scene's texts and its own are set in.
    fn command_fonts(&self, _command: &str, params: &Value) -> Vec<kition_kit::fonts::FontUse> {
        let mut families = self.fonts_to_come();
        if kition_scene_model::text::awaits_fonts() {
            want_fonts_for_strings(params, &mut families);
        }
        families.into_iter().map(kition_kit::fonts::FontUse::family).collect()
    }

    fn commands(&self) -> Vec<KitCommand> {
        let mut commands: Vec<kition_kit::KitCommand> = { commands::catalogue(self) };
        described::fill(&mut commands);
        kition_kit::files::declare(&mut commands, files::FILES);
        for command in &mut commands {
            command.reads = acts::reads(&command.id);
            command.targets = acts::targets(command.schema.as_ref());
            // A command that names its objects may name them by a world point instead (a place).
            if let Some(schema) = command.schema.as_mut().and_then(Value::as_object_mut)
                && (schema.contains_key("object") || schema.contains_key("objects"))
            {
                schema.insert(place::PICK.into(), place::pick_schema());
            }
            command.places = place::places(&command.id, command.schema.as_ref());
            command.objects = params::object_parameters(&command.id, command.schema.as_ref(), command.targets);
            command.object_types = params::object_types(&command.id, command.objects, command.targets);
            command.name_field = command.targets.map(|_| "name");
            command.name_params = params::name_parameters(&command.id, command.object_types, command.targets);
            command.position_independent = place::POSITION_INDEPENDENT.contains(&command.id.as_str());
        }
        // The commands an agent runs, in the forms it writes.
        agent::describe(self, &mut commands);
        commands
    }

    fn agent_commands(&self) -> Vec<KitCommand> {
        self.commands().into_iter().filter(|command| !kition_kit::comments::NAVIGATION.contains(&command.id.as_str())).collect()
    }

    fn disabled_commands(&self) -> Vec<String> {
        commands::disabled(self)
    }

    fn batch_applied(&mut self) {
        // A raw write of the batch: what it wrote the kit does not know. When it started the
        // batch's step (no command of the batch did), the step gets the batch's label; a command
        // of the batch after it joins that label (`History::record`).
        self.history.untold = true;
        for scope in [UndoScope::Person, UndoScope::Agent] {
            let depth = self.kdm_state.undo_depth(scope);
            if self.kdm_state.in_undo_group() && self.history.of(scope).undo.len() < depth {
                self.history.record(scope, MODEL_BATCH_LABEL, rests::Touched::default(), depth, false);
            }
        }
        self.kdm_state_changed();
    }

    /// The scene as a `.kscene` file: the document's content (no history, rule M16b), naming its
    /// meshes, hair and images by asset references whose bytes the host keeps (`KitModel` M25, M30);
    /// nothing of the person's session (the view state is the host's), so the same content saves
    /// to the same bytes in every session. The content is `KdmState::content_snapshot` (kition-sdk
    /// data model 7.3 and 7.4): it depends on the state alone. Entries another program put in the
    /// file are written back as they came; a scene opened from a package saves as a package
    /// ([`SceneDocument::save_package`]), and so does every scene of a process with no host to keep
    /// its assets ([`saves_packages`]).
    fn save(&self, _name: Option<&str>) -> Result<Vec<u8>, String> {
        let bytes = self.file_bytes()?;
        if self.writes_later {
            self.saved.gave(self.kdm_state.kdm_state());
        }
        Ok(bytes)
    }

    /// Records that the file holds the last save (no edit: the scene, the revision and the undo
    /// histories stay as they are).
    fn mark_saved(&mut self) {
        self.saved.saved(self.kdm_state.kdm_state());
    }

    /// The bytes of the last save did not reach the file: the scene is as unsaved as before.
    fn save_dropped(&mut self) {
        self.saved.dropped();
    }

    /// Takes another program's save of this clean session's file (`fresh`, the file read again)
    /// into the live KDM state instead of replacing it: only the file's difference is imported,
    /// outside both undo histories, so the session's own steps stay undoable and keep the file's
    /// edits; ids, the editor state and the blobs stay ([`SceneDocument::reread_file`]).
    fn reconcile_reread(&mut self, fresh: &Self) -> Result<bool, String> {
        self.reread_file(fresh)
    }

    /// The copy a premise plan runs a step on: this KDM state's state with the bytes of every mesh,
    /// hair and image it names. Without it Kition opens the KDM state's snapshot alone, whose meshes
    /// have no bytes (a mesh's faces are an attachment), so a step naming faces of a mesh was
    /// refused on the copy ("has faces 0 to 0").
    fn fork_for_premises(&self) -> Result<Self, String> {
        let snapshot = self.kdm_state.snapshot().map_err(|error| error.to_string())?;
        let mut copy = Self::open_with_kdm_state("", &[], &snapshot, &self.asset_bundle())?;
        copy.extra = self.extra.clone();
        Ok(copy)
    }

    /// A file as a new document (`KitTemplates 1.0` TI1): a `.kscene` holds a copy of its KDM
    /// state under a new id ([`file_state`], the functions the headless `file.fork` uses).
    fn fork_file(bytes: &[u8], _format: &str) -> Result<Vec<u8>, String> {
        kition_kit::session::fork_embedded(bytes, kition_scene_kdm::schema(), file_state::embedded_kdm_state, file_state::replace_kdm_state)
    }

    /// A template as a new document (TI5): a `.kscene` keeps no times, revision or properties and
    /// Scene has no template format, so only its comments change: left out unless the caller
    /// keeps them (`kition_kit::session::instantiate_embedded` with the functions of [`file_state`]).
    fn instantiate_format(
        bytes: &[u8],
        format: &str,
        params: &kition_kit::template::InstantiateFormatParams,
    ) -> Result<kition_kit::template::InstantiatedFormat, kition_kit::template::TemplateError> {
        kition_kit::session::instantiate_embedded(
            bytes,
            format,
            params,
            kition_scene_kdm::schema(),
            file_state::embedded_kdm_state,
            file_state::replace_kdm_state,
        )
    }

    fn check(&self) -> Vec<kition_kit::diagnostics::Diagnostic> {
        check::check(&self.scene, self.absent())
    }

    /// The object selection and the active object, the mode and the edited mesh's selected
    /// vertices (and the other modes' sessions), the current frame, and the viewport, as an opaque
    /// snapshot (`context::CallState`).
    fn editor_state(&self) -> Value {
        self.state_value()
    }

    /// Puts back what [`KitDocument::editor_state`] answered, leaving out what the scene no longer
    /// has (a call may delete what it selected); a state this document did not answer (the live
    /// session's, on its file read again) is refused by name when the scene lacks what it names
    /// (`deleted selected object 4`). No edit.
    fn restore_editor_state(&mut self, saved: &Value) -> Result<(), String> {
        self.restore_state(saved)
    }

    /// Sets what a call acts on and when: `on`, object ids or names as scene_inspect lists them,
    /// becomes the selection (the last one the active object); `time`, seconds from the first
    /// frame as `file.render`'s `target.time` counts them, the current frame (the frame that starts
    /// at or before it). A scene has no parts. An object or a time the scene lacks is refused,
    /// saying what is valid, and nothing changes. No edit.
    fn set_context(&mut self, context: &kition_kit::CallContext) -> Result<(), String> {
        self.set_call_context(context).map_err(typed)
    }

    /// What a call depends on ([`place::under`]): a world point's object and `covers`, and the
    /// premises the kit states for the commands whose code was read for them; no edit.
    fn under(&self, command: &str, params: &Value) -> Result<Option<kition_kit::Under>, String> {
        // An agent's step in its own form: the editor's form it runs as (a step in no agent form is
        // read as the editor's; an agent's such step is refused when it runs).
        let translated = agent::step_for_guard(self, command, params);
        let (command, params) = match &translated {
            Some((command, params)) => (*command, params),
            None => (command, params),
        };
        let schema = commands::schema_of(self, command);
        let objects = schema.map_or(&[][..], |schema| params::object_parameters(command, Some(schema), acts::targets(Some(schema))));
        let under = place::under(&self.scene, self.rests_editor(), command, schema, objects, params).map_err(typed)?;
        let under = commands_compositor::under(self, command, under, params).map_err(typed)?;
        Ok(under.map(|under| agent::typed_under(&self.scene, under)))
    }

    /// [`KitDocument::under`] for one step of a run, also on the copy a premise plan reads after
    /// the run's earlier steps. A step that rests on nothing beyond the guard's defaults answers an
    /// empty `Under` rather than none: kition-headless answers none as `command_disabled` ("names
    /// nothing this kit can tell by its place"), which a planned read takes as unavailable and
    /// refuses as unknown (a curve's `curve.select` after `mode.shape`). Both say the same to the
    /// guard: no premise of the kit's own.
    fn under_step(&self, command: &str, params: &Value, _step: &kition_kit::PremiseStep) -> Result<Option<kition_kit::Under>, String> {
        // A run creates a material without assigning it to the editor's selection.
        let mut under = if command == "material.new" {
            let mut explicit = params.clone();
            if let Some(fields) = explicit.as_object_mut() {
                fields.insert("assign".into(), Value::Bool(false));
            }
            self.under(command, &explicit)?
        } else {
            self.under(command, params)?
        }
        .unwrap_or_default();
        // Appending to the scene needs the root to exist. It reads no sibling or
        // sibling order, even if an earlier step in this run changed root settings.
        if matches!(command, "mesh.add" | "light.add" | "empty.add" | "curve.add" | "text.add" | "lattice.add" | "material.new") {
            under.premises.push(rests::Need::of(&[]).premise(&rests::On::Scene));
        }
        Ok(Some(under))
    }

    /// Whether the objects others changed were at a world point at the agent's basis
    /// ([`place::covered`]); no edit.
    fn covered(&self, command: &str, params: &Value, objects: &[kition_kit::CoveredAsk]) -> Result<Option<kition_kit::CoveredAt>, String> {
        if let Some(answer) = commands_compositor::covered(self, command, params, objects).map_err(typed)? {
            return Ok(answer);
        }
        place::covered(&self.scene, params, objects).map_err(typed)
    }

    /// Objects whose world transforms depend on each asked object, including constrained objects.
    fn carried(&self, ids: &[Value], changes: &[Value]) -> Result<Vec<kition_kit::Carried>, String> {
        Ok(ids
            .iter()
            .filter_map(|value| {
                let id = agent::tool_id(value)?;
                if !place::carries_transform(id, changes) {
                    return None;
                }
                self.scene.object(id).ok()?;
                let count = place::carried(&self.scene, &[id]);
                (count > 0).then(|| kition_kit::Carried {
                    id: agent::typed_as(agent::Kind::Object, id),
                    carries: kition_kit::Carries { count: count as u64, what: "world transform".into() },
                })
            })
            .collect())
    }

    /// A mesh's topology and local bounds ([`place::derived`]), computed now; no edit.
    fn derived(&self, ids: &[Value], names: &[String]) -> Result<Vec<kition_kit::DerivedValues>, String> {
        place::derived(&self.scene, ids, names).map_err(typed)
    }
}

/// A refusal with its reason typed (`kition_kit::failure`), read from the reason code the kit's
/// messages start with, so a host answers its error code without reading the wording: an unknown
/// command is `command_not_found`; wrong parameters, and an object, material or element the scene
/// lacks, `invalid_params`; a command that cannot run now (nothing selected, the wrong mode)
/// `command_disabled`. Other failures (a change the scene refuses, a damaged file) keep no reason.
pub(crate) fn typed(error: String) -> String {
    use kition_kit::failure::{CommandFailure, FAILURE_SEPARATOR, failure};
    // Already typed: a reason given, or a refusal of the parameters with its errors
    // (`kition_kit::schema::refusal`, which hosts read as `invalid_params`).
    if error.contains(FAILURE_SEPARATOR) || kition_kit::schema::parse_refusal(&error).is_some() {
        return error;
    }
    let reason = match error.split_once(':').map(|(code, _)| code) {
        Some("unknown-command") => CommandFailure::NotFound,
        Some("invalid-params" | "not-found") => CommandFailure::InvalidParams,
        Some("not-allowed") => CommandFailure::Disabled,
        _ => return error,
    };
    failure(reason, error)
}

/// A `.kscene` file opened: its parts and its content as a KDM state on a new line of changes (checked against
/// the docId `meta.json` names); the assets a package carries put in `blobs`.
pub(crate) fn open_file(bytes: &[u8], blobs: &SharedBlobs) -> Result<(kition_scene_kscene::Container, KitSession<SceneModel>), String> {
    let file = kition_scene_kscene::read(bytes).map_err(|error| error.to_string())?;
    blobs.insert_all(&kition_scene_kscene::packed(&file.extra).collect::<Vec<_>>());
    let loaded = file_state::load_content(&file.content)?;
    // Assets a session of this process still holds come as the host's store would hand them over
    // (a geometry's parts list first, then the parts it names).
    loop {
        let missing: Vec<String> =
            read::asset_hashes(&loaded, blobs).into_iter().filter(|hash| kition_kit::session::BlobSource::get(blobs, hash).is_none()).collect();
        let found: Vec<(String, std::sync::Arc<[u8]>)> =
            missing.into_iter().filter_map(|hash| kition_scene_kdm::blobs::recall(&hash).map(|bytes| (hash, bytes))).collect();
        if found.is_empty() {
            break;
        }
        for (hash, bytes) in found {
            blobs.insert(&hash, &bytes)?;
        }
    }
    let kdm_state = KitSession::from_kdm_state(loaded, Box::new(blobs.clone())).map_err(|error| format!("damaged: {error}"))?;
    let doc_id = kdm_state.kdm_state().doc_id().to_string();
    if file.meta.doc_id != doc_id {
        return Err(format!("damaged: meta.json names document {}, the content {doc_id}", file.meta.doc_id));
    }
    Ok((file, kdm_state))
}

impl KitSessionDocument for SceneDocument {
    type Model = SceneModel;

    fn session(&self) -> &KitSession<SceneModel> {
        &self.kdm_state
    }

    fn session_mut(&mut self) -> &mut KitSession<SceneModel> {
        &mut self.kdm_state
    }

    /// Runs a command as `origin`: the KDM state records it as theirs, and it undoes in their
    /// scope. Contract 1's `execute` is this with the host's person.
    ///
    /// An agent's command (not a person's) given what it acts on or when (`objects`, `object`,
    /// `elements`, `frame`, `time`) leaves the selection, the active object, the mode, the current
    /// frame and the viewport as they were, whatever it moved on the way, also when it fails; only
    /// a command whose work is moving them (`select.*`, `mode.*`, `frame.*`, `view.*`, …) keeps its
    /// effect. A person's commands keep the editor's own behaviour (a duplicate selects the copies).
    fn execute_as(&mut self, command: &str, params: Value, origin: &Origin) -> Result<Value, String> {
        let by_agent = origin.kind == kition_kit::kdm::OriginKind::Agent;
        // The kit's own check is an allow-list: in the process that serves agents (the headless
        // `kition-scene`), an agent runs the commands offered to it and the ones Kition's tools run
        // on its connection; a command new to the kit is a person's until it is offered.
        if by_agent && agent::reads_for_agent() {
            agent::refuse_unoffered(self, command).map_err(typed)?;
        }
        // An agent's call, and a host's through the tools, is in the agent's forms (typed ids, one
        // form per value); a command that is not offered has the editor's form alone.
        let listed = kition_kit::dispatch::takes_listed_form(origin.kind);
        let previous = std::mem::replace(&mut self.origin, origin.clone());
        let kept = (origin.kind != kition_kit::kdm::OriginKind::Person
            && ((listed && agent::offered(command)) || acts::names_what_or_when(&params))
            && !acts::moves_the_editor(command))
        .then(|| self.snapshot());
        let result = if listed || agent::in_agent_form(self, command, &params) {
            agent::execute(self, command, &params)
        } else {
            commands::execute(self, command, &params)
        };
        if let Some(kept) = kept {
            self.put_back(&kept);
        }
        self.origin = previous;
        result.map_err(typed)
    }

    fn import_changes(&mut self, bytes: &[u8]) -> Result<Damage, String> {
        if let Some(request) = kition_kit::kdm::live_port::LiveRequest::from_import(bytes) {
            return self.import_live(request);
        }
        let damage = self.kdm_state.import_changes(bytes).map_err(|error| error.to_string())?;
        if damage != Damage::None {
            self.follow_remote();
            self.saved.changed();
        }
        Ok(damage)
    }

    /// A draft's changes taken in as one undo step of the person, whoever made the draft (KitModel
    /// M12a): the KDM state records it in the person's history (none for a `system` or `import`
    /// origin), and the labels name it [`MERGE_DRAFT_LABEL`] with what it wrote.
    fn merge_changes(&mut self, bytes: &[u8], origin: &Origin) -> Result<(Option<UndoScope>, Damage), String> {
        let before = self.kdm_state.model().stored.clone();
        let (scope, damage) = self.kdm_state.merge_changes(bytes, origin).map_err(|error| error.to_string())?;
        if damage != Damage::None {
            if let Some(scope) = scope {
                self.recorded_outside(scope, MERGE_DRAFT_LABEL, &before);
            }
            self.kdm_state_changed();
        }
        Ok((scope, damage))
    }

    /// A snapshot's state written over the scene as one transaction of `origin` (a checkpoint
    /// restored): one undo step in `origin`'s scope, named [`RESTORE_VERSION_LABEL`].
    fn restore_state(&mut self, snapshot: &[u8], origin: &Origin) -> Result<Damage, String> {
        let before = self.kdm_state.model().stored.clone();
        let damage = self.kdm_state.restore_state(snapshot, origin).map_err(|error| error.to_string())?;
        if damage != Damage::None {
            if let Some(scope) = UndoScope::of(origin.kind) {
                self.recorded_outside(scope, RESTORE_VERSION_LABEL, &before);
            }
            self.kdm_state_changed();
        }
        Ok(damage)
    }

    fn undo(&mut self) -> Result<(bool, Damage), String> {
        self.undo_in(UndoScope::Person)
    }

    fn redo(&mut self) -> Result<(bool, Damage), String> {
        self.redo_in(UndoScope::Person)
    }

    fn undo_in(&mut self, scope: UndoScope) -> Result<(bool, Damage), String> {
        let done = self.step_history(scope, true)?;
        Ok((done, if done { Damage::Full } else { Damage::None }))
    }

    fn redo_in(&mut self, scope: UndoScope) -> Result<(bool, Damage), String> {
        let done = self.step_history(scope, false)?;
        Ok((done, if done { Damage::Full } else { Damage::None }))
    }
}

kition_kit::export_kit_document!(SceneDocument as "SceneDocument");
kition_kit::export_kit_session!(SceneDocument as "SceneDocument");
kition_kit::export_kit_tools!(SceneDocument as "SceneDocument");

/// The Scene kit's extras on the exported class.
#[cfg(target_arch = "wasm32")]
mod web {
    use kition_kit::wasm_bindgen::prelude::*;

    use crate::__kition_kit_export::WebDocument;

    #[wasm_bindgen(js_class = "SceneDocument", wasm_bindgen = kition_kit::wasm_bindgen)]
    impl WebDocument {
        /// The scene rendered through its camera, as PNG bytes (`samples` per side, 1 to 4).
        #[wasm_bindgen(js_name = renderImage)]
        pub fn render_image(&self, samples: u32) -> Result<Vec<u8>, JsError> {
            self.0.render_png(samples).map_err(|error| JsError::new(&error))
        }

        /// Has the page's GPU draw a fast render (`samples` per side, 1 to 4), the picture
        /// `file.export` writes, while the engine goes on, and answers its number: `gpuImage` has the
        /// picture. One of this document under way is forgotten.
        #[wasm_bindgen(js_name = gpuRender)]
        pub fn gpu_render(&self, samples: u32) -> u32 {
            self.0.gpu_render(samples)
        }

        /// A render's picture as PNG bytes, once: nothing while it is drawn, and no bytes at all when
        /// the page's GPU cannot draw it as the software renderer does.
        #[wasm_bindgen(js_name = gpuImage)]
        pub fn gpu_image(&self, number: u32) -> Result<Option<Vec<u8>>, JsError> {
            self.0.gpu_picture(number).transpose().map_err(|error| JsError::new(&error))
        }

        /// Makes the movie that `file.export` writes with these parameters (JSON), of the scene as it
        /// is now, while the engine goes on, and answers its number: `movieFile` has the file. One
        /// of this document under way is given up.
        #[wasm_bindgen(js_name = movieStart)]
        pub fn movie_start(&self, params: &str) -> Result<u32, JsError> {
            let params = serde_json::from_str(params).map_err(|error| JsError::new(&error.to_string()))?;
            self.0.movie_start(&params).map_err(|error| JsError::new(&error))
        }

        /// How far the movie is, as JSON: the frames `drawn`, and all `frames`.
        #[wasm_bindgen(js_name = movieProgress)]
        pub fn movie_progress(&self) -> String {
            self.0.movie_progress().to_string()
        }

        /// A movie's file, once: nothing while it is made.
        #[wasm_bindgen(js_name = movieFile)]
        pub fn movie_file(&self, number: u32) -> Result<Option<Vec<u8>>, JsError> {
            self.0.movie_file(number).transpose().map_err(|error| JsError::new(&error))
        }

        /// Gives up a movie, whether it is being made or made.
        #[wasm_bindgen(js_name = movieCancel)]
        pub fn movie_cancel(&self, number: u32) {
            self.0.movie_give_up(number);
        }

        /// Advances the path-traced render by about `budget` milliseconds; answers its progress
        /// as JSON.
        #[wasm_bindgen(js_name = traceStep)]
        pub fn trace_step(&mut self, budget: f64) -> Result<String, JsError> {
            self.0.trace_step(budget).map(|value| value.to_string()).map_err(|error| JsError::new(&error))
        }

        /// The path-traced picture so far, as PNG bytes.
        #[wasm_bindgen(js_name = traceImage)]
        pub fn trace_image(&self) -> Result<Vec<u8>, JsError> {
            self.0.trace_png().map_err(|error| JsError::new(&error))
        }

        /// Starts tracing one shard of a render split across workers (JSON: `index`, `count`,
        /// and `render.trace.start`'s options); answers its progress as JSON.
        #[wasm_bindgen(js_name = traceShard)]
        pub fn trace_shard(&mut self, json: &str) -> Result<String, JsError> {
            self.0.trace_shard(json).map(|value| value.to_string()).map_err(|error| JsError::new(&error))
        }

        /// The rows of the render under way so far, for `traceMerge`.
        #[wasm_bindgen(js_name = traceSums)]
        pub fn trace_sums(&self) -> Result<Vec<u8>, JsError> {
            self.0.trace_sums().map_err(|error| JsError::new(&error))
        }

        /// Merges a shard's `traceSums` into the render started with `collect`; answers its
        /// progress as JSON.
        #[wasm_bindgen(js_name = traceMerge)]
        pub fn trace_merge(&mut self, sums: &[u8]) -> Result<String, JsError> {
            self.0.trace_merge(sums).map(|value| value.to_string()).map_err(|error| JsError::new(&error))
        }

        /// The scene as it is now, as a package for workers to open (`save_package`: a worker is
        /// its own engine and holds no asset, so the file carries the meshes' and images' bytes;
        /// nothing is marked saved). The file holds no current frame: the render dialog gives the
        /// workers the frame it shows.
        #[wasm_bindgen(js_name = traceSnapshot)]
        pub fn trace_snapshot(&mut self) -> Result<Vec<u8>, JsError> {
            self.0.save_package().map_err(|error| JsError::new(&error))
        }

        /// An image's encoded bytes by its id (`kition-asset:<sha256>`; empty when the scene has no
        /// such image).
        #[wasm_bindgen(js_name = imageBytes)]
        pub fn image_bytes(&self, id: &str) -> Vec<u8> {
            crate::image_hash(id).ok().and_then(|hash| self.0.scene().image(&hash).map(|image| image.bytes.to_vec())).unwrap_or_default()
        }

        /// One frame of the GPU viewport as JSON: view, objects, materials, lights, overlays.
        #[wasm_bindgen(js_name = glScene)]
        pub fn gl_scene(&self) -> String {
            self.0.gl_scene().to_string()
        }

        /// The transform under way, quickly (`modal.pointer`, `modal.key`, `modal.state` without
        /// moving the revision): answers it as JSON, with the GPU viewport's frame when `frame`.
        #[wasm_bindgen(js_name = modalStep)]
        pub fn modal_step(&mut self, command: &str, params: &str, frame: bool) -> Result<String, JsError> {
            self.0.modal_step(command, params, frame).map_err(|error| JsError::new(&error))
        }

        /// Whether the editor's GPU viewport draws the picture now: a tool's event then repaints
        /// no software picture (it is drawn when asked for).
        #[wasm_bindgen(js_name = glShown)]
        pub fn gl_shown(&mut self, on: bool) {
            self.0.set_gl_shown(on);
        }

        /// How many software pictures the document has drawn (for tests and measuring).
        #[wasm_bindgen(js_name = softwareFrames)]
        pub fn software_frames(&self) -> f64 {
            self.0.software_frames() as f64
        }

        /// One object's geometry for the GPU viewport, as the viewport draws it.
        #[wasm_bindgen(js_name = glMesh)]
        pub fn gl_mesh(&self, id: u32, tangents: bool) -> Result<Vec<u8>, JsError> {
            self.0.gl_mesh(id, tangents).map_err(|error| JsError::new(&error))
        }

        /// The world image for the GPU viewport as linear floats (empty without one).
        #[wasm_bindgen(js_name = glWorld)]
        pub fn gl_world(&self) -> Vec<u8> {
            self.0.gl_world()
        }

        #[wasm_bindgen(js_name = imagePreview)]
        pub fn image_preview(&self, id: &str, side: u32) -> Vec<u8> {
            crate::image_preview(self.0.scene(), id, side).unwrap_or_default()
        }
    }
}
