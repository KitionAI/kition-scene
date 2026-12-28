//! More Edit Mode operations: extruding vertices and edges, extruding faces one by one,
//! dissolving, bridging edge loops, bisecting, symmetrizing, spinning, bevelling vertices, and
//! splitting a selection off. Counts are checked in `tests/ops_topology.rs`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{Mat3, Vec2, Vec3};

use crate::error::{Result, SceneError};
use crate::mesh::{Mesh, face_edges};

const EPSILON: f32 = 1e-5;

fn index(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Edges with both ends in `vertices`.
pub fn selected_edges(mesh: &Mesh, vertices: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    mesh.edges().into_iter().filter(|[a, b]| vertices.contains(a) && vertices.contains(b)).map(|[a, b]| (a, b)).collect()
}

/// Drops loose edges that faces now use, and repeats.
fn tidy_loose_edges(mesh: &mut Mesh) {
    let mut in_faces: BTreeSet<(u32, u32)> = BTreeSet::new();
    for face in &mesh.faces {
        for (a, b) in face_edges(face) {
            in_faces.insert(key(a, b));
        }
    }
    let mut seen = BTreeSet::new();
    mesh.loose_edges.retain(|[a, b]| !in_faces.contains(&key(*a, *b)) && seen.insert(key(*a, *b)));
}

/// Edges on the named faces, plus edges between vertices selected in
/// their own right. Corners inherited from faces cannot select other edges.
#[derive(Clone, Copy)]
pub struct EdgeSelection<'a> {
    pub vertices: &'a BTreeSet<u32>,
    pub faces: Option<&'a BTreeSet<u32>>,
}

impl EdgeSelection<'_> {
    pub fn pairs(self, mesh: &Mesh) -> Vec<(u32, u32)> {
        if self.faces.is_none() {
            return selected_edges(mesh, self.vertices);
        }
        self.walls(mesh).into_iter().map(|(a, b, _)| key(a, b)).collect()
    }

    /// A wall runs against its source face. Visit named faces first so a
    /// shared edge takes its direction and UVs from the requested side.
    fn walls(self, mesh: &Mesh) -> Vec<(u32, u32, Option<usize>)> {
        let mut seen = BTreeSet::new();
        let mut edges = Vec::new();
        if let Some(faces) = self.faces {
            for &f in faces {
                let Some(corners) = mesh.faces.get(f as usize) else { continue };
                for (a, b) in face_edges(corners) {
                    if a != b && seen.insert(key(a, b)) {
                        edges.push((b, a, Some(f as usize)));
                    }
                }
            }
        }
        if self.vertices.len() < 2 {
            return edges;
        }
        let mut selected = |a, b| a != b && self.vertices.contains(&a) && self.vertices.contains(&b) && seen.insert(key(a, b));
        for (face, corners) in mesh.faces.iter().enumerate() {
            for (a, b) in face_edges(corners) {
                if selected(a, b) {
                    edges.push((b, a, Some(face)));
                }
            }
        }
        for &[a, b] in &mesh.loose_edges {
            if selected(a, b) {
                edges.push((a.min(b), a.max(b), None));
            }
        }
        edges
    }
}

/// Only a wire lacks a face to supply the winding. Propagate the direction
/// from the attached walls in the first ring before orienting separate wires.
fn orient_wire_walls(mesh: &mut Mesh, first: usize, edges: &[(u32, u32, Option<usize>)]) {
    if let Some(attached) = edges.iter().position(|(_, _, source)| source.is_none()) {
        crate::ops::orient_faces_from(mesh, first, attached);
    }
}

/// Extrudes selected vertices and edges that are not part of selected faces: each edge pulls
/// out a quad, each lone vertex an edge, all moved by `offset`. Returns the new vertices.
pub fn extrude_loose(mesh: &mut Mesh, vertices: &BTreeSet<u32>, offset: Vec3) -> Result<BTreeSet<u32>> {
    if !offset.is_finite() {
        return Err(SceneError::params("the offset must be numbers"));
    }
    if vertices.is_empty() {
        return Err(SceneError::params("nothing is selected"));
    }
    // A later input must not name a vertex created by this very operation.
    if let Some(&last) = vertices.last() {
        mesh.position(last)?;
    }
    crate::ops::drop_unaligned(mesh);
    let edges = EdgeSelection { vertices, faces: None }.walls(mesh);
    let first_wall = mesh.faces.len();
    let mut copies: BTreeMap<u32, u32> = BTreeMap::new();
    for vertex in vertices {
        copies.insert(*vertex, crate::vertex_data::copy_vertex(mesh, *vertex, offset)?);
    }
    let copy = |vertex: u32| copies.get(&vertex).copied().unwrap_or(vertex);
    let mut on_edge = BTreeSet::new();
    for &(a, b, source) in &edges {
        on_edge.insert(a);
        on_edge.insert(b);
        crate::uv::append_wall(mesh, source, [a, b, copy(b), copy(a)], Vec3::ZERO);
    }
    orient_wire_walls(mesh, first_wall, &edges);
    for vertex in vertices.iter().filter(|vertex| !on_edge.contains(vertex)) {
        mesh.loose_edges.push([*vertex, copy(*vertex)]);
    }
    tidy_loose_edges(mesh);
    Ok(copies.values().copied().collect())
}

/// Extrudes each face on its own along its normal. Returns the moved faces' vertices.
pub fn extrude_individual(mesh: &mut Mesh, faces: &[u32], distance: f32) -> Result<BTreeSet<u32>> {
    // Validate the entire batch first, then preserve the caller's order and skip repeats.
    let mut remaining = crate::ops::source_faces(mesh, faces)?;
    for face in faces {
        if remaining.remove(face) {
            crate::ops::extrude_region(mesh, &[*face], distance, Vec3::ZERO)?;
        }
    }
    Ok(faces.iter().filter_map(|face| mesh.faces.get(*face as usize)).flatten().copied().collect())
}

/// A mesh's loose edges by vertex while vertices are dissolved, so a long chain needs one pass.
struct Wires {
    near: HashMap<u32, BTreeSet<u32>>,
    /// The edges of the mesh, and after them the ones that joined two neighbours.
    edges: Vec<[u32; 2]>,
}

impl Wires {
    /// Takes the mesh's loose edges; [`Wires::store`] gives back what is left of them.
    fn take(mesh: &mut Mesh) -> Self {
        let mut out = Self { near: HashMap::new(), edges: Vec::new() };
        for [a, b] in std::mem::take(&mut mesh.loose_edges) {
            out.join(a, b);
        }
        out
    }

    fn join(&mut self, a: u32, b: u32) {
        self.near.entry(a).or_default().insert(b);
        self.near.entry(b).or_default().insert(a);
        self.edges.push([a, b]);
    }

    /// Takes `vertex` out with its edges.
    fn remove(&mut self, vertex: u32) {
        for other in self.near.remove(&vertex).unwrap_or_default() {
            if let Some(near) = self.near.get_mut(&other) {
                near.remove(&vertex);
            }
        }
    }

