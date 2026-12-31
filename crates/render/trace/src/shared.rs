//! Meshes that stand in many places (a forest of a few firs): the triangles and their hierarchy
//! are kept once, in the mesh's own space, and a ray is taken into that space at each place. A
//! hierarchy over the places finds the ones on a ray's way.
//!
//! A triangle of a place has a number of its own past the world's other triangles, so that a hit
//! says which place it is in: the place's `first` and the triangle's number in the mesh.

use std::borrow::Cow;
use std::collections::HashMap;

use glam::{Affine3A, Mat3, Mat4, Vec3};
use kition_scene_model::{Id, Object, Scene, SharedMesh};

use crate::bvh::{BoxBvh, Bvh, Hit, Triangle};
use crate::{Shading, World};

/// How many faces sharing a mesh has to save before it is worth a hierarchy of its own: rays
/// find a mesh that is laid out in the world faster.
const WORTH: usize = 20_000;

/// A mesh's triangles in its own space.
#[derive(Debug)]
pub struct Form {
    bvh: Bvh,
    shading: Vec<Shading>,
}

impl Form {
    pub fn new(triangles: Vec<Triangle>, shading: Vec<Shading>) -> Self {
        Self { bvh: Bvh::build(triangles), shading }
    }
}

/// Where a form stands.
#[derive(Debug)]
struct Place {
    /// The number of its first triangle in the world.
    first: u32,
    form: usize,
    inverse: Affine3A,
    /// Turns normals into the world, and directions along the surface.
    normal: Mat3,
    turn: Mat3,
    mirrored: bool,
    material: u32,
    object: u32,
}

/// The forms and the places they stand in.
#[derive(Debug, Default)]
pub struct Shared {
    forms: Vec<Form>,
    places: Vec<Place>,
    bounds: Vec<(Vec3, Vec3)>,
    tree: BoxBvh,
}

impl Shared {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Keeps a form, and answers its number.
    pub fn keep(&mut self, form: Form) -> usize {
        self.forms.push(form);
        self.forms.len() - 1
    }

    /// Puts form `form` where `world` says.
    pub fn place(&mut self, form: usize, world: Mat4, material: u32, object: u32) {
        let Some((min, max)) = self.forms.get(form).and_then(|form| form.bvh.bounds()) else { return };
        let corners = (0..8).map(|corner| {
            let pick = |axis: usize| if corner >> axis & 1 == 0 { min[axis] } else { max[axis] };
            world.transform_point3(Vec3::new(pick(0), pick(1), pick(2)))
        });
        let (low, high) = corners.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), corner| (low.min(corner), high.max(corner)));
        self.bounds.push((low, high));
        self.places.push(Place {
            first: 0,
            form,
            inverse: Affine3A::from_mat4(world.inverse()),
            normal: Mat3::from_mat4(world).inverse().transpose(),
            turn: Mat3::from_mat4(world),
            mirrored: world.determinant() < 0.0,
            material,
            object,
        });
    }

    /// Numbers the places' triangles from `first`, and builds the hierarchy over the places.
    /// Answers the first number past them, or `None` when there are more than numbers.
    pub fn finish(&mut self, first: usize) -> Option<u32> {
        let mut next = u32::try_from(first).ok()?;
        for place in &mut self.places {
            place.first = next;
            let count = self.forms.get(place.form).map_or(0, |form| form.shading.len());
            next = next.checked_add(u32::try_from(count).ok()?)?;
        }
        self.tree = BoxBvh::build(&std::mem::take(&mut self.bounds));
        Some(next)
    }

    /// The nearest hit nearer than `far`, or with `any`, the first one found.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool) -> Option<Hit> {
        self.tree.intersect(origin, direction, far, any, |index, far| {
            let place = self.places.get(index as usize)?;
            // The direction keeps its length in the mesh's space, so distances stay the world's.
            let (from, along) = (place.inverse.transform_point3(origin), place.inverse.transform_vector3(direction));
            let hit = self.forms.get(place.form)?.bvh.intersect(from, along, 0.0, far, any)?;
            Some(Hit { triangle: hit.triangle + place.first, ..hit })
        })
    }

    /// The place triangle `index` of the world is in, its form there, and its number in that.
    fn find(&self, index: u32) -> Option<(&Place, &Form, u32)> {
        let place = self.places.get(self.places.partition_point(|place| place.first <= index).checked_sub(1)?)?;
        Some((place, self.forms.get(place.form)?, index - place.first))
    }

    /// The ways along the first and the second side of triangle `index` of the world, where it
    /// stands.
    pub fn sides(&self, index: u32) -> Option<[Vec3; 2]> {
        let (place, form, number) = self.find(index)?;
        let triangle = form.bvh.triangle(number)?;
        Some([place.turn * triangle.edge1, place.turn * triangle.edge2])
    }

    /// What triangle `index` of the world is shaded with, where it stands.
    fn shading(&self, index: u32) -> Option<Shading> {
        let (place, form, number) = self.find(index)?;
        let kept = form.shading.get(number as usize)?;
        let turned = |normal: Vec3| (place.normal * normal).normalize_or_zero();
        let sign = if place.mirrored { -1.0 } else { 1.0 };
        Some(Shading {
            normals: kept.normals.map(turned),
            tangents: kept
                .tangents
                .map(|corners| corners.map(|tangent| (place.turn * tangent.truncate()).normalize_or_zero().extend(tangent.w * sign))),
            geometric: turned(kept.geometric),
            material: place.material,
            object: place.object,
            ..*kept
        })
    }
}

