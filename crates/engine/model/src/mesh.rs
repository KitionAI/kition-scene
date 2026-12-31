//! Polygon meshes: positions, n-gon faces (counter-clockwise seen from outside), and loose
//! edges, the way a modeller keeps them. Triangles exist only for drawing and export.

use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SceneError};
use crate::parallel;

/// Faces a thread works on at a time.
const FACES: usize = 1024;

/// A polygon mesh in its object's local space (Z up).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mesh {
    /// Temporary, view-facing particle geometry, never part of a stored mesh.
    /// Each pair of vertices spans the width of one strand cross section.
    #[serde(skip)]
    pub hair_ribbons: bool,
    /// Vertex positions.
    pub positions: Vec<Vec3>,
    /// Faces as vertex indices, counter-clockwise seen from the side their normal points to.
    pub faces: Vec<Vec<u32>>,
    /// Edges that belong to no face (a circle without fill, a wire).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose_edges: Vec<[u32; 2]>,
    /// Smooth shading (vertex normals) instead of flat faces.
    #[serde(default)]
    pub smooth: bool,
    /// Smooth by angle: with smooth shading, edges whose faces meet at more than this angle
    /// (degrees) stay sharp (Shade Smooth by Angle); `None` smooths every edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth_angle: Option<f32>,
    /// Normals the corners have of their own, in place of those smooth shading works out
    /// ([`Mesh::set_own_normals`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_normals: Option<crate::corner_normals::CornerNormals>,
    /// Texture coordinates per face corner, parallel to `faces` (each list as long as its face);
    /// empty when the mesh has none. U goes right and V up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uvs: Vec<Vec<Vec2>>,
    /// More texture coordinates, by name, which a material's Attribute node reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uv_sets: Vec<crate::uv_sets::UvSet>,
    /// Edges marked as UV seams, each as (low, high) vertex indices: unwrapping cuts the surface
    /// open along them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seams: Vec<[u32; 2]>,
    /// Vertices pinned in UV space: unwrapping keeps their texture coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<u32>,
    /// Vertex groups: named weights per vertex (the Armature modifier deforms by them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<crate::vertex_data::VertexGroup>,
    /// Shape keys: named offsets per vertex from these positions, mixed in by their values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape_keys: Vec<crate::vertex_data::ShapeKey>,
    /// Attributes: named values per vertex, which a material's Attribute node reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<crate::vertex_data::VertexAttribute>,
    /// Sculpt mask per vertex, 0 (free) to 1 (protected from sculpt brushes); empty when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mask: Vec<f32>,
    /// Sculpt face sets: an id per face, 0 for none; empty when no face has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub face_sets: Vec<u32>,
    /// Faces hidden in sculpt mode, one flag per face; empty when none is hidden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<bool>,
    /// Multiresolution detail: for each subdivision level from 1, an offset per vertex of that
    /// level in the surface's own frame there ([`crate::multires`]); empty without levels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multires: Vec<Vec<Vec3>>,
}

/// An object's mesh, shared by every copy of the scene until one of them changes it: a scene is
/// copied for each step of a command, for its undo and to compare it with what is stored, and
/// a copy costs nothing per vertex. Reads go straight to the [`Mesh`]; the first change through a
/// copy that shares it takes a mesh of its own, so no other copy sees it. Two copies that still
/// share a mesh are equal without a look at it, and what every command asks of every mesh (how many
/// edges it has, whether it is valid, a key of its content) is worked out once for each version.
#[derive(Debug, Clone, Default)]
pub struct SharedMesh(Arc<Version>);

/// One version of a mesh, with what was worked out of it.
#[derive(Debug, Default)]
struct Version {
    mesh: Mesh,
    known: Known,
}

#[derive(Debug, Default)]
struct Known {
    edges: OnceLock<usize>,
    levels: OnceLock<u32>,
    key: OnceLock<u64>,
    valid: OnceLock<()>,
    made: Made,
}

/// What someone else made of a version of a mesh, while anyone holds it.
#[derive(Default)]
struct Made(Mutex<Option<Weak<dyn Any + Send + Sync>>>);

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Made")
    }
}

impl Made {
    fn lock(&self) -> MutexGuard<'_, Option<Weak<dyn Any + Send + Sync>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clone for Version {
    /// A copy is made to be changed: nothing is known of it.
    fn clone(&self) -> Self {
        Self { mesh: self.mesh.clone(), known: Known::default() }
    }
}

impl SharedMesh {
    /// The mesh, copied only when another copy still shares it.
    pub fn into_mesh(self) -> Mesh {
        Arc::unwrap_or_clone(self.0).mesh
    }

    /// Whether `other` is this very mesh, not one that is only equal to it.
    pub fn shares(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// What [`SharedMesh::keep`] was given, while anyone holds it.
    pub fn kept<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        let made = self.0.known.made.lock().as_ref()?.upgrade()?;
        made.downcast().ok()
    }

    /// Remembers `made`, which was worked out of this mesh and nothing else, for whoever has the same
    /// mesh. It is not held here, and a change of the mesh forgets it.
    pub fn keep<T: Any + Send + Sync>(&self, made: &Arc<T>) {
        let made: Arc<dyn Any + Send + Sync> = Arc::<T>::clone(made);
        *self.0.known.made.lock() = Some(Arc::downgrade(&made));
    }

    /// How many edges the mesh has ([`Mesh::edges`]).
    pub fn edge_count(&self) -> usize {
        *self.0.known.edges.get_or_init(|| self.0.mesh.edges().len())
    }

    /// How many multiresolution levels fit the mesh ([`crate::multires::levels`]).
    pub fn multires_levels(&self) -> u32 {
        *self.0.known.levels.get_or_init(|| crate::multires::levels(&self.0.mesh))
    }

    /// A key of what is drawn of the mesh: its shape, shading, texture coordinates, attributes and
    /// multiresolution. Groups and shape keys are the object's to add.
    pub fn content_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        *self.0.known.key.get_or_init(|| {
            let mesh = &self.0.mesh;
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            mesh.hair_ribbons.hash(&mut hasher);
            mesh.smooth.hash(&mut hasher);
            mesh.smooth_angle.map(f32::to_bits).hash(&mut hasher);
            for normal in mesh.own_normals.iter().flat_map(|own| own.turned()) {
                normal.to_array().map(f32::to_bits).hash(&mut hasher);
            }
            for point in &mesh.positions {
                point.to_array().map(f32::to_bits).hash(&mut hasher);
            }
            mesh.faces.hash(&mut hasher);
            mesh.loose_edges.hash(&mut hasher);
            for corners in &mesh.uvs {
                corners.len().hash(&mut hasher);
                for uv in corners {
                    uv.to_array().map(f32::to_bits).hash(&mut hasher);
                }
            }
            for point in mesh.multires.iter().flatten() {
                point.to_array().map(f32::to_bits).hash(&mut hasher);
            }
            for set in &mesh.uv_sets {
                set.name.hash(&mut hasher);
                for uv in set.corners() {
                    uv.to_array().map(f32::to_bits).hash(&mut hasher);
                }
            }
            for attribute in &mesh.attributes {
                attribute.name.hash(&mut hasher);
                for value in &attribute.values {
                    value.to_array().map(f32::to_bits).hash(&mut hasher);
                }
            }
            hasher.finish()
        })
    }

    /// [`Mesh::validate`], once for a mesh that passed.
    pub fn validate(&self) -> Result<()> {
        if self.0.known.valid.get().is_none() {
            self.0.mesh.validate()?;
            let _ = self.0.known.valid.set(());
        }
        Ok(())
    }
}