    /// The edges still there, each once, without those a face has now.
    fn store(self, mesh: &mut Mesh) {
        mesh.loose_edges = self.edges.into_iter().filter(|[a, b]| self.near.get(a).is_some_and(|near| near.contains(b))).collect();
        tidy_loose_edges(mesh);
    }
}

// Each directed boundary edge comes from exactly one of the joined faces. Its start
// corner owns the UV, including when the two sides of a removed seam disagree.
fn boundary_uvs(mesh: &Mesh, sources: &[usize], polygon: &[u32]) -> Option<Vec<Vec2>> {
    if !mesh.has_uvs() {
        return Some(Vec::new());
    }
    let mut corners = HashMap::new();
    for &at in sources {
        if let (Some(face), Some(row)) = (mesh.faces.get(at), mesh.uvs.get(at)) {
            corners.extend(face_edges(face).zip(row.iter().copied()));
        }
    }
    face_edges(polygon).map(|edge| corners.get(&edge).copied()).collect()
}

// As in Mesh::remove_left_over_vertices, keep pre-existing isolated points. Compact
// the weights, mask and shape keys in the same order as the surviving vertices.
pub(crate) fn remove_left_over_vertices(mesh: &mut Mesh, before: &[bool]) {
    let mut keep = mesh.used_vertices();
    for (used, was_used) in keep.iter_mut().zip(before) {
        *used |= !was_used;
    }
    crate::ops::keep_vertices(mesh, &keep);
}

/// Dissolve a vertex between exactly two edges, joining its neighbours. `cornered`: it may be
/// a face's corner.
fn dissolve_pair(mesh: &mut Mesh, wires: &mut Wires, vertex: u32, cornered: bool) -> bool {
    let mut near = BTreeSet::new();
    if cornered {
        for (a, b) in mesh.faces.iter().filter(|face| face.contains(&vertex)).flat_map(|face| face_edges(face)) {
            if a == vertex {
                near.insert(b);
            } else if b == vertex {
                near.insert(a);
            }
        }
    }
    let wired = wires.near.get(&vertex).map_or(0, BTreeSet::len);
    near.extend(wires.near.get(&vertex).into_iter().flatten());
    if near.len() != 2 {
        return false;
    }
    let (Some(&a), Some(&b)) = (near.first(), near.last()) else { return false };
    wires.remove(vertex);
    if wired == 2 {
        // Joined whatever the faces look like now: a face that has this edge can still lose it
        // to another vertex, and one can get it later. `Wires::store` settles that at the end.
        wires.join(a, b);
    }
    let mut joined = wired == 2;
    if cornered {
        for (at, face) in mesh.faces.iter_mut().enumerate() {
            if let Some(i) = face.iter().position(|&corner| corner == vertex) {
                face.remove(i);
                joined |= face.len() >= 3;
                if let Some(row) = mesh.uvs.get_mut(at) {
                    row.remove(i);
                }
            }
        }
        if mesh.faces.iter().any(|face| face.len() < 3) {
            let keep: Vec<_> = mesh.faces.iter().map(|face| face.len() >= 3).collect();
            crate::ops::keep_faces(mesh, &keep);
        }
    }
    // Losing a triangle alone must not mark the edge across from the removed corner.
    if joined
        && crate::seams::is_seam(mesh, a, vertex)
        && crate::seams::is_seam(mesh, vertex, b)
        && let Err(at) = mesh.seams.binary_search(&[a, b])
    {
        mesh.seams.insert(at, [a, b]);
    }
    true
}

/// Merges the faces round each vertex into one face without it (a vertex between two edges
/// just leaves the faces it was in). Vertices on an open outline are left alone.
pub fn dissolve_vertices(mesh: &mut Mesh, vertices: &BTreeSet<u32>) -> Result<()> {
    for vertex in vertices {
        if *vertex as usize >= mesh.positions.len() {
            return Err(SceneError::not_found(format!("vertex {vertex}")));
        }
    }
    crate::ops::drop_unaligned(mesh);
    // A point that was loose stays unless it is one of these.
    let mut before = mesh.used_vertices();
    let mut cornered = vec![false; mesh.positions.len()];
    for corner in mesh.faces.iter().flatten() {
        if let Some(flag) = cornered.get_mut(*corner as usize) {
            *flag = true;
        }
    }
    let mut wires = Wires::take(mesh);
    for vertex in vertices {
        if let Some(flag) = before.get_mut(*vertex as usize) {
            *flag = true;
        }
        let cornered = cornered.get(*vertex as usize).copied().unwrap_or(false);
        if dissolve_pair(mesh, &mut wires, *vertex, cornered) || !cornered {
            continue;
        }
        let around: Vec<usize> = mesh.faces.iter().enumerate().filter(|(_, face)| face.contains(vertex)).map(|(at, _)| at).collect();
        // Each face as its corners after the vertex: [x1, ..., xn].
        let mut fans: Vec<Vec<u32>> = Vec::new();
        for at in &around {
            let Some(face) = mesh.faces.get(*at) else { continue };
            let Some(start) = face.iter().position(|corner| corner == vertex) else { continue };
            let count = face.len();
            fans.push((1..count).filter_map(|step| face.get((start + step) % count).copied()).collect());
        }
        let Some(first) = fans.first().cloned() else { continue };
        let Some(&opening) = first.first() else { continue };
        let mut polygon = first;
        let mut used = vec![false; fans.len()];
        if let Some(flag) = used.first_mut() {
            *flag = true;
        }
        let mut closed = false;
        for _ in 0..fans.len() {
            let Some(&last) = polygon.last() else { break };
            if fans.len() > 1 && last == opening && used.iter().all(|flag| *flag) {
                closed = true;
                break;
            }
            let Some(next) =
                fans.iter().enumerate().find(|(at, fan)| !used.get(*at).copied().unwrap_or(true) && fan.first() == Some(&last)).map(|(at, _)| at)
            else {
                break;
            };
            if let Some(flag) = used.get_mut(next) {
                *flag = true;
            }
            if let Some(fan) = fans.get(next) {
                polygon.extend(fan.iter().skip(1));
            }
        }
        if !closed && polygon.last() == Some(&opening) && used.iter().all(|flag| *flag) {
            closed = true;
        }
        if !closed {
            continue;
        }
        polygon.pop();
        let distinct: BTreeSet<u32> = polygon.iter().copied().collect();
        if polygon.len() < 3 || distinct.len() != polygon.len() {
            continue;
        }
        // A closed fan becomes the last face. Keep the first incident face's paint.
        let Some(&first) = around.first() else { continue };
        if mesh.has_uvs() {
            let Some(row) = boundary_uvs(mesh, &around, &polygon) else { continue };
            mesh.uvs.push(row);
        }
        if let Some(&set) = mesh.face_sets.get(first) {
            mesh.face_sets.push(set);
        }
        if let Some(&hidden) = mesh.hidden.get(first) {
            mesh.hidden.push(hidden);
        }
        mesh.faces.push(polygon);
        let mut keep = vec![true; mesh.faces.len()];
        for at in around {
            if let Some(flag) = keep.get_mut(at) {
                *flag = false;
            }
        }
        crate::ops::keep_faces(mesh, &keep);
    }
    wires.store(mesh);
    remove_left_over_vertices(mesh, &before);
    Ok(())
}

