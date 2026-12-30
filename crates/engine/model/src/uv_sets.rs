//! More texture coordinates than a mesh's own: by name, one per face corner, as a model keeps
//! them that lays one image out over its whole skin and another flat over a sleeve. A material's
//! Attribute node reads them. Each set carries a mark of the faces it was made for, so none is
//! left on a face it does not belong to after an edit; joining, copying, turning over and the
//! modifiers bring them along.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::corner_normals::mark;
use crate::{Mesh, SceneError};

/// The most sets a mesh takes.
pub const MAX_UV_SETS: usize = 64;

/// One named set of texture coordinates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UvSet {
    pub name: String,
    /// A mark of the faces they are for.
    faces: u64,
    /// For every corner in face order.
    corners: Vec<Vec2>,
}

impl UvSet {
    /// The set of a mesh with these `faces`, whose corners have `corners` in face order.
    pub fn new(name: impl Into<String>, faces: &[Vec<u32>], corners: Vec<Vec2>) -> Result<Self, SceneError> {
        if corners.len() != faces.iter().map(Vec::len).sum::<usize>() {
            return Err(SceneError::InvalidFile("a set of texture coordinates does not match the faces".into()));
        }
        if corners.iter().any(|uv| !uv.is_finite()) {
            return Err(SceneError::InvalidFile("a texture coordinate is not a finite number".into()));
        }
        Ok(Self { name: name.into(), faces: mark(faces), corners })
    }

    /// Every corner's coordinates, in face order.
    pub fn corners(&self) -> &[Vec2] {
        &self.corners
    }

    /// The coordinates of each face of `mesh`, whose set it is.
    fn by_face(&self, mesh: &Mesh) -> Vec<Vec<Vec2>> {
        let mut left = self.corners.iter().copied();
        mesh.faces.iter().map(|face| left.by_ref().take(face.len()).collect()).collect()
    }
}

impl Mesh {
    /// The sets that fit the faces.
    pub fn fitting_uv_sets(&self) -> Vec<&UvSet> {
        if self.uv_sets.is_empty() {
            return Vec::new();
        }
        let faces = mark(&self.faces);
        self.uv_sets.iter().filter(|set| set.faces == faces).collect()
    }

    /// The sets that fit the faces, with each face's coordinates.
    pub(crate) fn uv_sets_by_face(&self) -> Vec<(String, Vec<Vec<Vec2>>)> {
        self.fitting_uv_sets().into_iter().map(|set| (set.name.clone(), set.by_face(self))).collect()
    }

    /// Keeps `sets` (each face's coordinates) in place of the mesh's own; those that do not match
    /// the faces are left out.
    pub(crate) fn set_uv_sets(&mut self, sets: Vec<(String, Vec<Vec<Vec2>>)>) {
        self.uv_sets = sets.into_iter().filter_map(|(name, faces)| UvSet::new(name, &self.faces, faces.concat()).ok()).collect();
    }

    /// The sets of this mesh with `other`'s faces after its own: joined by name, zero where a side
    /// has none.
    pub(crate) fn joined_uv_sets(&self, other: &Mesh) -> Vec<(String, Vec<Vec<Vec2>>)> {
        if self.uv_sets.is_empty() && other.uv_sets.is_empty() {
            return Vec::new();
        }
        let nothing = |mesh: &Mesh| mesh.faces.iter().map(|face| vec![Vec2::ZERO; face.len()]).collect::<Vec<_>>();
        let (mut sets, mut theirs) = (self.uv_sets_by_face(), other.uv_sets_by_face());
        for (name, faces) in &mut sets {
            let found = theirs.iter().position(|(other, _)| other == name);
            faces.extend(found.map_or_else(|| nothing(other), |at| theirs.swap_remove(at).1));
        }
        sets.extend(theirs.into_iter().map(|(name, faces)| (name, [nothing(self), faces].concat())));
        sets
    }

    /// The set named `name`, for the corners of each face, when the mesh has one that fits it.
    pub fn uv_set(&self, name: &str) -> Option<Vec<Vec<Vec2>>> {
        let set = self.uv_sets.iter().find(|set| set.name == name)?;
        (set.faces == mark(&self.faces)).then(|| set.by_face(self))
    }

