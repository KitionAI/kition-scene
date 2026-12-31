//! A bounding volume hierarchy over triangles, built with binned surface-area heuristics and
//! walked without recursion, four boxes and four triangles at a time (Dammertz, Hanika and
//! Keller, "Shallow Bounding Volume Hierarchies for Fast SIMD Ray Tracing of Incoherent Rays").

use glam::{Vec3, Vec4};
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
    /// The same boxes, four to a node; its leaves count packs.
    wide: Vec<Wide>,
    packs: Vec<Pack>,
    /// The pack of each triangle and its place there, by its original index.
    slots: Vec<u32>,
}

const BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const STACK: usize = 40;
/// The number of a triangle that is not there.
const NONE: u32 = u32::MAX;

/// Four boxes side by side, each axis of them together, so that a ray is tested against all at
/// once. Without a box, the least corner is past the greatest, and no ray meets it.
#[derive(Debug, Clone, Copy)]
struct Wide {
    low: [Vec4; 3],
    high: [Vec4; 3],
    /// Each box's own four (when it counts nothing), or the first thing in it.
    first: [u32; 4],
    count: [u32; 4],
}

/// A ray as four of them side by side.
struct Beam {
    origin: [Vec4; 3],
    direction: [Vec4; 3],
    inverse: [Vec4; 3],
    /// Whether it runs against each axis.
    back: [bool; 3],
    /// Whether it goes anywhere: no comparison with one that does not can be trusted.
    goes: bool,
}

impl Beam {
    fn new(origin: Vec3, direction: Vec3) -> Self {
        // A ray along a box's side would divide nothing by nothing.
        let over = |along: f32| 1.0 / if along.abs() < 1e-20 { 1e-20f32.copysign(along) } else { along };
        let (x, y, z) = (over(direction.x), over(direction.y), over(direction.z));
        Self {
            origin: [Vec4::splat(origin.x), Vec4::splat(origin.y), Vec4::splat(origin.z)],
            direction: [Vec4::splat(direction.x), Vec4::splat(direction.y), Vec4::splat(direction.z)],
            inverse: [Vec4::splat(x), Vec4::splat(y), Vec4::splat(z)],
            back: [x < 0.0, y < 0.0, z < 0.0],
            goes: origin.is_finite() && direction.is_finite(),
        }
    }
}

impl Wide {
    /// Which of the boxes the ray enters nearer than `far` (a bit each), and where.
    fn meet(&self, beam: &Beam, far: f32) -> (u32, [f32; 4]) {
        let [ox, oy, oz] = beam.origin;
        let [ix, iy, iz] = beam.inverse;
        let [lx, ly, lz] = self.low;
        let [hx, hy, hz] = self.high;
        let [bx, by, bz] = beam.back;
        let sides = |low: Vec4, high: Vec4, back: bool| if back { (high, low) } else { (low, high) };
        let ((nx, fx), (ny, fy), (nz, fz)) = (sides(lx, hx, bx), sides(ly, hy, by), sides(lz, hz, bz));
        let near = ((nx - ox) * ix).max((ny - oy) * iy).max(((nz - oz) * iz).max(Vec4::ZERO));
        let exit = ((fx - ox) * ix).min((fy - oy) * iy).min(((fz - oz) * iz).min(Vec4::splat(far)));
        (near.cmple(exit).bitmask(), near.to_array())
    }
}

