//! The GPU itself, and buffers and textures on it.

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, OnceLock, mpsc};
use std::task::{Context, Poll, Waker};

use kition_scene_model::parallel;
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

/// Waits for what is ready at once outside a browser.
fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

impl Device {
    pub(crate) fn open() -> Result<Self, String> {
        let backends = wgpu::Backends::METAL | wgpu::Backends::VULKAN | wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = wait(instance.request_adapter(&options)).map_err(|error| error.to_string())?;
        // A processor that stands in for a GPU is no faster than the renderer it would stand in for.
        if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return Err("The only GPU is one the processor stands in for".into());
        }
        let limits = adapter.limits();
        let described = wgpu::DeviceDescriptor { label: Some("scene"), required_limits: limits.clone(), ..Default::default() };
        let (device, queue) = wait(adapter.request_device(&described)).map_err(|error| error.to_string())?;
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

    /// An empty buffer of `length` bytes, or a few more.
    pub(crate) fn room(&self, label: &str, usage: BufferUsages, length: u64) -> wgpu::Buffer {
        // An empty list still has to hold one of what it lists.
        let size = length.max(512).next_multiple_of(16);
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    /// A buffer that holds runs of words one after another.
    pub(crate) fn filled(&self, label: &str, usage: BufferUsages, runs: &[&[u32]]) -> Option<wgpu::Buffer> {
        let length: u64 = runs.iter().map(|run| 4 * placed(run.len() as u64)).sum();
        if !self.holds(length) {
            return None;
        }
        let size = length.max(512).next_multiple_of(16);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: true });
        let mut at = 0;
        let mut parts = Vec::with_capacity(runs.len());
        for run in runs.iter().filter(|run| !run.is_empty()) {
            let bytes = 4 * run.len() as u64;
            parts.push((run, buffer.slice(at..at + bytes).get_mapped_range_mut().ok()?));
            at += 4 * placed(run.len() as u64);
        }
        parallel::each(&mut parts, |_, (run, part)| part.copy_from_slice(bytemuck::cast_slice(run)));
        drop(parts);
        buffer.unmap();
        Some(buffer)
    }

    /// A picture to draw into and to read from.
    pub(crate) fn target(&self, label: &str, format: TextureFormat, width: u32, height: u32) -> wgpu::TextureView {
        self.targets(label, format, width, height, 1).create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// Several of one size.
    pub(crate) fn targets(&self, label: &str, format: TextureFormat, width: u32, height: u32, count: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: Extent3d { width, height, depth_or_array_layers: count },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    /// An image of a material. `None` when it is too large.
    pub(crate) fn image(&self, picture: &Picture) -> Option<wgpu::TextureView> {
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
        Some(texture.create_view(&wgpu::TextureViewDescriptor::default()))
    }

    /// Waits for a buffer to be readable and reads it.
    pub(crate) fn read<R>(&self, buffer: &wgpu::Buffer, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let (done, ready) = mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = done.send(result.is_ok());
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        if !ready.recv().ok()? {
            return None;
        }
        let result = buffer.get_mapped_range(..).ok().map(|view| read(&view));
        buffer.unmap();
        result
    }
}
