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

const SCENE: &str = include_str!("scene.wgsl");
const LIGHT: &str = include_str!("light.wgsl");
const DRAW: &str = include_str!("draw.wgsl");
const PARTLY: &str = include_str!("partly.wgsl");
const CAST: &str = include_str!("cast.wgsl");
const SEEN: &str = include_str!("seen.wgsl");
const RESOLVE: &str = include_str!("resolve.wgsl");

/// A material without nodes: its values are the numbers.
const PLAIN: &str = "fn flat_at(p: Point) -> Flat {
    let at = p.constants;
    return Flat(vector(at), number(at + 3u), vec3f(0.0), number(at + 4u), vector(at + 5u), number(at + 8u), vector(at + 9u), number(at + 12u));
}
";

pub(crate) const COLOR: TextureFormat = TextureFormat::Rgba32Float;
pub(crate) const IDS: TextureFormat = TextureFormat::Rg32Uint;
pub(crate) const DEPTH: TextureFormat = TextureFormat::Depth32Float;

/// How many kinds of surface a picture may have: each is a depth of its own.
pub(crate) const KINDS: usize = 1000;

/// The textures a material's shader reads besides its own images: what is seen, how far it is, and the
/// shadow maps.
const OWN_TEXTURES: usize = 3;

/// A material's nodes as a shader.
#[derive(Debug)]
pub(crate) struct Written {
    pub(crate) text: String,
    pub(crate) numbers: Vec<f32>,
    pub(crate) pictures: Vec<Arc<Picture>>,
    pub(crate) follows_tangent: bool,
}

impl Written {
    /// `None` when the nodes have something no shader is written for.
    fn of(nodes: &Nodes) -> Option<Self> {
        let mut shader = Shader::default();
        shader.write(nodes.program, "surface_at", "lit")?;
        shader.text.push_str("fn flat_at(p: Point) -> Flat { return flattened(surface_at(p)); }\n");
        if let Some(sheet) = nodes.sheet {
            shader.write(sheet, "sheet_at", "unlit")?;
            shader.text.push_str("fn there(p: Point) -> f32 { return coverage(sheet_at(p)); }\n");
            shader.text.push_str(PARTLY);
            shader.text.push_str(CAST);
        }
        let mut text = String::new();
        for index in 0..shader.pictures.len() {
            text.push_str(&format!("@group(1) @binding({index}) var picture_{index}: texture_2d<f32>;\n"));
        }
        text.push_str(&shader.text);
        Some(Self { text, numbers: shader.numbers, pictures: shader.pictures, follows_tangent: shader.follows_tangent })
    }

    /// A material without nodes, whose values are `numbers`.
    pub(crate) fn plain(numbers: Vec<f32>) -> Self {
        Self { text: PLAIN.into(), numbers, pictures: Vec::new(), follows_tangent: false }
    }
}

/// What a surface's shader does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// Finds which samples see it, where it leaves parts of itself out.
    Leaves,
    /// Lights the samples that see it.
    Lights,
    /// Lays it over what is behind it.
    Lays,
    /// Finds where it keeps all light from what is behind it.
    Stops,
    /// Finds where it keeps some from it.
    Dims,
}

