//! Meshes ready to draw, kept between pictures: an object's mesh after its modifiers, cut into
//! triangles, with face and vertex normals and whether it is closed. A picture only evaluates
//! and prepares an object again when its mesh or modifiers changed.

mod parts;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::parallel::{self, GRAIN};
use kition_scene_model::placements::Extent;
use kition_scene_model::{Bounds, Id, Mesh, Object, ObjectData, Scene, SharedMesh};

/// A mesh prepared for drawing.
#[derive(Debug)]
pub struct Prepared {
    pub mesh: Mesh,
    /// Triangles, each with the face it came from.
    pub triangles: Vec<([u32; 3], u32)>,
    /// Each triangle's corner texture coordinates; empty when the mesh has none.
    pub triangle_uvs: Vec<[Vec2; 3]>,
    /// One normal per face (object space).
    pub face_normals: Vec<Vec3>,
    /// One normal per vertex (object space); empty for flat-shaded meshes.
    pub vertex_normals: Vec<Vec3>,
    /// Each triangle's corner normals (object space), in the same order as `triangles`, when the
    /// mesh is smooth by angle (sharp edges split the normals); empty otherwise, when the
    /// vertex or face normals are the corners'.
    pub split_normals: Vec<[Vec3; 3]>,
    /// Every edge has a face on each side: back faces are hidden behind front ones.
    pub closed: bool,
    /// The mesh's box in its own space.
    pub(crate) bounds: Bounds,
    /// How many edges the mesh has, counted when first asked for.
    edges: std::sync::OnceLock<usize>,
    /// Disconnected parts used by soft shadows. Shared across position-only edits.
    parts: std::sync::OnceLock<Arc<[parts::Part]>>,
    /// Each triangle's corner tangents (object space) and bitangent signs, made the first time
    /// a normal map needs them.
    tangents: std::sync::OnceLock<Vec<[Vec4; 3]>>,
}

impl Prepared {
    /// How many edges the mesh has.
    pub fn edge_count(&self) -> usize {
        *self.edges.get_or_init(|| self.mesh.edges().len())
    }

    /// How much there is of the mesh.
    pub fn extent(&self) -> Extent {
        Extent { vertices: self.mesh.positions.len(), faces: self.mesh.faces.len(), bounds: self.bounds }
    }

    /// Prepares a mesh.
    pub fn new(mesh: Mesh) -> Self {
        let corner_triangles = mesh.corner_triangles();
        let uvs = mesh.has_uvs() && mesh.uvs_aligned();
        let cut: Vec<_> = corner_triangles.iter().copied().filter(|(_, face)| mesh.faces.get(*face as usize).is_some()).collect();
        let triangles = parallel::map(&cut, GRAIN, |&(corners, face)| {
            let vertices = mesh.faces.get(face as usize).map_or(&[][..], Vec::as_slice);
            (corners.map(|corner| vertices.get(corner as usize).copied().unwrap_or(0)), face)
        });
        let triangle_uvs = if uvs {
            parallel::map(&cut, GRAIN, |&(corners, face)| corners.map(|corner| mesh.corner_uv(face as usize, corner as usize)))
        } else {
            Vec::new()
        };
        let face_normals = parallel::map(&mesh.faces, 1024, |face| mesh.face_normal(face));
        let vertex_normals = if mesh.smooth { mesh.vertex_normals() } else { Vec::new() };
        let split_normals = split_normals(&mesh, &corner_triangles);
        let closed = !mesh.faces.is_empty() && kition_scene_model::modifiers::boundary_edges(&mesh).is_empty();
        Self {
            bounds: mesh.bounds(Mat4::IDENTITY),
            mesh,
            triangles,
            triangle_uvs,
            face_normals,
            vertex_normals,
            split_normals,
            closed,
            edges: std::sync::OnceLock::new(),
            parts: std::sync::OnceLock::new(),
            tangents: std::sync::OnceLock::new(),
        }
    }

