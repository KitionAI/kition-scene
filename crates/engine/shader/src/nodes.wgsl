// What a shader group written by `Program`'s WGSL writer calls: the same sums as the evaluator in
// `program.rs`, `noise.rs` and `textures.rs`, for a GPU.
//
// Whoever puts this into a module gives it, besides, the numbers of a program and where the object
// and the camera stand:
//   fn number(at: u32) -> f32
//   fn object_to_world(record: u32) -> mat4x4f, world_to_object(record: u32) -> mat4x4f
//   fn camera_to_world() -> mat4x4f, world_to_camera() -> mat4x4f
//   fn box_low(record: u32) -> vec3f, box_size(record: u32) -> vec3f
//   fn attribute_of(p: Point, index: u32) -> vec4f
//   fn lit(c: Closure, p: Point) -> vec3f

const PI = 3.14159265358979;

struct Point {
    position: vec3f,
    // The shading normal on the side the point is seen from, and the face's own on that side.
    normal: vec3f,
    true_normal: vec3f,
    // Towards the viewer.
    incoming: vec3f,
    tangent: vec4f,
    uv: vec2f,
    // The second and third corner's share of the point.
    shares: vec2f,
    backfacing: bool,
    // 1 seen from the front, -1 from behind.
    side: f32,
    record: u32,
    triangle: u32,
    // Where the program's numbers begin.
    constants: u32,
    // The sample of the picture.
    place: vec2u,
}

fn vector(at: u32) -> vec3f { return vec3f(number(at), number(at + 1u), number(at + 2u)); }
fn color(at: u32) -> vec4f { return vec4f(number(at), number(at + 1u), number(at + 2u), number(at + 3u)); }
fn luminance(c: vec4f) -> f32 { return dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722)); }
fn mean(v: vec3f) -> f32 { return (v.x + v.y + v.z) / 3.0; }

fn unit_or_zero(v: vec3f) -> vec3f {
    let squared = dot(v, v);
    if (squared > 0.0) { return v * (1.0 / sqrt(squared)); }
    return vec3f(0.0);
}

fn unit_or(v: vec3f, other: vec3f) -> vec3f {
    let squared = dot(v, v);
    if (squared > 0.0) { return v * (1.0 / sqrt(squared)); }
    return other;
}

fn turned_by(matrix: mat4x4f, v: vec3f) -> vec3f { return matrix[0].xyz * v.x + matrix[1].xyz * v.y + matrix[2].xyz * v.z; }
fn moved_by(matrix: mat4x4f, v: vec3f) -> vec3f { return turned_by(matrix, v) + matrix[3].xyz; }
// By the matrix's transpose: a normal goes the way of the inverse.
fn normal_by(matrix: mat4x4f, v: vec3f) -> vec3f { return vec3f(dot(matrix[0].xyz, v), dot(matrix[1].xyz, v), dot(matrix[2].xyz, v)); }

fn object_place(p: Point) -> vec3f { return moved_by(world_to_object(p.record), p.position); }
fn object_normal(p: Point) -> vec3f { return unit_or_zero(normal_by(object_to_world(p.record), p.normal)); }

fn generated(p: Point) -> vec3f {
    let local = object_place(p);
    let low = box_low(p.record);
    let size = box_size(p.record);
    return select(vec3f(0.5), (local - low) / select(vec3f(1.0), size, abs(size) > vec3f(1e-8)), abs(size) > vec3f(1e-8));
}

fn reflection(p: Point) -> vec3f { return unit_or_zero(2.0 * dot(p.normal, p.incoming) * p.normal - p.incoming); }

fn tangent_axis(p: Point) -> vec3f {
    let n = p.normal;
    let from_uv = unit_or_zero(p.tangent.xyz - n * dot(n, p.tangent.xyz));
    if (any(from_uv != vec3f(0.0))) { return from_uv; }
    let turn = cross(vec3f(0.0, 0.0, 1.0), p.position);
    let around = unit_or_zero(turn - n * dot(n, turn));
    if (any(around != vec3f(0.0))) { return around; }
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(n.x) < 0.9);
    return unit_or_zero(axis - n * dot(n, axis));
}

// ---- numbers

fn divided(a: f32, b: f32) -> f32 { return select(a / select(b, 1.0, b == 0.0), 0.0, b == 0.0); }