/// The boxes of `nodes` four to a node, each leaf's first thing and their number as `leaf` says.
fn widen(nodes: &[Node], leaf: impl Fn(&Node) -> (u32, u32)) -> Vec<Wide> {
    let mut out: Vec<Wide> = Vec::with_capacity(nodes.len() / 3 + 1);
    // Nothing to hold makes one box with nothing in it.
    let Some(root) = nodes.first().filter(|root| root.count > 0 || root.first > 0) else { return out };
    // A node with boxes of its own to make a wide one of, and the lane of the one that names it.
    let mut work: Vec<(&Node, Option<(usize, usize)>)> = vec![(root, None)];
    while let Some((node, named)) = work.pop() {
        let place = u32::try_from(out.len()).unwrap_or(0);
        if let Some((at, lane)) = named
            && let Some(slot) = out.get_mut(at).and_then(|wide| wide.first.get_mut(lane))
        {
            *slot = place;
        }
        // Its two boxes, the biggest that has boxes of its own opened until there are four. A root
        // that is a leaf is the only box.
        let child = |node: &Node, second: u32| nodes.get((node.first + second) as usize);
        let mut parts: [Option<&Node>; 4] =
            if node.count > 0 { [Some(node), None, None, None] } else { [child(node, 0), child(node, 1), None, None] };
        for free in 2..4 {
            let size = |part: &Option<&Node>| part.filter(|node| node.count == 0).map(|node| area(node.min, node.max));
            let biggest = parts.iter_mut().filter_map(|part| Some((size(part)?, part))).max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, part)) = biggest else { break };
            let Some(opened) = *part else { break };
            *part = child(opened, 0);
            parts.get_mut(free).into_iter().for_each(|slot| *slot = child(opened, 1));
        }
        let mut wide = Wide { low: [Vec4::INFINITY; 3], high: [Vec4::NEG_INFINITY; 3], first: [0; 4], count: [0; 4] };
        for (lane, part) in parts.into_iter().enumerate() {
            let Some(part) = part else { continue };
            for (axis, (low, high)) in wide.low.iter_mut().zip(&mut wide.high).enumerate() {
                (low[lane], high[lane]) = (part.min[axis], part.max[axis]);
            }
            if part.count > 0 {
                let (first, count) = leaf(part);
                wide.first.get_mut(lane).into_iter().for_each(|slot| *slot = first);
                wide.count.get_mut(lane).into_iter().for_each(|slot| *slot = count);
            } else {
                work.push((part, Some((out.len(), lane))));
            }
        }
        out.push(wide);
    }
    out
}

/// Four triangles side by side, each with its number among those the hierarchy was built over.
#[derive(Debug, Clone, Copy)]
struct Pack {
    a: [Vec4; 3],
    edge1: [Vec4; 3],
    edge2: [Vec4; 3],
    index: [u32; 4],
}

fn dot(a: [Vec4; 3], b: [Vec4; 3]) -> Vec4 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    ax * bx + ay * by + az * bz
}

fn cross(a: [Vec4; 3], b: [Vec4; 3]) -> [Vec4; 3] {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ay * bz - by * az, az * bx - bz * ax, ax * by - bx * ay]
}

fn less(a: [Vec4; 3], b: [Vec4; 3]) -> [Vec4; 3] {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ax - bx, ay - by, az - bz]
}

impl Pack {
    fn new(triangles: impl Iterator<Item = (Triangle, u32)>) -> Self {
        let mut pack = Self { a: [Vec4::ZERO; 3], edge1: [Vec4::ZERO; 3], edge2: [Vec4::ZERO; 3], index: [NONE; 4] };
        for (lane, (triangle, index)) in triangles.enumerate().take(4) {
            for (part, whole) in [(triangle.a, &mut pack.a), (triangle.edge1, &mut pack.edge1), (triangle.edge2, &mut pack.edge2)] {
                for (value, four) in part.to_array().into_iter().zip(whole) {
                    four[lane] = value;
                }
            }
            pack.index.get_mut(lane).into_iter().for_each(|slot| *slot = index);
        }
        pack
    }

    fn triangle(&self, lane: usize) -> Triangle {
        let part = |[x, y, z]: [Vec4; 3]| Vec3::new(x[lane & 3], y[lane & 3], z[lane & 3]);
        Triangle { a: part(self.a), edge1: part(self.edge1), edge2: part(self.edge2) }
    }

