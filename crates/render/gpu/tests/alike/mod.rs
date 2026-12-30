//! The same scene drawn by a GPU and by the software renderer, pixel for pixel.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::cell::Cell;
use std::sync::OnceLock;

use kition_scene_gpu::Gpu;
use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::{Link, Node, NodeGroup, Tree};
use kition_scene_model::{Camera, Id, Light, LightKind, Mesh, ObjectData, Scene};
use kition_scene_raster::painter::{Painter, Picture};
use kition_scene_raster::{Canvas, RenderOptions, render_camera_by, render_camera_passes};
use serde_json::Value;

/// The machine's GPU. Without one there is nothing to compare: the test says so and ends.
pub fn gpu() -> Option<&'static Gpu> {
    static OPEN: OnceLock<Result<Gpu, String>> = OnceLock::new();
    match OPEN.get_or_init(Gpu::open) {
        Ok(gpu) => Some(gpu),
        Err(why) => {
            eprintln!("skipped, there is no GPU: {why}");
            None
        }
    }
}

/// Notes whether the GPU drew the picture or left it.
struct Watched<'a> {
    gpu: &'a Gpu,
    drew: Cell<bool>,
}

impl Painter for Watched<'_> {
    fn paint(&self, picture: &Picture) -> Option<Canvas> {
        let canvas = self.gpu.paint(picture);
        self.drew.set(canvas.is_some());
        canvas
    }
}

pub struct Pair {
    pub software: Canvas,
    pub gpu: Canvas,
    /// The GPU drew its picture; otherwise the software renderer drew both.
    pub drew: bool,
}

pub fn options(samples: u32) -> RenderOptions {
    RenderOptions { samples, shadows: true, ambient_occlusion: false }
}

pub fn both(gpu: &Gpu, scene: &Scene, options: &RenderOptions) -> Pair {
    let watched = Watched { gpu, drew: Cell::new(false) };
    let drawn = render_camera_by(scene, options, &mut Default::default(), true, &watched).unwrap();
    let software = render_camera_passes(scene, options, &mut Default::default()).unwrap();
    assert_eq!(gpu.fault(), None);
    Pair { software, gpu: drawn, drew: watched.drew.get() }
}

/// How far apart two colours are, brighter ones by their own measure.
pub fn apart(a: [f32; 4], b: [f32; 4]) -> f32 {
    let one = |(a, b): (&f32, &f32)| if a == b || (a.is_nan() && b.is_nan()) { 0.0 } else { (a - b).abs() / a.abs().max(b.abs()).max(1.0) };
    a.iter().zip(&b).map(one).map(|apart| if apart.is_nan() { f32::INFINITY } else { apart }).fold(0.0, f32::max)
}

/// Half a step of an 8-bit picture.
pub const STEP: f32 = 0.5 / 255.0;

impl Pair {
    /// The pictures are the same but for `few` in a thousand of their pixels, where an edge runs
    /// through a sample, say.
    pub fn check(&self, name: &str, few: usize) {
        assert!(self.drew, "{name}: the GPU left it to the software renderer");
        let (a, b) = (&self.software, &self.gpu);
        assert_eq!((a.width, a.height), (b.width, b.height), "{name}");
        let all = a.color.len();
        let first = a.color[0];
        // To look at them: both pictures as files in this directory.
        if let Ok(to) = std::env::var("ALIKE_OUT") {
            for (which, canvas) in [("software", a), ("gpu", b)] {
                let text: Vec<u8> =
                    canvas.color.iter().flat_map(|c| [0, 1, 2].map(|at| (c[at].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8)).collect();
                let mut bytes = format!("P6 {} {} 255\n", a.width, a.height).into_bytes();
                bytes.extend(text);
                std::fs::write(format!("{to}/{}-{which}.ppm", name.replace([' ', ','], "_")), bytes).unwrap();
            }
        }
        assert!(a.color.iter().any(|color| apart(*color, first) > STEP), "{name}: there is nothing in the picture");
        let far = a.color.iter().zip(&b.color).filter(|(a, b)| apart(**a, **b) > STEP).count();
        let objects = a.object.iter().zip(&b.object).filter(|(a, b)| a != b).count();
        let faces = a.face.iter().zip(&b.face).filter(|(a, b)| a != b).count();
        let near = |(a, b): (&f32, &f32)| a == b || (a - b).abs() <= 1e-3 * a.abs().max(1.0);
        let depths = a.depth.iter().zip(&b.depth).filter(|(a, b)| !near((a, b))).count();
        let most = all * few / 1000;
        let found = [far, objects, faces, depths];
        assert!(found.iter().all(|count| *count <= most), "{name}: of {all} pixels {found:?} differ in colour, object, face and distance");
    }
}

/// Nodes and the links between them. Each node is known by its place, from 1.
#[derive(Default, Clone)]
pub struct Nodes {
    nodes: Vec<(String, Value)>,
    links: Vec<(u32, String, u32, String)>,
}

impl Nodes {
    pub fn add(&mut self, kind: &str, values: Value) -> u32 {
        self.nodes.push((kind.into(), values));
        self.nodes.len() as u32
    }

