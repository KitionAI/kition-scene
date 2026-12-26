//! Flatten supported scalar links to the channels of a scene texture.

pub(super) mod bump;

use kition_scene_model::{Image, pixels};

use super::{Images, View, image, inputs, scalar, source};

fn socket<'a>(node: View<'a>, name: &str) -> Option<View<'a>> {
    inputs(node).find(|s| s.text("identifier").as_deref() == Some(name))
}

fn constant(node: View<'_>, name: &str) -> Option<f32> {
    scalar(socket(node, name).filter(|s| s.pointer("link") == 0)?)
}

fn encode(name: String, width: usize, height: usize, pixels: &[u8]) -> Option<Image> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width.try_into().ok()?, height.try_into().ok()?);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().ok()?.write_image_data(pixels).ok()?;
    }
    Image::new(name, bytes).ok()
}

fn unit(x: f32) -> u8 {
    (x.clamp(0., 1.) * 255.).round() as u8
}

// An image driving only opacity must not tint the surface. Precompute any simple
// power or gain chain once for all 256 possible alpha values.
pub(super) fn opacity(input: View<'_>, mask: &Image) -> Option<Image> {
    let mut current = input;
    let mut ops = Vec::new();
    for _ in 0..16 {
        let node = source(current)?;
        match node.text("idname")?.as_str() {
            "ShaderNodeTexImage" => break,
            "NodeReroute" => current = inputs(node).next()?,
            "ShaderNodeMath" => {
                let op = node.int("custom1")?;
                if !matches!(op, 2 | 10) {
                    break;
                }
                let Some(factor) = constant(node, "Value_001") else { break };
                ops.push((op, factor, node.int("custom2").unwrap_or(0) & 1 != 0));
                current = socket(node, "Value")?;
            }
            _ => break,
        }
    }
    let table: [u8; 256] = std::array::from_fn(|index| {
        let mut x = index as f32 / 255.;
        for &(op, factor, clamp) in ops.iter().rev() {
            x = if op == 2 { x * factor } else { x.powf(factor) };
            if clamp {
                x = x.clamp(0., 1.);
            }
        }
        unit(x)
    });
    let (width, height, mut pixels) = pixels::decode_rgba8(mask)?;
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        *r = 255;
        *g = 255;
        *b = 255;
        *a = *table.get(usize::from(*a))?;
    }
    encode(format!("{} opacity", mask.name), width, height, &pixels)
}

fn remap(node: View<'_>) -> Option<[f32; 4]> {
    if node.text("idname")? != "ShaderNodeMapRange" {
        return None;
    }
    let lo = constant(node, "From Min")?;
    let hi = constant(node, "From Max")?;
    (lo != hi).then_some([lo, hi, constant(node, "To Min")?, constant(node, "To Max")?])
}

fn branch(input: View<'_>) -> Option<f32> {
    if input.pointer("link") == 0 {
        return scalar(input);
    }
    // Use the centre of the output range for procedural variation around a finish.
    let [_, _, a, b] = remap(source(input)?)?;
    Some((a + b) * 0.5)
}

fn component(socket: View<'_>) -> Option<(View<'_>, usize)> {
    let node = source(socket)?;
    if node.text("idname")? != "ShaderNodeSeparateColor" {
        return None;
    }
    let channel = match socket.follow("link")?.follow("fromsock")?.text("identifier")?.as_str() {
        "Red" => 0,
        "Green" => 1,
        "Blue" => 2,
        _ => return None,
    };
    Some((image(inputs(node).next()?, false)?, channel))
}

struct Mask {
    width: usize,
    height: usize,
    values: Vec<u8>,
}

fn mask(mix: View<'_>, images: &mut Images) -> Option<Mask> {
    mask_input(socket(mix, "Factor_Float")?, images)
}

