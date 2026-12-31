//! Strands kept as curves of their own (fur, hair, grass), along the smooth curve through their
//! points and as thick as its radii: a few become thin tubes of the object's mesh; fur, and what has
//! a material made for hair, stays strands (`kition_scene_model::strands`).

use std::collections::BTreeSet;

use kition_scene_model::glam::{Quat, Vec3, Vec4};
use kition_scene_model::strands::STRAND;
use kition_scene_model::vertex_data::VertexAttribute;
use kition_scene_model::{Mesh, SceneError};

use crate::file::{File, View, invalid};
use crate::mesh::{Attribute, Domain, Kind, named};

/// The most pieces the strands of one object are made of.
const MAX_PIECES: usize = 8_000_000;

/// The most points of strands that become tubes.
const FEW: usize = 4096;

/// A strand's thickness where the file gives none.
const RADIUS: f32 = 0.01;

/// The pieces between two points of a smooth strand, and of one of a million points or fewer that
/// stays a strand.
const STEPS: usize = 2;
const FINE_STEPS: usize = 4;
const MANY: usize = 200_000;

/// The sides of a tube, and how much wider than the strand its corners lie: seen from every
/// side in turn, a triangle is on average `3·√3 ∕ (2·π)` of its corners' circle wide, and the
/// strand should cover what a round one does.
const SIDES: usize = 3;
const CORNER: f32 = 1.209_2;

/// A point on a strand.
type Point = (Vec3, f32);

/// Reads the strands of a curves object, with the attributes named in `wanted`. They become tubes
/// when there are few of them, unless they are `hair`.
pub fn read(file: &File, curves: &View<'_>, wanted: &BTreeSet<String>, hair: bool) -> Result<Mesh, SceneError> {
    let mut out = Mesh { smooth: true, ..Mesh::default() };
    let Some(geometry) = curves.nested("geometry") else { return Ok(out) };
    let count = |field: &str| usize::try_from(geometry.int(field).unwrap_or(0)).ok().filter(|count| *count <= MAX_PIECES);
    let (Some(points), Some(strands)) = (count("point_size"), count("curve_size")) else { return Err(invalid("too many strands")) };
    if points == 0 || strands == 0 {
        return Ok(out);
    }
    let attributes = named(file, &geometry, &[("point_data", Domain::Point), ("curve_data", Domain::Curve)]);
    let find = |name: &str, domain| attributes.iter().find(|(known, found)| known == name && found.domain == domain).map(|(_, found)| found);
    let positions = find("position", Domain::Point).ok_or_else(|| invalid("strands without positions"))?;
    let radii = find("radius", Domain::Point);
    let kinds = find("curve_type", Domain::Curve);
    let offsets = geometry.target("curve_offsets").map(|block| file.bytes(block)).ok_or_else(|| invalid("strands without offsets"))?;
    let offsets: Vec<usize> = offsets.as_chunks::<4>().0.iter().take(strands + 1).map(|word| u32::from_le_bytes(*word) as usize).collect();
    let tubes = points <= FEW && !hair;
    let steps = if tubes || points > MANY { STEPS } else { FINE_STEPS };
    let mut kept = Kept::new(&attributes, wanted);
    let mut pieces = 0usize;
    for (strand, window) in offsets.windows(2).enumerate() {
        let [start, end] = window else { continue };
        if start > end || *end > points {
            return Err(invalid("a strand's points are out of range"));
        }
        let along: Vec<Point> = (*start..*end)
            .map(|index| {
                let at = value(positions, index).ok_or_else(|| invalid("strand positions are cut short"))?;
                let radius = radii.map_or(Some(RADIUS), |radii| Some(value(radii, index)?.x)).ok_or_else(|| invalid("strand radii are cut short"))?;
                Ok((at, radius.max(0.0)))
            })
            .collect::<Result<_, SceneError>>()?;
        // A strand of straight pieces says so; the others are smooth.
        let straight = kinds.is_some_and(|kinds| kinds.bytes.get(if kinds.single { 0 } else { strand }) == Some(&1));
        let steps = if straight { 1 } else { steps };
        let along = smooth(&along, steps);
        pieces = pieces.saturating_add(along.len());
        if pieces > MAX_PIECES {
            return Err(invalid("the strands have too many points"));
        }
        if tubes {
            let before = out.positions.len();
            tube(&along, &mut out);
            // Each value for the ring around its point.
            kept.spread(strand, *start, steps, along.len(), out.positions.len() - before);
        } else {
            kept.add(strand, *start, steps, &along, &mut out);
        }
    }
    kept.finish(&mut out);
    out.validate()?;
    Ok(out)
}

fn value(attribute: &Attribute<'_>, index: usize) -> Option<Vec3> {
    let kind = attribute.kind.filter(|kind| matches!(kind, Kind::Float | Kind::Float3))?;
    let start = if attribute.single { 0 } else { index.checked_mul(kind.size())? };
    Some(kind.value(attribute.bytes.get(start..start.checked_add(kind.size())?)?).truncate())
}

/// The attributes of strands that stay strands, a value for each point of the mesh.
struct Kept<'a> {
    read: Vec<(&'a Attribute<'a>, VertexAttribute)>,
    strands: Vec<Vec4>,
}

