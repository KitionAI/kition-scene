// What a sun sees of the meshes. Whoever puts this into a module gives `there(p: Point) -> f32` too, how
// much of a surface is there.

struct Dimmed {
    count: atomic<u32>,
    first: array<atomic<u32>>,
}

struct Laid {
    depth: f32,
    stops: f32,
    next: u32,
    spare: u32,
}

// Which map is drawn.
@group(3) @binding(0) var<uniform> casting: vec4u;
@group(3) @binding(1) var<storage, read_write> dims_first: Dimmed;
@group(3) @binding(2) var<storage, read_write> dims: array<Laid>;
@group(3) @binding(3) var solid: texture_depth_2d;

@vertex
fn caster(@builtin(vertex_index) vertex: u32, @builtin(instance_index) record: u32) -> Seen {
    let s = &sheets[casting.x];
    let triangle = vertex / 3u;
    let first = records[record].triangles + 4u * triangle;
    let world = records[record].world;
    let a = moved_by(world, vertex_place(record, words[first]));
    let b = moved_by(world, vertex_place(record, words[first + 1u]));
    let c = moved_by(world, vertex_place(record, words[first + 2u]));
    var seen: Seen;
    seen.record = record;
    seen.triangle = triangle;
    if (records[record].far_side != 0u && dot(cross(b - a, c - a) * records[record].mirror, (*s).toward) > 0.0) {
        seen.place = vec4f(0.0, 0.0, -1.0, 1.0);
        return seen;
    }
    var corners = array<vec3f, 3>(a, b, c);
    let at = vec4f(corners[vertex % 3u], 1.0);
    seen.place = vec4f(((*s).view_projection * at).xy, (dot((*s).depth_row, at) - (*s).low) / (*s).range, 1.0);
    return seen;
}

// How much of the light a surface stops at a texel.
fn stopping(seen: Seen) -> f32 {
    let s = &sheets[casting.x];
    let first = records[seen.record].triangles + 4u * seen.triangle;
    let way = (*s).view_projection * records[seen.record].world;
    let a = way * vec4f(vertex_place(seen.record, words[first]), 1.0);
    let b = way * vec4f(vertex_place(seen.record, words[first + 1u]), 1.0);
    let c = way * vec4f(vertex_place(seen.record, words[first + 2u]), 1.0);
    let shares = shares_at(spot(vec2u(seen.place.xy), vec2u((*s).size)), a, b, c);
    var p = seen_along(point_of(seen.record, seen.triangle, shares), (*s).toward);
    // A shadow knows no tangents.
    p.tangent = vec4f(0.0);
    let share = there(p);
    if (records[seen.record].alpha_mode == 1u) { return select(0.0, 1.0, share >= records[seen.record].cutoff); }
    return clamp(share, 0.0, 1.0);
}

// Where it stops all light.
@fragment
fn stops(seen: Seen) { if (stopping(seen) < 1.0) { discard; } }

// Where it stops part of it.
@fragment
fn dims_light(seen: Seen) {
    let here = vec2u(seen.place.xy);
    if (seen.place.z >= textureLoad(solid, here, 0)) { discard; }
    let share = stopping(seen);
    if (share <= 0.0 || share >= 1.0) { discard; }
    if (atomicLoad(&dims_first.count) >= COUNTED) { discard; }
    let at = atomicAdd(&dims_first.count, 1u);
    if (at >= frame.dims_room) { discard; }
    let next = atomicExchange(&dims_first.first[sheets[casting.x].dimmed + here.y * sheets[casting.x].size + here.x - 1u], at + 1u);
    dims[at] = Laid(seen.place.z, share, next, 0u);
}
