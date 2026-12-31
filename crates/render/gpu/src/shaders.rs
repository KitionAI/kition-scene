//! The shaders: one for what does not depend on a material, and one for each way that materials'
//! nodes are linked.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Weak};

use kition_scene_model::parallel;
use kition_scene_raster::shot::Nodes;
use kition_scene_shader::{NODES, Picture, Shader};
use wgpu::{BindingType, BufferBindingType, CompareFunction, ShaderStages, TextureFormat, TextureSampleType, TextureViewDimension};

use crate::device::Device;

const AROUND: &str = include_str!("around.wgsl");
const SCENE: &str = concat!(include_str!("around.wgsl"), include_str!("scene.wgsl"));
const LIGHT: &str = concat!(include_str!("light.wgsl"), include_str!("local.wgsl"));
const PACKED: &str = include_str!("packed.wgsl");
const POINTS: &str = include_str!("points.wgsl");
const PAINT: &str = concat!(include_str!("met.wgsl"), include_str!("paint.wgsl"));
const PARTLY: &str = include_str!("partly.wgsl");
const CAST: &str = include_str!("cast.wgsl");
const SEEN: &str = include_str!("seen.wgsl");
const SORTED: &str = include_str!("sorted.wgsl");
const LAY: &str = include_str!("lay.wgsl");
const SHINE: &str = concat!(include_str!("met.wgsl"), include_str!("shine.wgsl"));
const RESOLVE: &str = include_str!("resolve.wgsl");
const OCCLUDE: &str = include_str!("occlude.wgsl");
const GATHER: &str = concat!(include_str!("starts.wgsl"), include_str!("gather.wgsl"));
const TRACE: &str = concat!(include_str!("starts.wgsl"), include_str!("trace.wgsl"));

/// A material without nodes: its values are the numbers.
const PLAIN: &str = "fn flat_at(p: Point) -> Flat {
    let at = p.constants;
    return Flat(vector(at), number(at + 3u), vec3f(0.0), number(at + 4u), vector(at + 5u), number(at + 8u), vector(at + 9u), number(at + 12u), number(at + 13u));
}
";

pub(crate) const COLOR: TextureFormat = TextureFormat::Rgba32Float;
pub(crate) const PACK: TextureFormat = TextureFormat::Rgba32Uint;
pub(crate) const IDS: TextureFormat = TextureFormat::Rg32Uint;
pub(crate) const DEPTH: TextureFormat = TextureFormat::Depth32Float;
pub(crate) const OPEN: TextureFormat = TextureFormat::R32Float;

/// How many kinds of surface a picture may have: each is a depth of its own.
pub(crate) const KINDS: usize = 1000;

/// How many lights a picture may have.
pub(crate) const LAMPS: usize = 256;

/// The textures a material's shader reads besides its own images: which triangles are seen, the shadow
/// maps, and how much of the light from all around each pixel gets.
const OWN_TEXTURES: usize = 3;

/// Nodes as a shader, with the numbers and images it reads.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub(crate) text: String,
    pub(crate) numbers: Vec<f32>,
    pub(crate) pictures: Vec<Arc<Picture>>,
    pub(crate) follows_tangent: bool,
    /// It makes something of the light that the surface sends to the viewer.
    follows_light: bool,
}

impl Written {
    /// Whether another shader is the same and shows the same images.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.text == other.text
            && self.pictures.len() == other.pictures.len()
            && self.pictures.iter().zip(&other.pictures).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    fn of(shader: Shader, follows_light: bool) -> Self {
        let mut text = String::new();
        for index in 0..shader.pictures.len() {
            text.push_str(&format!("@group(1) @binding({index}) var picture_{index}: texture_2d<f32>;\n"));
        }
        text.push_str(&shader.text);
        Self { text, numbers: shader.numbers, pictures: shader.pictures, follows_tangent: shader.follows_tangent, follows_light }
    }
}

/// A material's shaders.
#[derive(Debug, Clone)]
pub(crate) struct Look {
    /// What the surface is at a point.
    pub(crate) paint: Arc<Written>,
    /// How much of it is there, where that changes from point to point.
    pub(crate) sheet: Option<Arc<Written>>,
}

