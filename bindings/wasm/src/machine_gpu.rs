//! Fast camera renders by the machine's GPU, in a process that asks for it ([`draws_with_gpu`]): pictures
//! and the frames of movies alike. It leaves to the software renderer what that draws as soon, and what it
//! cannot draw as that does: everything where there is no GPU, or a sandbox keeps it from the process.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use kition_scene_gpu::{Gpu, is_heavy};
use kition_scene_model::Scene;
use kition_scene_raster::shot::Shot;
use kition_scene_raster::{Canvas, MeshCache, RenderOptions};

static WANTED: AtomicBool = AtomicBool::new(false);
/// The machine's GPU, once a render needed it: `None` when it has none that can draw.
static MACHINE_GPU: OnceLock<Option<Gpu>> = OnceLock::new();

/// Has the machine's GPU draw this process's fast camera renders, where it draws them as the software
/// renderer does: for the headless `kition-scene`. The pictures of a process that does not ask for it are
/// the same on every machine to the last bit.
pub fn draws_with_gpu(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

/// The machine's GPU, unless something went wrong with it.
fn machine_gpu() -> Option<&'static Gpu> {
    MACHINE_GPU.get_or_init(|| Gpu::open().ok()).as_ref().filter(|gpu| gpu.fault().is_none())
}

/// Whether the machine's GPU is to draw a camera render.
pub(crate) fn draws(scene: &Scene, options: &RenderOptions, meshes: &mut MeshCache, hdr: bool) -> Result<bool, String> {
    if !WANTED.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let shot = Shot::new(scene, options, hdr, meshes)?;
    Ok(shot.picture(meshes).is_some_and(|picture| is_heavy(&picture)) && machine_gpu().is_some())
}

/// A camera render by the machine's GPU, with `hdr` one that keeps light brighter than white. `None` when it
/// is left to the software renderer. The workers of a movie share the GPU: it draws one picture at a time,
/// and each worker prepares and finishes its own.
pub(crate) fn canvas(scene: &Scene, options: &RenderOptions, meshes: &mut MeshCache, hdr: bool) -> Result<Option<Canvas>, String> {
    if !WANTED.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let shot = Shot::new(scene, options, hdr, meshes)?;
    let picture = shot.picture(meshes).filter(is_heavy);
    let samples = picture.and_then(|picture| machine_gpu()?.samples(&picture));
    Ok(samples.map(|samples| shot.finish(samples)))
}
