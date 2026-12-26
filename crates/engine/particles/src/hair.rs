//! Hair: parent strands rooted on the surface (along the normal plus any emitter velocity), child
//! strands round or between them, and the grooming brushes of Particle Edit mode. Strands are
//! points root first, in the emitter object's own space.

mod binding;
mod roots;

pub use binding::bound_strands;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::rng;
use crate::settings::{Children, Kind, ParticleSystem};
use crate::surface::{self, Start, Surface};

/// One strand: its points, root first.
pub type Strand = Vec<Vec3>;

/// The parent strands' roots and normals, from the seed.
pub fn roots(system: &ParticleSystem, surface: &Surface) -> Vec<Start> {
    if system.kind != Kind::Hair {
        return Vec::new();
    }
    surface::starts(surface, system.emit_from, system.distribution, system.count, system.seed)
}

/// Apply the length group to the entire displacement, preserving the lean of short hairs.
fn straight(start: Start, system: &ParticleSystem) -> Strand {
    let length = system.hair_length * start.length_scale;
    let lean = system.object_velocity * (ParticleSystem::HAIR_GROWTH_SECONDS * start.length_scale);
    let steps = system.segments.max(1) as f32;
    (0..=system.segments).map(|step| start.position + start.normal * (length * step as f32 / steps) + lean * (step as f32 / steps)).collect()
}

/// The parent strands: groomed ones when the system has them, else straight from the roots.
pub fn parents(system: &ParticleSystem, surface: &Surface) -> Vec<Strand> {
    if system.kind != Kind::Hair {
        return Vec::new();
    }
    if !system.groomed.is_empty() {
        return system.groomed.clone();
    }
    roots(system, surface).into_iter().map(|start| straight(start, system)).collect()
}

// Random channels.
const CHILD_ANGLE: u32 = 40;
const CHILD_RADIUS: u32 = 41;
const CHILD_SEED: u32 = 0x5EED;

/// Per-strand emitter coordinates in the same order as [`visible`]. Replay the
/// deterministic face samples on the binding surface, never on the displaced tips.
pub fn root_uvs(system: &ParticleSystem, surface: &Surface, corners: &[[Vec2; 3]]) -> Vec<Vec2> {
    if system.emit_from != crate::settings::EmitFrom::Faces || corners.len() != surface.triangles.len() {
        return Vec::new();
    }
    let sample = |distribution, count, seed| {
        surface.indexed_face_samples(distribution, count, seed).filter_map(|(index, u, v)| {
            let [a, b, c] = *corners.get(index)?;
            let [w, u, v] = surface::barycentric(u, v);
            Some(a * w + b * u + c * v)
        })
    };
    let guides: Vec<_> = sample(system.distribution, system.count, system.seed).collect();
    if guides.is_empty() || (!system.groomed.is_empty() && system.groomed.len() != guides.len()) {
        return Vec::new();
    }
    let per = system.child_count as usize;
    if system.children == Children::None || per == 0 {
        return guides;
    }
    let mut out = if system.show_parents { guides.clone() } else { Vec::new() };
    match system.children {
        Children::None => {}
        Children::Simple => out.extend(guides.into_iter().flat_map(|uv| std::iter::repeat_n(uv, per))),
        Children::Interpolated => {
            let count = u32::try_from(guides.len() * per).unwrap_or(u32::MAX);
            out.extend(sample(crate::settings::Distribution::Random, count, system.seed ^ CHILD_SEED));
        }
    }
    out
}

/// Two directions across `normal`.
fn across(normal: Vec3) -> (Vec3, Vec3) {
    let normal = if normal == Vec3::ZERO { Vec3::Z } else { normal.normalize() };
    normal.any_orthonormal_pair()
}

