// Lamps that are somewhere, with a size: the sums of `LightInfo`, `Emitter` and `ShadowMap` for a GPU.
// Their depth pictures come as the software renderer draws them.

// The words of a depth picture among `panes`: its view, its view projection, the row that gives depths,
// and then as below. What begins at `NOTHING` is not there.
const PANE = 48u;
const PANE_SIZE = 36u;
const PANE_TEXEL = 37u;
const PANE_REACH = 38u;
const PANE_DEPTHS = 39u;
const PANE_NEAR = 40u;
const PANE_PASS = 41u;
const PANE_AREAS = 42u;
const PANE_TILES = 43u;
const PANE_CELLS = 44u;
const PANE_SAMPLES = 45u;

const TILE = 16u;
const AREA = 5u;
// An infinite number's bits. Depths are positive: what is not less is not there.
const ENDLESS = 0x7f800000u;

fn pane_number(at: u32) -> f32 { return bitcast<f32>(panes[at]); }
fn pane_four(at: u32) -> vec4f { return vec4f(pane_number(at), pane_number(at + 1u), pane_number(at + 2u), pane_number(at + 3u)); }
fn pane_matrix(at: u32) -> mat4x4f { return mat4x4f(pane_four(at), pane_four(at + 4u), pane_four(at + 8u), pane_four(at + 12u)); }

fn real(x: f32) -> f32 { return select(0.0, x, abs(x) < 3e38); }

struct Incident {
    toward: vec3f,
    strength: vec3f,
    squared: f32,
}

// The way to a lamp, the light that would fall on a surface that faces it, and how far away it is, squared.
fn incident(lamp: u32, position: vec3f) -> Incident {
    let l = &lamps[lamp];
    if ((*l).kind == SUN) { return Incident(-(*l).direction, (*l).power / PI, 0.0); }
    let offset = (*l).position - position;
    let squared = max(dot(offset, offset), 1e-4);
    let toward = offset / sqrt(squared);
    var strength = (*l).power / (4.0 * PI * PI * squared);
    if ((*l).kind == SPOT) {
        strength *= clamp((dot(-toward, (*l).direction) - (*l).edge) / max(1.0 - (*l).edge, 1e-3), 0.0, 1.0);
    }
    if ((*l).kind == AREA_LIGHT) { strength *= 4.0 * max(dot(-toward, (*l).direction), 0.0); }
    return Incident(toward, strength, squared);
}

// Half the angle of an edge as the surface sees it, times how far its plane leans to the surface.
fn edge_angle(normal: vec3f, p: vec3f, q: vec3f) -> f32 {
    let pole = cross(p, q);
    let far = length(pole);
    if (far > 0.0) { return dot(normal, pole) * (atan2(far, dot(p, q)) / far); }
    return 0.0;
}

// How much of a lamp's light falls on a matt surface: its cosine, or for a panel the part of it above
// the surface's horizon.
fn matt(lamp: u32, normal: vec3f, toward: vec3f, squared: f32) -> f32 {
    let centre = dot(normal, toward);
    if (lamps[lamp].shape != PANEL) { return max(centre, 0.0); }
    let u = lamps[lamp].u;
    let v = lamps[lamp].v;
    let r = sqrt(squared);
    let height = centre * r;
    let span = abs(dot(normal, u)) + abs(dot(normal, v));
    if (height + span <= 0.0) { return 0.0; }
    let projected = abs(dot(toward, cross(u, v)));
    let axis = toward * r;
    if (projected < 1e-5 * squared || (height >= span && dot(u, u) + dot(v, v) < 0.012 * squared)) {
        let a = (u + v) / sqrt(3.0);
        let b = (u - v) / sqrt(3.0);
        var places = array<vec3f, 4>(axis + a, axis - a, axis + b, axis - b);
        var sum = 0.0;
        for (var i = 0u; i < 4u; i++) {
            let ratio = squared / max(dot(places[i], places[i]), 1e-6);
            sum += max(dot(normal, places[i]), 0.0) * ratio * ratio;
        }
        return sum / (4.0 * r);
    }
    // Around the part above the horizon, edge by edge.
    var corners = array<vec3f, 4>(axis - u - v, axis + u - v, axis + u + v, axis - u + v);
    var total = 0.0;
    var first = vec3f(0.0);
    var last = vec3f(0.0);
    var any_yet = false;
    var previous = corners[3];
    var side = dot(normal, previous);
    for (var i = 0u; i < 4u; i++) {
        let corner = corners[i];
        let next = dot(normal, corner);
        if ((side > 0.0) != (next > 0.0)) {
            let crossing = mix(previous, corner, side / (side - next));
            if (any_yet) { total += edge_angle(normal, last, crossing); } else { first = crossing; }
            last = crossing;
            any_yet = true;
        }
        if (next > 0.0) {
            if (any_yet) { total += edge_angle(normal, last, corner); } else { first = corner; }
            last = corner;
            any_yet = true;
        }
        previous = corner;
        side = next;
    }
    if (any_yet) { total += edge_angle(normal, last, first); }
    return real(abs(total) * squared / (8.0 * projected));
}

