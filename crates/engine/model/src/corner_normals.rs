//! Normals a mesh's corners have of their own: what a modeller set by hand, brought along from a
//! denser model, or gets from edges marked sharp. Each is kept in the frame of its face at that
//! corner, so it turns with the face when the mesh is posed or a vertex moves; and with a mark of
//! the faces it was made for, so none is left on a face it does not belong to after an edit.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{Mesh, SceneError};

/// The corner normals of one mesh.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CornerNormals {
    /// A mark of the faces they are for.
    faces: u64,
    /// For every corner in face order: along the edge to the next corner, across it in the face,
    /// and along the face's normal.
    turned: Vec<Vec3>,
}

/// A mark of the faces (FNV-1a), the same everywhere and always, and a whole number that every
/// reader of JSON takes as it is.
pub(crate) fn mark(faces: &[Vec<u32>]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |word: u32| {
        for byte in word.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for face in faces {
        add(u32::try_from(face.len()).unwrap_or(u32::MAX));
        face.iter().for_each(|vertex| add(*vertex));
    }
    (hash ^ (hash >> 53)) & ((1 << 53) - 1)
}

impl CornerNormals {
    /// Every corner's normal in its face's frame, for a file.
    pub fn turned(&self) -> &[Vec3] {
        &self.turned
    }

    /// The normals a file keeps for a mesh of these `faces`.
    pub fn kept(faces: &[Vec<u32>], turned: Vec<Vec3>) -> Result<Self, SceneError> {
        if turned.len() != faces.iter().map(Vec::len).sum::<usize>() {
            return Err(SceneError::InvalidFile("the corner normals do not match the faces".into()));
        }
        if turned.iter().any(|normal| !normal.is_finite()) {
            return Err(SceneError::InvalidFile("a corner normal is not a finite number".into()));
        }
        Ok(Self { faces: mark(faces), turned })
    }
}

impl Mesh {
    /// The directions a corner normal is kept along.
    fn corner_frame(&self, face: &[u32], corner: usize, normal: Vec3) -> [Vec3; 3] {
        let at = |corner: usize| face.get(corner % face.len().max(1)).and_then(|vertex| self.positions.get(*vertex as usize)).copied();
        let edge = at(corner + 1).unwrap_or_default() - at(corner).unwrap_or_default();
        let along = (edge - normal * edge.dot(normal)).normalize_or_zero();
        let along = if along == Vec3::ZERO && normal != Vec3::ZERO { normal.any_orthonormal_vector() } else { along };
        [along, normal.cross(along), normal]
    }

    /// Whether the corners have normals of their own: ones that fit the faces, on a smooth mesh.
    pub fn has_own_normals(&self) -> bool {
        self.smooth && self.own_normals.as_ref().is_some_and(|own| own.faces == mark(&self.faces))
    }

    /// Gives every corner the normal in `normals`, parallel to the faces, on a smooth mesh.
    pub fn set_own_normals(&mut self, normals: &[Vec<Vec3>]) {
        let mut turned = Vec::with_capacity(self.faces.iter().map(Vec::len).sum());
        for (index, face) in self.faces.iter().enumerate() {
            let flat = self.face_normal(face);
            let own = normals.get(index);
            for corner in 0..face.len() {
                let normal = own.and_then(|own| own.get(corner)).copied().filter(|normal| normal.is_finite()).unwrap_or(flat);
                turned.push(Vec3::from_array(self.corner_frame(face, corner, flat).map(|axis| axis.dot(normal))));
            }
        }
        self.own_normals = Some(CornerNormals { faces: mark(&self.faces), turned });
        self.smooth = true;
    }

    /// The corners' own normals, parallel to the faces, when they have any.
    pub(crate) fn own_corner_normals(&self) -> Option<Vec<Vec<Vec3>>> {
        let own = self.own_normals.as_ref().filter(|_| self.has_own_normals())?;
        let mut left = own.turned.iter();
        let normals = self.faces.iter().map(|face| {
            let flat = self.face_normal(face);
            let corners = (0..face.len()).map(|corner| {
                let turned = left.next().copied().unwrap_or(Vec3::Z);
                let [x, y, z] = self.corner_frame(face, corner, flat);
                (x * turned.x + y * turned.y + z * turned.z).normalize_or(flat)
            });
            corners.collect()
        });
        Some(normals.collect())
    }

    /// Whether corners of one vertex may have different normals: their own, or by angle.
    pub fn splits_normals(&self) -> bool {
        self.smooth && (self.smooth_angle.is_some() || self.has_own_normals())
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Quat};

    use super::*;

    /// Two quads that meet at a ridge.
    fn roof() -> Mesh {
        let positions = [[0., 0., 0.], [1., 0., 0.], [1., 1., 1.], [0., 1., 1.], [1., 2., 0.], [0., 2., 0.]].map(Vec3::from_array).to_vec();
        Mesh { positions, faces: vec![vec![0, 1, 2, 3], vec![3, 2, 4, 5]], smooth: true, ..Mesh::default() }
    }

    fn leaning() -> (Mesh, Vec<Vec<Vec3>>) {
        let mut mesh = roof();
        let normals: Vec<Vec<Vec3>> =
            mesh.faces.iter().map(|face| (0..face.len()).map(|corner| Vec3::new(0.2 * corner as f32, -0.3, 1.0).normalize()).collect()).collect();
        mesh.set_own_normals(&normals);
        (mesh, normals)
    }

    fn alike(a: &[Vec<Vec3>], b: &[Vec<Vec3>]) -> bool {
        a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| a.distance(*b) < 1e-5)
    }

    #[test]
    fn corners_keep_the_normals_they_are_given() {
        let (mesh, normals) = leaning();
        assert!(mesh.has_own_normals() && mesh.splits_normals());
        assert!(alike(&mesh.corner_normals(), &normals));
    }

    #[test]
    fn they_turn_with_the_mesh_and_mirror_with_it() {
        let (mut mesh, normals) = leaning();
        let turn = Mat4::from_rotation_translation(Quat::from_rotation_y(0.7), Vec3::splat(3.0));
        mesh.positions.iter_mut().for_each(|point| *point = turn.transform_point3(*point));
        let turned: Vec<Vec<Vec3>> = normals.iter().map(|face| face.iter().map(|normal| turn.transform_vector3(*normal)).collect()).collect();
        assert!(alike(&mesh.corner_normals(), &turned), "a pose that only moves the vertices");
        let (mut mesh, normals) = leaning();
        mesh.transform(Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)));
        let mirrored: Vec<Vec<Vec3>> =
            normals.iter().map(|face| face.iter().rev().map(|normal| Vec3::new(-normal.x, normal.y, normal.z)).collect()).collect();
        assert!(alike(&mesh.corner_normals(), &mirrored), "a mirror");
        let (mut mesh, normals) = leaning();
        mesh.flip_all();
        let flipped: Vec<Vec<Vec3>> = normals.iter().map(|face| face.iter().rev().map(|normal| -*normal).collect()).collect();
        assert!(alike(&mesh.corner_normals(), &flipped), "turned inside out");
    }

    #[test]
    fn an_edit_of_the_faces_or_flat_shading_leaves_them() {
        let (mut mesh, _) = leaning();
        mesh.faces.pop();
        assert!(!mesh.has_own_normals());
        assert!(alike(&mesh.corner_normals(), &[vec![mesh.face_normal(&mesh.faces[0]); 4]]));
        let (mut mesh, _) = leaning();
        mesh.smooth = false;
        assert_eq!(mesh.corner_normals()[1], vec![mesh.face_normal(&mesh.faces[1]); 4]);
    }

    #[test]
    fn a_part_and_a_join_bring_them() {
        let (mesh, normals) = leaning();
        let part = mesh.part(&[2, 3, 4, 5].into(), &[1]).unwrap();
        assert!(alike(&part.corner_normals(), &normals[1..]));
        let mut joined = roof();
        let before = joined.corner_normals();
        joined.append(&mesh);
        assert!(alike(&joined.corner_normals(), &[before, normals].concat()));
    }

    #[test]
    fn a_file_with_too_few_is_refused() {
        let (mesh, _) = leaning();
        let turned = mesh.own_normals.as_ref().unwrap().turned().to_vec();
        assert_eq!(CornerNormals::kept(&mesh.faces, turned.clone()).unwrap(), mesh.own_normals.clone().unwrap());
        assert!(CornerNormals::kept(&mesh.faces, turned[1..].to_vec()).is_err());
        assert!(CornerNormals::kept(&mesh.faces, vec![Vec3::NAN; turned.len()]).is_err());
    }
}
