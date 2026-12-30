// What a surface is at each point of its kind. The module that holds this has `flat_at(p: Point) -> Flat`
// too, the surface at a point.

@group(3) @binding(0) var<uniform> points: Points;
@group(3) @binding(1) var ids: texture_2d<u32>;
@group(3) @binding(2) var<storage, read> layers: array<u32>;

// How much of what is behind it a surface covers.
fn covered(flat: Flat, p: Point) -> f32 {
    let mode = records[p.record].alpha_mode;
    var share = 1.0;
    if (mode == 1u) { share = select(0.0, 1.0, flat.alpha >= records[p.record].cutoff); }
    if (mode == 2u) { share = clamp(flat.alpha, 0.0, 1.0); }
    let transmission = clamp(flat.transmission, 0.0, 1.0);
    if (transmission <= 0.0) { return share; }
    let first = flat.reflectance.x;
    let fresnel = first + (1.0 - first) * fifth(1.0 - abs(dot(p.normal, p.incoming)));
    return share * (1.0 - transmission * (1.0 - fresnel) * 0.9);
}

@fragment
fn paint(@builtin(position) at: vec4f) -> Packed {
    let here = vec2u(at.xy);
    if (points.layers == 0u) {
        let seen = textureLoad(ids, here, 0).xy;
        return packed(flat_at(point_at(seen.x, seen.y, here + frame.corner)), 1.0);
    }
    let layer = LAYER * (points.first + here.y * points.size.x + here.x);
    if (points.layers == 2u) {
        let p = met_point(layer);
        let flat = flat_at(p);
        return packed(flat, select(covered(flat, p), 0.0, absent(p)));
    }
    let place = layers[layer + LAYER_PLACE];
    let p = point_at(layers[layer] - 1u, layers[layer + LAYER_TRIANGLE], vec2u(place & 0xffffu, place >> 16u) + frame.corner);
    let flat = flat_at(p);
    return packed(flat, covered(flat, p));
}
