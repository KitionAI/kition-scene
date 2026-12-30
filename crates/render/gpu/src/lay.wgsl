// Notes the see-through surfaces before what a sample sees.

struct Heads {
    // How many layers there are, and whether a sample had too many.
    count: atomic<u32>,
    full: atomic<u32>,
    first: array<atomic<u32>>,
}

@group(3) @binding(0) var depths: texture_depth_2d;
@group(3) @binding(1) var<storage, read_write> heads: Heads;
@group(3) @binding(2) var<storage, read_write> layers: array<u32>;

@fragment
fn lay(seen: Seen) {
    let here = vec2u(seen.place.xy);
    if (seen.place.z <= textureLoad(depths, here, 0)) { discard; }
    // A side that is not there at all shows nothing, whatever the surface would be.
    if (absent(point_at(seen.record, seen.triangle, here + frame.corner))) { discard; }
    // Counted only up to a point: the count must not begin again from none.
    if (atomicLoad(&heads.count) >= COUNTED) { discard; }
    let at = atomicAdd(&heads.count, 1u);
    if (at >= frame.room) { discard; }
    let layer = LAYER * at;
    layers[layer] = seen.record + 1u;
    layers[layer + LAYER_TRIANGLE] = seen.triangle;
    layers[layer + LAYER_PLACE] = here.x | (here.y << 16u);
    layers[layer + LAYER_DEPTH] = bitcast<u32>(seen.place.z);
    layers[layer + LAYER_NEXT] = atomicExchange(&heads.first[here.y * frame.band.x + here.x], at + 1u);
}
