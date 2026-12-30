//! Mesh editing operations, as Edit Mode runs them on a selection. Faces and vertices are named
//! by index; every operation checks its indices and returns what it made so the caller can
//! select it (a modeller keeps the extruded faces selected, for instance).

use std::collections::{BTreeSet, HashMap, VecDeque};

use glam::Vec3;

use crate::error::{Result, SceneError};
use crate::mesh::{Mesh, face_edges};

pub use crate::bevel::bevel_edges;

fn check_faces(mesh: &Mesh, faces: &[u32]) -> Result<BTreeSet<u32>> {
    let set: BTreeSet<u32> = faces.iter().copied().collect();
    if let Some(bad) = set.iter().find(|face| **face as usize >= mesh.faces.len()) {
        return Err(SceneError::not_found(format!("face {bad}")));
    }
    Ok(set)
}

/// Check all source corners before an inset or extrusion can make a missing index valid.
pub(crate) fn source_faces(mesh: &Mesh, faces: &[u32]) -> Result<BTreeSet<u32>> {
    let selected = check_faces(mesh, faces)?;
    if let Some(&last) = selected.iter().filter_map(|i| mesh.faces.get(*i as usize)).flatten().max() {
        mesh.position(last)?;
    }
    Ok(selected)
}

fn check_vertices(mesh: &Mesh, vertices: &[u32]) -> Result<BTreeSet<u32>> {
    let set: BTreeSet<u32> = vertices.iter().copied().collect();
    if let Some(bad) = set.iter().find(|vertex| **vertex as usize >= mesh.positions.len()) {
        return Err(SceneError::not_found(format!("vertex {bad}")));
    }
    Ok(set)
}

fn finite(name: &str, value: f32) -> Result<()> {
    if value.is_finite() { Ok(()) } else { Err(SceneError::params(format!("{name} must be a number"))) }
}

/// The vertices the faces use.
pub fn face_vertices(mesh: &Mesh, faces: &BTreeSet<u32>) -> BTreeSet<u32> {
    faces.iter().filter_map(|face| mesh.faces.get(*face as usize)).flatten().copied().collect()
}

/// The faces all of whose vertices are in `vertices`.
pub fn faces_within(mesh: &Mesh, vertices: &BTreeSet<u32>) -> BTreeSet<u32> {
    mesh.faces
        .iter()
        .enumerate()
        .filter(|(_, face)| face.iter().all(|index| vertices.contains(index)))
        .map(|(index, _)| u32::try_from(index).unwrap_or(u32::MAX))
        .collect()
}

/// Moves vertices by `delta`.
pub fn translate(mesh: &mut Mesh, vertices: &[u32], delta: Vec3) -> Result<()> {
    if !delta.is_finite() {
        return Err(SceneError::params("the offset must be numbers"));
    }
    for vertex in check_vertices(mesh, vertices)? {
        if let Some(point) = mesh.positions.get_mut(vertex as usize) {
            *point += delta;
        }
    }
    Ok(())
}

/// Scales vertices by `factor` about `pivot`.
pub fn scale(mesh: &mut Mesh, vertices: &[u32], pivot: Vec3, factor: Vec3) -> Result<()> {
    if !(pivot.is_finite() && factor.is_finite()) {
        return Err(SceneError::params("the pivot and factor must be numbers"));
    }
    for vertex in check_vertices(mesh, vertices)? {
        if let Some(point) = mesh.positions.get_mut(vertex as usize) {
            *point = pivot + (*point - pivot) * factor;
        }
    }
    Ok(())
}

