// The lights, the shadow maps of suns, and the light from all around: the sums of `Lights` and
// `ShadowMap` for a GPU.

struct Lamp {
    direction: vec3f,
    // Of a sun its first shadow map, the finest, and how many it has. Of others where their depth
    // pictures begin among `panes`, and how many there are.
    first: u32,
    power: vec3f,
    count: u32,
    position: vec3f,
    kind: u32,
    // A panel's half axes; the radius of a ball is the first number.
    u: vec3f,
    shape: u32,
    v: vec3f,
    // The cosine of half the angle of a spot's cone.
    edge: f32,
    softness: f32,
    taps: f32,
    // The lamp's radius where its shadows have soft edges; of a sun the tangent of half the angle it is
    // seen under, 0 for one that is a point, and how deep the nearest thing is that casts a shadow.
    radius: f32,
    top: f32,
}

const SUN = 0u;
const SPOT = 1u;
const AREA_LIGHT = 2u;

const BALL = 1u;
const PANEL = 2u;

// Part of a shadow map's texel that something dims without stopping all light.
struct Veil {
    depth: f32,
    // How much of the light it stops.
    stops: f32,
    // The next one of its texel, counted from one.
    next: u32,
    spare: u32,
}

@group(2) @binding(0) var<uniform> lamps: array<Lamp, 256>;
@group(2) @binding(1) var maps: texture_depth_2d_array;
@group(2) @binding(2) var nearest: sampler;
@group(2) @binding(3) var<storage, read> dimmed: array<u32>;
@group(2) @binding(4) var<storage, read> veils: array<Veil>;
@group(2) @binding(5) var<storage, read> panes: array<u32>;
// How much of the light from all around each pixel gets.
@group(2) @binding(6) var occlusion: texture_2d<f32>;

const BORDER = 16.0;

// Eight places in a disc, a quarter turn on for each of a pixel's four samples.
const SECTOR = array<vec2f, 8>(vec2f(-0.720, 0.475), vec2f(0.860, -0.087), vec2f(0.276, -0.325), vec2f(0.534, 0.427), vec2f(-0.784, -0.369),
    vec2f(-0.227, 0.012), vec2f(-0.128, 0.650), vec2f(-0.177, -0.592));

fn in_disc(phase: u32, tap: u32) -> vec2f {
    var sector = SECTOR;
    let at = sector[tap];
    switch phase {
        case 0u: { return at; }
        case 1u: { return vec2f(-at.y, at.x); }
        case 2u: { return vec2f(at.y, -at.x); }
        default: { return -at; }
    }
}

// Which quarter of the disc a sample takes; 4 for all of it.
fn phase_of(place: vec2u) -> u32 {
    if (frame.grid == 2u || frame.grid == 4u) { return (place.x & 1u) + 2u * (place.y & 1u); }
    if (frame.grid == 3u) {
        var phases = array<u32, 9>(2u, 0u, 3u, 3u, 4u, 1u, 1u, 2u, 0u);
        return phases[place.x % 3u + 3u * (place.y % 3u)];
    }
    return 4u;
}

// How much of the light is stopped before `depth` around a place of a map: at the four nearest texels,
// weighted by how near they are.
fn stopped(sheet: u32, position: vec2f, depth: f32) -> f32 {
    let size = f32(sheets[sheet].size);
    let corner = floor(position);
    let t = position - corner;
    // Across the first row and then across the second.
    let stored = textureGather(maps, nearest, (corner + 1.0) / size, sheet).wzxy;
    let columns = corner.x + vec4f(0.0, 1.0, 0.0, 1.0);
    let rows = corner.y + vec4f(0.0, 0.0, 1.0, 1.0);
    let inside = (columns >= vec4f(0.0)) & (rows >= vec4f(0.0)) & (columns < vec4f(size)) & (rows < vec4f(size));
    var blocked = select(vec4f(0.0), vec4f(1.0), inside & (stored < vec4f(min(depth, 1.0))));
    let first = sheets[sheet].dimmed;
    if (first != NOTHING) {
        for (var texel = 0u; texel < 4u; texel++) {
            if (!inside[texel] || blocked[texel] > 0.0) { continue; }
            var next = dimmed[first + u32(rows[texel]) * u32(size) + u32(columns[texel])];
            while (next != 0u) {
                let veil = veils[next - 1u];
                if (veil.depth < depth) { blocked[texel] += (1.0 - blocked[texel]) * veil.stops; }
                next = veil.next;
            }
        }
    }
    let across = blocked.xz + (blocked.yw - blocked.xz) * t.x;
    return across.x + (across.y - across.x) * t.y;
}