impl From<Mesh> for SharedMesh {
    fn from(mesh: Mesh) -> Self {
        Self(Arc::new(Version { mesh, known: Known::default() }))
    }
}

impl Deref for SharedMesh {
    type Target = Mesh;

    fn deref(&self) -> &Mesh {
        &self.0.mesh
    }
}

impl AsRef<Mesh> for SharedMesh {
    fn as_ref(&self) -> &Mesh {
        self
    }
}

impl DerefMut for SharedMesh {
    /// The mesh to change: this copy's own, with nothing known of it any more.
    fn deref_mut(&mut self) -> &mut Mesh {
        let version = Arc::make_mut(&mut self.0);
        version.known = Known::default();
        &mut version.mesh
    }
}

impl PartialEq for SharedMesh {
    fn eq(&self, other: &Self) -> bool {
        self.shares(other) || self.0.mesh == other.0.mesh
    }
}

// Written as the mesh itself.
impl Serialize for SharedMesh {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.mesh.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SharedMesh {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        Mesh::deserialize(deserializer).map(Self::from)
    }
}

/// An axis-aligned box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    /// The empty box, which any point extends.
    pub const EMPTY: Self = Self { min: Vec3::splat(f32::INFINITY), max: Vec3::splat(f32::NEG_INFINITY) };

    /// Whether no point was added.
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x
    }

    /// The box grown to hold `point`.
    pub fn with(self, point: Vec3) -> Self {
        Self { min: self.min.min(point), max: self.max.max(point) }
    }

    /// The union of two boxes.
    pub fn union(self, other: Self) -> Self {
        if other.is_empty() { self } else { self.with(other.min).with(other.max) }
    }

    /// The centre.
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// The size along each axis.
    pub fn size(&self) -> Vec3 {
        if self.is_empty() { Vec3::ZERO } else { self.max - self.min }
    }
}

impl Mesh {
    /// The position of vertex `index`.
    pub fn position(&self, index: u32) -> Result<Vec3> {
        self.positions.get(index as usize).copied().ok_or_else(|| SceneError::not_found(format!("vertex {index}")))
    }

    /// The number of vertices, as the `u32` faces use.
    pub fn vertex_count(&self) -> u32 {
        u32::try_from(self.positions.len()).unwrap_or(u32::MAX)
    }

    /// The face's vertex positions; indices outside the mesh are skipped.
    pub fn face_positions(&self, face: &[u32]) -> Vec<Vec3> {
        face.iter().filter_map(|index| self.positions.get(*index as usize).copied()).collect()
    }

    /// The face's normal by Newell's method (unit length, or zero for a degenerate face).
    pub fn face_normal(&self, face: &[u32]) -> Vec3 {
        newell(face.iter().filter_map(|index| self.positions.get(*index as usize).copied())).normalize_or_zero()
    }

    /// The face's centre (the mean of its corners).
    pub fn face_center(&self, face: &[u32]) -> Vec3 {
        let points = self.face_positions(face);
        if points.is_empty() { Vec3::ZERO } else { points.iter().copied().sum::<Vec3>() / points.len() as f32 }
    }

    /// Every edge once, as `(low, high)` vertex pairs, in a stable order: face edges by first
    /// appearance, then loose edges.
    pub fn edges(&self) -> Vec<[u32; 2]> {
        let sides = self.faces.iter().flat_map(|face| face_edges(face)).chain(self.loose_edges.iter().map(|[a, b]| (*a, *b)));
        let mut edges: Vec<([u32; 2], usize)> = sides.filter(|(a, b)| a != b).enumerate().map(|(at, (a, b))| ([a.min(b), a.max(b)], at)).collect();
        // The same edges side by side, the first of them in front, and then in their order again.
        edges.sort_unstable();
        edges.dedup_by_key(|(edge, _)| *edge);
        edges.sort_unstable_by_key(|(_, at)| *at);
        edges.into_iter().map(|(edge, _)| edge).collect()
    }

    /// The bounding box of the positions, after `transform`.
    pub fn bounds(&self, transform: Mat4) -> Bounds {
        self.positions.iter().fold(Bounds::EMPTY, |bounds, point| bounds.with(transform.transform_point3(*point)))
    }

    /// Per-vertex normals: the mean of the normals of the faces around a vertex, each weighted by
    /// its angle there (Thürmer and Wüthrich, "Computing Vertex Normals from Polygonal Facets",
    /// 1998), so neither long faces nor the way a face is cut into triangles tilts it.
    pub fn vertex_normals(&self) -> Vec<Vec3> {
        let shares = parallel::map(&self.faces, FACES, |face| {
            let normal = self.face_normal(face);
            (0..face.len()).map(|place| normal * self.corner_angle(face, place)).collect::<Vec<Vec3>>()
        });
        let mut normals = vec![Vec3::ZERO; self.positions.len()];
        for (face, shares) in self.faces.iter().zip(shares) {
            for (index, share) in face.iter().zip(shares) {
                if let Some(normal) = normals.get_mut(*index as usize) {
                    *normal += share;
                }
            }
        }
        normals.into_iter().map(|normal| normal.normalize_or_zero()).collect()
    }

    /// The angle, in radians, between the two edges of a face that meet at its corner `place`.
    fn corner_angle(&self, face: &[u32], place: usize) -> f32 {
        let count = face.len().max(1);
        let at = |place: usize| face.get(place % count).and_then(|index| self.positions.get(*index as usize)).copied().unwrap_or(Vec3::ZERO);
        let corner = at(place);
        let (before, after) = (at(place + count - 1) - corner, at(place + 1) - corner);
        before.cross(after).length().atan2(before.dot(after))
    }

    /// Normals per face corner, parallel to `faces`: each face's own when flat; when smooth, the
    /// vertex's ([`Mesh::vertex_normals`]); and when smooth by angle, the mean over the faces
    /// around the vertex that can be reached from the corner's face without crossing a sharp
    /// edge (one whose faces meet at more than the angle, or with other than two faces). Normals
    /// the corners have of their own come before those of smooth shading.
    pub fn corner_normals(&self) -> Vec<Vec<Vec3>> {
        if let Some(own) = self.own_corner_normals() {
            return own;
        }
        if !self.smooth {
            return self.faces.iter().map(|face| vec![self.face_normal(face); face.len()]).collect();
        }
        let Some(angle) = self.smooth_angle.filter(|angle| angle.is_finite()).map(f32::to_radians) else {
            let normals = self.vertex_normals();
            return self
                .faces
                .iter()
                .map(|face| {
                    let flat = self.face_normal(face);
                    face.iter().map(|vertex| normals.get(*vertex as usize).copied().unwrap_or(flat)).collect()
                })
                .collect();
        };
        let unit: Vec<Vec3> = parallel::map(&self.faces, FACES, |face| self.face_normal(face));
        let around = Around::of(self);
        let fans = Fans { mesh: self, around: &around, unit: &unit, limit: angle.clamp(0.0, std::f32::consts::PI).cos() - 1e-6 };
        let normals = fans.normals();
        let faces: Vec<(u32, &Vec<u32>)> = (0u32..).zip(&self.faces).collect();
        parallel::map(&faces, FACES, |(index, face)| {
            let flat = unit.get(*index as usize).copied().unwrap_or(Vec3::ZERO);
            face.iter()
                .map(|vertex| {
                    let range = around.range(*vertex);
                    let owners = around.faces.get(range.clone()).unwrap_or(&[]);
                    let own = owners.binary_search(index).ok().and_then(|slot| normals.get(range.start + slot)).copied();
                    own.filter(|normal| *normal != Vec3::ZERO).unwrap_or(flat)
                })
                .collect()
        })
    }

