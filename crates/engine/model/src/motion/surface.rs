//! Self-intersection queries on a stable triangulation. Work in local
//! coordinates so that scene travel does not erase small surface details.
use super::*;
use crate::Mesh;

pub type Pair = (usize, usize);
pub type Triangles = Vec<[u32; 3]>;

pub fn topology(mesh: &Mesh) -> Result<Triangles, String> {
    if mesh.positions.is_empty()
        || mesh.positions.len() > 250_000
        || mesh.faces.len() > 250_000
        || mesh.faces.iter().map(Vec::len).sum::<usize>() > 1_000_000
    {
        return Err("choose a mesh with at most 250000 vertices and faces".into());
    }
    let ids: Triangles = mesh.triangles().into_iter().map(|(v, _)| v).collect();
    if ids.is_empty() || ids.len() > 250_000 {
        return Err("expected 1 to 250000 triangles".into());
    }
    Ok(ids)
}

fn vertices(points: &[Vec3], ids: [u32; 3]) -> Result<[Vec3; 3], String> {
    let [a, b, c] = ids.map(|i| points.get(i as usize).copied().filter(|p| p.is_finite()).ok_or("missing or non-finite vertex"));
    Ok([a?, b?, c?])
}

fn bounds([a, b, c]: [Vec3; 3]) -> (Vec3, Vec3) {
    (a.min(b).min(c), a.max(b).max(c))
}

// A proper crossing pierces a triangle between the endpoints of an edge.
// Coplanar patches and a shared vertex alone do not count.
fn pierces([a, b, c]: [Vec3; 3], from: Vec3, to: Vec3) -> bool {
    let ab = b - a;
    let ac = c - a;
    let d = to - from;
    let cross = d.cross(ac);
    let det = ab.dot(cross);
    if det.abs() <= f32::EPSILON * ab.length() * cross.length() {
        return false;
    }
    let q = from - a;
    let u = q.dot(cross) / det;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let n = q.cross(ab);
    let v = d.dot(n) / det;
    let t = ac.dot(n) / det;
    v >= 0. && u + v <= 1. && t > 0. && t < 1.
}

fn crosses(a: [Vec3; 3], [x, y, z]: [Vec3; 3]) -> bool {
    pierces(a, x, y) || pierces(a, y, z) || pierces(a, z, x)
}

pub fn intersections(triangles: &[[u32; 3]], points: &[Vec3]) -> Result<BTreeSet<Pair>, String> {
    let (low, high) = points.iter().fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let axis = match (high - low).max_position() {
        0 => Vec3::X,
        1 => Vec3::Y,
        _ => Vec3::Z,
    };
    let mut sweep = Vec::with_capacity(triangles.len());
    for (index, ids) in triangles.iter().enumerate() {
        let tri = vertices(points, *ids)?;
        let (lo, hi) = bounds(tri);
        sweep.push((lo.dot(axis), hi.dot(axis), index, ids, lo, hi, tri));
    }
    sweep.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut pairs = BTreeSet::new();
    let mut budget = 20_000_000usize;
    for (i, &(_, end, a, ai, lo, hi, va)) in sweep.iter().enumerate() {
        for &(start, _, b, bi, lower, upper, vb) in sweep.get(i + 1..).unwrap_or_default() {
            if start > end {
                break;
            }
            budget = budget.checked_sub(1).ok_or("too many overlapping bounds")?;
            if lo.cmpgt(upper).any() || lower.cmpgt(hi).any() || ai.iter().any(|v| bi.contains(v)) {
                continue;
            }
            if crosses(va, vb) || crosses(vb, va) {
                pairs.insert((a.min(b), a.max(b)));
                if pairs.len() > 100_000 {
                    return Err("too many intersecting triangles".into());
                }
            }
        }
    }
    Ok(pairs)
}

