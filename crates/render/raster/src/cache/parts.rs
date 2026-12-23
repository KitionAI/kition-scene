//! Face connectivity does not change when an object or a light moves.
//! Keep the triangle numbers so per-corner UVs still refer to the original mesh.
use std::collections::HashMap;

use super::Prepared;

#[derive(Debug, Default)]
pub(crate) struct Part {
    pub vertices: Vec<usize>,
    pub triangles: Vec<usize>,
    pub closed: bool,
}

impl Prepared {
    /// An empty list means we can draw the original buffers as a single part.
    pub(crate) fn shadow_parts(&self) -> &[Part] {
        if self.triangles.len() < 2 {
            return &[];
        }
        if self.parts.get().is_none() {
            // Not under the lock: the work is shared out, and a thread that waits for it may take
            // up another piece that asks for these parts.
            let made = split(self).unwrap_or_default().into();
            return self.parts.get_or_init(|| made);
        }
        self.parts.get().map_or(&[], |parts| parts)
    }
}

fn root(parents: &mut [usize], mut v: usize) -> Option<usize> {
    loop {
        let next = *parents.get(v)?;
        if next == v {
            return Some(v);
        }
        let grandparent = *parents.get(next)?;
        *parents.get_mut(v)? = grandparent;
        v = grandparent;
    }
}

fn split(mesh: &Prepared) -> Option<Vec<Part>> {
    let mut parents: Vec<_> = (0..mesh.mesh.positions.len()).collect();
    let mut count = parents.len();
    for &([a, b, c], _) in &mesh.triangles {
        let mut first = root(&mut parents, a as usize)?;
        for other in [b, c] {
            let last = root(&mut parents, other as usize)?;
            if first != last {
                *parents.get_mut(first.max(last))? = first.min(last);
                first = first.min(last);
                count -= 1;
            }
        }
    }
    if count <= 1 {
        return None;
    }

    // Assign parts in first-triangle order. Bound the per-part allocations on
    // imported triangle soups and ignore loose vertices, which cast no shadow.
    let mut parts = Vec::new();
    let mut numbers = HashMap::new();
    for (number, &([a, _, _], _)) in mesh.triangles.iter().enumerate() {
        let first = root(&mut parents, a as usize)?;
        let next = parts.len();
        let index = *numbers.entry(first).or_insert(next);
        if index == next {
            if next >= 8192 {
                return None;
            }
            parts.push(Part { closed: true, ..Part::default() });
        }
        parts.get_mut(index)?.triangles.push(number);
    }
    for v in 0..parents.len() {
        let first = root(&mut parents, v)?;
        if let Some(&index) = numbers.get(&first) {
            parts.get_mut(index)?.vertices.push(v);
        }
    }
    if !mesh.closed {
        for (a, _) in kition_scene_model::modifiers::boundary_edges(&mesh.mesh) {
            let first = root(&mut parents, a as usize)?;
            if let Some(&index) = numbers.get(&first) {
                parts.get_mut(index)?.closed = false;
            }
        }
    }
    Some(parts)
}