impl Look {
    /// `None` when the nodes have something no shader is written for.
    fn of(nodes: &Nodes) -> Option<Self> {
        let mut paint = Shader::default();
        paint.write(nodes.program, "surface_at", "lit")?;
        paint.text.push_str("fn flat_at(p: Point) -> Flat { return flattened(surface_at(p)); }\n");
        let sheet = nodes.sheet.map(|program| {
            let mut sheet = Shader::default();
            sheet.write(program, "sheet_at", "unlit")?;
            sheet.text.push_str("fn there(p: Point) -> f32 { return coverage(sheet_at(p)); }\n");
            Some(Arc::new(Written::of(sheet, false)))
        });
        let sheet = match sheet {
            Some(written) => Some(written?),
            None => None,
        };
        Some(Self { paint: Arc::new(Written::of(paint, nodes.program.follows_light())), sheet })
    }

    /// A material without nodes, whose values are `numbers`.
    pub(crate) fn plain(numbers: Vec<f32>) -> Self {
        Self { paint: Arc::new(Written { text: PLAIN.into(), numbers, ..Written::default() }), sheet: None }
    }
}

/// What a surface's shader does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// Works out what the surface is at the points of its kind.
    Paints,
    /// Finds which samples see it, where it leaves parts of itself out.
    Leaves,
    /// Finds how much light it keeps from what is behind it.
    Stops,
}

/// The shaders that no material changes.
#[derive(Debug)]
pub(crate) struct Fixed {
    /// What finds the triangles that samples see and lights reach, and what sorts points by their kind.
    module: wgpu::ShaderModule,
    sorts: wgpu::ShaderModule,
    pub(crate) frame: wgpu::BindGroupLayout,
    pub(crate) lights: wgpu::BindGroupLayout,
    pub(crate) points: wgpu::BindGroupLayout,
    pub(crate) laying: wgpu::BindGroupLayout,
    pub(crate) shining: wgpu::BindGroupLayout,
    pub(crate) casting: wgpu::BindGroupLayout,
    pub(crate) resolving: wgpu::BindGroupLayout,
    pub(crate) whole: wgpu::RenderPipeline,
    pub(crate) sided: wgpu::RenderPipeline,
    pub(crate) sorted: wgpu::RenderPipeline,
    pub(crate) lay: wgpu::RenderPipeline,
    /// What a mesh that lets no light through does to a shadow map, and one that does by its side.
    pub(crate) solid: wgpu::RenderPipeline,
    pub(crate) stops: wgpu::RenderPipeline,
    pub(crate) nearest: wgpu::Sampler,
    pub(crate) shine: wgpu::ComputePipeline,
    pub(crate) resolve: wgpu::ComputePipeline,
}

fn buffer(binding: u32, visibility: ShaderStages, ty: BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    let ty = BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None };
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

fn texture(binding: u32, visibility: ShaderStages, sample_type: TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    let ty = BindingType::Texture { sample_type, view_dimension: TextureViewDimension::D2, multisampled: false };
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

const READ: BufferBindingType = BufferBindingType::Storage { read_only: true };
const WRITE: BufferBindingType = BufferBindingType::Storage { read_only: false };
const UNFILTERED: TextureSampleType = TextureSampleType::Float { filterable: false };

/// How a pipeline tests and keeps depths.
fn depth(write: bool, compare: CompareFunction) -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState {
        format: DEPTH,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    })
}

impl Device {
    fn layout(&self, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
        self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries })
    }

    fn module(&self, parts: &[&str]) -> wgpu::ShaderModule {
        let source = wgpu::ShaderSource::Wgsl(parts.concat().into());
        self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source })
    }

    fn pipeline(
        &self,
        layouts: &[Option<&wgpu::BindGroupLayout>],
        vertex: (&wgpu::ShaderModule, &str),
        fragment: Option<(&wgpu::ShaderModule, &str)>,
        colors: &[TextureFormat],
        depth: Option<wgpu::DepthStencilState>,
    ) -> wgpu::RenderPipeline {
        let descriptor = wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: layouts, immediate_size: 0 };
        let layout = self.device.create_pipeline_layout(&descriptor);
        let target = |format: &TextureFormat| Some(wgpu::ColorTargetState { format: *format, blend: None, write_mask: wgpu::ColorWrites::ALL });
        let targets: Vec<_> = colors.iter().map(target).collect();
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: fragment.map(|fragment| fragment.1),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: vertex.0, entry_point: Some(vertex.1), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth,
            multisample: wgpu::MultisampleState::default(),
            fragment: fragment.map(|(module, entry)| wgpu::FragmentState {
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn computes(&self, layouts: &[Option<&wgpu::BindGroupLayout>], parts: &[&str], entry: &str) -> wgpu::ComputePipeline {
        let layout = wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: layouts, immediate_size: 0 };
        self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&self.device.create_pipeline_layout(&layout)),
            module: &self.module(parts),
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    }
}

