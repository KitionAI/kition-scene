//! Partial coverage is composited only once the nearest opaque sample is known.
//! A single image can contain both transparent and opaque texels on overlapping
//! faces, so sorting by object centre or even by triangle centre is insufficient.
//!
//! A picture whose air is painted after its surfaces keeps its layers apart, in a [`Veil`]: each
//! stands in the air of its own distance, and the air behind it is painted without it.

use super::draw::Strip;

struct Layer {
    slot: u32,
    depth: f32,
    color: [f32; 4],
    object: u32,
    face: u32,
}

/// See-through layers kept apart from the picture they lie on.
pub(super) struct Veil<'a, 'b> {
    /// Their light weighted by coverage, their coverage, and their mean distance.
    pub strip: &'a mut Strip<'b>,
    /// A layer's light through the air before it: (sample, distance, object, its own light).
    pub air: &'a (dyn Fn(usize, f32, u32, [f32; 3]) -> [f32; 3] + Sync),
}

pub(super) struct Layers {
    pub range: std::ops::Range<usize>,
    entries: Vec<Layer>,
    limit: usize,
    overflow: bool,
}

impl Layers {
    /// The layers of one of `strips` strips of a picture, which has `samples` samples. The strips
    /// share the storage.
    pub fn new(samples: usize, strips: usize) -> Self {
        Self { range: 0..samples, entries: Vec::new(), limit: (2_097_152 / strips.max(1)).max(65_536), overflow: false }
    }

    pub fn push(&mut self, slot: usize, depth: f32, color: [f32; 4], object: u32, face: u32) {
        // Use sparse storage for small translucent patches. On a large frame
        // finish a prefix first and revisit just the remaining samples.
        while self.entries.len() >= self.limit {
            if self.range.len() <= 1 {
                self.overflow = true;
                return;
            }
            self.range.end = self.range.start + self.range.len() / 2;
            self.entries.retain(|entry| (entry.slot as usize) < self.range.end);
            if slot >= self.range.end {
                return;
            }
        }
        self.entries.push(Layer { slot: slot as u32, depth, color, object, face });
    }

    /// Lays the layers over the strip and gives whether samples are left to draw again.
    pub fn resolve(&mut self, canvas: &mut Strip, mut veil: Option<Veil>) -> Result<bool, String> {
        if self.overflow {
            return Err("Too many translucent surfaces at one sample".into());
        }
        // One mesh may stand in one place twice: those keep the order they are listed in.
        self.entries
            .sort_by(|a, b| a.slot.cmp(&b.slot).then_with(|| b.depth.total_cmp(&a.depth)).then_with(|| (a.object, a.face).cmp(&(b.object, b.face))));
        for layer in self.entries.drain(..) {
            let slot = layer.slot as usize;
            if canvas.depth.get(slot).is_none_or(|z| layer.depth >= *z) {
                continue;
            }
            let [red, green, blue, alpha] = layer.color;
            let light = [red, green, blue];
            match &mut veil {
                Some(veil) => {
                    let light = (veil.air)(veil.strip.start() + slot, layer.depth, layer.object, light);
                    let before = veil.strip.color.get(slot).map_or(0., |pixel| pixel[3]);
                    let covered = before + (1. - before) * alpha;
                    if covered > 0.
                        && let Some(depth) = veil.strip.depth.get_mut(slot)
                    {
                        *depth = if before > 0. { *depth + (layer.depth - *depth) * alpha / covered } else { layer.depth };
                    }
                    lay(veil.strip, &layer, light);
                }
                None => lay(canvas, &layer, light),
            }
        }
        self.range = self.range.end..canvas.color.len();
        Ok(!self.range.is_empty())
    }
}

/// Lays a layer whose light is `light` over its sample.
fn lay(canvas: &mut Strip, layer: &Layer, light: [f32; 3]) {
    let (slot, alpha) = (layer.slot as usize, layer.color[3]);
    if let Some(pixel) = canvas.color.get_mut(slot) {
        for (dst, src) in pixel.iter_mut().zip(light) {
            *dst += (src - *dst) * alpha;
        }
        if let Some(covered) = pixel.get_mut(3) {
            *covered += (1. - *covered) * alpha;
        }
    }
    if alpha >= 0.5 && layer.object != super::draw::KEEP {
        if let Some(id) = canvas.object.get_mut(slot) {
            *id = layer.object;
        }
        if let Some(id) = canvas.face.get_mut(slot) {
            *id = layer.face;
        }
    }
}

#[test]
fn layers_split_large_frames_without_repeating_samples() {
    let mut out = super::Canvas::new(8, 2, [0., 0., 0., 1.]);
    let mut layers = Layers::new(out.color.len(), 1);
    layers.limit = 5;
    loop {
        for (depth, c) in [(1., [1., 0., 0., 0.5]), (2., [0., 1., 0., 0.5])] {
            for i in (0..16).rev() {
                if layers.range.contains(&i) {
                    layers.push(i, depth, c, 1, 2);
                }
            }
        }
        if !layers.resolve(&mut out.whole(), None).unwrap() {
            break;
        }
    }
    assert!(out.color.iter().all(|c| *c == [0.5, 0.25, 0., 1.]));
}