fn across_half(axis: vec3f, middle: vec3f, power_of: f32, projected: f32) -> vec3f {
    let tangent = axis - middle * dot(axis, middle);
    return tangent * sqrt(power_of / (3.0 * max(projected, dot(tangent, tangent))));
}

// The gloss of a dielectric, relative to a unit Lambertian, wider by the lamp's size.
fn dielectric_gloss(lamp: u32, normal: vec3f, eye: vec3f, toward: vec3f, squared: f32, roughness: f32) -> f32 {
    let view = clamp(dot(normal, eye), 0.0, 1.0);
    let incoming = clamp(dot(normal, toward), 0.0, 1.0);
    let sum = toward + eye;
    let middle = unit_or_zero(sum);
    let cosine = clamp(dot(normal, middle), 0.0, 1.0);
    let alpha = clamp(roughness, 0.03, 1.0) * clamp(roughness, 0.03, 1.0);
    let alpha2 = alpha * alpha;
    let projected = squared * dot(sum, sum);
    var width = alpha2;
    var across = alpha2;
    if (lamps[lamp].shape == BALL) {
        width = alpha2 + min(lamps[lamp].u.x * lamps[lamp].u.x / max(projected, 1e-12), 1.0) * 0.5;
        across = width;
    }
    if (lamps[lamp].shape == PANEL) {
        let a = across_half(lamps[lamp].u, middle, 2.0, projected);
        let b = across_half(lamps[lamp].v, middle, 2.0, projected);
        let turned = cross(a, b);
        let det = alpha2 * (alpha2 + dot(a, a) + dot(b, b)) + dot(turned, turned);
        let perpendicular = unit_or_zero(cross(middle, normal));
        let on_a = dot(perpendicular, a);
        let on_b = dot(perpendicular, b);
        width = sqrt(det);
        across = det / (alpha2 + on_a * on_a + on_b * on_b);
    }
    let cos2 = cosine * cosine;
    let slope = cos2 + (1.0 - cos2) / across;
    let smith_view = sqrt(alpha2 + (1.0 - alpha2) * view * view);
    let smith_incoming = sqrt(alpha2 + (1.0 - alpha2) * incoming * incoming);
    let visibility = 0.5 / max(incoming * smith_view + view * smith_incoming, 1e-6);
    return real(visibility / (width * slope * slope));
}

// The gloss of a metal, relative to a unit Lambertian, wider by the lamp's size.
fn metal_gloss(lamp: u32, normal: vec3f, directions: vec3f, squared: f32, power_of: f32) -> f32 {
    let middle = unit_or_zero(directions);
    var alignment = max(dot(normal, middle), 0.0);
    let projected = squared * dot(directions, directions);
    var exponent = power_of;
    var gain = 1.0;
    if (power_of > 0.0 && projected > 1e-12) {
        // Hardly more than one is a lot to a high power.
        if (lamps[lamp].shape == BALL || lamps[lamp].shape == PANEL) { alignment = min(alignment, 1.0); }
        if (lamps[lamp].shape == BALL) {
            let variance = min(lamps[lamp].u.x * lamps[lamp].u.x / projected, 1.0) * 0.25;
            gain = 1.0 / (1.0 + power_of * variance);
            exponent = power_of * gain;
        }
        if (lamps[lamp].shape == PANEL) {
            let a = across_half(lamps[lamp].u, middle, power_of, projected);
            let b = across_half(lamps[lamp].v, middle, power_of, projected);
            let turned = cross(a, b);
            let determinant = 1.0 + dot(a, a) + dot(b, b) + dot(turned, turned);
            let across = unit_or_zero(cross(middle, normal));
            let on_a = dot(across, a);
            let on_b = dot(across, b);
            exponent = power_of * min((1.0 + on_a * on_a + on_b * on_b) / determinant, 1.0);
            gain = 1.0 / sqrt(determinant);
        }
    }
    return real(power(alignment, exponent) * (power_of + 8.0) * gain / (8.0 * PI));
}