    /// The faces cut into triangles (a fan for convex faces, ear clipping for concave ones),
    /// each with the index of the face it came from.
    pub fn triangles(&self) -> Vec<([u32; 3], u32)> {
        self.corner_triangles()
            .into_iter()
            .filter_map(|(corners, face)| {
                let corners_of = self.faces.get(face as usize)?;
                let vertex = |corner: u32| corners_of.get(corner as usize).copied();
                Some(([vertex(corners[0])?, vertex(corners[1])?, vertex(corners[2])?], face))
            })
            .collect()
    }

    /// The faces cut into triangles as corner positions within their face (so per-corner data
    /// such as texture coordinates can follow), each with the index of the face.
    pub fn corner_triangles(&self) -> Vec<([u32; 3], u32)> {
        let cut = parallel::runs(&self.faces, FACES, |first, faces| {
            let mut out = Vec::with_capacity(faces.len() * 2);
            for (number, face) in (first..).zip(faces) {
                let number = u32::try_from(number).unwrap_or(u32::MAX);
                let points = self.face_positions(face);
                if let ([_, _, _], [_, _, _]) = (face.as_slice(), points.as_slice()) {
                    out.push(([0, 1, 2], number));
                    continue;
                }
                let slots: Vec<u32> = (0..u32::try_from(face.len()).unwrap_or(0)).collect();
                out.extend(triangulate(&points, &slots).into_iter().map(|triangle| (triangle, number)));
            }
            out
        });
        let mut out = Vec::with_capacity(cut.iter().map(Vec::len).sum());
        out.extend(cut.into_iter().flatten());
        out
    }

    /// Whether the mesh carries texture coordinates.
    pub fn has_uvs(&self) -> bool {
        !self.uvs.is_empty()
    }

    /// The texture coordinate of corner `corner` of face `face` (zero without coordinates).
    pub fn corner_uv(&self, face: usize, corner: usize) -> Vec2 {
        self.uvs.get(face).and_then(|corners| corners.get(corner)).copied().unwrap_or(Vec2::ZERO)
    }

    /// Whether the texture coordinates line up with the faces (or there are none).
    pub fn uvs_aligned(&self) -> bool {
        self.uvs.is_empty() || (self.uvs.len() == self.faces.len() && self.uvs.iter().zip(&self.faces).all(|(uvs, face)| uvs.len() == face.len()))
    }

    /// Gives every face corner a zero texture coordinate where it has none, so faces built
    /// without coordinates can join a mesh that has them.
    pub fn fill_uvs(&mut self) {
        self.uvs.resize_with(self.faces.len(), Vec::new);
        self.uvs.truncate(self.faces.len());
        for (uvs, face) in self.uvs.iter_mut().zip(&self.faces) {
            uvs.resize(face.len(), Vec2::ZERO);
        }
    }

    /// Checks every index, and that faces have at least three distinct corners.
    pub fn validate(&self) -> Result<()> {
        let count = self.positions.len();
        for (number, face) in self.faces.iter().enumerate() {
            if face.len() < 3 {
                return Err(SceneError::InvalidFile(format!("face {number} has {} corners", face.len())));
            }
            if face.iter().any(|index| *index as usize >= count) {
                return Err(SceneError::InvalidFile(format!("face {number} names a vertex outside the mesh")));
            }
            let distinct: BTreeSet<_> = face.iter().collect();
            if distinct.len() != face.len() {
                return Err(SceneError::InvalidFile(format!("face {number} repeats a vertex")));
            }
        }
        if !self.uvs_aligned() {
            return Err(SceneError::InvalidFile("the texture coordinates do not match the faces".into()));
        }
        if self.uvs.iter().flatten().any(|uv| !uv.is_finite()) {
            return Err(SceneError::InvalidFile("a texture coordinate is not a finite number".into()));
        }
        for (number, edge) in self.loose_edges.iter().enumerate() {
            if edge.iter().any(|index| *index as usize >= count) || edge[0] == edge[1] {
                return Err(SceneError::InvalidFile(format!("loose edge {number} is not an edge of the mesh")));
            }
        }
        if self.positions.iter().any(|point| !point.is_finite()) {
            return Err(SceneError::InvalidFile("a vertex position is not a finite number".into()));
        }
        if self.smooth_angle.is_some_and(|angle| !(angle.is_finite() && (0.0..=180.0).contains(&angle))) {
            return Err(SceneError::InvalidFile("the smoothing angle is not between 0° and 180°".into()));
        }
        if self.seams.iter().any(|[a, b]| a >= b || *b as usize >= count) {
            return Err(SceneError::InvalidFile("a seam is not an edge of the mesh".into()));
        }
        if self.pinned.iter().any(|vertex| *vertex as usize >= count) {
            return Err(SceneError::InvalidFile("a pinned vertex is outside the mesh".into()));
        }
        self.check_uv_sets()?;
        crate::vertex_data::check(self)
    }

    /// Applies `transform` to every position (and keeps faces outward when it mirrors). Shape
    /// key offsets turn and scale with it, and multiresolution levels keep showing their detail
    /// where `transform` puts it.
    pub fn transform(&mut self, transform: Mat4) {
        let levels = crate::multires::shown_for_transform(self);
        let normals = self.own_corner_normals();
        for point in &mut self.positions {
            *point = transform.transform_point3(*point);
        }
        for offset in self.shape_keys.iter_mut().flat_map(|key| key.offsets.iter_mut()) {
            *offset = transform.transform_vector3(*offset);
        }
        let mirrors = transform.determinant() < 0.0;
        if mirrors {
            self.flip_all();
        }
        if let Some(mut normals) = normals {
            let turn = glam::Mat3::from_mat4(transform);
            let turn = if turn.determinant() == 0.0 { glam::Mat3::IDENTITY } else { turn.inverse().transpose() };
            for face in &mut normals {
                face.iter_mut().for_each(|normal| *normal = (turn * *normal).normalize_or_zero());
                if mirrors {
                    face.reverse();
                }
            }
            self.set_own_normals(&normals);
        }
        if let Some(levels) = levels {
            crate::multires::transformed(self, &levels, transform);
        }
    }

