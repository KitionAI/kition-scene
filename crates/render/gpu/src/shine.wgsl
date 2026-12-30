// The light that points send to the viewer, from what their surfaces are.

@group(3) @binding(0) var<uniform> points: Points;
@group(3) @binding(1) var ids: texture_2d<u32>;
@group(3) @binding(2) var first: texture_2d<u32>;
@group(3) @binding(3) var second: texture_2d<u32>;
@group(3) @binding(4) var colors: texture_storage_2d<rgba32float, write>;
@group(3) @binding(5) var<storage, read_write> layers: array<u32>;

@compute @workgroup_size(8, 8)
fn shine(@builtin(global_invocation_id) id: vec3u) {
    let here = id.xy;
    if (any(here >= points.size)) { return; }
    let layer = LAYER * (points.first + here.y * points.size.x + here.x);
    var record: u32;
    var triangle: u32;
    var place = here;
    if (points.layers == 0u) {
        let seen = textureLoad(ids, here, 0).xy;
        record = seen.x;
        triangle = seen.y;
    } else {
        record = layers[layer] - 1u;
        triangle = layers[layer + LAYER_TRIANGLE];
        place = vec2u(layers[layer + LAYER_PLACE] & 0xffffu, layers[layer + LAYER_PLACE] >> 16u);
    }
    if (record == NOTHING) { return; }
    let more = textureLoad(second, here, 0);
    let flat = unpacked(textureLoad(first, here, 0), more);
    let covers = covering(more);
    if (points.layers != 0u) {
        layers[layer + LAYER_COVERS] = bitcast<u32>(covers);
        if (covers <= 0.0) { return; }
    }
    let p = point_at(record, triangle, place + frame.corner);
    let light = lighted(flat, p.position, lit_normal(flat, p), p.normal * p.side, p.incoming, p.place);
    if (points.layers == 0u) {
        textureStore(colors, here, vec4f(light, 1.0));
    } else {
        layers[layer + LAYER_LIGHT] = bitcast<u32>(light.x);
        layers[layer + LAYER_LIGHT + 1u] = bitcast<u32>(light.y);
        layers[layer + LAYER_LIGHT + 2u] = bitcast<u32>(light.z);
    }
}