    /// Prepares a mesh that stands where `earlier` stood. When only its vertices moved (a sculpt
    /// stroke, a grab, a shape key), the topology is kept.
    fn after(earlier: Option<&Prepared>, mesh: Mesh) -> Self {
        match earlier.filter(|earlier| earlier.has_faces_of(&mesh)) {
            Some(earlier) => Self::moved(earlier, mesh),
            None => Self::new(mesh),
        }
    }

    /// Whether `mesh` is this one with its vertices in other places, if anything.
    fn has_faces_of(&self, mesh: &Mesh) -> bool {
        self.mesh.positions.len() == mesh.positions.len()
            && self.mesh.faces == mesh.faces
            && self.mesh.uvs == mesh.uvs
            && self.mesh.loose_edges == mesh.loose_edges
    }

    /// Prepares `mesh`, which has the same faces as `earlier`'s (only vertices moved, as a
    /// sculpt stroke moves them): its triangles, texture coordinates, and closedness are kept,
    /// and only the normals are worked out again.
    pub fn moved(earlier: &Prepared, mesh: Mesh) -> Self {
        let face_normals = parallel::map(&mesh.faces, 1024, |face| mesh.face_normal(face));
        let vertex_normals = if mesh.smooth { mesh.vertex_normals() } else { Vec::new() };
        let split_normals = if mesh.splits_normals() { split_normals(&mesh, &mesh.corner_triangles()) } else { Vec::new() };
        Self {
            triangles: earlier.triangles.clone(),
            triangle_uvs: earlier.triangle_uvs.clone(),
            closed: earlier.closed,
            edges: earlier.edges.clone(),
            parts: earlier.parts.clone(),
            bounds: mesh.bounds(Mat4::IDENTITY),
            mesh,
            face_normals,
            vertex_normals,
            split_normals,
            tangents: std::sync::OnceLock::new(),
        }
    }

    /// Each triangle's corner tangents and bitangent signs, in the same order as `triangles`
    /// (empty when the mesh has no texture coordinates).
    pub fn triangle_tangents(&self) -> &[[Vec4; 3]] {
        if self.tangents.get().is_none() {
            // Not under the lock, as for the parts of a shadow.
            let made = self.make_tangents();
            return self.tangents.get_or_init(|| made);
        }
        self.tangents.get().map_or(&[], Vec::as_slice)
    }

    fn make_tangents(&self) -> Vec<[Vec4; 3]> {
        let corners = kition_scene_model::tangents::corner_tangents(&self.mesh);
        if corners.is_empty() {
            return Vec::new();
        }
        parallel::map(&self.mesh.corner_triangles(), GRAIN, |(triangle, face)| {
            triangle.map(|corner| corners.get(*face as usize).and_then(|list| list.get(corner as usize)).copied().unwrap_or(Vec4::ZERO))
        })
    }
}

/// The corner normals of `triangles` (corners as positions within their face), when the mesh
/// splits them; empty otherwise.
fn split_normals(mesh: &Mesh, triangles: &[([u32; 3], u32)]) -> Vec<[Vec3; 3]> {
    if !mesh.splits_normals() {
        return Vec::new();
    }
    let corners = mesh.corner_normals();
    parallel::map(triangles, GRAIN, |(triangle, face)| {
        let normals = corners.get(*face as usize);
        triangle.map(|corner| normals.and_then(|list| list.get(corner as usize)).copied().unwrap_or(Vec3::Z))
    })
}

/// What a prepared world image was made from: the image or the shader group, and the strength and
/// turn bits.
type EnvironmentKey = (Sky, u32, u32);

/// What gives the light from each direction.
#[derive(Debug, PartialEq)]
enum Sky {
    /// An image, by its hash.
    Image(String),
    /// A shader group, and the time it was worked out for when it reads the time.
    Surface(Box<kition_scene_model::node_tree::NodeGroup>, crate::nodes::Moment),
}

