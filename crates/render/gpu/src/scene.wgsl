// The picture's meshes as the GPU reads them, and the point of a surface that a sample sees.

const NOTHING = 0xffffffffu;
// More of anything are not counted: far more than there can be room for.
const COUNTED = 0xf0000000u;

struct Frame {
    // The camera's space (X right, Y up, Z ahead) to the world's and back.
    camera_to_world: mat4x4f,
    world_to_camera: mat4x4f,
    // The band of the picture being drawn, in clip space: scale and shift.
    scale: vec2f,
    shift: vec2f,
    eye: vec3f,
    perspective: u32,
    // Which way the camera looks, when it sees along parallel lines.
    along: vec3f,
    lamps: u32,
    background: vec3f,
    // Samples each way in a pixel.
    grid: u32,
    // The whole picture's size, the band's first sample, and the band's size.
    size: vec2u,
    corner: vec2u,
    band: vec2u,
    // How many see-through layers there is room for.
    room: u32,
    // How many places of shadow maps that are dimmed, and how many places that rays start from.
    dims_room: u32,
    starts_room: u32,
    // Whether corners get less light from all around.
    occluded: u32,
    // How far the rays go that find the light which comes back there.
    reach: f32,
    spare: u32,
}

struct Record {
    world: mat4x4f,
    from_world: mat4x4f,
    clip: mat4x4f,
    normals: mat3x3f,
    box_low: vec3f,
    // Where the mesh's parts begin among the words.
    positions: u32,
    box_size: vec3f,
    triangles: u32,
    face_normals: u32,
    // Of vertices or of triangles' corners, as `smoothness` says.
    corner_normals: u32,
    smoothness: u32,
    uvs: u32,
    tangents: u32,
    attributes: u32,
    attribute_count: u32,
    constants: u32,
    // How much of the front and the back is there, and how much must be for a sample to count.
    sides: vec2f,
    least: f32,
    mirror: f32,
    object: u32,
    kind: u32,
    closed: u32,
    // How alpha is read: 0 not at all, 1 clipped, 2 blended.
    alpha_mode: u32,
    cutoff: f32,
    // Lights see only its far side, as its near side hides that and nothing else.
    far_side: u32,
    // Where the numbers begin that say how much of it is there.
    sheet: u32,
    // Whether light that comes back from what is close shows on it.
    receives: u32,
    // Where the values begin that it has as a whole.
    own: u32,
    spare_a: u32,
    spare_b: u32,
    spare_c: u32,
}

// A sun's shadow map: what it sees, as depths from 0, the nearest, to 1, nothing.
struct Sheet {
    view_projection: mat4x4f,
    // The distance of a point, as a dot product with (point, 1).
    depth_row: vec4f,
    // Towards the sun.
    toward: vec3f,
    size: u32,
    texel: f32,
    // The distance of a depth of 0, and how much farther one of 1 is.
    low: f32,
    range: f32,
    // Where the lists of what dims its texels begin, unless nothing does.
    dimmed: u32,
}

const FLAT = 0u;
const VERTICES = 1u;
const CORNERS = 2u;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> words: array<u32>;
@group(0) @binding(2) var<storage, read> records: array<Record>;
@group(0) @binding(3) var<storage, read> sheets: array<Sheet>;

fn number(at: u32) -> f32 { return bitcast<f32>(words[at]); }
fn object_to_world(record: u32) -> mat4x4f { return records[record].world; }
fn world_to_object(record: u32) -> mat4x4f { return records[record].from_world; }
fn camera_to_world() -> mat4x4f { return frame.camera_to_world; }
fn world_to_camera() -> mat4x4f { return frame.world_to_camera; }
fn box_low(record: u32) -> vec3f { return records[record].box_low; }
fn box_size(record: u32) -> vec3f { return records[record].box_size; }

fn attribute_of(p: Point, index: u32) -> vec4f {
    let first = records[p.record].attributes + (p.triangle * records[p.record].attribute_count + index) * 12u;
    let a = color(first);
    return a + (color(first + 4u) - a) * p.shares.x + (color(first + 8u) - a) * p.shares.y;
}

fn own_of(p: Point, index: u32) -> vec4f { return color(records[p.record].own + 4u * index); }

fn vertex_place(record: u32, vertex: u32) -> vec3f { return vector(records[record].positions + 3u * vertex); }

fn turned_normal(record: u32, normal: vec3f) -> vec3f { return unit_or_zero(records[record].normals * normal); }

struct Seen {
    @builtin(position) @invariant place: vec4f,
    @location(0) @interpolate(flat, either) record: u32,
    @location(1) @interpolate(flat, either) triangle: u32,
}

@vertex
fn corner(@builtin(vertex_index) vertex: u32, @builtin(instance_index) record: u32) -> Seen {
    let triangle = vertex / 3u;
    let first = records[record].triangles + 4u * triangle;
    var seen: Seen;
    seen.record = record;
    seen.triangle = triangle;
    if (records[record].closed != 0u) {
        // The front of a closed mesh hides the triangles that are turned away.
        let point = moved_by(records[record].world, vertex_place(record, words[first]));
        let normal = turned_normal(record, vector(records[record].face_normals + 3u * words[first + 3u]));
        if (dot(normal, select(frame.along, point - frame.eye, frame.perspective != 0u)) > 0.0) {
            seen.place = vec4f(0.0, 0.0, -1.0, 1.0);
            return seen;
        }
    }
    let clip = records[record].clip * vec4f(vertex_place(record, words[first + vertex % 3u]), 1.0);
    seen.place = vec4f(clip.xy * frame.scale + frame.shift * clip.w, clip.zw);
    return seen;
}

