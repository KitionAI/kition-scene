//! The GPU itself, and buffers and textures on it.

use std::cell::RefCell;
use std::future::{Future, poll_fn};
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};

use kition_scene_shader::{Kept, Picture};
use wgpu::{BufferUsages, Extent3d, TextureFormat, TextureUsages};

use crate::words::placed;

/// An open GPU.
#[derive(Debug)]
pub(crate) struct Device {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) limits: wgpu::Limits,
    /// What went wrong first: nothing more is asked of it then.
    fault: Arc<OnceLock<String>>,
}

/// Waits for a GPU. Outside a browser, whose page has to go on meanwhile.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// Whether a buffer became readable, once that is known, and who waits to know it.
#[derive(Debug, Default)]
struct Told(Mutex<(Option<bool>, Option<Waker>)>);

impl Told {
    fn tell(&self, readable: bool) {
        let waker = self.0.lock().ok().and_then(|mut held| {
            held.0 = Some(readable);
            held.1.take()
        });
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn poll(&self, context: &Context) -> Poll<bool> {
        let Ok(mut held) = self.0.lock() else { return Poll::Ready(false) };
        if held.0.is_none() {
            held.1 = Some(context.waker().clone());
        }
        held.0.map_or(Poll::Pending, Poll::Ready)
    }
}

/// In how many parts, at about, the memory of a buffer is written side by side.
#[cfg(not(target_arch = "wasm32"))]
const PARTS: u64 = 64;

impl Device {
    pub(crate) async fn open() -> Result<Self, String> {
        let backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = instance.request_adapter(&options).await.map_err(|error| error.to_string())?;
        // A processor that stands in for a GPU is no faster than the renderer it would stand in for.
        if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return Err("The only GPU is one the processor stands in for".into());
        }
        let limits = adapter.limits();
        let described = wgpu::DeviceDescriptor { label: Some("scene"), required_limits: limits.clone(), ..Default::default() };
        let (device, queue) = adapter.request_device(&described).await.map_err(|error| error.to_string())?;
        let fault = Arc::new(OnceLock::new());
        let note = Arc::clone(&fault);
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            let _ = note.set(error.to_string());
        }));
        let note = Arc::clone(&fault);
        device.set_device_lost_callback(move |_, why| {
            let _ = note.set(why);
        });
        Ok(Self { device, queue, limits, fault })
    }

    pub(crate) fn broken(&self) -> bool {
        self.fault.get().is_some()
    }

    pub(crate) fn fault(&self) -> Option<&str> {
        self.fault.get().map(String::as_str)
    }

    /// Whether a buffer of so many bytes can be read by a shader.
    pub(crate) fn holds(&self, bytes: u64) -> bool {
        bytes <= self.limits.max_buffer_size && bytes <= self.limits.max_storage_buffer_binding_size
    }

    /// How many things of `bytes` bytes a list has room for that nobody knows the length of: at most
    /// 1 GiB, and what a shader can read.
    pub(crate) fn most(&self, bytes: u64) -> u64 {
        self.limits.max_buffer_size.min(self.limits.max_storage_buffer_binding_size).min(1 << 30) / bytes
    }

    /// An image of a material. `None` when it is too large.
    pub(crate) fn image(&self, picture: &Picture) -> Option<wgpu::Texture> {
        let [width, height] = picture.size().map(|side| u32::try_from(side).unwrap_or(u32::MAX));
        let most = self.limits.max_texture_dimension_2d;
        if width == 0 || height == 0 || width > most || height > most {
            return None;
        }
        let mut light = Vec::new();
        let (format, bytes): (_, &[u8]) = match picture.kept() {
            Kept::Bytes { texels, srgb } => (if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm }, texels.as_flattened()),
            Kept::Light(texels) => {
                light.extend(texels.iter().map(|&[r, g, b]| [r, g, b, 1.0f32]));
                (TextureFormat::Rgba32Float, bytemuck::cast_slice(&light))
            }
        };
        let size = Extent3d { width, height, depth_or_array_layers: 1 };
        let row = u32::try_from(bytes.len()).ok()?.checked_div(height)?;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) };
        self.queue.write_texture(texture.as_image_copy(), bytes, layout, size);
        Some(texture)
    }

    /// Begins to watch for what is asked of the GPU wrongly, until [`Device::checked`].
    pub(crate) fn watch(&self) -> wgpu::ErrorScopeGuard {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation)
    }

    /// Whether nothing went wrong so far. A browser tells that later only. What another picture asks
    /// for meanwhile must not end up under this watch, so it ends here, before anyone waits.
    pub(crate) fn checked(&self, watch: wgpu::ErrorScopeGuard) -> impl Future<Output = bool> {
        let error = watch.pop();
        async move {
            if let Some(error) = error.await {
                let _ = self.fault.set(error.to_string());
            }
            !self.broken()
        }
    }

    /// An empty buffer of `length` bytes, or a few more.
    fn empty(&self, label: &str, usage: BufferUsages, length: u64) -> wgpu::Buffer {
        // An empty list still has to hold one of what it lists.
        let size = length.max(512).next_multiple_of(16);
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    /// A buffer that holds runs of words one after another. A browser is sent them: it can have a page
    /// wait for memory to write them to until all shaders are compiled, or have none after a while.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn filled(&self, label: &str, usage: BufferUsages, runs: &[&[u32]]) -> Option<wgpu::Buffer> {
        let length: u64 = runs.iter().map(|run| 4 * placed(run.len() as u64)).sum();
        if !self.holds(length) {
            return None;
        }
        let buffer = self.empty(label, usage | BufferUsages::COPY_DST, length);
        let mut at = 0;
        for run in runs.iter().filter(|run| !run.is_empty()) {
            self.queue.write_buffer(&buffer, at, bytemuck::cast_slice(run));
            at += 4 * placed(run.len() as u64);
        }
        Some(buffer)
    }

    /// A buffer that holds runs of words one after another.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn filled(&self, label: &str, usage: BufferUsages, runs: &[&[u32]]) -> Option<wgpu::Buffer> {
        let length: u64 = runs.iter().map(|run| 4 * placed(run.len() as u64)).sum();
        if !self.holds(length) {
            return None;
        }
        let size = length.max(512).next_multiple_of(16);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: true });
        // Each part of the memory is held against all those asked for before it, so there are few: runs that
        // follow one another share one.
        let share = (size / PARTS).max(1 << 16);
        let mut parts = Vec::new();
        let (mut at, mut left) = (0, runs);
        while !left.is_empty() {
            let (mut bytes, mut count) = (0, 0);
            while let Some(run) = left.get(count).filter(|_| bytes < share) {
                bytes += 4 * placed(run.len() as u64);
                count += 1;
            }
            let (own, others) = left.split_at_checked(count)?;
            if bytes > 0 {
                parts.push((own, buffer.slice(at..at + bytes).get_mapped_range_mut().ok()?));
            }
            (at, left) = (at + bytes, others);
        }
        kition_scene_model::parallel::each(&mut parts, |_, (runs, part)| {
            let mut at = 0;
            for run in *runs {
                part.slice(at..at + 4 * run.len()).copy_from_slice(bytemuck::cast_slice(run));
                at += 4 * placed(run.len() as u64) as usize;
            }
        });
        drop(parts);
        buffer.unmap();
        Some(buffer)
    }

    /// Waits for a buffer to be readable and reads it.
    pub(crate) async fn read<R>(&self, buffer: &wgpu::Buffer, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let told = Arc::new(Told::default());
        let teller = Arc::clone(&told);
        buffer.map_async(wgpu::MapMode::Read, .., move |result| teller.tell(result.is_ok()));
        // In a browser this does nothing: it tells by itself.
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        if !poll_fn(|context| told.poll(context)).await {
            return None;
        }
        let result = buffer.get_mapped_range(..).ok().map(|view| read(&view));
        buffer.unmap();
        result
    }
}

