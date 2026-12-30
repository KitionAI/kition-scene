// Two directions across a unit vector and each other, which turn over only where it points well down.
fn around(z: vec3f) -> array<vec3f, 2> {
    let side = select(1.0, -1.0, z.z < -0.5);
    let a = -1.0 / (side + z.z);
    let b = z.x * z.y * a;
    return array<vec3f, 2>(vec3f(1.0 + side * z.x * z.x * a, side * b, -side * z.x), vec3f(b, side + z.y * z.y * a, -z.y));
}

// A unit vector as a place on an octahedron, whose lower half is folded out around its upper one.
fn unfolded(at: vec2f) -> vec2f { return (1.0 - abs(at.yx)) * select(vec2f(-1.0), vec2f(1.0), at >= vec2f(0.0)); }

fn on_octahedron(way: vec3f) -> vec2f {
    let n = way / (abs(way.x) + abs(way.y) + abs(way.z));
    return select(unfolded(n.xy), n.xy, n.z >= 0.0);
}

fn off_octahedron(at: vec2f) -> vec3f {
    let height = 1.0 - abs(at.x) - abs(at.y);
    return normalize(vec3f(select(unfolded(at), at, height >= 0.0), height));
}