fn crossed(a: vec2f, b: vec2f) -> f32 { return a.x * b.y - a.y * b.x; }

// The second and third corner's share of the place where a triangle, whose corners are given in
// clip space, meets the ray through `at`. The corners are taken from the ray first, so that small
// triangles far away keep their precision.
fn shares_at(at: vec2f, a: vec4f, b: vec4f, c: vec4f) -> vec2f {
    let from_a = a.xy - at * a.w;
    let from_b = b.xy - at * b.w;
    let from_c = c.xy - at * c.w;
    let areas = vec3f(crossed(from_b, from_c), crossed(from_c, from_a), crossed(from_a, from_b));
    let area = areas.x + areas.y + areas.z;
    return select(vec2f(1.0 / 3.0), areas.yz / select(area, 1.0, area == 0.0), area != 0.0);
}

// Clip space's place of a sample, from the corner of a picture of `size` samples.
fn spot(place: vec2u, size: vec2u) -> vec2f { return (vec2f(place) + 0.5) / vec2f(size) * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0); }

// The shares of a triangle's second and third corner under a sample of the whole picture.
fn shares_under(record: u32, triangle: u32, place: vec2u) -> vec2f {
    let first = records[record].triangles + 4u * triangle;
    let clip = records[record].clip;
    let a = clip * vec4f(vertex_place(record, words[first]), 1.0);
    let b = clip * vec4f(vertex_place(record, words[first + 1u]), 1.0);
    let c = clip * vec4f(vertex_place(record, words[first + 2u]), 1.0);
    return shares_at(spot(place, frame.size), a, b, c);
}

// The point of a triangle under a sample of the whole picture, as the camera sees it.
fn point_at(record: u32, triangle: u32, place: vec2u) -> Point {
    var p = point_of(record, triangle, shares_under(record, triangle, place));
    p.place = place;
    return seen_along(p, unit_or_zero(frame.eye - p.position));
}

// The point of a triangle by the shares of its second and third corner, with the normals still on
// the triangle's own side.
fn point_of(record: u32, triangle: u32, shares: vec2f) -> Point {
    let r = &records[record];
    let first = (*r).triangles + 4u * triangle;
    let corners = vec4u(words[first], words[first + 1u], words[first + 2u], words[first + 3u]);
    var p: Point;
    p.record = record;
    p.triangle = triangle;
    p.shares = shares;
    p.constants = (*r).constants;
    let a = moved_by((*r).world, vertex_place(record, corners.x));
    let along_b = moved_by((*r).world, vertex_place(record, corners.y)) - a;
    let along_c = moved_by((*r).world, vertex_place(record, corners.z)) - a;
    p.position = a + along_b * shares.x + along_c * shares.y;
    p.true_normal = unit_or_zero(cross(along_b, along_c));
    if ((*r).smoothness == FLAT) {
        p.normal = turned_normal(record, vector((*r).face_normals + 3u * corners.w));
    } else {
        var normals = corners.xyz;
        if ((*r).smoothness == CORNERS) { normals = 3u * triangle + vec3u(0u, 1u, 2u); }
        let at_a = turned_normal(record, vector((*r).corner_normals + 3u * normals.x));
        let at_b = turned_normal(record, vector((*r).corner_normals + 3u * normals.y));
        let at_c = turned_normal(record, vector((*r).corner_normals + 3u * normals.z));
        p.normal = unit_or_zero(at_a + (at_b - at_a) * shares.x + (at_c - at_a) * shares.y);
    }
    if ((*r).uvs != NOTHING) {
        let uvs = (*r).uvs + 6u * triangle;
        let at_a = vec2f(number(uvs), number(uvs + 1u));
        let at_b = vec2f(number(uvs + 2u), number(uvs + 3u));
        let at_c = vec2f(number(uvs + 4u), number(uvs + 5u));
        p.uv = at_a + (at_b - at_a) * shares.x + (at_c - at_a) * shares.y;
    }
    if ((*r).tangents != NOTHING) {
        let tangents = (*r).tangents + 12u * triangle;
        p.tangent = turned_tangent(record, color(tangents)) * (1.0 - shares.x - shares.y)
            + turned_tangent(record, color(tangents + 4u)) * shares.x + turned_tangent(record, color(tangents + 8u)) * shares.y;
    }
    return p;
}

// The point with its normals on the side that is seen by whoever `incoming` leads to.
fn seen_along(from_side: Point, incoming: vec3f) -> Point {
    var p = from_side;
    let face = select(p.true_normal, -p.true_normal, dot(p.true_normal, p.normal) < 0.0);
    p.incoming = incoming;
    p.backfacing = dot(face, incoming) < 0.0;
    p.side = select(1.0, -1.0, p.backfacing);
    p.normal *= p.side;
    p.true_normal = face * p.side;
    return p;
}

fn fifth(x: f32) -> f32 { return x * x * x * x * x; }

// Whether the side of a surface that a point is seen from is there at all.
fn absent(p: Point) -> bool { return select(records[p.record].sides.x, records[p.record].sides.y, p.backfacing) <= 0.0; }

// What nodes are told of the light that a surface sends to the viewer where only its shape matters.
fn unlit(c: Closure, p: Point) -> vec3f { return c.emission; }

fn turned_tangent(record: u32, tangent: vec4f) -> vec4f {
    return vec4f(unit_or_zero(turned_by(records[record].world, tangent.xyz)), tangent.w * records[record].mirror);
}