// A place looked up in a depth picture.
struct Look {
    pane: u32,
    size: i32,
    centre: vec2f,
    // The depth of the surface there, and what is nearer than `reference` is before it.
    depth: f32,
    reference: f32,
    // How the surface's depth changes from texel to texel, as a part of it.
    gradient: vec2f,
    // The axes of a panel's shadow, and whether there are any.
    u: vec2f,
    v: vec2f,
    panel: bool,
    // Something covers part of a texel nearby.
    pieces: bool,
}

// How much of the light a texel stops before the surface, and at what depth on the surface's plane.
fn blocker(look: ptr<function, Look>, x: i32, y: i32, reference: f32) -> vec2f {
    let size = (*look).size;
    if (x < 0 || y < 0 || x >= size || y >= size) { return vec2f(0.0); }
    let pane = (*look).pane;
    let slot = u32(y) * u32(size) + u32(x);
    let factor = 1.0 + dot(vec2f(f32(x), f32(y)) - (*look).centre, (*look).gradient);
    if (factor <= 0.0) { return vec2f(0.0); }
    let whole = panes[panes[pane + PANE_DEPTHS] + slot];
    if (whole < ENDLESS && bitcast<f32>(whole) * factor < reference) { return vec2f(1.0, bitcast<f32>(whole) * factor); }
    var base = vec2f(0.0);
    if (panes[pane + PANE_NEAR] != NOTHING) {
        let near = panes[panes[pane + PANE_NEAR] + slot];
        if (near < ENDLESS && bitcast<f32>(near) * factor < reference) {
            base = vec2f(1.0 - pane_number(panes[pane + PANE_PASS] + slot), bitcast<f32>(near) * factor);
        }
    }
    if (!(*look).pieces || panes[pane + PANE_TILES] == NOTHING) { return base; }
    let stride = (u32(size) + TILE - 1u) / TILE;
    let tile = panes[panes[pane + PANE_TILES] + u32(y) / TILE * stride + u32(x) / TILE];
    if (tile == NOTHING) { return base; }
    let cell = panes[pane + PANE_CELLS] + 2u * (tile + u32(y) % TILE * TILE + u32(x) % TILE);
    let end = panes[cell] + panes[cell + 1u];
    for (var sample = panes[cell]; sample < end; sample++) {
        // How much it stops, its depth, and where in the texel it is.
        let own = pane_four(panes[pane + PANE_SAMPLES] + 4u * sample);
        let z = own.y * (factor + dot(own.zw, (*look).gradient));
        if (z > 0.0 && z < reference) {
            base.x += (1.0 - base.x) * min(own.x, 1.0);
            if (base.y == 0.0 || z < base.y) { base.y = z; }
        }
    }
    return base;
}

fn blended(quad: vec4f, t: vec2f) -> f32 {
    let across = quad.xz + (quad.yw - quad.xz) * t.x;
    return across.x + (across.y - across.x) * t.y;
}

// How much is stopped at a place between four texels.
fn filtered(look: ptr<function, Look>, position: vec2f, reference: f32) -> f32 {
    let corner = floor(position);
    let at = vec2i(corner);
    var quad: vec4f;
    for (var i = 0; i < 4; i++) { quad[i] = blocker(look, at.x + (i & 1), at.y + (i >> 1u), reference).x; }
    return blended(quad, position - corner);
}

// One place in each row and column of eight, a quarter turn on for each of a pixel's four samples.
const STRIP = array<vec2f, 8>(vec2f(-0.96875, -0.21875), vec2f(-0.65625, 0.53125), vec2f(-0.40625, -0.78125), vec2f(-0.03125, 0.09375),
    vec2f(0.15625, -0.59375), vec2f(0.46875, 0.90625), vec2f(0.71875, 0.28125), vec2f(0.84375, -0.34375));

fn in_square(phase: u32, tap: u32) -> vec2f {
    var strip = STRIP;
    let at = strip[tap];
    switch phase {
        case 0u: { return at; }
        case 1u: { return vec2f(-at.y, at.x); }
        case 2u: { return -at; }
        default: { return vec2f(at.y, -at.x); }
    }
}

