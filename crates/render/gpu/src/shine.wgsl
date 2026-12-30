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
    if (points.layers != 0u && layer >= arrayLength(&layers)) { return; }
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
        place = place_of(layer);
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

// The light that what a ray met sends back along it: that of the lamps on a matt surface.
@compute @workgroup_size(8, 8)
fn glow(@builtin(global_invocation_id) id: vec3u) {
    let here = id.xy;
    if (any(here >= points.size)) { return; }
    let hit = LAYER * (points.first + here.y * points.size.x + here.x);
    if (hit >= arrayLength(&layers) || layers[hit] == 0u) { return; }
    let more = textureLoad(second, here, 0);
    let flat = unpacked(textureLoad(first, here, 0), more);
    var p = point_of(layers[hit] - 1u, layers[hit + LAYER_TRIANGLE], met_shares(hit));
    p.place = place_of(hit) + frame.corner;
    p = seen_along(p, met_way(hit));
    let away = bitcast<f32>(layers[hit + HIT_DISTANCE]);
    var light = vec3f(0.0);
    if (covering(more) <= 0.001) {
        layers[hit + HIT_AGAIN] = 1u;
    } else {
        let color = flat.base * (1.0 - flat.metallic);
        if (any(color > vec3f(0.0))) {
            let pixel = p.place / frame.grid;
            let phase = (pixel.x & 2u) + ((pixel.y & 2u) >> 1u);
            // A rounded surface that the ray just touches may face it where its triangle does not.
            let normal = select(p.normal, -p.normal, dot(p.normal, p.incoming) < 0.0);
            for (var lamp = 0u; lamp < frame.lamps; lamp++) {
                let from_lamp = incident(lamp, p.position);
                let cosine = dot(normal, from_lamp.toward);
                if (cosine <= 0.0) { continue; }
                light += from_lamp.strength * (cosine * visible(lamp, p.position, normal, from_lamp.toward, phase));
            }
            light *= color;
            // Less towards the end of its reach, and none too bright, so that no single ray stands out.
            let reached = away / frame.reach;
            let left = 1.0 - reached * reached;
            light *= left * left / (1.0 + max(max(light.x, light.y), light.z) * 0.25);
            if (!all(abs(light) < vec3f(3e38))) { light = vec3f(0.0); }
        }
    }
    layers[hit] = 0u;
    layers[hit + LAYER_LIGHT] = bitcast<u32>(light.x);
    layers[hit + LAYER_LIGHT + 1u] = bitcast<u32>(light.y);
    layers[hit + LAYER_LIGHT + 2u] = bitcast<u32>(light.z);
}