/// A jittered cell supplies a shared lateral target for nearby roots. Work
/// in local space so the pattern stays with the emitter as it moves.
fn cluster(root: Vec3, scale: f32, seed: u32) -> Vec3 {
    let size = scale.max(1e-6);
    let point = (root / size).clamp(Vec3::splat(-1e9), Vec3::splat(1e9));
    let cell = point.floor();
    let within = point - cell;
    let base = cell.as_ivec3();
    let mut nearest = Vec3::splat(2.);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let step = glam::IVec3::new(x, y, z);
                let [i, j, k] = (base + step).as_uvec3().to_array();
                let index = i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663) ^ k.wrapping_mul(83_492_791);
                let jitter = Vec3::new(rng::unit(seed, index, 78), rng::unit(seed, index, 79), rng::unit(seed, index, 80));
                let offset = step.as_vec3() + Vec3::splat(0.15) + jitter * 0.7 - within;
                if offset.length_squared() < nearest.length_squared() {
                    nearest = offset;
                }
            }
        }
    }
    nearest * size
}

/// Guide attraction grows from zero at the root to the requested fraction at the tip.
/// Seed the whole displacement once per strand so it stays attached as the surface moves.
fn shape_child(system: &ParticleSystem, index: u32, guide: &[Vec3], child: &mut [Vec3], growth: f32) {
    let Some(&root) = child.first() else { return };
    let scale = if system.child_length_factor < 1. && rng::unit(system.seed ^ CHILD_SEED, index, 45) >= system.child_length_threshold {
        system.child_length_factor
    } else {
        1.
    };
    if system.clump == 0. && system.tip_spread == 0. && system.strand_roughness == 0. && scale == 1. {
        return;
    }
    let jitter = rng::direction(system.seed ^ CHILD_SEED, index, 42) * (system.tip_spread * rng::unit(system.seed ^ CHILD_SEED, index, 44).sqrt());
    let steps = child.len().saturating_sub(1).max(1) as f32;
    let attraction = (-2. * system.clump_shape).exp2();
    let sideways = if system.clump_noise_scale > 0. && system.clump > 0. {
        let axis = child.last().copied().unwrap_or(root) - root;
        let offset = cluster(root, system.clump_noise_scale, system.seed);
        let unit = axis.normalize_or_zero();
        // Deflect across the direction of growth instead of stretching the
        // strand along it. A very large patch cannot drag a short tip away.
        (offset - unit * unit.dot(offset)).clamp_length_max(axis.length())
    } else {
        Vec3::ZERO
    };
    let field = |p: Vec3| {
        let at = (p / system.roughness_scale.max(1e-6)).clamp(Vec3::splat(-1e9), Vec3::splat(1e9));
        crate::effector::noise_vector(at, system.seed)
    };
    let bend = (system.strand_roughness > 0.).then(|| {
        // Reduce the influence of a coherent bend when a long strand
        // spans several independent regions of the field.
        let span = child.last().copied().unwrap_or(root).distance(root) / system.roughness_scale.max(1e-6);
        (field(root), system.strand_roughness / (1. + span * span).sqrt())
    });
    for (step, (point, target)) in child.iter_mut().zip(guide).enumerate().skip(1) {
        let t = step as f32 / steps;
        let pull = system.clump * growth * t.powf(attraction);
        *point = point.lerp(*target + sideways, pull) + jitter * (growth * t.powf(system.tip_shape));
        if let Some((anchor, amplitude)) = bend {
            // A constant field translates the whole lock, so it should not
            // bend it. Take only the deflection relative to the anchored root.
            *point += (field(*point) - anchor) * amplitude;
        }
        if scale < 1. {
            *point = root.lerp(*point, scale);
        }
    }
}

/// The child strands of `parents` (which grew from `starts`).
pub fn children(system: &ParticleSystem, surface: &Surface, starts: &[Start], parents: &[Strand]) -> Vec<Strand> {
    children_on(system, surface, starts, parents, None)
}

