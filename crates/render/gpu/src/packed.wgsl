// What a surface is at a point in eight words, between the shader of its nodes and the one that lights
// it: numbers from 0 to 1 in 16 bits (of colours the roots, as soot in a strong light is seen too),
// reflectance in half floats, light in 21-bit floats, the normal as two 24-bit places on an octahedron.
// One bit says that the number of its metal is how much light comes through it instead: no metal does that.

const OWN_NORMAL = 0xffffffu;

struct Packed {
    @location(0) first: vec4u,
    @location(1) second: vec4u,
}

fn shorter(x: f32) -> u32 { return min(bitcast<u32>(x) + 0x400u, 0xffffffffu) >> 11u; }
fn longer(bits: u32) -> f32 { return bitcast<f32>(bits << 11u); }

// Two numbers from 0 to 1 in 16 bits each, as `pack2x16unorm` has them. Where that one packs a constant for
// the first target, the compiler of Apple's GPUs drops a number of the second.
fn unorms(x: vec2f) -> u32 {
    let whole = vec2u(round(clamp(x, vec2f(0.0), vec2f(1.0)) * 65535.0));
    return whole.x | (whole.y << 16u);
}

fn packed(flat: Flat, covered: f32) -> Packed {
    let r = shorter(flat.emission.x);
    let g = shorter(flat.emission.y);
    let b = shorter(flat.emission.z);
    var normal = vec2u(OWN_NORMAL);
    if (any(flat.normal != vec3f(0.0))) {
        normal = vec2u(round(clamp(on_octahedron(flat.normal) * 0.5 + 0.5, vec2f(0.0), vec2f(1.0)) * 16777214.0));
    }
    // Hardly there is not there, and nearly whole is whole.
    let share = select(select(u32(round(covered * 65535.0)), 65535u, covered >= 0.999), 0u, !(covered > 0.001));
    let base = sqrt(max(flat.base, vec3f(0.0)));
    var to: Packed;
    to.first = vec4u(
        unorms(base.xy),
        unorms(vec2f(base.z, select(flat.metallic, flat.through, flat.through > 0.0))),
        unorms(vec2f(flat.roughness, 0.0)) | (pack2x16float(vec2f(flat.reflectance.x, 0.0)) << 16u),
        pack2x16float(flat.reflectance.yz),
    );
    to.second = vec4u(r | (g << 21u), (g >> 11u) | (b << 10u) | select(0u, 0x80000000u, flat.through > 0.0), normal.x | (share << 24u), normal.y | ((share >> 8u) << 24u));
    return to;
}

fn unpacked(first: vec4u, second: vec4u) -> Flat {
    var flat: Flat;
    let rest = unpack2x16unorm(first.y);
    let base = vec3f(unpack2x16unorm(first.x), rest.x);
    flat.base = base * base;
    if ((second.y & 0x80000000u) == 0u) { flat.metallic = rest.y; } else { flat.through = rest.y; }
    flat.roughness = unpack2x16unorm(first.z).x;
    flat.reflectance = vec3f(unpack2x16float(first.z).y, unpack2x16float(first.w));
    flat.emission = vec3f(longer(second.x & 0x1fffffu), longer((second.x >> 21u) | ((second.y & 0x3ffu) << 11u)), longer((second.y >> 10u) & 0x1fffffu));
    let normal = second.zw & vec2u(OWN_NORMAL);
    if (any(normal != vec2u(OWN_NORMAL))) {
        flat.normal = off_octahedron(vec2f(normal) / 16777214.0 * 2.0 - 1.0);
    }
    return flat;
}

// How much of what is behind a surface it covers.
fn covering(second: vec4u) -> f32 { return f32((second.z >> 24u) | ((second.w >> 24u) << 8u)) / 65535.0; }