impl Fixed {
    pub(crate) fn new(device: &Device) -> Self {
        let (vertex, fragment, compute) = (ShaderStages::VERTEX_FRAGMENT, ShaderStages::FRAGMENT, ShaderStages::COMPUTE);
        let (all, shading) = (vertex | compute, fragment | compute);
        let uniform = BufferBindingType::Uniform;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let module = device.module(&[NODES, SCENE, SEEN, PARTLY, CAST]);
        let frame = device.layout(&[buffer(0, all, uniform), buffer(1, all, READ), buffer(2, all, READ), buffer(3, all, READ)]);
        let maps = BindingType::Texture { sample_type: TextureSampleType::Depth, view_dimension: TextureViewDimension::D2Array, multisampled: false };
        let lights = device.layout(&[
            buffer(0, shading, uniform),
            entry(1, shading, maps),
            entry(2, shading, BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering)),
            buffer(3, shading, READ),
            buffer(4, shading, READ),
            buffer(5, shading, READ),
            texture(6, shading, UNFILTERED),
        ]);
        let points = device.layout(&[buffer(0, fragment, uniform), texture(1, fragment, TextureSampleType::Uint), buffer(2, fragment, READ)]);
        let laying = device.layout(&[texture(0, fragment, TextureSampleType::Depth), buffer(1, fragment, WRITE), buffer(2, fragment, WRITE)]);
        let access = wgpu::StorageTextureAccess::WriteOnly;
        let colors = BindingType::StorageTexture { access, format: COLOR, view_dimension: TextureViewDimension::D2 };
        let shining = device.layout(&[
            buffer(0, compute, uniform),
            texture(1, compute, TextureSampleType::Uint),
            texture(2, compute, TextureSampleType::Uint),
            texture(3, compute, TextureSampleType::Uint),
            entry(4, compute, colors),
            buffer(5, compute, WRITE),
        ]);
        let casting = device.layout(&[buffer(0, vertex, uniform), buffer(1, fragment, WRITE), buffer(2, fragment, WRITE)]);
        let resolving = device.layout(&[
            buffer(0, compute, uniform),
            texture(1, compute, UNFILTERED),
            texture(2, compute, TextureSampleType::Uint),
            texture(3, compute, TextureSampleType::Depth),
            buffer(4, compute, WRITE),
            buffer(5, compute, READ),
            buffer(6, compute, WRITE),
            buffer(7, compute, READ),
            buffer(8, compute, READ),
            buffer(9, compute, READ),
            buffer(10, compute, READ),
        ]);
        let nearer = || depth(true, CompareFunction::Greater);
        let (corner, caster) = ((&module, "corner"), (&module, "caster"));
        let whole = device.pipeline(&[Some(&frame)], corner, Some((&module, "whole")), &[IDS], nearer());
        let sided = device.pipeline(&[Some(&frame)], corner, Some((&module, "partly")), &[IDS], nearer());
        let sorts = device.module(&[NODES, SCENE, POINTS, SORTED]);
        let always = depth(true, CompareFunction::Always);
        let sorted = device.pipeline(&[Some(&frame), None, None, Some(&points)], (&sorts, "everywhere"), Some((&sorts, "sorted")), &[], always);
        let lays = device.module(&[NODES, SCENE, POINTS, LAY]);
        let beyond = depth(false, CompareFunction::Greater);
        let lay = device.pipeline(&[Some(&frame), None, None, Some(&laying)], corner, Some((&lays, "lay")), &[], beyond);
        let darkens = [Some(&frame), None, None, Some(&casting)];
        let solid = device.pipeline(&darkens, caster, None, &[], depth(true, CompareFunction::Less));
        let stops = device.pipeline(&darkens, caster, Some((&module, "stops")), &[], depth(true, CompareFunction::Less));
        let nearest = device.device.create_sampler(&wgpu::SamplerDescriptor::default());
        let lit = [Some(&frame), None, Some(&lights), Some(&shining)];
        let shine = device.computes(&lit, &[NODES, SCENE, LIGHT, PACKED, POINTS, SHINE], "shine");
        let resolve = device.computes(&[Some(&resolving)], &[POINTS, RESOLVE], "resolve");
        Self {
            module,
            sorts,
            frame,
            lights,
            points,
            laying,
            shining,
            casting,
            resolving,
            whole,
            sided,
            sorted,
            lay,
            solid,
            stops,
            nearest,
            shine,
            resolve,
        }
    }
}

