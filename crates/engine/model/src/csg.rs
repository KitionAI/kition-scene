//! Boolean operations on closed meshes (difference, union, intersection) with binary space
//! partitioning trees, in double precision. The result is welded, its T-junctions are closed,
//! coplanar neighbours are merged back into polygons, and straight-through vertices dissolved,
//! so a cube minus a cube comes back as a handful of n-gons rather than a triangle soup.

use std::collections::{BTreeSet, HashMap, VecDeque};

use glam::{DVec3, Vec3};

use crate::mesh::{Mesh, face_edges, newell_vector};

/// What a boolean keeps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    /// The first mesh without the second.
    #[default]
    Difference,
    /// Both meshes as one.
    Union,
    /// Only where both are.
    Intersect,
}

/// The most triangles a boolean takes from both meshes together.
pub const MAX_TRIANGLES: usize = 60_000;

const EPSILON: f64 = 1e-7;

#[derive(Debug, Clone, Copy)]
struct Plane {
    normal: DVec3,
    w: f64,
}

impl Plane {
    fn from_points(a: DVec3, b: DVec3, c: DVec3) -> Option<Self> {
        let normal = (b - a).cross(c - a);
        let length = normal.length();
        if length.is_nan() || length <= 1e-14 {
            return None;
        }
        let normal = normal / length;
        Some(Self { normal, w: normal.dot(a) })
    }

    fn flip(&mut self) {
        self.normal = -self.normal;
        self.w = -self.w;
    }
}

#[derive(Debug, Clone)]
struct Polygon {
    points: Vec<DVec3>,
    plane: Plane,
}

impl Polygon {
    fn flip(&mut self) {
        self.points.reverse();
        self.plane.flip();
    }
}

const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

/// Sorts `polygon` against `plane` into the four lists (coplanar ones by facing).
fn split(
    plane: &Plane,
    polygon: Polygon,
    coplanar_front: &mut Vec<Polygon>,
    coplanar_back: &mut Vec<Polygon>,
    front: &mut Vec<Polygon>,
    back: &mut Vec<Polygon>,
) {
    let kind = polygon.points.iter().fold(COPLANAR, |kind, point| {
        let t = plane.normal.dot(*point) - plane.w;
        kind | if t < -EPSILON {
            BACK
        } else if t > EPSILON {
            FRONT
        } else {
            COPLANAR
        }
    });
    match kind {
        COPLANAR => {
            if plane.normal.dot(polygon.plane.normal) > 0.0 {
                coplanar_front.push(polygon);
            } else {
                coplanar_back.push(polygon);
            }
        }
        FRONT => front.push(polygon),
        BACK => back.push(polygon),
        _ => {
            // A spanning polygon is cut by the exact side of each corner: the band above would
            // put corners near a nearly parallel plane on both sides, and the two halves would
            // overlap.
            let types: Vec<u8> = polygon
                .points
                .iter()
                .map(|point| {
                    let t = plane.normal.dot(*point) - plane.w;
                    if t < 0.0 {
                        BACK
                    } else if t > 0.0 {
                        FRONT
                    } else {
                        COPLANAR
                    }
                })
                .collect();
            let count = polygon.points.len();
            let (mut f, mut b) = (Vec::with_capacity(count + 1), Vec::with_capacity(count + 1));
            for i in 0..count {
                let j = (i + 1) % count;
                let (Some(&ti), Some(&tj), Some(&vi), Some(&vj)) = (types.get(i), types.get(j), polygon.points.get(i), polygon.points.get(j)) else {
                    continue;
                };
                if ti != BACK {
                    f.push(vi);
                }
                if ti != FRONT {
                    b.push(vi);
                }
                if (ti | tj) == SPANNING {
                    let denominator = plane.normal.dot(vj - vi);
                    if denominator.abs() > 1e-300 {
                        let t = (plane.w - plane.normal.dot(vi)) / denominator;
                        let point = vi.lerp(vj, t);
                        f.push(point);
                        b.push(point);
                    }
                }
            }
            if f.len() >= 3 {
                front.push(Polygon { points: f, plane: polygon.plane });
            }
            if b.len() >= 3 {
                back.push(Polygon { points: b, plane: polygon.plane });
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Node {
    plane: Option<Plane>,
    front: Option<usize>,
    back: Option<usize>,
    polygons: Vec<Polygon>,
}

/// A BSP tree in an arena, walked without recursion so deep trees cannot overflow the stack.
#[derive(Debug, Clone, Default)]
struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    fn new(polygons: Vec<Polygon>) -> Self {
        let mut tree = Self { nodes: vec![Node::default()] };
        tree.build(polygons);
        tree
    }

    fn build(&mut self, polygons: Vec<Polygon>) {
        if self.nodes.is_empty() {
            self.nodes.push(Node::default());
        }
        let mut work = vec![(0usize, polygons)];
        while let Some((at, polygons)) = work.pop() {
            if polygons.is_empty() {
                continue;
            }
            let Some(node) = self.nodes.get_mut(at) else { continue };
            let plane = match node.plane {
                Some(plane) => plane,
                None => {
                    let Some(first) = polygons.first() else { continue };
                    node.plane = Some(first.plane);
                    first.plane
                }
            };
            let (mut coplanar_front, mut coplanar_back, mut front, mut back) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for polygon in polygons {
                split(&plane, polygon, &mut coplanar_front, &mut coplanar_back, &mut front, &mut back);
            }
            node.polygons.extend(coplanar_front);
            node.polygons.extend(coplanar_back);
            let (front_child, back_child) = (node.front, node.back);
            if !front.is_empty() {
                let child = front_child.unwrap_or_else(|| self.add(at, true));
                work.push((child, front));
            }
            if !back.is_empty() {
                let child = back_child.unwrap_or_else(|| self.add(at, false));
                work.push((child, back));
            }
        }
    }

    fn add(&mut self, parent: usize, front: bool) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node::default());
        if let Some(node) = self.nodes.get_mut(parent) {
            if front {
                node.front = Some(index);
            } else {
                node.back = Some(index);
            }
        }
        index
    }

    fn invert(&mut self) {
        for node in &mut self.nodes {
            for polygon in &mut node.polygons {
                polygon.flip();
            }
            if let Some(plane) = &mut node.plane {
                plane.flip();
            }
            std::mem::swap(&mut node.front, &mut node.back);
        }
    }

    /// The parts of `polygons` outside this tree's solid.
    fn clip_polygons(&self, polygons: Vec<Polygon>) -> Vec<Polygon> {
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return polygons;
        }
        let mut work = vec![(0usize, polygons)];
        while let Some((at, polygons)) = work.pop() {
            let Some(node) = self.nodes.get(at) else { continue };
            let Some(plane) = node.plane else {
                out.extend(polygons);
                continue;
            };
            let (mut coplanar_front, mut coplanar_back, mut front, mut back) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for polygon in polygons {
                split(&plane, polygon, &mut coplanar_front, &mut coplanar_back, &mut front, &mut back);
            }
            front.extend(coplanar_front);
            back.extend(coplanar_back);
            match node.front {
                Some(child) => work.push((child, front)),
                None => out.extend(front),
            }
            if let Some(child) = node.back {
                work.push((child, back));
            }
        }
        out
    }

    fn clip_to(&mut self, other: &Tree) {
        for node in &mut self.nodes {
            let polygons = std::mem::take(&mut node.polygons);
            node.polygons = other.clip_polygons(polygons);
        }
    }

    fn polygons(&self) -> Vec<Polygon> {
        self.nodes.iter().flat_map(|node| node.polygons.iter().cloned()).collect()
    }
}

