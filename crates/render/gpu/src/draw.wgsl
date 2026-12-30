// What a surface gives the picture. The module that holds this has `flat_at(p: Point) -> Flat` too,
// the surface at a point.

struct Layer {
    light: vec3f,
    covered: f32,
    depth: f32,
    object: u32,
    face: u32,
    // The next one of its sample, counted from one.
    next: u32,
}

struct Heads {
    // How many layers were laid, and whether a sample had too many.
    count: atomic<u32>,
    full: atomic<u32>,
    first: array<atomic<u32>>,
}

@group(2) @binding(2) var<storage, read_write> heads: Heads;
@group(2) @binding(3) var<storage, read_write> layers: array<Layer>;

@group(2) @binding(0) var ids: texture_2d<u32>;
@group(2) @binding(1) var depths: texture_depth_2d;

fn covered(flat: Flat, p: Point) -> f32 {
    let mode = records[p.record].alpha_mode;
    var share = 1.0;
    if (mode == 1u) { share = select(0.0, 1.0, flat.alpha >= records[p.record].cutoff); }
    if (mode == 2u) { share = clamp(flat.alpha, 0.0, 1.0); }
    let transmission = clamp(flat.transmission, 0.0, 1.0);
    if (transmission <= 0.0) { return share; }
    let first = flat.reflectance.x;
    let fresnel = first + (1.0 - first) * fifth(1.0 - abs(dot(p.normal, p.incoming)));
    return share * (1.0 - transmission * (1.0 - fresnel) * 0.9);
}

fn sent(flat: Flat, p: Point) -> vec3f {
    return lighted(flat, p.position, lit_normal(flat, p), p.normal * p.side, p.incoming, p.place);
}

// The light of what a sample sees, for the samples of one kind of surface.
@fragment
fn shade(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let here = vec2u(at.xy);
    let seen = textureLoad(ids, here, 0).xy;
    let p = point_at(seen.x, seen.y, here + frame.corner);
    return vec4f(sent(flat_at(p), p), 1.0);
}

// A surface before what a sample sees, which shows through it.
@fragment
fn laid(seen: Seen) {
    let here = vec2u(seen.place.xy);
    if (seen.place.z <= textureLoad(depths, here, 0)) { discard; }
    let p = point_at(seen.record, seen.triangle, here + frame.corner);
    // A side that is not there at all shows nothing, whatever the surface would be.
    if (select(records[seen.record].sides.x, records[seen.record].sides.y, p.backfacing) <= 0.0) { discard; }
    let flat = flat_at(p);
    let share = covered(flat, p);
    if (!(share > 0.001)) { discard; }
    // Counted only up to a point: the count must not begin again from none.
    if (atomicLoad(&heads.count) >= COUNTED) { discard; }
    let at = atomicAdd(&heads.count, 1u);
    if (at >= frame.room) { discard; }
    var layer: Layer;
    layer.light = sent(flat, p);
    layer.covered = share;
    layer.depth = seen.place.z;
    layer.object = records[seen.record].object;
    layer.face = words[records[seen.record].triangles + 4u * seen.triangle + 3u];
    layer.next = atomicExchange(&heads.first[here.y * frame.band.x + here.x], at + 1u);
    layers[at] = layer;
}
