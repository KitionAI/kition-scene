//! Strands (fur, hair, moss, grass): a mesh keeps each as loose edges from its root to its tip, with
//! what every point of it has of its own as the attribute [`STRAND`]. A renderer that knows strands
//! draws them as round fibres; for one that draws faces, [`ribbons`] makes faces of them that are
//! turned to the eye.

use glam::{Vec3, Vec4};

use crate::mesh::Mesh;
use crate::particles::View;
use crate::scene::{Id, Object, ObjectData, Scene};
use crate::vertex_data::VertexAttribute;

/// The attribute of a mesh's points that makes its loose edges strands: how far along its strand a
/// point is (0 at the root to 1 at the tip), the strand's length, a number between 0 and 1 for each
/// strand, and how thick the strand is there: its radius, in the mesh's space.
pub const STRAND: &str = ".strand";

impl Mesh {
    /// What each point has of its strand, when the mesh has strands.
    pub fn strands(&self) -> Option<&[Vec4]> {
        if self.loose_edges.is_empty() {
            return None;
        }
        let kept = self.attributes.iter().find(|attribute| attribute.name == STRAND)?;
        (kept.values.len() == self.positions.len()).then_some(kept.values.as_slice())
    }
}

/// The strands of `mesh` as ribbons turned to the eye of `view` (given in the mesh's space), with the
/// attributes of their points and with at most about `most` faces: every so many strands stand for the
/// ones around them when there are more, and are that much wider. The faces the mesh has besides are
/// left out.
pub fn ribbons(mesh: &Mesh, view: View, most: usize) -> Option<Mesh> {
    let values = mesh.strands()?;
    let step = mesh.loose_edges.len().div_ceil(most.max(1)).max(1);
    let mut out = Mesh { hair_ribbons: true, smooth: true, ..Mesh::default() };
    let kept: Vec<&VertexAttribute> = mesh.attributes.iter().filter(|attribute| attribute.values.len() == mesh.positions.len()).collect();
    out.attributes = kept.iter().map(|attribute| VertexAttribute { name: attribute.name.clone(), values: Vec::new() }).collect();
    // The edges of a strand follow each other, each from where the last one ended.
    let runs = mesh.loose_edges.chunk_by(|[_, end], [start, _]| end == start);
    for run in runs.step_by(step) {
        let Some([root, _]) = run.first() else { continue };
        let path: Vec<usize> = std::iter::once(*root).chain(run.iter().map(|[_, end]| *end)).map(|index| index as usize).collect();
        let place = |index: usize| path.get(index).and_then(|point| mesh.positions.get(*point)).copied();
        let first = u32::try_from(out.positions.len()).ok()?;
        for (index, point) in path.iter().enumerate() {
            let at = place(index)?;
            let along = place(index + 1).unwrap_or(at) - index.checked_sub(1).and_then(place).unwrap_or(at);
            let toward = view.toward(at).unwrap_or(Vec3::Z);
            let side = along.cross(toward).try_normalize().unwrap_or_else(|| along.normalize_or(Vec3::Z).any_orthonormal_vector());
            let half = side * (values.get(*point)?.w * step as f32).max(view.least_half(at));
            out.positions.extend([at - half, at + half]);
            for (to, from) in out.attributes.iter_mut().zip(&kept) {
                to.values.extend([*from.values.get(*point)?; 2]);
            }
        }
        for piece in 0..run.len() as u32 {
            let low = first + 2 * piece;
            out.faces.push(vec![low, low + 2, low + 3, low + 1]);
        }
    }
    Some(out)
}

/// Whether the object's own mesh has strands, which [`laid_out`] draws as ribbons.
pub fn has_strands(object: &Object) -> bool {
    matches!(&object.data, ObjectData::Mesh(mesh) if mesh.strands().is_some())
}

/// `scene` for a picture drawn with faces from `view`: the strands of its visible objects as
/// ribbons, at most about `most` faces of them in all. The object `except` stays as it is: someone
/// works on its own mesh. `None` when it has none.
pub fn laid_out(scene: &Scene, view: View, most: usize, except: Option<Id>) -> Option<Scene> {
    let own = |object: &Object| !object.hidden && except != Some(object.id) && has_strands(object);
    let count = scene.objects.iter().filter(|object| own(object)).count();
    if count == 0 {
        return None;
    }
    let mut out = scene.clone();
    for (object, made) in scene.objects.iter().zip(&mut out.objects).filter(|(object, _)| own(object)) {
        let (Some(mesh), Ok(world)) = (object.evaluated_mesh(scene), scene.world_matrix(object.id)) else { continue };
        let Some(mut shown) = ribbons(&mesh, view.within(world), most / count) else { continue };
        if !mesh.faces.is_empty() {
            let mut faces = mesh;
            faces.loose_edges.clear();
            faces.append(&shown);
            shown = faces;
        }
        made.data = ObjectData::mesh(shown);
        made.modifiers.clear();
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// `count` strands of three points, a metre up from the ground.
    fn strands(count: u16) -> Mesh {
        let mut mesh = Mesh::default();
        let mut values = Vec::new();
        for strand in 0..count {
            let first = mesh.positions.len() as u32;
            for step in 0..3u8 {
                let along = f32::from(step) / 2.0;
                mesh.positions.push(Vec3::new(f32::from(strand), 0.0, along));
                values.push(Vec4::new(along, 1.0, 0.5, 0.01 * (1.0 - 0.5 * along)));
            }
            mesh.loose_edges.extend([[first, first + 1], [first + 1, first + 2]]);
        }
        mesh.attributes.push(VertexAttribute { name: STRAND.into(), values });
        mesh
    }

    #[test]
    fn ribbons_face_the_eye_and_are_as_wide_as_the_strands() {
        let mesh = strands(4);
        let made = ribbons(&mesh, View { eye: Some(Vec3::new(0.0, -5.0, 0.5)), ..View::default() }, 1000).unwrap();
        assert_eq!((made.faces.len(), made.positions.len()), (8, 24));
        made.validate().unwrap();
        assert!((made.positions[0].distance(made.positions[1]) - 0.02).abs() < 1e-6);
        assert!((made.positions[4].distance(made.positions[5]) - 0.01).abs() < 1e-6);
        for face in &made.faces {
            let normal = made.face_normal(face);
            let towards = Vec3::new(0.0, -5.0, 0.5) - made.positions[face[0] as usize];
            assert!(normal.dot(towards.normalize()).abs() > 0.99, "{normal}");
        }
        assert_eq!(made.attributes[0].values[4], Vec4::new(1.0, 1.0, 0.5, 0.005));
    }

    #[test]
    fn fewer_ribbons_are_wider() {
        let made = ribbons(&strands(100), View { orthographic: Some(Vec3::NEG_Y), ..View::default() }, 50).unwrap();
        assert_eq!(made.faces.len(), 50);
        assert!((made.positions[0].distance(made.positions[1]) - 0.08).abs() < 1e-6);
    }

    #[test]
    fn loose_edges_alone_are_no_strands() {
        let mut mesh = strands(1);
        assert!(mesh.strands().is_some());
        mesh.attributes.clear();
        assert!(mesh.strands().is_none() && ribbons(&mesh, View { eye: Some(Vec3::ZERO), ..View::default() }, 10).is_none());
    }
}