/// Merges the two faces on each edge into one, then takes out vertices left between only two
/// edges.
pub fn dissolve_edges(mesh: &mut Mesh, edges: &[(u32, u32)]) -> Result<()> {
    crate::ops::drop_unaligned(mesh);
    let before = mesh.used_vertices();
    let mut ends = BTreeSet::new();
    for (a, b) in edges {
        let faces: Vec<usize> =
            mesh.faces.iter().enumerate().filter(|(_, face)| face_edges(face).any(|(x, y)| key(x, y) == key(*a, *b))).map(|(at, _)| at).collect();
        let [first, second] = faces.as_slice() else { continue };
        let (Some(one), Some(two)) = (mesh.faces.get(*first).cloned(), mesh.faces.get(*second).cloned()) else { continue };
        // `one` runs a→b; start it at b (it ends at a), and `two` at a (it ends at b).
        let (a, b) = if face_edges(&one).any(|edge| edge == (*a, *b)) { (*a, *b) } else { (*b, *a) };
        let rotate = |face: &[u32], start: u32| -> Option<Vec<u32>> {
            let at = face.iter().position(|corner| *corner == start)?;
            Some(face.iter().cycle().skip(at).take(face.len()).copied().collect())
        };
        let (Some(from_b), Some(from_a)) = (rotate(&one, b), rotate(&two, a)) else { continue };
        let mut merged = from_b;
        merged.extend(from_a.iter().skip(1).take(from_a.len().saturating_sub(2)));
        let distinct: BTreeSet<u32> = merged.iter().copied().collect();
        if distinct.len() != merged.len() {
            continue;
        }
        let Some(row) = boundary_uvs(mesh, &faces, &merged) else { continue };
        if let Some(slot) = mesh.uvs.get_mut(*first) {
            *slot = row;
            mesh.uvs.remove(*second);
        }
        if !mesh.face_sets.is_empty() {
            mesh.face_sets.remove(*second);
        }
        if !mesh.hidden.is_empty() {
            mesh.hidden.remove(*second);
        }
        if let Some(slot) = mesh.faces.get_mut(*first) {
            *slot = merged;
        }
        mesh.faces.remove(*second);
        ends.insert(a);
        ends.insert(b);
    }
    let mut wires = Wires::take(mesh);
    for vertex in ends {
        dissolve_pair(mesh, &mut wires, vertex, true);
    }
    wires.store(mesh);
    remove_left_over_vertices(mesh, &before);
    Ok(())
}

/// Merges each connected group of faces whose outline is one loop into a single face. Returns
/// the indices of the merged faces.
pub fn dissolve_faces(mesh: &mut Mesh, faces: &[u32]) -> Result<Vec<u32>> {
    let selected: BTreeSet<usize> = faces.iter().map(|face| *face as usize).collect();
    if let Some(bad) = selected.iter().find(|face| **face >= mesh.faces.len()) {
        return Err(SceneError::not_found(format!("face {bad}")));
    }
    let before = mesh.used_vertices();
    crate::ops::drop_unaligned(mesh);
    // Group by shared edges.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut left: BTreeSet<usize> = selected;
    while let Some(&start) = left.iter().next() {
        left.remove(&start);
        let mut group = vec![start];
        let mut cursor = 0;
        while let Some(&current) = group.get(cursor) {
            cursor += 1;
            let edges: BTreeSet<(u32, u32)> =
                mesh.faces.get(current).map(|face| face_edges(face).map(|(a, b)| key(a, b)).collect()).unwrap_or_default();
            let near: Vec<usize> = left
                .iter()
                .copied()
                .filter(|other| mesh.faces.get(*other).is_some_and(|face| face_edges(face).any(|(a, b)| edges.contains(&key(a, b)))))
                .collect();
            for other in near {
                left.remove(&other);
                group.push(other);
            }
        }
        groups.push(group);
    }
    let mut replaced = BTreeSet::new();
    let mut keep = vec![true; mesh.faces.len()];
    for group in groups {
        if group.len() < 2 {
            continue;
        }
        let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
        for face in group.iter().filter_map(|at| mesh.faces.get(*at)) {
            for (a, b) in face_edges(face) {
                *uses.entry(key(a, b)).or_default() += 1;
            }
        }
        let mut next: HashMap<u32, u32> = HashMap::new();
        let mut ok = true;
        for face in group.iter().filter_map(|at| mesh.faces.get(*at)) {
            for (a, b) in face_edges(face) {
                if uses.get(&key(a, b)) == Some(&1) && next.insert(a, b).is_some() {
                    ok = false;
                }
            }
        }
        let Some(&start) = next.keys().min() else { continue };
        let mut polygon = vec![start];
        let mut current = start;
        while ok {
            let Some(&following) = next.get(&current) else {
                ok = false;
                break;
            };
            if following == start {
                break;
            }
            polygon.push(following);
            current = following;
            if polygon.len() > next.len() {
                ok = false;
            }
        }
        if !ok || polygon.len() != next.len() || polygon.len() < 3 {
            continue;
        }
        let Some((&first, rest)) = group.split_first() else { continue };
        let Some(row) = boundary_uvs(mesh, &group, &polygon) else { continue };
        if let Some(slot) = mesh.uvs.get_mut(first) {
            *slot = row;
        }
        if let Some(slot) = mesh.faces.get_mut(first) {
            *slot = polygon;
        }
        replaced.insert(first);
        for &at in rest {
            if let Some(flag) = keep.get_mut(at) {
                *flag = false;
            }
        }
    }
    let out = keep
        .iter()
        .enumerate()
        .filter(|(_, kept)| **kept)
        .enumerate()
        .filter_map(|(to, (from, _))| replaced.contains(&from).then_some(index(to)))
        .collect();
    crate::ops::keep_faces(mesh, &keep);
    remove_left_over_vertices(mesh, &before);
    Ok(out)
}

