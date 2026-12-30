//! Corners: how much of the light from all around reaches them, and the light that comes back there
//! from what is close.

use std::sync::Arc;

use kition_scene_raster::shot::{Met, Occlusion, Tree};
use wgpu::{BufferUsages, TextureUsages, TextureViewDescriptor};

use crate::device::{Device, Scratch};
use crate::meshes::NOTHING;
use crate::shaders::{Corners, DEPTH, IDS, OPEN, Shaders};
use crate::words::Words;
use crate::{Gpu, Plan, Points, Stage, Targets, frame, view};

/// The bytes of a place where rays start, and of the head of their list.
pub(crate) const START: u64 = 64;
const STARTS_HEAD: u64 = 16;

/// The bytes of what a ray meets.
pub(crate) const HIT: u64 = 40;

/// How many places of a list a row of the picture has that it is worked through as.
pub(crate) const ACROSS: u32 = 1024;

/// How often a ray goes on after it met something that is not there.
const TURNS: u32 = 8;

/// How many pixels away the light that comes back is evened out.
pub(crate) const REACH: u32 = 4;

/// Hierarchies on the GPU, for as long as the pictures have them.
#[derive(Debug, Default)]
pub(crate) struct Trees(Vec<(Arc<Tree>, wgpu::Buffer)>);

impl Trees {
    /// Has those that a picture needs, and no others. `None` when one is more than a shader can read.
    fn hold(&mut self, device: &Device, wanted: &[Met]) -> Option<()> {
        let mut held = std::mem::take(&mut self.0);
        for Met { tree, .. } in wanted {
            let place = held.iter().position(|(own, _)| Arc::ptr_eq(own, tree));
            let buffer = match place {
                Some(place) => held.swap_remove(place).1,
                None => device.filled("tree", BufferUsages::STORAGE, &[sorted(tree)?.run()])?,
            };
            self.0.push((Arc::clone(tree), buffer));
        }
        held.iter().for_each(|(_, buffer)| buffer.destroy());
        Some(())
    }
}

/// A hierarchy as words: where its triangles begin, its boxes, its triangles.
fn sorted(tree: &Tree) -> Option<Words> {
    let mut boxes = Words::default();
    for (low, high, first, count) in tree.triangles().boxes() {
        boxes.vector(low).whole(first).vector(high).whole(count);
    }
    let mut words = Words::default();
    words.wholes([1 + boxes.len() / 4, 0, 0, 0]).wholes(boxes.0);
    let names = tree.names();
    for (triangle, index) in tree.triangles().leaves() {
        let (mesh, number) = *names.get(index as usize)?;
        words.vector(triangle.a).whole(mesh).vector(triangle.edge1).whole(number).vector(triangle.edge2).whole(0);
    }
    Some(words)
}

/// How much of the light from all around each pixel gets.
pub(crate) struct Open<'d> {
    _held: Scratch<'d>,
    pub(crate) view: wgpu::TextureView,
}

impl Gpu {
    /// Looks around each pixel, from the distances of all samples. `None` when they are too many.
    pub(crate) fn look_around(&self, shaders: &Shaders, plan: &Plan) -> Option<Open<'_>> {
        let (device, picture) = (Scratch::new(&self.device), plan.picture);
        let single = |width, height| {
            device.targets("open", OPEN, width, height, 1, TextureUsages::STORAGE_BINDING).create_view(&TextureViewDescriptor::default())
        };
        let Some(Occlusion { distance, strength, .. }) = &picture.occlusion else {
            let view = single(1, 1);
            return Some(Open { _held: device, view });
        };
        let corners = self.corners();
        let (width, height, grid) = (picture.width, picture.height, picture.samples.max(1));
        let length = 4 * u64::from(width) * u64::from(height);
        let size = [width / grid, height / grid];
        if !device.holds(length) || size.contains(&0) {
            return None;
        }
        let rows = plan.rows(&device.limits, 0);
        let mut eye = Words::default();
        eye.matrix(picture.projection).matrix(picture.projection.inverse()).wholes([width, height]).wholes(size).whole(grid);
        eye.numbers([*distance, *strength, plan.depths.near, plan.depths.far]).wholes([u32::from(picture.perspective), rows, 0]);
        let eye = device.filled("eye", BufferUsages::UNIFORM, &[eye.run()])?;
        let distances = device.room("distances", BufferUsages::STORAGE, length);
        let [raw, even] = [(); 2].map(|()| single(size[0], size[1]));
        let sheets = device.room("sheets", BufferUsages::STORAGE, 0);
        let ids = device.target("ids", IDS, width, rows);
        let depth = device.target("depth", DEPTH, width, rows);
        let mut encoder = device.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for first in (0..height).step_by(rows as usize) {
            let frame = device.filled("frame", BufferUsages::UNIFORM, &[frame(picture, &(first..first + rows), [0; 3]).run()])?;
            let common = [&frame, &plan.words, &plan.records, &sheets].map(wgpu::Buffer::as_entire_binding);
            let common = self.bound(&self.fixed.frame, &common);
            // What is see-through hides no light.
            plan.see(&mut encoder, &self.fixed, shaders, &common, [&ids, &depth], |work, _| !work.see_through())?;
            let begin = device.filled("begin", BufferUsages::UNIFORM, &[&[first, 0, 0, 0]])?;
            let bound = [eye.as_entire_binding(), distances.as_entire_binding(), view(&depth), begin.as_entire_binding()];
            compute(&mut encoder, &corners.measure, &[(0, &self.bound(&corners.measuring, &bound))], [width, rows]);
        }
        let bound = self.bound(&corners.occluding, &[eye.as_entire_binding(), distances.as_entire_binding(), view(&raw)]);
        compute(&mut encoder, &corners.occlude, &[(0, &bound)], size);
        let bound = self.bound(&corners.evening, &[eye.as_entire_binding(), view(&raw), view(&even)]);
        compute(&mut encoder, &corners.even, &[(0, &bound)], size);
        device.queue.submit([encoder.finish()]);
        Some(Open { _held: device, view: even })
    }

    pub(crate) fn corners(&self) -> &Corners {
        self.corners.get_or_init(|| Corners::new(&self.device, &self.fixed))
    }
}

