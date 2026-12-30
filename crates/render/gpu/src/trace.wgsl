// Follows the rays to what they meet first.

// A box of boxes, whose second child follows its first, or a box of triangles.
struct Box {
    low: vec3f,
    first: u32,
    high: vec3f,
    count: u32,
}

struct Starts {
    count: u32,
    room: u32,
    spare: vec2u,
    list: array<Start>,
}

struct Turn {
    // The rays that go on after the first turn are those that met something which is not there.
    turn: u32,
    // How many meshes stand still, where others move.
    moving: u32,
    spare: vec2u,
}

@group(3) @binding(0) var<uniform> now: Turn;
@group(3) @binding(1) var<storage, read> starts: Starts;
@group(3) @binding(2) var<storage, read_write> hits: array<u32>;
// What stands still, and what moves: first where the triangles begin, then the boxes, then the triangles.
@group(3) @binding(3) var<storage, read> still: array<vec4u>;
@group(3) @binding(4) var<storage, read> moving: array<vec4u>;
// The record of each mesh: those of the still, then those of the moving.
@group(3) @binding(5) var<storage, read> meshes: array<u32>;

fn tree(moves: bool, at: u32) -> vec4u {
    if (moves) { return moving[at]; }
    return still[at];
}

fn box(moves: bool, at: u32) -> Box {
    let low = tree(moves, 1u + 2u * at);
    let high = tree(moves, 2u + 2u * at);
    return Box(bitcast<vec3f>(low.xyz), low.w, bitcast<vec3f>(high.xyz), high.w);
}

struct Met {
    distance: f32,
    shares: vec2f,
    mesh: u32,
    triangle: u32,
}

// Where a ray enters a box, or a negative number when it misses it before `far`.
fn entered(own: Box, origin: vec3f, inverse: vec3f, far: f32) -> f32 {
    let a = (own.low - origin) * inverse;
    let b = (own.high - origin) * inverse;
    let nearer = min(a, b);
    let farther = max(a, b);
    let enters = max(max(nearer.x, nearer.y), max(nearer.z, 0.0));
    let leaves = min(min(farther.x, farther.y), min(farther.z, far));
    // Rounding must not lose a flat box.
    return select(-1.0, enters, enters <= leaves * 1.000001);
}

const DEEP = 64u;

fn follow(moves: bool, origin: vec3f, direction: vec3f, near: f32, best: ptr<function, Met>) {
    let inverse = 1.0 / select(direction, vec3f(1e-20), abs(direction) < vec3f(1e-20));
    let facets = tree(moves, 0u).x;
    var stack: array<u32, DEEP>;
    var top = 1u;
    while (top > 0u) {
        top--;
        let own = box(moves, stack[top]);
        if (entered(own, origin, inverse, (*best).distance) < 0.0) { continue; }
        if (own.count == 0u) {
            if (top + 2u > DEEP) { continue; }
            let one = entered(box(moves, own.first), origin, inverse, (*best).distance);
            let other = entered(box(moves, own.first + 1u), origin, inverse, (*best).distance);
            // The nearer one last, so that it is the next.
            let one_last = u32(other >= 0.0 && one < other);
            if (one >= 0.0) { stack[top + one_last] = own.first; }
            if (other >= 0.0) { stack[top + select(0u, 1u - one_last, one >= 0.0)] = own.first + 1u; }
            top += u32(one >= 0.0) + u32(other >= 0.0);
            continue;
        }
        for (var i = own.first; i < own.first + own.count; i++) {
            let a = tree(moves, facets + 3u * i);
            let b = tree(moves, facets + 3u * i + 1u);
            let c = tree(moves, facets + 3u * i + 2u);
            let edge1 = bitcast<vec3f>(b.xyz);
            let edge2 = bitcast<vec3f>(c.xyz);
            let p = cross(direction, edge2);
            let determinant = dot(edge1, p);
            if (abs(determinant) < 1e-12) { continue; }
            let s = origin - bitcast<vec3f>(a.xyz);
            let u = dot(s, p) / determinant;
            if (!(u >= 0.0 && u <= 1.0)) { continue; }
            let q = cross(s, edge1);
            let v = dot(direction, q) / determinant;
            if (v < 0.0 || u + v > 1.0) { continue; }
            let t = dot(edge2, q) / determinant;
            if (t > near && t < (*best).distance) { *best = Met(t, vec2f(u, v), select(0u, now.moving, moves) + a.w, b.w); }
        }
    }
}

@compute @workgroup_size(8, 8)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    let at = id.y * 1024u + id.x;
    if (at / 2u >= min(starts.count, frame.starts_room)) { return; }
    let hit = LAYER * at;
    let start = starts.list[at / 2u];
    let bias = start_bias(start);
    var near = bias;
    if (now.turn > 0u) {
        if (hits[hit + HIT_AGAIN] == 0u) { return; }
        near = bitcast<f32>(hits[hit + HIT_DISTANCE]);
    }
    hits[hit] = 0u;
    hits[hit + HIT_AGAIN] = 0u;
    for (var i = 0u; i < 3u; i++) { hits[hit + LAYER_LIGHT + i] = 0u; }
    let direction = start_direction(start, (at & 1u) != 0u);
    let origin = start.position + start.normal * bias;
    var best = Met(frame.reach, vec2f(0.0), NOTHING, 0u);
    follow(false, origin, direction, near, &best);
    if (now.moving != NOTHING) { follow(true, origin, direction, near, &best); }
    if (best.mesh == NOTHING) { return; }
    hits[hit] = meshes[best.mesh] + 1u;
    hits[hit + LAYER_TRIANGLE] = best.triangle;
    hits[hit + LAYER_PLACE] = start.place;
    hits[hit + HIT_DISTANCE] = bitcast<u32>(best.distance);
    hits[hit + HIT_SHARES] = bitcast<u32>(best.shares.x);
    hits[hit + HIT_SHARES + 1u] = bitcast<u32>(best.shares.y);
    let toward = on_octahedron(-direction);
    hits[hit + HIT_WAY] = bitcast<u32>(toward.x);
    hits[hit + HIT_WAY + 1u] = bitcast<u32>(toward.y);
}