/// The selected edges' vertices as ordered chains (paths or loops), one per connected piece.
fn chains(edges: &[(u32, u32, Option<usize>)]) -> Vec<(Vec<u32>, bool)> {
    let mut near: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (a, b, _) in edges {
        near.entry(*a).or_default().push(*b);
        near.entry(*b).or_default().push(*a);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    // Paths start at their ends; loops anywhere.
    let starts: Vec<u32> = near.iter().filter(|(_, list)| list.len() == 1).map(|(vertex, _)| *vertex).chain(near.keys().copied()).collect();
    for start in starts {
        if seen.contains(&start) {
            continue;
        }
        let mut chain = vec![start];
        seen.insert(start);
        let mut current = start;
        while let Some(next) = near.get(&current).and_then(|list| list.iter().find(|other| !seen.contains(other)).copied()) {
            seen.insert(next);
            chain.push(next);
            current = next;
        }
        let closed = chain.len() > 2 && near.get(&current).is_some_and(|list| list.contains(&start));
        out.push((chain, closed));
    }
    out
}

// A bridge takes corners from its two rails; a cap takes them from the cut boundary.
// Distinct islands can have the same positions, so only use faces incident to those edges.
fn boundary_face(mesh: &mut Mesh, vertices: Vec<u32>, sources: &[Option<usize>]) {
    if mesh.has_uvs() {
        let uvs = vertices
            .iter()
            .zip(sources)
            .map(|(v, source)| {
                source
                    .and_then(|face| {
                        let slot = mesh.faces.get(face)?.iter().position(|id| id == v)?;
                        Some(mesh.corner_uv(face, slot))
                    })
                    .unwrap_or(Vec2::ZERO)
            })
            .collect();
        mesh.uvs.push(uvs);
    }
    let source = sources.iter().flatten().next().copied();
    if !mesh.face_sets.is_empty() {
        mesh.face_sets.push(source.and_then(|i| mesh.face_sets.get(i)).copied().unwrap_or(0));
    }
    if !mesh.hidden.is_empty() {
        mesh.hidden.push(source.and_then(|i| mesh.hidden.get(i)).copied().unwrap_or(false));
    }
    mesh.faces.push(vertices);
}

/// Joins two selected edge loops (or paths) of the same length with a strip of quads. Returns
/// the new faces.
pub fn bridge(mesh: &mut Mesh, vertices: &BTreeSet<u32>) -> Result<Vec<u32>> {
    bridge_selected(mesh, EdgeSelection { vertices, faces: None })
}

/// Bridge only the requested rails, retaining the incident face at each edge.
pub fn bridge_selected(mesh: &mut Mesh, selection: EdgeSelection<'_>) -> Result<Vec<u32>> {
    let edges = selection.walls(mesh);
    let pieces = chains(&edges);
    let [(first, closed_a), (second, closed_b)] = pieces.as_slice() else {
        return Err(SceneError::params("select two edge loops to bridge"));
    };
    if first.len() != second.len() || closed_a != closed_b || first.len() < 2 {
        return Err(SceneError::params("the loops must have the same number of vertices"));
    }
    let closed = *closed_a;
    let count = first.len();
    let point = |vertex: u32| mesh.positions.get(vertex as usize).copied().unwrap_or(Vec3::ZERO);
    // Line the second loop up with the first: the turn and direction with the shortest rungs.
    let mut best: Option<(f32, Vec<u32>)> = None;
    let shifts = if closed { count } else { 1 };
    for reversed in [false, true] {
        for shift in 0..shifts {
            let candidate: Vec<u32> = (0..count)
                .filter_map(|slot| {
                    let at = match (closed, reversed) {
                        (true, false) => (shift + slot) % count,
                        (true, true) => (count + shift - slot) % count,
                        (false, false) => slot,
                        (false, true) => count - 1 - slot,
                    };
                    second.get(at).copied()
                })
                .collect();
            let cost: f32 = first.iter().zip(&candidate).map(|(a, b)| point(*a).distance(point(*b))).sum();
            if best.as_ref().is_none_or(|(known, _)| cost < *known) {
                best = Some((cost, candidate));
            }
        }
    }
    let Some((_, second)) = best else { return Err(SceneError::params("the loops cannot be lined up")) };
    crate::ops::drop_unaligned(mesh);
    let mut made = Vec::new();
    let sources: HashMap<_, _> = edges.into_iter().filter_map(|(a, b, f)| Some((key(a, b), (f?, b)))).collect();
    let source = |a, b| sources.get(&key(a, b)).map(|&(face, start)| (face, start == a));
    let rungs = if closed { count } else { count - 1 };
    for slot in 0..rungs {
        let next = (slot + 1) % count;
        let (Some(&a0), Some(&a1), Some(&b0), Some(&b1)) = (first.get(slot), first.get(next), second.get(slot), second.get(next)) else { continue };
        let a = source(a0, a1);
        let b = source(b1, b0);
        let mut quad = vec![a0, a1, b1, b0];
        let mut sources = [a.map(|edge| edge.0), a.map(|edge| edge.0), b.map(|edge| edge.0), b.map(|edge| edge.0)];
        if matches!(a, Some((_, true))) || matches!(b, Some((_, true))) {
            quad.reverse();
            sources.reverse();
        }
        made.push(index(mesh.faces.len()));
        boundary_face(mesh, quad, &sources);
    }
    tidy_loose_edges(mesh);
    Ok(made)
}

// Clipping a concave face can leave several disjoint outlines. Connecting the
// crossings in face order would bridge the gaps between them. Keep the source
// boundary off the plane, then join its ends in order along the cut instead.
fn clipped_rings(mesh: &Mesh, face: &[u32], on_plane: impl Fn(u32) -> bool) -> Option<Vec<Vec<u32>>> {
    let crossings = face.iter().copied().filter(|&v| on_plane(v));
    crossings.clone().nth(2)?;
    let mut line: Vec<_> = crossings.map(|v| Some((v, mesh.position(v).ok()?.as_dvec3()))).collect::<Option<_>>()?;
    let mut rim = HashMap::new();
    let mut incoming = BTreeSet::new();
    for (a, b) in face_edges(face) {
        if !on_plane(a) || !on_plane(b) {
            rim.insert(a, b);
            incoming.insert(b);
        }
    }
    // The intersections lie on a line. Sort along its widest coordinate, even
    // when the panel is almost parallel to one of the coordinate axes.
    let mut low = line.first()?.1;
    let mut high = low;
    for &(_, p) in &line {
        low = low.min(p);
        high = high.max(p);
    }
    let span = high - low;
    let axis = if span.x >= span.y && span.x >= span.z {
        glam::DVec3::X
    } else if span.y >= span.z {
        glam::DVec3::Y
    } else {
        glam::DVec3::Z
    };
    line.sort_by(|a, b| a.1.dot(axis).total_cmp(&b.1.dot(axis)));

    // A single incident rim edge starts or ends an interval. A corner with
    // two such edges just touches the cut. Keep it in both adjoining rings.
    let mut cut = HashMap::new();
    let mut forward = None;
    for (&(a, _), &(b, _)) in line.iter().zip(line.iter().skip(1)) {
        let enters = incoming.contains(&a);
        if enters != rim.contains_key(&a) {
            forward = if forward.is_none() { Some(enters) } else { None };
        }
        if let Some(direction) = forward {
            let (from, to) = if direction { (a, b) } else { (b, a) };
            cut.insert(from, to);
        }
    }
    let mut rings = Vec::new();
    for &start in face {
        if on_plane(start) || !rim.contains_key(&start) {
            continue;
        }
        let mut ring = vec![start];
        let mut v = rim.remove(&start)?;
        while v != start {
            ring.push(v);
            // At a shared tip, turn from the rim onto the cut or vice versa.
            while let Some(next) = cut.remove(&v) {
                v = next;
                ring.push(v);
                if rim.contains_key(&v) {
                    break;
                }
            }
            v = rim.remove(&v)?;
        }
        if ring.len() < 3 {
            return None;
        }
        rings.push(ring);
    }
    (rim.is_empty() && cut.is_empty() && !rings.is_empty()).then_some(rings)
}

// A point on an oblique plane may round off it when stored. Project the half steps
// toward the plane, so a second pass recognises that point without swallowing its
// neighbours. The steps on either side of a power of two can differ.
fn plane_distance(p: Vec3, point: glam::DVec3, normal: glam::DVec3) -> f64 {
    let d = (p.as_dvec3() - point).dot(normal);
    let half_step = |x: f32, n: f64| {
        let toward = if d * n > 0.0 { x.next_down() } else { x.next_up() };
        let step = if toward.is_finite() { (x - toward).abs() } else { x.abs() - x.abs().next_down() };
        f64::from(step) * n.abs() * 0.5
    };
    let rounding = half_step(p.x, normal.x) + half_step(p.y, normal.y) + half_step(p.z, normal.z);
    if d.abs() <= rounding { 0.0 } else { d }
}

type CapEdges = BTreeMap<u32, Vec<(u32, usize)>>;

// The directed area of the reachable boundary gives its winding even when
// the source shell is inside out. Measure relative to the cut to keep the
// sign stable far from the origin. The walk consumes every edge we visit.
fn cap_axis(mesh: &Mesh, next: &CapEdges, start: u32, normal: glam::DVec3) -> Result<glam::DVec3> {
    let origin = mesh.position(start)?.as_dvec3();
    let mut seen = BTreeSet::new();
    let mut stack = vec![start];
    let mut area = 0.;
    while let Some(v) = stack.pop() {
        if !seen.insert(v) {
            continue;
        }
        let from = mesh.position(v)?.as_dvec3() - origin;
        for &(to, _) in next.get(&v).into_iter().flatten() {
            area += from.cross(mesh.position(to)?.as_dvec3() - origin).dot(normal);
            stack.push(to);
        }
    }
    Ok(if area < 0. { -normal } else { normal })
}

// Where two outlines meet more than once, taking an arbitrary exit can cap
// the entire outline and add a reversed face across the gap. Take the next
// ray clockwise from the ray back to the preceding corner instead.
fn cap_exit(mesh: &Mesh, edges: &[(u32, usize)], v: u32, previous: u32, axis: glam::DVec3) -> Result<usize> {
    let origin = mesh.position(v)?.as_dvec3();
    let incoming = origin - mesh.position(previous)?.as_dvec3();
    let incoming = incoming - axis * incoming.dot(axis);
    let mut best = (0, f64::NEG_INFINITY);
    for (i, &(to, _)) in edges.iter().enumerate() {
        let out = mesh.position(to)?.as_dvec3() - origin;
        let turn = incoming.cross(out).dot(axis).atan2(incoming.dot(out));
        if turn > best.1 {
            best = (i, turn);
        }
    }
    Ok(best.0)
}

// Pair each vertex with the face on its outgoing boundary edge. A return
// to a vertex closes just the part of the path starting there. Backtrack
// from an open end so other branches can still close.
fn cap_rings(mesh: &Mesh, mut next: CapEdges, normal: Option<glam::DVec3>) -> Result<Vec<Vec<(u32, usize)>>> {
    let mut rings = Vec::new();
    let mut path = Vec::new();
    let mut at = HashMap::new();
    while let Some(&start) = next.keys().next() {
        let axis = normal.map(|n| cap_axis(mesh, &next, start, n)).transpose()?;
        let mut v = start;
        loop {
            let Some(edges) = next.get_mut(&v).filter(|edges| !edges.is_empty()) else {
                next.remove(&v);
                let Some((from, _)) = path.pop() else { break };
                at.remove(&from);
                v = from;
                continue;
            };
            let i = match (axis, path.last()) {
                (Some(axis), Some(&(prev, _))) if edges.len() > 1 => cap_exit(mesh, edges, v, prev, axis)?,
                _ => edges.len() - 1,
            };
            let (following, source) = edges.swap_remove(i);
            at.insert(v, path.len());
            path.push((v, source));
            v = following;
            if let Some(&i) = at.get(&v) {
                let ring = path.split_off(i);
                for &(vertex, _) in &ring {
                    at.remove(&vertex);
                }
                if ring.len() >= 3 {
                    rings.push(ring);
                }
            }
        }
    }
    Ok(rings)
}

/// Cuts the mesh with a plane, optionally deleting what lies behind it (`clear_inner`) or in
/// front (`clear_outer`) and filling the cut. Returns the vertices on the cut.
pub fn bisect(mesh: &mut Mesh, point: Vec3, normal: Vec3, clear_inner: bool, clear_outer: bool, fill: bool) -> Result<BTreeSet<u32>> {
    let normal = normal.as_dvec3().normalize_or_zero();
    if !point.is_finite() || normal == glam::DVec3::ZERO {
        return Err(SceneError::params("the plane needs a point and a normal"));
    }
    // Validate before moving face data out. An appended intersection must never
    // make a missing endpoint valid.
    for &v in mesh.faces.iter().flatten().chain(mesh.loose_edges.iter().flatten()) {
        mesh.position(v)?;
    }
    crate::ops::drop_unaligned(mesh);
    let was_used = mesh.used_vertices();
    let epsilon = f64::from(EPSILON);
    // Only the original vertices need classification. Every appended vertex is on the
    // plane, even when the nearest storable position is more than epsilon away.
    let distances: Vec<_> = mesh.positions.iter().map(|&p| plane_distance(p, point.as_dvec3(), normal)).collect();
    let distance = |v: u32| distances.get(v as usize).copied().unwrap_or(0.0);
    #[derive(Clone, Copy)]
    struct Hit {
        vertex: u32,
        from: u32,
        t: f32,
    }
    let mut cuts = HashMap::new();
    let mut intersection = |mesh: &mut Mesh, a: u32, b: u32| -> Result<Option<Hit>> {
        let (da, db) = (distance(a), distance(b));
        if !((da > epsilon && db < -epsilon) || (da < -epsilon && db > epsilon)) {
            return Ok(None);
        }
        let hit = match cuts.entry(key(a, b)) {
            std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                // Measure from the nearer end. Going the other way can round the fraction
                // to one and copy an endpoint's weights and UVs onto the cut.
                let (from, to) = if da.abs() < db.abs() || (da.abs() == db.abs() && a < b) { (a, b) } else { (b, a) };
                let t = distance(from) / (distance(from) - distance(to));
                let p = mesh.position(from)?.as_dvec3().lerp(mesh.position(to)?.as_dvec3(), t);
                let t = t as f32;
                let vertex = crate::ops::add_cut_vertex(mesh, from, to, t, p.as_vec3());
                *entry.insert(Hit { vertex, from, t })
            }
        };
        Ok(Some(hit))
    };
    let old_uvs = std::mem::take(&mut mesh.uvs);
    let sets = std::mem::take(&mut mesh.face_sets);
    let hidden = std::mem::take(&mut mesh.hidden);
    let emit = |mesh: &mut Mesh, source: usize, polygon: Vec<u32>, uvs: Vec<Vec2>| {
        mesh.faces.push(polygon);
        if !old_uvs.is_empty() {
            mesh.uvs.push(uvs);
        }
        mesh.face_sets.extend(sets.get(source));
        mesh.hidden.extend(hidden.get(source));
    };
    for (source, face) in std::mem::take(&mut mesh.faces).into_iter().enumerate() {
        let above = face.iter().any(|&v| distance(v) > epsilon);
        let below = face.iter().any(|&v| distance(v) < -epsilon);
        let row = old_uvs.get(source);
        if !(above && below) {
            emit(mesh, source, face, row.cloned().unwrap_or_default());
            continue;
        }
        let (mut front, mut back) = (Vec::new(), Vec::new());
        let (mut front_uv, mut back_uv) = (Vec::new(), Vec::new());
        for (slot, (a, b)) in face_edges(&face).enumerate() {
            let next = (slot + 1) % face.len();
            let da = distance(a);
            let uv = row.and_then(|row| row.get(slot));
            if da >= -epsilon {
                front.push(a);
                front_uv.extend(uv);
            }
            if da <= epsilon {
                back.push(a);
                back_uv.extend(uv);
            }
            if let Some(Hit { vertex: made, from, t }) = intersection(mesh, a, b)? {
                front.push(made);
                back.push(made);
                if let (Some(&u), Some(&v)) = (uv, row.and_then(|row| row.get(next))) {
                    let tex = if a == from { u.lerp(v, t) } else { v.lerp(u, t) };
                    front_uv.push(tex);
                    back_uv.push(tex);
                }
            }
        }
        for (piece, uvs) in [(front, front_uv), (back, back_uv)] {
            if let Some(rings) = clipped_rings(mesh, &piece, |v| distance(v).abs() <= epsilon) {
                let corners: HashMap<_, _> = piece.into_iter().zip(uvs).collect();
                for ring in rings {
                    let row = ring.iter().filter_map(|v| corners.get(v).copied()).collect();
                    emit(mesh, source, ring, row);
                }
            } else if piece.len() >= 3 {
                emit(mesh, source, piece, uvs);
            }
        }
    }
    for [a, b] in std::mem::take(&mut mesh.loose_edges) {
        if let Some(Hit { vertex: made, .. }) = intersection(mesh, a, b)? {
            mesh.loose_edges.extend([[a, made], [made, b]]);
        } else {
            mesh.loose_edges.push([a, b]);
        }
    }
    for [a, b] in std::mem::take(&mut mesh.seams) {
        if let Some(&Hit { vertex: mid, .. }) = cuts.get(&key(a, b)) {
            mesh.seams.extend([[a, mid], [b, mid]]);
        } else {
            mesh.seams.push([a, b]);
        }
    }
    let gone = |vertices: &[u32]| -> bool {
        let values: Vec<f64> = vertices.iter().map(|vertex| distance(*vertex)).collect();
        (clear_inner && values.iter().all(|d| *d <= epsilon) && values.iter().any(|d| *d < -epsilon))
            || (clear_outer && values.iter().all(|d| *d >= -epsilon) && values.iter().any(|d| *d > epsilon))
    };
    let keep: Vec<_> = mesh.faces.iter().map(|face| !gone(face)).collect();
    // Only a discarded face can expose an edge to cap. An unrelated open panel
    // in the plane keeps its boundary, even if another component is cut.
    let mut exposed = HashMap::new();
    if fill && (clear_inner || clear_outer) {
        for (face, &kept) in mesh.faces.iter().zip(&keep) {
            if !kept {
                for (a, b) in face_edges(face) {
                    if distance(a).abs() <= epsilon && distance(b).abs() <= epsilon {
                        exposed.insert(key(a, b), 0usize);
                    }
                }
            }
        }
    }
    crate::ops::keep_faces(mesh, &keep);
    let loose_now = std::mem::take(&mut mesh.loose_edges);
    mesh.loose_edges = loose_now.into_iter().filter(|edge| !gone(edge)).collect();
    if !exposed.is_empty() {
        // The open outline on the plane, run backwards, closes the cut.
        for face in &mesh.faces {
            for (a, b) in face_edges(face) {
                if let Some(uses) = exposed.get_mut(&key(a, b)) {
                    *uses += 1;
                }
            }
        }
        let mut next = CapEdges::new();
        for (i, face) in mesh.faces.iter().enumerate() {
            for (a, b) in face_edges(face) {
                if exposed.get(&key(a, b)) == Some(&1) {
                    next.entry(b).or_default().push((a, i));
                }
            }
        }
        // Only outlines meeting at multiple vertices can enclose a gap.
        // Discard open paths before measuring winding. A dangling strip
        // can otherwise reverse the sign of the area of a small opening.
        let shared = next.values().filter(|edges| edges.len() > 1).count();
        let mut rings = cap_rings(mesh, next, None)?;
        if shared > 1 && rings.len() > 1 {
            let mut closed = CapEdges::new();
            for ring in rings {
                for (&(v, source), &(to, _)) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    closed.entry(v).or_default().push((to, source));
                }
            }
            rings = cap_rings(mesh, closed, Some(normal))?;
        }
        for ring in rings {
            let (vertices, sources): (Vec<_>, Vec<_>) = ring.into_iter().map(|(v, face)| (v, Some(face))).unzip();
            boundary_face(mesh, vertices, &sources);
        }
    }
    let mut keep_marks = mesh.used_vertices();
    // A point that was already isolated belongs to the mesh in its own right.
    // Only clearing its side can remove it. Drop orphans of discarded faces as before.
    for ((keep, used), &d) in keep_marks.iter_mut().zip(was_used).zip(&distances) {
        if !used {
            *keep = !(clear_inner && d < -epsilon || clear_outer && d > epsilon);
        }
    }
    crate::ops::keep_vertices(mesh, &keep_marks);
    tidy_loose_edges(mesh);
    // The cut, numbered as the vertices are after unused ones went.
    let mut out = BTreeSet::new();
    let mut next_index = 0u32;
    for (at, used) in keep_marks.iter().enumerate() {
        if *used {
            if distance(index(at)).abs() <= epsilon {
                out.insert(next_index);
            }
            next_index += 1;
        }
    }
    Ok(out)
}