impl Sky {
    fn of(scene: &Scene) -> Option<Self> {
        match scene.world.surface.and_then(|id| scene.node_group(id)) {
            Some(group) => Some(Self::Surface(Box::new(group.clone()), crate::nodes::moment(scene, group))),
            None => scene.world.image.clone().map(Self::Image),
        }
    }
}

/// Prepared meshes by object, each with the key of what it was made from.
#[derive(Debug, Default)]
pub struct MeshCache {
    entries: HashMap<Id, (u64, Arc<Prepared>)>,
    /// How much there is of objects that nothing has needed the one mesh of.
    extents: HashMap<Id, (u64, Extent)>,
    /// One world-space hierarchy. Materials and lights belong to the current frame.
    pub(crate) reflections: Option<Arc<crate::local::Geometry>>,
    /// The same for what is see-through.
    pub(crate) veils: Option<Arc<crate::local::Geometry>>,
    /// Decoded images.
    pub textures: crate::texture::TextureCache,
    /// One projection per active light, keyed by the casters and projection geometry.
    pub(crate) shadows: HashMap<Id, (u64, Arc<crate::shadow::ShadowMap>)>,
    /// The finer maps near the camera of each sun in the last camera render, with their keys.
    pub(crate) near_shadows: HashMap<Id, Vec<(u64, Arc<crate::shadow::Face>)>>,
    /// The materials' shader groups, compiled.
    pub(crate) programs: crate::nodes::Programs,
    /// The world image prepared for lighting, with the image, strength, and turn it was made with.
    environment: Option<(EnvironmentKey, Option<Arc<crate::environment::Environment>>)>,
}

/// An object's mesh after its modifiers, prepared. Objects that draw one mesh as it is share it.
fn prepare(scene: &Scene, object: &Object, earlier: Option<&Prepared>) -> Option<Arc<Prepared>> {
    let shared = object.plain_mesh(scene);
    if let Some(known) = shared.and_then(SharedMesh::kept) {
        return Some(known);
    }
    let mesh = object.evaluated_mesh(scene)?;
    // One that was moved keeps how its faces were cut, so it is not what the others would make.
    let afresh = !earlier.is_some_and(|earlier| earlier.has_faces_of(&mesh));
    let prepared = Arc::new(if afresh { Prepared::new(mesh) } else { Prepared::after(earlier, mesh) });
    if let Some(shared) = shared.filter(|_| afresh) {
        shared.keep(&prepared);
    }
    Some(prepared)
}

