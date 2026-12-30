// Where on its triangle a ray met it, by the hit's place in the list.
fn met_shares(hit: u32) -> vec2f { return vec2f(bitcast<f32>(layers[hit + HIT_SHARES]), bitcast<f32>(layers[hit + HIT_SHARES + 1u])); }

// The way back along the ray.
fn met_way(hit: u32) -> vec3f { return off_octahedron(vec2f(bitcast<f32>(layers[hit + HIT_WAY]), bitcast<f32>(layers[hit + HIT_WAY + 1u]))); }

// The sample of the picture that a layer or a ray belongs to.
fn place_of(layer: u32) -> vec2u { return vec2u(layers[layer + LAYER_PLACE] & 0xffffu, layers[layer + LAYER_PLACE] >> 16u); }
