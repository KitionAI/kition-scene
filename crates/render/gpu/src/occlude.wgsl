// How much of the sky each pixel of the picture sees, from the distances of what is around it: the sums
// of `ao` for a GPU.

struct Eye {
    projection: mat4x4f,
    inverse: mat4x4f,
    // The picture in samples and in pixels, and samples each way in a pixel.
    samples: vec2u,
    size: vec2u,
    grid: u32,
    // How far away something hides the sky, and how strongly.
    radius: f32,
    strength: f32,
    // How depths become distances: as in the shader that lays layers over each other.
    near: f32,
    far: f32,
    perspective: u32,
    // The rows of samples drawn at a time.
    rows: u32,
    spare: u32,
}

@group(0) @binding(0) var<uniform> eye: Eye;
// The distance of every sample of the picture.
@group(0) @binding(1) var<storage, read_write> distances: array<f32>;
@group(0) @binding(2) var depths: texture_depth_2d;
@group(0) @binding(3) var<uniform> begin: vec4u;
// What each pixel sees of the sky: each shader is given only what it uses.
@group(0) @binding(1) var raw: texture_2d<f32>;
@group(0) @binding(2) var open: texture_storage_2d<r32float, write>;

// Far beyond everything: nothing is there.
const AWAY = 1e30;
const PI = 3.14159265358979323846;

// Keeps the distances of a band of rows.
@compute @workgroup_size(8, 8)
fn measure(@builtin(global_invocation_id) id: vec3u) {
    let at = vec2u(id.x, id.y + begin.x);
    if (id.y >= eye.rows || any(at >= eye.samples)) { return; }
    let depth = textureLoad(depths, id.xy, 0);
    var away = AWAY;
    if (depth > 0.0) { away = select(eye.near + (1.0 - depth) * eye.far, eye.near / depth, eye.perspective != 0u); }
    distances[at.y * eye.samples.x + at.x] = away;
}

fn distance_at(at: vec2i) -> f32 {
    if (any(at < vec2i(0)) || any(at >= vec2i(eye.samples))) { return AWAY; }
    return distances[u32(at.y) * eye.samples.x + u32(at.x)];
}

// The place in the camera's space under a sample, at a distance.
fn place_at(at: vec2f, away: f32) -> vec3f {
    let ndc = at / vec2f(eye.samples) * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    let first = eye.inverse * vec4f(ndc, 0.0, 1.0);
    let second = eye.inverse * vec4f(ndc, 0.5, 1.0);
    let near = first.xyz / first.w;
    let direction = second.xyz / second.w - near;
    if (abs(direction.z) < 1e-12) { return near; }
    return near + direction * ((-away - near.z) / direction.z);
}

// Along the picture's axis `step`, from the neighbour that is closer to `centre`.
fn slope(at: vec2i, centre: vec3f, step: vec2i) -> vec3f {
    let after = distance_at(at + step);
    let before = distance_at(at - step);
    let here = vec2f(at) + 0.5;
    let to_after = place_at(here + vec2f(step), after) - centre;
    let to_before = centre - place_at(here - vec2f(step), before);
    if (after >= AWAY && before >= AWAY) { return vec3f(0.0); }
    if (before >= AWAY) { return to_after; }
    if (after >= AWAY) { return to_before; }
    return select(to_before, to_after, dot(to_after, to_after) < dot(to_before, to_before));
}

const KERNEL = array<vec3f, 12>(vec3f(0.53, 0.00, 0.30), vec3f(-0.27, 0.46, 0.38), vec3f(-0.27, -0.46, 0.20), vec3f(0.18, 0.31, 0.72),
    vec3f(-0.36, 0.00, 0.55), vec3f(0.18, -0.31, 0.48), vec3f(0.80, 0.29, 0.25), vec3f(-0.65, 0.55, 0.15), vec3f(-0.15, -0.84, 0.31),
    vec3f(0.05, 0.09, 0.95), vec3f(0.42, -0.62, 0.40), vec3f(-0.70, -0.32, 0.52));

fn seen_sky(pixel: vec2u) -> f32 {
    let at = vec2i(pixel * eye.grid + eye.grid / 2u);
    let away = distance_at(at);
    if (away >= AWAY) { return 1.0; }
    let centre = place_at(vec2f(at) + 0.5, away);
    let turned = cross(slope(at, centre, vec2i(0, 1)), slope(at, centre, vec2i(1, 0)));
    let size = length(turned);
    if (!(size > 0.0)) { return 1.0; }
    var normal = turned / size;
    if (dot(normal, centre) > 0.0) { normal = -normal; }
    let sides = around(normal);
    let angle = f32((pixel.x % 4u) * 4u + pixel.y % 4u) * PI / 8.0;
    let c = cos(angle);
    let s = sin(angle);
    var kernel = KERNEL;
    var hidden = 0.0;
    for (var i = 0u; i < 12u; i++) {
        let own = kernel[i];
        let point = centre + (sides[0] * (own.x * c - own.y * s) + sides[1] * (own.x * s + own.y * c) + normal * own.z) * eye.radius;
        let clip = eye.projection * vec4f(point, 1.0);
        if (clip.w <= 0.0) { continue; }
        let ndc = clip.xy / clip.w;
        // Far outside the picture is as good as just outside it.
        let place = clamp(floor(vec2f(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * vec2f(eye.samples)), vec2f(-1.0), vec2f(eye.samples));
        let surface = distance_at(vec2i(place));
        if (surface + 0.02 * eye.radius < -point.z) { hidden += min(eye.radius / max(-point.z - surface, 1e-4), 1.0); }
    }
    return 1.0 - hidden / 12.0;
}

@compute @workgroup_size(8, 8)
fn occlude(@builtin(global_invocation_id) id: vec3u) {
    if (any(id.xy >= eye.size)) { return; }
    textureStore(open, id.xy, vec4f(seen_sky(id.xy), 0.0, 0.0, 0.0));
}

// Evens out the pattern in which the kernel is turned.
@compute @workgroup_size(8, 8)
fn even(@builtin(global_invocation_id) id: vec3u) {
    if (any(id.xy >= eye.size)) { return; }
    var sum = 0.0;
    var count = 0.0;
    for (var i = 0; i < 16; i++) {
        let at = vec2i(id.xy) + vec2i(i % 4, i / 4) - 2;
        if (any(at < vec2i(0)) || any(at >= vec2i(eye.size))) { continue; }
        sum += textureLoad(raw, at, 0).x;
        count += 1.0;
    }
    textureStore(open, id.xy, vec4f(clamp(1.0 - eye.strength * (1.0 - sum / count), 0.0, 1.0), 0.0, 0.0, 0.0));
}