    /// Reverses every face's winding.
    pub fn flip_all(&mut self) {
        let normals = self.own_corner_normals();
        let mut sets = self.uv_sets_by_face();
        for face in &mut self.faces {
            face.reverse();
        }
        sets.iter_mut().flat_map(|(_, faces)| faces).for_each(|face| face.reverse());
        self.set_uv_sets(sets);
        if let Some(mut normals) = normals {
            for face in &mut normals {
                face.iter_mut().for_each(|normal| *normal = -*normal);
                face.reverse();
            }
            self.set_own_normals(&normals);
        }
        for uvs in &mut self.uvs {
            uvs.reverse();
        }
    }

    /// Adds `other`'s geometry, returning the offset its vertex indices got. Every list kept per
    /// vertex or per face goes along: vertex groups, shape keys and attributes join by name (a
    /// vertex takes 0 in one its side lacks, and a key only `other` has keeps its value), the sculpt mask is 0, face sets 0 and hidden flags off where a side has
    /// none. Multiresolution levels no longer fit the joined faces (they are dropped, as after
    /// any change of topology).
    pub fn append(&mut self, other: &Mesh) -> u32 {
        let (count, extra) = (self.positions.len(), other.positions.len());
        let (faces, extra_faces) = (self.faces.len(), other.faces.len());
        self.append_vertex_data(other, count, extra);
        self.append_face_data(other, faces, extra_faces);
        // Where one side's corners have normals of their own, the other's keep what they show.
        let normals = (self.has_own_normals() || other.has_own_normals()).then(|| [self.corner_normals(), other.corner_normals()].concat());
        let sets = self.joined_uv_sets(other);
        let offset = self.append_geometry(other);
        self.set_uv_sets(sets);
        if let Some(normals) = normals {
            self.set_own_normals(&normals);
        }
        offset
    }

    /// A copy of the vertices `vertices` and the faces `faces` (whose corners are among them),
    /// renumbered in that order, with everything kept per vertex and per face: texture
    /// coordinates, seams and pins between them, vertex group weights, shape key offsets, attributes, the
    /// mask, face sets and hidden flags (what Duplicate copies).
    pub fn part(&self, vertices: &BTreeSet<u32>, faces: &[u32]) -> Result<Mesh> {
        let map: HashMap<u32, u32> = vertices.iter().enumerate().map(|(index, vertex)| (*vertex, u32::try_from(index).unwrap_or(u32::MAX))).collect();
        let order: Vec<usize> = vertices.iter().map(|vertex| *vertex as usize).collect();
        let positions = vertices.iter().map(|vertex| self.position(*vertex)).collect::<Result<Vec<_>>>()?;
        let mut part = Mesh { positions, smooth: self.smooth, smooth_angle: self.smooth_angle, ..Mesh::default() };
        let face_sets = self.face_sets.len() == self.faces.len() && !self.face_sets.is_empty();
        let hidden = self.hidden.len() == self.faces.len() && !self.hidden.is_empty();
        let uvs = self.has_uvs() && self.uvs_aligned();
        let normals = self.own_corner_normals();
        let mut own = Vec::new();
        let sets = self.uv_sets_by_face();
        let mut kept: Vec<Vec<Vec<Vec2>>> = vec![Vec::new(); sets.len()];
        for face in faces {
            let Some(corners) = self.faces.get(*face as usize) else { continue };
            let mapped: Vec<u32> = corners.iter().filter_map(|corner| map.get(corner).copied()).collect();
            if mapped.len() != corners.len() {
                continue;
            }
            part.faces.push(mapped);
            own.extend(normals.as_ref().and_then(|normals| normals.get(*face as usize)).cloned());
            for (kept, (_, set)) in kept.iter_mut().zip(&sets) {
                kept.push(set.get(*face as usize).cloned().unwrap_or_default());
            }
            if uvs {
                part.uvs.push(self.uvs.get(*face as usize).cloned().unwrap_or_default());
            }
            if face_sets {
                part.face_sets.push(self.face_sets.get(*face as usize).copied().unwrap_or(0));
            }
            if hidden {
                part.hidden.push(self.hidden.get(*face as usize).copied().unwrap_or(false));
            }
        }
        if normals.is_some() {
            part.set_own_normals(&own);
        }
        part.set_uv_sets(sets.into_iter().map(|(name, _)| name).zip(kept).collect());
        let both = |[a, b]: [u32; 2]| Some([*map.get(&a)?, *map.get(&b)?]);
        part.seams = self.seams.iter().filter_map(|edge| both(*edge)).map(|[a, b]| [a.min(b), a.max(b)]).collect();
        part.pinned = self.pinned.iter().filter_map(|vertex| map.get(vertex).copied()).collect();
        if crate::vertex_data::aligned(self) {
            let pick = |values: &[f32]| order.iter().map(|vertex| values.get(*vertex).copied().unwrap_or(0.0)).collect::<Vec<f32>>();
            part.groups =
                self.groups.iter().map(|group| crate::vertex_data::VertexGroup { name: group.name.clone(), weights: pick(&group.weights) }).collect();
            part.shape_keys = self
                .shape_keys
                .iter()
                .map(|key| crate::vertex_data::ShapeKey {
                    name: key.name.clone(),
                    offsets: order.iter().map(|vertex| key.offsets.get(*vertex).copied().unwrap_or(Vec3::ZERO)).collect(),
                    value: key.value,
                })
                .collect();
            part.attributes = self
                .attributes
                .iter()
                .map(|attribute| crate::vertex_data::VertexAttribute {
                    name: attribute.name.clone(),
                    values: order.iter().map(|vertex| attribute.values.get(*vertex).copied().unwrap_or_default()).collect(),
                })
                .collect();
            if !self.mask.is_empty() {
                part.mask = pick(&self.mask);
            }
        }
        Ok(part)
    }

    /// Joins `other`'s vertex groups, shape keys, attributes and mask onto this mesh's (before the positions).
    fn append_vertex_data(&mut self, other: &Mesh, count: usize, extra: usize) {
        let aligned = |mesh: &Mesh, length: usize| crate::vertex_data::aligned(mesh) && mesh.positions.len() == length;
        let (mine, theirs) = (aligned(self, count), aligned(other, extra));
        if !mine {
            crate::vertex_data::clear(self);
        }
        for group in &mut self.groups {
            let source = other.groups.iter().find(|candidate| candidate.name == group.name && theirs);
            group.weights.extend((0..extra).map(|vertex| source.and_then(|source| source.weights.get(vertex)).copied().unwrap_or(0.0)));
        }
        for group in other.groups.iter().filter(|_| theirs) {
            if !self.groups.iter().any(|mine| mine.name == group.name) {
                let mut weights = vec![0.0; count];
                weights.extend((0..extra).map(|vertex| group.weights.get(vertex).copied().unwrap_or(0.0)));
                self.groups.push(crate::vertex_data::VertexGroup { name: group.name.clone(), weights });
            }
        }
        for key in &mut self.shape_keys {
            let source = other.shape_keys.iter().find(|candidate| candidate.name == key.name && theirs);
            key.offsets.extend((0..extra).map(|vertex| source.and_then(|source| source.offsets.get(vertex)).copied().unwrap_or(Vec3::ZERO)));
        }
        for key in other.shape_keys.iter().filter(|_| theirs) {
            if !self.shape_keys.iter().any(|mine| mine.name == key.name) {
                let mut offsets = vec![Vec3::ZERO; count];
                offsets.extend((0..extra).map(|vertex| key.offsets.get(vertex).copied().unwrap_or(Vec3::ZERO)));
                self.shape_keys.push(crate::vertex_data::ShapeKey { name: key.name.clone(), offsets, value: key.value });
            }
        }
        for attribute in &mut self.attributes {
            let source = other.attributes.iter().find(|candidate| candidate.name == attribute.name && theirs);
            attribute.values.extend((0..extra).map(|vertex| source.and_then(|source| source.values.get(vertex)).copied().unwrap_or_default()));
        }
        for attribute in other.attributes.iter().filter(|_| theirs) {
            if !self.attributes.iter().any(|mine| mine.name == attribute.name) {
                let mut values = vec![glam::Vec4::ZERO; count];
                values.extend((0..extra).map(|vertex| attribute.values.get(vertex).copied().unwrap_or_default()));
                self.attributes.push(crate::vertex_data::VertexAttribute { name: attribute.name.clone(), values });
            }
        }
        let their_mask = theirs && other.mask.len() == extra && !other.mask.is_empty();
        if !self.mask.is_empty() || their_mask {
            self.mask.resize(count, 0.0);
            self.mask.extend((0..extra).map(|vertex| if their_mask { other.mask.get(vertex).copied().unwrap_or(0.0) } else { 0.0 }));
        }
    }

