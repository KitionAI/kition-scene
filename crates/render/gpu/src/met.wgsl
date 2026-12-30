// The point that a ray met, by its place in the list, as the ray sees it.
fn met_point(hit: u32) -> Point {
    let shares = vec2f(bitcast<f32>(layers[hit + HIT_SHARES]), bitcast<f32>(layers[hit + HIT_SHARES + 1u]));
    var p = point_of(layers[hit] - 1u, layers[hit + LAYER_TRIANGLE], shares);
    p.tangent = vec4f(0.0);
    p.place = vec2u(layers[hit + LAYER_PLACE] & 0xffffu, layers[hit + LAYER_PLACE] >> 16u) + frame.corner;
    return seen_along(p, off_octahedron(vec2f(bitcast<f32>(layers[hit + HIT_WAY]), bitcast<f32>(layers[hit + HIT_WAY + 1u]))));
}