/// Keep unrelated vertices and pre-existing face pairs intact. Back off only
/// the vertices of newly crossing pairs. Refuse a still-invalid result.
pub fn protect(mesh: &Mesh, base: &[Vec3], delta: &mut [Vec3]) -> Result<(), String> {
    if base.len() != delta.len() || base.len() != mesh.positions.len() {
        return Err("surface topology changed".into());
    }
    let triangles = topology(mesh)?;
    let original = intersections(&triangles, base)?;
    let mut adjusted = delta.to_vec();
    for pass in 0..=8 {
        let points = base.iter().zip(&adjusted).map(|(p, d)| *p + *d).collect::<Vec<_>>();
        let pairs = intersections(&triangles, &points)?;
        let mut touched = BTreeSet::new();
        for &(a, b) in pairs.difference(&original) {
            for i in [a, b] {
                let face = triangles.get(i).ok_or("unknown triangle")?;
                touched.extend(face.iter().copied());
            }
        }
        if touched.is_empty() {
            delta.copy_from_slice(&adjusted);
            return Ok(());
        }
        for i in touched {
            let p = adjusted.get_mut(i as usize).ok_or("invalid vertex")?;
            *p *= if pass >= 5 { 0. } else { 0.5 };
        }
    }
    Err("the correction still folds the mesh, reduce its strength or widen the mask".into())
}

pub struct Contact {
    pub name: String,
    pub vertices: Vec<usize>,
    pub center: Vec<usize>,
    pub intervals: Vec<(f32, f32)>,
    pub drift: f32,
    pub at: Option<f32>,
    anchor: Option<Vec3>,
}

impl Contact {
    pub fn new(points: &[Vec3], name: String, region: &str, center: Option<&str>) -> Result<Self, String> {
        let selected = |formula| -> Result<Vec<usize>, String> {
            let ids = field(points, formula)?.into_iter().enumerate().filter_map(|(i, w)| (w > 0.).then_some(i)).collect::<Vec<_>>();
            if ids.is_empty() {
                return Err("empty contact region".into());
            }
            Ok(ids)
        };
        let vertices = selected(region)?;
        let center = match center {
            None => vertices.clone(),
            Some(expr) => selected(expr)?,
        };
        if !center.iter().all(|i| vertices.binary_search(i).is_ok()) {
            return Err("center must be inside its contact region".into());
        }
        Ok(Self { name, vertices, center, intervals: vec![], drift: 0., at: None, anchor: None })
    }
    fn center_point(&self, points: &[Vec3]) -> Result<Vec3, String> {
        let mut sum = glam::DVec3::ZERO;
        for i in &self.center {
            sum += points.get(*i).ok_or("invalid contact center")?.as_dvec3();
        }
        let p = (sum / self.center.len() as f64).as_vec3();
        if !p.is_finite() {
            return Err("invalid center".into());
        }
        Ok(p)
    }

    fn low(&self, points: &[Vec3]) -> Result<f32, String> {
        let mut low = f32::INFINITY;
        for i in &self.vertices {
            low = low.min(points.get(*i).ok_or("invalid contact vertex")?.z);
        }
        if !low.is_finite() {
            return Err("invalid contact region".into());
        }
        Ok(low)
    }

    /// The sole can roll. Use the centre for tangential motion and the lowest
    /// point for the vertical constraint, independently of which vertex it is.
    pub(super) fn sole(&self, scene: &Scene, id: Id) -> Result<Vec3, String> {
        let object = scene.object(id).map_err(|e| e.to_string())?;
        let base = object.mesh().ok_or("expected a mesh")?;
        let mesh = object.evaluated_mesh(scene).ok_or("cannot evaluate the contact mesh")?;
        if base.positions.len() != mesh.positions.len() || base.faces != mesh.faces {
            return Err("contact needs stable topology".into());
        }
        let world = scene.world_matrix(id).map_err(|e| e.to_string())?;
        let points = mesh.positions.iter().map(|p| world.transform_point3(*p)).collect::<Vec<_>>();
        let mut p = self.center_point(&points)?;
        p.z = self.low(&points)?;
        Ok(p)
    }

    fn sample(&mut self, points: &[Vec3], frame: f32, floor: f32, threshold: f32) -> Result<(), String> {
        if (self.low(points)? - floor).abs() > threshold {
            self.anchor = None;
            return Ok(());
        }
        let p = self.center_point(points)?;
        if let Some(anchor) = self.anchor {
            if let Some(last) = self.intervals.last_mut() {
                last.1 = frame;
            }
            let distance = p.distance(anchor);
            if distance > self.drift {
                self.drift = distance;
                self.at = Some(frame);
            }
        } else {
            self.anchor = Some(p);
            self.intervals.push((frame, frame));
        }
        Ok(())
    }
}