    /// Joins `other`'s face sets and hidden flags onto this mesh's (before the faces).
    fn append_face_data(&mut self, other: &Mesh, faces: usize, extra: usize) {
        let mine = self.face_sets.len() == faces && !self.face_sets.is_empty();
        let theirs = other.face_sets.len() == extra && !other.face_sets.is_empty();
        if !mine {
            self.face_sets.clear();
        }
        if mine || theirs {
            self.face_sets.resize(faces, 0);
            self.face_sets.extend((0..extra).map(|face| if theirs { other.face_sets.get(face).copied().unwrap_or(0) } else { 0 }));
        }
        let mine = self.hidden.len() == faces && !self.hidden.is_empty();
        let theirs = other.hidden.len() == extra && !other.hidden.is_empty();
        if !mine {
            self.hidden.clear();
        }
        if mine || theirs {
            self.hidden.resize(faces, false);
            self.hidden.extend((0..extra).map(|face| theirs && other.hidden.get(face).copied().unwrap_or(false)));
        }
    }

    /// Adds `other`'s positions, faces, texture coordinates, loose edges, seams and pins.
    fn append_geometry(&mut self, other: &Mesh) -> u32 {
        let offset = self.vertex_count();
        // Texture coordinates survive when either side has them; the other side's corners get zero.
        let uvs = self.has_uvs() || other.has_uvs();
        if uvs {
            self.fill_uvs();
        }
        self.positions.extend_from_slice(&other.positions);
        self.faces.extend(other.faces.iter().map(|face| face.iter().map(|index| index + offset).collect()));
        if uvs {
            if other.has_uvs() && other.uvs_aligned() {
                self.uvs.extend(other.uvs.iter().cloned());
            }
            self.fill_uvs();
        }
        self.loose_edges.extend(other.loose_edges.iter().map(|[a, b]| [a + offset, b + offset]));
        self.seams.extend(other.seams.iter().map(|[a, b]| [a + offset, b + offset]));
        self.pinned.extend(other.pinned.iter().map(|vertex| vertex + offset));
        offset
    }

    /// Merges vertices closer than `distance`, dropping faces that collapse. Returns how many
    /// vertices were removed.
    pub fn weld(&mut self, distance: f32) -> usize {
        let cell = distance.max(1e-6);
        let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
        let mut remap: Vec<u32> = Vec::with_capacity(self.positions.len());
        let mut kept: Vec<Vec3> = Vec::new();
        for point in &self.positions {
            let key = ((point.x / cell).floor() as i64, (point.y / cell).floor() as i64, (point.z / cell).floor() as i64);
            let mut found = None;
            'search: for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(candidates) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                            for candidate in candidates {
                                if kept.get(*candidate as usize).is_some_and(|other| other.distance(*point) <= distance) {
                                    found = Some(*candidate);
                                    break 'search;
                                }
                            }
                        }
                    }
                }
            }
            let index = match found {
                Some(index) => index,
                None => {
                    let index = u32::try_from(kept.len()).unwrap_or(u32::MAX);
                    kept.push(*point);
                    grid.entry(key).or_default().push(index);
                    index
                }
            };
            remap.push(index);
        }
        let removed = self.positions.len() - kept.len();
        self.positions = kept;
        self.reindex(&remap);
        removed
    }

    /// Renames every vertex index through `remap` (old index → new index), dropping repeated
    /// consecutive corners and faces left with fewer than three.
    pub fn reindex(&mut self, remap: &[u32]) {
        let map = |index: &u32| remap.get(*index as usize).copied();
        let carry = self.has_uvs() && self.uvs_aligned();
        let old_uvs = std::mem::take(&mut self.uvs);
        let count = self.faces.len();
        let sets = std::mem::take(&mut self.face_sets);
        let hidden = std::mem::take(&mut self.hidden);
        let mut new_uvs = Vec::new();
        let mut faces = Vec::with_capacity(self.faces.len());
        for (number, face) in std::mem::take(&mut self.faces).into_iter().enumerate() {
            let uvs = old_uvs.get(number).map_or(&[][..], Vec::as_slice);
            let mut out: Vec<u32> = Vec::with_capacity(face.len());
            let mut out_uvs: Vec<Vec2> = Vec::with_capacity(face.len());
            let mut whole = true;
            for (corner, index) in face.iter().enumerate() {
                let Some(mapped) = map(index) else {
                    whole = false;
                    break;
                };
                if out.last() != Some(&mapped) {
                    out.push(mapped);
                    out_uvs.push(uvs.get(corner).copied().unwrap_or(Vec2::ZERO));
                }
            }
            if !whole {
                continue;
            }
            while out.len() > 1 && out.first() == out.last() {
                out.pop();
                out_uvs.pop();
            }
            let distinct: BTreeSet<_> = out.iter().collect();
            if out.len() >= 3 && distinct.len() == out.len() {
                faces.push(out);
                new_uvs.push(out_uvs);
                if sets.len() == count {
                    self.face_sets.extend(sets.get(number));
                }
                if hidden.len() == count {
                    self.hidden.extend(hidden.get(number));
                }
            }
        }
        self.faces = faces;
        if carry {
            self.uvs = new_uvs;
        }
        // Two edges can come to join the same vertices: the first stays. (One listed twice before
        // is no such pair.)
        let mut joined = HashMap::with_capacity(self.loose_edges.len());
        self.loose_edges = std::mem::take(&mut self.loose_edges)
            .into_iter()
            .filter_map(|[from, to]| {
                let (a, b) = (map(&from)?, map(&to)?);
                let was = (from.min(to), from.max(to));
                (a != b && *joined.entry((a.min(b), a.max(b))).or_insert(was) == was).then_some([a, b])
            })
            .collect();
        // Seams and pins follow their vertices; ones whose vertices went away go too.
        let count = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        let mut seams: Vec<[u32; 2]> = std::mem::take(&mut self.seams)
            .into_iter()
            .filter_map(|[a, b]| {
                let (a, b) = (map(&a)?, map(&b)?);
                (a != b && a < count && b < count).then_some([a.min(b), a.max(b)])
            })
            .collect();
        seams.sort_unstable();
        seams.dedup();
        self.seams = seams;
        let mut pinned: Vec<u32> =
            std::mem::take(&mut self.pinned).into_iter().filter_map(|vertex| map(&vertex).filter(|vertex| *vertex < count)).collect();
        pinned.sort_unstable();
        pinned.dedup();
        self.pinned = pinned;
    }

    /// Which vertices a face or a loose edge uses.
    pub fn used_vertices(&self) -> Vec<bool> {
        let mut used = vec![false; self.positions.len()];
        for index in self.faces.iter().flatten().chain(self.loose_edges.iter().flatten()) {
            if let Some(flag) = used.get_mut(*index as usize) {
                *flag = true;
            }
        }
        used
    }

    /// Drops vertices no face or edge uses, renumbering the rest.
    pub fn remove_unused_vertices(&mut self) {
        self.keep_vertices(&self.used_vertices());
    }

    /// Drops the vertices an edit left without a face or an edge, renumbering the rest. `before`
    /// says which had one before the edit: a point that stood alone already is no left-over.
    pub fn remove_left_over_vertices(&mut self, before: &[bool]) {
        let mut keep = self.used_vertices();
        for (index, kept) in keep.iter_mut().enumerate() {
            *kept |= before.get(index) == Some(&false);
        }
        self.keep_vertices(&keep);
    }

    /// Keeps the vertices `keep` marks, renumbering them in order.
    fn keep_vertices(&mut self, keep: &[bool]) {
        let mut remap = vec![u32::MAX; self.positions.len()];
        let mut kept = Vec::new();
        for (index, point) in self.positions.iter().enumerate() {
            if keep.get(index).copied().unwrap_or(false) {
                if let Some(slot) = remap.get_mut(index) {
                    *slot = u32::try_from(kept.len()).unwrap_or(u32::MAX);
                }
                kept.push(*point);
            }
        }
        self.positions = kept;
        self.reindex(&remap);
    }
}

