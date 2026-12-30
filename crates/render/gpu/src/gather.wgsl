// Finds where rays start, and evens out what they bring back over the patch that they start from.

struct Starts {
    count: atomic<u32>,
    room: u32,
    spare: vec2u,
    list: array<Start>,
}

@group(3) @binding(0) var ids: texture_2d<u32>;
@group(3) @binding(1) var occlusion: texture_2d<f32>;
@group(3) @binding(2) var<storage, read_write> starts: Starts;
// For each sample of the band the start whose light it shows, counted from one.
@group(3) @binding(3) var<storage, read_write> partners: array<u32>;
@group(3) @binding(4) var<storage, read> hits: array<u32>;

@compute @workgroup_size(8, 8)
fn begin(@builtin(global_invocation_id) id: vec3u) {
    let grid = frame.grid;
    let first = id.xy * grid;
    if (any(first >= frame.band)) { return; }
    let open = textureLoad(occlusion, (first + frame.corner) / grid, 0).x;
    if (open >= 1.0) { return; }
    var done = 0u;
    for (var i = 0u; i < grid * grid; i++) {
        if ((done & (1u << i)) != 0u) { continue; }
        let record = textureLoad(ids, first + vec2u(i % grid, i / grid), 0).x;
        if (record == NOTHING || records[record].receives == 0u) { continue; }
        // The first that the software renderer draws of this mesh: of its first triangle here.
        var best = i;
        var least = NOTHING;
        for (var k = i; k < grid * grid; k++) {
            let own = textureLoad(ids, first + vec2u(k % grid, k / grid), 0).xy;
            if (own.x != record) { continue; }
            done |= 1u << k;
            if (own.y < least) {
                least = own.y;
                best = k;
            }
        }
        var start = started(record, first + vec2u(best % grid, best / grid));
        if (abs(dot(start.normal, start.normal) - 1.0) > 2e-4) { continue; }
        if (atomicLoad(&starts.count) >= COUNTED) { continue; }
        let at = atomicAdd(&starts.count, 1u);
        if (at >= frame.starts_room) { continue; }
        let numbers = records[record].constants;
        start.light = vector(numbers) * ((1.0 - number(numbers + 3u)) * 0.25 * clamp((1.0 - open) * 4.0, 0.0, 1.0));
        starts.list[at] = start;
        for (var k = i; k < grid * grid; k++) {
            let place = first + vec2u(k % grid, k / grid);
            if (textureLoad(ids, place, 0).x != record) { continue; }
            if (k != best) {
                let own = started(record, place);
                if (dot(own.normal, start.normal) < 0.9998 || abs(own.depth - start.depth) > 0.005 * own.depth) { continue; }
            }
            partners[place.y * frame.band.x + place.x] = at + 1u;
        }
    }
}

fn started(record: u32, place: vec2u) -> Start {
    let p = point_at(record, textureLoad(ids, place, 0).y, place + frame.corner);
    var start: Start;
    start.position = p.position;
    start.place = place.x | (place.y << 16u);
    start.normal = p.normal * p.side;
    if (dot(start.normal, frame.eye - p.position) < 0.0) { start.normal = -start.normal; }
    start.depth = (frame.world_to_camera * vec4f(p.position, 1.0)).z;
    start.record = record;
    return start;
}

fn listed(id: vec3u) -> u32 { return id.y * 1024u + id.x; }
fn there_are(at: u32) -> bool { return at < min(atomicLoad(&starts.count), frame.starts_room); }

// What both rays of a start brought back, as its surface sends it on.
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3u) {
    let at = listed(id);
    if (!there_are(at)) { return; }
    var light = vec3f(0.0);
    for (var ray = 0u; ray < 2u; ray++) {
        let hit = LAYER * (2u * at + ray) + LAYER_LIGHT;
        light += bitcast<vec3f>(vec3u(hits[hit], hits[hit + 1u], hits[hit + 2u]));
    }
    starts.list[at].light *= light;
}

// The start of a mesh in a pixel of the band, counted from one, or 0.
fn start_in(pixel: vec2i, record: u32) -> u32 {
    let grid = frame.grid;
    if (any(pixel < vec2i(0)) || any(vec2u(pixel) * grid >= frame.band)) { return 0u; }
    for (var i = 0u; i < grid * grid; i++) {
        let place = vec2u(pixel) * grid + vec2u(i % grid, i / grid);
        if (textureLoad(ids, place, 0).x != record) { continue; }
        let partner = partners[place.y * frame.band.x + place.x];
        if (partner != 0u) { return partner; }
    }
    return 0u;
}

fn evened(at: u32, step: vec2i) -> vec3f {
    let centre = starts.list[at];
    let pixel = vec2i(vec2u(centre.place & 0xffffu, centre.place >> 16u) / frame.grid);
    let down = step.y != 0;
    var total = centre.light;
    if (down) { total = centre.across; }
    var weight = 1.0;
    // Both ways along the patch, to a gap, a crease or a jump in depth.
    for (var way = -1; way < 2; way += 2) {
        for (var offset = 1; offset <= i32(REACH); offset++) {
            let near = start_in(pixel + step * way * offset, centre.record);
            if (near == 0u) { break; }
            let own = &starts.list[near - 1u];
            if (dot((*own).normal, centre.normal) < 0.97 || abs((*own).depth - centre.depth) > 0.02 * centre.depth * f32(offset)) { break; }
            let part = 1.0 - f32(offset) / f32(REACH + 1u);
            // Only what the pass before this one wrote: others write the other now.
            if (down) { total += (*own).across * part; } else { total += (*own).light * part; }
            weight += part;
        }
    }
    return total / weight;
}

@compute @workgroup_size(8, 8)
fn across(@builtin(global_invocation_id) id: vec3u) {
    let at = listed(id);
    if (there_are(at)) { starts.list[at].across = evened(at, vec2i(1, 0)); }
}

@compute @workgroup_size(8, 8)
fn down(@builtin(global_invocation_id) id: vec3u) {
    let at = listed(id);
    if (there_are(at)) { starts.list[at].light = evened(at, vec2i(0, 1)); }
}