pub struct Inspection {
    pub samples: usize,
    pub triangles: usize,
    pub baseline: usize,
    pub added: BTreeSet<Pair>,
    pub first: Option<f32>,
    pub minimum: f32,
    pub clearance: Vec<(Id, f32, f32)>,
    pub contacts: Vec<Contact>,
}

pub struct Sampling {
    pub start: i32,
    pub end: i32,
    pub samples: u32,
    pub floor: f32,
    pub threshold: f32,
}

impl Sampling {
    pub fn inspect(&self, scene: &Scene, id: Id, mut contacts: Vec<Contact>, obstacles: &[Id]) -> Result<Inspection, String> {
        let span = span(self.start, self.end)?;
        if !(1..=16).contains(&self.samples)
            || !self.floor.is_finite()
            || !self.threshold.is_finite()
            || self.threshold < 0.
            || obstacles.len() > 16
            || contacts.len() > 16
        {
            return Err("invalid floor, threshold, samples or number of regions or obstacles".into());
        }
        let count = (span - 1) * self.samples as usize + 1;
        let base = scene.object(id).map_err(|e| e.to_string())?.mesh().ok_or("expected mesh")?;
        let triangles = topology(base)?;
        if count > 4096 || count.saturating_mul(triangles.len()).saturating_mul(obstacles.len() + 1) > 70_000_000 {
            return Err("too many samples for this mesh".into());
        }
        let mut sample = scene.clone();
        let mut baseline = BTreeSet::new();
        let mut added = BTreeSet::new();
        let mut first = None;
        let mut minimum = f32::INFINITY;
        let mut clearance = obstacles.iter().map(|id| (*id, f32::INFINITY, 0.)).collect::<Vec<_>>();
        for i in 0..count {
            let t = self.start as f32 + i as f32 / self.samples as f32;
            sample.go_to_frame(t);
            let mesh = sample.object(id).map_err(|e| e.to_string())?.evaluated_mesh(&sample).ok_or("cannot evaluate mesh")?;
            if mesh.positions.len() != base.positions.len() || mesh.faces != base.faces {
                return Err("motion inspection requires stable mesh topology".into());
            }
            let pairs = intersections(&triangles, &mesh.positions)?;
            if i == 0 {
                baseline = pairs;
            } else {
                added.extend(pairs.difference(&baseline).copied());
                if added.len() > 100_000 {
                    return Err("too many new intersecting pairs".into());
                }
                if !added.is_empty() {
                    first.get_or_insert(t);
                }
            }
            let world = sample.world_matrix(id).map_err(|e| e.to_string())?;
            let points = mesh.positions.iter().map(|p| world.transform_point3(*p)).collect::<Vec<_>>();
            for p in &points {
                if !p.is_finite() {
                    return Err("non-finite sample".into());
                }
                minimum = minimum.min(p.z - self.floor);
            }
            for c in &mut contacts {
                c.sample(&points, t, self.floor, self.threshold)?;
            }
            for (other, best, at) in &mut clearance {
                let obstacle = sample.object(*other).map_err(|e| e.to_string())?.evaluated_mesh(&sample).ok_or("obstacle needs a mesh")?;
                let b = obstacle.bounds(sample.world_matrix(*other).map_err(|e| e.to_string())?);
                if !b.min.is_finite() || !b.max.is_finite() {
                    return Err("invalid obstacle bounds".into());
                }
                let mut low = b.min;
                low.z = low.z.min(self.floor);
                for tri in &triangles {
                    let (min, max) = bounds(vertices(&points, *tri)?);
                    let distance = (low - max).max(min - b.max).max(Vec3::ZERO).length();
                    if distance < *best {
                        *best = distance;
                        *at = t;
                    }
                }
            }
        }
        Ok(Inspection { samples: count, triangles: triangles.len(), baseline: baseline.len(), added, first, minimum, clearance, contacts })
    }
}