/// The mesh's faces as triangles for the trees (see [`triangulate_face`]).
fn polygons_of(mesh: &Mesh) -> Vec<Polygon> {
    let mut out = Vec::new();
    for face in &mesh.faces {
        let points: Vec<DVec3> = face.iter().filter_map(|index| mesh.positions.get(*index as usize)).map(|point| point.as_dvec3()).collect();
        if points.len() != face.len() {
            continue;
        }
        for [a, b, c] in triangulate_face(&points) {
            let (Some(&a), Some(&b), Some(&c)) = (points.get(a), points.get(b), points.get(c)) else { continue };
            if let Some(plane) = Plane::from_points(a, b, c) {
                out.push(Polygon { points: vec![a, b, c], plane });
            }
        }
    }
    out
}

/// One face cut into triangles (as corner slots) in double precision, covering exactly the
/// face's area: corners that only continue a straight edge (or end a spike) are passed over,
/// and ears are clipped where no other corner lies inside or on them. A face the clipping
/// cannot finish loses its most convex corner and goes on, so every face makes progress.
fn triangulate_face(points: &[DVec3]) -> Vec<[usize; 3]> {
    let count = points.len();
    if count < 3 {
        return Vec::new();
    }
    if count == 3 {
        return vec![[0, 1, 2]];
    }
    let normal = points.iter().zip(points.iter().cycle().skip(1)).fold(DVec3::ZERO, |sum, (a, b)| sum + a.cross(*b));
    let length = normal.length();
    if !length.is_finite() || length <= 0.0 {
        return Vec::new();
    }
    let (u, v) = (normal / length).any_orthonormal_pair();
    let origin = points.first().copied().unwrap_or(DVec3::ZERO);
    let mut flat: Vec<glam::DVec2> = points.iter().map(|point| glam::DVec2::new((*point - origin).dot(u), (*point - origin).dot(v))).collect();
    let area: f64 = flat.iter().zip(flat.iter().cycle().skip(1)).map(|(a, b)| a.perp_dot(*b)).sum();
    if area < 0.0 {
        for point in &mut flat {
            point.y = -point.y;
        }
    }
    let extent = flat.iter().fold(0.0f64, |most, point| most.max(point.abs().max_element()));
    let epsilon = extent * extent * 1e-12;
    let at = |slot: usize| flat.get(slot).copied().unwrap_or(glam::DVec2::ZERO);
    let cross = |a: usize, b: usize, c: usize| (at(b) - at(a)).perp_dot(at(c) - at(a));
    let mut remaining: Vec<usize> = (0..count).collect();
    let mut out = Vec::with_capacity(count - 2);
    // Every round takes one corner away.
    while remaining.len() > 3 {
        let n = remaining.len();
        let corner = |slot: usize| {
            (
                remaining.get((slot + n - 1) % n).copied().unwrap_or(0),
                remaining.get(slot).copied().unwrap_or(0),
                remaining.get((slot + 1) % n).copied().unwrap_or(0),
            )
        };
        let straight = (0..n).find(|slot| {
            let (a, b, c) = corner(*slot);
            cross(a, b, c).abs() <= epsilon
        });
        let ear = || {
            (0..n).find(|slot| {
                let (a, b, c) = corner(*slot);
                cross(a, b, c) > epsilon
                    && !remaining.iter().any(|other| {
                        let point = at(*other);
                        ![a, b, c].iter().any(|corner| at(*corner).distance_squared(point) <= epsilon)
                            && cross(a, b, *other) >= -epsilon
                            && cross(b, c, *other) >= -epsilon
                            && cross(c, a, *other) >= -epsilon
                    })
            })
        };
        let (slot, emit) = match straight {
            Some(slot) => (slot, false),
            None => match ear() {
                Some(slot) => (slot, true),
                None => {
                    let Some(slot) = (0..n).max_by(|p, q| {
                        let ((a, b, c), (d, e, f)) = (corner(*p), corner(*q));
                        cross(a, b, c).total_cmp(&cross(d, e, f))
                    }) else {
                        break;
                    };
                    (slot, true)
                }
            },
        };
        let (a, b, c) = corner(slot);
        if emit && cross(a, b, c) > epsilon {
            out.push([a, b, c]);
        }
        remaining.remove(slot);
    }
    if let [a, b, c] = remaining.as_slice()
        && cross(*a, *b, *c) > epsilon
    {
        out.push([*a, *b, *c]);
    }
    out
}

/// One of a boolean's two meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    First,
    Second,
}

impl Input {
    fn name(self) -> &'static str {
        match self {
            Self::First => "the first mesh",
            Self::Second => "the second mesh",
        }
    }
}

/// Why a boolean could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BooleanError {
    /// The mesh has no faces.
    Empty(Input),
    /// The mesh does not bound a solid: `edges` of its edges (after joining coincident points)
    /// are not shared by a matching pair of faces.
    Open { input: Input, edges: usize },
    /// The mesh is in more separate closed pieces than [`MAX_SHELLS`].
    TooManyShells { input: Input, shells: usize },
    /// The meshes (or one step's result and the next piece) have more than [`MAX_TRIANGLES`]
    /// triangles together.
    TooLarge { triangles: usize },
    /// The result did not come out as a closed mesh.
    Failed,
}

