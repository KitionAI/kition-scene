//! A bounding volume hierarchy over triangles, built with binned surface-area heuristics and
//! walked without recursion.

use glam::Vec3;
use kition_scene_model::parallel::{self, GRAIN};

/// One triangle as the intersection test wants it.
#[derive(Debug, Clone, Copy)]
pub struct Triangle {
    pub a: Vec3,
    pub edge1: Vec3,
    pub edge2: Vec3,
}

impl Triangle {
    pub fn new(a: Vec3, b: Vec3, c: Vec3) -> Self {
        Self { a, edge1: b - a, edge2: c - a }
    }

    fn bounds(&self) -> (Vec3, Vec3) {
        let (b, c) = (self.a + self.edge1, self.a + self.edge2);
        (self.a.min(b).min(c), self.a.max(b).max(c))
    }

    fn centroid(&self) -> Vec3 {
        self.a + (self.edge1 + self.edge2) / 3.0
    }

    /// Möller–Trumbore: the distance and barycentrics (u for b, v for c) of a hit in
    /// (`near`, `far`).
    pub fn intersect(&self, origin: Vec3, direction: Vec3, near: f32, far: f32) -> Option<(f32, f32, f32)> {
        let p = direction.cross(self.edge2);
        let determinant = self.edge1.dot(p);
        if determinant.abs() < 1e-12 {
            return None;
        }
        let inverse = 1.0 / determinant;
        let s = origin - self.a;
        let u = s.dot(p) * inverse;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(self.edge1);
        let v = direction.dot(q) * inverse;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = self.edge2.dot(q) * inverse;
        (t > near && t < far).then_some((t, u, v))
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// The first child (inner nodes, the second is `first + 1`) or the first triangle (leaves).
    first: u32,
    /// Triangles in a leaf; zero for inner nodes.
    count: u32,
}

/// A hit: distance, the triangle (its index in the original order), and barycentrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub distance: f32,
    pub triangle: u32,
    pub u: f32,
    pub v: f32,
}

/// The hierarchy, owning its triangles in leaf order.
#[derive(Debug, Clone, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    triangles: Vec<Triangle>,
    /// The original index of each triangle in leaf order.
    order: Vec<u32>,
    /// The place in leaf order of each triangle, by its original index.
    slots: Vec<u32>,
}

const BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const STACK: usize = 64;

fn area(min: Vec3, max: Vec3) -> f32 {
    let size = (max - min).max(Vec3::ZERO);
    2.0 * (size.x * size.y + size.y * size.z + size.z * size.x)
}

/// Triangles in a branch worth handing to another thread, and in a run binned by one.
const BRANCH: usize = 32_768;

/// Builds nodes over boxes with their centroids; answers the nodes and the boxes' order in the
/// leaves.
fn build_nodes(bounds: &[(Vec3, Vec3)], centroids: &[Vec3]) -> (Vec<Node>, Vec<u32>) {
    let mut order: Vec<u32> = (0..u32::try_from(bounds.len()).unwrap_or(u32::MAX)).collect();
    let nodes = Boxes { bounds, centroids }.branch(&mut order, 0);
    (nodes, order)
}

/// The boxes a hierarchy is built over.
#[derive(Clone, Copy)]
struct Boxes<'a> {
    bounds: &'a [(Vec3, Vec3)],
    centroids: &'a [Vec3],
}

/// A box that holds nothing.
const NOTHING: (Vec3, Vec3) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));