fn children_on(system: &ParticleSystem, surface: &Surface, starts: &[Start], parents: &[Strand], rest: Option<&Surface>) -> Vec<Strand> {
    let per = system.child_count as usize;
    match system.children {
        Children::None => Vec::new(),
        Children::Simple => {
            let mut out = Vec::with_capacity(parents.len() * per);
            for (parent_index, parent) in parents.iter().enumerate() {
                let normal = starts.get(parent_index).map_or(Vec3::Z, |start| start.normal);
                let (u, v) = across(normal);
                for child in 0..per {
                    let index = u32::try_from(parent_index * per + child).unwrap_or(u32::MAX);
                    let angle = rng::unit(system.seed ^ CHILD_SEED, index, CHILD_ANGLE) * std::f32::consts::TAU;
                    let radius = system.child_radius * rng::unit(system.seed ^ CHILD_SEED, index, CHILD_RADIUS).sqrt();
                    let offset = (u * angle.cos() + v * angle.sin()) * radius;
                    let mut strand: Strand = parent.iter().map(|point| *point + offset).collect();
                    shape_child(system, index, parent, &mut strand, 1.);
                    out.push(strand);
                }
            }
            out
        }
        Children::Interpolated => {
            if parents.is_empty() {
                return Vec::new();
            }
            let count = u32::try_from(parents.len() * per).unwrap_or(u32::MAX);
            let tree = match rest {
                Some(mesh) => roots::Roots::from_starts(&roots(system, mesh)),
                None => roots::Roots::new(parents),
            };
            let seed = system.seed ^ CHILD_SEED;
            let random = crate::settings::Distribution::Random;
            let samples: Box<dyn Iterator<Item = (Start, Vec3)> + '_> = match rest {
                Some(mesh) => Box::new(
                    mesh.face_samples(random, count, seed)
                        .map(|(face, u, v)| (surface.on_triangle(face, u, v), mesh.on_triangle(face, u, v).position)),
                ),
                None => Box::new(surface::starts(surface, system.emit_from, random, count, seed).into_iter().map(|s| (s, s.position))),
            };
            samples
                .enumerate()
                .map(|(index, (start, query))| {
                    // Look up the same guides even when two moving patches touch.
                    let nearest = tree.nearest(query);
                    let weights: Vec<(f32, usize)> = nearest.iter().map(|(distance, index)| (1.0 / (distance.sqrt() + 1e-4), *index)).collect();
                    let total: f32 = weights.iter().map(|(weight, _)| weight).sum();
                    // On a painted, unsimulated coat the guides supply direction.
                    // Length belongs to the child root, even across a sharp edge.
                    // A groom or simulation already owns the guide lengths.
                    let painted = !surface.lengths.is_empty() && system.groomed.is_empty() && system.dynamics.is_none();
                    let growth = if painted { start.length_scale } else { 1. };
                    let points = system.segments as usize + 1;
                    let displacement = start.normal * system.hair_length + system.object_velocity * ParticleSystem::HAIR_GROWTH_SECONDS;
                    let step_length = displacement.length() * growth / system.segments.max(1) as f32;
                    let mut strand: Strand = (0..points)
                        .map(|step| {
                            let offset = weights
                                .iter()
                                .filter_map(|(weight, index)| {
                                    let parent = parents.get(*index)?;
                                    Some((*parent.get(step)? - *parent.first()?) * (*weight / total.max(1e-9)))
                                })
                                .sum::<Vec3>();
                            let offset =
                                if painted { offset.normalize_or(displacement.normalize_or_zero()) * (step as f32 * step_length) } else { offset };
                            start.position + offset
                        })
                        .collect();
                    if let Some(guide) = nearest.first().and_then(|&(_, id)| parents.get(id)) {
                        shape_child(system, index as u32, guide, &mut strand, growth);
                    }
                    strand
                })
                .collect()
        }
    }
}

/// Every strand the system shows: parents, then children.
pub fn strands(system: &ParticleSystem, surface: &Surface) -> Vec<Strand> {
    let starts = roots(system, surface);
    let parents = parents(system, surface);
    visible(system, surface, &starts, parents)
}