fn power(a: f32, b: f32) -> f32 {
    if (a > 0.0) { return pow(a, b); }
    if (a == 0.0) { return select(select(0.0, 1.0, b == 0.0), 3.4e38, b < 0.0); }
    if (fract(b) != 0.0) { return 0.0; }
    return pow(-a, b) * select(1.0, -1.0, abs(b) % 2.0 == 1.0);
}

fn logarithm(a: f32, b: f32) -> f32 {
    if (a > 0.0 && b > 0.0 && b != 1.0) { return log(a) / log(b); }
    return 0.0;
}

fn wrapped(value: f32, high: f32, low: f32) -> f32 {
    let range = high - low;
    if (range == 0.0) { return low; }
    return value - range * floor((value - low) / range);
}

fn pingpong(a: f32, b: f32) -> f32 {
    if (b == 0.0) { return 0.0; }
    return abs(wrapped(a - b, b * 2.0, 0.0) - b);
}

fn smooth_min(a: f32, b: f32, c: f32) -> f32 {
    if (c == 0.0) { return min(a, b); }
    let h = max(c - abs(a - b), 0.0) / c;
    return min(a, b) - h * h * h * c / 6.0;
}

fn sign_of(a: f32) -> f32 { return select(select(0.0, -1.0, a < 0.0), 1.0, a > 0.0); }
fn modulo(a: f32, b: f32) -> f32 { return select(a - b * trunc(a / select(b, 1.0, b == 0.0)), 0.0, b == 0.0); }
fn floored_modulo(a: f32, b: f32) -> f32 { return select(a - floor(a / select(b, 1.0, b == 0.0)) * b, 0.0, b == 0.0); }
fn snapped(a: f32, b: f32) -> f32 { return select(floor(a / select(b, 1.0, b == 0.0)) * b, 0.0, b == 0.0); }
fn arctangent2(a: f32, b: f32) -> f32 { return select(atan2(a, b), 0.0, a == 0.0 && b == 0.0); }

fn projected_on(a: vec3f, b: vec3f) -> vec3f {
    let squared = dot(b, b);
    if (squared > 0.0) { return b * (dot(a, b) / squared); }
    return vec3f(0.0);
}

fn refracted(a: vec3f, b: vec3f, scale: f32) -> vec3f {
    let n = unit_or_zero(b);
    let cosine = dot(a, n);
    let k = 1.0 - scale * scale * (1.0 - cosine * cosine);
    if (k < 0.0) { return vec3f(0.0); }
    return scale * a - (scale * cosine + sqrt(k)) * n;
}

const LINEAR = 0u;
const STEPPED = 1u;
const SMOOTH = 2u;
const SMOOTHER = 3u;