/// Makes the mesh symmetric across a local axis plane through the origin: the side the
/// direction comes from replaces the other side, joined on the plane.
pub fn symmetrize(mesh: &mut Mesh, axis: usize, positive_to_negative: bool) -> Result<()> {
    let mut normal = Vec3::ZERO;
    match axis {
        0 => normal.x = 1.0,
        1 => normal.y = 1.0,
        2 => normal.z = 1.0,
        _ => return Err(SceneError::params("the axis must be x, y, or z")),
    }
    let normal = if positive_to_negative { normal } else { -normal };
    let on_plane = bisect(mesh, Vec3::ZERO, normal, true, false, false)?;
    let flip = Vec3::ONE - normal.abs() * 2.0;
    let mut copy = mesh.clone();
    copy.transform(glam::Mat4::from_scale(flip));
    // A face in the mirror plane would weld back onto itself with reversed winding.
    // Filter only the copy so distinct panels sharing the plane keep their own data.
    if !on_plane.is_empty() {
        let mirror: Vec<_> = copy.faces.iter().map(|face| face.iter().any(|v| !on_plane.contains(v))).collect();
        crate::ops::keep_faces(&mut copy, &mirror);
    }
    let original = mesh.vertex_count();
    let offset = mesh.append(&copy);
    let mut remap: Vec<u32> = (0..mesh.vertex_count()).collect();
    for vertex in 0..original {
        if on_plane.contains(&vertex)
            && let Some(slot) = remap.get_mut((vertex + offset) as usize)
        {
            *slot = vertex;
        }
    }
    mesh.reindex(&remap);
    // Only the reflected points welded onto the plane are redundant. Both
    // halves can also contain points that have no incident edge or face.
    let keep: Vec<_> = remap.iter().enumerate().map(|(i, &to)| index(i) == to).collect();
    crate::ops::keep_vertices(mesh, &keep);
    tidy_loose_edges(mesh);
    Ok(())
}