impl std::fmt::Display for BooleanError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty(input) => write!(formatter, "{} has no faces", input.name()),
            Self::Open { input, edges } => write!(formatter, "{} is not a closed solid: {edges} of its edges are open", input.name()),
            Self::TooManyShells { input, shells } => {
                write!(formatter, "{} is in {shells} separate pieces, more than {MAX_SHELLS}", input.name())
            }
            Self::TooLarge { triangles } => write!(formatter, "the meshes have {triangles} triangles together, more than {MAX_TRIANGLES}"),
            Self::Failed => write!(formatter, "the result did not come out as a closed mesh"),
        }
    }
}

impl std::error::Error for BooleanError {}

/// The most separate closed pieces one mesh of a boolean may have.
pub const MAX_SHELLS: usize = 256;

/// `a` combined with `b` (both closed meshes in the same space), or `None` when it cannot be
/// made ([`try_boolean`] says why).
pub fn boolean(a: &Mesh, b: &Mesh, operation: Operation) -> Option<Mesh> {
    try_boolean(a, b, operation).ok()
}

/// `a` combined with `b`, both closed meshes in the same space. Coincident points are joined
/// first, and each mesh is read as the solid it bounds whatever its winding: a piece wound
/// inside out is turned, and a piece inside another (a cavity) faces inwards. A mesh in several
/// pieces that overlap one another counts as their union: the pieces are applied in groups whose
/// bounds do not meet. The result is closed and faces outwards.
pub fn try_boolean(a: &Mesh, b: &Mesh, operation: Operation) -> Result<Mesh, BooleanError> {
    let triangles = triangle_count(a).saturating_add(triangle_count(b));
    if triangles > MAX_TRIANGLES {
        return Err(BooleanError::TooLarge { triangles });
    }
    let size = f64::from(a.bounds(glam::Mat4::IDENTITY).union(b.bounds(glam::Mat4::IDENTITY)).size().length().max(1e-3));
    let weld = (size * 1e-6) as f32;
    let first = layers(solids(a, Input::First, weld)?, (size * 1e-5) as f32);
    let second = layers(solids(b, Input::Second, weld)?, (size * 1e-5) as f32);
    // The first mesh's overlapping pieces become one solid, then the second mesh's groups apply
    // one after another (for an intersection, after they too became one solid).
    let mut first = first.into_iter();
    let mut current = first.next().unwrap_or_default();
    let mut result: Option<Mesh> = None;
    let step = |current: &mut Vec<Polygon>, other: Vec<Polygon>, operation: Operation| -> Result<Mesh, BooleanError> {
        let mesh = combine(std::mem::take(current), other, operation, size)?;
        *current = polygons_of(&mesh);
        Ok(mesh)
    };
    for layer in first {
        result = Some(step(&mut current, layer, Operation::Union)?);
    }
    match operation {
        Operation::Difference | Operation::Union => {
            for layer in second {
                result = Some(step(&mut current, layer, operation)?);
            }
        }
        Operation::Intersect => {
            let mut second = second.into_iter();
            let mut other = second.next().unwrap_or_default();
            for layer in second {
                step(&mut other, layer, Operation::Union)?;
            }
            result = Some(step(&mut current, other, Operation::Intersect)?);
        }
    }
    let mut mesh = result.ok_or(BooleanError::Failed)?;
    mesh.smooth = a.smooth;
    mesh.smooth_angle = a.smooth_angle;
    Ok(mesh)
}

fn triangle_count(mesh: &Mesh) -> usize {
    mesh.faces.iter().map(|face| face.len().saturating_sub(2)).fold(0usize, usize::saturating_add)
}

/// One BSP boolean of two solids given as polygons, welded and tidied into a closed mesh.
fn combine(pa: Vec<Polygon>, pb: Vec<Polygon>, operation: Operation, size: f64) -> Result<Mesh, BooleanError> {
    let triangles = pa.len().saturating_add(pb.len());
    if triangles > MAX_TRIANGLES {
        return Err(BooleanError::TooLarge { triangles });
    }
    let polygons = match (pa.is_empty(), pb.is_empty(), operation) {
        (true, _, Operation::Difference | Operation::Intersect) | (_, true, Operation::Intersect) => Vec::new(),
        (true, _, Operation::Union) => pb,
        (_, true, _) => pa,
        _ => bsp(pa, pb, operation),
    };
    let mut mesh = assemble(&polygons, size * 1e-6);
    tidy(&mut mesh);
    if imbalance(&mesh.faces) != 0 || mesh.validate().is_err() {
        return Err(BooleanError::Failed);
    }
    Ok(mesh)
}

fn bsp(pa: Vec<Polygon>, pb: Vec<Polygon>, operation: Operation) -> Vec<Polygon> {
    let mut ta = Tree::new(pa);
    let mut tb = Tree::new(pb);
    match operation {
        Operation::Union => {
            ta.clip_to(&tb);
            tb.clip_to(&ta);
            tb.invert();
            tb.clip_to(&ta);
            tb.invert();
            ta.build(tb.polygons());
            ta.polygons()
        }
        Operation::Difference => {
            ta.invert();
            ta.clip_to(&tb);
            tb.clip_to(&ta);
            tb.invert();
            tb.clip_to(&ta);
            tb.invert();
            ta.build(tb.polygons());
            ta.invert();
            ta.polygons()
        }
        Operation::Intersect => {
            ta.invert();
            tb.clip_to(&ta);
            tb.invert();
            ta.clip_to(&tb);
            tb.clip_to(&ta);
            ta.build(tb.polygons());
            ta.invert();
            ta.polygons()
        }
    }
}

/// A solid of one input: an outer closed piece and the cavities directly inside it, as
/// triangles wound outwards from the solid, with the outer piece's bounds.
struct Solid {
    polygons: Vec<Polygon>,
    low: Vec3,
    high: Vec3,
}

