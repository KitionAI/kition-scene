//! Add UV and object-space heights to a packed tangent normal.
use super::{Image, Images, Mask, View, constant, encode, mask_input, pixels, socket, source, unit};
mod object;
use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::modifiers_reshape::noise;

struct Noise {
    frequency: Vec2,
    detail: f32,
    roughness: f32,
    lacunarity: f32,
    weight: f32,
    distortion: f32,
}

fn vector(node: View<'_>, name: &str) -> Option<Vec3> {
    let input = socket(node, name).filter(|s| s.pointer("link") == 0)?;
    vector_value(&input.follow("default_value")?.floats("value")?)
}

fn vector_value(values: &[f32]) -> Option<Vec3> {
    // The file can pad a three-component socket to a four-float boundary.
    let [x, y, z, ..] = *values else { return None };
    let value = Vec3::new(x, y, z);
    value.is_finite().then_some(value)
}

enum Field {
    Uv(Noise),
    Object(Noise, f32),
}

fn field(input: View<'_>, weight: f32) -> Option<Field> {
    let node = source(input)?;
    if node.text("idname")? != "ShaderNodeTexNoise" || weight == 0. {
        return None;
    }
    let mut coord = socket(node, "Vector")?;
    let mut frequency = Vec3::splat(constant(node, "Scale")?);
    let mapping = source(coord)?;
    if mapping.text("idname")? == "ShaderNodeMapping" {
        if vector(mapping, "Rotation")? != Vec3::ZERO || vector(mapping, "Location")? != Vec3::ZERO {
            return None;
        }
        frequency *= vector(mapping, "Scale")?;
        coord = socket(mapping, "Vector")?;
    }
    let coordinates = source(coord)?;
    if coordinates.text("idname")? != "ShaderNodeTexCoord"
        || frequency == Vec3::ZERO
        || !frequency.is_finite()
        || frequency.abs().max_element() > 65536.
    {
        return None;
    }
    let pattern = Noise {
        frequency: frequency.truncate(),
        detail: constant(node, "Detail")?.clamp(0., 15.),
        roughness: constant(node, "Roughness")?.clamp(0., 1.),
        lacunarity: constant(node, "Lacunarity").unwrap_or(2.).clamp(1., 8.),
        weight,
        distortion: constant(node, "Distortion").unwrap_or(0.).clamp(-1000., 1000.),
    };
    match coord.follow("link")?.follow("fromsock")?.text("identifier")?.as_str() {
        "UV" if pattern.frequency != Vec2::ZERO => Some(Field::Uv(pattern)),
        "Object" if coordinates.pointer("id") == 0 => Some(Field::Object(pattern, frequency.z)),
        _ => None,
    }
}

fn fields(input: View<'_>) -> Option<Vec<Field>> {
    if let Some(field) = field(input, 1.) {
        return Some(vec![field]);
    }
    let mix = source(input)?;
    if mix.text("idname")? != "ShaderNodeMix" || input.follow("link")?.follow("fromsock")?.text("identifier")? != "Result_Float" {
        return None;
    }
    let factor = constant(mix, "Factor_Float")?.clamp(0., 1.);
    let fields: Vec<_> = [field(socket(mix, "A_Float")?, 1. - factor), field(socket(mix, "B_Float")?, factor)].into_iter().flatten().collect();
    (!fields.is_empty()).then_some(fields)
}

pub(in crate::surface) fn bake(input: View<'_>, images: &mut Images, base: &str, mesh: Option<&kition_scene_model::Mesh>) -> Option<Image> {
    let bump = source(input)?;
    if bump.text("idname")? != "ShaderNodeBump" {
        return None;
    }
    let fields = fields(socket(bump, "Height")?)?;
    let mut distance = constant(bump, "Distance")?;
    if bump.int("custom1").unwrap_or(0) & 1 != 0 {
        distance = -distance;
    }
    let mask = if let Some(strength) = constant(bump, "Strength") {
        distance *= strength.clamp(0., 1.);
        None
    } else {
        let subtract = source(socket(bump, "Strength")?)?;
        if subtract.text("idname")? != "ShaderNodeMath" || subtract.int("custom1")? != 1 || constant(subtract, "Value")? != 1. {
            return None;
        }
        Some(mask_input(socket(subtract, "Value_001")?, images)?)
    };
    if distance == 0. || distance.abs() > 1e6 || mask.as_ref().is_some_and(|m| m.values.iter().all(|v| *v == 255)) {
        return None;
    }
    let packed = images.values.iter().find(|item| item.hash == base)?;
    let (width, height, rgba) = pixels::decode_rgba8(packed)?;
    if !(2..=4096).contains(&width) || !(2..=4096).contains(&height) {
        return None;
    }
    let (width, height, rgba) = bake_pixels(rgba, [width, height], fields, distance, mask.as_ref(), mesh, 2048)?;
    encode(format!("{} bump", packed.name), width, height, &rgba)
}

