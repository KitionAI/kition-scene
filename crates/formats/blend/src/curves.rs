//! Strands kept as curves of their own (fur, hair, grass): each becomes a thin tube of the
//! object's mesh, along the smooth curve through its points and as thick as its radii.

use kition_scene_model::glam::{Quat, Vec3};
use kition_scene_model::{Mesh, SceneError};

use crate::file::{File, View, invalid};
use crate::mesh::{Attribute, Domain, Kind, named};

/// The most pieces the strands of one object are made of.
const MAX_PIECES: usize = 1_000_000;

/// A strand's thickness where the file gives none.
const RADIUS: f32 = 0.01;

/// The pieces between two points of a smooth strand.
const STEPS: usize = 2;

/// The sides of a tube, and how much wider than the strand its corners lie: seen from every
/// side in turn, a triangle is on average `3·√3 ∕ (2·π)` of its corners' circle wide, and the
/// strand should cover what a round one does.
const SIDES: usize = 3;
const CORNER: f32 = 1.209_2;

/// A point on a strand.
type Point = (Vec3, f32);

/// Reads the strands of a curves object.
pub fn read(file: &File, curves: &View<'_>) -> Result<Mesh, SceneError> {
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
        let along = if straight { along } else { smooth(&along) };
        pieces = pieces.saturating_add(along.len());
        if pieces > MAX_PIECES {
            return Err(invalid("the strands have too many points"));
        }
        tube(&along, &mut out);
    }
    out.validate()?;
    Ok(out)
}

fn value(attribute: &Attribute<'_>, index: usize) -> Option<Vec3> {
    let kind = attribute.kind.filter(|kind| matches!(kind, Kind::Float | Kind::Float3))?;
    let start = if attribute.single { 0 } else { index.checked_mul(kind.size())? };
    Some(kind.value(attribute.bytes.get(start..start.checked_add(kind.size())?)?).truncate())
}

/// The Catmull–Rom curve through the points (the ends count twice), as straight pieces.
fn smooth(points: &[Point]) -> Vec<Point> {
    let Some(last) = points.len().checked_sub(1).filter(|last| *last > 0) else { return points.to_vec() };
    let at = |index: usize| points.get(index.min(last)).copied().unwrap_or((Vec3::ZERO, 0.0));
    let mut out = Vec::with_capacity(last * STEPS + 1);
    for piece in 0..last {
        let around = [at(piece.saturating_sub(1)), at(piece), at(piece + 1), at(piece + 2)];
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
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