/// What a picture is drawn with: its buffers and textures, given back with this. In a browser nothing
/// else gives them back before it tidies up, and it does not see how large they are.
#[derive(Debug)]
pub(crate) struct Scratch<'d> {
    device: &'d Device,
    buffers: RefCell<Vec<wgpu::Buffer>>,
    textures: RefCell<Vec<wgpu::Texture>>,
}

impl Deref for Scratch<'_> {
    type Target = Device;

    fn deref(&self) -> &Device {
        self.device
    }
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        self.buffers.get_mut().iter().for_each(wgpu::Buffer::destroy);
        self.textures.get_mut().iter().for_each(wgpu::Texture::destroy);
    }
}

impl<'d> Scratch<'d> {
    pub(crate) fn new(device: &'d Device) -> Self {
        Self { device, buffers: RefCell::default(), textures: RefCell::default() }
    }

    fn keep(&self, buffer: wgpu::Buffer) -> wgpu::Buffer {
        self.buffers.borrow_mut().push(buffer.clone());
        buffer
    }

    /// An empty buffer of `length` bytes, or a few more.
    pub(crate) fn room(&self, label: &str, usage: BufferUsages, length: u64) -> wgpu::Buffer {
        self.keep(self.device.empty(label, usage, length))
    }

    /// [`Device::filled`], given back with this.
    pub(crate) fn filled(&self, label: &str, usage: BufferUsages, runs: &[&[u32]]) -> Option<wgpu::Buffer> {
        self.device.filled(label, usage, runs).map(|buffer| self.keep(buffer))
    }

    /// A picture to draw into and to read from.
    pub(crate) fn target(&self, label: &str, format: TextureFormat, width: u32, height: u32) -> wgpu::TextureView {
        self.targets(label, format, width, height, 1, TextureUsages::RENDER_ATTACHMENT).create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// Several of one size, that a pass draws into or a shader writes, as `usage` says.
    pub(crate) fn targets(&self, label: &str, format: TextureFormat, width: u32, height: u32, count: u32, usage: TextureUsages) -> wgpu::Texture {
        let texture = self.device.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: Extent3d { width, height, depth_or_array_layers: count },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.textures.borrow_mut().push(texture.clone());
        texture
    }
}