/// Extrudes the faces as one region: their open outline gets side walls, and the region moves
/// `distance` along its mean normal (plus `offset`). The region's faces keep their indices.
/// Returns the new side faces.
pub fn extrude_region(mesh: &mut Mesh, faces: &[u32], distance: f32, offset: Vec3) -> Result<Vec<u32>> {
    let region = source_faces(mesh, faces)?;
    finite("distance", distance)?;
    if !offset.is_finite() {
        return Err(SceneError::params("the offset must be numbers"));
    }
    if region.is_empty() {
        return Err(SceneError::params("no faces to extrude"));
    }
    let normal = region.iter().filter_map(|face| mesh.faces.get(*face as usize)).map(|face| mesh.face_normal(face)).sum::<Vec3>().normalize_or_zero();

    // Edges of the region used by one region face are its outline.
    let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
    for face in region.iter().filter_map(|face| mesh.faces.get(*face as usize)) {
        for (a, b) in face_edges(face) {
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut outline = Vec::new();
    for &source in &region {
        let Some(face) = mesh.faces.get(source as usize) else { continue };
        for (a, b) in face_edges(face) {
            if uses.get(&(a.min(b), a.max(b))) == Some(&1) {
                outline.push((source as usize, a, b));
            }
        }
    }

    drop_unaligned(mesh);
    // Outline vertices are copied (the copies go with the region); inner ones just move.
    let mut copies: HashMap<u32, u32> = HashMap::new();
    for (_, a, b) in &outline {
        for vertex in [*a, *b] {
            if let std::collections::hash_map::Entry::Vacant(e) = copies.entry(vertex) {
                e.insert(crate::vertex_data::copy_vertex(mesh, vertex, Vec3::ZERO)?);
            }
        }
    }
    // Read the source corners before moving the caps. The wall's base edge
    // stays in place and the cap keeps the same corner ordering.
    let delta = normal * distance + offset;
    let copy = |vertex: u32| copies.get(&vertex).copied().unwrap_or(vertex);
    let mut sides = Vec::new();
    for (source, a, b) in outline {
        sides.push(u32::try_from(mesh.faces.len()).unwrap_or(u32::MAX));
        crate::uv::append_wall(mesh, Some(source), [a, b, copy(b), copy(a)], delta);
    }
    let moved: BTreeSet<u32> = face_vertices(mesh, &region).into_iter().map(copy).collect();
    for face in &region {
        if let Some(corners) = mesh.faces.get_mut(*face as usize) {
            for corner in corners.iter_mut() {
                *corner = copy(*corner);
            }
        }
    }
    // A seam on an internal edge may no longer have an edge at the base.
    // Pins and surviving seams already name the correct vertices.
    if !mesh.seams.is_empty() {
        let edges = crate::seams::edge_set(mesh);
        for edge in &mut mesh.seams {
            if !edges.contains(edge) {
                *edge = edge.map(copy);
                edge.sort_unstable();
            }
        }
        mesh.seams.retain(|edge| edges.contains(edge));
        mesh.seams.sort_unstable();
        mesh.seams.dedup();
    }
    for vertex in moved {
        if let Some(point) = mesh.positions.get_mut(vertex as usize) {
            *point += delta;
        }
    }
    Ok(sides)
}

/// Insets each face on its own: the face shrinks by `thickness` inside its outline and a ring of
/// quads fills the gap. The inset faces keep their indices; returns the ring faces.
pub fn inset(mesh: &mut Mesh, faces: &[u32], thickness: f32) -> Result<Vec<u32>> {
    let selected = source_faces(mesh, faces)?;
    finite("thickness", thickness)?;
    drop_unaligned(mesh);
    let mut ring = Vec::new();
    for face_index in selected {
        let source = face_index as usize;
        let Some(face) = mesh.faces.get(source).cloned() else { continue };
        let points = mesh.face_positions(&face);
        let normal = mesh.face_normal(&face);
        let count = points.len();
        // The old corners stay on the rim. Each new corner belongs to this face even
        // where another panel shares its positions or is nearer to the inset.
        let mut inner_face = Vec::with_capacity(count);
        let mut inner_uvs = Vec::new();
        for (corner, &vertex) in face.iter().enumerate() {
            let (Some(previous), Some(current), Some(next)) =
                (points.get((corner + count - 1) % count), points.get(corner), points.get((corner + 1) % count))
            else {
                continue;
            };
            let incoming = normal.cross((*current - *previous).normalize_or_zero());
            let outgoing = normal.cross((*next - *current).normalize_or_zero());
            let bisector = (incoming + outgoing).normalize_or_zero();
            let cosine = bisector.dot(incoming).max(0.1);
            let offset = bisector * (thickness / cosine);
            inner_face.push(crate::vertex_data::copy_vertex(mesh, vertex, offset)?);
            if mesh.has_uvs() {
                let point = *current + offset;
                inner_uvs.push(if point == *current { mesh.corner_uv(source, corner) } else { crate::uv::interpolate(mesh, source, point) });
            }
        }
        for corner in 0..count {
            let next = (corner + 1) % count;
            let (Some(&outer_a), Some(&outer_b), Some(&inner_a), Some(&inner_b)) =
                (face.get(corner), face.get(next), inner_face.get(corner), inner_face.get(next))
            else {
                continue;
            };
            ring.push(u32::try_from(mesh.faces.len()).unwrap_or(u32::MAX));
            mesh.faces.push(vec![outer_a, outer_b, inner_b, inner_a]);
            if let (Some(&a), Some(&b)) = (inner_uvs.get(corner), inner_uvs.get(next)) {
                mesh.uvs.push(vec![mesh.corner_uv(source, corner), mesh.corner_uv(source, next), b, a]);
            }
            if let Some(&set) = mesh.face_sets.get(source) {
                mesh.face_sets.push(set);
            }
            if let Some(&hidden) = mesh.hidden.get(source) {
                mesh.hidden.push(hidden);
            }
        }
        if let Some(row) = mesh.uvs.get_mut(source) {
            *row = inner_uvs;
        }
        if let Some(slot) = mesh.faces.get_mut(source) {
            *slot = inner_face;
        }
    }
    Ok(ring)
}

/// Drops what a mesh keeps per face or per vertex and has not one entry for each of them. A node
/// group can take faces away and leave their face sets and hidden flags: taking entries out of
/// such a list, or repeating them, would give one face's to another.
pub(crate) fn drop_unaligned(mesh: &mut Mesh) {
    crate::sculpt::face_sets::tidy(mesh);
    if !mesh.uvs_aligned() {
        mesh.uvs.clear();
    }
    if !crate::vertex_data::aligned(mesh) {
        crate::vertex_data::clear(mesh);
    }
}

/// Keeps only the seams that are an edge of the mesh, each once.
pub(crate) fn keep_real_seams(mesh: &mut Mesh) {
    if !mesh.seams.is_empty() {
        let edges = crate::seams::edge_set(mesh);
        mesh.seams.retain(|edge| edges.contains(edge));
        mesh.seams.sort_unstable();
        mesh.seams.dedup();
    }
}

fn keep<T>(data: &mut Vec<T>, flags: &[bool]) {
    let mut flags = flags.iter();
    data.retain(|_| flags.next().copied().unwrap_or(false));
}

// Deletion and dissolve know exactly which elements survive. Looking them up by position
// could copy paint, UVs or pins from a different surface at the same coordinates.
pub(crate) fn keep_faces(mesh: &mut Mesh, faces: &[bool]) {
    keep(&mut mesh.faces, faces);
    keep(&mut mesh.uvs, faces);
    keep(&mut mesh.face_sets, faces);
    keep(&mut mesh.hidden, faces);
}

pub(crate) fn keep_vertices(mesh: &mut Mesh, vertices: &[bool]) {
    compact_vertices(mesh, vertices, u32::MAX);
}

// Removed vertices either disappear or share the index of a merge target.
fn compact_vertices(mesh: &mut Mesh, vertices: &[bool], replacement: u32) {
    keep(&mut mesh.positions, vertices);
    keep(&mut mesh.mask, vertices);
    for group in &mut mesh.groups {
        keep(&mut group.weights, vertices);
    }
    for key in &mut mesh.shape_keys {
        keep(&mut key.offsets, vertices);
    }
    for attribute in &mut mesh.attributes {
        keep(&mut attribute.values, vertices);
    }

    let mut next = 0u32;
    let mut remap = Vec::with_capacity(vertices.len());
    for &kept in vertices {
        remap.push(if kept { next } else { replacement });
        next += u32::from(kept);
    }
    mesh.reindex(&remap);
    // An edge can disappear even when both its endpoints survive.
    keep_real_seams(mesh);
    crate::sculpt::face_sets::tidy(mesh);
}

/// Deletes faces, keeping their vertices only where other faces or edges still use them. Points
/// that stood alone before stay.
pub fn delete_faces(mesh: &mut Mesh, faces: &[u32]) -> Result<()> {
    let selected = check_faces(mesh, faces)?;
    let keep: Vec<bool> = (0u32..).zip(&mesh.faces).map(|(i, _)| !selected.contains(&i)).collect();
    let mut used: Vec<bool> = mesh.used_vertices().into_iter().map(|used| !used).collect();
    let remaining = mesh.faces.iter().zip(&keep).filter_map(|(face, &keep)| keep.then_some(face));
    for vertex in remaining.flatten().chain(mesh.loose_edges.iter().flatten()) {
        if let Some(flag) = used.get_mut(*vertex as usize) {
            *flag = true;
        }
    }
    drop_unaligned(mesh);
    keep_faces(mesh, &keep);
    keep_vertices(mesh, &used);
    Ok(())
}

/// Deletes vertices with every face and edge that uses them.
pub fn delete_vertices(mesh: &mut Mesh, vertices: &[u32]) -> Result<()> {
    let selected = check_vertices(mesh, vertices)?;
    let keep: Vec<bool> = (0..mesh.vertex_count()).map(|i| !selected.contains(&i)).collect();
    let faces: Vec<bool> = mesh.faces.iter().map(|face| face.iter().all(|v| !selected.contains(v))).collect();
    mesh.loose_edges.retain(|edge| edge.iter().all(|vertex| !selected.contains(vertex)));
    drop_unaligned(mesh);
    keep_faces(mesh, &faces);
    keep_vertices(mesh, &keep);
    Ok(())
}

/// Merges vertices into one at their centre. Returns the merged vertex's index.
pub fn merge_at_center(mesh: &mut Mesh, vertices: &[u32]) -> Result<u32> {
    let selected = check_vertices(mesh, vertices)?;
    let Some(&target) = selected.first() else {
        return Err(SceneError::params("no vertices to merge"));
    };
    if selected.len() == 1 {
        return Ok(target);
    }
    drop_unaligned(mesh);
    let sources: Vec<_> = selected.iter().copied().collect();
    let n = sources.len() as f32;
    let centre = sources.iter().filter_map(|&v| mesh.positions.get(v as usize)).map(|p| *p / n).sum::<Vec3>();
    if let Some(point) = mesh.positions.get_mut(target as usize) {
        *point = centre;
    }
    mean_vertex_data(mesh, &sources, Some(target as usize));

    // Only combine corners within the same face. A second chart at the same
    // vertex keeps its own UV, even if both charts have identical positions.
    for (face, row) in mesh.faces.iter().zip(&mut mesh.uvs) {
        let count = face.iter().filter(|v| selected.contains(v)).count();
        if count > 1 {
            let uv = face.iter().zip(row.iter()).filter(|(v, _)| selected.contains(v)).map(|(_, uv)| *uv / count as f32).sum::<glam::Vec2>();
            for (v, corner) in face.iter().zip(row) {
                if selected.contains(v) {
                    *corner = uv;
                }
            }
        }
    }
    // The lowest selected index stays the centre's index, even for a loose point.
    let keep: Vec<_> = (0..mesh.vertex_count()).map(|v| v == target || !selected.contains(&v)).collect();
    compact_vertices(mesh, &keep, target);
    Ok(target)
}

// Winding changes only the order of the corners. Keep each UV with its corner
// directly, even when another face has the same positions.
fn reverse_face(mesh: &mut Mesh, index: usize) {
    if let Some(corners) = mesh.faces.get_mut(index) {
        corners.reverse();
        if let Some(uvs) = mesh.uvs.get_mut(index) {
            uvs.reverse();
        }
    }
}

/// Reverses the faces' winding.
pub fn flip(mesh: &mut Mesh, faces: &[u32]) -> Result<()> {
    for face in check_faces(mesh, faces)? {
        reverse_face(mesh, face as usize);
    }
    Ok(())
}

/// Makes the faces' windings agree across shared edges, then turns each closed piece so its
/// normals point outwards (positive volume).
pub fn recalculate_outside(mesh: &mut Mesh) {
    orient_faces_from(mesh, 0, 0);
}

/// Only orient faces from `first` onward. The first `attached` faces
/// already follow an existing boundary, which fixes their piece's direction.
pub(crate) fn orient_faces_from(mesh: &mut Mesh, first: usize, attached: usize) {
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, face) in mesh.faces.iter().enumerate().skip(first) {
        for (a, b) in face_edges(face) {
            by_edge.entry((a.min(b), a.max(b))).or_default().push(index);
        }
    }
    let count = mesh.faces.len();
    let mut seen = vec![false; count];
    for start in first..count {
        if seen.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut piece = Vec::new();
        let mut queue = VecDeque::from([start]);
        if let Some(flag) = seen.get_mut(start) {
            *flag = true;
        }
        while let Some(current) = queue.pop_front() {
            piece.push(current);
            let Some(face) = mesh.faces.get(current).cloned() else { continue };
            for (a, b) in face_edges(&face) {
                for &other in by_edge.get(&(a.min(b), a.max(b))).map_or(&[][..], Vec::as_slice) {
                    if other < first + attached || seen.get(other).copied().unwrap_or(true) {
                        continue;
                    }
                    if let Some(flag) = seen.get_mut(other) {
                        *flag = true;
                    }
                    // A neighbour that runs the shared edge the same way is flipped.
                    let same = mesh.faces.get(other).is_some_and(|corners| face_edges(corners).any(|(c, d)| c == a && d == b));
                    if same {
                        reverse_face(mesh, other);
                    }
                    queue.push_back(other);
                }
            }
        }
        if start < first + attached {
            continue;
        }
        let volume: f32 = piece
            .iter()
            .filter_map(|face| mesh.faces.get(*face))
            .flat_map(|face| {
                let points = mesh.face_positions(face);
                let first = points.first().copied().unwrap_or(Vec3::ZERO);
                points
                    .windows(2)
                    .skip(1)
                    .map(move |pair| match pair {
                        [b, c] => first.dot(b.cross(*c)),
                        _ => 0.0,
                    })
                    .collect::<Vec<_>>()
            })
            .sum();
        if volume < 0.0 {
            for face in piece {
                reverse_face(mesh, face);
            }
        }
    }
}

/// Splits each face once: a vertex in the middle of each of its edges (shared with the
/// neighbours, which gain it as a corner) and, for quads and larger, one in its centre.
/// Returns the faces that replaced the selected ones.
pub fn subdivide(mesh: &mut Mesh, faces: &[u32]) -> Result<Vec<u32>> {
    let selected = check_faces(mesh, faces)?;
    drop_unaligned(mesh);
    let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
    for face in selected.iter().filter_map(|face| mesh.faces.get(*face as usize)).cloned().collect::<Vec<_>>() {
        for (a, b) in face_edges(&face) {
            let key = (a.min(b), a.max(b));
            if let std::collections::hash_map::Entry::Vacant(e) = middles.entry(key) {
                let point = mesh.position(a)? * 0.5 + mesh.position(b)? * 0.5;
                e.insert(mesh.vertex_count());
                mesh.positions.push(point);
                mean_vertex_data(mesh, &[a, b], None);
            }
        }
    }
    let middle = |a: u32, b: u32| middles.get(&(a.min(b), a.max(b))).copied();
    // Only split seams whose own edge was cut. All original indices, including pins, stay put.
    for [a, b] in std::mem::take(&mut mesh.seams) {
        if let Some(m) = middle(a, b) {
            mesh.seams.extend([[a, m], [b, m]]);
        } else {
            mesh.seams.push([a, b]);
        }
    }

    let mut made = Vec::new();
    let old = std::mem::take(&mut mesh.faces);
    let uvs = std::mem::take(&mut mesh.uvs);
    let sets = std::mem::take(&mut mesh.face_sets);
    let hidden = std::mem::take(&mut mesh.hidden);
    let mut next: Vec<Vec<u32>> = Vec::with_capacity(old.len() * 2);
    for (index, face) in old.into_iter().enumerate() {
        let split = selected.contains(&u32::try_from(index).unwrap_or(u32::MAX));
        let count = face.len();
        let children = if split { count.max(4) } else { 1 };
        if let Some(&set) = sets.get(index) {
            mesh.face_sets.extend(std::iter::repeat_n(set, children));
        }
        if let Some(&flag) = hidden.get(index) {
            mesh.hidden.extend(std::iter::repeat_n(flag, children));
        }
        // An edge midpoint is shared, but its UV is local to each face.
        let coords = uvs.get(index);
        let uv = |i: usize| coords.and_then(|row| row.get(i % count.max(1))).copied().unwrap_or_default();
        let edge_uv = |i: usize| uv(i) * 0.5 + uv(i + 1) * 0.5;
        if !split {
            // Neighbours take the new edge vertices as corners so the surface stays closed.
            let mut corners = Vec::with_capacity(face.len() * 2);
            let mut row = Vec::new();
            for (i, (a, b)) in face_edges(&face).enumerate() {
                corners.push(a);
                if coords.is_some() {
                    row.push(uv(i));
                }
                if let Some(m) = middle(a, b) {
                    corners.push(m);
                    if coords.is_some() {
                        row.push(edge_uv(i));
                    }
                }
            }
            next.push(corners);
            if coords.is_some() {
                mesh.uvs.push(row);
            }
            continue;
        }
        let mids: Vec<u32> = face_edges(&face).filter_map(|(a, b)| middle(a, b)).collect();
        if count == 3 {
            if let ([a, b, c], [ab, bc, ca]) = (face.as_slice(), mids.as_slice()) {
                for triangle in [[*a, *ab, *ca], [*ab, *b, *bc], [*ca, *bc, *c], [*ab, *bc, *ca]] {
                    made.push(u32::try_from(next.len()).unwrap_or(u32::MAX));
                    next.push(triangle.to_vec());
                }
                if coords.is_some() {
                    let (x, y, z) = (edge_uv(0), edge_uv(1), edge_uv(2));
                    mesh.uvs.extend([vec![uv(0), x, z], vec![x, uv(1), y], vec![z, y, uv(2)], vec![x, y, z]]);
                }
            }
            continue;
        }
        let centre = mesh.vertex_count();
        mesh.positions.push(mesh.face_center(&face));
        mean_vertex_data(mesh, &face, None);
        let centre_uv = coords.map(|row| row.iter().map(|uv| *uv / count.max(1) as f32).sum::<glam::Vec2>());
        for corner in 0..count {
            let (Some(&current), Some(&after), Some(&before)) = (face.get(corner), mids.get(corner), mids.get((corner + count - 1) % count)) else {
                continue;
            };
            made.push(u32::try_from(next.len()).unwrap_or(u32::MAX));
            next.push(vec![current, after, centre, before]);
            if let Some(middle_uv) = centre_uv {
                mesh.uvs.push(vec![uv(corner), edge_uv(corner), middle_uv, edge_uv(corner + count - 1)]);
            }
        }
    }
    mesh.faces = next;
    keep_real_seams(mesh);
    crate::sculpt::face_sets::tidy(mesh);
    Ok(made)
}

// Subdivision appends the mean. Merge writes it to the surviving vertex.
fn mean_vertex_data(mesh: &mut Mesh, vertices: &[u32], target: Option<usize>) {
    fn put<T>(values: &mut Vec<T>, target: Option<usize>, value: T) {
        if let Some(slot) = target.and_then(|at| values.get_mut(at)) {
            *slot = value;
        } else {
            values.push(value);
        }
    }
    let n = vertices.len().max(1) as f32;
    let mean = |values: &[f32]| vertices.iter().filter_map(|v| values.get(*v as usize)).sum::<f32>() / n;
    for group in &mut mesh.groups {
        let weight = mean(&group.weights);
        put(&mut group.weights, target, weight);
    }
    if !mesh.mask.is_empty() {
        let mask = mean(&mesh.mask);
        put(&mut mesh.mask, target, mask);
    }
    for key in &mut mesh.shape_keys {
        // Divided first: the sum of large offsets can be beyond a number's range, their mean is not.
        let offset = vertices.iter().filter_map(|v| key.offsets.get(*v as usize)).map(|offset| *offset / n).sum::<Vec3>();
        put(&mut key.offsets, target, offset);
    }
    for attribute in &mut mesh.attributes {
        let value = vertices.iter().filter_map(|v| attribute.values.get(*v as usize)).map(|value| *value / n).sum::<glam::Vec4>();
        put(&mut attribute.values, target, value);
    }
}

/// The ring of quads a loop cut across `edge` runs through: from the edge, across each quad to
/// its opposite edge, both ways, until a non-quad, an open edge, or the start again. Returns the
/// crossed edges in order and whether the ring closes. The seed runs from its lower index
/// to its higher one. Each following edge runs from the same side of the strip.
pub fn edge_ring(mesh: &Mesh, edge: (u32, u32)) -> Result<(Vec<(u32, u32)>, bool)> {
    let (mut ring, closed) = loop_cut_path(mesh, edge)?;
    if closed {
        ring.pop();
    }
    Ok((ring, closed))
}

/// The edges for the preview, including the return to the first edge on a closed strip.
/// A half twist brings the cut back to that edge with the endpoints exchanged.
pub fn loop_cut_path(mesh: &Mesh, edge: (u32, u32)) -> Result<(Vec<(u32, u32)>, bool)> {
    let key = |a: u32, b: u32| (a.min(b), a.max(b));
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, face) in mesh.faces.iter().enumerate() {
        for (a, b) in face_edges(face) {
            by_edge.entry(key(a, b)).or_default().push(index);
        }
    }
    let start = key(edge.0, edge.1);
    let Some(first_faces) = by_edge.get(&start).cloned() else {
        return Err(SceneError::not_found(format!("edge {}-{}", edge.0, edge.1)));
    };
    let opposite = |face: usize, across: (u32, u32)| -> Option<(u32, u32)> {
        let corners = mesh.faces.get(face)?;
        if corners.len() != 4 {
            return None;
        }
        let position = (0..4).find(|slot| {
            let (Some(&a), Some(&b)) = (corners.get(*slot), corners.get((slot + 1) % 4)) else { return false };
            key(a, b) == key(across.0, across.1)
        })?;
        let (Some(&c), Some(&d)) = (corners.get((position + 2) % 4), corners.get((position + 3) % 4)) else { return None };
        // Across a quad a→b→c→d, a and d lie on the same side.
        Some(if *corners.get(position)? == across.0 { (d, c) } else { (c, d) })
    };
    let walk = |from_face: usize| -> (Vec<(u32, u32)>, bool) {
        let mut out = Vec::new();
        let (mut face, mut across) = (from_face, start);
        let mut visited = BTreeSet::from([start]);
        loop {
            let Some(next) = opposite(face, across) else { return (out, false) };
            let edge = key(next.0, next.1);
            if edge == start {
                out.push(next);
                return (out, true);
            }
            if !visited.insert(edge) {
                return (out, false);
            }
            out.push(next);
            let Some(other) = by_edge.get(&edge).and_then(|faces| faces.iter().find(|candidate| **candidate != face).copied()) else {
                return (out, false);
            };
            face = other;
            across = next;
        }
    };
    let mut ring = vec![start];
    let Some(&forward_face) = first_faces.first() else {
        return Ok((ring, false));
    };
    let (forward, closed) = walk(forward_face);
    ring.extend(forward);
    if !closed && let Some(&backward_face) = first_faces.get(1) {
        let (backward, _) = walk(backward_face);
        let seen: BTreeSet<_> = ring.iter().map(|&(a, b)| key(a, b)).collect();
        let mut before: Vec<_> = backward.into_iter().filter(|&(a, b)| !seen.contains(&key(a, b))).collect();
        before.reverse();
        before.extend(ring);
        ring = before;
    }
    Ok((ring, closed))
}

