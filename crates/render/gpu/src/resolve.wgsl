// Lays the see-through layers of each sample over what lies behind them, the farthest first.

struct Band {
    size: vec2u,
    // The nearest depth, and whether the camera sees in perspective: how depths become distances.
    near: f32,
    perspective: u32,
    background: vec3f,
    far: f32,
}

struct Layer {
    light: vec3f,
    covered: f32,
    depth: f32,
    object: u32,
    face: u32,
    next: u32,
}

struct Heads {
    count: u32,
    full: atomic<u32>,
    first: array<u32>,
}

@group(0) @binding(0) var<uniform> band: Band;
@group(0) @binding(1) var colors: texture_2d<f32>;
@group(0) @binding(2) var ids: texture_2d<u32>;
@group(0) @binding(3) var depths: texture_depth_2d;
@group(0) @binding(4) var<storage, read_write> heads: Heads;
@group(0) @binding(5) var<storage, read> layers: array<Layer>;
// The colours of all samples, then their distances, objects and faces.
@group(0) @binding(6) var<storage, read_write> out: array<u32>;
// The object of each record, and where the faces of its triangles are.
@group(0) @binding(7) var<storage, read> names: array<vec2u>;
@group(0) @binding(8) var<storage, read> words: array<u32>;

const NOTHING = 0xffffffffu;
const MOST = 48u;

fn distance_of(depth: f32) -> f32 {
    if (band.perspective != 0u) { return band.near / depth; }
    return band.near + (1.0 - depth) * band.far;
}

// Whether a layer is laid after another: nearer, or of a later object and face at the same place.
fn after(a: u32, b: u32) -> bool {
    if (layers[a].depth != layers[b].depth) { return layers[a].depth > layers[b].depth; }
    if (layers[a].object != layers[b].object) { return layers[a].object > layers[b].object; }
    return layers[a].face > layers[b].face;
}

@compute @workgroup_size(8, 8)
fn resolve(@builtin(global_invocation_id) id: vec3u) {
    if (any(id.xy >= band.size)) { return; }
    let slot = id.y * band.size.x + id.x;
    let seen = textureLoad(ids, id.xy, 0).xy;
    var color = vec4f(band.background, 1.0);
    // Nothing is infinitely far: the reader puts that in.
    var depth = -1.0;
    var object = NOTHING;
    var face = NOTHING;
    if (seen.x != NOTHING) {
        color = vec4f(textureLoad(colors, id.xy, 0).rgb, 1.0);
        depth = distance_of(textureLoad(depths, id.xy, 0));
        object = names[seen.x].x;
        face = words[names[seen.x].y + 4u * seen.y + 3u];
    }
    var next = heads.first[slot];
    if (next != 0u) {
        var order: array<u32, 48>;
        var count = 0u;
        while (next != 0u) {
            if (count == MOST) {
                atomicStore(&heads.full, 1u);
                break;
            }
            let layer = next - 1u;
            var at = count;
            while (at > 0u && after(order[at - 1u], layer)) {
                order[at] = order[at - 1u];
                at--;
            }
            order[at] = layer;
            count++;
            next = layers[layer].next;
        }
        for (var at = 0u; at < count; at++) {
            let layer = order[at];
            let covered = layers[layer].covered;
            // One that is whole here hides what is behind it, as a solid surface does.
            if (covered >= 0.999) {
                color = vec4f(layers[layer].light, 1.0);
                depth = distance_of(layers[layer].depth);
                object = layers[layer].object;
                face = layers[layer].face;
                continue;
            }
            color = vec4f(color.rgb + (layers[layer].light - color.rgb) * covered, color.a + (1.0 - color.a) * covered);
            if (covered >= 0.5) {
                object = layers[layer].object;
                face = layers[layer].face;
            }
        }
    }
    let samples = band.size.x * band.size.y;
    out[4u * slot] = bitcast<u32>(color.r);
    out[4u * slot + 1u] = bitcast<u32>(color.g);
    out[4u * slot + 2u] = bitcast<u32>(color.b);
    out[4u * slot + 3u] = bitcast<u32>(color.a);
    out[4u * samples + slot] = bitcast<u32>(depth);
    out[5u * samples + slot] = object;
    out[6u * samples + slot] = face;
}