/// The light that comes back to the samples of a band.
pub(crate) struct Back {
    /// How many places its rays may start from.
    pub(crate) room: u64,
    pub(crate) starts: wgpu::Buffer,
    /// The place whose light each sample shows.
    pub(crate) partners: wgpu::Buffer,
}

impl Back {
    /// Room for `room` places in a band of `samples`, or next to none.
    pub(crate) fn new(device: &Scratch, room: u64, samples: u64) -> Self {
        let starts = device.room("starts", BufferUsages::STORAGE | BufferUsages::COPY_SRC, if room > 0 { STARTS_HEAD + room * START } else { 0 });
        let partners = device.room("partners", BufferUsages::STORAGE, if room > 0 { 4 * samples } else { 0 });
        Self { room, starts, partners }
    }

    /// Finds it, once it is known what each sample sees.
    pub(crate) fn find(
        &self,
        stage: &Stage,
        encoder: &mut wgpu::CommandEncoder,
        trees: &mut Trees,
        met: &[Met],
        open: &wgpu::TextureView,
    ) -> Option<()> {
        let Stage { gpu, device, plan, common, band: [width, rows], .. } = stage;
        let corners = gpu.corners();
        trees.hold(&gpu.device, met)?;
        let (still, moving) = (trees.0.first()?, trees.0.get(1));
        let grid = plan.picture.samples.max(1);
        let hits = device.room("hits", BufferUsages::STORAGE, 2 * self.room * HIT);
        let gathering = [view(&stage.ids), view(open), self.starts.as_entire_binding(), self.partners.as_entire_binding(), hits.as_entire_binding()];
        let gathering = gpu.bound(&corners.gathering, &gathering);
        let listed = |count: u64| Some([ACROSS, u32::try_from(count.div_ceil(u64::from(ACROSS))).ok()?]);
        let gather = |encoder: &mut wgpu::CommandEncoder, pipeline, size| compute(encoder, pipeline, &[(0, common), (3, &gathering)], size);
        gather(encoder, &corners.begin, [width / grid, rows / grid]);

        let meshes: Vec<u32> = met.iter().flat_map(|met| met.works.iter().copied()).collect();
        let meshes = device.filled("meshes", BufferUsages::STORAGE, &[&meshes])?;
        let many = met.first().filter(|_| moving.is_some()).map_or(NOTHING, |met| met.works.len() as u32);
        // Something may turn out not to be there where a ray meets it.
        let holes = plan.picture.works.iter().any(|work| !work.see_through() && work.may_be_missing());
        let hits_listed = listed(2 * self.room)?;
        let targets = Targets::listed(device, 2 * self.room);
        for turn in 0..if holes { TURNS } else { 1 } {
            let now = device.filled("turn", BufferUsages::UNIFORM, &[&[turn, many, 0, 0]])?;
            let moving = moving.map_or(&still.1, |moving| &moving.1);
            let tracing = [&now, &self.starts, &hits, &still.1, moving, &meshes].map(wgpu::Buffer::as_entire_binding);
            compute(encoder, &corners.trace, &[(0, common), (3, &gpu.bound(&corners.tracing, &tracing))], hits_listed);
            stage.work_out(encoder, Points::Met, &hits, 2 * self.room, &targets, &corners.glow)?;
        }
        let starts = listed(self.room)?;
        for pipeline in [&corners.gather, &corners.across, &corners.down] {
            gather(encoder, pipeline, starts);
        }
        Some(())
    }
}

/// Runs a shader for each place of a picture of `size`.
pub(crate) fn compute(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bound: &[(u32, &wgpu::BindGroup)], size: [u32; 2]) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
    pass.set_pipeline(pipeline);
    for (index, group) in bound {
        pass.set_bind_group(*index, *group, &[]);
    }
    pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
}
