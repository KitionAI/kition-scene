// What does not depend on a surface's nodes: which triangle each sample sees, and which samples
// belong to which kind of surface.

@fragment
fn whole(seen: Seen) -> @location(0) vec2u { return vec2u(seen.record, seen.triangle); }

// How much of a surface is there where that follows from the side alone.
fn there(p: Point) -> f32 { return select(records[p.record].sides.x, records[p.record].sides.y, p.backfacing); }

@group(1) @binding(0) var seen_ids: texture_2d<u32>;

struct Kind { @builtin(frag_depth) kind: f32 }

// A sample's kind of surface as a depth, so that each kind's shader runs for its own samples only.
@fragment
fn sorted(@builtin(position) at: vec4f) -> Kind {
    let record = textureLoad(seen_ids, vec2u(at.xy), 0).x;
    if (record == NOTHING) { discard; }
    return Kind(f32(records[record].kind + 1u) / 1024.0);
}

// The whole picture, at the depth of a kind.
@vertex
fn everywhere(@builtin(vertex_index) vertex: u32, @builtin(instance_index) kind: u32) -> @builtin(position) vec4f {
    return vec4f(f32(vertex & 1u) * 4.0 - 1.0, f32(vertex >> 1u) * 4.0 - 1.0, f32(kind + 1u) / 1024.0, 1.0);
}
