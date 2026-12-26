//! Evaluate local height at the surface under each UV texel. Sample both
//! sides on the same triangle plane, never across a seam into another island.
use super::{Mask, Noise, Vec2, Vec3, noise, perturb};
use kition_scene_model::Mesh;

struct Patch {
    origin: Vec2,
    edges: kition_scene_model::glam::Mat2,
    min: Vec2,
    max: Vec2,
    position: Vec3,
    du: Vec3,
    dv: Vec3,
}

impl Patch {
    fn new(mesh: &Mesh, face: usize, corners: [u32; 3], size: Vec2) -> Option<Self> {
        let indices = mesh.faces.get(face)?;
        let corner = |i: u32| {
            let uv = mesh.corner_uv(face, i as usize);
            let point = *mesh.positions.get(*indices.get(i as usize)? as usize)?;
            Some((Vec2::new(uv.x, 1. - uv.y) * size, point))
        };
        let [Some((a, p)), Some((b, q)), Some((c, r))] = corners.map(corner) else { return None };
        let edges = kition_scene_model::glam::Mat2::from_cols(b - a, c - a);
        if !edges.is_finite() || edges.determinant().abs() < 1e-6 {
            return None;
        }
        let edges = edges.inverse();
        let delta = |v: Vec2| (q - p) * v.x + (r - p) * v.y;
        let du = delta(edges.x_axis);
        let dv = -delta(edges.y_axis);
        let min = a.min(b).min(c).max(Vec2::ZERO);
        let max = a.max(b).max(c).min(size);
        if !du.is_finite() || !dv.is_finite() || !min.cmplt(max).all() {
            return None;
        }
        Some(Self { origin: a, edges, min, max, position: p, du, dv })
    }
}