/// Cuts the quad ring across `edge` with `cuts` evenly spaced edge loops (`factor` slides a
/// single cut between the two sides, 0.5 is the middle). Returns the new vertices.
pub fn loop_cut(mesh: &mut Mesh, edge: (u32, u32), cuts: u32, factor: f32) -> Result<Vec<u32>> {
    if !(1..=64).contains(&cuts) {
        return Err(SceneError::params("cuts must be between 1 and 64"));
    }
    finite("factor", factor)?;
    let (ring, _) = edge_ring(mesh, edge)?;
    // Check the entire ring before a new vertex could make a missing endpoint valid.
    for &(a, b) in &ring {
        mesh.position(a)?;
        mesh.position(b)?;
    }
    drop_unaligned(mesh);
    let fractions: Vec<f32> = if cuts == 1 { vec![factor.clamp(0.0, 1.0)] } else { (1..=cuts).map(|cut| cut as f32 / (cuts + 1) as f32).collect() };
    let first_vertex = mesh.vertex_count();
    // Both directions share the new vertices. Each face uses its own corner UVs.
    let mut along = HashMap::new();
    for (a, b) in ring {
        // Multiple cuts are symmetric. Preserve their existing vertex numbering.
        let (a, b) = if cuts > 1 && a > b { (b, a) } else { (a, b) };
        let mut points = Vec::new();
        for &t in &fractions {
            points.push((cut_point(mesh, a, b, t)?, t));
        }
        // Both faces must use exactly the same interpolation. Reversing the order
        // of the endpoints avoids rounding t through 1 - (1 - t) and opening a UV seam.
        along.insert((b, a), (true, points.iter().rev().copied().collect()));
        along.insert((a, b), (false, points));
    }
    for [a, b] in std::mem::take(&mut mesh.seams) {
        let mut last = a;
        if let Some((_, points)) = along.get(&(a, b)) {
            for &(vertex, _) in points {
                mesh.seams.push([last.min(vertex), last.max(vertex)]);
                last = vertex;
            }
        }
        mesh.seams.push([last.min(b), last.max(b)]);
    }

    let mut uvs = std::mem::take(&mut mesh.uvs).into_iter();
    let mut sets = std::mem::take(&mut mesh.face_sets).into_iter();
    let mut hidden = std::mem::take(&mut mesh.hidden).into_iter();
    for face in std::mem::take(&mut mesh.faces) {
        let source = uvs.next();
        let mut crossed = Vec::new();
        let mut corners = Vec::new();
        let mut row = Vec::new();
        for (i, (a, b)) in face_edges(&face).enumerate() {
            corners.push(a);
            let uv = source.as_ref().and_then(|uv| uv.get(i).zip(uv.get((i + 1) % face.len())));
            if let Some((&start, _)) = uv {
                row.push(start);
            }
            if let Some((reverse, points)) = along.get(&(a, b)) {
                crossed.push((i, *reverse));
                for &(vertex, t) in points {
                    corners.push(vertex);
                    if let Some((&start, &end)) = uv {
                        row.push(if *reverse { end.lerp(start, t) } else { start.lerp(end, t) });
                    }
                }
            }
        }
        let first = mesh.faces.len();
        if let (4, &[(0, bottom), (1, right), (2, _), (3, left)]) = (face.len(), crossed.as_slice()) {
            // Interpolate between the two ends of each cut. A single cut can be
            // off centre. Keep a possible half twist on the pair we interpolate.
            let reverse = if cuts > 1 {
                false
            } else if right == left {
                // Move the left side to the bottom. Each side has a corner and one cut.
                corners.rotate_right(2);
                if source.is_some() {
                    row.rotate_right(2);
                }
                bottom
            } else {
                right
            };
            let grid = cut_grid(&corners, &fractions, reverse, |a, b, t| cut_point(mesh, a, b, t))?;
            mesh.faces.extend(grid);
            if source.is_some() {
                mesh.uvs.extend(cut_grid(&row, &fractions, reverse, |a, b, t| Ok(a.lerp(b, t)))?);
            }
        } else {
            let split = match (face.len(), crossed.as_slice()) {
                (4, &[(0, _), (2, _)]) => Some(0),
                (4, &[(1, _), (3, _)]) => Some(1),
                _ => None,
            };
            cut_rows(corners, split, &mut mesh.faces);
            if source.is_some() {
                cut_rows(row, split, &mut mesh.uvs);
            }
        }
        let children = mesh.faces.len() - first;
        if let Some(set) = sets.next() {
            mesh.face_sets.extend(std::iter::repeat_n(set, children));
        }
        if let Some(flag) = hidden.next() {
            mesh.hidden.extend(std::iter::repeat_n(flag, children));
        }
    }
    keep_real_seams(mesh);
    Ok((first_vertex..mesh.vertex_count()).collect())
}

