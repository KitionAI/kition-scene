//! The normals a mesh's corners get from its marks: faces that are flat, edges that are sharp, and
//! normals set by hand or brought from another model. Around a vertex, the faces that meet over
//! smooth edges are a fan and share one normal, the mean of theirs by how wide each is there. A
//! hand-set normal is kept as two numbers in the fan's own frame: how far it leans from the
//! shared normal, as a part of how far the fan's edges do on average, and which way round, as a
//! part of the way from the fan's first edge to its last.

use std::f32::consts::{PI, TAU};

use kition_scene_model::glam::Vec3;

/// The marks of a mesh, each with an entry per face, edge or corner, or empty where it has none.
#[derive(Default)]
pub struct Marks {
    pub flat_faces: Vec<bool>,
    pub sharp_edges: Vec<bool>,
    pub set: Set,
}

/// Normals set by hand, by corner.
#[derive(Default)]
pub enum Set {
    #[default]
    None,
    /// In the fan's frame.
    Leaning(Vec<[i16; 2]>),
    /// As they are.
    Free(Vec<Vec3>),
}

/// A mesh as its corners: `faces` are where each face's begin and the last one's end, `vertices`
/// and `edges` what each corner's vertex is and the edge to the next.
pub struct Corners<'a> {
    pub positions: &'a [Vec3],
    pub faces: &'a [u32],
    pub vertices: &'a [u32],
    pub edges: &'a [u32],
}

/// Beyond this cosine an edge lies along the normal, and the fan has no frame.
const ALONG: f32 = 0.9999;

const NONE: u32 = u32::MAX;

struct Fans<'a> {
    mesh: &'a Corners<'a>,
    /// Each corner's face, and the corners after and before it there.
    face: Vec<u32>,
    next: Vec<u32>,
    previous: Vec<u32>,
    /// The two corners whose edge each smooth edge is; none for a sharp one.
    pairs: Vec<Option<[u32; 2]>>,
}

fn at<T: Copy + Default>(list: &[T], index: u32) -> T {
    list.get(index as usize).copied().unwrap_or_default()
}

/// Every corner's normal, in face order.
pub fn corner_normals(mesh: &Corners<'_>, edges: usize, marks: &Marks) -> Vec<Vec3> {
    let count = mesh.vertices.len();
    if let Set::Free(normals) = &marks.set {
        return (0..count).map(|corner| normals.get(corner).copied().unwrap_or(Vec3::Z).normalize_or(Vec3::Z)).collect();
    }
    let mut fans = Fans { mesh, face: vec![0; count], next: vec![0; count], previous: vec![0; count], pairs: vec![None; edges] };
    let mut flat = Vec::with_capacity(mesh.faces.len());
    for (number, window) in (0u32..).zip(mesh.faces.windows(2)) {
        let [start, end] = window else { continue };
        let mut normal = Vec3::ZERO;
        for corner in *start..*end {
            let after = if corner + 1 == *end { *start } else { corner + 1 };
            let put = |list: &mut Vec<u32>, index: u32, value| list.get_mut(index as usize).into_iter().for_each(|slot| *slot = value);
            put(&mut fans.face, corner, number);
            put(&mut fans.next, corner, after);
            put(&mut fans.previous, after, corner);
            normal += fans.position(corner).cross(fans.position(after));
        }
        flat.push(normal.normalize_or(Vec3::Z));
    }
    // Smooth where exactly two faces meet that go round the same way.
    let mut users = vec![(0u32, [0u32; 2]); edges];
    for (corner, edge) in (0u32..).zip(mesh.edges) {
        if let Some((count, corners)) = users.get_mut(*edge as usize) {
            if let Some(slot) = corners.get_mut(*count as usize) {
                *slot = corner;
            }
            *count += 1;
        }
    }
    let is_flat = |face: u32| at(&marks.flat_faces, face);
    for (edge, (count, pair)) in (0u32..).zip(users) {
        let [a, b] = pair;
        let smooth = count == 2
            && at(mesh.vertices, a) != at(mesh.vertices, b)
            && !at(&marks.sharp_edges, edge)
            && !is_flat(at(&fans.face, a))
            && !is_flat(at(&fans.face, b));
        if let Some(slot) = fans.pairs.get_mut(edge as usize) {
            *slot = smooth.then_some(pair);
        }
    }
    let mut out = vec![None; count];
    let mut fan = Vec::new();
    for corner in (0u32..).take(count) {
        if out.get(corner as usize).is_none_or(Option::is_some) {
            continue;
        }
        let face = at(&fans.face, corner);
        if is_flat(face) {
            fan.clear();
            fan.push(corner);
        } else {
            let ring = fans.around(corner, &mut fan);
            let shared = fans.shared(&fan, &flat);
            let normal = match &marks.set {
                Set::Leaning(set) => fans.leaning(&fan, ring, shared, set),
                _ => shared,
            };
            for corner in &fan {
                out.get_mut(*corner as usize).into_iter().for_each(|slot| *slot = Some(normal));
            }
            continue;
        }
        out.get_mut(corner as usize).into_iter().for_each(|slot| *slot = flat.get(face as usize).copied());
    }
    out.into_iter().map(|normal| normal.unwrap_or(Vec3::Z)).collect()
}