pub(super) fn apply(mesh: &Mesh, rgba: &mut [u8], [width, height]: [usize; 2], pattern: &Noise, z: f32, distance: f32, mask: Option<&Mask>) -> bool {
    // Bound triangulation before allocating the per-corner and patch tables.
    if !mesh.has_uvs()
        || !mesh.uvs_aligned()
        || mesh.faces.len() > 250_000
        || mesh.faces.iter().any(|f| f.len() > 1024)
        || mesh.faces.iter().map(|f| f.len().saturating_sub(2)).sum::<usize>() > 250_000
    {
        return false;
    }
    let size = Vec2::new(width as f32, height as f32);
    let frequency = pattern.frequency.extend(z);
    let mut patches = Vec::new();
    // Bound work before modifying any texels, including many overlapping UVs.
    let mut remaining = width * height * 16;
    for (corners, face) in mesh.corner_triangles() {
        let Some(patch) = Patch::new(mesh, face as usize, corners, size) else { continue };
        let span = patch.max.ceil() - patch.min.floor();
        let area = span.x as usize * span.y as usize;
        if area > remaining {
            return false;
        }
        remaining -= area;
        patches.push(patch);
    }
    let mut covered = vec![false; width * height];
    let mut changed = false;
    for patch in patches {
        let Some(t) = patch.du.try_normalize() else { continue };
        let v = patch.dv - t * t.dot(patch.dv);
        let (u_len, v_len) = (patch.du.length(), v.length());
        if u_len < 1e-8 || v_len < 1e-8 {
            continue;
        }
        let delta_u = patch.du * frequency;
        let delta_v = v * frequency;
        let bandwidth = delta_u.length().max(delta_v.length());
        let mut gain = 1.;
        let mut sum = 0.;
        let mut scale = 1.;
        let mut bands = Vec::new();
        for level in 0..=pattern.detail.ceil() as usize {
            let amplitude = gain * (pattern.detail + 1. - level as f32).min(1.);
            if bandwidth * scale <= 0.5 && amplitude > 0. {
                bands.push((scale, amplitude * super::footprint(bandwidth * scale)));
            }
            sum += amplitude;
            gain *= pattern.roughness;
            scale *= pattern.lacunarity;
        }
        if bands.is_empty() {
            continue;
        }
        let height_at = |at: Vec3| {
            bands
                .iter()
                .map(|&(scale, gain)| {
                    let mut p = (at * scale).clamp(Vec3::splat(-1e9), Vec3::splat(1e9));
                    if pattern.distortion != 0. {
                        let warp = Vec3::new(noise(p + Vec3::Z), noise(p + 2. * Vec3::Z), noise(p + 3. * Vec3::Z));
                        p += (warp * 2. - Vec3::ONE) * pattern.distortion;
                    }
                    gain * noise(p)
                })
                .sum::<f32>()
        };
        let strength = distance * 0.5 * pattern.weight / sum;
        for y in patch.min.y as usize..patch.max.y.ceil() as usize {
            for x in patch.min.x as usize..patch.max.x.ceil() as usize {
                let slot = y * width + x;
                let Some(seen) = covered.get_mut(slot) else { continue };
                if *seen {
                    continue;
                }
                let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - patch.origin;
                let weights = patch.edges * delta;
                if weights.min_element() < -1e-6 || weights.x + weights.y > 1.000001 {
                    continue;
                }
                let at = (patch.position + patch.du * delta.x - patch.dv * delta.y) * frequency;
                if !at.is_finite() {
                    continue;
                }
                *seen = true;
                let slope = Vec2::new(
                    (height_at(at + delta_u) - height_at(at - delta_u)) / u_len,
                    (height_at(at + delta_v) - height_at(at - delta_v)) / v_len,
                ) * strength;
                if let Some(pixel) = rgba.as_chunks_mut::<4>().0.get_mut(slot) {
                    perturb(pixel, [x, y], [width, height], mask, slope);
                    changed = true;
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_bump_follows_the_surface_across_rotated_uvs() {
        let surface = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Z, Vec3::Z],
            faces: vec![vec![0, 1, 2, 3]],
            uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]],
            ..Mesh::default()
        };
        let pattern = Noise { frequency: Vec2::ZERO, detail: 1., roughness: 0.5, lacunarity: 2., weight: 1., distortion: 0. };
        let mut turned = surface.clone();
        for uv in turned.uvs.iter_mut().flatten() {
            *uv = Vec2::new(uv.y, 1. - uv.x);
        }
        let base = [128, 128, 255, 171];
        let mut x = base.repeat(32 * 32);
        let mut y = x.clone();
        assert!(apply(&surface, &mut y, [32, 32], &pattern, 5., 0.2, None));
        assert!(apply(&turned, &mut x, [32, 32], &pattern, 5., 0.2, None));
        let mut slopes = 0;
        for (i, &[r, g, b, a]) in x.as_chunks::<4>().0.iter().enumerate() {
            let j = (31 - i % 32) * 32 + i / 32;
            let &[u, v, w, alpha] = y.as_chunks::<4>().0.get(j).unwrap();
            assert_eq!([a, alpha], [171, 171]);
            assert!(g.abs_diff(128) <= 1 && u.abs_diff(128) <= 1);
            assert!(r.abs_diff(v) <= 1 && b.abs_diff(w) <= 1, "texel {i}");
            slopes += usize::from(r.abs_diff(128) > 4);
        }
        assert!(slopes > 512);
        let mask = Mask { width: 2, height: 1, values: vec![255, 0] };
        let mut part = base.repeat(32 * 32);
        assert!(apply(&turned, &mut part, [32, 32], &pattern, 5., 0.2, Some(&mask)));
        for (i, (p, q)) in part.as_chunks::<4>().0.iter().zip(x.as_chunks::<4>().0).enumerate() {
            assert_eq!(p, if i % 32 < 16 { &base } else { q });
        }
        turned.uvs.iter_mut().flatten().for_each(|uv| *uv = Vec2::ZERO);
        let saved = part.clone();
        assert!(!apply(&turned, &mut part, [32, 32], &pattern, 5., 0.2, None));
        assert_eq!(saved, part);
    }
}