impl World {
    /// What triangle `index` is shaded with.
    pub(crate) fn shading_of(&self, index: u32) -> Option<Cow<'_, Shading>> {
        match self.shading.get(index as usize) {
            Some(data) => Some(Cow::Borrowed(data)),
            None if self.strands.has(index) => self.strands.shading(index).map(Cow::Owned),
            None => self.shared.shading(index).map(Cow::Owned),
        }
    }
}

/// The mesh an object draws, when nothing changes it on the way.
fn unchanged<'a>(object: &'a Object, scene: &Scene) -> Option<&'a SharedMesh> {
    let kition_scene_model::ObjectData::Mesh(mesh) = &object.data else { return None };
    (object.placed.is_none()
        && !object.modifiers.iter().any(|modifier| modifier.enabled)
        && mesh.shape_keys.is_empty()
        && scene.simulated_cloth(object.id).is_none())
    .then_some(mesh)
}

/// Whether `object` of `scene` is the same, in the same place, as `other` of `at` (the scene at
/// another time).
pub fn rests(object: &Object, scene: &Scene, other: Option<&Object>, at: &Scene) -> bool {
    other.filter(|other| other.id == object.id).is_some_and(|other| {
        let same = |a: Option<&SharedMesh>, b: Option<&SharedMesh>| a.zip(b).is_some_and(|(a, b)| a.shares(b));
        same(unchanged(object, scene), unchanged(other, at)) && scene.world_matrix(object.id).ok() == at.world_matrix(other.id).ok()
    })
}

/// The visible objects that draw one mesh many of them have, by the number of that mesh.
pub fn alike(scene: &Scene) -> HashMap<Id, usize> {
    let mut kinds: Vec<(&SharedMesh, Vec<Id>)> = Vec::new();
    let mut by_size: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for object in scene.objects.iter().filter(|object| !object.hidden) {
        let Some(mesh) = unchanged(object, scene) else { continue };
        let known = by_size.entry((mesh.faces.len(), mesh.positions.len())).or_default();
        match known.iter().find(|kind| kinds.get(**kind).is_some_and(|(first, _)| first.shares(mesh))) {
            Some(kind) => {
                if let Some((_, users)) = kinds.get_mut(*kind) {
                    users.push(object.id);
                }
            }
            None => {
                known.push(kinds.len());
                kinds.push((mesh, vec![object.id]));
            }
        }
    }
    kinds
        .into_iter()
        .enumerate()
        .filter(|(_, (mesh, users))| (mesh.faces.len() + mesh.loose_edges.len()).saturating_mul(users.len().saturating_sub(1)) >= WORTH)
        .flat_map(|(kind, (_, users))| users.into_iter().map(move |id| (id, kind)))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{TraceOptions, Tracer};
    use kition_scene_model::{Camera, ObjectData, Primitive};

    /// Twelve balls, turned, squashed and mirrored, over a floor: of one mesh, or each with its own.
    fn balls(shared: bool) -> Scene {
        let mut scene = Scene::empty();
        (scene.render.width, scene.render.height) = (48, 48);
        scene.world.color = Vec3::ONE;
        scene.add_object("Floor", ObjectData::mesh(Primitive::Plane { size: 20.0 }.build().unwrap()));
        let mut mesh = Primitive::UvSphere { segments: 64, rings: 32, radius: 0.5 }.build().unwrap();
        mesh.smooth = true;
        let one = ObjectData::mesh(mesh.clone());
        for index in 0..12u8 {
            let ball = scene.add_object("Ball", if shared { one.clone() } else { ObjectData::mesh(mesh.clone()) });
            let object = scene.object_mut(ball).unwrap();
            let (x, y) = (f32::from(index % 4), f32::from(index / 4));
            object.location = Vec3::new(x - 1.5, y - 1.0, 0.4);
            object.rotation = Vec3::new(20.0 * x, 35.0 * y, 0.0);
            object.scale = Vec3::new(if index % 2 == 0 { 1.0 } else { -1.0 }, 0.6 + 0.2 * y, 0.8);
        }
        let camera = scene.add_object("Camera", ObjectData::Camera(Camera { orthographic: true, ortho_scale: 5.0, ..Camera::default() }));
        scene.object_mut(camera).unwrap().location = Vec3::new(0.0, 0.0, 10.0);
        scene.camera = Some(camera);
        scene
    }

    #[test]
    fn a_mesh_in_many_places_looks_as_if_each_had_its_own() {
        let (shared, own) = (balls(true), balls(false));
        assert_eq!((alike(&shared).len(), alike(&own).len()), (12, 0));
        let picture = |scene: &Scene| {
            let mut tracer = Tracer::new(scene, TraceOptions { samples: 32, bounces: 2, ..Default::default() }).unwrap();
            tracer.finish();
            tracer.linear()
        };
        let (shared, own) = (picture(&shared), picture(&own));
        let apart = shared.iter().zip(&own).map(|(a, b)| (*a - *b).abs().max_element()).sum::<f32>() / own.len() as f32;
        let bright = own.iter().map(|pixel| pixel.max_element()).sum::<f32>() / own.len() as f32;
        // The same rays meet the same surfaces, but for the last digits of where.
        assert!(bright > 0.1 && apart < bright * 0.002, "{apart} apart, {bright} bright");
    }
}