fn ranged(value: f32, from_low: f32, from_high: f32, to_low: f32, to_high: f32, steps: f32, kind: u32, hold: bool) -> f32 {
    let span = from_high - from_low;
    if (span == 0.0) { return 0.0; }
    var factor = (value - from_low) / span;
    let t = clamp(factor, 0.0, 1.0);
    if (kind == STEPPED && steps > 0.0) { factor = floor(factor * (steps + 1.0)) / steps; }
    if (kind == SMOOTH) { factor = t * t * (3.0 - 2.0 * t); }
    if (kind == SMOOTHER) { factor = t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
    let result = to_low + factor * (to_high - to_low);
    if (hold && kind < SMOOTH) { return clamp(result, min(to_low, to_high), max(to_low, to_high)); }
    return result;
}

fn rotation(euler: vec3f) -> mat3x3f {
    let c = cos(euler);
    let s = sin(euler);
    let x = mat3x3f(1.0, 0.0, 0.0, 0.0, c.x, s.x, 0.0, -s.x, c.x);
    let y = mat3x3f(c.y, 0.0, -s.y, 0.0, 1.0, 0.0, s.y, 0.0, c.y);
    let z = mat3x3f(c.z, s.z, 0.0, -s.z, c.z, 0.0, 0.0, 0.0, 1.0);
    return z * y * x;
}

fn inverse_or_zero(v: vec3f) -> vec3f { return select(vec3f(0.0), 1.0 / select(v, vec3f(1.0), v == vec3f(0.0)), v != vec3f(0.0)); }
fn mapped_point(v: vec3f, location: vec3f, euler: vec3f, scale: vec3f) -> vec3f { return rotation(euler) * (v * scale) + location; }
fn mapped_texture(v: vec3f, location: vec3f, euler: vec3f, scale: vec3f) -> vec3f { return (transpose(rotation(euler)) * (v - location)) * inverse_or_zero(scale); }
fn mapped_vector(v: vec3f, location: vec3f, euler: vec3f, scale: vec3f) -> vec3f { return rotation(euler) * (v * scale); }
fn mapped_normal(v: vec3f, location: vec3f, euler: vec3f, scale: vec3f) -> vec3f { return unit_or_zero(rotation(euler) * (v * inverse_or_zero(scale))); }

// ---- colours

fn hue_of(c: vec3f) -> vec3f {
    let high = max(max(c.r, c.g), c.b);
    let delta = high - min(min(c.r, c.g), c.b);
    let saturation = divided(delta, high);
    if (saturation == 0.0 || delta == 0.0) { return vec3f(0.0, saturation, high); }
    var h = 4.0 + (c.r - c.g) / delta;
    if (c.r == high) { h = (c.g - c.b) / delta; } else if (c.g == high) { h = 2.0 + (c.b - c.r) / delta; }
    h = h / 6.0;
    return vec3f(select(h, h + 1.0, h < 0.0), saturation, high);
}

fn of_hue(c: vec3f) -> vec3f {
    let k = vec3f(5.0, 3.0, 1.0) + c.x * 6.0;
    let turn = k - 6.0 * floor(k / 6.0);
    return c.z - c.z * c.y * clamp(min(turn, 4.0 - turn), vec3f(0.0), vec3f(1.0));
}

fn mix_mix(f: f32, a: vec4f, b: vec4f) -> vec4f { return a + (b - a) * f; }
fn mix_add(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb + f * b.rgb, a.a); }
fn mix_subtract(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb - f * b.rgb, a.a); }
fn mix_multiply(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb * ((1.0 - f) + f * b.rgb), a.a); }
fn mix_screen(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(1.0 - ((1.0 - f) + f * (1.0 - b.rgb)) * (1.0 - a.rgb), a.a); }
fn mix_difference(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb + (abs(a.rgb - b.rgb) - a.rgb) * f, a.a); }
fn mix_darken(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb + (min(a.rgb, b.rgb) - a.rgb) * f, a.a); }
fn mix_lighten(f: f32, a: vec4f, b: vec4f) -> vec4f { return vec4f(a.rgb + (max(a.rgb, b.rgb) - a.rgb) * f, a.a); }
fn mix_overlay(f: f32, a: vec4f, b: vec4f) -> vec4f {
    let keep = 1.0 - f;
    let dark = a.rgb * (keep + 2.0 * f * b.rgb);
    let light = 1.0 - (keep + 2.0 * f * (1.0 - b.rgb)) * (1.0 - a.rgb);
    return vec4f(select(light, dark, a.rgb < vec3f(0.5)), a.a);
}
fn mix_soft_light(f: f32, a: vec4f, b: vec4f) -> vec4f {
    let screen = 1.0 - (1.0 - b.rgb) * (1.0 - a.rgb);
    return vec4f((1.0 - f) * a.rgb + f * ((1.0 - a.rgb) * b.rgb * a.rgb + a.rgb * screen), a.a);
}

fn inverted(c: vec4f, f: f32, rgb: bool, alpha: bool) -> vec4f {
    return c + (vec4f(select(c.rgb, 1.0 - c.rgb, rgb), select(c.a, 1.0 - c.a, alpha)) - c) * f;
}

fn ramp(first: u32, count: u32, kind: u32, at: f32) -> vec4f {
    var before = number(first);
    if (at <= before) { return color(first + 1u); }
    for (var stop = 1u; stop < count; stop++) {
        let here = first + 5u * stop;
        let after = number(here);
        if (at < after) {
            if (kind == 0u) { return color(here - 4u); }
            var t = divided(at - before, after - before);
            if (after <= before) { t = 1.0; }
            if (kind == 2u) { t = t * t * (3.0 - 2.0 * t); }
            return mix(color(here - 4u), color(here + 1u), t);
        }
        before = after;
    }
    return color(first + 5u * (count - 1u) + 1u);
}