/// The face's edges in order, closing back to the first corner.
pub fn face_edges(face: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    face.iter().zip(face.iter().cycle().skip(1)).map(|(a, b)| (*a, *b))
}

/// The faces around each vertex, each once and in order, in one list: a table to look up instead
/// of a map to hash into.
struct Around {
    /// Where each vertex's faces begin, and the end of the last one's.
    starts: Vec<usize>,
    faces: Vec<u32>,
}

impl Around {
    fn of(mesh: &Mesh) -> Self {
        // A face that names a vertex twice counts once.
        let corners = || {
            (0u32..).zip(&mesh.faces).flat_map(|(number, face)| {
                face.iter()
                    .enumerate()
                    .filter(|(place, vertex)| !face.iter().take(*place).any(|other| other == *vertex))
                    .map(move |(_, vertex)| (*vertex, number))
            })
        };
        let mut starts = vec![0usize; mesh.positions.len() + 1];
        for (vertex, _) in corners() {
            if let Some(count) = starts.get_mut(vertex as usize + 1) {
                *count += 1;
            }
        }
        let mut total = 0;
        for start in &mut starts {
            total += *start;
            *start = total;
        }
        let mut next = starts.clone();
        let mut faces = vec![0u32; total];
        for (vertex, number) in corners() {
            if vertex as usize + 1 < starts.len()
                && let Some(at) = next.get_mut(vertex as usize)
            {
                if let Some(slot) = faces.get_mut(*at) {
                    *slot = number;
                }
                *at += 1;
            }
        }
        Self { starts, faces }
    }

    /// Where the faces of `vertex` are in the list.
    fn range(&self, vertex: u32) -> std::ops::Range<usize> {
        let at = vertex as usize;
        match (self.starts.get(at), self.starts.get(at + 1)) {
            (Some(start), Some(end)) => *start..*end,
            _ => 0..0,
        }
    }
}

/// The fans of faces around each vertex: faces joined at it across smooth edges share one.
struct Fans<'a> {
    mesh: &'a Mesh,
    around: &'a Around,
    /// Each face's unit normal.
    unit: &'a [Vec3],
    /// The least cosine between two faces that meet at a smooth edge.
    limit: f32,
}

impl Fans<'_> {
    /// For each face in the list around the vertices, the normal of the fan it belongs to there.
    fn normals(&self) -> Vec<Vec3> {
        let parts = parallel::runs(&self.mesh.positions, FACES, |first, positions| {
            let mut normals = Vec::new();
            // The far end of each edge at the vertex with the place of its face, sorted; and which
            // face stands for the fan of each.
            let (mut spokes, mut label): (Vec<(u32, usize)>, Vec<usize>) = (Vec::new(), Vec::new());
            for vertex in first..first + positions.len() {
                self.at(u32::try_from(vertex).unwrap_or(u32::MAX), &mut spokes, &mut label, &mut normals);
            }
            normals
        });
        parts.into_iter().flatten().collect()
    }

    fn at(&self, vertex: u32, spokes: &mut Vec<(u32, usize)>, label: &mut Vec<usize>, normals: &mut Vec<Vec3>) {
        let around = self.around.faces.get(self.around.range(vertex)).unwrap_or(&[]);
        let face = |slot: usize| around.get(slot).and_then(|number| self.mesh.faces.get(*number as usize)).map_or(&[][..], Vec::as_slice);
        let normal = |slot: usize| around.get(slot).and_then(|number| self.unit.get(*number as usize)).copied().unwrap_or(Vec3::ZERO);
        spokes.clear();
        for slot in 0..around.len() {
            spokes.extend(face_edges(face(slot)).filter_map(|(a, b)| if a == vertex { Some((b, slot)) } else { (b == vertex).then_some((a, slot)) }));
        }
        spokes.sort_unstable();
        spokes.dedup();
        label.clear();
        label.extend(0..around.len());
        let find = |label: &[usize], mut at: usize| {
            while let Some(next) = label.get(at).copied().filter(|next| *next != at) {
                at = next;
            }
            at
        };
        for slot in 0..around.len() {
            let corners = face(slot);
            let Some(place) = corners.iter().position(|corner| *corner == vertex) else { continue };
            let count = corners.len();
            for neighbour in [corners.get((place + count - 1) % count), corners.get((place + 1) % count)].into_iter().flatten() {
                let from = spokes.partition_point(|(far, _)| far < neighbour);
                // Smooth only where exactly two faces meet.
                let Some(&[(a, first), (b, second)]) = spokes.get(from..from + 2) else { continue };
                if a != *neighbour || b != *neighbour || spokes.get(from + 2).is_some_and(|(far, _)| far == neighbour) {
                    continue;
                }
                // Normals that are not numbers stay apart.
                let smooth = normal(first).dot(normal(second)) >= self.limit;
                if !smooth {
                    continue;
                }
                let (root, other) = (find(label, first), find(label, second));
                if let Some(entry) = label.get_mut(root.max(other)) {
                    *entry = root.min(other);
                }
            }
        }
        let base = normals.len();
        normals.resize(base + around.len(), Vec3::ZERO);
        for slot in 0..around.len() {
            let corners = face(slot);
            let angle = corners.iter().position(|corner| *corner == vertex).map_or(0.0, |place| self.mesh.corner_angle(corners, place));
            if let Some(sum) = normals.get_mut(base + find(label, slot)) {
                *sum += normal(slot) * angle;
            }
        }
        // A fan's sum is kept at its first face, so the others can take it before that one changes.
        for slot in (0..around.len()).rev() {
            let sum = normals.get(base + find(label, slot)).copied().unwrap_or(Vec3::ZERO).normalize_or_zero();
            if let Some(normal) = normals.get_mut(base + slot) {
                *normal = sum;
            }
        }
    }
}

