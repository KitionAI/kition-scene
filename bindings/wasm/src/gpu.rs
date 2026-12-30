//! Fast camera renders by the page's GPU, which draws them while the engine goes on answering.
//! What it cannot draw as the software renderer does it leaves to that.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::lock::Mutex;
use kition_kit::wasm_bindgen::{JsCast, JsValue};
use kition_scene_gpu::Gpu;
use kition_scene_model::Scene;
use kition_scene_raster::{Canvas, MeshCache, RenderOptions};

use crate::SceneDocument;
use crate::commands_compositor::{compositing, developed};

thread_local! {
    /// The page's GPU, once it was asked for: `None` when it has none that can draw. It draws one
    /// picture at a time, the next ones wait here.
    static PAGE_GPU: Rc<Mutex<Option<Option<Gpu>>>> = Rc::default();
    /// The number of the last render or movie that a document of the page began.
    static LAST: Cell<u32> = const { Cell::new(0) };
}

/// A number that no other render or movie of the page has.
pub(crate) fn numbered() -> u32 {
    LAST.set(LAST.get().wrapping_add(1));
    LAST.get()
}

/// How long a picture waits for its shaders to be compiled before it is left to the software renderer,
/// in milliseconds. A browser that met them before needs a second or so, one that did not much longer:
/// it goes on with them, for the next picture.
const PATIENCE: i32 = 3000;

/// How far a render is.
#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Compiling,
    Drawing,
    /// It has its picture, or nobody waits for one any more.
    Over,
}

/// A render, and its picture as a PNG once it is there: empty when the GPU leaves it to the software
/// renderer.
#[derive(Default)]
struct Drawing {
    number: u32,
    stage: Cell<Stage>,
    picture: Cell<Option<Result<Vec<u8>, String>>>,
}

impl Drawing {
    fn end(&self, picture: Result<Vec<u8>, String>) {
        if self.stage.replace(Stage::Over) != Stage::Over {
            self.picture.set(Some(picture));
        }
    }

    /// Its shaders are compiled: whether its picture is still waited for.
    fn compiled(&self) -> bool {
        let waited = self.stage.get() != Stage::Over;
        if waited {
            self.stage.set(Stage::Drawing);
        }
        waited
    }
}

/// A document's render under way, or its last one until the editor takes the picture. Nobody waits for
/// it once another takes its place or the document is closed.
#[derive(Default)]
pub(crate) struct Render(RefCell<Held>);

#[derive(Default)]
struct Held(Rc<Drawing>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.stage.set(Stage::Over);
    }
}

/// A camera render by the page's GPU, ready to be [`developed`]; `None` when it leaves that to the
/// software renderer, or `go_on` says no once its shaders are compiled. A GPU that failed is let go,
/// and opened again for the next picture.
pub(crate) async fn canvas(
    scene: &Scene,
    options: &RenderOptions,
    meshes: &RefCell<MeshCache>,
    go_on: impl Fn() -> bool,
) -> Result<Option<Canvas>, String> {
    let page = PAGE_GPU.with(Rc::clone);
    let mut page = page.lock().await;
    if page.as_ref().is_none_or(|gpu| gpu.as_ref().is_some_and(|gpu| gpu.fault().is_some())) {
        *page = Some(Gpu::open().await.ok());
    }
    match &mut *page {
        Some(Some(gpu)) => gpu.render(scene, options, meshes, compositing(scene), go_on).await,
        _ => Ok(None),
    }
}

async fn drawn(scene: &Scene, samples: u32, meshes: &RefCell<MeshCache>, drawing: &Drawing) -> Result<Vec<u8>, String> {
    let options = RenderOptions { samples, ..RenderOptions::default() };
    let Some(canvas) = canvas(scene, &options, meshes, || drawing.compiled()).await? else { return Ok(Vec::new()) };
    crate::encode_png(scene.render.width, scene.render.height, &developed(scene, &canvas)?)
}

/// Lets the worker take its next messages, for so many milliseconds.
pub(crate) async fn pause(milliseconds: i32) {
    let next = js_sys::Promise::new(&mut |done, _| {
        let timer = js_sys::Reflect::get(&js_sys::global(), &"setTimeout".into());
        match timer.ok().and_then(|timer| timer.dyn_into::<js_sys::Function>().ok()) {
            Some(timer) => drop(timer.call2(&JsValue::NULL, &done, &milliseconds.into())),
            None => drop(done.call0(&JsValue::NULL)),
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(next).await;
}

impl SceneDocument {
    /// Has the page's GPU draw the scene as it is now, as `file.export` renders it, and answers the
    /// render's number: one of this document under way is forgotten.
    pub(crate) fn gpu_render(&self, samples: u32) -> u32 {
        let scene = crate::commands_particles::render_scene(self, self.scene.clone());
        let meshes = Rc::clone(&self.meshes);
        let number = numbered();
        let drawing = Rc::new(Drawing { number, ..Drawing::default() });
        self.render.0.replace(Held(Rc::clone(&drawing)));
        let waited = Rc::clone(&drawing);
        wasm_bindgen_futures::spawn_local(async move {
            let picture = drawn(&scene, samples, &meshes, &drawing).await;
            drawing.end(picture);
        });
        wasm_bindgen_futures::spawn_local(async move {
            pause(PATIENCE).await;
            if waited.stage.get() == Stage::Compiling {
                waited.end(Ok(Vec::new()));
            }
        });
        number
    }

    /// The picture of a [`SceneDocument::gpu_render`], once: `None` while it is drawn. A later one
    /// took the place of one that is cancelled.
    pub(crate) fn gpu_picture(&self, number: u32) -> Option<Result<Vec<u8>, String>> {
        let held = self.render.0.borrow();
        if held.0.number == number { held.0.picture.take() } else { Some(Err("cancelled".into())) }
    }
}