/// The shaders that darken corners and find the light that comes back there.
#[derive(Debug)]
pub(crate) struct Corners {
    pub(crate) measuring: wgpu::BindGroupLayout,
    pub(crate) occluding: wgpu::BindGroupLayout,
    pub(crate) evening: wgpu::BindGroupLayout,
    pub(crate) gathering: wgpu::BindGroupLayout,
    pub(crate) tracing: wgpu::BindGroupLayout,
    pub(crate) measure: wgpu::ComputePipeline,
    pub(crate) occlude: wgpu::ComputePipeline,
    pub(crate) even: wgpu::ComputePipeline,
    pub(crate) begin: wgpu::ComputePipeline,
    pub(crate) gather: wgpu::ComputePipeline,
    pub(crate) across: wgpu::ComputePipeline,
    pub(crate) down: wgpu::ComputePipeline,
    pub(crate) trace: wgpu::ComputePipeline,
    pub(crate) glow: wgpu::ComputePipeline,
}

impl Corners {
    pub(crate) fn new(device: &Device, fixed: &Fixed) -> Self {
        let (compute, uniform) = (ShaderStages::COMPUTE, BufferBindingType::Uniform);
        let access = wgpu::StorageTextureAccess::WriteOnly;
        let open = BindingType::StorageTexture { access, format: OPEN, view_dimension: TextureViewDimension::D2 };
        let open = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: compute, ty: open, count: None };
        let depths = texture(2, compute, TextureSampleType::Depth);
        let measuring = device.layout(&[buffer(0, compute, uniform), buffer(1, compute, WRITE), depths, buffer(3, compute, uniform)]);
        let occluding = device.layout(&[buffer(0, compute, uniform), buffer(1, compute, WRITE), open(2)]);
        let evening = device.layout(&[buffer(0, compute, uniform), texture(1, compute, UNFILTERED), open(2)]);
        let gathering = device.layout(&[
            texture(0, compute, TextureSampleType::Uint),
            texture(1, compute, UNFILTERED),
            buffer(2, compute, WRITE),
            buffer(3, compute, WRITE),
            buffer(4, compute, READ),
        ]);
        let tracing = device.layout(&[
            buffer(0, compute, uniform),
            buffer(1, compute, READ),
            buffer(2, compute, WRITE),
            buffer(3, compute, READ),
            buffer(4, compute, READ),
            buffer(5, compute, READ),
        ]);
        let looks = |layout, entry| device.computes(&[Some(layout)], &[AROUND, OCCLUDE], entry);
        let (measure, occlude, even) = (looks(&measuring, "measure"), looks(&occluding, "occlude"), looks(&evening, "even"));
        let gathers = [Some(&fixed.frame), None, None, Some(&gathering)];
        let [begin, gather, across, down] =
            ["begin", "gather", "across", "down"].map(|entry| device.computes(&gathers, &[NODES, SCENE, POINTS, GATHER], entry));
        let trace = device.computes(&[Some(&fixed.frame), None, None, Some(&tracing)], &[NODES, SCENE, POINTS, TRACE], "trace");
        let lit = [Some(&fixed.frame), None, Some(&fixed.lights), Some(&fixed.shining)];
        let glow = device.computes(&lit, &[NODES, SCENE, LIGHT, PACKED, POINTS, SHINE], "glow");
        Self { measuring, occluding, evening, gathering, tracing, measure, occlude, even, begin, gather, across, down, trace, glow }
    }
}