/// Sweeps the selected edges (and lone vertices) round an axis through `center` in `steps`
/// steps, making faces (and edges); a whole turn joins the end to the start. Turns clockwise
/// looking down the axis. Returns the last ring.
pub fn spin(mesh: &mut Mesh, vertices: &BTreeSet<u32>, steps: u32, angle: f32, axis: Vec3, center: Vec3) -> Result<BTreeSet<u32>> {
    spin_selected(mesh, EdgeSelection { vertices, faces: None }, steps, angle, axis, center)
}

/// Spin the union of the selected points while making walls only on selected edges.
pub fn spin_selected(mesh: &mut Mesh, selection: EdgeSelection<'_>, steps: u32, angle: f32, axis: Vec3, center: Vec3) -> Result<BTreeSet<u32>> {
    let mut corners;
    let vertices = if let Some(faces) = selection.faces {
        corners = crate::ops::face_vertices(mesh, faces);
        corners.extend(selection.vertices);
        &corners
    } else {
        selection.vertices
    };
    if !(1..=1024).contains(&steps) {
        return Err(SceneError::params("steps must be between 1 and 1024"));
    }
    let axis = axis.normalize_or_zero();
    if axis == Vec3::ZERO || !angle.is_finite() || !center.is_finite() {
        return Err(SceneError::params("spin needs an axis, an angle, and a centre"));
    }
    if vertices.is_empty() {
        return Err(SceneError::params("nothing is selected"));
    }
    if (vertices.len() as u64).saturating_mul(u64::from(steps)) > 2_000_000 {
        return Err(SceneError::params("the spin would make too many vertices"));
    }
    let whole = (angle.abs() - std::f32::consts::TAU).abs() < 1e-4;
    if whole && steps == 1 {
        return Err(SceneError::params("a closed sweep needs at least two steps"));
    }
    // Check against the input, before the first ring could make a missing index valid.
    if let Some(&last) = vertices.last() {
        mesh.position(last)?;
    }
    crate::ops::drop_unaligned(mesh);
    let edges = selection.walls(mesh);
    let first_wall = mesh.faces.len();
    let order: Vec<u32> = vertices.iter().copied().collect();
    let mut rings: Vec<BTreeMap<u32, u32>> = vec![order.iter().map(|vertex| (*vertex, *vertex)).collect()];
    let made_steps = if whole { steps - 1 } else { steps };
    for step in 1..=made_steps {
        let turn = Mat3::from_axis_angle(axis, -angle * step as f32 / steps as f32);
        let mut ring = BTreeMap::new();
        for vertex in &order {
            let point = mesh.position(*vertex)?;
            ring.insert(*vertex, mesh.vertex_count());
            mesh.positions.push(center + turn * (point - center));
            crate::vertex_data::copy_attributes(mesh, *vertex);
            // Shape offsets turn with the ring, but never translate with its centre.
            for key in &mut mesh.shape_keys {
                if let Some(offset) = key.offsets.last_mut() {
                    *offset = turn * *offset;
                }
            }
        }
        rings.push(ring);
    }
    if whole {
        rings.push(rings.first().cloned().unwrap_or_default());
    }
    let on_edge: BTreeSet<u32> = edges.iter().flat_map(|(a, b, _)| [*a, *b]).collect();
    for pair in rings.windows(2) {
        let [from, to] = pair else { continue };
        let at = |ring: &BTreeMap<u32, u32>, vertex: u32| ring.get(&vertex).copied().unwrap_or(vertex);
        for &(a, b, source) in &edges {
            let wall = [at(from, a), at(from, b), at(to, b), at(to, a)];
            crate::uv::append_wall(mesh, source, wall, Vec3::ZERO);
        }
        for vertex in order.iter().filter(|vertex| !on_edge.contains(vertex)) {
            mesh.loose_edges.push([at(from, *vertex), at(to, *vertex)]);
        }
    }
    orient_wire_walls(mesh, first_wall, &edges);
    tidy_loose_edges(mesh);
    Ok(rings.last().map(|ring| ring.values().copied().collect()).unwrap_or_default())
}

