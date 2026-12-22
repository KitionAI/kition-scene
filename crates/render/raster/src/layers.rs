//! Partial coverage is composited only once the nearest opaque sample is known.
//! A single image can contain both transparent and opaque texels on overlapping
//! faces, so sorting by object centre or even by triangle centre is insufficient.

use super::Canvas;

struct Layer {
    slot: u32,
    depth: f32,
    color: [f32; 4],
    object: u32,
    face: u32,
}

pub(super) struct Layers {
    pub range: std::ops::Range<usize>,
    entries: Vec<Layer>,
    limit: usize,
    overflow: bool,
}

impl Layers {
    pub fn new(samples: usize) -> Self {
        Self { range: 0..samples, entries: Vec::new(), limit: 2_097_152, overflow: false }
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

    pub fn resolve(&mut self, canvas: &mut Canvas) -> Result<bool, String> {
        if self.overflow {
            return Err("Too many translucent surfaces at one sample".into());
        }
        self.entries.sort_unstable_by(|a, b| {
            a.slot.cmp(&b.slot).then_with(|| b.depth.total_cmp(&a.depth)).then_with(|| (a.object, a.face).cmp(&(b.object, b.face)))
        });
        for layer in self.entries.drain(..) {
            let slot = layer.slot as usize;
            if canvas.depth.get(slot).is_none_or(|z| layer.depth >= *z) {
                continue;
            }
            let [_, _, _, alpha] = layer.color;
            if let Some(pixel) = canvas.color.get_mut(slot) {
                for (dst, src) in pixel.iter_mut().zip(layer.color).take(3) {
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
        self.range = self.range.end..canvas.color.len();
        Ok(!self.range.is_empty())
    }
}

#[test]
fn layers_split_large_frames_without_repeating_samples() {
    let mut out = Canvas::new(8, 2, [0., 0., 0., 1.]);
    let mut layers = Layers::new(out.color.len());
    layers.limit = 5;
    loop {
        for (depth, c) in [(1., [1., 0., 0., 0.5]), (2., [0., 1., 0., 0.5])] {
            for i in (0..16).rev() {
                if layers.range.contains(&i) {
                    layers.push(i, depth, c, 1, 2);
                }
            }
        }
        if !layers.resolve(&mut out).unwrap() {
            break;
        }
    }
    assert!(out.color.iter().all(|c| *c == [0.5, 0.25, 0., 1.]));
}