const OUTER = array<vec2f, 9>(vec2f(0.0), vec2f(0.88, 0.0), vec2f(-0.88, 0.0), vec2f(0.0, 0.88), vec2f(0.0, -0.88), vec2f(0.62, 0.62),
    vec2f(-0.62, 0.62), vec2f(0.62, -0.62), vec2f(-0.62, -0.62));

fn on_axes(look: ptr<function, Look>, offset: vec2f) -> vec2f {
    if ((*look).panel) { return (*look).u * offset.x + (*look).v * offset.y; }
    return offset;
}

// How much of a lamp with a size reaches a surface: how far what is in the way is from it says how wide
// the shadow's edge is. `extent` is the lamp's radius in texels as the surface sees it.
fn soft(look: ptr<function, Look>, extent: f32, phase: u32) -> f32 {
    let pane = (*look).pane;
    let radius = f32(panes[pane + PANE_REACH]);
    let search = clamp(extent, 1.0, radius);
    let centre = (*look).centre;
    let origin = centre + 0.5;
    let depth = (*look).depth;
    let reference = (*look).reference;
    let last = u32((*look).size) - 1u;
    let stride = last / TILE + 1u;
    let tile = min(u32(max(origin.y, 0.0)), last) / TILE * stride + min(u32(max(origin.x, 0.0)), last) / TILE;
    let area = panes[pane + PANE_AREAS] + AREA * tile;
    let nearest_depth = pane_number(area);
    let steep = radius * (abs((*look).gradient.x) + abs((*look).gradient.y));
    (*look).pieces = panes[area + 4u] != 0u;
    if (steep < 1.0) {
        if (nearest_depth * (1.0 - steep) >= reference) { return 1.0; }
        if (pane_number(area + 3u) * (1.0 + steep) < reference) { return 0.0; }
    }
    var sum = 0.0;
    var weight = 0.0;
    let wide = select(0.0, clamp(3.0 * search / radius - 1.0, 0.0, 1.0), (*look).panel && radius > f32(TILE));
    if (wide > 0.0) {
        let step = radius / 3.0;
        let grid = centre / step;
        for (var i = 0; i < 36; i++) {
            let node = floor(grid) + vec2f(f32(i % 6 - 2), f32(i / 6 - 2));
            // Halves go away from zero.
            let place = vec2i(sign(node) * floor(abs(node * step) + 0.5));
            let own = blocker(look, place.x, place.y, reference);
            if (own.x <= 0.0) { continue; }
            let width = clamp(extent * (depth - own.y) / max(own.y, 1e-6) + step, step, max(search, step));
            let axis = max(1.0 - abs(node - grid) * (step / width), vec2f(0.0));
            let w = wide * own.x * axis.x * axis.y * (radius / width);
            sum += w * own.y;
            weight += w;
        }
    }
    if (wide < 1.0) {
        var outer = OUTER;
        for (var i = 0u; i < 9u; i++) {
            let place = vec2i(floor(origin + on_axes(look, outer[i]) * search));
            let own = blocker(look, place.x, place.y, reference);
            sum += (1.0 - wide) * own.x * own.y;
            weight += (1.0 - wide) * own.x;
        }
    }
    let alone = weight <= 0.0;
    var before = sum / select(weight, 1.0, alone);
    if (alone) {
        before = nearest_depth * (1.0 + dot(vec2f(pane_number(area + 1u), pane_number(area + 2u)) - centre, (*look).gradient));
        if (!(before > 0.0 && before < reference)) { return 1.0 - filtered(look, centre, reference); }
    }
    let spread = clamp(extent * (depth - before) / max(before, 1e-6), 0.0, select(radius, radius - 1.0, (*look).panel));
    if (spread <= 0.5) { return 1.0 - filtered(look, centre, reference); }
    let first = select(phase, 0u, phase > 3u);
    let end = select(phase + 1u, 4u, phase > 3u);
    var blocked = 0.0;
    for (var tap = 8u * first; tap < 8u * end; tap++) {
        var offset: vec2f;
        if ((*look).panel) { offset = on_axes(look, in_square(tap / 8u, tap % 8u)); } else { offset = in_disc(tap / 8u, tap % 8u); }
        let delta = offset * spread;
        let position = centre + delta;
        let distance = max(abs(delta.x), abs(delta.y));
        var limit = reference;
        if (alone && !(*look).panel) { limit = min(reference, depth * extent / max(extent + max(distance - 1.0, 0.0), 1e-6)); }
        let corner = floor(position);
        var quad: vec4f;
        for (var i = 0; i < 4; i++) {
            let own = blocker(look, i32(corner.x) + (i & 1), i32(corner.y) + (i >> 1u), limit);
            quad[i] = own.x;
            if ((*look).panel) { quad[i] *= clamp(extent * (depth - own.y) / max(own.y, 1e-6) + 1.5 - distance, 0.0, 1.0); }
        }
        blocked += blended(quad, position - corner);
    }
    blocked /= 8.0 * f32(end - first);
    if (spread >= 1.5) { return 1.0 - blocked; }
    let middle = filtered(look, centre, reference);
    return 1.0 - (middle + (blocked - middle) * (spread - 0.5));
}