/// A system without children always shows its guides. Hidden guides still participate
/// in interpolation, grooming and simulation.
pub fn visible(system: &ParticleSystem, surface: &Surface, starts: &[Start], parents: Vec<Strand>) -> Vec<Strand> {
    visible_on(system, surface, starts, parents, None)
}

fn visible_on(system: &ParticleSystem, surface: &Surface, starts: &[Start], mut parents: Vec<Strand>, rest: Option<&Surface>) -> Vec<Strand> {
    let children = children_on(system, surface, starts, &parents, rest);
    if !system.show_parents && !children.is_empty() {
        return children;
    }
    parents.extend(children);
    parents
}

/// A strand's length.
pub fn length(strand: &[Vec3]) -> f32 {
    strand.windows(2).map(|pair| if let [a, b] = pair { a.distance(*b) } else { 0.0 }).sum()
}

/// The grooming brushes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroomBrush {
    /// Drags strands along with the pointer, keeping their lengths.
    #[default]
    Comb,
    /// Shortens strands to where the brush touches them.
    Cut,
    /// Grows (or, subtracting, shrinks) strands.
    Length,
    /// Raises strands towards their root's normal.
    Puff,
    /// Evens out bends.
    Smooth,
}

impl GroomBrush {
    pub const ALL: [(&'static str, GroomBrush); 5] =
        [("comb", Self::Comb), ("cut", Self::Cut), ("length", Self::Length), ("puff", Self::Puff), ("smooth", Self::Smooth)];

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|(_, brush)| *brush == self).map_or("comb", |(id, _)| id)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|(name, _)| *name == id).map(|(_, brush)| *brush)
    }
}

/// One dab of a grooming brush. Distances are measured where the caller says points show
/// (`to_screen`, pixels); `drag` is the pointer's move this dab in the strands' own space.
pub struct GroomDab<'a> {
    pub brush: GroomBrush,
    pub strength: f32,
    pub radius: f32,
    pub center: (f32, f32),
    pub drag: Vec3,
    /// Length and puff the other way.
    pub subtract: bool,
    pub to_screen: &'a dyn Fn(Vec3) -> Option<(f32, f32)>,
    /// Each strand's root normal (for puff).
    pub normals: &'a [Vec3],
}

impl GroomDab<'_> {
    /// How much the brush holds `point`, 0 to 1 (a smooth falloff to its edge).
    fn weight(&self, point: Vec3) -> f32 {
        let Some((x, y)) = (self.to_screen)(point) else { return 0.0 };
        let distance = (x - self.center.0).hypot(y - self.center.1) / self.radius.max(1e-3);
        if distance >= 1.0 {
            return 0.0;
        }
        let t = 1.0 - distance;
        t * t * (3.0 - 2.0 * t)
    }
}

/// Rebuilds `strand` from its root along its current directions with `lengths` per segment.
fn relength(strand: &mut [Vec3], lengths: &[f32]) {
    let original: Vec<Vec3> = strand.to_vec();
    for step in 1..strand.len() {
        let direction = match (original.get(step), original.get(step - 1)) {
            (Some(here), Some(before)) => (*here - *before).normalize_or_zero(),
            _ => Vec3::ZERO,
        };
        let previous = strand.get(step - 1).copied().unwrap_or(Vec3::ZERO);
        if let Some(point) = strand.get_mut(step) {
            *point = previous + direction * lengths.get(step - 1).copied().unwrap_or(0.0);
        }
    }
}

fn segment_lengths(strand: &[Vec3]) -> Vec<f32> {
    strand.windows(2).map(|pair| if let [a, b] = pair { a.distance(*b) } else { 0.0 }).collect()
}