impl MeshCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// What [`MeshCache::get`] gives for each of `objects` with its modifiers. Meshes that
    /// changed are prepared side by side.
    pub fn get_all(&mut self, scene: &Scene, objects: &[&Object]) -> Vec<Option<Arc<Prepared>>> {
        let entries = &self.entries;
        let get = |object: &&Object| {
            let key = object.has_geometry().then(|| object.evaluation_key(scene))?;
            let earlier = entries.get(&object.id);
            if let Some((_, prepared)) = earlier.filter(|(stored, _)| *stored == key) {
                return Some((key, Arc::clone(prepared)));
            }
            Some((key, prepare(scene, object, earlier.map(|(_, prepared)| prepared.as_ref()))?))
        };
        // Of the objects that share a mesh one goes before the others, which find it done.
        let mut meshes = HashSet::new();
        let leads = objects.iter().map(|object| object.plain_mesh(scene).is_none_or(|mesh| meshes.insert(std::ptr::from_ref::<Mesh>(mesh))));
        let leads: Vec<bool> = leads.collect();
        let part =
            |lead: bool| -> Vec<&Object> { objects.iter().zip(&leads).filter(|(_, leads)| **leads == lead).map(|(object, _)| *object).collect() };
        let mut first = parallel::map(&part(true), 1, get).into_iter();
        let mut others = parallel::map(&part(false), 16, get).into_iter();
        let made: Vec<_> = leads.iter().map(|lead| if *lead { first.next() } else { others.next() }.flatten()).collect();
        for (object, made) in objects.iter().zip(&made) {
            if let Some(made) = made {
                self.entries.insert(object.id, made.clone());
            }
        }
        made.into_iter().map(|made| Some(made?.1)).collect()
    }

    /// The object's mesh after its modifiers (or, with `raw`, the mesh being edited without
    /// them), prepared; `None` for objects that are not meshes.
    pub fn get(&mut self, scene: &Scene, object: &Object, raw: bool) -> Option<Arc<Prepared>> {
        // Curves and texts draw the meshes they make; edit mode's raw mesh is a mesh object's.
        if raw {
            object.mesh()?;
        } else if !object.has_geometry() {
            return None;
        }
        let key = if raw { raw_key(object) } else { object.evaluation_key(scene) };
        if let Some((stored, prepared)) = self.entries.get(&object.id)
            && *stored == key
        {
            return Some(Arc::clone(prepared));
        }
        let earlier = self.entries.get(&object.id).map(|(_, earlier)| earlier.as_ref());
        let prepared = if raw { Arc::new(Prepared::after(earlier, object.mesh().cloned()?)) } else { prepare(scene, object, earlier)? };
        self.entries.insert(object.id, (key, Arc::clone(&prepared)));
        Some(prepared)
    }

    /// How much there is of the object after its modifiers. What instances many meshes is not made
    /// into one for that. `None` for objects that are not meshes.
    pub fn extent(&mut self, scene: &Scene, object: &Object) -> Option<Extent> {
        if object.mesh().is_none() || object.modifiers.is_empty() {
            return self.get(scene, object, false).map(|prepared| prepared.extent());
        }
        let key = object.evaluation_key(scene);
        if let Some((_, prepared)) = self.entries.get(&object.id).filter(|(stored, _)| *stored == key) {
            return Some(prepared.extent());
        }
        if let Some((_, extent)) = self.extents.get(&object.id).filter(|(stored, _)| *stored == key) {
            return Some(*extent);
        }
        let Some(extent) = kition_scene_model::placements::extent(scene, object) else {
            return self.get(scene, object, false).map(|prepared| prepared.extent());
        };
        self.extents.insert(object.id, (key, extent));
        Some(extent)
    }

    /// `mesh` prepared for object `id` in place of its own (sculpt mode's multiresolution
    /// level), kept while the mesh stays the same.
    pub fn given(&mut self, id: Id, mesh: &kition_scene_model::Mesh) -> Arc<Prepared> {
        let mut hash = Fnv::new();
        hash.word(0x6c76_6c00);
        hash.word(u32::from(mesh.hair_ribbons));
        hash.word(u32::from(mesh.smooth));
        hash.word(mesh.smooth_angle.map_or(u32::MAX, f32::to_bits));
        hash.word(u32::from(mesh.has_own_normals()));
        for point in &mesh.positions {
            for value in point.to_array() {
                hash.word(value.to_bits());
            }
        }
        for face in &mesh.faces {
            hash.word(u32::try_from(face.len()).unwrap_or(u32::MAX));
            for index in face {
                hash.word(*index);
            }
        }
        let key = hash.0;
        if let Some((stored, prepared)) = self.entries.get(&id)
            && *stored == key
            && prepared.mesh.uvs == mesh.uvs
        {
            return Arc::clone(prepared);
        }
        let same_faces = self.entries.get(&id).filter(|(_, earlier)| {
            earlier.mesh.positions.len() == mesh.positions.len() && earlier.mesh.faces == mesh.faces && earlier.mesh.uvs == mesh.uvs
        });
        let prepared = Arc::new(match same_faces {
            Some((_, earlier)) => Prepared::moved(earlier, mesh.clone()),
            None => Prepared::new(mesh.clone()),
        });
        self.entries.insert(id, (key, Arc::clone(&prepared)));
        prepared
    }

    /// The scene's world image ready for lighting (kept while the image, strength, and turn stay).
    pub fn environment(&mut self, scene: &Scene) -> Option<Arc<crate::environment::Environment>> {
        let Some(sky) = Sky::of(scene) else {
            self.environment = None;
            return None;
        };
        let key = (sky, scene.world.strength.to_bits(), scene.world.rotation.to_bits());
        if let Some((stored, environment)) = &self.environment
            && *stored == key
        {
            return environment.clone();
        }
        let environment = crate::environment::Environment::of(scene).map(Arc::new);
        self.environment = Some((key, environment.clone()));
        environment
    }

    /// The key the object's prepared mesh was made from.
    pub fn key(&self, id: Id) -> Option<u64> {
        self.entries.get(&id).map(|(key, _)| *key)
    }

    /// Forgets objects that are no longer in the scene.
    pub fn retain(&mut self, scene: &Scene) {
        self.entries.retain(|id, _| scene.object(*id).is_ok());
        self.extents.retain(|id, _| scene.object(*id).is_ok());
        self.textures.retain(scene);
        self.programs.retain(scene);
    }

    /// How many objects are cached.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// FNV-1a, 64-bit.