// How much of a lamp reaches a point, by its depth pictures.
fn lamp_reaching(lamp: u32, point: vec3f, surface_normal: vec3f, toward: vec3f, phase: u32) -> f32 {
    let l = &lamps[lamp];
    if ((*l).count == 0u) { return 1.0; }
    let normal = select(surface_normal, -surface_normal, dot(surface_normal, toward) < 0.0);
    var pane = (*l).first;
    if ((*l).count > 1u) {
        let offset = point - (*l).position;
        let size = abs(offset);
        var side = select(5u, 4u, offset.z >= 0.0);
        if (size.x >= size.y && size.x >= size.z) { side = select(1u, 0u, offset.x >= 0.0); } else if (size.y >= size.z) { side = select(3u, 2u, offset.y >= 0.0); }
        pane += PANE * side;
    }
    if (panes[pane + PANE_DEPTHS] == NOTHING) { return 1.0; }
    let row = pane_four(pane + 32u);
    let depth = dot(row, vec4f(point, 1.0));
    if (depth <= 0.0) { return 1.0; }
    let texel_there = pane_number(pane + PANE_TEXEL);
    let texel = texel_there * depth;
    let shift = select(normal * texel * 1.5, vec3f(0.0), (*l).radius > 0.0);
    let clip = pane_matrix(pane + 16u) * vec4f(point + shift, 1.0);
    if (clip.w <= 0.0) { return 1.0; }
    let ndc = clip.xy / clip.w;
    if (any(abs(ndc) > vec2f(1.0))) { return 1.0; }
    var look: Look;
    look.pane = pane;
    look.size = i32(panes[pane + PANE_SIZE]);
    let size = f32(look.size);
    let position = vec2f(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * size;
    let shifted = depth + dot(row.xyz, shift);
    if ((*l).radius > 0.0) {
        let view = pane_matrix(pane);
        let n = (view * vec4f(normal, 0.0)).xyz;
        let xy = (position - size * 0.5) * texel_there;
        let across = vec2f(n.x, -n.y);
        let below = dot(xy, across) - n.z;
        if (abs(below) > 1e-5) { look.gradient = across * (texel_there / below); }
        var radius = (*l).radius;
        if ((*l).shape == PANEL) {
            let a = (view * vec4f((*l).u, 0.0)).xyz;
            let b = (view * vec4f((*l).v, 0.0)).xyz;
            let u = vec2f(a.x, -a.y) + xy * a.z;
            let v = vec2f(b.x, -b.y) + xy * b.z;
            let bound = max(abs(u.x) + abs(v.x), abs(u.y) + abs(v.y));
            if (bound < 3e38 && bound > 1e-8) {
                radius = bound;
                look.panel = true;
                look.u = u / bound;
                look.v = v / bound;
            }
        }
        look.centre = position - 0.5;
        look.depth = shifted;
        look.reference = shifted * (1.0 - 0.5 * texel_there);
        return soft(&look, radius / max(texel_there * shifted, 1e-6), phase);
    }
    // A lamp without a size: a regular grid of places.
    let cosine = clamp(dot(normal, toward), 0.05, 1.0);
    let slope = sqrt(1.0 - cosine * cosine) / cosine;
    let reference = shifted - texel * (1.0 + 2.0 * min(slope, 8.0));
    let spread = clamp((*l).softness / max(depth, 0.1), 0.75, 6.0);
    look.pieces = true;
    let taps = i32((*l).taps);
    var blocked = 0.0;
    for (var i = 0; i < taps * taps; i++) {
        let place = vec2i(position + (vec2f(f32(i % taps), f32(i / taps)) - (f32(taps) - 1.0) / 2.0) * spread);
        // Nothing leans here: the places are looked up as they are.
        blocked += blocker(&look, place.x, place.y, reference).x;
    }
    return 1.0 - blocked / f32(taps * taps);
}