/// Cuts each selected vertex off with a face through points `width` along its edges. Vertices
/// on an open outline are left alone. Returns the new faces.
pub fn bevel_vertices(original: &mut Mesh, vertices: &BTreeSet<u32>, width: f32) -> Result<Vec<u32>> {
    if !(width.is_finite() && width > 0.0) {
        return Err(SceneError::params("width must be a positive number"));
    }
    let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
    for face in &original.faces {
        for (a, b) in face_edges(face) {
            *uses.entry(key(a, b)).or_default() += 1;
        }
    }
    // Only vertices whose every edge has a face on each side.
    let chosen: BTreeSet<u32> = vertices
        .iter()
        .copied()
        .filter(|vertex| {
            let edges: Vec<usize> = uses.iter().filter(|((a, b), _)| a == vertex || b == vertex).map(|(_, count)| *count).collect();
            !edges.is_empty() && edges.iter().all(|count| *count == 2)
        })
        .collect();
    if chosen.is_empty() {
        return Err(SceneError::params("select vertices inside the surface to bevel"));
    }
    let mut out = original.clone();
    crate::ops::drop_unaligned(&mut out);
    let mut points: HashMap<(u32, u32), u32> = HashMap::new();
    let mut point_at = |mesh: &mut Mesh, vertex: u32, toward: u32| -> u32 {
        *points.entry((vertex, toward)).or_insert_with(|| {
            let (p, q) = (
                mesh.positions.get(vertex as usize).copied().unwrap_or(Vec3::ZERO),
                mesh.positions.get(toward as usize).copied().unwrap_or(Vec3::ZERO),
            );
            let length = p.distance(q);
            let limit = if chosen.contains(&toward) { length * 0.5 } else { length * 0.999 };
            mesh.positions.push(p + (q - p).normalize_or_zero() * width.min(limit));
            index(mesh.positions.len() - 1)
        })
    };
    let mut cap_edges: BTreeMap<u32, BTreeMap<u32, u32>> = BTreeMap::new();
    let old = std::mem::take(&mut out.faces);
    let mut faces = Vec::with_capacity(old.len() + chosen.len());
    for face in old {
        let count = face.len();
        let mut corners = Vec::with_capacity(count + 4);
        for slot in 0..count {
            let (Some(&previous), Some(&current), Some(&next)) = (face.get((slot + count - 1) % count), face.get(slot), face.get((slot + 1) % count))
            else {
                continue;
            };
            if chosen.contains(&current) {
                let incoming = point_at(&mut out, current, previous);
                let outgoing = point_at(&mut out, current, next);
                corners.push(incoming);
                corners.push(outgoing);
                // The face runs incoming→outgoing, so the cap runs outgoing→incoming.
                cap_edges.entry(current).or_default().insert(outgoing, incoming);
            } else {
                corners.push(current);
            }
        }
        faces.push(corners);
    }
    out.faces = faces;
    let mut made = Vec::new();
    for edges in cap_edges.values() {
        let Some((&start, _)) = edges.iter().next() else { continue };
        let mut polygon = vec![start];
        let mut current = start;
        while let Some(&next) = edges.get(&current) {
            if next == start || polygon.len() > edges.len() {
                break;
            }
            polygon.push(next);
            current = next;
        }
        if polygon.len() == edges.len() && polygon.len() >= 3 {
            made.push(index(out.faces.len()));
            out.faces.push(polygon);
        }
    }
    let owner = points.iter().map(|(&(source, _), &made)| (made, source)).collect();
    crate::bevel::finish(original, &mut out, &owner, |a, b| points.get(&(a, b)).copied())?;
    *original = out;
    Ok(made)
}