// A strip can cross the same quad in both directions. Its outline then consists of
// four chains, each with a corner followed by the points on that edge. Join the
// opposite chains with rows that share one new vertex at every crossing.
fn cut_grid<T: Copy>(outline: &[T], levels: &[f32], reverse: bool, mut between: impl FnMut(T, T, f32) -> Result<T>) -> Result<Vec<Vec<T>>> {
    let side = levels.len() + 1;
    let (bottom, rest) = outline.split_at(side);
    let (right, rest) = rest.split_at(side);
    let (top, left) = rest.split_at(side);
    let mut previous: Vec<_> = bottom.iter().chain(right.first()).copied().collect();
    let mut faces = Vec::with_capacity(side * side);
    let mut connect = |next: Vec<T>| {
        for (a, b) in previous.windows(2).zip(next.windows(2)) {
            faces.push(a.iter().chain(b.iter().rev()).copied().collect());
        }
        previous = next;
    };
    for ((&start, &end), &t) in left.iter().skip(1).rev().zip(right.iter().skip(1)).zip(levels) {
        let mut row = vec![start];
        for (&a, &b) in bottom.iter().skip(1).zip(top.iter().skip(1).rev()) {
            row.push(if reverse { between(b, a, t)? } else { between(a, b, t)? });
        }
        row.push(end);
        connect(row);
    }
    connect(top.iter().chain(left.first()).rev().copied().collect());
    Ok(faces)
}

