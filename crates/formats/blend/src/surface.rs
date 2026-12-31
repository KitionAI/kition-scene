//! Resolve connected surface inputs. Images are taken only from the file's packed data.

mod graph;
mod maps;

use std::collections::{HashMap, HashSet, VecDeque};

use kition_scene_exchange::left_out::{self, LeftOut, Pictures, Why};
use kition_scene_model::glam::Vec3;
use kition_scene_model::node_tree::NodeGroup;
use kition_scene_model::{AlphaMode, Image, Material, World};

use crate::file::View;
use crate::{id_name, list};

fn inputs(node: View<'_>) -> impl Iterator<Item = View<'_>> {
    list(node, "inputs", 1024)
}

fn source(socket: View<'_>) -> Option<View<'_>> {
    socket.follow("link")?.follow("fromnode")
}

fn shader<'a>(owner: View<'a>, kind: &str) -> Option<View<'a>> {
    let tree = owner.follow("nodetree")?;
    let mut fallback = None;
    for node in list(tree, "nodes", 10_000) {
        match node.text("idname")?.as_str() {
            "ShaderNodeOutputMaterial" | "ShaderNodeOutputWorld" if node.int("flag").unwrap_or(64) & 64 != 0 => {
                let socket = inputs(node).find(|s| s.text("identifier").as_deref() == Some("Surface"))?;
                let connected = source(socket)?;
                return (connected.text("idname")? == kind).then_some(connected);
            }
            name if name == kind && fallback.is_none() => fallback = Some(node),
            _ => {}
        }
    }
    fallback
}

fn rgba(socket: View<'_>) -> Option<[f32; 4]> {
    let values = socket.follow("default_value")?.floats("value")?;
    values.iter().all(|v| v.is_finite()).then_some(())?;
    values.try_into().ok()
}

fn scalar(socket: View<'_>) -> Option<f32> {
    socket.follow("default_value")?.f32("value").filter(|v| v.is_finite())
}

/// Whether the nodes of a material are made for hair: they read what a strand has of its own, or
/// scatter light as hair does.
pub fn for_hair(material: View<'_>) -> bool {
    let nodes = material.follow("nodetree").into_iter().flat_map(|tree| list(tree, "nodes", 10_000));
    nodes.filter_map(|node| node.text("idname")).any(|kind| matches!(kind.as_str(), "ShaderNodeHairInfo" | "ShaderNodeBsdfHairPrincipled"))
}

pub fn world(data: View<'_>) -> Option<World> {
    let mut world = World::default();
    if let Some(node) = shader(data, "ShaderNodeBackground") {
        for input in inputs(node) {
            match input.text("identifier").as_deref() {
                Some("Color") => {
                    if let Some([r, g, b, _]) = rgba(input) {
                        world.color = Vec3::new(r, g, b);
                    }
                }
                Some("Strength") => world.strength = scalar(input).unwrap_or(1.0).max(0.0),
                _ => {}
            }
        }
    } else {
        world.color = Vec3::new(data.f32("horr")?, data.f32("horg")?, data.f32("horb")?);
    }
    world.color.is_finite().then_some(world)
}

