// What a surface is at each point of its kind. The module that holds this has `flat_at(p: Point) -> Flat`
// too, the surface at a point.

@group(3) @binding(0) var<uniform> points: Points;
@group(3) @binding(1) var ids: texture_2d<u32>;
@group(3) @binding(2) var<storage, read> layers: array<u32>;

// How much of what is behind it a surface covers.
fn covered(flat: Flat, p: Point) -> f32 {
    let mode = records[p.record].alpha_mode;
    var share = 1.0;
    if (mode == 1u) { share = select(0.0, 1.0, flat.alpha > 0.0 && flat.alpha >= records[p.record].cutoff); }
    if (mode == 2u) { share = clamp(flat.alpha, 0.0, 1.0); }
    let transmission = clamp(flat.transmission, 0.0, 1.0);
    if (transmission <= 0.0) { return share; }
    let first = flat.reflectance.x;
    let fresnel = first + (1.0 - first) * fifth(1.0 - abs(dot(p.normal, p.incoming)));
    return share * (1.0 - transmission * (1.0 - fresnel) * 0.9);
}

// Compilers write out the nodes wherever they are called: `flat_at` is called at one place, for a sample's
// own surface, a layer and what a ray met alike.
@fragment
fn paint(@builtin(position) at: vec4f) -> Packed {
    let here = vec2u(at.xy);
    let layer = LAYER * (points.first + here.y * points.size.x + here.x);
    let met = points.layers == 2u;
    var seen: vec2u;
    var place = here;
    if (points.layers == 0u) {
        seen = textureLoad(ids, here, 0).xy;
    } else {
        seen = vec2u(layers[layer] - 1u, layers[layer + LAYER_TRIANGLE]);
        place = place_of(layer);
    }
    place += frame.corner;
    var shares: vec2f;
    if (met) { shares = met_shares(layer); } else { shares = shares_under(seen.x, seen.y, place); }
    var p = point_of(seen.x, seen.y, shares);
    p.place = place;
    var incoming = unit_or_zero(frame.eye - p.position);
    if (met) {
        incoming = met_way(layer);
        p.tangent = vec4f(0.0);
    }
    p = seen_along(p, incoming);
    let flat = flat_at(p);
    var share = 1.0;
    if (points.layers != 0u) { share = covered(flat, p); }
    if (met && absent(p)) { share = 0.0; }
    return packed(flat, share);
}
