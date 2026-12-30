//! The shadow maps of lamps that are somewhere, as the software renderer drew them: words that a
//! shader looks them up in.

use std::sync::Arc;

use kition_scene_raster::shadow::{Area, Pane, Partial, ShadowMap};
use wgpu::BufferUsages;

use crate::device::Device;
use crate::meshes::NOTHING;
use crate::words::{Words, placed};

/// The words of a depth picture's head.
const PANE: usize = 48;

/// The maps of a picture's lamps on the GPU, for as long as neither the lamps nor what casts their
/// shadows move.
#[derive(Debug)]
pub(crate) struct Panes {
    maps: Vec<Arc<ShadowMap>>,
    /// Where the pictures of each map begin, and how many there are.
    pub(crate) places: Vec<[u32; 2]>,
    pub(crate) words: wgpu::Buffer,
}

impl Drop for Panes {
    fn drop(&mut self) {
        self.words.destroy();
    }
}

impl Panes {
    /// Whether these are the maps.
    pub(crate) fn are<'a>(&self, maps: impl Iterator<Item = &'a Arc<ShadowMap>> + Clone) -> bool {
        self.maps.len() == maps.clone().count() && self.maps.iter().zip(maps).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// `None` when they are more than a shader can read.
    pub(crate) fn new<'a>(device: &Device, maps: impl Iterator<Item = &'a Arc<ShadowMap>>) -> Option<Self> {
        let maps: Vec<_> = maps.cloned().collect();
        let mut places = Vec::with_capacity(maps.len());
        let mut panes: Vec<Pane> = Vec::new();
        for map in &maps {
            let first = panes.len();
            panes.extend(map.panes());
            places.push([PANE.checked_mul(first)?, panes.len() - first].map(|place| u32::try_from(place).unwrap_or(u32::MAX)));
        }
        // The heads, then the lists of each, then the pictures as they are.
        let mut lists = Words::default();
        let after = PANE * panes.len();
        let mut heads = Words::default();
        let mut begins = Vec::with_capacity(panes.len());
        for pane in &panes {
            begins.push(list(&mut lists, after, pane)?);
        }
        let mut next = placed((after + lists.0.len()) as u64);
        let mut run = |pixels: &[f32]| {
            if pixels.is_empty() {
                return Some(NOTHING);
            }
            let first = u32::try_from(next).ok()?;
            next += placed(pixels.len() as u64);
            Some(first)
        };
        for (pane, lists) in panes.iter().zip(begins) {
            heads.matrix(pane.view).matrix(pane.view_projection).four(pane.depth_row);
            heads.whole(pane.size).number(pane.texel).whole(pane.reach);
            heads.wholes([run(pane.depth)?, run(pane.near)?, run(pane.pass)?]).wholes(lists).wholes([0; 2]);
        }
        heads.wholes(lists.0);
        let pictures = panes.iter().flat_map(|pane| [pane.depth, pane.near, pane.pass]).filter(|pixels| !pixels.is_empty());
        let runs: Vec<&[u32]> = std::iter::once(heads.run()).chain(pictures.map(bytemuck::cast_slice)).collect();
        let words = device.filled("panes", BufferUsages::STORAGE, &runs)?;
        Some(Self { maps, places, words })
    }
}

/// What a picture's head says of its lists: where the areas begin, the squares, the texels, the samples.
fn list(lists: &mut Words, after: usize, pane: &Pane) -> Option<[u32; 4]> {
    let place = |lists: &Words| u32::try_from(after + lists.0.len()).ok();
    let mut begins = [NOTHING; 4];
    let [areas, tiles, cells, samples] = &mut begins;
    // Far more than anything is away; what is infinite a shader need not know.
    let far = |depth: f32| depth.min(1e30);
    if !pane.areas.is_empty() {
        *areas = place(lists)?;
        for Area { nearest, position, opaque_max, partial } in pane.areas {
            lists.numbers([far(*nearest), position.x, position.y, far(*opaque_max)]).whole(u32::from(*partial));
        }
    }
    let Partial { tiles: squares, cells: texels, samples: parts } = &pane.coverage;
    if !squares.is_empty() {
        *tiles = place(lists)?;
        lists.wholes(squares.iter().copied());
        *cells = place(lists)?;
        lists.wholes(texels.iter().flatten().copied());
        *samples = place(lists)?;
        lists.numbers(parts.iter().flatten().copied());
    }
    Some(begins)
}