/// The mesh read as solids: coincident points joined, split into closed pieces (joined across
/// edges two faces share), each wound consistently and turned so that a piece inside an even
/// number of others faces out and one inside an odd number (a cavity) faces in.
fn solids(mesh: &Mesh, input: Input, weld: f32) -> Result<Vec<Solid>, BooleanError> {
    let mut work = Mesh { positions: mesh.positions.clone(), faces: mesh.faces.clone(), ..Default::default() };
    join_coincident(&mut work, weld);
    if work.faces.is_empty() {
        return Err(BooleanError::Empty(input));
    }
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (index, face) in work.faces.iter().enumerate() {
        for (a, b) in face_edges(face) {
            by_edge.entry((a.min(b), a.max(b))).or_default().push(index);
        }
    }
    let open = by_edge.values().filter(|faces| faces.len() % 2 == 1).count();
    if open > 0 {
        return Err(BooleanError::Open { input, edges: open });
    }
    // A winding that does not pair every edge yet is made to agree across plain edges.
    if imbalance(&work.faces) != 0 {
        orient_patches(&mut work.faces, &by_edge);
    }
    // The closed pieces: faces joined across any edge they share.
    let count = work.faces.len();
    let mut piece_of = vec![usize::MAX; count];
    let mut pieces: Vec<Vec<usize>> = Vec::new();
    for start in 0..count {
        if piece_of.get(start) != Some(&usize::MAX) {
            continue;
        }
        let id = pieces.len();
        if let Some(slot) = piece_of.get_mut(start) {
            *slot = id;
        }
        let mut members = Vec::new();
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            members.push(current);
            let Some(face) = work.faces.get(current) else { continue };
            for (a, b) in face_edges(face) {
                for &other in by_edge.get(&(a.min(b), a.max(b))).map_or(&[][..], Vec::as_slice) {
                    if let Some(slot) = piece_of.get_mut(other)
                        && *slot == usize::MAX
                    {
                        *slot = id;
                        queue.push_back(other);
                    }
                }
            }
        }
        pieces.push(members);
    }
    if pieces.len() > MAX_SHELLS {
        return Err(BooleanError::TooManyShells { input, shells: pieces.len() });
    }
    let positions: Vec<DVec3> = work.positions.iter().map(|point| point.as_dvec3()).collect();
    let point = |index: &u32| positions.get(*index as usize).copied().unwrap_or(DVec3::ZERO);
    // Each piece's volume is taken about one of its own corners: about the origin, a sliver far
    // from it would drown in rounding and pass for a solid.
    let volumes: Vec<f64> = pieces
        .iter()
        .map(|faces| {
            let origin = faces.iter().filter_map(|face| work.faces.get(*face)).flatten().next().map_or(DVec3::ZERO, point);
            let local = |index: &u32| point(index) - origin;
            faces.iter().filter_map(|face| work.faces.get(*face)).map(|face| face_volume(face, &local)).sum()
        })
        .collect();
    let boxes: Vec<(Vec3, Vec3)> = pieces
        .iter()
        .map(|faces| {
            faces
                .iter()
                .filter_map(|face| work.faces.get(*face))
                .flatten()
                .filter_map(|index| work.positions.get(*index as usize))
                .fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(low, high), point| (low.min(*point), high.max(*point)))
        })
        .collect();
    // Which pieces lie inside which: inside the other's bounds, and every probe point (up to
    // eight of the piece's corners) inside it by its winding number.
    let mut triangles: Vec<Vec<[DVec3; 3]>> = vec![Vec::new(); pieces.len()];
    for (face, corners) in work.faces.iter().enumerate() {
        let points: Vec<DVec3> = corners.iter().map(point).collect();
        if let Some(list) = piece_of.get(face).and_then(|piece| triangles.get_mut(*piece)) {
            list.extend(triangulate_face(&points).into_iter().filter_map(|[a, b, c]| Some([*points.get(a)?, *points.get(b)?, *points.get(c)?])));
        }
    }
    let probes: Vec<Vec<DVec3>> = pieces
        .iter()
        .map(|faces| {
            let corners: Vec<u32> =
                faces.iter().filter_map(|face| work.faces.get(*face)).flatten().copied().collect::<BTreeSet<u32>>().into_iter().collect();
            let stride = corners.len().div_ceil(8).max(1);
            corners.iter().step_by(stride).map(point).collect()
        })
        .collect();
    let slack = weld * 10.0;
    let mut containers: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
    for (inner, ((low, high), probe)) in boxes.iter().zip(&probes).enumerate() {
        for (outer, (outer_low, outer_high)) in boxes.iter().enumerate() {
            if inner == outer || low.cmplt(*outer_low - slack).any() || high.cmpgt(*outer_high + slack).any() {
                continue;
            }
            let Some(surface) = triangles.get(outer) else { continue };
            if !probe.is_empty()
                && probe.iter().all(|point| winding_number(*point, surface).abs() > 0.5)
                && let Some(list) = containers.get_mut(inner)
            {
                list.push(outer);
            }
        }
    }
    // A piece that bounds no volume (faces lying back to back), or less than a cube a hundred
    // weld distances across (a sliver an earlier cut left behind), is no solid: it is left out.
    let debris = (f64::from(weld) * 100.0).powi(3);
    let hollow: Vec<bool> = volumes
        .iter()
        .zip(&boxes)
        .map(|(volume, (low, high))| volume.abs() <= (1e-7 * f64::from((*high - *low).length()).powi(3)).max(debris).max(1e-30))
        .collect();
    let depth =
        |piece: usize| containers.get(piece).map_or(0, |list| list.iter().filter(|outer| !hollow.get(**outer).copied().unwrap_or(true)).count());
    for (piece, faces) in pieces.iter().enumerate() {
        let outward = depth(piece) % 2 == 0;
        let volume = volumes.get(piece).copied().unwrap_or(0.0);
        if volume != 0.0 && (volume > 0.0) != outward {
            for face in faces {
                if let Some(corners) = work.faces.get_mut(*face) {
                    corners.reverse();
                }
            }
        }
    }
    if imbalance(&work.faces) != 0 {
        return Err(BooleanError::Open { input, edges: imbalance(&work.faces) / 2 });
    }
    // Each outer piece with the cavities directly inside it is one solid.
    let mut root: Vec<usize> = (0..pieces.len()).collect();
    for piece in 0..pieces.len() {
        let own = depth(piece);
        if own % 2 == 1
            && let Some(outer) = containers.get(piece).and_then(|list| list.iter().find(|outer| depth(**outer) + 1 == own))
            && let Some(slot) = root.get_mut(piece)
        {
            *slot = *outer;
        }
    }
    let mut solids: Vec<Solid> = Vec::new();
    let mut solid_of: HashMap<usize, usize> = HashMap::new();
    for (piece, owner) in root.iter().enumerate() {
        if *owner == piece
            && !hollow.get(piece).copied().unwrap_or(true)
            && let Some((low, high)) = boxes.get(piece)
        {
            solid_of.insert(piece, solids.len());
            solids.push(Solid { polygons: Vec::new(), low: *low, high: *high });
        }
    }
    for (face, corners) in work.faces.iter().enumerate() {
        let Some(piece) = piece_of.get(face).filter(|piece| !hollow.get(**piece).copied().unwrap_or(true)) else { continue };
        let Some(owner) = root.get(*piece) else { continue };
        let Some(solid) = solid_of.get(owner).and_then(|index| solids.get_mut(*index)) else { continue };
        let points: Vec<DVec3> = corners.iter().map(point).collect();
        for [a, b, c] in triangulate_face(&points) {
            let (Some(&a), Some(&b), Some(&c)) = (points.get(a), points.get(b), points.get(c)) else { continue };
            if let Some(plane) = Plane::from_points(a, b, c) {
                solid.polygons.push(Polygon { points: vec![a, b, c], plane });
            }
        }
    }
    Ok(solids)
}