/// Newell's (unnormalised) polygon normal; its length is twice the polygon's area.
pub fn newell_vector(points: &[Vec3]) -> Vec3 {
    newell(points.iter().copied())
}

fn newell(points: impl Iterator<Item = Vec3> + Clone) -> Vec3 {
    let mut normal = Vec3::ZERO;
    for (a, b) in points.clone().zip(points.cycle().skip(1)) {
        normal.x += (a.y - b.y) * (a.z + b.z);
        normal.y += (a.z - b.z) * (a.x + b.x);
        normal.z += (a.x - b.x) * (a.y + b.y);
    }
    normal
}

/// Newell's polygon normal, unit length (zero when the polygon has no area).
pub fn newell_normal(points: &[Vec3]) -> Vec3 {
    newell_vector(points).normalize_or_zero()
}

/// Cuts one face into triangles of its vertex indices.
fn triangulate(points: &[Vec3], indices: &[u32]) -> Vec<[u32; 3]> {
    let count = points.len().min(indices.len());
    if count < 3 {
        return Vec::new();
    }
    let at = |slot: usize| indices.get(slot).copied().unwrap_or(0);
    if count == 3 {
        return vec![[at(0), at(1), at(2)]];
    }
    let normal = newell_vector(points);
    if is_convex(points, normal) {
        return (1..count - 1).map(|slot| [at(0), at(slot), at(slot + 1)]).collect();
    }
    ear_clip(points, normal).into_iter().map(|[a, b, c]| [at(a), at(b), at(c)]).collect()
}

fn is_convex(points: &[Vec3], normal: Vec3) -> bool {
    let count = points.len();
    (0..count).all(|slot| {
        let (Some(a), Some(b), Some(c)) = (points.get(slot), points.get((slot + 1) % count), points.get((slot + 2) % count)) else {
            return false;
        };
        (*b - *a).cross(*c - *b).dot(normal) >= -1e-9
    })
}

