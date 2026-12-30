//! The suns' shadow maps, drawn by the GPU: the nearest thing that stops all light at each texel, and
//! lists of what stops some of it before that.

use wgpu::{BufferUsages, TextureViewDescriptor, TextureViewDimension};

use crate::device::Scratch;
use crate::meshes::{Stops, lamps};
use crate::panes::Panes;
use crate::shaders::{DEPTH, Part};
use crate::{Crowd, Gpu, Plan, State, begin, corners, frame, view};

/// The bytes of a dimmed place.
pub(crate) const DIM: u64 = 16;

/// Shadow maps, and what is needed to look them up.
pub(crate) struct Shadows<'d> {
    _held: Scratch<'d>,
    /// The lights and all of that, as a shader that lights points reads it.
    pub(crate) lights: wgpu::BindGroup,
    pub(crate) sheets: wgpu::Buffer,
    /// The number of dimmed places, then the first of each texel.
    pub(crate) lists: wgpu::Buffer,
    /// How many dimmed places there is room for, and how many texels.
    pub(crate) room: u64,
    pub(crate) texels: u64,
}

impl Gpu {
    pub(crate) fn cast(&self, state: &mut State, plan: &Plan, open: &wgpu::TextureView) -> Option<Shadows<'_>> {
        let (device, picture) = (Scratch::new(&self.device), plan.picture);
        let sizes: Vec<u32> = picture.lamps.iter().flat_map(|lamp| &lamp.shadow.sheets).map(|sheet| sheet.size).collect();
        let count = u32::try_from(sizes.len()).ok()?;
        let size = sizes.iter().copied().max().unwrap_or(1);
        if sizes.iter().any(|own| *own != size) || count > device.limits.max_texture_array_layers || size > device.limits.max_texture_dimension_2d {
            return None;
        }
        let dims = count > 0 && plan.turns.iter().any(|turn| turn.stops.some());
        let texels = u64::from(count) * u64::from(size) * u64::from(size);
        let room = if dims { state.dims.room(texels, Crowd::LEAST, device.most(DIM)) } else { 0 };
        let length = if dims { 4 + 4 * texels } else { 4 };
        if !device.holds(length) {
            return None;
        }
        let maps = || picture.lamps.iter().filter_map(|lamp| lamp.map.as_ref());
        if !state.panes.as_ref().is_some_and(|panes| panes.are(maps())) {
            state.panes = None;
            state.panes = Some(Panes::new(&self.device, maps())?);
        }
        let panes = state.panes.as_ref()?;
        let (lamps, sheets) = lamps(picture, &panes.places, dims)?;
        let lamps = device.filled("lamps", BufferUsages::UNIFORM, &[lamps.run()])?;
        let sheets = device.filled("sheets", BufferUsages::STORAGE, &[sheets.run()])?;
        let lists = device.room("lists", BufferUsages::STORAGE | BufferUsages::COPY_SRC, length);
        let places = device.room("dims", BufferUsages::STORAGE, room * DIM);
        let texture = device.targets("maps", DEPTH, size, size, count.max(1), wgpu::TextureUsages::RENDER_ATTACHMENT);
        let maps = texture.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() });
        let lights = self.bound(
            &self.fixed.lights,
            &[
                lamps.as_entire_binding(),
                wgpu::BindingResource::TextureView(&maps),
                wgpu::BindingResource::Sampler(&self.fixed.nearest),
                lists.as_entire_binding(),
                places.as_entire_binding(),
                panes.words.as_entire_binding(),
                view(open),
            ],
        );

        let frame = device.filled("frame", BufferUsages::UNIFORM, &[frame(picture, &(0..picture.height), [0, room, 0]).run()])?;
        let common = [&frame, &plan.words, &plan.records, &sheets].map(wgpu::Buffer::as_entire_binding);
        let common = self.bound(&self.fixed.frame, &common);
        let mut encoder = device.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for sheet in 0..count {
            let only = TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: sheet,
                array_layer_count: Some(1),
                ..Default::default()
            };
            let map = texture.create_view(&only);
            let which = device.filled("map", BufferUsages::UNIFORM, &[&[sheet, 0, 0, 0]])?;
            let casting = self.bound(&self.fixed.casting, &[&which, &lists, &places].map(wgpu::Buffer::as_entire_binding));
            let mut pass = begin(&mut encoder, "shadows", &[], &map, Some(wgpu::LoadOp::Clear(1.0)));
            pass.set_bind_group(0, &common, &[]);
            pass.set_bind_group(3, &casting, &[]);
            for (index, work, turn) in plan.turns() {
                match (turn.stops, plan.sheet(turn)) {
                    (Stops::Nothing, _) => continue,
                    (Stops::All, _) => pass.set_pipeline(&self.fixed.solid),
                    (Stops::Parts { .. }, None) => pass.set_pipeline(&self.fixed.stops),
                    (Stops::Parts { .. }, Some(sheet)) => {
                        pass.set_pipeline(state.shaders.pipeline(&sheet.written, Part::Stops)?);
                        pass.set_bind_group(1, &sheet.images, &[]);
                    }
                }
                pass.draw(corners(work), index..index + 1);
            }
        }
        device.queue.submit([encoder.finish()]);
        Some(Shadows { _held: device, lights, sheets, lists, room, texels })
    }
}