pub(crate) struct Fnv(u64);

impl Fnv {
    pub(crate) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn finish(&self) -> u64 {
        self.0
    }

    pub(crate) fn long(&mut self, word: u64) {
        self.bytes(&word.to_le_bytes());
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub(crate) fn word(&mut self, word: u32) {
        self.bytes(&word.to_le_bytes());
    }
}

/// A key of the object's own mesh, as edit mode shows it (without modifiers); evaluated meshes
/// use the model's `Object::evaluation_key`, which also follows the objects modifiers refer to.
fn raw_key(object: &Object) -> u64 {
    let mut hash = Fnv::new();
    hash.word(0x7261_7700);
    if let ObjectData::Mesh(mesh) = &object.data {
        hash.long(mesh.content_key());
    }
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_scene_model::{Modifier, ModifierKind};

    #[test]
    fn the_cache_follows_changes() {
        let mut scene = Scene::starter();
        let cube = scene.object_named("Cube").map(|object| object.id).unwrap();
        let mut cache = MeshCache::new();
        let first = cache.get(&scene, scene.object(cube).unwrap(), false).unwrap();
        let again = cache.get(&scene, scene.object(cube).unwrap(), false).unwrap();
        assert!(Arc::ptr_eq(&first, &again), "unchanged objects are not prepared again");
        scene.object_mut(cube).unwrap().modifiers.push(Modifier::new(ModifierKind::Subdivision { levels: 1 }));
        let changed = cache.get(&scene, scene.object(cube).unwrap(), false).unwrap();
        assert_eq!(changed.mesh.faces.len(), 24);
        let raw = cache.get(&scene, scene.object(cube).unwrap(), true).unwrap();
        assert_eq!(raw.mesh.faces.len(), 6);
        scene.remove_objects(&[cube]).unwrap();
        cache.retain(&scene);
        assert!(cache.is_empty());
    }

    #[test]
    fn objects_that_draw_one_mesh_as_it_is_share_what_is_prepared_of_it() {
        let mut scene = Scene::starter();
        let cube = scene.object_named("Cube").map(|object| object.id).unwrap();
        let data = scene.object(cube).unwrap().data.clone();
        let copies: Vec<Id> = (0..5).map(|index| scene.add_object(&format!("Copy {index}"), data.clone())).collect();
        scene.object_mut(copies[1]).unwrap().modifiers.push(Modifier::new(ModifierKind::Subdivision { levels: 1 }));
        // Another mesh that is only equal to it.
        scene.object_mut(copies[2]).unwrap().mesh_mut().unwrap().smooth = false;
        let get = |cache: &mut MeshCache, scene: &Scene| -> Vec<Arc<Prepared>> {
            let objects: Vec<&Object> = std::iter::once(&cube).chain(&copies).map(|id| scene.object(*id).unwrap()).collect();
            cache.get_all(scene, &objects).into_iter().map(Option::unwrap).collect()
        };
        let mut cache = MeshCache::new();
        let first = get(&mut cache, &scene);
        let same = |all: &[Arc<Prepared>]| all.iter().map(|one| Arc::ptr_eq(&all[0], one)).collect::<Vec<_>>();
        assert_eq!(same(&first), [true, true, false, false, true, true]);
        assert_eq!(first[2].mesh.faces.len(), 24);
        assert_eq!(first[3].mesh, first[0].mesh);
        // One by one it is the same, and so in another cache while the first has it.
        let mut other = MeshCache::new();
        assert!(Arc::ptr_eq(&first[0], &other.get(&scene, scene.object(copies[4]).unwrap(), false).unwrap()));
        // What changes is that object's alone.
        scene.object_mut(copies[0]).unwrap().mesh_mut().unwrap().positions[0].x += 1.0;
        let then = get(&mut cache, &scene);
        assert_eq!(same(&then), [true, false, false, false, true, true]);
        assert!(Arc::ptr_eq(&then[0], &first[0]) && then[1].mesh.positions != first[1].mesh.positions);
        // Nothing is kept that nobody holds.
        drop((cache, other, first, then));
        let ObjectData::Mesh(mesh) = &scene.object(cube).unwrap().data else { panic!("a mesh") };
        assert!(mesh.kept::<Prepared>().is_none());
    }

    #[test]
    fn a_mesh_that_moved_is_not_what_the_others_would_make() {
        // A plate whose corner goes in: it is cut along the other diagonal then.
        let far = Vec3::new(1.0, 1.0, 0.0);
        let plate = |corner: Vec3| Mesh { positions: vec![Vec3::ZERO, corner, far, Vec3::Y], faces: vec![vec![0, 1, 2, 3]], ..Mesh::default() };
        let (square, dart) = (plate(Vec3::X), plate(Vec3::new(0.3, 0.7, 0.0)));
        assert_ne!(Prepared::new(square.clone()).triangles, Prepared::new(dart.clone()).triangles);
        let mut scene = Scene::default();
        let first = scene.add_object("First", ObjectData::mesh(square));
        let mut cache = MeshCache::new();
        cache.get(&scene, scene.object(first).unwrap(), false).unwrap();
        *scene.object_mut(first).unwrap().mesh_mut().unwrap() = dart.clone();
        let data = scene.object(first).unwrap().data.clone();
        let second = scene.add_object("Second", data);
        let moved = cache.get(&scene, scene.object(first).unwrap(), false).unwrap();
        assert_eq!(moved.mesh, dart);
        let other = cache.get(&scene, scene.object(second).unwrap(), false).unwrap();
        assert_eq!(other.triangles, Prepared::new(dart).triangles);
    }

    #[test]
    fn the_cache_follows_everything_a_mesh_has() {
        use kition_scene_model::uv_sets::UvSet;
        use kition_scene_model::vertex_data::VertexAttribute;
        let mut scene = Scene::starter();
        let cube = scene.object_named("Cube").map(|object| object.id).unwrap();
        let changes: [fn(&mut Mesh); 5] = [
            |mesh| mesh.attributes.push(VertexAttribute { name: "heat".into(), values: vec![Vec4::ONE; mesh.positions.len()] }),
            |mesh| mesh.attributes[0].values[3].x = 0.5,
            |mesh| mesh.attributes[0].name = "cold".into(),
            |mesh| mesh.uv_sets.push(UvSet::new("second", &mesh.faces, mesh.uvs.iter().flatten().copied().collect()).unwrap()),
            |mesh| mesh.uv_sets[0].name = "third".into(),
        ];
        for raw in [false, true] {
            let mut cache = MeshCache::new();
            for (number, change) in changes.into_iter().enumerate() {
                cache.get(&scene, scene.object(cube).unwrap(), raw).unwrap();
                change(scene.object_mut(cube).unwrap().mesh_mut().unwrap());
                let object = scene.object(cube).unwrap();
                assert_eq!(&cache.get(&scene, object, raw).unwrap().mesh, object.mesh().unwrap(), "{number}, raw: {raw}");
            }
            let mesh = scene.object_mut(cube).unwrap().mesh_mut().unwrap();
            (mesh.attributes, mesh.uv_sets) = (Vec::new(), Vec::new());
        }
    }

    #[test]
    fn the_cache_follows_texture_coordinates() {
        let mut scene = Scene::starter();
        let cube = scene.object_named("Cube").map(|object| object.id).unwrap();
        // As objects are drawn, and as edit mode draws the mesh being edited.
        for raw in [false, true] {
            let mut cache = MeshCache::new();
            let first = cache.get(&scene, scene.object(cube).unwrap(), raw).unwrap();
            for corner in scene.object_mut(cube).unwrap().mesh_mut().unwrap().uvs.iter_mut().flatten() {
                *corner *= 2.0;
            }
            let moved = cache.get(&scene, scene.object(cube).unwrap(), raw).unwrap();
            assert_ne!(moved.triangle_uvs, first.triangle_uvs, "raw: {raw}");
            assert_eq!(moved.triangle_uvs, Prepared::new(scene.object(cube).unwrap().mesh().unwrap().clone()).triangle_uvs, "raw: {raw}");
        }
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;
    use crate::{RenderOptions, render_camera_passes};
    use kition_scene_model::{Light, LightKind, ObjectData};

    #[test]
    fn changing_one_lamp_only_invalidates_its_own_projection() {
        let mut scene = Scene::starter();
        scene.render.width = 64;
        scene.render.height = 36;
        let first = scene.object_named("Light").unwrap().id;
        let second = scene.add_object("Rim", ObjectData::Light(Light::new(LightKind::Spot)));
        scene.object_mut(second).unwrap().location.z = 5.0;
        let mut cache = MeshCache::new();
        let options = RenderOptions { samples: 1, shadows: true, ambient_occlusion: false };
        let draw = |scene: &Scene, cache: &mut MeshCache| {
            render_camera_passes(scene, &options, cache).unwrap();
            (Arc::clone(&cache.shadows[&first].1), Arc::clone(&cache.shadows[&second].1))
        };
        let (a, b) = draw(&scene, &mut cache);
        if let ObjectData::Light(light) = &mut scene.object_mut(first).unwrap().data {
            light.color = Vec3::new(0.7, 0.2, 0.1);
            light.power *= 0.5;
        }
        scene.object_mut(second).unwrap().location.y += 1.0;
        let (c, d) = draw(&scene, &mut cache);
        assert!(Arc::ptr_eq(&a, &c));
        assert!(!Arc::ptr_eq(&b, &d));
        scene.object_mut(second).unwrap().hidden = true;
        render_camera_passes(&scene, &options, &mut cache).unwrap();
        assert!(!cache.shadows.contains_key(&second));
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod reflection_tests {
    use super::*;
    use crate::{RenderOptions, render_camera_passes};
    use kition_scene_model::{AlphaMode, Modifier, ModifierKind};

    #[test]
    fn camera_and_material_edits_reuse_geometry_but_caster_edits_do_not() {
        let mut scene = Scene::starter();
        scene.render.width = 80;
        scene.render.height = 45;
        let cube = scene.object_named("Cube").unwrap().id;
        let camera = scene.camera.unwrap();
        let metal = scene.add_material("Metal");
        scene.object_mut(cube).unwrap().material = Some(metal);
        let m = scene.material_mut(metal).unwrap();
        m.metallic = 1.0;
        m.roughness = 0.21;
        let mut cache = MeshCache::new();
        let options = RenderOptions { samples: 2, shadows: false, ambient_occlusion: false };
        let draw = |scene: &Scene, cache: &mut MeshCache| {
            let warm = render_camera_passes(scene, &options, cache).unwrap();
            let cold = render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap();
            assert_eq!(warm.color, cold.color);
            cache.reflections.clone()
        };
        let first = draw(&scene, &mut cache).unwrap();
        scene.object_mut(camera).unwrap().location.x += 0.4;
        scene.material_mut(metal).unwrap().roughness = 0.14;
        assert!(Arc::ptr_eq(&first, &draw(&scene, &mut cache).unwrap()));
        scene.object_mut(cube).unwrap().location.x += 1.0;
        let moved = draw(&scene, &mut cache).unwrap();
        assert!(!Arc::ptr_eq(&first, &moved));
        scene.object_mut(cube).unwrap().modifiers.push(Modifier::new(ModifierKind::Subdivision { levels: 1 }));
        assert!(!Arc::ptr_eq(&moved, &draw(&scene, &mut cache).unwrap()));
        scene.material_mut(metal).unwrap().alpha_mode = AlphaMode::Blend;
        assert!(draw(&scene, &mut cache).is_none());
        scene.material_mut(metal).unwrap().alpha_mode = AlphaMode::Opaque;
        assert!(draw(&scene, &mut cache).is_some());
        scene.object_mut(cube).unwrap().hidden = true;
        assert!(draw(&scene, &mut cache).is_none());
    }

    #[test]
    fn a_moving_object_leaves_the_hierarchy_of_the_still_ones_in_place() {
        use kition_scene_model::{ObjectData, Primitive};
        let mut scene = Scene::starter();
        (scene.render.width, scene.render.height) = (80, 45);
        let cube = scene.object_named("Cube").unwrap().id;
        let metal = scene.add_material("Metal");
        scene.object_mut(cube).unwrap().material = Some(metal);
        let finish = scene.material_mut(metal).unwrap();
        (finish.metallic, finish.roughness) = (1.0, 0.1);
        let ground =
            scene.add_object("Ground", ObjectData::mesh(Primitive::Grid { size: 12.0, x_subdivisions: 20, y_subdivisions: 20 }.build().unwrap()));
        scene.object_mut(ground).unwrap().location.z = -1.1;
        let ball = scene.add_object("Ball", ObjectData::mesh(Primitive::Cube { size: 0.6 }.build().unwrap()));
        let options = RenderOptions { samples: 1, shadows: false, ambient_occlusion: false };
        let mut cache = MeshCache::new();
        let mut draw = |scene: &Scene| {
            let warm = render_camera_passes(scene, &options, &mut cache).unwrap();
            assert_eq!(warm.color, render_camera_passes(scene, &options, &mut MeshCache::new()).unwrap().color);
            (cache.reflections.as_ref().unwrap().still(), warm.color)
        };
        let mut seen: Vec<Vec<[f32; 4]>> = Vec::new();
        let mut still = Vec::new();
        for x in 0..5 {
            scene.object_mut(ball).unwrap().location = kition_scene_model::glam::Vec3::new(1.8, 0.4 * x as f32 - 1.0, 0.2);
            let (tree, picture) = draw(&scene);
            still.push(tree);
            assert!(!seen.contains(&picture), "the ball and its reflection move");
            seen.push(picture);
        }
        // The first picture cannot know what will move. From the second on only the ball is new.
        assert!(!Arc::ptr_eq(&still[0], &still[1]));
        assert!(still[2..].iter().all(|tree| Arc::ptr_eq(tree, &still[1])));
        // Without the ball the still part stays, and so it does when the ball is back.
        scene.object_mut(ball).unwrap().hidden = true;
        assert!(Arc::ptr_eq(&draw(&scene).0, &still[1]));
        scene.object_mut(ball).unwrap().hidden = false;
        assert!(Arc::ptr_eq(&draw(&scene).0, &still[1]));
        // When what stood still moves, it cannot stay in it.
        scene.object_mut(ground).unwrap().location.z -= 0.2;
        assert!(!Arc::ptr_eq(&draw(&scene).0, &still[1]));
    }
}