/// Turns faces so neighbours across every edge two faces share run it in opposite directions.
fn orient_patches(faces: &mut [Vec<u32>], by_edge: &HashMap<(u32, u32), Vec<usize>>) {
    let mut seen = vec![false; faces.len()];
    for start in 0..faces.len() {
        if seen.get(start).copied().unwrap_or(true) {
            continue;
        }
        if let Some(flag) = seen.get_mut(start) {
            *flag = true;
        }
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            let Some(face) = faces.get(current).cloned() else { continue };
            for (a, b) in face_edges(&face) {
                let Some(sharing) = by_edge.get(&(a.min(b), a.max(b))) else { continue };
                // Only a plain edge between two faces tells how the neighbour must turn.
                if sharing.len() != 2 {
                    continue;
                }
                for &other in sharing {
                    if seen.get(other).copied().unwrap_or(true) {
                        continue;
                    }
                    if let Some(flag) = seen.get_mut(other) {
                        *flag = true;
                    }
                    if let Some(corners) = faces.get_mut(other)
                        && face_edges(corners).any(|(c, d)| c == a && d == b)
                    {
                        corners.reverse();
                    }
                    queue.push_back(other);
                }
            }
        }
    }
}

/// Points closer than `distance` become one (the first of them), and faces follow as simple
/// loops; unlike [`Mesh::weld`], a face that comes to touch itself is split, not dropped, so the
/// surface stays as closed as it was.
fn join_coincident(mesh: &mut Mesh, distance: f32) {
    let cell = distance.max(1e-12);
    let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(mesh.positions.len());
    for (index, point) in mesh.positions.iter().enumerate() {
        let key = ((point.x / cell).floor() as i64, (point.y / cell).floor() as i64, (point.z / cell).floor() as i64);
        let mut found = None;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for candidate in grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)).map_or(&[][..], Vec::as_slice) {
                        if mesh.positions.get(*candidate as usize).is_some_and(|other| other.distance(*point) <= distance) {
                            found = Some(*candidate);
                            break 'search;
                        }
                    }
                }
            }
        }
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        remap.push(found.unwrap_or_else(|| {
            grid.entry(key).or_default().push(index);
            index
        }));
    }
    for face in &mut mesh.faces {
        for corner in face.iter_mut() {
            if let Some(target) = remap.get(*corner as usize) {
                *corner = *target;
            }
        }
    }
    clean_faces(mesh);
    mesh.remove_unused_vertices();
}

/// Six times the signed volume a face's fan adds about the origin.
fn face_volume(face: &[u32], point: &impl Fn(&u32) -> DVec3) -> f64 {
    let Some(first) = face.first().map(point) else { return 0.0 };
    face.windows(2).skip(1).map(|pair| if let [b, c] = pair { first.dot(point(b).cross(point(c))) } else { 0.0 }).sum::<f64>() / 6.0
}

/// How many times the closed surface `triangles` winds around `point` (±1 inside, 0 outside).
fn winding_number(point: DVec3, triangles: &[[DVec3; 3]]) -> f64 {
    let total: f64 = triangles
        .iter()
        .map(|[a, b, c]| {
            let (a, b, c) = (*a - point, *b - point, *c - point);
            let (la, lb, lc) = (a.length(), b.length(), c.length());
            let numerator = a.dot(b.cross(c));
            let denominator = la * lb * lc + a.dot(b) * lc + a.dot(c) * lb + b.dot(c) * la;
            2.0 * numerator.atan2(denominator)
        })
        .sum();
    total / (4.0 * std::f64::consts::PI)
}

/// The solids in groups whose bounds (grown by `gap`) do not meet, so each group is a valid
/// solid on its own however the solids overlap one another.
fn layers(solids: Vec<Solid>, gap: f32) -> Vec<Vec<Polygon>> {
    /// A box as its low and high corners.
    type Bounds = (Vec3, Vec3);
    let mut layers: Vec<(Vec<Polygon>, Vec<Bounds>)> = Vec::new();
    for solid in solids {
        let meets = |(low, high): &Bounds| solid.low.cmple(*high + gap).all() && low.cmple(solid.high + gap).all();
        match layers.iter_mut().find(|(_, boxes)| !boxes.iter().any(meets)) {
            Some((polygons, boxes)) => {
                boxes.push((solid.low, solid.high));
                polygons.extend(solid.polygons);
            }
            None => layers.push((solid.polygons, vec![(solid.low, solid.high)])),
        }
    }
    layers.into_iter().map(|(polygons, _)| polygons).collect()
}

/// Polygons to a mesh, joining points closer than `tolerance`. A polygon whose points join into
/// a loop that touches itself is split into simple loops.
fn assemble(polygons: &[Polygon], tolerance: f64) -> Mesh {
    let cell = tolerance.max(1e-12);
    let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut points: Vec<DVec3> = Vec::new();
    let mut find = |point: DVec3| -> u32 {
        let key = ((point.x / cell).round() as i64, (point.y / cell).round() as i64, (point.z / cell).round() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for index in list {
                            if points.get(*index as usize).is_some_and(|other| other.distance(point) <= tolerance) {
                                return *index;
                            }
                        }
                    }
                }
            }
        }
        let index = u32::try_from(points.len()).unwrap_or(u32::MAX);
        points.push(point);
        grid.entry(key).or_default().push(index);
        index
    };
    let mut faces = Vec::new();
    for polygon in polygons {
        let face: Vec<u32> = polygon.points.iter().map(|point| find(*point)).collect();
        faces.extend(simple_cycles(&face));
    }
    Mesh { positions: points.iter().map(|point| point.as_vec3()).collect(), faces, ..Default::default() }
}

