//! Spread local edge stretch along a posed surface without smoothing its silhouette towards a centroid.

use glam::{DVec3, Vec3};

use super::smooth::{Input, input};
use crate::{Mesh, Object};

struct Ring {
    origin: DVec3,
    normal: DVec3,
    edges: Vec<(usize, f64)>,
    limit: f64,
    weight: f64,
}

fn at(points: &[Vec3], index: usize) -> Option<DVec3> {
    Some(points.get(index)?.as_dvec3())
}

impl Ring {
    // Each incident face supplies a directed pair of neighbours. Only move
    // vertices with a single closed fan. Boundaries and split fans stay put.
    fn new(index: usize, corners: &mut [(usize, usize)], rest: &[Vec3], posed: &[Vec3], weight: f64) -> Option<Self> {
        if corners.len() < 3 || !weight.is_finite() || weight <= 0.0 {
            return None;
        }
        corners.sort_unstable();
        if corners.windows(2).any(|pair| pair.first().map(|p| p.0) == pair.last().map(|p| p.0)) {
            return None;
        }
        let origin = at(posed, index)?;
        let base = at(rest, index)?;
        let mut normal = DVec3::ZERO;
        let mut edges = Vec::with_capacity(corners.len());
        let mut limit = f64::INFINITY;
        let first = corners.first()?.0;
        let mut vertex = first;
        for _ in 0..corners.len() {
            let slot = corners.binary_search_by_key(&vertex, |p| p.0).ok()?;
            let next = corners.get(slot)?.1;
            let u = at(posed, vertex)? - origin;
            let v = at(posed, next)? - origin;
            let area = u.cross(v);
            let height = area.length() / u.distance(v);
            let length = at(rest, vertex)?.distance(base);
            if !height.is_finite() || height <= 0.0 || !length.is_finite() || length <= 0.0 {
                return None;
            }
            // In each triangle, moving all three corners by less than one
            // third of their own altitudes keeps the projected area positive.
            limit = limit.min(0.32 * height);
            normal += area;
            edges.push((vertex, length));
            vertex = next;
            if vertex == first {
                break;
            }
        }
        if vertex != first || edges.len() != corners.len() {
            return None;
        }
        Some(Self { origin, normal: normal.try_normalize()?, edges, limit, weight })
    }

    fn step(&self, current: &[Vec3], index: usize, factor: f64) -> Option<Vec3> {
        let here = at(current, index)?;
        // Minimise the variance of log(current length / rest length).
        // Subtracting the mean discards uniform scaling. The log gives a
        // stretched edge and one compressed by the same ratio equal cost.
        let mut gradient = DVec3::ZERO;
        let mut direction = DVec3::ZERO;
        let (mut total, mut curvature) = (0.0, 0.0);
        for &(other, length) in &self.edges {
            let edge = at(current, other)? - here;
            let squared = edge.length_squared();
            if squared <= 0.0 {
                return None;
            }
            let strain = 0.5 * (squared / (length * length)).ln();
            let slope = edge / squared;
            gradient += strain * slope;
            direction += slope;
            total += strain;
            curvature += squared.recip();
        }
        let force = (gradient - direction * (total / self.edges.len() as f64)) / curvature;
        let change = here - self.origin + factor * self.weight * force;
        // Project the entire displacement against the original posed normal.
        // Re-estimating it after each pass could gradually erode the outline.
        let tangent = change - self.normal * self.normal.dot(change);
        let result = (self.origin + tangent.clamp_length_max(self.limit)).as_vec3();
        result.is_finite().then_some(result)
    }
}

pub(super) fn apply(mesh: &Mesh, object: &Object, factor: f32, iterations: u32, group: Option<&str>, invert: bool) -> Mesh {
    let mut out = mesh.clone();
    if factor == 0.0 || iterations == 0 || iterations > 100 || !(0.0..=1.0).contains(&factor) {
        return out;
    }
    let Ok(Input { rest: Some(rest), weights }) = input(mesh, object, true, group) else { return out };
    if rest.positions == mesh.positions {
        return out;
    }
    let mut fans = vec![Vec::new(); mesh.positions.len()];
    for face in &mesh.faces {
        let ring = face.iter().cycle();
        for ((&a, &b), &c) in face.iter().zip(ring.clone().skip(1)).zip(ring.skip(2)) {
            if let Some(fan) = fans.get_mut(b as usize) {
                fan.push((a as usize, c as usize));
            }
        }
    }
    let active: Vec<_> = fans
        .into_iter()
        .enumerate()
        .filter_map(|(index, mut fan)| {
            let weight = weights.and_then(|w| w.get(index)).map_or(1.0, |w| if invert { 1.0 - *w } else { *w });
            let ring = Ring::new(index, &mut fan, &rest.positions, &mesh.positions, f64::from(weight.clamp(0.0, 1.0)))?;
            Some((index, ring))
        })
        .collect();
    let mut next = out.positions.clone();
    for _ in 0..iterations {
        for (index, ring) in &active {
            if let Some(target) = next.get_mut(*index) {
                *target = ring.step(&out.positions, *index, factor.into()).unwrap_or_else(|| ring.origin.as_vec3());
            }
        }
        std::mem::swap(&mut out.positions, &mut next);
    }
    out
}