/// The shaders that no material changes.
#[derive(Debug)]
pub(crate) struct Fixed {
    module: wgpu::ShaderModule,
    pub(crate) frame: wgpu::BindGroupLayout,
    pub(crate) ids: wgpu::BindGroupLayout,
    pub(crate) seen: wgpu::BindGroupLayout,
    pub(crate) casting: wgpu::BindGroupLayout,
    pub(crate) dimming: wgpu::BindGroupLayout,
    pub(crate) resolving: wgpu::BindGroupLayout,
    pub(crate) whole: wgpu::RenderPipeline,
    pub(crate) sided: wgpu::RenderPipeline,
    pub(crate) sorted: wgpu::RenderPipeline,
    /// What a mesh that lets no light through does to a shadow map, and one that does by its side.
    pub(crate) solid: wgpu::RenderPipeline,
    pub(crate) stops: wgpu::RenderPipeline,
    pub(crate) dims: wgpu::RenderPipeline,
    pub(crate) nearest: wgpu::Sampler,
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
        color: Option<TextureFormat>,
        depth: Option<wgpu::DepthStencilState>,
    ) -> wgpu::RenderPipeline {
        let descriptor = wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: layouts, immediate_size: 0 };
        let layout = self.device.create_pipeline_layout(&descriptor);
        let target = color.map(|format| wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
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
                targets: if color.is_some() { std::slice::from_ref(&target) } else { &[] },
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

impl Fixed {
    pub(crate) fn new(device: &Device) -> Self {
        let (both, fragment, compute) = (ShaderStages::VERTEX_FRAGMENT, ShaderStages::FRAGMENT, ShaderStages::COMPUTE);
        let module = device.module(&[NODES, SCENE, SEEN, PARTLY, CAST]);
        let frame =
            device.layout(&[buffer(0, both, BufferBindingType::Uniform), buffer(1, both, READ), buffer(2, both, READ), buffer(3, both, READ)]);
        let ids = device.layout(&[texture(0, fragment, TextureSampleType::Uint)]);
        let maps = BindingType::Texture { sample_type: TextureSampleType::Depth, view_dimension: TextureViewDimension::D2Array, multisampled: false };
        let nearest = BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering);
        let seen = device.layout(&[
            texture(0, fragment, TextureSampleType::Uint),
            texture(1, fragment, TextureSampleType::Depth),
            buffer(2, fragment, WRITE),
            buffer(3, fragment, WRITE),
            buffer(4, fragment, READ),
            wgpu::BindGroupLayoutEntry { binding: 5, visibility: fragment, ty: maps, count: None },
            wgpu::BindGroupLayoutEntry { binding: 6, visibility: fragment, ty: nearest, count: None },
            buffer(7, fragment, READ),
            buffer(8, fragment, READ),
        ]);
        let casting = device.layout(&[buffer(0, both, BufferBindingType::Uniform)]);
        let dimming = device.layout(&[
            buffer(0, both, BufferBindingType::Uniform),
            buffer(1, fragment, WRITE),
            buffer(2, fragment, WRITE),
            texture(3, fragment, TextureSampleType::Depth),
        ]);
        let resolving = device.layout(&[
            buffer(0, compute, BufferBindingType::Uniform),
            texture(1, compute, UNFILTERED),
            texture(2, compute, TextureSampleType::Uint),
            texture(3, compute, TextureSampleType::Depth),
            buffer(4, compute, WRITE),
            buffer(5, compute, READ),
            buffer(6, compute, WRITE),
            buffer(7, compute, READ),
            buffer(8, compute, READ),
        ]);
        let nearer = || depth(true, CompareFunction::Greater);
        let whole = device.pipeline(&[Some(&frame)], (&module, "corner"), Some((&module, "whole")), Some(IDS), nearer());
        let sided = device.pipeline(&[Some(&frame)], (&module, "corner"), Some((&module, "partly")), Some(IDS), nearer());
        let always = depth(true, CompareFunction::Always);
        let sorted = device.pipeline(&[Some(&frame), Some(&ids)], (&module, "everywhere"), Some((&module, "sorted")), None, always);
        let caster = (&module, "caster");
        let darkens = [Some(&frame), None, None, Some(&casting)];
        let solid = device.pipeline(&darkens, caster, None, None, depth(true, CompareFunction::Less));
        let stops = device.pipeline(&darkens, caster, Some((&module, "stops")), None, depth(true, CompareFunction::Less));
        let dims = [Some(&frame), None, None, Some(&dimming)];
        let dims = device.pipeline(&dims, caster, Some((&module, "dims_light")), None, depth(false, CompareFunction::Always));
        let nearest = device.device.create_sampler(&wgpu::SamplerDescriptor::default());
        let layouts = wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&resolving)], immediate_size: 0 };
        let resolve = device.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("resolve"),
            layout: Some(&device.device.create_pipeline_layout(&layouts)),
            module: &device.module(&[RESOLVE]),
            entry_point: Some("resolve"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { module, frame, ids, seen, casting, dimming, resolving, whole, sided, sorted, solid, stops, dims, nearest, resolve }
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
    written: HashMap<u64, Option<Arc<Written>>>,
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
        let known = std::mem::take(&mut self.written);
        for nodes in nodes {
            self.written.entry(nodes.key).or_insert_with(|| match known.get(&nodes.key) {
                Some(written) => written.clone(),
                None => Written::of(nodes).map(Arc::new),
            });
        }
    }

    pub(crate) fn of(&self, nodes: &Nodes) -> Option<Arc<Written>> {
        self.written.get(&nodes.key).cloned().flatten()
    }

    /// Makes the pipelines that are missing, side by side, for shaders whose images are bound.
    pub(crate) fn compile(&mut self, device: &Device, fixed: &Fixed, wanted: &[(Arc<Written>, Part)]) {
        let mut texts: Vec<&str> = wanted.iter().map(|(written, _)| written.text.as_str()).collect();
        texts.sort_unstable();
        texts.dedup();
        if self.modules.len() > KINDS {
            self.modules.retain(|text, _| texts.binary_search(&text.as_str()).is_ok());
        }
        texts.retain(|text| !self.modules.contains_key(*text));
        let modules = parallel::map(&texts, 1, |text| device.module(&[NODES, SCENE, LIGHT, text, DRAW]));
        for (text, module) in texts.into_iter().zip(modules) {
            self.modules.insert(text.to_owned(), Module { module: Some(module), parts: HashMap::new() });
        }
        let mut missing: Vec<&(Arc<Written>, Part)> = Vec::new();
        for entry in wanted {
            let made = self.modules.get(&entry.0.text).is_some_and(|module| module.parts.contains_key(&entry.1));
            if !made && !missing.iter().any(|(written, part)| *part == entry.1 && written.text == entry.0.text) {
                missing.push(entry);
            }
        }
        let made = parallel::map(&missing, 1, |(written, part)| {
            let module = self.modules.get(&written.text)?.module.as_ref()?;
            let pictures = self.layouts.get(&written.pictures.len());
            let layouts = [Some(&fixed.frame), pictures, Some(&fixed.seen)];
            let (corner, everywhere, caster) = ((&fixed.module, "corner"), (&fixed.module, "everywhere"), (&fixed.module, "caster"));
            let own = |name| Some((module, name));
            let casting = |last| [Some(&fixed.frame), pictures, None, Some(last)];
            Some(match part {
                Part::Leaves => {
                    device.pipeline(&[Some(&fixed.frame), pictures], corner, own("partly"), Some(IDS), depth(true, CompareFunction::Greater))
                }
                Part::Lights => device.pipeline(&layouts, everywhere, own("shade"), Some(COLOR), depth(false, CompareFunction::Equal)),
                Part::Lays => device.pipeline(&layouts, corner, own("laid"), None, depth(false, CompareFunction::Greater)),
                Part::Stops => device.pipeline(&casting(&fixed.casting), caster, own("stops"), None, depth(true, CompareFunction::Less)),
                Part::Dims => device.pipeline(&casting(&fixed.dimming), caster, own("dims_light"), None, depth(false, CompareFunction::Always)),
            })
        });
        let made: Vec<_> = missing.into_iter().zip(made).map(|((written, part), pipeline)| (written.text.clone(), *part, pipeline)).collect();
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
        let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::default());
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
        assert_eq!(fault(&[RESOLVE]), None);
        assert_eq!(fault(&[NODES, SCENE, LIGHT, PLAIN, DRAW]), None);
        let mut scene = Scene::empty();
        let image = scene.add_image(white());
        let mut texts: Vec<(String, String)> = Vec::new();
        let mut left: Vec<&str> = Vec::new();
        for kind in kinds_of(Tree::Shader).into_iter().filter(|kind| kind.id != "materialOutput") {
            let choices = kind.settings.iter().flat_map(|setting| setting.choices.iter().map(|choice| Some((setting.id, *choice))));
            for setting in choices.chain([None]) {
                for output in kind.outputs {
                    let group = showing(kind, setting, &image, output.id, output.kind == SocketType::Shader);
                    let program = Program::new(&scene, &group, &mut Pictures::default());
                    let nodes = Nodes { key: 0, program: &program, sheet: Some(&program), sides: [1.0; 2], attributes: &[] };
                    match Written::of(&nodes) {
                        Some(written) => texts.push((format!("{} {setting:?} {}", kind.id, output.id), written.text)),
                        None => left.push(kind.id),
                    }
                }
            }
        }
        // To have a browser compile them too, which is stricter: all of them as a file.
        if let Ok(to) = std::env::var("SHADERS_OUT") {
            let mut all = vec![[NODES, SCENE, SEEN, PARTLY, CAST].concat(), RESOLVE.into(), [NODES, SCENE, LIGHT, PLAIN, DRAW].concat()];
            all.extend(texts.iter().map(|(_, text)| [NODES, SCENE, LIGHT, text, DRAW].concat()));
            std::fs::write(to, serde_json::to_vec(&all).unwrap()).unwrap();
        }
        let faults: Vec<_> =
            parallel::map(&texts, 1, |(name, text)| fault(&[NODES, SCENE, LIGHT, text, DRAW]).map(|fault| format!("{name}: {fault}")));
        let faults: Vec<_> = faults.into_iter().flatten().collect();
        assert!(faults.is_empty(), "{} of {}:\n{}", faults.len(), texts.len(), faults.join("\n"));
        // Nodes with no shader at all, or with none for some of their settings.
        left.dedup();
        let known = ["volumeAbsorption", "volumeScatter", "principledVolume", "voronoiTexture", "gradientTexture", "waveTexture", "separateColor"];
        assert_eq!(left, [&known[..], &["combineColor", "bump", "normalMap", "mixColor", "math"]].concat());
    }
}