fn bake_pixels(
    mut rgba: Vec<u8>,
    [width, height]: [usize; 2],
    fields: Vec<Field>,
    distance: f32,
    mask: Option<&Mask>,
    mesh: Option<&kition_scene_model::Mesh>,
    limit: usize,
) -> Option<(usize, usize, Vec<u8>)> {
    let mut uv = Vec::new();
    let mut changed = false;
    for field in fields {
        match field {
            Field::Uv(pattern) => uv.push(pattern),
            Field::Object(pattern, z) => {
                if let Some(mesh) = mesh {
                    changed |= object::apply(mesh, &mut rgba, [width, height], &pattern, z, distance, mask);
                }
            }
        }
    }
    if !apply(&mut rgba, [width, height], &uv, distance, mask) && !changed {
        return None;
    }
    // Evaluate slopes and masks at their source resolution. Filtering
    // the resulting vectors keeps detail that the smaller grid would
    // otherwise reject as above its sampling limit.
    if width > limit && height > limit && width.is_multiple_of(2) && height.is_multiple_of(2) {
        return Some((width / 2, height / 2, half_size(&rgba, width)));
    }
    Some((width, height, rgba))
}

fn half_size(rgba: &[u8], width: usize) -> Vec<u8> {
    let mut result = Vec::with_capacity(rgba.len() / 4);
    for rows in rgba.chunks_exact(width * 8) {
        let (top, bottom) = rows.split_at(width * 4);
        for (a, b) in top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0) {
            let (l, r) = a.split_at(4);
            let (s, t) = b.split_at(4);
            for (((p, q), u), v) in l.iter().zip(r).zip(s).zip(t) {
                result.push(((u16::from(*p) + u16::from(*q) + u16::from(*u) + u16::from(*v) + 2) / 4) as u8);
            }
        }
    }
    result
}

// Stop adding octaves once their wavelength is shorter than two texels.
fn octaves(fields: &[Noise], size: Vec2) -> Vec<(Vec2, f32, f32)> {
    let mut result = Vec::new();
    for field in fields {
        let mut frequency = field.frequency;
        let mut gain = 1.;
        let mut sum = 0.;
        let start = result.len();
        for level in 0..=field.detail.ceil() as usize {
            // Omitted high frequencies still contribute their mean. Renormalising
            // only the visible bands would amplify slopes as resolution decreases.
            let factor = gain * (field.detail + 1. - level as f32).min(1.);
            if (frequency.abs() / size).max_element() <= 0.5 && factor > 0. {
                result.push((frequency, factor, field.distortion));
            }
            sum += factor;
            frequency *= field.lacunarity;
            gain *= field.roughness;
        }
        for (_, gain, _) in result.iter_mut().skip(start) {
            *gain *= field.weight / sum;
        }
    }
    result
}

// A half-texel Gaussian footprint rolls off high frequencies before the
// finite difference amplifies them. Keep the original packed normals sharp.
fn footprint(cycles_per_texel: f32) -> f32 {
    (-0.5 * (std::f32::consts::PI * cycles_per_texel).powi(2)).exp()
}