// How much of a sun reaches a point by one of its maps; 1 outside it.
fn reaching(sheet: u32, lamp: u32, point: vec3f, normal: vec3f, to_light: vec3f, phase: u32) -> f32 {
    let s = &sheets[sheet];
    let depth = dot((*s).depth_row, vec4f(point, 1.0));
    if (depth <= 0.0) { return 1.0; }
    let shift = normal * (*s).texel * 1.5;
    let clip = (*s).view_projection * vec4f(point + shift, 1.0);
    if (clip.w <= 0.0) { return 1.0; }
    let ndc = clip.xy / clip.w;
    if (any(abs(ndc) > vec2f(1.0))) { return 1.0; }
    let position = vec2f(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * f32((*s).size);
    let shifted = depth + dot((*s).depth_row.xyz, shift);
    let cosine = clamp(dot(normal, to_light), 0.05, 1.0);
    let slope = sqrt(1.0 - cosine * cosine) / cosine;
    let reference = (shifted - (*s).texel * (1.0 + 2.0 * min(slope, 8.0)) - (*s).low) / (*s).range;
    let spread = clamp(lamps[lamp].softness, 0.75, 6.0) * lamps[lamp].taps * 0.5;
    let first = select(phase, 0u, phase > 3u);
    let end = select(phase + 1u, 4u, phase > 3u);
    var blocked = 0.0;
    for (var turn = first; turn < end; turn++) {
        for (var tap = 0u; tap < 8u; tap++) { blocked += stopped(sheet, position - 0.5 + in_disc(turn, tap) * spread, reference); }
    }
    return 1.0 - blocked / (8.0 * f32(end - first));
}

// How far a look for a wide sun's shadows goes at most, in texels: where a coarser map can take over, and
// on the coarsest.
const WIDE_REACH = 24.0;
const WIDE_MOST = 64.0;

// A place as one map of a wide sun has it.
struct Glance {
    // Whether the map has it at all.
    there: bool,
    // In texels, from the middle of the first.
    centre: vec2f,
    // How deep it is, and how deep what stops its light is at most.
    depth: f32,
    reference: f32,
    // How much nearer to the sun the cone's side comes over a texel.
    rise: f32,
    // The filter for sharp edges, in texels.
    least: f32,
}

fn glance_at(sheet: u32, lamp: u32, point: vec3f, normal: vec3f, to_light: vec3f) -> Glance {
    let s = &sheets[sheet];
    var look: Glance;
    let depth = dot((*s).depth_row, vec4f(point, 1.0));
    let shift = normal * (*s).texel * 1.5;
    let at = (*s).view_projection * vec4f(point + shift, 1.0);
    if (depth <= 0.0 || any(abs(at.xy) > vec2f(1.0))) { return look; }
    let cosine = clamp(dot(normal, to_light), 0.05, 1.0);
    let slope = sqrt(1.0 - cosine * cosine) / cosine;
    look.there = true;
    look.centre = vec2f(at.x + 1.0, 1.0 - at.y) * 0.5 * f32((*s).size) - 0.5;
    look.depth = depth + dot((*s).depth_row.xyz, shift);
    look.reference = look.depth - (*s).texel * (1.0 + 2.0 * min(slope, 8.0));
    look.rise = (*s).texel / lamps[lamp].radius;
    look.least = clamp(lamps[lamp].softness, 0.75, 6.0) * lamps[lamp].taps * 0.5;
    return look;
}

// What stops light `away` texels to the side is in the cone when it is nearer to the sun than this.
fn in_cone(look: Glance, away: f32) -> f32 {
    return min(look.reference, look.depth - max(away - look.least, 0.0) * look.rise);
}

// What stops the light before `depth` at a texel: how much of it, and how deep the nearest of it is.
fn stopper(sheet: u32, texel: vec2i, depth: f32) -> vec2f {
    let s = &sheets[sheet];
    let size = i32((*s).size);
    if (any(texel < vec2i(0)) || any(texel >= vec2i(size))) { return vec2f(0.0); }
    let before = (depth - (*s).low) / (*s).range;
    let stored = textureLoad(maps, texel, sheet, 0);
    if (stored < min(before, 1.0)) { return vec2f(1.0, stored * (*s).range + (*s).low); }
    if ((*s).dimmed == NOTHING) { return vec2f(0.0); }
    var found = vec2f(0.0);
    var next = dimmed[(*s).dimmed + u32(texel.y * size + texel.x)];
    while (next != 0u) {
        let veil = veils[next - 1u];
        if (veil.depth < before) {
            let own = veil.depth * (*s).range + (*s).low;
            found = vec2f(found.x + (1.0 - found.x) * veil.stops, select(own, min(found.y, own), found.x > 0.0));
        }
        next = veil.next;
    }
    return found;
}

// How far over a place what stops its light is, on the average of `radius` texels around; 0 where
// nothing does.
fn height_over(sheet: u32, look: Glance, radius: f32, phase: u32) -> f32 {
    let middle = stopper(sheet, vec2i(floor(look.centre + 0.5)), in_cone(look, 0.0));
    var sum = middle.x * middle.y;
    var weight = middle.x;
    for (var turn = select(phase, 0u, phase > 3u); turn < select(phase + 1u, 4u, phase > 3u); turn++) {
        for (var tap = 0u; tap < 8u; tap++) {
            let offset = in_disc(turn, tap) * radius;
            let found = stopper(sheet, vec2i(floor(look.centre + 0.5 + offset)), in_cone(look, length(offset)));
            sum += found.x * found.y;
            weight += found.x;
        }
    }
    if (weight <= 0.0) { return 0.0; }
    return max(look.depth - sum / weight, 0.0);
}

// How much of the light comes through a filter of `radius` texels.
fn left_of(sheet: u32, look: Glance, radius: f32, phase: u32) -> f32 {
    let first = select(phase, 0u, phase > 3u);
    let end = select(phase + 1u, 4u, phase > 3u);
    var blocked = 0.0;
    for (var turn = first; turn < end; turn++) {
        for (var tap = 0u; tap < 8u; tap++) {
            let offset = in_disc(turn, tap) * radius;
            blocked += stopped(sheet, look.centre + offset, (in_cone(look, length(offset)) - sheets[sheet].low) / sheets[sheet].range);
        }
    }
    return 1.0 - blocked / (8.0 * f32(end - first));
}

// How far to trust a map at a point: 1 inside, falling to 0 where a filter would go over its border.
fn trust(sheet: u32, point: vec3f, border: f32) -> f32 {
    let at = sheets[sheet].view_projection * vec4f(point, 1.0);
    let size = f32(sheets[sheet].size);
    let inside = (1.0 - max(abs(at.x), abs(at.y))) * 0.5 * size;
    return clamp((inside - border) / (size / 16.0), 0.0, 1.0);
}

// How much of a sun with a width reaches a point: what stops its light within the cone to its disc makes
// a soft edge as wide as it is far away.
fn wide_reaching(lamp: u32, point: vec3f, normal: vec3f, to_light: vec3f, phase: u32) -> f32 {
    let first = lamps[lamp].first;
    let last = first + lamps[lamp].count - 1u;
    let tangent = lamps[lamp].radius;
    // The widest edge that something above can make here.
    let widest = tangent * (dot(sheets[last].depth_row, vec4f(point, 1.0)) - lamps[lamp].top);
    if (widest <= 0.0) { return 1.0; }
    var searched = first;
    while (searched < last && !(widest <= WIDE_REACH * sheets[searched].texel && trust(searched, point, WIDE_REACH + 2.0) > 0.0)) { searched++; }
    let around = glance_at(searched, lamp, point, normal, to_light);
    var height = 0.0;
    if (around.there) {
        height = height_over(searched, around, clamp(widest / sheets[searched].texel, 1.0, select(WIDE_REACH, WIDE_MOST, searched == last)), phase);
    }
    let edge = tangent * height;
    var lit = 0.0;
    var left = 1.0;
    for (var sheet = first; sheet <= last; sheet++) {
        let radius = edge / sheets[sheet].texel;
        var share = left;
        if (sheet < last) { share = left * trust(sheet, point, WIDE_REACH + 2.0) * clamp((WIDE_REACH - radius) / (WIDE_REACH / 4.0), 0.0, 1.0); }
        if (share > 0.0) {
            let look = glance_at(sheet, lamp, point, normal, to_light);
            var through = 1.0;
            if (look.there) { through = left_of(sheet, look, clamp(radius, look.least, select(WIDE_REACH, WIDE_MOST, sheet == last)), phase); }
            lit += share * through;
            left -= share;
        }
        if (left <= 1e-4) { break; }
    }
    return lit;
}

// How much of a sun reaches a point: by the finest of its maps, blended into the next one towards
// the border.
fn sun_reaching(lamp: u32, point: vec3f, surface_normal: vec3f, to_light: vec3f, phase: u32) -> f32 {
    let count = lamps[lamp].count;
    if (count == 0u) { return 1.0; }
    let normal = select(surface_normal, -surface_normal, dot(surface_normal, to_light) < 0.0);
    if (lamps[lamp].radius > 0.0) { return wide_reaching(lamp, point, normal, to_light, phase); }
    var lit = 0.0;
    var left = 1.0;
    for (var index = 0u; index < count; index++) {
        let sheet = lamps[lamp].first + index;
        var share = left;
        if (index + 1u < count) {
            share = left * trust(sheet, point, BORDER);
        }
        if (share > 0.0) {
            lit += share * reaching(sheet, lamp, point, normal, to_light, phase);
            left -= share;
        }
        if (left <= 1e-4) { break; }
    }
    return lit;
}

fn visible(lamp: u32, point: vec3f, normal: vec3f, toward: vec3f, phase: u32) -> f32 {
    if (lamps[lamp].kind == SUN) { return sun_reaching(lamp, point, normal, toward, phase); }
    return lamp_reaching(lamp, point, normal, toward, phase);
}

// The light a surface sends to the viewer: `normal` is the one it is lit with, `shadow_normal` the
// one its shadows are looked up with.
fn lighted(flat: Flat, position: vec3f, own_normal: vec3f, shadow_normal: vec3f, to_eye: vec3f, place: vec2u) -> vec3f {
    let base = clamp(flat.base, vec3f(0.0), vec3f(1.0));
    let metallic = clamp(flat.metallic, 0.0, 1.0);
    let roughness = clamp(flat.roughness, 0.0, 1.0);
    let normal = select(own_normal, -own_normal, dot(own_normal, to_eye) < 0.0);
    let diffuse_color = base * (1.0 - metallic);
    let specular_color = mix(flat.reflectance, base, metallic);
    let highest = clamp(50.0 * max(max(flat.reflectance.x, flat.reflectance.y), flat.reflectance.z), 0.0, 1.0);
    let edge = highest + (1.0 - highest) * metallic;
    let shine = clamp(roughness, 0.03, 1.0);
    let shininess = 2.0 / (shine * shine * shine * shine) - 2.0;
    let gloss = (1.0 - roughness) * (1.0 - roughness);
    let facing = max(dot(normal, to_eye), 0.0);
    let fresnel = specular_color + max(vec3f(edge) - specular_color, vec3f(0.0)) * fifth(1.0 - facing) * gloss;
    var open = 1.0;
    if (frame.occluded != 0u) { open = textureLoad(occlusion, place / frame.grid, 0).x; }
    var total = (diffuse_color + fresnel) * frame.background * open + flat.emission;
    let phase = phase_of(place);
    for (var lamp = 0u; lamp < frame.lamps; lamp++) {
        let light = incident(lamp, position);
        let to_light = light.toward;
        let cosine = max(dot(normal, to_light), 0.0);
        var lambert = select(0.0, matt(lamp, normal, to_light, light.squared), metallic < 1.0);
        if (flat.through > 0.0) { lambert = mix(lambert, matt(lamp, -normal, to_light, light.squared), flat.through); }
        if (cosine <= 0.0 && lambert <= 0.0) { continue; }
        var reflected = vec3f(0.0);
        if (metallic < 1.0) {
            let specular = dielectric_gloss(lamp, normal, to_eye, to_light, light.squared, roughness);
            reflected = (1.0 - flat.reflectance) * base * lambert + flat.reflectance * (specular * cosine);
        }
        if (metallic > 0.0) {
            let shining = base * (metal_gloss(lamp, normal, to_light + to_eye, light.squared, shininess) * cosine);
            reflected = select(mix(reflected, shining, metallic), shining, metallic >= 1.0);
        }
        reflected *= light.strength;
        if (all(reflected == vec3f(0.0))) { continue; }
        total += reflected * visible(lamp, position, shadow_normal, to_light, phase);
    }
    return total;
}

// A normal bent from `normal` as the viewer along `view` sees it: one that crossed the horizon folds
// back towards the viewer.
fn folded(normal: vec3f, bent: vec3f, view: vec3f) -> vec3f {
    let cosine = dot(bent, view);
    return select(bent, bent - 2.0 * cosine * view, cosine * dot(normal, view) < 0.0);
}

// The normal a surface is lit with: the nodes', back on the side of the fragment's own.
fn lit_normal(flat: Flat, p: Point) -> vec3f {
    let own = p.normal * p.side;
    if (all(flat.normal == vec3f(0.0))) { return own; }
    return folded(own, flat.normal * p.side, p.incoming);
}

// What nodes are told of the light that a surface sends to the viewer. What a ray meets tells them none.
fn lit(c: Closure, p: Point) -> vec3f {
    if (points.layers == 2u) { return unlit(c, p); }
    let flat = flattened(c);
    let normal = lit_normal(flat, p);
    return lighted(flat, p.position, normal, normal, p.incoming, p.place) * flat.alpha;
}