    /// A node with links into it: its socket, and the node and socket that go there.
    pub fn from(&mut self, kind: &str, values: Value, links: &[(&str, u32, &str)]) -> u32 {
        let to = self.add(kind, values);
        self.links.extend(links.iter().map(|(socket, from, from_socket)| (*from, (*from_socket).into(), to, (*socket).into())));
        to
    }

    /// Ends in `surface`, a node with a shader socket.
    pub fn material(mut self, scene: &mut Scene, surface: u32, socket: &str) -> Id {
        self.from("materialOutput", serde_json::json!({}), &[("Surface", surface, socket)]);
        let first = scene.take_id();
        let ids: Vec<Id> = self.nodes.iter().map(|_| scene.take_id()).collect();
        let id = |number: u32| ids[number as usize - 1];
        let node = |((kind, values), id): (&(String, Value), &Id)| Node {
            id: *id,
            kind: kind.clone(),
            location: [0.0; 2],
            values: values.as_object().unwrap().clone().into_iter().collect(),
        };
        let nodes = self.nodes.iter().zip(&ids).map(node).collect();
        let link = |(from, from_socket, to, to_socket): &(u32, String, u32, String)| Link {
            from: id(*from),
            from_socket: from_socket.clone(),
            to: id(*to),
            to_socket: to_socket.clone(),
        };
        let links = self.links.iter().map(link).collect();
        let group = NodeGroup { id: first, name: "Nodes".into(), tree: Tree::Shader, inputs: Vec::new(), outputs: Vec::new(), nodes, links };
        group.validate(&[]).unwrap();
        scene.node_groups.push(group);
        let material = scene.add_material("Nodes");
        scene.material_mut(material).unwrap().shader = Some(first);
        material
    }

    /// A surface that shines with the colour a socket gives.
    pub fn shown(mut self, scene: &mut Scene, from: u32, socket: &str) -> Id {
        let emission = self.from("emission", serde_json::json!({}), &[("Color", from, socket)]);
        self.material(scene, emission, "Emission")
    }
}

pub fn put(scene: &mut Scene, name: &str, mesh: Mesh, at: Vec3, material: Id) -> Id {
    let id = scene.add_object(name, ObjectData::mesh(mesh));
    let object = scene.object_mut(id).unwrap();
    (object.location, object.material) = (at, Some(material));
    id
}

pub fn sun(scene: &mut Scene, rotation: Vec3, radius: f32, color: Vec3) -> Id {
    let light = Light { power: 3.0, radius, color, ..Light::new(LightKind::Sun) };
    let sun = scene.add_object("Sun", ObjectData::Light(light));
    scene.object_mut(sun).unwrap().rotation = rotation;
    sun
}

/// An empty scene with a camera at a place, turned by an angle about each axis (degrees).
pub fn seen_from(at: Vec3, rotation: Vec3, camera: Camera, size: [u32; 2]) -> Scene {
    let mut scene = Scene::empty();
    let eye = scene.add_object("Eye", ObjectData::Camera(camera));
    let object = scene.object_mut(eye).unwrap();
    (object.location, object.rotation) = (at, rotation);
    scene.camera = Some(eye);
    (scene.render.width, scene.render.height) = (size[0], size[1]);
    (scene.world.color, scene.world.strength) = (Vec3::new(0.3, 0.45, 0.6), 0.4);
    scene
}