/// An image of a material on the GPU, for as long as there is one.
#[derive(Debug)]
struct Shown {
    picture: Weak<Picture>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.texture.destroy();
    }
}

/// The shaders of the materials seen so far.
#[derive(Debug, Default)]
pub(crate) struct Shaders {
    /// By the nodes' key; `None` for nodes no shader is written for.
    looks: HashMap<u64, Option<Look>>,
    modules: HashMap<String, Module>,
    layouts: HashMap<usize, wgpu::BindGroupLayout>,
    images: HashMap<usize, Shown>,
}

#[derive(Debug, Default)]
struct Module {
    module: Option<wgpu::ShaderModule>,
    parts: HashMap<Part, wgpu::RenderPipeline>,
}

impl Shaders {
    /// The nodes of each surface as shaders; those of earlier pictures are forgotten.
    pub(crate) fn write<'a>(&mut self, nodes: impl Iterator<Item = &'a Nodes<'a>>) {
        let known = std::mem::take(&mut self.looks);
        for nodes in nodes {
            self.looks.entry(nodes.key).or_insert_with(|| known.get(&nodes.key).cloned().unwrap_or_else(|| Look::of(nodes)));
        }
    }

    pub(crate) fn of(&self, nodes: &Nodes) -> Option<Look> {
        self.looks.get(&nodes.key).cloned().flatten()
    }

    /// Makes the pipelines that are missing, side by side, for shaders whose images are bound.
    pub(crate) fn compile(&mut self, device: &Device, fixed: &Fixed, wanted: &[(Arc<Written>, Part)]) {
        let mut named: Vec<_> = wanted.iter().map(|(written, part)| (written.text.as_str(), *part, written)).collect();
        named.sort_unstable_by_key(|(text, part, _)| (*text, *part as u8));
        named.dedup_by_key(|(text, part, _)| (*text, *part));
        if self.modules.len() > KINDS {
            self.modules.retain(|text, _| named.binary_search_by_key(&text.as_str(), |(text, _, _)| *text).is_ok());
        }
        let mut texts = named.clone();
        texts.dedup_by_key(|(text, _, _)| *text);
        texts.retain(|(text, _, _)| !self.modules.contains_key(*text));
        let modules = parallel::map(&texts, 1, |(text, part, written)| {
            device.module(&match part {
                // The light is worked out once for all, but for nodes that make something of it.
                Part::Paints if written.follows_light => vec![NODES, SCENE, LIGHT, PACKED, POINTS, text, PAINT],
                Part::Paints => vec![NODES, SCENE, PACKED, POINTS, text, PAINT],
                Part::Leaves | Part::Stops => vec![NODES, SCENE, text, PARTLY, CAST],
            })
        });
        for ((text, _, _), module) in texts.into_iter().zip(modules) {
            self.modules.insert(text.to_owned(), Module { module: Some(module), parts: HashMap::new() });
        }
        named.retain(|(text, part, _)| self.modules.get(*text).is_none_or(|module| !module.parts.contains_key(part)));
        let made = parallel::map(&named, 1, |(text, part, written)| {
            let module = self.modules.get(*text)?.module.as_ref()?;
            let pictures = self.layouts.get(&written.pictures.len());
            let own = |name| Some((module, name));
            let theirs = |name| (&fixed.module, name);
            Some(match part {
                Part::Paints => {
                    let layouts = [Some(&fixed.frame), pictures, Some(&fixed.lights), Some(&fixed.points)];
                    device.pipeline(&layouts, (&fixed.sorts, "everywhere"), own("paint"), &[PACK; 2], depth(false, CompareFunction::Equal))
                }
                Part::Leaves => {
                    let layouts = [Some(&fixed.frame), pictures];
                    device.pipeline(&layouts, theirs("corner"), own("partly"), &[IDS], depth(true, CompareFunction::Greater))
                }
                Part::Stops => {
                    let layouts = [Some(&fixed.frame), pictures, None, Some(&fixed.casting)];
                    device.pipeline(&layouts, theirs("caster"), own("stops"), &[], depth(true, CompareFunction::Less))
                }
            })
        });
        let made: Vec<_> = named.into_iter().zip(made).map(|((text, part, _), pipeline)| (text.to_owned(), part, pipeline)).collect();
        for (text, part, pipeline) in made {
            if let (Some(module), Some(pipeline)) = (self.modules.get_mut(&text), pipeline) {
                module.parts.insert(part, pipeline);
            }
        }
    }

    pub(crate) fn pipeline(&self, written: &Written, part: Part) -> Option<&wgpu::RenderPipeline> {
        self.modules.get(&written.text)?.parts.get(&part)
    }

    /// The images a shader shows, bound for it. `None` when one is too large or they are too many.
    pub(crate) fn images(&mut self, device: &Device, written: &Written) -> Option<wgpu::BindGroup> {
        if written.pictures.len() + OWN_TEXTURES > device.limits.max_sampled_textures_per_shader_stage as usize {
            return None;
        }
        self.images.retain(|_, shown| shown.picture.strong_count() > 0);
        for picture in &written.pictures {
            let key = Arc::as_ptr(picture) as usize;
            if let Entry::Vacant(place) = self.images.entry(key) {
                let texture = device.image(picture)?;
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                place.insert(Shown { picture: Arc::downgrade(picture), texture, view });
            }
        }
        let views = written.pictures.iter().map(|picture| self.images.get(&(Arc::as_ptr(picture) as usize)).map(|shown| &shown.view));
        let views = views.collect::<Option<Vec<_>>>()?;
        let entries: Vec<_> =
            (0..).zip(views).map(|(binding, view)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) }).collect();
        let count = written.pictures.len();
        let layout = self.layouts.entry(count).or_insert_with(|| {
            let entries: Vec<_> = (0..count as u32).map(|binding| texture(binding, ShaderStages::FRAGMENT, UNFILTERED)).collect();
            device.layout(&entries)
        });
        Some(device.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kition_scene_model::node_tree::{Link, Node, NodeGroup, NodeKind, SocketType, Tree, kinds_of};
    use kition_scene_model::{Image, Scene};
    use kition_scene_shader::{Pictures, Program};
    use serde_json::Value;
    use wgpu::naga;

    /// What is wrong with a shader, if anything.
    fn fault(parts: &[&str]) -> Option<String> {
        let text = parts.concat();
        let module = match naga::front::wgsl::parse_str(&text) {
            Ok(module) => module,
            Err(error) => return Some(error.emit_to_string(&text)),
        };
        // Every WGSL has the built-in functions that pack half floats: only OpenGL's oldest have not.
        let known = naga::valid::Capabilities::default() | naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32;
        let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), known);
        validator.validate(&module).err().map(|error| error.emit_to_string(&text))
    }

    /// A picture of one white texel.
    fn white() -> Image {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&[255; 4]).unwrap();
        Image::new("white.png", bytes).unwrap()
    }

    /// A surface that shows `output` of a node of `kind`, whose inputs all follow the point.
    fn showing(kind: &NodeKind, setting: Option<(&str, &str)>, image: &str, output: &str, surface: bool) -> NodeGroup {
        let node = |id, kind: &str, values: &[(&str, &str)]| Node {
            id,
            kind: kind.into(),
            location: [0.0; 2],
            values: values.iter().map(|(id, choice)| ((*id).to_owned(), Value::from(*choice))).collect(),
        };
        let link = |from, from_socket: &str, to, to_socket: &str| Link { from, from_socket: from_socket.into(), to, to_socket: to_socket.into() };
        let mut values = Vec::from_iter(setting);
        if kind.id == "imageTexture" {
            values.push(("Image", image));
        }
        let mut nodes =
            vec![node(2, "textureCoordinate", &[]), node(3, "diffuseBsdf", &[]), node(4, kind.id, &values), node(6, "materialOutput", &[])];
        let mut links = Vec::new();
        for input in kind.inputs {
            match input.kind {
                SocketType::Shader => links.push(link(3, "BSDF", 4, input.id)),
                SocketType::String | SocketType::Ramp => {}
                _ => links.push(link(2, "Object", 4, input.id)),
            }
        }
        if surface {
            links.push(link(4, output, 6, "Surface"));
        } else {
            nodes.push(node(5, "emission", &[]));
            links.extend([link(4, output, 5, "Color"), link(5, "Emission", 6, "Surface")]);
        }
        NodeGroup { id: 1, name: "One".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links }
    }

    #[test]
    fn every_shader_is_sound() {
        assert_eq!(fault(&[NODES, SCENE, SEEN, PARTLY, CAST]), None);
        for fixed in [
            &[POINTS, RESOLVE][..],
            &[NODES, SCENE, POINTS, SORTED],
            &[NODES, SCENE, POINTS, LAY],
            &[NODES, SCENE, LIGHT, PACKED, POINTS, SHINE],
            &[NODES, SCENE, PACKED, POINTS, PLAIN, PAINT],
            &[AROUND, OCCLUDE],
            &[NODES, SCENE, POINTS, GATHER],
            &[NODES, SCENE, POINTS, TRACE],
        ] {
            assert_eq!(fault(fixed), None);
        }
        let mut scene = Scene::empty();
        let image = scene.add_image(white());
        let mut texts: Vec<(String, Vec<String>)> = Vec::new();
        let mut left: Vec<&str> = Vec::new();
        let mut noises_left: Vec<String> = Vec::new();
        for kind in kinds_of(Tree::Shader).into_iter().filter(|kind| kind.id != "materialOutput") {
            let choices = kind.settings.iter().flat_map(|setting| setting.choices.iter().map(|choice| Some((setting.id, *choice))));
            for setting in choices.chain([None]) {
                for output in kind.outputs {
                    let group = showing(kind, setting, &image, output.id, output.kind == SocketType::Shader);
                    let program = Program::new(&scene, &group, &mut Pictures::default());
                    let nodes = Nodes { key: 0, program: &program, sheet: Some(&program), sides: [1.0; 2], attributes: &[], own: &[] };
                    let Some(Look { paint, sheet }) = Look::of(&nodes) else {
                        left.push(kind.id);
                        if kind.id == "noiseTexture" {
                            noises_left.push(format!("{setting:?}"));
                        }
                        continue;
                    };
                    let light = if paint.follows_light { LIGHT } else { "" };
                    let painted = [NODES, SCENE, light, PACKED, POINTS, &paint.text, PAINT].concat();
                    let sheet = sheet.map(|sheet| [NODES, SCENE, &sheet.text, PARTLY, CAST].concat());
                    texts.push((format!("{} {setting:?} {}", kind.id, output.id), std::iter::once(painted).chain(sheet).collect()));
                }
            }
        }
        // To have a browser compile them too, which is stricter: all of them as a file.
        if let Ok(to) = std::env::var("SHADERS_OUT") {
            let mut all = vec![
                [NODES, SCENE, SEEN, PARTLY, CAST].concat(),
                [POINTS, RESOLVE].concat(),
                [NODES, SCENE, POINTS, SORTED].concat(),
                [NODES, SCENE, POINTS, LAY].concat(),
                [NODES, SCENE, LIGHT, PACKED, POINTS, SHINE].concat(),
                [NODES, SCENE, PACKED, POINTS, PLAIN, PAINT].concat(),
                [AROUND, OCCLUDE].concat(),
                [NODES, SCENE, POINTS, GATHER].concat(),
                [NODES, SCENE, POINTS, TRACE].concat(),
            ];
            all.extend(texts.iter().flat_map(|(_, texts)| texts.iter().cloned()));
            std::fs::write(to, serde_json::to_vec(&all).unwrap()).unwrap();
        }
        let faults: Vec<_> = parallel::map(&texts, 1, |(name, texts)| {
            let faults = texts.iter().filter_map(|text| fault(&[text])).map(|fault| format!("{name}: {fault}"));
            faults.reduce(|all, fault| all + "\n" + &fault)
        });
        let faults: Vec<_> = faults.into_iter().flatten().collect();
        assert!(faults.is_empty(), "{} of {}:\n{}", faults.len(), texts.len(), faults.join("\n"));
        // Nodes with no shader at all, or with none for some of their settings.
        left.dedup();
        let known = ["volumeAbsorption", "volumeScatter", "principledVolume", "noiseTexture", "voronoiTexture", "gradientTexture", "waveTexture"];
        assert_eq!(left, [&known[..], &["separateColor", "combineColor", "bump", "normalMap", "mixColor", "math"]].concat());
        // Of a noise only the classic pattern, which files from before the standard one have.
        assert!(noises_left.iter().all(|setting| setting.contains("classic")) && !noises_left.is_empty(), "{noises_left:?}");
    }
}