// ---- noise

fn turned_left(x: u32, by: u32) -> u32 { return (x << by) | (x >> (32u - by)); }

fn scrambled(a0: u32, b0: u32, c0: u32) -> u32 {
    var a = a0;
    var b = b0;
    var c = c0;
    c = (c ^ b) - turned_left(b, 14u);
    a = (a ^ c) - turned_left(c, 11u);
    b = (b ^ a) - turned_left(a, 25u);
    c = (c ^ b) - turned_left(b, 16u);
    a = (a ^ c) - turned_left(c, 4u);
    b = (b ^ a) - turned_left(a, 14u);
    return (c ^ b) - turned_left(b, 24u);
}

fn lattice(dimensions: u32, i: vec3i) -> u32 {
    let start = 0xdeadbeefu + (dimensions << 2u) + 13u;
    let mixed = vec3u(start) + select(vec3u(0u), bitcast<vec3u>(i), vec3u(0u, 1u, 2u) < vec3u(dimensions));
    return scrambled(mixed.x, mixed.y, mixed.z);
}

fn fade(t: vec3f) -> vec3f { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
fn flipped(v: f32, flip: bool) -> f32 { return select(v, -v, flip); }

fn slope3(hash: u32, t: vec3f) -> f32 {
    let h = hash & 15u;
    let u = select(t.y, t.x, h < 8u);
    let v = select(select(t.z, t.x, h == 12u || h == 14u), t.y, h < 4u);
    return flipped(u, (h & 1u) != 0u) + flipped(v, (h & 2u) != 0u);
}

fn slope2(hash: u32, t: vec2f) -> f32 {
    let h = hash & 7u;
    let u = select(t.y, t.x, h < 4u);
    let v = select(t.x, t.y, h < 4u);
    return flipped(u, (h & 1u) != 0u) + flipped(2.0 * v, (h & 2u) != 0u);
}

fn slope1(hash: u32, t: f32) -> f32 {
    let h = hash & 15u;
    return flipped((1.0 + f32(h & 7u)) * t, (h & 8u) != 0u);
}

fn between(a: f32, b: f32, t: f32) -> f32 { return a + (b - a) * t; }

fn snoise(dimensions: u32, p: vec3f) -> f32 {
    let cell = floor(p);
    let t = p - cell;
    let i = vec3i(cell);
    let f = fade(t);
    if (dimensions == 1u) {
        return 0.25 * between(slope1(lattice(1u, i), t.x), slope1(lattice(1u, i + vec3i(1, 0, 0)), t.x - 1.0), f.x);
    }
    if (dimensions == 2u) {
        let low = between(slope2(lattice(2u, i), t.xy), slope2(lattice(2u, i + vec3i(1, 0, 0)), t.xy - vec2f(1.0, 0.0)), f.x);
        let high = between(slope2(lattice(2u, i + vec3i(0, 1, 0)), t.xy - vec2f(0.0, 1.0)), slope2(lattice(2u, i + vec3i(1, 1, 0)), t.xy - vec2f(1.0)), f.x);
        return 0.6616 * between(low, high, f.y);
    }
    var layers: array<f32, 2>;
    for (var c = 0; c < 2; c++) {
        var rows: array<f32, 2>;
        for (var b = 0; b < 2; b++) {
            let near = slope3(lattice(3u, i + vec3i(0, b, c)), t - vec3f(0.0, f32(b), f32(c)));
            let far = slope3(lattice(3u, i + vec3i(1, b, c)), t - vec3f(1.0, f32(b), f32(c)));
            rows[b] = between(near, far, f.x);
        }
        layers[c] = between(rows[0], rows[1], f.y);
    }
    return 0.982 * between(layers[0], layers[1], f.z);
}

struct Fractal { detail: f32, roughness: f32, lacunarity: f32, offset: f32, gain: f32 }

const FBM = 0u;
const MULTIFRACTAL = 1u;
const RIDGED = 2u;
const HYBRID = 3u;
const TERRAIN = 4u;

fn fractal(kind: u32, dimensions: u32, p: vec3f, f: Fractal, normalized: bool) -> f32 {
    let detail = clamp(f.detail, 0.0, 15.0);
    let whole = i32(floor(detail));
    let rest = detail - floor(detail);
    var scale = 1.0;
    var strength = 1.0;
    if (kind == MULTIFRACTAL) {
        var value = 1.0;
        for (var octave = 0; octave <= whole; octave++) {
            value *= strength * snoise(dimensions, p * scale) + 1.0;
            strength *= f.roughness;
            scale *= f.lacunarity;
        }
        if (rest > 0.0) { value *= rest * strength * snoise(dimensions, p * scale) + 1.0; }
        return value;
    }
    if (kind == TERRAIN) {
        var value = f.offset + snoise(dimensions, p);
        strength = f.roughness;
        scale = f.lacunarity;
        for (var octave = 1; octave <= whole; octave++) {
            value += (snoise(dimensions, p * scale) + f.offset) * strength * value;
            strength *= f.roughness;
            scale *= f.lacunarity;
        }
        if (rest > 0.0) { value += rest * (snoise(dimensions, p * scale) + f.offset) * strength * value; }
        return value;
    }
    if (kind == HYBRID) {
        var value = 0.0;
        var weight = 1.0;
        for (var octave = 0; octave <= whole; octave++) {
            if (weight <= 0.001) { break; }
            weight = min(weight, 1.0);
            let signal = (snoise(dimensions, p * scale) + f.offset) * strength;
            strength *= f.roughness;
            value += weight * signal;
            weight *= f.gain * signal;
            scale *= f.lacunarity;
        }
        if (rest > 0.0 && weight > 0.001) { value += rest * min(weight, 1.0) * (snoise(dimensions, p * scale) + f.offset) * strength; }
        return value;
    }
    if (kind == RIDGED) {
        let first = f.offset - abs(snoise(dimensions, p));
        var signal = first * first;
        var value = signal;
        strength = f.roughness;
        scale = f.lacunarity;
        for (var octave = 1; octave <= whole; octave++) {
            let weight = clamp(signal * f.gain, 0.0, 1.0);
            let next = f.offset - abs(snoise(dimensions, p * scale));
            signal = next * next * weight;
            value += signal * strength;
            strength *= f.roughness;
            scale *= f.lacunarity;
        }
        return value;
    }
    var most = 0.0;
    var sum = 0.0;
    for (var octave = 0; octave <= whole; octave++) {
        sum += snoise(dimensions, p * scale) * strength;
        most += strength;
        strength *= clamp(f.roughness, 0.0, 1.0);
        scale *= f.lacunarity;
    }
    var value = sum;
    if (normalized) { value = 0.5 * sum / max(most, 1e-12) + 0.5; }
    if (rest > 0.0) {
        var last = sum + snoise(dimensions, p * scale) * strength;
        if (normalized) { last = 0.5 * last / max(most + strength, 1e-12) + 0.5; }
        value = between(value, last, rest);
    }
    return value;
}

// How far apart the noises are that make a distortion's axes and the colour's green and blue.
fn apart(dimensions: u32, index: u32) -> vec3f {
    if (dimensions == 1u) {
        var line = array<f32, 3>(158.24258, 114.83605, 188.4887);
        return vec3f(line[index], 0.0, 0.0);
    }
    var places = array<vec3f, 5>(vec3f(186.03128, 114.955956, 154.44751), vec3f(199.84, 162.2926, 154.04823), vec3f(111.63384, 157.36938, 199.0881),
        vec3f(165.44528, 162.76822, 193.40842), vec3f(155.58092, 177.15463, 138.14003));
    return places[index];
}

fn bent_noise(dimensions: u32, p: vec3f, distortion: f32) -> vec3f {
    if (distortion == 0.0) { return p; }
    var by = vec3f(snoise(dimensions, p + apart(dimensions, 0u)), snoise(dimensions, p + apart(dimensions, 1u)), 0.0);
    if (dimensions > 2u) { by.z = snoise(dimensions, p + apart(dimensions, 2u)); }
    return p + by * distortion;
}

// ---- pictures

const REPEAT = 0u;
const EXTEND = 1u;
const CLIP = 2u;
const MIRROR = 3u;

fn texel(picture: texture_2d<f32>, size: vec2i, at: vec2i, extension: u32) -> vec4f {
    var place = at;
    if (extension == EXTEND) {
        place = clamp(at, vec2i(0), size - 1);
    } else if (extension == CLIP) {
        if (any(at < vec2i(0)) || any(at >= size)) { return vec4f(0.0); }
    } else if (extension == MIRROR) {
        let period = ((at % (2 * size)) + 2 * size) % (2 * size);
        place = select(2 * size - 1 - period, period, period < size);
    } else {
        place = ((at % size) + size) % size;
    }
    return textureLoad(picture, place, 0);
}

fn picture_closest(picture: texture_2d<f32>, uv: vec2f, extension: u32) -> vec4f {
    let size = vec2i(textureDimensions(picture));
    return texel(picture, size, vec2i(floor(vec2f(uv.x, 1.0 - uv.y) * vec2f(size))), extension);
}

fn picture_linear(picture: texture_2d<f32>, uv: vec2f, extension: u32) -> vec4f {
    let size = vec2i(textureDimensions(picture));
    let at = vec2f(uv.x, 1.0 - uv.y) * vec2f(size) - 0.5;
    let first = floor(at);
    let f = at - first;
    let i = vec2i(first);
    let top = mix(texel(picture, size, i, extension), texel(picture, size, i + vec2i(1, 0), extension), f.x);
    let bottom = mix(texel(picture, size, i + vec2i(0, 1), extension), texel(picture, size, i + vec2i(1, 1), extension), f.x);
    return mix(top, bottom, f.y);
}

fn spline(t: f32) -> vec4f {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4f(1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3) / 6.0;
}

fn picture_cubic(picture: texture_2d<f32>, uv: vec2f, extension: u32) -> vec4f {
    let size = vec2i(textureDimensions(picture));
    let at = vec2f(uv.x, 1.0 - uv.y) * vec2f(size) - 0.5;
    let first = floor(at);
    let across = spline(at.x - first.x);
    let down = spline(at.y - first.y);
    let i = vec2i(first);
    let inside = all(i >= vec2i(1)) && all(i + 2 < size);
    var sum = vec4f(0.0);
    for (var y = 0; y < 4; y++) {
        var row = vec4f(0.0);
        for (var x = 0; x < 4; x++) {
            let place = i + vec2i(x - 1, y - 1);
            if (inside) { row += textureLoad(picture, place, 0) * across[x]; } else { row += texel(picture, size, place, extension) * across[x]; }
        }
        sum += row * down[y];
    }
    return sum;
}

fn checkered(p: vec3f) -> bool {
    let q = floor((p + 0.000001) * 0.999999);
    let odd = (q - 2.0 * floor(q / 2.0)) == vec3f(1.0);
    return (odd.x == odd.y) == odd.z;
}

// ---- surfaces

// The weighted sums of the lobes' values, from which the surface that stands for them follows.
struct Closure {
    base: vec3f,
    weight: f32,
    normal: vec3f,
    metallic: f32,
    reflectance: vec3f,
    roughness: f32,
    emission: vec3f,
    transmission: f32,
    transparent: vec3f,
}

struct Flat {
    base: vec3f,
    metallic: f32,
    normal: vec3f,
    roughness: f32,
    reflectance: vec3f,
    alpha: f32,
    emission: vec3f,
    transmission: f32,
}

fn nothing() -> Closure { return Closure(vec3f(0.0), 0.0, vec3f(0.0), 0.0, vec3f(0.0), 0.0, vec3f(0.0), 0.0, vec3f(0.0)); }

fn normal_reflectance(ior: f32) -> f32 {
    let index = select(1.5, ior, ior > 0.0);
    let r = (index - 1.0) / (index + 1.0);
    return r * r;
}

fn lobe(base: vec3f, metallic: f32, roughness: f32, transmission: f32, normal: vec3f, reflectance: vec3f) -> Closure {
    return Closure(base, 1.0, normal, metallic, reflectance * (1.0 - clamp(metallic, 0.0, 1.0)), roughness, vec3f(0.0), transmission, vec3f(0.0));
}

fn emitting(light: vec3f) -> Closure {
    var c = nothing();
    c.emission = light;
    return c;
}

fn letting_through(share: vec3f) -> Closure {
    var c = nothing();
    c.transparent = share;
    return c;
}

fn scaled(c: Closure, by: f32) -> Closure {
    return Closure(c.base * by, c.weight * by, c.normal * by, c.metallic * by, c.reflectance * by, c.roughness * by, c.emission * by, c.transmission * by, c.transparent * by);
}

fn added(a: Closure, b: Closure) -> Closure {
    return Closure(a.base + b.base, a.weight + b.weight, a.normal + b.normal, a.metallic + b.metallic, a.reflectance + b.reflectance, a.roughness + b.roughness,
        a.emission + b.emission, a.transmission + b.transmission, a.transparent + b.transparent);
}

fn principled(base: vec3f, metallic: f32, roughness: f32, ior: f32, alpha: f32, normal: vec3f, level: f32, tint: vec3f, transmission: f32, light: vec3f) -> Closure {
    let reflectance = min(tint * normal_reflectance(ior) * max(2.0 * level, 0.0), vec3f(1.0));
    var c = lobe(base, clamp(metallic, 0.0, 1.0), clamp(roughness, 0.0, 1.0), clamp(transmission, 0.0, 1.0), normal, reflectance);
    c.emission = light;
    let there = clamp(alpha, 0.0, 1.0);
    c = scaled(c, there);
    c.transparent += 1.0 - there;
    return c;
}

fn coverage(c: Closure) -> f32 { return clamp(1.0 - mean(c.transparent), 0.0, 1.0); }

fn flattened(c: Closure) -> Flat {
    let alpha = coverage(c);
    let there = select(1.0, alpha, alpha > 0.0);
    let light = c.emission / there;
    if (c.weight <= 0.0) { return Flat(vec3f(0.0), 0.0, vec3f(0.0), 0.5, vec3f(0.0), alpha, light, 0.0); }
    let metallic = c.metallic / c.weight;
    var reflectance = vec3f(0.04);
    if (metallic < 1.0) { reflectance = clamp(c.reflectance / c.weight / (1.0 - max(metallic, 0.0)), vec3f(0.0), vec3f(1.0)); }
    return Flat(c.base / c.weight * min(c.weight / there, 1.0), metallic, unit_or_zero(c.normal), c.roughness / c.weight, reflectance, alpha, light, c.transmission / c.weight);
}

fn dielectric_fresnel(cosine: f32, eta: f32) -> f32 {
    let c = abs(cosine);
    let g2 = eta * eta - 1.0 + c * c;
    if (g2 <= 0.0) { return 1.0; }
    let g = sqrt(g2);
    let a = (g - c) / (g + c);
    let b = (c * (g + c) - 1.0) / (c * (g - c) + 1.0);
    return 0.5 * a * a * (1.0 + b * b);
}

fn fresnel_node(ior: f32, normal: vec3f, p: Point) -> f32 {
    let index = max(ior, 1e-5);
    return dielectric_fresnel(dot(normal, p.incoming), select(index, 1.0 / index, p.backfacing));
}

fn weight_fresnel(blend: f32, normal: vec3f, p: Point) -> f32 {
    let eta = max(1.0 - clamp(blend, 0.0, 1.0 - 1e-5), 1e-5);
    return dielectric_fresnel(dot(normal, p.incoming), select(1.0 / eta, eta, p.backfacing));
}

fn weight_facing(blend: f32, normal: vec3f, p: Point) -> f32 {
    let by = clamp(blend, 0.0, 1.0 - 1e-5);
    let bend = select(0.5 / (1.0 - by), 2.0 * by, by < 0.5);
    return 1.0 - power(abs(dot(normal, p.incoming)), bend);
}

fn mapped_tangent_normal(c: vec4f, strength: f32, p: Point) -> vec3f {
    let by = c.rgb * 2.0 - 1.0;
    let n = p.normal;
    let tangent = unit_or_zero(p.tangent.xyz - n * dot(n, p.tangent.xyz));
    if (all(tangent == vec3f(0.0))) { return n; }
    let bitangent = cross(n, tangent) * select(1.0, -1.0, p.tangent.w < 0.0);
    let bent = unit_or_zero(tangent * by.x + bitangent * by.y + n * by.z);
    return unit_or(n + (bent - n) * max(strength, 0.0), n);
}