fn around(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The box and the number of the triangles in each bin along each axis.
type Bins = [[((Vec3, Vec3), usize); BINS]; 3];

impl Boxes<'_> {
    /// The nodes over the boxes named in `order`, which is sorted by leaf: the root first, then
    /// children in pairs. Leaves count from `start`. A big branch is built in two halves side by
    /// side, which gives the same tree.
    fn branch(self, order: &mut [u32], start: usize) -> Vec<Node> {
        let nothing = Node { min: Vec3::ZERO, max: Vec3::ZERO, first: 0, count: 0 };
        if order.len() > BRANCH && parallel::threads() > 1 {
            let (mut root, middle) = self.split(order, start);
            let Some(middle) = middle else { return vec![root] };
            let (left, right) = order.split_at_mut(middle);
            let (left, right) = parallel::join(|| self.branch(left, start), || self.branch(right, start + middle));
            root.first = 1;
            let mut nodes = Vec::with_capacity(1 + left.len() + right.len());
            nodes.push(root);
            // The two children, then what is under each.
            let shift = |node: &Node, by: usize| Node { first: if node.count > 0 { node.first } else { node.first + by as u32 }, ..*node };
            let (under_left, under_right) = (2, 1 + left.len());
            nodes.extend(left.first().map(|node| shift(node, under_left)));
            nodes.extend(right.first().map(|node| shift(node, under_right)));
            nodes.extend(left.iter().skip(1).map(|node| shift(node, under_left)));
            nodes.extend(right.iter().skip(1).map(|node| shift(node, under_right)));
            return nodes;
        }
        let mut nodes = vec![nothing];
        // (node, start, end) still to split.
        let mut work = vec![(0usize, 0usize, order.len())];
        while let Some((node, from, to)) = work.pop() {
            let (mut made, middle) = self.split(order.get_mut(from..to).unwrap_or(&mut []), start + from);
            if let Some(middle) = middle {
                let left = nodes.len();
                made.first = u32::try_from(left).unwrap_or(0);
                nodes.push(nothing);
                nodes.push(nothing);
                work.push((left, from, from + middle));
                work.push((left + 1, from + middle, to));
            }
            if let Some(slot) = nodes.get_mut(node) {
                *slot = made;
            }
        }
        nodes
    }

    /// The node over the boxes in `order`, which begin at leaf slot `start`: a leaf, or a branch
    /// with `order` parted at the place given.
    fn split(self, order: &mut [u32], start: usize) -> (Node, Option<usize>) {
        let count = order.len();
        let whole = parallel::runs(order, BRANCH, |_, order| {
            order.iter().fold((NOTHING, NOTHING), |(all, centres), index| {
                match (self.bounds.get(*index as usize), self.centroids.get(*index as usize)) {
                    (Some(own), Some(centre)) => (around(all, *own), around(centres, (*centre, *centre))),
                    _ => (all, centres),
                }
            })
        });
        let ((min, max), (cmin, cmax)) = whole.into_iter().fold((NOTHING, NOTHING), |a, b| (around(a.0, b.0), around(a.1, b.1)));
        let leaf = Node { min, max, first: u32::try_from(start).unwrap_or(0), count: u32::try_from(count).unwrap_or(0) };
        if count <= LEAF_SIZE {
            return (leaf, None);
        }
        // The best split over binned centroids on each axis.
        let extent = cmax - cmin;
        let binned = parallel::runs(order, BRANCH, |_, order| {
            let mut bins: Bins = [[(NOTHING, 0); BINS]; 3];
            for index in order {
                let (Some(own), Some(centre)) = (self.bounds.get(*index as usize), self.centroids.get(*index as usize)) else { continue };
                for (axis, bins) in bins.iter_mut().enumerate().filter(|(axis, _)| extent[*axis] > 1e-9) {
                    let slot = (((centre[axis] - cmin[axis]) / extent[axis] * BINS as f32) as usize).min(BINS - 1);
                    if let Some((bounds, count)) = bins.get_mut(slot) {
                        *bounds = around(*bounds, *own);
                        *count += 1;
                    }
                }
            }
            bins
        });
        let bins = binned.into_iter().reduce(|mut all, run| {
            for ((bounds, count), (own, more)) in all.iter_mut().flatten().zip(run.iter().flatten()) {
                *bounds = around(*bounds, *own);
                *count += more;
            }
            all
        });
        let mut best: Option<(f32, usize, f32)> = None;
        for (axis, bins) in bins.iter().flatten().enumerate() {
            let (lo, span) = (cmin[axis], extent[axis]);
            if span <= 1e-9 {
                continue;
            }
            for split in 1..BINS {
                let side = |bins: &[((Vec3, Vec3), usize)]| {
                    bins.iter().filter(|(_, count)| *count > 0).fold((NOTHING, 0), |(all, sum), (own, count)| (around(all, *own), sum + count))
                };
                let (left, right) = bins.split_at(split);
                let ((left, lcount), (right, rcount)) = (side(left), side(right));
                if lcount == 0 || rcount == 0 {
                    continue;
                }
                let cost = area(left.0, left.1) * lcount as f32 + area(right.0, right.1) * rcount as f32;
                if best.is_none_or(|(known, _, _)| cost < known) {
                    best = Some((cost, axis, lo + span * split as f32 / BINS as f32));
                }
            }
        }
        let Some((cost, axis, position)) = best else { return (leaf, None) };
        if cost >= area(min, max) * count as f32 && count <= 16 {
            return (leaf, None);
        }
        // Part the boxes at the split.
        let mut middle = 0;
        for scan in 0..count {
            let index = order.get(scan).copied().unwrap_or(0);
            if self.centroids.get(index as usize).is_some_and(|centre| centre[axis] < position) {
                order.swap(scan, middle);
                middle += 1;
            }
        }
        if middle == 0 || middle == count {
            middle = count / 2;
        }
        (Node { min, max, first: 0, count: 0 }, Some(middle))
    }
}

