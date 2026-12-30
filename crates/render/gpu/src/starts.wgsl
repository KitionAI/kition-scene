// The light that comes back from what is close to a corner: the sums of `bounce` and `satin` for a GPU.
// Each pixel of a mesh sends two rays from the first of its samples that shows the mesh, and shares what
// they bring with its other samples of the same patch.

struct Start {
    position: vec3f,
    // The sample's place in the band.
    place: u32,
    normal: vec3f,
    depth: f32,
    // How much of the light that comes back the surface sends on, and then that light.
    light: vec3f,
    record: u32,
    across: vec3f,
    spare: u32,
}

const REACH = 4u;

fn start_direction(start: Start, second: bool) -> vec3f {
    let pixel = (vec2u(start.place & 0xffffu, start.place >> 16u) + frame.corner) / frame.grid;
    let phase = (pixel.x & 1u) * 8u + (pixel.y & 1u) * 4u + (pixel.x & 2u) + ((pixel.y & 2u) >> 1u);
    let r2 = (f32(phase) + 0.5) / 16.0;
    let angle = f32((phase * 7u) % 16u) * PI / 16.0;
    let sides = around(start.normal);
    let side = (sides[0] * cos(angle) + sides[1] * sin(angle)) * sqrt(r2);
    return start.normal * sqrt(1.0 - r2) + select(side, -side, second);
}

fn start_bias(start: Start) -> f32 {
    let far = abs(start.position);
    return max(max(max(far.x, far.y), far.z), 1.0) * 2.0e-6;
}