    /// Checks the sets of a mesh read from a file.
    pub(crate) fn check_uv_sets(&self) -> Result<(), SceneError> {
        if self.uv_sets.is_empty() {
            return Ok(());
        }
        let (faces, corners) = (mark(&self.faces), self.faces.iter().map(Vec::len).sum::<usize>());
        let mut names = std::collections::BTreeSet::new();
        for set in &self.uv_sets {
            if set.name.is_empty() || !names.insert(set.name.as_str()) {
                return Err(SceneError::InvalidFile(format!("the name `{}` of a set of texture coordinates is empty or repeated", set.name)));
            }
            if (set.faces == faces && set.corners.len() != corners) || set.corners.iter().any(|uv| !uv.is_finite()) {
                return Err(SceneError::InvalidFile(format!("the texture coordinates `{}` do not match the faces", set.name)));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3};

    use super::*;
    use crate::{Modifier, ModifierKind, ObjectData, Primitive, Scene};

    /// Two quads side by side, with coordinates of their own and a set that counts their corners.
    fn strip() -> Mesh {
        let positions = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.], [2., 0., 0.], [2., 1., 0.]].map(Vec3::from_array).to_vec();
        let mut mesh = Mesh { positions, faces: vec![vec![0, 1, 2, 3], vec![1, 4, 5, 2]], ..Mesh::default() };
        mesh.uvs = vec![vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]; 2];
        let counted = (0..8).map(|corner| Vec2::new(corner as f32, 0.5)).collect();
        mesh.uv_sets.push(UvSet::new("flat", &mesh.faces, counted).unwrap());
        mesh
    }

    fn row(mesh: &Mesh, face: usize) -> Vec<f32> {
        mesh.uv_set("flat").unwrap()[face].iter().map(|uv| uv.x).collect()
    }

    #[test]
    fn copies_joins_and_turning_over_bring_a_set_and_an_edit_of_the_faces_lets_it_go() {
        let mesh = strip();
        assert_eq!(row(&mesh, 1), [4., 5., 6., 7.]);
        assert_eq!(row(&mesh.part(&[1, 2, 4, 5].into(), &[1]).unwrap(), 0), [4., 5., 6., 7.]);
        let mut joined = Mesh { uvs: Vec::new(), uv_sets: Vec::new(), ..strip() };
        joined.append(&mesh);
        assert_eq!((row(&joined, 1), row(&joined, 3)), (vec![0.; 4], vec![4., 5., 6., 7.]), "a side without has zeros");
        let mut turned = strip();
        turned.transform(Mat4::from_scale(Vec3::new(-1., 1., 1.)));
        assert_eq!(row(&turned, 0), [3., 2., 1., 0.]);
        let mut cut = strip();
        cut.faces.pop();
        assert!(cut.uv_set("flat").is_none());
    }

    #[test]
    fn modifiers_lay_a_set_out_as_they_do_the_mesh_s_own_coordinates() {
        let mut scene = Scene::default();
        let id = scene.add_object("Strip", ObjectData::mesh(strip()));
        let object = scene.object(id).unwrap();
        let thick = ModifierKind::Solidify { thickness: 0.1, offset: -1.0, rim: true, outer: true, inner: true };
        let mesh = Modifier::new(thick).apply(&strip(), object, &scene);
        assert_eq!((row(&mesh, 0), row(&mesh, 3)), (vec![0., 1., 2., 3.], vec![7., 6., 5., 4.]), "the inside is wound the other way");
        let fine = Modifier::new(ModifierKind::Subdivision { levels: 1 }).apply(&strip(), object, &scene);
        let own = Mesh { uvs: strip().uv_set("flat").unwrap(), uv_sets: Vec::new(), ..strip() };
        assert_eq!(fine.uv_set("flat").unwrap(), Modifier::new(ModifierKind::Subdivision { levels: 1 }).apply(&own, object, &scene).uvs);
    }

    #[test]
    fn a_set_that_does_not_match_or_has_no_name_is_refused() {
        let mesh = strip();
        assert!(UvSet::new("short", &mesh.faces, vec![Vec2::ZERO; 7]).is_err());
        assert!(UvSet::new("nan", &mesh.faces, vec![Vec2::NAN; 8]).is_err());
        assert!(mesh.validate().is_ok());
        let twice = Mesh { uv_sets: [mesh.uv_sets.clone(), mesh.uv_sets.clone()].concat(), ..strip() };
        assert!(twice.validate().is_err());
        let cube = Primitive::Cube { size: 1.0 }.build().unwrap();
        assert!(cube.uv_set("flat").is_none());
    }
}