/// The selected part as a mesh of its own: the faces all of whose corners are selected, the
/// selected loose edges, and the selected vertices they use (lone selected vertices too).
pub fn split_off(mesh: &Mesh, vertices: &BTreeSet<u32>) -> Mesh {
    // A position may occur in several shells with different weights and UVs.
    // Keep the exact source indices for both the extracted and remaining parts.
    let selected: BTreeSet<u32> = vertices.iter().copied().filter(|i| (*i as usize) < mesh.positions.len()).collect();
    let faces: Vec<_> = mesh.faces.iter().enumerate().filter(|(_, face)| face.iter().all(|v| selected.contains(v))).map(|(i, _)| index(i)).collect();
    split_part(mesh, &selected, &faces, vertices)
}

fn split_part(mesh: &Mesh, selected: &BTreeSet<u32>, faces: &[u32], edge_vertices: &BTreeSet<u32>) -> Mesh {
    let Ok(mut out) = mesh.part(selected, faces) else { return Mesh::default() };
    if edge_vertices.is_empty() {
        crate::ops::keep_real_seams(&mut out);
        return out;
    }
    let map: HashMap<u32, u32> = selected.iter().enumerate().map(|(i, v)| (*v, index(i))).collect();
    let mapped = |vertex: &u32| map.get(vertex).copied();
    // Selected edges the faces taken do not cover come as loose edges.
    let mut taken: BTreeSet<(u32, u32)> = out.faces.iter().flat_map(|face| face_edges(face).map(|(a, b)| key(a, b)).collect::<Vec<_>>()).collect();
    for (a, b) in selected_edges(mesh, edge_vertices) {
        if let (Some(a), Some(b)) = (mapped(&a), mapped(&b))
            && taken.insert(key(a, b))
        {
            out.loose_edges.push([a, b]);
        }
    }
    // Both ends of a seam can come with the part without the edge between them.
    crate::ops::keep_real_seams(&mut out);
    out
}

/// Removes the part [`split_off`] takes: selected faces and edges, then selected vertices
/// nothing uses any more.
pub fn remove_split(mesh: &mut Mesh, vertices: &BTreeSet<u32>) {
    remove_part(mesh, vertices, None, vertices);
}

/// Move the exact faces and the edges between explicitly named vertices. Corners
/// shared by two selected faces do not select a third face or a wire between them.
pub fn separate_faces(mesh: &mut Mesh, vertices: &BTreeSet<u32>, faces: &BTreeSet<u32>, edge_vertices: &BTreeSet<u32>) -> Mesh {
    let indices: Vec<_> = faces.iter().copied().collect();
    let part = split_part(mesh, vertices, &indices, edge_vertices);
    remove_part(mesh, vertices, Some(faces), edge_vertices);
    part
}

fn remove_part(mesh: &mut Mesh, vertices: &BTreeSet<u32>, named: Option<&BTreeSet<u32>>, edge_vertices: &BTreeSet<u32>) {
    let mut keep: BTreeSet<u32> = (0..mesh.vertex_count()).filter(|v| !vertices.contains(v)).collect();
    let mut faces = Vec::new();
    for (i, face) in mesh.faces.iter().enumerate() {
        let moved = named.map_or_else(|| face.iter().all(|v| vertices.contains(v)), |names| names.contains(&index(i)));
        if !moved {
            faces.push(index(i));
            keep.extend(face);
        }
    }
    let edges = mesh.loose_edges.iter().filter(|edge| edge.iter().any(|v| !edge_vertices.contains(v)));
    for ends in edges.clone() {
        keep.extend(ends);
    }
    let Ok(mut remainder) = mesh.part(&keep, &faces) else { return };
    if !mesh.loose_edges.is_empty() {
        let map: HashMap<u32, u32> = keep.iter().enumerate().map(|(i, v)| (*v, index(i))).collect();
        remainder.loose_edges = edges.filter_map(|[a, b]| Some([*map.get(a)?, *map.get(b)?])).collect();
    }
    crate::ops::keep_real_seams(&mut remainder);
    *mesh = remainder;
}