/// A face's corners as simple loops: repeated neighbours dropped and, where the loop comes back
/// to a corner it already passed, split there. Every directed edge of the face stays in exactly
/// one loop, except loops of two corners (an edge there and back), which are dropped whole.
fn simple_cycles(face: &[u32]) -> Vec<Vec<u32>> {
    let mut walk = face.to_vec();
    walk.dedup();
    while walk.len() > 1 && walk.first() == walk.last() {
        walk.pop();
    }
    if walk.len() < 3 {
        return Vec::new();
    }
    if walk.iter().collect::<BTreeSet<_>>().len() == walk.len() {
        return vec![walk];
    }
    let mut out = Vec::new();
    let mut stack: Vec<u32> = Vec::with_capacity(walk.len());
    let mut at: HashMap<u32, usize> = HashMap::new();
    for vertex in walk {
        match at.get(&vertex).copied() {
            Some(index) => {
                let rest = stack.split_off(index + 1);
                for removed in &rest {
                    at.remove(removed);
                }
                if rest.len() >= 2 {
                    let mut cycle = vec![vertex];
                    cycle.extend(rest);
                    out.push(cycle);
                }
            }
            None => {
                at.insert(vertex, stack.len());
                stack.push(vertex);
            }
        }
    }
    if stack.len() >= 3 {
        out.push(stack);
    }
    out
}

/// Every face as simple loops (see [`simple_cycles`]).
fn clean_faces(mesh: &mut Mesh) {
    let faces = std::mem::take(&mut mesh.faces);
    mesh.faces = faces.iter().flat_map(|face| simple_cycles(face)).collect();
}