fn mask_input(factor: View<'_>, images: &mut Images) -> Option<Mask> {
    let range = source(factor)?;
    let (mask, [lo, hi, start, end]) = match remap(range) {
        Some(map) => (socket(range, "Value")?, map),
        None => (factor, [0., 1., 0., 1.]),
    };
    let node = source(mask)?;
    let (data, c0, c1) = if node.text("idname")? == "ShaderNodeMath" && node.int("custom1") == Some(13) {
        let (first, r) = component(socket(node, "Value")?)?;
        let (second, g) = component(socket(node, "Value_001")?)?;
        if first.block != second.block {
            return None;
        }
        (first, r, g)
    } else {
        let (data, c) = component(mask)?;
        (data, c, c)
    };
    let hash = images.packed(data)?;
    let packed = images.values.iter().find(|item| item.hash == hash)?;
    let (width, height, pixels) = pixels::decode_rgba8(packed)?;
    let linear = data.nested("colorspace_settings").and_then(|s| s.text("name")).is_some_and(|s| s == "Non-Color" || s.starts_with("Linear"));
    let table: [u8; 256] = std::array::from_fn(|index| {
        let x = index as f32 / 255.;
        let x = if linear {
            x
        } else if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        };
        unit(start + (end - start) * (x - lo) / (hi - lo))
    });
    let mut values = Vec::with_capacity(width * height);
    for pixel in pixels.as_chunks::<4>().0 {
        let level = (*pixel.get(c0)?).max(*pixel.get(c1)?);
        values.push(*table.get(usize::from(level))?);
    }
    Some(Mask { width, height, values })
}

// A colour-channel mask mixed between two scalar finishes. The green channel
// stores roughness, and white in the blue channel leaves the metallic factor alone.
pub(super) fn roughness(input: View<'_>, images: &mut Images) -> Option<Image> {
    let mix = source(input)?;
    if mix.text("idname")? != "ShaderNodeMix" {
        return None;
    }
    let a = branch(socket(mix, "A_Float")?)?;
    let b = branch(socket(mix, "B_Float")?)?;
    let mask = mask(mix, images)?;
    let mut pixels = Vec::with_capacity(mask.values.len() * 4);
    for level in mask.values {
        pixels.extend_from_slice(&[255, unit(a + (b - a) * f32::from(level) / 255.), 255, 255]);
    }
    encode("Roughness".into(), mask.width, mask.height, &pixels)
}

fn srgb(x: f32) -> u8 {
    unit(if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1. / 2.4) - 0.055 })
}

fn tint(input: View<'_>) -> Option<[f32; 4]> {
    if input.pointer("link") == 0 {
        return super::rgba(input);
    }
    let mix = source(input)?;
    if mix.text("idname")? != "ShaderNodeMix" {
        return None;
    }
    let color = |name| super::rgba(socket(mix, name).filter(|s| s.pointer("link") == 0)?);
    let a = color("A_Color")?;
    let b = color("B_Color")?;
    // Use the midpoint of a procedural colour ramp if no constant factor is available.
    let factor = constant(mix, "Factor_Float").unwrap_or(0.5).clamp(0., 1.);
    Some(std::array::from_fn(|i| {
        let start = a.get(i).copied().unwrap_or_default();
        start + (b.get(i).copied().unwrap_or_default() - start) * factor
    }))
}

// Mix an image with a flat or procedural tint in linear light. The image's original
// alpha is independent of its RGB and may also drive the surface's opacity.
pub(super) fn colour(input: View<'_>, images: &mut Images, base: &str) -> Option<Image> {
    let mix = source(input)?;
    if mix.text("idname")? != "ShaderNodeMix" {
        return None;
    }
    let left = socket(mix, "A_Color")?;
    let right = socket(mix, "B_Color")?;
    let (tint, invert) = if image(right, false).is_some() { (tint(left)?, false) } else { (tint(right)?, true) };
    let mask = mask(mix, images)?;
    let original = images.values.iter().find(|image| image.hash == base)?;
    let (width, height, mut rgba) = pixels::decode_rgba8(original)?;
    if (width, height) != (mask.width, mask.height) {
        return None;
    }
    let flat = tint.map(srgb);
    for (pixel, level) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(mask.values) {
        let level = if invert { 255 - level } else { level };
        let t = f32::from(level) / 255.;
        for ((value, start), encoded) in pixel.iter_mut().take(3).zip(tint).zip(flat) {
            match level {
                0 => *value = encoded,
                255 => {}
                _ => {
                    let x = f32::from(*value) / 255.;
                    let linear = if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
                    *value = srgb(start + (linear - start) * t);
                }
            }
        }
    }
    encode(format!("{} mix", original.name), width, height, &rgba)
}

