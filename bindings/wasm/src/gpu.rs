//! Fast camera renders by the page's GPU, which draws them while the engine goes on answering.
//! What it cannot draw as the software renderer does it leaves to that.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kition_scene_gpu::Gpu;
use kition_scene_model::Scene;
use kition_scene_raster::{Canvas, MeshCache, RenderOptions};

use crate::SceneDocument;
use crate::commands_compositor::{compositing, developed};

thread_local! {
    /// The page's GPU, once it was asked for: `None` when it has none that can draw.
    static OPEN: RefCell<Option<Option<Rc<Gpu>>>> = const { RefCell::new(None) };
    /// The render under way, or the last one's picture until the editor takes it.
    static UNDER_WAY: RefCell<Rc<Drawing>> = RefCell::default();
}

/// A render's picture as a PNG once it is there: empty when the GPU leaves it to the software
/// renderer.
#[derive(Default)]
struct Drawing(Cell<Option<Result<Vec<u8>, String>>>);

/// The page's GPU. One that failed is let go, and opened again for the next picture.
async fn page_gpu() -> Option<Rc<Gpu>> {
    if let Some(known) = OPEN.with_borrow(Clone::clone)
        && known.as_ref().is_none_or(|gpu| gpu.fault().is_none())
    {
        return known;
    }
    let gpu = Gpu::open().await.ok().map(Rc::new);
    OPEN.set(Some(gpu.clone()));
    gpu
}

/// A camera render by the page's GPU, ready to be [`developed`]; `None` when it leaves that to the
/// software renderer.
pub(crate) async fn canvas(scene: &Scene, options: &RenderOptions, meshes: &RefCell<MeshCache>) -> Result<Option<Canvas>, String> {
    match page_gpu().await {
        Some(gpu) => gpu.render(scene, options, meshes, compositing(scene)).await,
        None => Ok(None),
    }
}

async fn drawn(scene: &Scene, samples: u32, meshes: &RefCell<MeshCache>) -> Result<Vec<u8>, String> {
    let options = RenderOptions { samples, ..RenderOptions::default() };
    let Some(canvas) = canvas(scene, &options, meshes).await? else { return Ok(Vec::new()) };
    crate::encode_png(scene.render.width, scene.render.height, &developed(scene, &canvas)?)
}

impl SceneDocument {
    /// Has the page's GPU draw the scene as it is now, as `file.export` renders it: a render under
    /// way is forgotten.
    pub(crate) fn gpu_render(&self, samples: u32) {
        let scene = crate::commands_particles::render_scene(self, self.scene.clone());
        let meshes = Rc::clone(&self.meshes);
        let drawing = Rc::new(Drawing::default());
        UNDER_WAY.set(Rc::clone(&drawing));
        wasm_bindgen_futures::spawn_local(async move {
            let picture = drawn(&scene, samples, &meshes).await;
            drawing.0.set(Some(picture));
        });
    }
}

/// The picture of the last [`SceneDocument::gpu_render`]; `None` while it is drawn.
pub(crate) fn picture() -> Option<Result<Vec<u8>, String>> {
    UNDER_WAY.with_borrow(|drawing| drawing.0.take())
}
