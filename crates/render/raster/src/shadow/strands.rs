//! Shadow views of temporary camera-facing hair. The centreline and
//! diameter are shared by all views. Only the transverse axis changes.
use glam::{Mat4, Vec3};
use kition_scene_model::{Bounds, Mesh};

/// Culling and directional light fitting must also be independent of
/// the orientation of a camera strip. Enclose each cross section in a ball.
pub(super) fn bounds(mesh: &Mesh, world: Mat4) -> Bounds {
    if !mesh.hair_ribbons || !mesh.positions.len().is_multiple_of(2) {
        return mesh.bounds(world);
    }
    let scale = Vec3::new(world.row(0).truncate().length(), world.row(1).truncate().length(), world.row(2).truncate().length());
    mesh.positions.as_chunks::<2>().0.iter().fold(Bounds::EMPTY, |bounds, &[a, b]| {
        let centre = world.transform_point3((a + b) * 0.5);
        let radius = scale * (0.5 * a.distance(b));
        bounds.with(centre - radius).with(centre + radius)
    })
}

pub(super) fn facing(mesh: &Mesh, eye: Mat4, orthographic: bool) -> Option<Vec<Vec3>> {
    if !mesh.hair_ribbons || !mesh.positions.len().is_multiple_of(2) {
        return None;
    }
    let inverse = eye.inverse();
    if !inverse.is_finite() {
        return None;
    }
    let origin = inverse.w_axis.truncate();
    let direction = inverse.z_axis.truncate();
    let pairs = mesh.positions.as_chunks::<2>().0;
    let mut output = Vec::with_capacity(mesh.positions.len());
    let centre = |[left, right]: &[Vec3; 2]| (*left + *right) * 0.5;
    let mut first = 0;
    let mut faces = mesh.faces.iter().peekable();
    while faces.peek().is_some() {
        let mut end = first;
        while let Some(face) = faces.peek() {
            let &[a, b, c, d] = face.as_slice() else { return None };
            if a as usize != end * 2 {
                break;
            }
            if [b as usize, c as usize, d as usize] != [end * 2 + 2, end * 2 + 3, end * 2 + 1] {
                return None;
            }
            end += 1;
            faces.next();
        }
        if end == first {
            return None;
        }
        let strand = pairs.get(first..=end)?;
        for (step, pair) in strand.iter().enumerate() {
            let point = centre(pair);
            let before = centre(strand.get(step.saturating_sub(1))?);
            let after = centre(strand.get(step + 1).unwrap_or(pair));
            let toward = if orthographic { direction } else { origin - point };
            let tangent = (after - before).normalize_or_zero();
            let side = tangent
                .cross(toward)
                .try_normalize()
                .unwrap_or_else(|| if tangent == Vec3::ZERO { Vec3::ZERO } else { tangent.any_orthonormal_vector() });
            let [a, b] = *pair;
            let half = side * (0.5 * a.distance(b));
            output.extend([point - half, point + half]);
        }
        first = end + 1;
    }
    (first == pairs.len()).then_some(output)
}