/// How many directed face edges have no partner running the other way. Zero for a closed,
/// consistently wound surface (an edge four faces share counts as two pairs).
fn imbalance(faces: &[Vec<u32>]) -> usize {
    let mut balance: HashMap<(u32, u32), i64> = HashMap::new();
    for face in faces {
        for (a, b) in face_edges(face) {
            *balance.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    balance.values().map(|value| usize::try_from(value.unsigned_abs()).unwrap_or(usize::MAX)).fold(0usize, usize::saturating_add)
}

fn signed_volume(mesh: &Mesh) -> f64 {
    let point = |index: &u32| mesh.positions.get(*index as usize).map_or(DVec3::ZERO, |point| point.as_dvec3());
    mesh.faces.iter().map(|face| face_volume(face, &point)).sum()
}

/// Closes T-junctions and hairline gaps, then drops faces lying back to back, merges coplanar
/// neighbours, dissolves straight-through vertices, and drops flat faces. Each of those last four
/// steps is kept only when it leaves the surface as closed as it was and its volume unchanged.
fn tidy(mesh: &mut Mesh) {
    split_t_junctions(mesh);
    clean_faces(mesh);
    close_gaps(mesh);
    guarded(mesh, drop_back_to_back);
    guarded(mesh, merge_coplanar);
    guarded(mesh, dissolve_straight);
    guarded(mesh, drop_flat_faces);
    mesh.remove_unused_vertices();
}

/// Runs `stage` on a copy and keeps it unless it opened the surface or changed its volume.
fn guarded(mesh: &mut Mesh, stage: fn(&mut Mesh)) {
    let mut trial = mesh.clone();
    stage(&mut trial);
    clean_faces(&mut trial);
    let before = signed_volume(mesh);
    let size = f64::from(mesh.bounds(glam::Mat4::IDENTITY).size().length());
    let allowed = 1e-7 * (before.abs() + size * size * size) + 1e-12;
    if imbalance(&trial.faces) <= imbalance(&mesh.faces) && (signed_volume(&trial) - before).abs() <= allowed {
        *mesh = trial;
    }
}

/// Inserts into every face edge the vertices lying on it, so neighbours share their corners.
fn split_t_junctions(mesh: &mut Mesh) {
    let scale = mesh.bounds(glam::Mat4::IDENTITY).size().length().max(1e-3) * 1e-5;
    split_t_junctions_within(mesh, scale, None);
}

/// The directed edges without a partner running the other way, and their ends.
fn unmatched_vertices(faces: &[Vec<u32>]) -> std::collections::HashSet<u32> {
    let mut balance: HashMap<(u32, u32), i64> = HashMap::new();
    for face in faces {
        for (a, b) in face_edges(face) {
            *balance.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    balance.into_iter().filter(|(_, value)| *value != 0).flat_map(|((a, b), _)| [a, b]).collect()
}

/// The most loose ends [`close_gaps`] looks at.
const MAX_LOOSE_ENDS: usize = 4096;

/// Where the cut left edges without partners (points of one crossing a hair apart, or a point
/// just off its neighbour's edge), joins those edges' ends that lie within `tolerance` of one
/// another and closes the T-junctions among them, at growing tolerances up to 1e-4 of the
/// size. Kept only while it leaves fewer unmatched edges and the volume as it was.
fn close_gaps(mesh: &mut Mesh) {
    let size = mesh.bounds(glam::Mat4::IDENTITY).size().length().max(1e-3);
    for factor in [1e-5, 3e-5, 1e-4] {
        let open = imbalance(&mesh.faces);
        if open == 0 {
            return;
        }
        let loose = unmatched_vertices(&mesh.faces);
        if loose.len() > MAX_LOOSE_ENDS {
            return;
        }
        let tolerance = size * factor;
        let mut trial = mesh.clone();
        let mut loose: Vec<u32> = loose.into_iter().collect();
        loose.sort_unstable();
        let mut remap: HashMap<u32, u32> = HashMap::new();
        for (slot, vertex) in loose.iter().enumerate() {
            if remap.contains_key(vertex) {
                continue;
            }
            let Some(&here) = trial.positions.get(*vertex as usize) else { continue };
            for other in loose.iter().skip(slot + 1) {
                if !remap.contains_key(other) && trial.positions.get(*other as usize).is_some_and(|point| point.distance(here) <= tolerance) {
                    remap.insert(*other, *vertex);
                }
            }
        }
        for face in &mut trial.faces {
            for corner in face.iter_mut() {
                if let Some(target) = remap.get(corner) {
                    *corner = *target;
                }
            }
        }
        clean_faces(&mut trial);
        let loose: std::collections::HashSet<u32> = unmatched_vertices(&trial.faces);
        split_t_junctions_within(&mut trial, tolerance, Some(&loose));
        clean_faces(&mut trial);
        let before = signed_volume(mesh);
        let allowed = 1e-5 * (before.abs() + f64::from(size).powi(3)) + 1e-12;
        if imbalance(&trial.faces) < open && (signed_volume(&trial) - before).abs() <= allowed {
            *mesh = trial;
        }
    }
}

/// Inserts into face edges the vertices lying within `scale` of them; with `only`, just into
/// edges between those vertices and just those vertices.
fn split_t_junctions_within(mesh: &mut Mesh, scale: f32, only: Option<&std::collections::HashSet<u32>>) {
    let positions = mesh.positions.clone();
    let chosen = |index: u32| only.is_none_or(|set| set.contains(&index));
    // The vertices by X, so each edge only looks at those within its own X range.
    let mut order: Vec<u32> = (0..u32::try_from(positions.len()).unwrap_or(u32::MAX)).filter(|index| chosen(*index)).collect();
    let x = |index: &u32| positions.get(*index as usize).map_or(0.0, |point| point.x);
    order.sort_by(|p, q| x(p).total_cmp(&x(q)));
    let xs: Vec<f32> = order.iter().map(x).collect();
    for face in &mut mesh.faces {
        let mut rebuilt = Vec::with_capacity(face.len());
        for (a, b) in face_edges(face) {
            rebuilt.push(a);
            let (Some(&pa), Some(&pb)) = (positions.get(a as usize), positions.get(b as usize)) else { continue };
            let direction = pb - pa;
            let length_squared = direction.length_squared();
            if length_squared <= 0.0 || !chosen(a) || !chosen(b) {
                continue;
            }
            let (low, high) = (pa.min(pb) - Vec3::splat(scale), pa.max(pb) + Vec3::splat(scale));
            let first = xs.partition_point(|value| *value < low.x);
            let mut on: Vec<(f32, u32)> = Vec::new();
            for (value, index) in xs.iter().zip(&order).skip(first) {
                if *value > high.x {
                    break;
                }
                let Some(point) = positions.get(*index as usize) else { continue };
                if *index == a || *index == b || point.cmplt(low).any() || point.cmpgt(high).any() {
                    continue;
                }
                let t = (*point - pa).dot(direction) / length_squared;
                if t <= 1e-6 || t >= 1.0 - 1e-6 {
                    continue;
                }
                if (pa + direction * t).distance(*point) <= scale {
                    on.push((t, *index));
                }
            }
            on.sort_by(|p, q| p.0.total_cmp(&q.0));
            rebuilt.extend(on.into_iter().map(|(_, index)| index));
        }
        *face = rebuilt;
    }
}

/// Whether two faces lie in one plane, facing the same way: every corner of both within
/// `tolerance` of the plane of the larger one (whose normal is the better known; a sliver's own
/// normal may be far off).
fn coplanar(mesh: &Mesh, a: &[u32], b: &[u32], tolerance: f32) -> bool {
    let (na, nb) = (newell_vector(&mesh.face_positions(a)), newell_vector(&mesh.face_positions(b)));
    if na.dot(nb) <= 0.0 {
        return false;
    }
    let (reference, normal) = if na.length_squared() >= nb.length_squared() { (a, na) } else { (b, nb) };
    let normal = normal.normalize_or_zero();
    if normal == Vec3::ZERO {
        return false;
    }
    let offset = normal.dot(mesh.face_center(reference));
    a.iter().chain(b).all(|index| mesh.positions.get(*index as usize).is_some_and(|point| (normal.dot(*point) - offset).abs() <= tolerance))
}

/// Joins neighbouring faces in one plane into one polygon, while the result stays simple.
fn merge_coplanar(mesh: &mut Mesh) {
    let tolerance = mesh.bounds(glam::Mat4::IDENTITY).size().length().max(1e-3) * 1e-5;
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < 64 {
        changed = false;
        rounds += 1;
        let mut owner: HashMap<(u32, u32), usize> = HashMap::new();
        for (index, face) in mesh.faces.iter().enumerate() {
            for edge in face_edges(face) {
                owner.insert(edge, index);
            }
        }
        let mut gone = vec![false; mesh.faces.len()];
        let mut merged_faces: Vec<Vec<u32>> = Vec::new();
        for index in 0..mesh.faces.len() {
            if gone.get(index).copied().unwrap_or(true) {
                continue;
            }
            let Some(face) = mesh.faces.get(index).cloned() else { continue };
            let mut result = None;
            for (u, v) in face_edges(&face) {
                let Some(&other) = owner.get(&(v, u)) else { continue };
                if other == index || gone.get(other).copied().unwrap_or(true) {
                    continue;
                }
                let Some(neighbour) = mesh.faces.get(other) else { continue };
                if !coplanar(mesh, &face, neighbour, tolerance) {
                    continue;
                }
                if let Some(joined) = splice(&face, neighbour, u, v) {
                    result = Some((other, joined));
                    break;
                }
            }
            if let Some((other, joined)) = result {
                if let Some(flag) = gone.get_mut(index) {
                    *flag = true;
                }
                if let Some(flag) = gone.get_mut(other) {
                    *flag = true;
                }
                merged_faces.push(joined);
                changed = true;
            }
        }
        let mut next: Vec<Vec<u32>> =
            mesh.faces.iter().enumerate().filter(|(index, _)| !gone.get(*index).copied().unwrap_or(true)).map(|(_, face)| face.clone()).collect();
        next.extend(merged_faces);
        mesh.faces = next;
    }
}

/// `a` (with edge u -> v) and `b` (with v -> u) as one polygon, or `None` when the join would
/// not be a simple loop. Every other edge of both keeps its direction, so neighbours still match.
fn splice(a: &[u32], b: &[u32], u: u32, v: u32) -> Option<Vec<u32>> {
    let at_v = a.iter().position(|vertex| *vertex == v)?;
    let at_u = b.iter().position(|vertex| *vertex == u)?;
    // a from v round to u, then b's inside from after u to before v.
    let first: Vec<u32> = (0..a.len()).filter_map(|step| a.get((at_v + step) % a.len()).copied()).collect();
    let second: Vec<u32> = (1..b.len().saturating_sub(1)).filter_map(|step| b.get((at_u + step) % b.len()).copied()).collect();
    let mut joined = first;
    joined.extend(second);
    // Remove there-and-back spikes left where the two shared more than one edge.
    let mut guard = 0;
    loop {
        guard += 1;
        let count = joined.len();
        if count < 3 || guard > 4096 {
            break;
        }
        let spike = (0..count).find(|i| joined.get((i + count - 1) % count) == joined.get((i + 1) % count));
        let Some(i) = spike else { break };
        let (first_removed, second_removed) = (i, (i + 1) % count);
        let (high, low) = (first_removed.max(second_removed), first_removed.min(second_removed));
        joined.remove(high);
        joined.remove(low);
    }
    let distinct: BTreeSet<u32> = joined.iter().copied().collect();
    (joined.len() >= 3 && distinct.len() == joined.len()).then_some(joined)
}

/// Removes vertices that only continue a straight edge (two neighbours, in line) from every
/// face that has them, so the faces either side keep matching edges.
fn dissolve_straight(mesh: &mut Mesh) {
    let mut neighbours: HashMap<u32, BTreeSet<u32>> = HashMap::new();
    for face in &mesh.faces {
        for (a, b) in face_edges(face) {
            neighbours.entry(a).or_default().insert(b);
            neighbours.entry(b).or_default().insert(a);
        }
    }
    let positions = &mesh.positions;
    let straight: std::collections::HashSet<u32> = neighbours
        .iter()
        .filter(|(vertex, around)| {
            let ends: Vec<u32> = around.iter().copied().collect();
            let [a, b] = ends.as_slice() else { return false };
            let (Some(&p), Some(&pa), Some(&pb)) = (positions.get(**vertex as usize), positions.get(*a as usize), positions.get(*b as usize)) else {
                return false;
            };
            let (da, db) = ((pa - p).normalize_or_zero(), (pb - p).normalize_or_zero());
            da.dot(db) < -1.0 + 1e-6
        })
        .map(|(vertex, _)| *vertex)
        .collect();
    if straight.is_empty() {
        return;
    }
    for face in &mut mesh.faces {
        face.retain(|vertex| !straight.contains(vertex));
    }
}

/// Drops pairs of faces on the same corners wound opposite ways (back to back, they bound
/// nothing).
fn drop_back_to_back(mesh: &mut Mesh) {
    let canonical = |face: &[u32]| -> Vec<u32> {
        let start = face.iter().enumerate().min_by_key(|(_, vertex)| **vertex).map_or(0, |(slot, _)| slot);
        (0..face.len()).filter_map(|step| face.get((start + step) % face.len()).copied()).collect()
    };
    let mut open: HashMap<Vec<u32>, Vec<usize>> = HashMap::new();
    let mut gone = vec![false; mesh.faces.len()];
    for (index, face) in mesh.faces.iter().enumerate() {
        let mut reversed = face.clone();
        reversed.reverse();
        if let Some(partner) = open.get_mut(&canonical(&reversed)).and_then(Vec::pop) {
            for slot in [partner, index] {
                if let Some(flag) = gone.get_mut(slot) {
                    *flag = true;
                }
            }
        } else {
            open.entry(canonical(face)).or_default().push(index);
        }
    }
    let mut index = 0;
    mesh.faces.retain(|_| {
        index += 1;
        !gone.get(index - 1).copied().unwrap_or(false)
    });
}

/// Drops faces without area.
fn drop_flat_faces(mesh: &mut Mesh) {
    let positions = &mesh.positions;
    mesh.faces.retain(|face| {
        let points: Vec<Vec3> = face.iter().filter_map(|index| positions.get(*index as usize).copied()).collect();
        newell_vector(&points).length() > 1e-12
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiers::boundary_edges;
    use crate::primitives::Primitive;

    fn cube_at(offset: Vec3) -> Mesh {
        let mut mesh = Primitive::Cube { size: 2.0 }.build().unwrap();
        mesh.transform(glam::Mat4::from_translation(offset));
        mesh
    }

    fn volume(mesh: &Mesh) -> f32 {
        mesh.faces
            .iter()
            .map(|face| {
                let points = mesh.face_positions(face);
                let first = points[0];
                points.windows(2).skip(1).map(|pair| first.dot(pair[0].cross(pair[1]))).sum::<f32>()
            })
            .sum::<f32>()
            / 6.0
    }

    // An exact solver gives 14 vertices / 9 faces, 20 / 12, and 8 / 6.
    #[test]
    fn two_cubes_match_the_reference() {
        let a = cube_at(Vec3::ZERO);
        let b = cube_at(Vec3::ONE);
        for (operation, (vertices, faces), expected_volume, (low, high)) in [
            (Operation::Difference, (14, 9), 7.0, (Vec3::splat(-1.0), Vec3::splat(1.0))),
            (Operation::Union, (20, 12), 15.0, (Vec3::splat(-1.0), Vec3::splat(2.0))),
            (Operation::Intersect, (8, 6), 1.0, (Vec3::ZERO, Vec3::ONE)),
        ] {
            let out = boolean(&a, &b, operation).unwrap();
            assert!(boundary_edges(&out).is_empty(), "{operation:?} is closed");
            assert!((volume(&out) - expected_volume).abs() < 1e-4, "{operation:?} volume {}", volume(&out));
            let bounds = out.bounds(glam::Mat4::IDENTITY);
            assert!(bounds.min.abs_diff_eq(low, 1e-5) && bounds.max.abs_diff_eq(high, 1e-5), "{operation:?} {bounds:?}");
            assert_eq!((out.positions.len(), out.faces.len()), (vertices, faces), "{operation:?}");
        }
    }

    #[test]
    fn a_sphere_cut_from_a_cube_stays_closed() {
        let a = cube_at(Vec3::ZERO);
        let mut sphere = Primitive::UvSphere { segments: 16, rings: 8, radius: 1.0 }.build().unwrap();
        sphere.transform(glam::Mat4::from_translation(Vec3::new(1.0, 0.0, 0.3)));
        let out = boolean(&a, &sphere, Operation::Difference).unwrap();
        assert!(boundary_edges(&out).is_empty());
        let v = volume(&out);
        assert!(v > 4.0 && v < 8.0, "volume {v}");
    }

    #[test]
    fn disjoint_and_too_large_inputs() {
        let a = cube_at(Vec3::ZERO);
        let far = cube_at(Vec3::splat(10.0));
        assert!((volume(&boolean(&a, &far, Operation::Union).unwrap()) - 16.0).abs() < 1e-3);
        assert!((volume(&boolean(&a, &far, Operation::Difference).unwrap()) - 8.0).abs() < 1e-3);
        let huge = Primitive::UvSphere { segments: 400, rings: 200, radius: 1.0 }.build().unwrap();
        assert!(boolean(&a, &huge, Operation::Union).is_none());
    }
}