// Store the tinted specular level in linear RGB, independently of the colour and finish.
// A constant uses a single texel so the same slot works on surfaces with and without UVs.
pub(super) fn specular(node: View<'_>, images: &mut Images) -> Option<Image> {
    let input = socket(node, "Specular IOR Level")?;
    let tint = socket(node, "Specular Tint").filter(|s| s.pointer("link") == 0).and_then(super::rgba).unwrap_or([1.; 4]);
    let [r, g, b, _] = tint;
    let texel = |x: f32| [unit(x * r), unit(x * g), unit(x * b), 255];
    if input.pointer("link") == 0 {
        let level = scalar(input)?;
        if level == 0.5 && [r, g, b] == [1.; 3] {
            return None;
        }
        return encode("Specular".into(), 1, 1, &texel(level));
    }
    let mix = source(input)?;
    if mix.text("idname")? != "ShaderNodeMix" {
        return None;
    }
    let a = branch(socket(mix, "A_Float")?)?;
    let b = branch(socket(mix, "B_Float")?)?;
    let mask = mask(mix, images)?;
    let mut pixels = Vec::with_capacity(mask.values.len() * 4);
    for level in mask.values {
        pixels.extend_from_slice(&texel(a + (b - a) * f32::from(level) / 255.));
    }
    encode("Specular".into(), mask.width, mask.height, &pixels)
}

// Hair ribbons use U from root to tip. Sample a linear RGB colour ramp at texel centres.
pub(super) fn strand_colour(input: View<'_>) -> Option<Image> {
    let ramp = source(input)?;
    if ramp.text("idname")? != "ShaderNodeValToRGB" {
        return None;
    }
    let factor = socket(ramp, "Fac")?;
    if source(factor)?.text("idname")? != "ShaderNodeHairInfo" || factor.follow("link")?.follow("fromsock")?.text("identifier")? != "Intercept" {
        return None;
    }
    let band = ramp.follow("storage")?;
    let first = band.nested("data")?;
    let count = usize::try_from(band.int("tot")?).ok()?;
    if count == 0 || count > band.info.fields.get("data")?.count.min(32) {
        return None;
    }
    let mut stops = Vec::with_capacity(count);
    for i in 0..count {
        let at = first.at.checked_add(i.checked_mul(first.info.size)?)?;
        let stop = first.file.view("CBData", at, first.block)?;
        let pos = stop.f32("pos")?;
        let rgb = kition_scene_model::glam::Vec3::new(stop.f32("r")?, stop.f32("g")?, stop.f32("b")?);
        if !pos.is_finite() || !rgb.is_finite() {
            return None;
        }
        stops.push((pos, rgb));
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pixels = Vec::with_capacity(256 * 4);
    for i in 0..256 {
        let t = (i as f32 + 0.5) / 256.;
        let n = stops.partition_point(|(pos, _)| *pos <= t);
        let &(p, a) = stops.get(n.saturating_sub(1))?;
        let rgb = match stops.get(n) {
            Some(&(q, b)) if q > p => a.lerp(b, ((t - p) / (q - p)).clamp(0., 1.)),
            _ => a,
        };
        pixels.extend_from_slice(&[srgb(rgb.x), srgb(rgb.y), srgb(rgb.z), 255]);
    }
    encode("Strand colour".into(), 256, 1, &pixels)
}