/// Resamples `strand` to the same number of points along its first `share` (0 to 1) of length.
fn shorten(strand: &mut Strand, share: f32) {
    let total = length(strand);
    if total <= 0.0 || strand.len() < 2 {
        return;
    }
    let target = total * share.clamp(0.0, 1.0);
    let original = strand.clone();
    let steps = strand.len() - 1;
    for step in 1..=steps {
        let want = target * step as f32 / steps as f32;
        let mut walked = 0.0;
        let mut placed = original.last().copied().unwrap_or(Vec3::ZERO);
        for pair in original.windows(2) {
            let [a, b] = pair else { continue };
            let piece = a.distance(*b);
            if walked + piece >= want {
                let t = if piece > 0.0 { (want - walked) / piece } else { 0.0 };
                placed = a.lerp(*b, t);
                break;
            }
            walked += piece;
        }
        if let Some(point) = strand.get_mut(step) {
            *point = placed;
        }
    }
}

/// Applies a dab to `strands`; answers how many strands it changed.
pub fn groom(strands: &mut [Strand], dab: &GroomDab<'_>) -> usize {
    let mut touched = 0;
    for (index, strand) in strands.iter_mut().enumerate() {
        let weights: Vec<f32> = strand.iter().map(|point| dab.weight(*point)).collect();
        if weights.iter().skip(1).all(|weight| *weight <= 0.0) {
            continue;
        }
        touched += 1;
        let lengths = segment_lengths(strand);
        let points = strand.len();
        match dab.brush {
            GroomBrush::Comb => {
                for step in 1..points {
                    let weight = weights.get(step).copied().unwrap_or(0.0) * dab.strength;
                    if let Some(point) = strand.get_mut(step) {
                        *point += dab.drag * weight;
                    }
                }
                relength(strand, &lengths);
            }
            GroomBrush::Cut => {
                // Cut at the first point the brush holds (never the root).
                if let Some(first) = (1..points).find(|step| weights.get(*step).copied().unwrap_or(0.0) > 0.0) {
                    let up_to: f32 = lengths.iter().take(first.saturating_sub(1)).sum();
                    let total: f32 = lengths.iter().sum();
                    let keep = if total > 0.0 { (up_to / total).max(0.05) } else { 1.0 };
                    shorten(strand, keep.max(1.0 - dab.strength).min(1.0));
                }
            }
            GroomBrush::Length => {
                let most = weights.iter().copied().fold(0.0f32, f32::max);
                let factor = 1.0 + 0.1 * dab.strength * most * if dab.subtract { -1.0 } else { 1.0 };
                let scaled: Vec<f32> = lengths.iter().map(|piece| piece * factor.max(0.05)).collect();
                relength(strand, &scaled);
            }
            GroomBrush::Puff => {
                let normal = dab.normals.get(index).copied().unwrap_or(Vec3::Z);
                let normal = if dab.subtract { -normal } else { normal };
                let original = strand.clone();
                for step in 1..points {
                    let weight = (weights.get(step).copied().unwrap_or(0.0) * dab.strength * 0.3).min(1.0);
                    let (Some(here), Some(before)) = (original.get(step), original.get(step - 1)) else { continue };
                    let direction = (*here - *before).normalize_or_zero().lerp(normal, weight).normalize_or_zero();
                    if let Some(point) = strand.get_mut(step) {
                        *point = *before + direction;
                    }
                }
                relength(strand, &lengths);
            }
            GroomBrush::Smooth => {
                let original = strand.clone();
                for step in 1..points.saturating_sub(1) {
                    let weight = weights.get(step).copied().unwrap_or(0.0) * dab.strength * 0.5;
                    let (Some(before), Some(here), Some(after)) = (original.get(step - 1), original.get(step), original.get(step + 1)) else {
                        continue;
                    };
                    if let Some(point) = strand.get_mut(step) {
                        *point = here.lerp((*before + *after) * 0.5, weight);
                    }
                }
                relength(strand, &lengths);
            }
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere_like() -> Surface {
        // An octahedron: closed, normals outwards.
        let positions = vec![Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
        let triangles = vec![[0, 2, 4], [2, 1, 4], [1, 3, 4], [3, 0, 4], [2, 0, 5], [1, 2, 5], [3, 1, 5], [0, 3, 5]];
        Surface { normals: positions.clone(), positions, triangles, weights: Vec::new(), lengths: Vec::new() }
    }

    fn hair() -> ParticleSystem {
        let mut system = ParticleSystem::new("Hair", Kind::Hair);
        system.count = 200;
        system
    }

    #[test]
    fn strands_grow_along_the_normals_at_their_length() {
        let system = hair();
        let all = strands(&system, &sphere_like());
        assert_eq!(all.len(), 200);
        for strand in &all {
            assert_eq!(strand.len(), 6);
            assert!((length(strand) - 4.0).abs() < 1e-4);
        }
    }

    #[test]
    fn strand_lengths_interpolate_the_vertex_group_at_each_root() {
        let mut surface = sphere_like();
        surface.lengths = surface.positions.iter().map(|p| (p.x + 1.) * 0.5).collect();
        for strand in parents(&hair(), &surface) {
            let x = strand.first().map_or(f32::NAN, |p| p.x);
            assert!((length(&strand) - 2. * (1. + x)).abs() < 1e-5);
        }
    }

    #[test]
    fn interpolated_child_length_follows_each_root_even_when_guides_are_sparse() {
        let mut surface = sphere_like();
        surface.normals.fill(Vec3::Z);
        surface.lengths = surface.positions.iter().map(|p| (p.x + 1.) * 0.5).collect();
        let mut system = hair();
        system.count = 3;
        system.children = Children::Interpolated;
        system.show_parents = false;
        let all = strands(&system, &surface);
        assert_eq!(all.len(), 30);
        for strand in all {
            let x = strand.first().map_or(f32::NAN, |p| p.x);
            assert!((length(&strand) - 2. * (1. + x)).abs() < 1e-5);
        }
        surface.lengths.fill(0.);
        system.clump = 0.8;
        system.tip_spread = 0.1;
        system.strand_roughness = 0.05;
        let bare = strands(&system, &surface);
        assert_eq!(bare.len(), 30);
        assert!(bare.iter().all(|strand| length(strand) == 0.));
    }

    #[test]
    fn children_follow_their_parents() {
        let mut system = hair();
        system.children = Children::Simple;
        assert_eq!(strands(&system, &sphere_like()).len(), 200 * 11);
        system.children = Children::Interpolated;
        let all = strands(&system, &sphere_like());
        assert_eq!(all.len(), 200 * 11);
        assert!(all.iter().skip(200).all(|strand| strand.len() == 6));
    }

    #[test]
    fn combing_bends_strands_and_keeps_their_length() {
        let system = hair();
        let surface = sphere_like();
        let mut groomed = parents(&system, &surface);
        let normals: Vec<Vec3> = roots(&system, &surface).iter().map(|start| start.normal).collect();
        // Seen from above: x, y are pixels.
        let to_screen = |point: Vec3| Some((point.x * 100.0, point.y * 100.0));
        let dab = GroomDab {
            brush: GroomBrush::Comb,
            strength: 1.0,
            radius: 1000.0,
            center: (0.0, 0.0),
            drag: Vec3::X * 0.5,
            subtract: false,
            to_screen: &to_screen,
            normals: &normals,
        };
        let before = groomed.clone();
        assert_eq!(groom(&mut groomed, &dab), 200);
        assert_ne!(groomed, before);
        for (old, new) in before.iter().zip(&groomed) {
            assert!((length(old) - length(new)).abs() < 1e-3);
            assert_eq!(old.first(), new.first(), "roots stay");
        }
        let cut = GroomDab { brush: GroomBrush::Cut, ..dab };
        groom(&mut groomed, &cut);
        assert!(groomed.iter().all(|strand| length(strand) < 4.0));
    }
}