impl Fans<'_> {
    fn position(&self, corner: u32) -> Vec3 {
        at(self.mesh.positions, at(self.mesh.vertices, corner))
    }

    /// The way from a corner's vertex to that of `other`.
    fn way(&self, corner: u32, other: u32) -> Vec3 {
        (self.position(other) - self.position(corner)).normalize_or_zero()
    }

    /// The corner of the same vertex in the face over the edge to the next vertex, or over the
    /// one from the previous, when that edge is smooth.
    fn over(&self, corner: u32, back: bool) -> Option<u32> {
        let along = if back { at(&self.previous, corner) } else { corner };
        let [a, b] = (*self.pairs.get(at(self.mesh.edges, along) as usize)?)?;
        let other = if a == along { b } else { a };
        Some(if back { other } else { at(&self.next, other) })
    }

    /// The corners of the fan `corner` is in, from its first edge on; whether it goes all round.
    fn around(&self, corner: u32, fan: &mut Vec<u32>) -> bool {
        fan.clear();
        // Back to where the fan begins.
        let limit = self.mesh.vertices.len();
        let mut first = corner;
        let mut lowest = corner;
        for _ in 0..limit {
            match self.over(first, false) {
                Some(before) if before == corner => {
                    // It goes round: it begins at its lowest corner.
                    let mut now = lowest;
                    for _ in 0..limit {
                        fan.push(now);
                        now = self.over(now, true).unwrap_or(lowest);
                        if now == lowest {
                            break;
                        }
                    }
                    return fan.len() > 1;
                }
                Some(before) => first = before,
                None => break,
            }
            lowest = lowest.min(first);
        }
        let mut now = Some(first);
        while let Some(corner) = now.filter(|_| fan.len() < limit) {
            fan.push(corner);
            now = self.over(corner, true);
        }
        false
    }

    /// The mean normal of the fan's faces, by the angle each has there.
    fn shared(&self, fan: &[u32], flat: &[Vec3]) -> Vec3 {
        let own = |corner: u32| flat.get(at(&self.face, corner) as usize).copied().unwrap_or(Vec3::Z);
        let sum: Vec3 = fan
            .iter()
            .map(|corner| own(*corner) * angle(self.way(*corner, at(&self.next, *corner)).dot(self.way(*corner, at(&self.previous, *corner)))))
            .sum();
        sum.try_normalize().unwrap_or_else(|| own(fan.first().copied().unwrap_or(NONE)))
    }

    /// The normal set for a fan whose faces share `normal`.
    fn leaning(&self, fan: &[u32], ring: bool, normal: Vec3, set: &[[i16; 2]]) -> Vec3 {
        let (Some(first), Some(last)) = (fan.first(), fan.last()) else { return normal };
        // Corners of one fan that were given different numbers get their mean.
        let mean = |part: usize| {
            let sum: i64 =
                fan.iter().map(|corner| set.get(*corner as usize).and_then(|set| set.get(part)).map_or(0, |value| i64::from(*value))).sum();
            (sum / fan.len() as i64) as f32 / 32767.0
        };
        let (lean, turn) = (mean(0), mean(1));
        if lean == 0.0 && turn == 0.0 {
            return normal;
        }
        let begin = self.way(*first, at(&self.next, *first));
        let end = if ring { begin } else { self.way(*last, at(&self.previous, *last)) };
        if begin.dot(normal).abs() >= ALONG || end.dot(normal).abs() >= ALONG {
            return normal;
        }
        // All the fan's edges: the first, and the one after each corner but where that is the first.
        let edges =
            std::iter::once(begin).chain(fan.iter().take(fan.len() - usize::from(ring)).map(|corner| self.way(*corner, at(&self.previous, *corner))));
        let (count, sum) = edges.fold((0.0f32, 0.0f32), |(count, sum), edge| (count + 1.0, sum + angle(edge.dot(normal))));
        let level = |edge: Vec3| (edge - normal * edge.dot(normal)).normalize_or_zero();
        let along = level(begin);
        let across = normal.cross(along).normalize_or_zero();
        let toward = level(end);
        let wide = match along.dot(toward) {
            cos if cos >= ALONG => TAU,
            cos if across.dot(toward) >= 0.0 => angle(cos),
            cos => TAU - angle(cos),
        };
        // Below zero, a number is a part of the rest of the full turn.
        let part = |value: f32, whole: f32| value * if value > 0.0 { whole } else { TAU - whole };
        let (sin, cos) = part(lean, sum / count).sin_cos();
        let (up, right) = part(turn, wide).sin_cos();
        (normal * cos + (along * right + across * up) * sin).normalize_or(normal)
    }
}

fn angle(cos: f32) -> f32 {
    if cos.is_finite() { cos.clamp(-1.0, 1.0).acos() } else { PI / 2.0 }
}