/// Ear clipping in the face's plane; falls back to a fan for faces it cannot cut.
fn ear_clip(points: &[Vec3], normal: Vec3) -> Vec<[usize; 3]> {
    let axis = normal.normalize_or_zero();
    let (u, v) = axis.any_orthonormal_pair();
    let flat: Vec<(f32, f32)> = points.iter().map(|point| (point.dot(u), point.dot(v))).collect();
    let point = |slot: usize| flat.get(slot).copied().unwrap_or((0.0, 0.0));
    let cross = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let mut remaining: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::new();
    let mut guard = 0;
    while remaining.len() > 3 && guard < points.len() * points.len() {
        guard += 1;
        let count = remaining.len();
        let mut clipped = false;
        for slot in 0..count {
            let (Some(&ia), Some(&ib), Some(&ic)) =
                (remaining.get((slot + count - 1) % count), remaining.get(slot), remaining.get((slot + 1) % count))
            else {
                continue;
            };
            let (a, b, c) = (point(ia), point(ib), point(ic));
            if cross(a, b, c) <= 0.0 {
                continue;
            }
            let inside = remaining.iter().any(|&other| {
                if other == ia || other == ib || other == ic {
                    return false;
                }
                let p = point(other);
                cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
            });
            if inside {
                continue;
            }
            out.push([ia, ib, ic]);
            remaining.remove(slot);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if remaining.len() == 3 {
        if let (Some(&a), Some(&b), Some(&c)) = (remaining.first(), remaining.get(1), remaining.get(2)) {
            out.push([a, b, c]);
        }
    } else {
        let first = remaining.first().copied().unwrap_or(0);
        for pair in remaining.windows(2).skip(1) {
            if let [b, c] = pair {
                out.push([first, *b, *c]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_come_once_each_as_faces_and_wires_first_have_them() {
        let faces = vec![vec![5, 1, 0], vec![0, 1, 2, 3], vec![3, 2, 5], vec![4, 4, 0]];
        let mesh = Mesh { positions: vec![Vec3::ZERO; 7], faces, loose_edges: vec![[6, 0], [2, 1], [0, 6], [6, 6]], ..Mesh::default() };
        assert_eq!(mesh.edges(), [[1, 5], [0, 1], [0, 5], [1, 2], [2, 3], [0, 3], [2, 5], [3, 5], [0, 4], [0, 6]]);
    }

    #[test]
    fn a_shared_mesh_is_copied_by_its_first_change_and_nothing_known_of_it_stays() {
        let first = SharedMesh::from(crate::Primitive::Cube { size: 2.0 }.build().unwrap());
        let mut second = first.clone();
        assert!(first.shares(&second) && first == second);
        assert_eq!((first.edge_count(), second.edge_count()), (12, 12));
        let key = second.content_key();
        assert!(second.validate().is_ok());
        second.positions.push(Vec3::new(3.0, 0.0, 0.0));
        second.loose_edges.push([0, 8]);
        assert!(!first.shares(&second) && first != second);
        assert_eq!((first.positions.len(), first.edge_count(), first.content_key()), (8, 12, key), "the other copy has not changed");
        assert_eq!(second.edge_count(), 13);
        assert_ne!(second.content_key(), key);
        second.loose_edges.push([0, 99]);
        assert!(second.validate().is_err(), "an edge of no vertex, after it was valid");
        // Equal without being shared.
        assert!(first == SharedMesh::from(first.clone().into_mesh()));
    }

    #[test]
    fn concave_faces_are_ear_clipped() {
        // An L shape: six corners, four triangles, total area 3.
        let mesh = Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 2.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
            ],
            faces: vec![vec![0, 1, 2, 3, 4, 5]],
            ..Default::default()
        };
        let triangles = mesh.triangles();
        assert_eq!(triangles.len(), 4);
        let area: f32 = triangles
            .iter()
            .map(|([a, b, c], _)| {
                let (a, b, c) = (mesh.positions[*a as usize], mesh.positions[*b as usize], mesh.positions[*c as usize]);
                (b - a).cross(c - a).z * 0.5
            })
            .sum();
        assert!((area - 3.0).abs() < 1e-5, "area {area}");
    }

    #[test]
    fn weld_merges_close_vertices() {
        let mut mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1e-5, 0.0, 0.0), Vec3::X, Vec3::new(1.0, 1.0, 0.0)],
            faces: vec![vec![0, 1, 2], vec![3, 4, 5]],
            ..Default::default()
        };
        assert_eq!(mesh.weld(1e-3), 2);
        assert_eq!(mesh.positions.len(), 4);
        assert_eq!(mesh.faces, vec![vec![0, 1, 2], vec![0, 1, 3]]);
    }

    fn cylinder() -> Mesh {
        crate::Primitive::Cylinder { vertices: 16, radius: 1.0, depth: 2.0, fill: crate::primitives::Fill::Ngon }.build().unwrap()
    }

    #[test]
    fn smooth_by_angle_keeps_a_cylinders_rims_sharp() {
        let mut can = cylinder();
        can.smooth = true;
        // Plain smooth shading bends the side's normals towards the caps at the rims.
        let smooth = can.corner_normals();
        assert!(smooth.iter().flatten().any(|normal| normal.z.abs() > 0.3 && normal.z.abs() < 0.95));
        can.smooth_angle = Some(30.0);
        for (face, normals) in can.faces.iter().zip(can.corner_normals()) {
            let flat = can.face_normal(face);
            for normal in normals {
                if flat.z.abs() > 0.99 {
                    assert!((normal - flat).length() < 1e-5, "a cap is flat: {normal} against {flat}");
                } else {
                    assert!(normal.z.abs() < 1e-5, "the side stays horizontal: {normal}");
                    assert!(normal.dot(flat) > 0.98, "and smooth around: {normal} against {flat}");
                }
            }
        }
        // Past the rims' 90°, every edge is smooth again: the plain smooth normals.
        can.smooth_angle = Some(180.0);
        assert_eq!(can.corner_normals(), smooth);
    }

    /// Faces at random over few vertices: edges with one, two and more faces, vertices named twice.
    fn tangle(seed: u32) -> Mesh {
        let mut state = seed;
        let mut random = |size: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) % size
        };
        let positions = (0..40).map(|_| Vec3::new(random(9) as f32, random(9) as f32, random(5) as f32 * 0.3)).collect();
        let faces = (0..90).map(|_| (0..3 + random(3)).map(|_| random(40)).collect()).collect();
        Mesh { positions, faces, smooth: true, smooth_angle: Some(50.0), ..Default::default() }
    }

    #[test]
    fn corner_normals_follow_the_faces_joined_across_smooth_edges() {
        for seed in 0..60 {
            let mut mesh = if seed == 0 { cylinder() } else { tangle(seed) };
            (mesh.smooth, mesh.smooth_angle) = (true, Some(35.0 + seed as f32));
            let limit = mesh.smooth_angle.unwrap().to_radians().cos() - 1e-6;
            let unit: Vec<Vec3> = mesh.faces.iter().map(|face| newell_vector(&mesh.face_positions(face)).normalize_or_zero()).collect();
            // A face counts by its angle at the vertex.
            let angle = |face: usize, vertex: u32| {
                let points = mesh.face_positions(&mesh.faces[face]);
                let place = mesh.faces[face].iter().position(|corner| *corner == vertex).unwrap();
                let (before, after) =
                    (points[(place + points.len() - 1) % points.len()] - points[place], points[(place + 1) % points.len()] - points[place]);
                before.cross(after).length().atan2(before.dot(after))
            };
            let joined = |a: u32, b: u32| {
                let on: Vec<usize> =
                    (0..mesh.faces.len()).filter(|face| face_edges(&mesh.faces[*face]).any(|edge| edge == (a, b) || edge == (b, a))).collect();
                let [first, second] = on[..] else { return None };
                (unit[first].dot(unit[second]) >= limit).then_some([first, second])
            };
            for ((number, face), normals) in mesh.faces.iter().enumerate().zip(mesh.corner_normals()) {
                for (vertex, normal) in face.iter().zip(normals) {
                    // Grow the fan from this face until nothing joins it.
                    let mut fan = BTreeSet::from([number]);
                    loop {
                        let before = fan.len();
                        for (other, corners) in mesh.faces.iter().enumerate() {
                            let Some(place) = corners.iter().position(|corner| corner == vertex) else { continue };
                            for step in [corners.len() - 1, 1] {
                                if let Some(pair) = joined(*vertex, corners[(place + step) % corners.len()])
                                    && pair.iter().any(|face| fan.contains(face) || *face == other && fan.contains(&other))
                                {
                                    fan.extend(pair);
                                }
                            }
                        }
                        if fan.len() == before {
                            break;
                        }
                    }
                    let sum = fan.iter().fold(Vec3::ZERO, |sum, face| sum + unit[*face] * angle(*face, *vertex)).normalize_or_zero();
                    let expected = if sum == Vec3::ZERO { unit[number] } else { sum };
                    assert_eq!(normal, expected, "mesh {seed}, face {number}, vertex {vertex}");
                }
            }
        }
    }

    #[test]
    fn a_long_face_does_not_tilt_the_normal_it_shares_with_a_narrow_one() {
        // A ridge between a face 100 wide and one 0.1 wide, both square to it: halfway between them.
        let mut mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::Y,
                Vec3::new(-100.0, 1.0, 0.0),
                Vec3::new(-100.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, -0.1),
                Vec3::new(0.0, 0.0, -0.1),
            ],
            faces: vec![vec![0, 1, 2, 3], vec![1, 0, 5, 4]],
            ..Mesh::default()
        };
        let halfway = (mesh.face_normal(&mesh.faces[0]) + mesh.face_normal(&mesh.faces[1])).normalize();
        assert!((halfway - Vec3::new(1.0, 0.0, 1.0).normalize()).length() < 1e-6, "{halfway}");
        for vertex in [0, 1] {
            assert!((mesh.vertex_normals()[vertex] - halfway).length() < 1e-6, "{}", mesh.vertex_normals()[vertex]);
        }
        (mesh.smooth, mesh.smooth_angle) = (true, Some(100.0));
        let corners = mesh.corner_normals();
        for normal in [corners[0][0], corners[0][1], corners[1][0], corners[1][1]] {
            assert!((normal - halfway).length() < 1e-6, "{normal}");
        }
    }

    #[test]
    fn corner_normals_are_the_face_or_vertex_normals_without_an_angle() {
        let mut can = cylinder();
        let flat: Vec<Vec<Vec3>> = can.faces.iter().map(|face| vec![can.face_normal(face); face.len()]).collect();
        assert_eq!(can.corner_normals(), flat);
        can.smooth = true;
        let vertex = can.vertex_normals();
        let expected: Vec<Vec<Vec3>> = can.faces.iter().map(|face| face.iter().map(|index| vertex[*index as usize]).collect()).collect();
        assert_eq!(can.corner_normals(), expected);
        // A cube smoothed by 30° is a flat cube; the angle only counts with smooth shading.
        let mut cube = crate::Primitive::Cube { size: 2.0 }.build().unwrap();
        let flat: Vec<Vec<Vec3>> = cube.faces.iter().map(|face| vec![cube.face_normal(face); face.len()]).collect();
        cube.smooth = true;
        cube.smooth_angle = Some(30.0);
        assert_eq!(cube.corner_normals(), flat);
        assert!(cube.validate().is_ok());
        cube.smooth_angle = Some(229.183_12);
        assert!(cube.validate().is_err());
    }
}