impl Bvh {
    /// Builds the hierarchy over `triangles` (hit indices refer to this order).
    pub fn build(triangles: Vec<Triangle>) -> Self {
        let bounds = parallel::map(&triangles, GRAIN, Triangle::bounds);
        let centroids = parallel::map(&triangles, GRAIN, Triangle::centroid);
        let (nodes, order) = build_nodes(&bounds, &centroids);
        let nothing = Triangle { a: Vec3::ZERO, edge1: Vec3::ZERO, edge2: Vec3::ZERO };
        let ordered = parallel::map(&order, GRAIN, |index| triangles.get(*index as usize).copied().unwrap_or(nothing));
        let mut slots = vec![0; order.len()];
        for (slot, index) in (0u32..).zip(&order) {
            slots.get_mut(*index as usize).into_iter().for_each(|place| *place = slot);
        }
        Self { nodes, triangles: ordered, order, slots }
    }

    /// The boxes of the hierarchy, for whoever walks it elsewhere: the least corner, the greatest, the
    /// first child (the second is the next one) or the first triangle in leaf order, and how many
    /// triangles there are, none in a box of boxes.
    pub fn boxes(&self) -> impl Iterator<Item = (Vec3, Vec3, u32, u32)> + '_ {
        self.nodes.iter().map(|node| (node.min, node.max, node.first, node.count))
    }

    /// The triangles in leaf order, each with its number among those the hierarchy was built over.
    pub fn leaves(&self) -> impl Iterator<Item = (&Triangle, u32)> {
        self.triangles.iter().zip(self.order.iter().copied())
    }

    /// Triangle `index` of those the hierarchy was built over.
    pub fn triangle(&self, index: u32) -> Option<&Triangle> {
        self.triangles.get(*self.slots.get(index as usize)? as usize)
    }

    /// Whether the hierarchy holds nothing.
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// The box around every triangle; `None` without any.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        if self.is_empty() {
            return None;
        }
        self.nodes.first().map(|root| (root.min, root.max))
    }

    /// The nearest hit along the ray in (`near`, `far`), or with `any`, the first one found.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, near: f32, far: f32, any: bool) -> Option<Hit> {
        if self.triangles.is_empty() {
            return None;
        }
        walk(&self.nodes, origin, direction, far, any, |slot, far| {
            let (t, u, v) = self.triangles.get(slot)?.intersect(origin, direction, near, far)?;
            Some(Hit { distance: t, triangle: self.order.get(slot).copied().unwrap_or(0), u, v })
        })
    }
}

/// A hierarchy over boxes that hold things of their own to hit.
#[derive(Debug, Clone, Default)]
pub struct BoxBvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl BoxBvh {
    /// Builds the hierarchy over boxes given by their least and greatest corners.
    pub fn build(bounds: &[(Vec3, Vec3)]) -> Self {
        let centres: Vec<Vec3> = bounds.iter().map(|(min, max)| (*min + *max) * 0.5).collect();
        let (nodes, order) = build_nodes(bounds, &centres);
        Self { nodes, order }
    }

    /// The nearest hit along the ray nearer than `far`, or with `any`, the first one found:
    /// `test` looks in the box of a number for a hit nearer than the distance it is given.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool, mut test: impl FnMut(u32, f32) -> Option<Hit>) -> Option<Hit> {
        if self.order.is_empty() {
            return None;
        }
        walk(&self.nodes, origin, direction, far, any, |slot, far| test(self.order.get(slot).copied()?, far))
    }
}

fn slab(node: &Node, origin: Vec3, inverse: Vec3, far: f32) -> Option<f32> {
    let t0 = (node.min - origin) * inverse;
    let t1 = (node.max - origin) * inverse;
    let near = t0.min(t1).max_element().max(0.0);
    let exit = t0.max(t1).min_element().min(far);
    (near <= exit).then_some(near)
}