    /// [`Triangle::intersect`] on all four: the nearest hit in (`near`, `far`).
    fn intersect(&self, beam: &Beam, near: f32, far: f32) -> Option<Hit> {
        let p = cross(beam.direction, self.edge2);
        let determinant = dot(self.edge1, p);
        let inverse = Vec4::ONE / determinant;
        let s = less(beam.origin, self.a);
        let u = dot(s, p) * inverse;
        let q = cross(s, self.edge1);
        let v = dot(beam.direction, q) * inverse;
        let t = dot(self.edge2, q) * inverse;
        let inside =
            determinant.abs().cmpge(Vec4::splat(1e-12)) & u.cmpge(Vec4::ZERO) & u.cmple(Vec4::ONE) & v.cmpge(Vec4::ZERO) & (u + v).cmple(Vec4::ONE);
        let mask = (inside & t.cmpgt(Vec4::splat(near)) & t.cmplt(Vec4::splat(far))).bitmask();
        if mask == 0 {
            return None;
        }
        let (u, v) = (u.to_array(), v.to_array());
        let lanes = t.to_array().into_iter().zip(self.index).zip(u.into_iter().zip(v)).enumerate();
        let mut best: Option<Hit> = None;
        for (lane, ((distance, triangle), (u, v))) in lanes {
            if mask >> lane & 1 == 1 && best.is_none_or(|known| distance < known.distance) {
                best = Some(Hit { distance, triangle, u, v });
            }
        }
        best
    }
}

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
        // The packs lie in leaf order, a leaf's own together.
        let mut leaves: Vec<(u32, u32)> = nodes.iter().filter(|node| node.count > 0).map(|node| (node.first, node.count)).collect();
        leaves.sort_unstable();
        let runs: Vec<(u32, u32)> = leaves
            .iter()
            .flat_map(|(first, count)| (0..count.div_ceil(4)).map(move |run| (first + run * 4, first + (run * 4 + 4).min(*count))))
            .collect();
        let packs = parallel::map(&runs, GRAIN, |(from, to)| {
            let own = order.get(*from as usize..*to as usize).unwrap_or_default();
            Pack::new(own.iter().filter_map(|index| Some((*triangles.get(*index as usize)?, *index))))
        });
        let mut slots = vec![0; order.len()];
        for (at, pack) in (0u32..).zip(&packs) {
            for (lane, index) in (0u32..).zip(&pack.index) {
                slots.get_mut(*index as usize).into_iter().for_each(|place| *place = at * 4 + lane);
            }
        }
        let wide = widen(&nodes, |node| {
            let first = runs.partition_point(|(from, _)| *from < node.first);
            (u32::try_from(first).unwrap_or(0), node.count.div_ceil(4))
        });
        Self { nodes, wide, packs, slots }
    }

    /// The boxes of the hierarchy, for whoever walks it elsewhere: the least corner, the greatest, the
    /// first child (the second is the next one) or the first triangle in leaf order, and how many
    /// triangles there are, none in a box of boxes.
    pub fn boxes(&self) -> impl Iterator<Item = (Vec3, Vec3, u32, u32)> + '_ {
        self.nodes.iter().map(|node| (node.min, node.max, node.first, node.count))
    }

    /// The triangles in leaf order, each with its number among those the hierarchy was built over.
    pub fn leaves(&self) -> impl Iterator<Item = (Triangle, u32)> + '_ {
        self.packs
            .iter()
            .flat_map(|pack| pack.index.iter().enumerate().filter(|(_, index)| **index != NONE).map(|(lane, index)| (pack.triangle(lane), *index)))
    }

    /// Triangle `index` of those the hierarchy was built over.
    pub fn triangle(&self, index: u32) -> Option<Triangle> {
        let slot = *self.slots.get(index as usize)? as usize;
        Some(self.packs.get(slot / 4)?.triangle(slot % 4))
    }

    /// Whether the hierarchy holds nothing.
    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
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
        let beam = Beam::new(origin, direction);
        walk(&self.wide, &beam, far, any, |slot, far| self.packs.get(slot)?.intersect(&beam, near, far))
    }
}

/// A hierarchy over boxes that hold things of their own to hit.
#[derive(Debug, Clone, Default)]
pub struct BoxBvh {
    wide: Vec<Wide>,
    order: Vec<u32>,
}

