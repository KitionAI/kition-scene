// Lays the see-through layers of each sample over what lies behind them, the farthest first.

struct Band {
    size: vec2u,
    // The nearest depth, and whether the camera sees in perspective: how depths become distances.
    near: f32,
    perspective: u32,
    background: vec3f,
    far: f32,
    // Whether light comes back from what is close to corners.
    bounced: u32,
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
@group(0) @binding(5) var<storage, read> layers: array<u32>;
// The colours of all samples, then their distances, objects and faces.
@group(0) @binding(6) var<storage, read_write> out: array<u32>;
// The object of each record, and where the faces of its triangles are.
@group(0) @binding(7) var<storage, read> names: array<vec2u>;
@group(0) @binding(8) var<storage, read> words: array<u32>;

// For each sample the place where the rays start whose light it shows, counted from one, and the list of
// those places: four words, and then as many for each as they have.
@group(0) @binding(9) var<storage, read> partners: array<u32>;
@group(0) @binding(10) var<storage, read> starts: array<u32>;

const START = 16u;
const START_LIGHT = 8u;

const NOTHING = 0xffffffffu;
const MOST = 48u;

fn distance_of(depth: f32) -> f32 {
    if (band.perspective != 0u) { return band.near / depth; }
    return band.near + (1.0 - depth) * band.far;
}

fn part(layer: u32, part: u32) -> u32 { return layers[LAYER * layer + part]; }

// The object and the face of a record's triangle.
fn named(record: u32, triangle: u32) -> vec2u { return vec2u(names[record].x, words[names[record].y + 4u * triangle + 3u]); }

// Whether a layer is laid after another: nearer, or of a later object, face and record at the same place.
fn after(a: u32, b: u32) -> bool {
    let depths = vec2f(bitcast<f32>(part(a, LAYER_DEPTH)), bitcast<f32>(part(b, LAYER_DEPTH)));
    if (depths.x != depths.y) { return depths.x > depths.y; }
    let one = named(part(a, LAYER_RECORD) - 1u, part(a, LAYER_TRIANGLE));
    let other = named(part(b, LAYER_RECORD) - 1u, part(b, LAYER_TRIANGLE));
    if (one.x != other.x) { return one.x > other.x; }
    if (one.y != other.y) { return one.y > other.y; }
    // One mesh may stand in one place twice.
    return part(a, LAYER_RECORD) > part(b, LAYER_RECORD);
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
        if (band.bounced != 0u && partners[slot] != 0u) {
            let light = 4u + START * (partners[slot] - 1u) + START_LIGHT;
            color = vec4f(max(color.rgb + bitcast<vec3f>(vec3u(starts[light], starts[light + 1u], starts[light + 2u])), vec3f(0.0)), 1.0);
        }
        depth = distance_of(textureLoad(depths, id.xy, 0));
        let own = named(seen.x, seen.y);
        object = own.x;
        face = own.y;
    }
    var next = heads.first[slot];
    if (next != 0u) {
        var order: array<u32, 48>;
        var count = 0u;
        while (next != 0u) {
            let layer = next - 1u;
            next = part(layer, LAYER_NEXT);
            if (bitcast<f32>(part(layer, LAYER_COVERS)) <= 0.0) { continue; }
            if (count == MOST) {
                atomicStore(&heads.full, 1u);
                break;
            }
            var at = count;
            while (at > 0u && after(order[at - 1u], layer)) {
                order[at] = order[at - 1u];
                at--;
            }
            order[at] = layer;
            count++;
        }
        for (var at = 0u; at < count; at++) {
            let layer = order[at];
            let covered = bitcast<f32>(part(layer, LAYER_COVERS));
            let light = bitcast<vec3f>(vec3u(part(layer, LAYER_LIGHT), part(layer, LAYER_LIGHT + 1u), part(layer, LAYER_LIGHT + 2u)));
            let own = named(part(layer, LAYER_RECORD) - 1u, part(layer, LAYER_TRIANGLE));
            if (covered >= 0.5) {
                object = own.x;
                face = own.y;
            }
            // One that is whole here hides what is behind it, as a solid surface does.
            if (covered >= 1.0) {
                color = vec4f(light, 1.0);
                depth = distance_of(bitcast<f32>(part(layer, LAYER_DEPTH)));
                continue;
            }
            color = vec4f(color.rgb + (light - color.rgb) * covered, color.a + (1.0 - color.a) * covered);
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