fn apply(pixels: &mut [u8], [width, height]: [usize; 2], fields: &[Noise], distance: f32, mask: Option<&Mask>) -> bool {
    let size = Vec2::new(width as f32, height as f32);
    let mut bands = octaves(fields, size);
    for (frequency, amplitude, _) in &mut bands {
        *amplitude *= footprint((*frequency / size).length());
    }
    if bands.is_empty() {
        return false;
    }
    // Keep three adjacent scanlines. The extra sample at each end lets the
    // central difference use the same footprint even at the image border.
    let fill = |row: &mut [f32], y: f32| {
        for (i, h) in row.iter_mut().enumerate() {
            let uv = Vec2::new(i as f32 - 0.5, height as f32 - y - 0.5) / size;
            *h = bands
                .iter()
                .map(|&(frequency, gain, distortion)| {
                    let mut p = (uv * frequency).extend(0.);
                    if distortion != 0. {
                        let warp = Vec3::new(noise(p + Vec3::Z), noise(p + 2. * Vec3::Z), 0.5);
                        p += (warp * 2. - Vec3::ONE) * distortion;
                    }
                    noise(p) * gain
                })
                .sum();
        }
    };
    let [mut prev, mut row, mut next] = std::array::from_fn(|_| vec![0.; width + 2]);
    fill(&mut prev, -1.);
    fill(&mut row, 0.);
    for (y, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
        fill(&mut next, y as f32 + 1.);
        let samples = row.windows(3).zip(prev.iter().zip(&next).skip(1));
        for (x, (pixel, (neighbours, (up, down)))) in line.as_chunks_mut::<4>().0.iter_mut().zip(samples).enumerate() {
            let &[left, _, right] = neighbours else { continue };
            let slope = Vec2::new(right - left, up - down) * size * (distance * 0.5);
            perturb(pixel, [x, y], [width, height], mask, slope);
        }
        std::mem::swap(&mut prev, &mut row);
        std::mem::swap(&mut row, &mut next);
    }
    true
}
fn perturb(pixel: &mut [u8; 4], [x, y]: [usize; 2], [width, height]: [usize; 2], mask: Option<&Mask>, mut slope: Vec2) {
    if let Some(mask) = mask {
        let i = (y * mask.height / height) * mask.width + x * mask.width / width;
        let Some(&level) = mask.values.get(i) else { return };
        if level == 255 {
            return;
        }
        slope *= 1. - f32::from(level) / 255.;
    }
    let [r, g, b, alpha] = *pixel;
    let normal = Vec3::new(f32::from(r), f32::from(g), f32::from(b)) / 127.5 - Vec3::ONE;
    let bent = (normal - slope.extend(0.) * normal.z).normalize_or_zero();
    let [r, g, b] = (bent * 0.5 + Vec3::splat(0.5)).to_array().map(unit);
    *pixel = [r, g, b, alpha];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_bump_reads_padded_scale_and_skips_subtexel_fields() {
        assert_eq!(vector_value(&[2., 3., 1., 0.]), Some(Vec3::new(2., 3., 1.)));
        assert_eq!(vector_value(&[2., 3., 1.]), Some(Vec3::new(2., 3., 1.)));
        assert!(vector_value(&[2., 3.]).is_none());
        assert!(vector_value(&[2., f32::NAN, 1.]).is_none());
        let field = Noise { frequency: Vec2::splat(10.), detail: 0., roughness: 0.5, lacunarity: 2., weight: 1., distortion: 0. };
        let mut pixels = [128, 128, 255, 255].repeat(4);
        let original = pixels.clone();
        assert!(!apply(&mut pixels, [2, 2], &[field], 1., None));
        assert_eq!(pixels, original);
    }

    #[test]
    fn noise_bump_keeps_unresolved_octaves_in_the_normalization() {
        let field = Noise { frequency: Vec2::splat(6.), detail: 2., roughness: 0.5, lacunarity: 2., weight: 0.7, distortion: 0. };
        let bands = octaves(&[field], Vec2::splat(16.));
        assert_eq!(bands.len(), 1);
        assert!(bands.first().is_some_and(|(_, gain, _)| (*gain - 0.4).abs() < 1e-6));
    }

    #[test]
    fn noise_bump_averages_each_footprint_before_generating_detail() {
        let pixels: Vec<u8> = (0..8).flat_map(|n| [4 * n, 127, 255, 71]).collect();
        assert_eq!(half_size(&pixels, 4), [10, 127, 255, 71, 18, 127, 255, 71]);
    }

    #[test]
    fn noise_bump_preserves_masked_normals_and_varies_along_the_mapped_axis() {
        let base = [128, 128, 255, 57];
        let mut pixels = base.repeat(32 * 8);
        let mask = Mask { width: 2, height: 1, values: vec![255, 0] };
        let noise = [Noise { frequency: Vec2::new(6., 0.), detail: 1., roughness: 0.5, lacunarity: 2., weight: 1., distortion: 0. }];
        apply(&mut pixels, [32, 8], &noise, 0.3, Some(&mask));
        let mut slopes = Vec::new();
        for (i, &[red, green, blue, alpha]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if i % 32 < 16 {
                assert_eq!([red, green, blue, alpha], base);
            } else {
                assert!(green.abs_diff(128) <= 1 && blue > 127 && alpha == 57);
                slopes.push(red);
            }
        }
        assert!(slopes.iter().any(|&v| v < 110) && slopes.iter().any(|&v| v > 146));
    }

    #[test]
    fn bump_sampling_preserves_fine_height_and_masks_before_reduction() {
        let normal = [128, 128, 255, 73];
        let pixels = normal.repeat(64 * 64);
        let mask = Mask { width: 2, height: 1, values: vec![255, 0] };
        let field = Noise { frequency: Vec2::new(21., 2.), detail: 0., roughness: 0.5, lacunarity: 2., weight: 1., distortion: 0. };
        let (w, h, baked) = bake_pixels(pixels, [64, 64], vec![Field::Uv(field)], 0.08, Some(&mask), None, 32).expect("source height discarded");
        assert_eq!((w, h), (32, 32));
        let mut active = 0;
        for (i, texel) in baked.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(texel[3], 73);
            if i % w < w / 2 {
                assert_eq!(*texel, normal);
            } else if texel[0].abs_diff(128) > 1 {
                active += 1;
            }
        }
        assert!(active > 128, "only {active} texels varied");
    }
}