// Prefer the nearest linked texture, without taking masks, bump heights or coordinates for colour.
fn image(socket: View<'_>, alpha: bool) -> Option<View<'_>> {
    let mut queue = VecDeque::from([socket]);
    let mut seen = HashSet::new();
    while let Some(input) = queue.pop_front() {
        if !seen.insert(input.block) {
            continue;
        }
        let Some(node) = source(input) else { continue };
        let kind = node.text("idname")?;
        if kind == "ShaderNodeTexImage" {
            let output = input.follow("link")?.follow("fromsock")?;
            if (output.text("identifier")? == "Alpha") == alpha {
                return node.follow("id").filter(|data| data.info.name == "Image");
            }
            continue;
        }
        for next in inputs(node) {
            if queue.len() + seen.len() >= 1024 {
                return None;
            }
            if next.pointer("link") == 0 {
                continue;
            }
            let name = next.text("identifier").unwrap_or_default();
            let relevant = match kind.as_str() {
                "NodeReroute" => true,
                "ShaderNodeNormalMap" => name == "Color",
                "ShaderNodeBump" => name == "Normal",
                "ShaderNodeMix" => name.starts_with("A_") || name.starts_with("B_"),
                "ShaderNodeMixRGB" => name == "Color1" || name == "Color2",
                "ShaderNodeMath" => alpha,
                _ => false,
            };
            if relevant {
                queue.push_back(next);
            }
        }
    }
    None
}

#[derive(Default)]
pub struct Images {
    pub values: Vec<Image>,
    by_block: HashMap<usize, String>,
    /// The pictures it does not read.
    pub left_out: LeftOut,
    /// The names of texture coordinates that are not a mesh's own.
    further_uvs: std::collections::BTreeSet<String>,
    pictures: Pictures,
}

impl Images {
    /// With the names of the texture coordinates that are not a mesh's own.
    pub fn beside(further_uvs: std::collections::BTreeSet<String>) -> Self {
        Self { further_uvs, ..Self::default() }
    }

    /// The picture `data` packs, by its hash; one that does not come in is noted.
    fn packed(&mut self, data: View<'_>) -> Option<String> {
        match self.read(data) {
            Ok(hash) => Some(hash),
            Err(why) => {
                self.left_out.picture(id_name(&data), why);
                None
            }
        }
    }

    fn read(&mut self, data: View<'_>) -> Result<String, Why> {
        let packed = list(data, "packedfiles", 1).next().and_then(|item| item.follow("packedfile")).or_else(|| data.follow("packedfile"));
        let (packed, block) = packed.and_then(|packed| Some((packed, packed.target("data")?))).ok_or(left_out::NOT_IN_FILE)?;
        if let Some(hash) = self.by_block.get(&block.index) {
            return Ok(hash.clone());
        }
        let size = packed.int("size").and_then(|size| usize::try_from(size).ok()).ok_or(left_out::DAMAGED)?;
        let bytes = data.file.bytes(block);
        // An OpenEXR picture is kept in another format, which takes less room.
        let exr = kition_scene_model::exr::is_exr(bytes);
        let most = if exr { kition_scene_model::exr::MAX_BYTES } else { kition_scene_model::scene::MAX_IMAGE_BYTES };
        if size > most {
            return Err(left_out::refused(size));
        }
        let bytes = bytes.get(..size).ok_or(left_out::DAMAGED)?;
        let mut image = self.pictures.read(id_name(&data), bytes.to_vec())?;
        if exr && data.nested("colorspace_settings").and_then(|space| space.text("name")).as_deref() == Some("sRGB") {
            let light = kition_scene_model::hdr::from_srgb(&image.bytes).ok_or(left_out::DAMAGED)?;
            image = Image::new(image.name, light).map_err(|_| left_out::DAMAGED)?;
        }
        let hash = self.store(image);
        self.by_block.insert(block.index, hash.clone());
        Ok(hash)
    }

    fn store(&mut self, image: Image) -> String {
        let hash = image.hash.clone();
        if !self.values.iter().any(|known| known.hash == hash) {
            self.values.push(image);
        }
        hash
    }

    /// A material, and the shader group that gives its surface when its own fields cannot say all
    /// of it (they are what the material viewport shows then).
    pub fn material(&mut self, data: View<'_>, mesh: Option<&kition_scene_model::Mesh>) -> (Material, Option<NodeGroup>) {
        let material = self.fields(data, mesh);
        let principled = shader(data, "ShaderNodeBsdfPrincipled").is_some();
        // Nodes without a counterpart leave the fields as the closest there is; without a
        // Principled BSDF there are no fields to read, and the nodes that are known say more.
        let graph = graph::read(data, self).filter(|graph| graph.needed && (graph.whole || !principled));
        (material, graph.map(|graph| graph.group))
    }

    /// The shader group that gives the world's light from each direction, with its images, when
    /// the world has nodes that say more than one colour.
    pub fn sky(&mut self, data: View<'_>) -> Option<(NodeGroup, Vec<Image>)> {
        let graph = graph::read_world(data, self)?;
        let used: HashSet<&str> = graph.group.images().collect();
        let images = self.values.iter().filter(|image| used.contains(image.hash.as_str())).cloned().collect();
        Some((graph.group, images))
    }

    fn fields(&mut self, data: View<'_>, mesh: Option<&kition_scene_model::Mesh>) -> Material {
        let mut out = Material::new(0, id_name(&data));
        if let (Some(r), Some(g), Some(b)) = (data.f32("r"), data.f32("g"), data.f32("b")) {
            out.base_color = [r, g, b, data.f32("a").unwrap_or(1.0)];
        }
        out.metallic = data.f32("metallic").filter(|v| v.is_finite()).unwrap_or(out.metallic).clamp(0., 1.);
        out.roughness = data.f32("roughness").filter(|v| v.is_finite()).unwrap_or(out.roughness).clamp(0., 1.);
        if !out.base_color.iter().all(|v| v.is_finite()) {
            out.base_color = [0.8, 0.8, 0.8, 1.];
        }
        let Some(node) = shader(data, "ShaderNodeBsdfPrincipled") else { return out };
        out.specular_texture = maps::specular(node, self).map(|map| self.store(map));
        let mut sheen = 0.;
        let mut tint = Vec3::ONE;
        let mut colour = None;
        let mut alpha = None;
        let mut opacity = 1.0;
        for input in inputs(node) {
            match input.text("identifier").as_deref() {
                Some("Base Color") => {
                    colour = Some(input);
                    out.base_color_texture =
                        maps::strand_colour(input).map(|map| self.store(map)).or_else(|| image(input, false).and_then(|data| self.packed(data)));
                    out.base_color = if out.base_color_texture.is_some() { [1.; 4] } else { graph::average(input, 0).unwrap_or(out.base_color) };
                }
                Some("Normal") => {
                    if let Some(base) = image(input, false).and_then(|data| self.packed(data)) {
                        out.normal_texture = Some(maps::bump::bake(input, self, &base, mesh).map(|map| self.store(map)).unwrap_or(base));
                    }
                }
                Some("Sheen Weight") => sheen = scalar(input).unwrap_or(0.).clamp(0., 1.),
                Some("Sheen Tint") => {
                    if let Some([r, g, b, _]) = rgba(input) {
                        tint = Vec3::new(r, g, b).clamp(Vec3::ZERO, Vec3::ONE);
                    }
                }
                Some("Sheen Roughness") => out.sheen_roughness = scalar(input).unwrap_or(0.5).clamp(0., 1.),
                Some("Transmission Weight") => out.transmission = scalar(input).unwrap_or(0.).clamp(0., 1.),
                Some("IOR") => out.ior = scalar(input).unwrap_or(out.ior).clamp(1., 10.),
                Some("Metallic") => out.metallic = scalar(input).unwrap_or(out.metallic).clamp(0., 1.),
                Some("Roughness") => {
                    out.metallic_roughness_texture = maps::roughness(input, self).map(|map| self.store(map));
                    if out.metallic_roughness_texture.is_none() && out.metallic == 0.0 {
                        out.metallic_roughness_texture = image(input, false).and_then(|data| self.packed(data));
                    }
                    out.roughness = if out.metallic_roughness_texture.is_some() { 1. } else { scalar(input).unwrap_or(out.roughness).clamp(0., 1.) };
                }
                Some("Alpha") => {
                    alpha = Some(input);
                    opacity = scalar(input).unwrap_or(1.).clamp(0., 1.);
                }
                Some("Emission Color") if input.pointer("link") == 0 => {
                    if let Some([r, g, b, _]) = rgba(input) {
                        out.emission = Vec3::new(r, g, b);
                    }
                }
                Some("Emission Color") => {
                    // Only a colour link is a multiplier of white. Do not mistake
                    // an arbitrary mask or a procedural node's inputs for one.
                    if let Some(node) = source(input)
                        && matches!(node.text("idname").as_deref(), Some("ShaderNodeTexImage" | "NodeReroute"))
                        && let Some(hash) = image(input, false).and_then(|data| self.packed(data))
                    {
                        out.emission_texture = Some(hash);
                        out.emission = Vec3::ONE;
                    }
                }
                Some("Emission Strength") => out.emission_strength = scalar(input).unwrap_or(0.).max(0.),
                _ => {}
            }
        }
        out.sheen_color = tint * sheen;
        if let Some(input) = alpha
            && let Some(mask) = image(input, true).and_then(|data| self.packed(data))
            && out.base_color_texture.as_ref().is_none_or(|image| *image == mask)
        {
            if out.base_color_texture.is_none() {
                out.base_color_texture =
                    self.values.iter().find(|item| item.hash == mask).and_then(|image| maps::opacity(input, image)).map(|map| self.store(map));
            }
            out.alpha_mode = AlphaMode::Blend;
        }
        if let (Some(input), Some(base)) = (colour, out.base_color_texture.as_deref())
            && let Some(map) = maps::colour(input, self, base)
        {
            out.base_color_texture = Some(self.store(map));
        }
        if opacity < 1. {
            if let Some(a) = out.base_color.last_mut() {
                *a = opacity;
            }
            out.alpha_mode = AlphaMode::Blend;
        }
        out
    }
}