impl BoxBvh {
    /// Builds the hierarchy over boxes given by their least and greatest corners.
    pub fn build(bounds: &[(Vec3, Vec3)]) -> Self {
        let centres: Vec<Vec3> = bounds.iter().map(|(min, max)| (*min + *max) * 0.5).collect();
        let (nodes, order) = build_nodes(bounds, &centres);
        Self { wide: widen(&nodes, |node| (node.first, node.count)), order }
    }

    /// The nearest hit along the ray nearer than `far`, or with `any`, the first one found:
    /// `test` looks in the box of a number for a hit nearer than the distance it is given.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool, mut test: impl FnMut(u32, f32) -> Option<Hit>) -> Option<Hit> {
        if self.order.is_empty() {
            return None;
        }
        walk(&self.wide, &Beam::new(origin, direction), far, any, |slot, far| test(self.order.get(slot).copied()?, far))
    }
}

/// Walks the hierarchy along a ray, testing leaf slots with `test` (given the nearest distance
/// so far): the nearest hit, or with `any`, the first one found.
fn walk(nodes: &[Wide], beam: &Beam, mut far: f32, any: bool, mut test: impl FnMut(usize, f32) -> Option<Hit>) -> Option<Hit> {
    // What is still to look at: a box by its node and lane (the root by itself) and where the ray
    // enters it.
    let mut stack = [(0u32, 0.0f32); STACK];
    let mut top = 0usize;
    // What the stack has no room for, in a hierarchy deeper than they are.
    let mut more: Vec<(u32, f32)> = Vec::new();
    let mut best: Option<Hit> = None;
    let mut node = nodes.first().filter(|_| beam.goes)?;
    loop {
        let (met, entries) = node.meet(beam, far);
        // The boxes met, the farthest first, so that the nearest is taken up next.
        let mut found = [(0u32, 0.0f32); 4];
        let mut number = 0usize;
        for ((lane, entry), (first, count)) in (0u32..).zip(entries).zip(node.first.iter().zip(&node.count)) {
            if met >> lane & 1 == 0 {
                continue;
            }
            if *count > 0 {
                // A leaf is looked at where it is met: what it holds may spare the others.
                if entry > far {
                    continue;
                }
                let start = *first as usize;
                for slot in start..start + *count as usize {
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
            let mut at = number;
            while at > 0
                && let Some(before) = found.get(at - 1).copied()
                && before.1 < entry
            {
                found.get_mut(at).into_iter().for_each(|slot| *slot = before);
                at -= 1;
            }
            found.get_mut(at).into_iter().for_each(|slot| *slot = (*first, entry));
            number += 1;
        }
        for next in found.iter().take(number) {
            if let Some(slot) = stack.get_mut(top) {
                *slot = *next;
                top += 1;
            } else {
                more.push(*next);
            }
        }
        node = loop {
            let (index, entry) = match more.pop() {
                Some(next) => next,
                None if top == 0 => return best,
                None => {
                    top -= 1;
                    stack.get(top).copied()?
                }
            };
            // Only the closest known hit can have changed since the box was met.
            if entry <= far
                && let Some(next) = nodes.get(index as usize)
            {
                break next;
            }
        };
    }
}

/// A hierarchy over triangles that move while the shutter is open: each has its corners at
/// evenly spaced times from 0 (the shutter opens) to 1 (it closes), straight between them.
/// Its boxes hold every time's corners, so one hierarchy serves the whole shutter.
#[derive(Debug, Clone, Default)]
pub struct MotionBvh {
    wide: Vec<Wide>,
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
        Self { wide: widen(&nodes, |node| (node.first, node.count)), triangles: ordered, order, steps }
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
        walk(&self.wide, &Beam::new(origin, direction), far, any, |slot, far| {
            let (t, u, v) = self.at(slot, time)?.intersect(origin, direction, near, far)?;
            Some(Hit { distance: t, triangle: self.order.get(slot).copied().unwrap_or(0), u, v })
        })
    }
}
