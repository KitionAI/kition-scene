// The kind of surface of each point as a depth, so that each kind's shader runs for its own points only.

@group(3) @binding(0) var<uniform> points: Points;
@group(3) @binding(1) var ids: texture_2d<u32>;
@group(3) @binding(2) var<storage, read> layers: array<u32>;

struct Kind { @builtin(frag_depth) kind: f32 }

@fragment
fn sorted(@builtin(position) at: vec4f) -> Kind {
    let here = vec2u(at.xy);
    var record = NOTHING;
    if (points.layers == 0u) {
        record = textureLoad(ids, here, 0).x;
    } else {
        let at = LAYER * (points.first + here.y * points.size.x + here.x);
        if (at >= arrayLength(&layers)) { discard; }
        record = layers[at] - 1u;
    }
    if (record == NOTHING) { discard; }
    return Kind(f32(records[record].kind + 1u) / 1024.0);
}

// The whole picture, at the depth of a kind.
@vertex
fn everywhere(@builtin(vertex_index) vertex: u32, @builtin(instance_index) kind: u32) -> @builtin(position) vec4f {
    return vec4f(f32(vertex & 1u) * 4.0 - 1.0, f32(vertex >> 1u) * 4.0 - 1.0, f32(kind + 1u) / 1024.0, 1.0);
}