// A crossed quad has two chains running in opposite directions around its new outline.
// Pair their segments in the same order for vertex indices and UVs. A face at the
// end of the strip only gains corners.
fn cut_rows<T: Copy>(mut outline: Vec<T>, split: Option<usize>, rows: &mut Vec<Vec<T>>) {
    let Some(first) = split else {
        rows.push(outline);
        return;
    };
    outline.rotate_left(first);
    let (near, far) = outline.split_at(outline.len() / 2);
    for (a, b) in near.windows(2).zip(far.windows(2).rev()) {
        rows.push([a, b].concat());
    }
}

fn cut_point(mesh: &mut Mesh, a: u32, b: u32, t: f32) -> Result<u32> {
    let point = mesh.position(a)?.lerp(mesh.position(b)?, t);
    Ok(add_cut_vertex(mesh, a, b, t, point))
}

/// The caller computes the position, which may need more precision than a stored weight.
pub(crate) fn add_cut_vertex(mesh: &mut Mesh, a: u32, b: u32, t: f32, point: Vec3) -> u32 {
    let vertex = mesh.vertex_count();
    mesh.positions.push(point);
    let (a, b) = (a as usize, b as usize);
    let extend = |values: &mut Vec<f32>| {
        if let (Some(&x), Some(&y)) = (values.get(a), values.get(b)) {
            values.push(x * (1.0 - t) + y * t);
        }
    };
    extend(&mut mesh.mask);
    for group in &mut mesh.groups {
        extend(&mut group.weights);
    }
    for key in &mut mesh.shape_keys {
        if let (Some(&x), Some(&y)) = (key.offsets.get(a), key.offsets.get(b)) {
            key.offsets.push(x.lerp(y, t));
        }
    }
    for attribute in &mut mesh.attributes {
        if let (Some(&x), Some(&y)) = (attribute.values.get(a), attribute.values.get(b)) {
            attribute.values.push(x.lerp(y, t));
        }
    }
    vertex
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiers::boundary_edges;
    use crate::primitives::Primitive;

    fn cube() -> Mesh {
        Primitive::Cube { size: 2.0 }.build().unwrap()
    }

    fn top_face(mesh: &Mesh) -> u32 {
        mesh.faces.iter().position(|face| mesh.face_normal(face).z > 0.99).unwrap() as u32
    }

    #[test]
    fn extruding_the_top_of_a_cube_adds_four_walls() {
        let mut mesh = cube();
        let top = top_face(&mesh);
        let sides = extrude_region(&mut mesh, &[top], 1.0, Vec3::ZERO).unwrap();
        assert_eq!(sides.len(), 4);
        assert_eq!(mesh.positions.len(), 12);
        assert_eq!(mesh.faces.len(), 10);
        assert!(boundary_edges(&mesh).is_empty(), "still closed");
        assert!((mesh.face_center(&mesh.faces[top as usize]).z - 2.0).abs() < 1e-5);
        let mut check = mesh.clone();
        recalculate_outside(&mut check);
        assert_eq!(check.faces, mesh.faces, "every face already points out");
    }

    #[test]
    fn inset_keeps_the_face_and_adds_a_ring() {
        let mut mesh = cube();
        let top = top_face(&mesh);
        let ring = inset(&mut mesh, &[top], 0.25).unwrap();
        assert_eq!(ring.len(), 4);
        let inner = mesh.face_positions(&mesh.faces[top as usize]);
        for point in inner {
            assert!((point.x.abs() - 0.75).abs() < 1e-5 && (point.y.abs() - 0.75).abs() < 1e-5);
        }
        assert!(boundary_edges(&mesh).is_empty());
    }

    #[test]
    fn deleting_a_face_opens_the_cube() {
        let mut mesh = cube();
        delete_faces(&mut mesh, &[0]).unwrap();
        assert_eq!(mesh.faces.len(), 5);
        assert_eq!(boundary_edges(&mesh).len(), 4);
        delete_vertices(&mut mesh, &[0]).unwrap();
        assert_eq!(mesh.positions.len(), 7);
    }

    #[test]
    fn recalculating_fixes_flipped_faces() {
        let mut mesh = cube();
        mesh.faces[2].reverse();
        mesh.flip_all();
        recalculate_outside(&mut mesh);
        assert_eq!(mesh.faces.iter().filter(|face| mesh.face_normal(face).dot(mesh.face_center(face)) > 0.0).count(), 6);
    }

    #[test]
    fn subdividing_one_face_keeps_the_surface_closed() {
        let mut mesh = cube();
        let top = top_face(&mesh);
        let made = subdivide(&mut mesh, &[top]).unwrap();
        assert_eq!(made.len(), 4);
        assert_eq!(mesh.faces.len(), 9);
        assert!(boundary_edges(&mesh).is_empty());
    }

    #[test]
    fn a_loop_cut_runs_around_the_cube() {
        let mut mesh = cube();
        // The vertical edge from (-1,-1,-1) to (-1,-1,1).
        let (ring, closed) = edge_ring(&mesh, (0, 1)).unwrap();
        assert!(closed);
        assert_eq!(ring.len(), 4);
        let made = loop_cut(&mut mesh, (0, 1), 1, 0.5).unwrap();
        assert_eq!(made.len(), 4);
        assert_eq!(mesh.faces.len(), 10);
        assert!(boundary_edges(&mesh).is_empty());
        for vertex in made {
            assert!(mesh.positions[vertex as usize].z.abs() < 1e-6);
        }
    }

    #[test]
    fn merging_joins_vertices() {
        let mut mesh = cube();
        let merged = merge_at_center(&mut mesh, &[1, 3, 5, 7]).unwrap();
        assert_eq!(mesh.positions.len(), 5);
        assert!((mesh.positions[merged as usize] - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-5);
    }

    #[test]
    fn bad_indices_are_refused() {
        let mut mesh = cube();
        assert!(matches!(extrude_region(&mut mesh, &[99], 1.0, Vec3::ZERO), Err(SceneError::NotFound(_))));
        assert!(translate(&mut mesh, &[0], Vec3::NAN).is_err());
    }
}
