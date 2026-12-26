//! Join ordered profiles without welding coincident points or joining adjacent pieces.
//! Section and piece boundaries are point fields, so a generator and an edited guide
//! can drive the same node. The output keeps the input point indices.

use std::ops::Range;

use glam::Vec3;
use kition_scene_model::Mesh;

use crate::eval::bools;
use crate::field::{self, Context, Field};
use crate::geometry::{Component, Domain, MAX_ELEMENTS, MeshComponent};

pub(crate) fn build(mut source: MeshComponent, smooth: bool, mut field: impl FnMut(&str) -> Result<Field, String>) -> Result<MeshComponent, String> {
    let count = source.mesh.positions.len();
    if count > MAX_ELEMENTS {
        return Err("too many loft vertices".into());
    }
    let component = Component::Mesh(&source);
    let flags = |input: Field| bools(&input, component, Domain::Point);
    let pieces = flags(field("New Piece")?);
    let sections = flags(field("New Section")?);
    let cyclic = flags(field("Cyclic")?);
    let caps = flags(field("Fill Caps")?);
    let flip = flags(field("Flip Faces")?);
    let context = Context { component, domain: Domain::Point };
    let scale = field::evaluate(&field("Scale")?, &context);
    let profiles = field::evaluate(&field("Profile Scale")?, &context);

    let mut mesh = Mesh { positions: std::mem::take(&mut source.mesh.positions), smooth, ..Mesh::default() };
    let mut start = 0;
    for end in (1..count).filter(|&i| pieces.get(i) == Some(&true)).chain(std::iter::once(count)) {
        if start == end {
            continue;
        }
        let closed = cyclic.get(start) == Some(&true);
        let fill = closed && caps.get(start) == Some(&true);
        let first_face = mesh.faces.len();
        let mut previous: Option<Range<usize>> = None;
        let mut from = start;
        for to in (start + 1..end).filter(|&i| sections.get(i) == Some(&true)).chain(std::iter::once(end)) {
            let section = from..to;
            if closed && section.len() == 2 {
                return Err("a cyclic loft section needs three points or one tip".into());
            }
            let factor = profiles.get(from).ok_or("missing profile scale")?.vector();
            resize(mesh.positions.get_mut(section.clone()).ok_or("invalid loft section")?, factor)?;
            if let Some(prior) = previous {
                bridge(&mut mesh.faces, prior, section.clone(), closed)?;
            } else if fill && to != end && section.len() >= 3 {
                mesh.faces.push(section.clone().rev().map(|v| v as u32).collect());
            }
            if to == end && fill && section.len() >= 3 {
                mesh.faces.push(section.clone().map(|v| v as u32).collect());
            }
            previous = Some(section);
            from = to;
        }
        if flip.get(start) == Some(&true) {
            for face in mesh.faces.iter_mut().skip(first_face) {
                face.reverse();
            }
        }
        let factor = scale.get(start).ok_or("missing loft scale")?.vector();
        resize(mesh.positions.get_mut(start..end).ok_or("invalid loft piece")?, factor)?;
        start = end;
    }
    source.attributes.retain(|_, attribute| attribute.domain == Domain::Point);
    Ok(MeshComponent { mesh, attributes: source.attributes, materials: Vec::new() })
}

// Range endpoints never exceed MAX_ELEMENTS. Each section is visited by at
// most two bridges, including when a one-point section forms a triangle fan.
fn bridge(faces: &mut Vec<Vec<u32>>, a: Range<usize>, b: Range<usize>, cyclic: bool) -> Result<(), String> {
    if a.len() != b.len() && a.len() != 1 && b.len() != 1 {
        return Err("loft sections must have equal point counts or meet at a tip".into());
    }
    let width = a.len().max(b.len());
    if width < 2 {
        return Err("two adjacent loft tips do not define a surface".into());
    }
    let edges = if cyclic { width } else { width - 1 };
    if faces.len().saturating_add(edges) > MAX_ELEMENTS {
        return Err("too many loft faces".into());
    }
    let vertex = |section: &Range<usize>, i: usize| (section.start + i % section.len()) as u32;
    for i in 0..edges {
        let (p, q) = (vertex(&a, i), vertex(&a, i + 1));
        let (r, s) = (vertex(&b, i + 1), vertex(&b, i));
        faces.push(if p == q {
            vec![p, r, s]
        } else if r == s {
            vec![p, q, r]
        } else {
            vec![p, q, r, s]
        });
    }
    Ok(())
}

fn resize(points: &mut [Vec3], factor: Vec3) -> Result<(), String> {
    if factor == Vec3::ONE {
        return Ok(());
    }
    let low = points.iter().copied().fold(Vec3::splat(f32::INFINITY), Vec3::min);
    let high = points.iter().copied().fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
    let centre = 0.5 * low + 0.5 * high;
    for point in points {
        *point = centre + (*point - centre) * factor;
        if !point.is_finite() {
            return Err("loft scale produced a non-finite position".into());
        }
    }
    Ok(())
}