/// Walks the hierarchy along a ray, testing leaf slots with `test` (given the nearest distance
/// so far): the nearest hit, or with `any`, the first one found.
fn walk(nodes: &[Node], origin: Vec3, direction: Vec3, mut far: f32, any: bool, mut test: impl FnMut(usize, f32) -> Option<Hit>) -> Option<Hit> {
    let inverse = Vec3::ONE / direction;
    let mut stack = [(0u32, 0.0f32); STACK];
    stack.first_mut()?.1 = slab(nodes.first()?, origin, inverse, far)?;
    let mut top = 1usize;
    let mut best: Option<Hit> = None;
    while top > 0 {
        top -= 1;
        let Some(&(index, entry)) = stack.get(top) else { break };
        // The child passed its slab test on the way in. Only the closest
        // known hit can change before we visit it.
        if entry > far {
            continue;
        }
        let Some(node) = nodes.get(index as usize) else { break };
        if node.count > 0 {
            let start = node.first as usize;
            for slot in start..start + node.count as usize {
                if let Some(hit) = test(slot, far) {
                    far = hit.distance;
                    best = Some(hit);
                    if any {
                        return best;
                    }
                }
            }
            continue;
        }
        // Nearer child last, so it is walked first.
        let (left, right) = (node.first, node.first + 1);
        let distance = |index: u32| nodes.get(index as usize).and_then(|child| slab(child, origin, inverse, far));
        let (dl, dr) = (distance(left), distance(right));
        let pushes: [(Option<f32>, u32); 2] = match (dl, dr) {
            (Some(a), Some(b)) if a < b => [(dr, right), (dl, left)],
            _ => [(dl, left), (dr, right)],
        };
        for (hit, index) in pushes {
            if let Some(entry) = hit
                && top < STACK
                && let Some(slot) = stack.get_mut(top)
            {
                *slot = (index, entry);
                top += 1;
            }
        }
    }
    best
}

/// A hierarchy over triangles that move while the shutter is open: each has its corners at
/// evenly spaced times from 0 (the shutter opens) to 1 (it closes), straight between them.
/// Its boxes hold every time's corners, so one hierarchy serves the whole shutter.
#[derive(Debug, Clone, Default)]
pub struct MotionBvh {
    nodes: Vec<Node>,
    /// `steps` triangles per moving triangle, in leaf order.
    triangles: Vec<Triangle>,
    order: Vec<u32>,
    steps: usize,
}

impl MotionBvh {
    /// Builds the hierarchy over triangles given at `steps` times each (`triangles[i * steps + s]`
    /// is triangle `i` at step `s`; hit indices count triangles, not steps).
    pub fn build(triangles: &[Triangle], steps: usize) -> Self {
        let steps = steps.max(1);
        let count = triangles.len() / steps;
        let mut bounds = Vec::with_capacity(count);
        let mut centroids = Vec::with_capacity(count);
        for index in 0..count {
            let at = triangles.get(index * steps..(index + 1) * steps).unwrap_or(&[]);
            let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for triangle in at {
                let (lo, hi) = triangle.bounds();
                min = min.min(lo);
                max = max.max(hi);
            }
            bounds.push((min, max));
            centroids.push((min + max) * 0.5);
        }
        let (nodes, order) = build_nodes(&bounds, &centroids);
        let ordered = order
            .iter()
            .flat_map(|index| triangles.get(*index as usize * steps..(*index as usize + 1) * steps).unwrap_or(&[]).iter().copied())
            .collect();
        Self { nodes, triangles: ordered, order, steps }
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Where `time` (0 to 1) falls between steps: the earlier step and the share of the way to
    /// the next.
    pub fn bracket(steps: usize, time: f32) -> (usize, f32) {
        let span = steps.saturating_sub(1).max(1) as f32;
        let at = (time.clamp(0.0, 1.0) * span).min(span);
        let first = (at.floor() as usize).min(steps.saturating_sub(2));
        (first, at - first as f32)
    }

    /// The triangle in slot `slot` at `time`.
    fn at(&self, slot: usize, time: f32) -> Option<Triangle> {
        let base = slot * self.steps;
        if self.steps == 1 {
            return self.triangles.get(base).copied();
        }
        let (first, share) = Self::bracket(self.steps, time);
        let (a, b) = (self.triangles.get(base + first)?, self.triangles.get(base + first + 1)?);
        Some(Triangle { a: a.a.lerp(b.a, share), edge1: a.edge1.lerp(b.edge1, share), edge2: a.edge2.lerp(b.edge2, share) })
    }

    /// The nearest hit at `time` along the ray in (`near`, `far`), or with `any`, the first one.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, near: f32, far: f32, any: bool, time: f32) -> Option<Hit> {
        if self.triangles.is_empty() {
            return None;
        }
        walk(&self.nodes, origin, direction, far, any, |slot, far| {
            let (t, u, v) = self.at(slot, time)?.intersect(origin, direction, near, far)?;
            Some(Hit { distance: t, triangle: self.order.get(slot).copied().unwrap_or(0), u, v })
        })
    }
}