impl<'a> Kept<'a> {
    fn new(attributes: &'a [(String, Attribute<'a>)], wanted: &BTreeSet<String>) -> Self {
        let read = attributes.iter().filter(|(name, attribute)| attribute.kind.is_some() && wanted.contains(name));
        Self {
            read: read.map(|(name, attribute)| (attribute, VertexAttribute { name: name.clone(), values: Vec::new() })).collect(),
            strands: Vec::new(),
        }
    }

    /// Adds strand `strand`, whose points begin at `start` in the file and have `steps` pieces between
    /// one and the next.
    fn add(&mut self, strand: usize, start: usize, steps: usize, along: &[Point], out: &mut Mesh) {
        let Ok(first) = u32::try_from(out.positions.len()) else { return };
        let length: f32 = along.windows(2).map(|pair| if let [a, b] = pair { a.0.distance(b.0) } else { 0.0 }).sum();
        let last = (along.len().max(2) - 1) as f32;
        let random = chance(strand);
        for (index, (at, radius)) in along.iter().enumerate() {
            out.positions.push(*at);
            self.strands.push(Vec4::new(index as f32 / last, length, random, *radius));
        }
        self.spread(strand, start, steps, along.len(), along.len());
        out.loose_edges.extend((first..).take(along.len().saturating_sub(1)).map(|index| [index, index + 1]));
    }

    /// Gives the `vertices` last added, which go evenly along the `count` places of the strand, what
    /// it has there.
    fn spread(&mut self, strand: usize, start: usize, steps: usize, count: usize, vertices: usize) {
        let each = (vertices / count.max(1)).max(1);
        for (attribute, kept) in &mut self.read {
            for index in (0..vertices).map(|vertex| vertex / each) {
                let point = start + index / steps;
                kept.values.push(match attribute.domain {
                    Domain::Curve => any(attribute, strand),
                    _ if index % steps == 0 => any(attribute, point),
                    _ => any(attribute, point).lerp(any(attribute, point + 1), (index % steps) as f32 / steps as f32),
                });
            }
        }
    }

    fn finish(self, out: &mut Mesh) {
        out.attributes.extend(self.read.into_iter().map(|(_, kept)| kept));
        if !self.strands.is_empty() {
            out.attributes.push(VertexAttribute { name: STRAND.into(), values: self.strands });
        }
    }
}

/// A number between 0 and 1 for a strand.
fn chance(strand: usize) -> f32 {
    let mut bits = (strand as u64).wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((bits ^ (bits >> 31)) >> 40) as f32 / (1u32 << 24) as f32
}

/// The value of an attribute, whatever its kind.
fn any(attribute: &Attribute<'_>, index: usize) -> Vec4 {
    let read = |kind: Kind| {
        let start = if attribute.single { 0 } else { index.checked_mul(kind.size())? };
        attribute.bytes.get(start..start.checked_add(kind.size())?).map(|bytes| kind.value(bytes))
    };
    attribute.kind.and_then(read).unwrap_or(Vec4::ZERO)
}

/// The Catmull–Rom curve through the points (the ends count twice), as so many straight pieces
/// between one and the next.
fn smooth(points: &[Point], steps: usize) -> Vec<Point> {
    let Some(last) = points.len().checked_sub(1).filter(|last| *last > 0 && steps > 1) else { return points.to_vec() };
    let at = |index: usize| points.get(index.min(last)).copied().unwrap_or((Vec3::ZERO, 0.0));
    let mut out = Vec::with_capacity(last * steps + 1);
    for piece in 0..last {
        let around = [at(piece.saturating_sub(1)), at(piece), at(piece + 1), at(piece + 2)];
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let (square, cube) = (t * t, t * t * t);
            let weights = [-cube + 2.0 * square - t, 3.0 * cube - 5.0 * square + 2.0, -3.0 * cube + 4.0 * square + t, cube - square];
            let sum = around
                .iter()
                .zip(weights)
                .fold((Vec3::ZERO, 0.0), |sum, (point, weight)| (sum.0 + point.0 * weight * 0.5, sum.1 + point.1 * weight * 0.5));
            out.push((sum.0, sum.1.max(0.0)));
        }
    }
    out.push(at(last));
    out
}

/// Adds a tube around the pieces, turned as little as they allow from one to the next.
fn tube(along: &[Point], out: &mut Mesh) {
    let mut path: Vec<Point> = Vec::with_capacity(along.len());
    for point in along {
        if path.last().is_none_or(|last| last.0 != point.0) {
            path.push(*point);
        }
    }
    let first = out.positions.len();
    let mut direction = Vec3::ZERO;
    let mut side = Vec3::ZERO;
    for (index, (at, radius)) in path.iter().enumerate() {
        let toward = |other: Option<&Point>| other.map_or(Vec3::ZERO, |other| (other.0 - *at).normalize_or_zero());
        let before = index.checked_sub(1).and_then(|index| path.get(index));
        let next = (toward(path.get(index + 1)) - toward(before)).normalize_or(-toward(before));
        if next == Vec3::ZERO {
            return;
        }
        side = if index == 0 { next.any_orthonormal_vector() } else { Quat::from_rotation_arc(direction, next) * side };
        direction = next;
        let other = direction.cross(side);
        for corner in 0..SIDES {
            let (sin, cos) = (std::f32::consts::TAU * corner as f32 / SIDES as f32).sin_cos();
            out.positions.push(*at + (side * cos + other * sin) * *radius * CORNER);
        }
    }
    for ring in 1..path.len() {
        let (low, high) = (first + (ring - 1) * SIDES, first + ring * SIDES);
        for corner in 0..SIDES {
            let after = (corner + 1) % SIDES;
            out.faces.push([low + corner, low + after, high + after, high + corner].map(|index| index as u32).to_vec());
        }
    }
}
