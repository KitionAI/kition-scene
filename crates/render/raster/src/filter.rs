//! Separable Blackman-Harris reconstruction of camera samples in scene-linear light.
//! Keep only the horizontal rows needed for the current output row.

use std::collections::VecDeque;
use std::f32::consts::PI;

use glam::Vec4;

use super::Canvas;

struct Weights {
    first: usize,
    taps: Vec<f32>,
}

fn kernel(length: usize, samples: usize, radius: f32) -> Vec<Weights> {
    let n = length * samples;
    let reach = radius * samples as f32;
    (0..length)
        .map(|i| {
            let centre = (i as f32 + 0.5) * samples as f32 - 0.5;
            let first = (centre - reach).ceil() as usize;
            let last = ((centre + reach).floor() as usize).min(n - 1);
            let mut taps = (first..=last)
                .map(|j| {
                    let x = PI * (j as f32 - centre) / reach;
                    0.35875 + 0.48829 * x.cos() + 0.14128 * (2. * x).cos() + 0.01168 * (3. * x).cos()
                })
                .collect::<Vec<_>>();
            // Normalise the truncated footprint as well, so flat fields stay flat at the frame edges.
            let total: f32 = taps.iter().sum();
            for t in &mut taps {
                *t /= total;
            }
            Weights { first, taps }
        })
        .collect()
}

pub(super) fn reconstruct(source: &Canvas, out: &mut Canvas, samples: u32, size: f32) {
    let (width, height) = (out.width as usize, out.height as usize);
    if width == 0 || height == 0 {
        return;
    }
    let radius = size.clamp(0.5, 4.);
    let horizontal = kernel(width, samples as usize, radius);
    let vertical = kernel(height, samples as usize, radius);
    let mut cache = VecDeque::<Vec<Vec4>>::new();
    let mut top = 0;
    let mut pool = Vec::new();
    for (kernel, row) in vertical.iter().zip(out.color.chunks_exact_mut(width)) {
        while top < kernel.first {
            if let Some(line) = cache.pop_front() {
                pool.push(line);
            }
            top += 1;
        }
        while cache.len() < kernel.taps.len() {
            let offset = (top + cache.len()) * source.width as usize;
            let mut line = pool.pop().unwrap_or_else(|| vec![Vec4::ZERO; width]);
            for (k, dst) in horizontal.iter().zip(&mut line) {
                let Some(src) = source.color.get(offset + k.first..) else { continue };
                *dst = src.iter().zip(&k.taps).fold(Vec4::ZERO, |sum, (&p, &w)| sum + Vec4::from_array(p).max(Vec4::ZERO) * w);
            }
            cache.push_back(line);
        }
        row.fill([0.; 4]);
        for (line, &w) in cache.iter().zip(&kernel.taps) {
            for (&c, dst) in line.iter().zip(row.iter_mut()) {
                *dst = (Vec4::from_array(*dst) + c * w).to_array();
            }
        }
    }
}
