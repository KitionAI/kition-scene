//! Nearby specular and diffuse reflections for the fast camera.
//! The secondary surface uses the same lights, textures and shadow maps as the
//! image. Its own reflections stop at the world, bounding work per sample.

mod bounce;
mod satin;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::parallel::{self, GRAIN};
use kition_scene_model::{Id, Object, Scene};
use kition_scene_shader::{Brush, Space};

use crate::bvh::{BoxBvh, Bvh, Hit, Triangle};
use crate::{Around, Fragment, Lights, LitBy, MeshCache, Prepared, Projector, Room, Studio, Surface, SurfacePoint, Terms};

// Bound transient acceleration data, more tightly in the web worker's 4 GiB. A larger
// scene uses the filtered world throughout, never a partial set of possible occluders.
const MAX_TRIANGLES: usize = if cfg!(target_pointer_width = "64") { 33_554_432 } else { 524_288 };
/// The most pixels of one mesh whose rays are kept.
pub(super) const MOST_EVENED: usize = satin::MAX_PIXELS;
pub(super) const MIN_METAL: f32 = 0.18;
pub(super) const MAX_ROUGHNESS: f32 = 0.42;
/// The see-through surfaces lit along one ray. What is left over shows what stands behind them all.
const MAX_VEILS: usize = 8;

struct Source {
    id: Id,
    /// Its place among the picture's meshes.
    index: u32,
    prepared: Arc<Prepared>,
    world: Mat4,
    normals: Mat3,
    surface: Surface,
    brush: Option<Box<(Brush, Space)>>,
}

struct Contact<'a> {
    id: Id,
    fragment: Fragment,
    point: SurfacePoint,
    distance: f32,
    /// How much of what is behind it the surface covers.
    cover: f32,
    brush: Option<&'a (Brush, Space)>,
}

/// A mesh and where it stands. A weak reference distinguishes replacements of the
/// same mesh without keeping old vertex data alive.
type Placed = (Weak<Prepared>, Mat4);

/// Some of the scene's meshes in one hierarchy. Each triangle names its mesh and its place in it.
#[derive(Debug)]
pub struct Tree {
    meshes: Vec<Placed>,
    triangles: Bvh,
    indices: Vec<(u32, u32)>,
}

impl Tree {
    /// The hierarchy, whose triangles are numbered as [`Tree::names`] lists them.
    pub fn triangles(&self) -> &Bvh {
        &self.triangles
    }

    /// The mesh that each triangle is of, and its number there.
    pub fn names(&self) -> &[(u32, u32)] {
        &self.indices
    }

    fn build(layout: &[Placed], sources: &[Source], slots: &[u32]) -> Option<Self> {
        let count = size(sources, slots);
        let named: Vec<_> =
            (0u32..).zip(slots).map(|(mesh, &slot)| Some((mesh, layout.get(slot as usize)?, sources.get(slot as usize)?))).collect::<Option<_>>()?;
        let meshes = named.iter().map(|(_, placed, _)| (*placed).clone()).collect();
        let parts = parallel::map(&named, 1, |(mesh, placed, source)| {
            standing(&source.prepared, placed.1).into_iter().map(|(triangle, index)| (triangle, (*mesh, index))).collect::<Vec<_>>()
        });
        let mut triangles = Vec::with_capacity(count);
        let mut indices = Vec::with_capacity(count);
        for (triangle, index) in parts.into_iter().flatten() {
            triangles.push(triangle);
            indices.push(index);
        }
        (!triangles.is_empty()).then(|| Self { meshes, triangles: Bvh::build(triangles), indices })
    }
}

/// The triangles of a mesh at `world`, each with its number there.
fn standing(prepared: &Prepared, world: Mat4) -> Vec<(Triangle, u32)> {
    let points = parallel::map(&prepared.mesh.positions, GRAIN, |point| world.transform_point3(*point));
    let position = |i: u32| points.get(i as usize).copied().filter(|p| p.is_finite());
    let numbered = (0u32..).zip(&prepared.triangles);
    numbered.filter_map(|(index, ([a, b, c], _))| Some((Triangle::new(position(*a)?, position(*b)?, position(*c)?), index))).collect()
}

/// Meshes that stand in many places. Each has one hierarchy, in its own space, and what a ray looks
/// through first is a hierarchy of the boxes around the places.
struct Crowd {
    boxes: BoxBvh,
    meshes: Vec<(Bvh, Vec<u32>)>,
    /// The mesh in each place, and the way from the world into its own space.
    places: Vec<(u32, Mat4)>,
    /// The source of the first place: the others follow.
    first: u32,
}

impl Crowd {
    /// Those of `sources` from the `first` on.
    fn build(sources: &[Source], first: usize) -> Option<Self> {
        let sources = sources.get(first..).filter(|sources| !sources.is_empty())?;
        let mut slots: HashMap<*const Prepared, u32> = HashMap::new();
        let mut distinct = Vec::new();
        let mut places = Vec::with_capacity(sources.len());
        for source in sources {
            let slot = *slots.entry(Arc::as_ptr(&source.prepared)).or_insert_with(|| {
                distinct.push(&source.prepared);
                distinct.len() as u32 - 1
            });
            places.push((slot, source.world.inverse()));
        }
        let meshes = parallel::map(&distinct, 1, |prepared| {
            let (triangles, names) = standing(prepared, Mat4::IDENTITY).into_iter().unzip();
            (Bvh::build(triangles), names)
        });
        let boxes = parallel::map(sources, 64, |source| {
            let bounds = source.prepared.mesh.bounds(source.world);
            (bounds.min, bounds.max)
        });
        Some(Self { boxes: BoxBvh::build(&boxes), meshes, places, first: first as u32 })
    }

    /// The nearest hit in (`near`, `far`), with its source and the triangle in that source's mesh.
    fn hit(&self, origin: Vec3, direction: Vec3, near: f32, far: f32) -> Option<(Hit, u32, u32)> {
        let mut nearest = None;
        self.boxes.intersect(origin, direction, far, false, |place, far| {
            let (mesh, inward) = self.places.get(place as usize)?;
            let (tree, names) = self.meshes.get(*mesh as usize)?;
            // As long as in the world: distances stay what they are.
            let hit = tree.intersect(inward.transform_point3(origin), inward.transform_vector3(direction), near, far, false)?;
            nearest = Some((hit, self.first + place, *names.get(hit.triangle as usize)?));
            Some(hit)
        });
        nearest
    }
}

/// Whether a hierarchy over meshes of these many triangles each stays within its bound.
fn fits(meshes: impl IntoIterator<Item = usize>) -> bool {
    meshes.into_iter().try_fold(0usize, usize::checked_add).is_some_and(|count| (1..=MAX_TRIANGLES).contains(&count))
}

/// The triangles of the sources at `slots`.
fn size(sources: &[Source], slots: &[u32]) -> usize {
    slots.iter().filter_map(|slot| sources.get(*slot as usize)).map(|source| source.prepared.triangles.len()).sum()
}

/// A tree, and which source each of its meshes is in this picture.
#[derive(Debug)]
struct Part {
    tree: Arc<Tree>,
    slots: Vec<u32>,
}

/// Every mesh a ray can meet. What stands still from one picture to the next keeps its
/// hierarchy, so in a movie only what moves is sorted again.
#[derive(Debug)]
pub(crate) struct Geometry {
    layout: Vec<Placed>,
    still: Part,
    moving: Option<Part>,
}

impl Geometry {
    fn build(previous: Option<Arc<Self>>, layout: Vec<Placed>, sources: &[Source]) -> Option<Arc<Self>> {
        let same = |(a, x): &Placed, (b, y): &Placed| a.ptr_eq(b) && x == y;
        let Some(previous) = previous else { return Self::sorted(layout, sources, None) };
        if previous.layout.len() == layout.len() && previous.layout.iter().zip(&layout).all(|(a, b)| same(a, b)) {
            return Some(previous);
        }
        let places: HashMap<_, u32> = layout.iter().zip(0u32..).map(|((mesh, _), slot)| (mesh.as_ptr(), slot)).collect();
        let place =
            |placed: &Placed| places.get(&placed.0.as_ptr()).copied().filter(|slot| layout.get(*slot as usize).is_some_and(|now| same(now, placed)));
        // The still part is in place, and the rest is little beside it.
        if let Some(slots) = previous.still.tree.meshes.iter().map(place).collect::<Option<Vec<u32>>>() {
            let rest = others(&slots, layout.len());
            if size(sources, &rest) * 4 <= size(sources, &slots) {
                let tree = Arc::clone(&previous.still.tree);
                drop(previous);
                let moving = Tree::build(&layout, sources, &rest).map(|tree| Part { tree: Arc::new(tree), slots: rest });
                return Some(Arc::new(Self { layout, still: Part { tree, slots }, moving }));
            }
        }
        let mut unchanged: Vec<u32> = previous.layout.iter().filter_map(place).collect();
        unchanged.sort_unstable();
        // Drop the old hierarchy before allocating its replacement.
        drop(previous);
        Self::sorted(layout, sources, Some(unchanged).filter(|slots| !slots.is_empty()))
    }

    /// New hierarchies: one for the sources at `still`, which are all of them by default, and one for the rest.
    fn sorted(layout: Vec<Placed>, sources: &[Source], still: Option<Vec<u32>>) -> Option<Arc<Self>> {
        let slots = still.unwrap_or_else(|| (0u32..).zip(&layout).map(|(slot, _)| slot).collect());
        let rest = others(&slots, layout.len());
        let part = |slots: Vec<u32>| Tree::build(&layout, sources, &slots).map(|tree| Part { tree: Arc::new(tree), slots });
        let (still, moving) = match (part(slots), part(rest)) {
            (Some(still), moving) => (still, moving),
            (None, moving) => (moving?, None),
        };
        Some(Arc::new(Self { layout, still, moving }))
    }

    /// The nearest hit in (`near`, `far`), with its source and the triangle in that source's mesh.
    fn hit(&self, origin: Vec3, direction: Vec3, near: f32, mut far: f32) -> Option<(Hit, u32, u32)> {
        let mut nearest = None;
        for part in std::iter::once(&self.still).chain(&self.moving) {
            let Some(hit) = part.tree.triangles.intersect(origin, direction, near, far, false) else { continue };
            far = hit.distance;
            let &(mesh, triangle) = part.tree.indices.get(hit.triangle as usize)?;
            nearest = Some((hit, *part.slots.get(mesh as usize)?, triangle));
        }
        nearest
    }

    #[cfg(test)]
    pub(crate) fn still(&self) -> Arc<Tree> {
        Arc::clone(&self.still.tree)
    }
}

/// The numbers below `count` that are not in `slots`.
fn others(slots: &[u32], count: usize) -> Vec<u32> {
    let taken: HashSet<u32> = slots.iter().copied().collect();
    (0u32..).take(count).filter(|slot| !taken.contains(slot)).collect()
}

/// Meshes sorted for rays, with their finish in this picture.
struct Group {
    geometry: Option<Arc<Geometry>>,
    crowd: Option<Crowd>,
    sources: Vec<Source>,
}

impl Group {
    /// Those of `sources` that `layout` has, and then a crowd.
    fn build(previous: Option<Arc<Geometry>>, layout: Vec<Placed>, sources: Vec<Source>) -> Option<Self> {
        let crowd = Crowd::build(&sources, layout.len());
        let geometry = Geometry::build(previous, layout, &sources);
        (geometry.is_some() || crowd.is_some()).then_some(Self { geometry, crowd, sources })
    }

    /// The nearest hit in (`near`, `far`), with its source and the triangle in that source's mesh.
    fn hit(&self, origin: Vec3, direction: Vec3, near: f32, far: f32) -> Option<(Hit, u32, u32)> {
        let hit = self.geometry.as_ref().and_then(|geometry| geometry.hit(origin, direction, near, far));
        let far = hit.map_or(far, |(hit, _, _)| hit.distance);
        self.crowd.as_ref().and_then(|crowd| crowd.hit(origin, direction, near, far)).or(hit)
    }
}

/// What the rays of a picture can meet.
pub(super) struct Reflections {
    terrain: Option<Arc<crate::landscape::Terrain>>,
    /// What stops a ray.
    solid: Group,
    /// What a ray goes on through: blended alpha and glass.
    veils: Option<Group>,
    bounce: Option<bounce::Bounce>,
    /// Whether strips of the picture can be drawn on their own: nothing may run out of storage
    /// in the middle of a mesh.
    pub(super) divisible: bool,
}

/// The rays of one mesh at a time, from the whole picture or from a strip of it, and the light
/// they bring back.
pub(super) struct Rays<'a> {
    near: &'a Reflections,
    terms: Terms,
    filter: satin::Filter,
    diffuse: Option<satin::Filter>,
    room: Room,
}

/// Whether a surface mirrors what is around it.
pub(super) fn reflective(scene: &Scene, meshes: &[(&Object, Arc<Prepared>, Mat4)], surfaces: &[Surface], cache: &mut MeshCache) -> bool {
    meshes.iter().zip(surfaces).any(|((object, _, _), surface)| match cache.programs.of(scene, object.material) {
        Some(look) if look.program.varying() => look.program.metal(),
        Some(_) => surface.glossy_metal(),
        None => object
            .material
            .and_then(|id| scene.material(id).ok())
            .is_some_and(|m| m.metallic > MIN_METAL && (m.roughness < MAX_ROUGHNESS || m.metallic_roughness_texture.is_some())),
    })
}

impl Reflections {
    pub(super) fn build(
        scene: &Scene,
        meshes: &[(&Object, Arc<Prepared>, Mat4)],
        surfaces: &[Surface],
        cache: &mut MeshCache,
        projector: &Projector,
        samples: u32,
        bounce_distance: Option<f32>,
        terrain: Option<Arc<crate::landscape::Terrain>>,
    ) -> Option<Self> {
        let (before, veiled) = (cache.reflections.take(), cache.veils.take());
        let reflective = reflective(scene, meshes, surfaces, cache);
        let bounce = bounce_distance.and_then(|distance| bounce::Bounce::new(projector, samples, distance));
        if !reflective && bounce.is_none() {
            return None;
        }
        let (mut solid, mut veils) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
        let (mut crowd, mut crowded_veils) = (Vec::new(), Vec::new());
        for (index, ((object, prepared, world), surface)) in (0u32..).zip(meshes.iter().zip(surfaces)) {
            // A landscape lays what is see-through over its reflections. Elsewhere it stays out of them.
            if prepared.triangles.is_empty() || (surface.see_through() && terrain.is_none()) {
                continue;
            }
            let normals = Mat3::from_mat4(*world).inverse().transpose();
            if !normals.is_finite() {
                continue;
            }
            let ((layout, sources), crowd) = if surface.see_through() { (&mut veils, &mut crowded_veils) } else { (&mut solid, &mut crowd) };
            // Material edits can reuse the triangle hierarchy. Keep the evaluated
            // finish with this frame's sources, outside the cached geometry.
            let brush = crate::brushing(scene, object.material, *world).map(Box::new);
            let source = Source { id: object.id, index, prepared: Arc::clone(prepared), world: *world, normals, surface: surface.clone(), brush };
            if object.placed.is_some() {
                crowd.push(source);
            } else {
                layout.push((Arc::downgrade(prepared), *world));
                sources.push(source);
            }
        }
        // A mesh in many places is sorted once.
        let mut known = HashSet::new();
        let crowded = crowd.iter().chain(&crowded_veils).map(|source| match known.insert(Arc::as_ptr(&source.prepared)) {
            true => source.prepared.triangles.len(),
            false => 1,
        });
        if !fits(solid.1.iter().chain(&veils.1).map(|source| source.prepared.triangles.len()).chain(crowded)) {
            return None;
        }
        solid.1.append(&mut crowd);
        veils.1.append(&mut crowded_veils);
        let solid = Group::build(before, solid.0, solid.1)?;
        let veils = Group::build(veiled, veils.0, veils.1);
        cache.reflections = solid.geometry.clone();
        cache.veils = veils.as_ref().and_then(|group| group.geometry.clone());
        let pixels = ((projector.width / samples) as usize).saturating_mul((projector.height / samples) as usize);
        Some(Self { terrain, solid, veils, bounce, divisible: pixels <= satin::MAX_PIXELS })
    }

    /// Whether light comes back from what is close.
    pub(super) fn bounces(&self) -> bool {
        self.bounce.is_some()
    }

    /// What stops a ray, for whoever sends them elsewhere: the hierarchies, and for each of their meshes
    /// its place among the picture's. What stands in many places is not among them.
    pub(super) fn trees(&self) -> Vec<(Arc<Tree>, Vec<u32>)> {
        let Group { geometry, sources, .. } = &self.solid;
        let index = |slot: &u32| sources.get(*slot as usize).map_or(u32::MAX, |source| source.index);
        let parts = geometry.iter().flat_map(|geometry| std::iter::once(&geometry.still).chain(&geometry.moving));
        parts.map(|part| (Arc::clone(&part.tree), part.slots.iter().map(index).collect())).collect()
    }

    /// The rays of the whole picture.
    pub(super) fn rays(&self, projector: &Projector, samples: u32) -> Rays<'_> {
        let filter = || satin::Filter::new(projector, samples);
        Rays { near: self, terms: Terms::default(), filter: filter(), diffuse: self.bounce.as_ref().map(|_| filter()), room: Room::default() }
    }
}

impl Rays<'_> {
    /// The rays of `rows` rows from row `first`, counted in samples.
    pub(super) fn strip(&self, first: u32, rows: u32) -> Self {
        let diffuse = self.diffuse.as_ref().map(|filter| filter.strip(first, rows));
        Self { near: self.near, terms: Terms::default(), filter: self.filter.strip(first, rows), diffuse, room: Room::default() }
    }

    /// Takes over what a strip's rays brought back for the mesh begun in both.
    pub(super) fn join(&mut self, strip: &mut Self) {
        self.filter.join(&mut strip.filter);
        if let (Some(all), Some(part)) = (&mut self.diffuse, &mut strip.diffuse) {
            all.join(part);
        }
    }

    /// Whether the light that comes back is evened out over a surface: its mesh is drawn on its own then.
    pub(super) fn evens(&self, surface: &Surface) -> bool {
        self.filter.reflected(surface) > 0.0 || self.diffuse.as_ref().is_some_and(|filter| filter.diffuse(surface) > 0.0)
    }

    /// Before a mesh with `surface`, or others whose light is not evened out.
    pub(super) fn begin(&mut self, surface: &Surface) {
        self.filter.begin(self.filter.reflected(surface));
        if let Some(filter) = &mut self.diffuse {
            filter.begin(filter.diffuse(surface));
        }
    }

    pub(super) fn finish(&mut self, canvas: &mut crate::Canvas) {
        self.filter.finish(canvas, true);
        if let Some(filter) = &mut self.diffuse {
            filter.finish(canvas, false);
        }
    }

    /// Replace part of the incoming world radiance before applying Fresnel.
    /// Fade continuously back to the filtered world as the lobe widens.
    pub(super) fn incident(
        &mut self,
        scene: &Scene,
        lights: &Lights,
        studio: &Studio,
        primary: Fragment,
        normal: Vec3,
        direction: Vec3,
        point: &SurfacePoint,
        world: Vec3,
        weight: Vec3,
        axes: Option<(Vec3, f32)>,
    ) -> Vec3 {
        if point.metallic <= MIN_METAL || point.roughness >= MAX_ROUGHNESS || direction.dot(normal) <= 0.0 {
            return world;
        }
        if self.filter.share(primary, normal) {
            return world;
        }
        let (position, direction) = self.filter.ray(primary, normal, direction);
        let bias = origin_bias(position);
        let origin = position + normal * bias;
        let near = self.near;
        let mut lit = |Contact { fragment, point: mut sample, brush, .. }: Contact<'_>| {
            // The secondary gloss is seen through both finishes.
            sample.roughness = (sample.roughness.powi(2) + point.roughness.powi(2)).sqrt().min(1.0);
            lights.terms(scene, studio, origin, fragment, &sample, &mut self.terms, None, brush);
            Vec3::from(lights.resolve(&self.terms, fragment, 1.0))
        };
        let mut around = Around { lit_by: Some(LitBy { scene, lights, studio, ambient: 1.0 }), room: &mut self.room };
        let solid = near.solid.nearest(primary, origin, direction, bias, f32::INFINITY, point.roughness, &mut around);
        let depth = solid.as_ref().map_or(f32::INFINITY, |contact| contact.distance);
        let contact = solid.map(|contact| (contact.id, contact.distance, lit(contact)));
        // What is see-through lies over that, the nearest first, each in the air of its own distance.
        let (mut veil, mut clear, mut from) = (Vec3::ZERO, 1.0, bias);
        for _ in 0..MAX_VEILS {
            let veils = near.veils.as_ref();
            let Some(contact) = veils.and_then(|veils| veils.nearest(primary, origin, direction, from, depth, point.roughness, &mut around)) else {
                break;
            };
            let (id, distance, cover) = (contact.id, contact.distance, contact.cover);
            let light = lit(contact);
            let light = near.terrain.as_ref().map_or(light, |terrain| terrain.air(id, origin, direction, distance, point.roughness, light));
            if light.is_finite() {
                veil += light * (cover * clear);
                clear *= 1.0 - cover;
            }
            from = distance;
            if clear < 0.01 {
                break;
            }
        }
        let reflected = match &near.terrain {
            Some(terrain) => Some(terrain.reflected(origin, direction, contact, (veil, clear), point.roughness, world)),
            None => contact.map(|(_, _, light)| light),
        };
        let incident = if let Some(color) = reflected.filter(|c| c.is_finite()) {
            let smooth = |x: f32| {
                let t = x.clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let strength =
                smooth((point.metallic - MIN_METAL) / (0.65 - MIN_METAL)) * smooth((MAX_ROUGHNESS - point.roughness) / (MAX_ROUGHNESS - 0.07));
            world.lerp(color, strength)
        } else {
            world
        };
        // Keep misses in the filter so silhouettes spread into the background.
        if self.filter.store(primary, normal, weight * (incident - world), axes) { world } else { incident }
    }
}

fn origin_bias(position: Vec3) -> f32 {
    position.abs().max_element().max(1.0) * 2.0e-6
}

impl Group {
    #[allow(clippy::too_many_arguments)]
    fn nearest<'s>(
        &'s self,
        primary: Fragment,
        origin: Vec3,
        direction: Vec3,
        bias: f32,
        far: f32,
        roughness: f32,
        around: &mut Around,
    ) -> Option<Contact<'s>> {
        let mut near = bias;
        // A clipped texel does not block the next surface. Limit the work of
        // repeatedly crossing stacks of masked geometry.
        for _ in 0..8 {
            let (hit, slot, triangle) = self.hit(origin, direction, near, far)?;
            let source = self.sources.get(slot as usize)?;
            let at = origin + direction * hit.distance;
            let fragment = source.fragment(triangle as usize, hit, at, roughness)?;
            // The lighting sample belongs to the same camera subpixel.
            let mut fragment = Fragment { x: primary.x, y: primary.y, ..fragment };
            if source.surface.missing(&fragment, origin, around.room) {
                near = hit.distance;
                continue;
            }
            let sample = source.surface.at(&fragment, origin, around);
            let cover = source.surface.coverage(&sample, &fragment, origin);
            if cover <= 0.001 {
                near = hit.distance;
                continue;
            }
            let brush = source.brush.as_deref();
            if brush.is_some()
                && let Some(corners) = source.prepared.triangle_tangents().get(triangle as usize)
            {
                // Match the primary pass: transform each UV tangent before
                // interpolation. A missing UV leaves the object's own fallback.
                let turn = Mat3::from_mat4(source.world);
                let [a, b, c] = corners.map(|t| (turn * t.truncate()).normalize_or_zero());
                fragment.tangent = (a * (1.0 - hit.u - hit.v) + b * hit.u + c * hit.v).extend(0.0);
            }
            return Some(Contact { id: source.id, fragment, point: sample, distance: hit.distance, cover, brush });
        }
        None
    }
}

impl Source {
    fn fragment(&self, index: usize, hit: Hit, position: Vec3, roughness: f32) -> Option<Fragment> {
        let mesh = &self.prepared;
        let &(vertices, face) = mesh.triangles.get(index)?;
        let flat = *mesh.face_normals.get(face as usize)?;
        let normals =
            mesh.split_normals.get(index).copied().unwrap_or_else(|| vertices.map(|i| mesh.vertex_normals.get(i as usize).copied().unwrap_or(flat)));
        let [a, b, c] = normals.map(|n| (self.normals * n).normalize_or_zero());
        let w = 1.0 - hit.u - hit.v;
        let normal = (a * w + b * hit.u + c * hit.v).try_normalize()?;
        let [p, q, r] = mesh.triangle_uvs.get(index).copied().unwrap_or([Vec2::ZERO; 3]);
        let uv = p * w + q * hit.u + r * hit.v;
        // The triangle's own normal, as the camera's samples have it, however the face is bent.
        let [a, b, c] = vertices.map(|i| mesh.mesh.positions.get(i as usize).copied().unwrap_or_default());
        let across = self.normals * (b - a).cross(c - a);
        // Approximate the cone footprint on the reflected triangle in UV space.
        let uv_per_pixel = if mesh.triangle_uvs.is_empty() {
            0.0
        } else {
            let area = across.length() / self.normals.determinant().abs();
            let density = (q - p).perp_dot(r - p).abs() / area.max(1e-12);
            hit.distance * roughness.powi(2) * density.sqrt()
        };
        Some(Fragment {
            position,
            normal,
            x: 0,
            y: 0,
            uv,
            uv_per_pixel,
            tangent: Vec4::ZERO,
            face: across.normalize_or_zero(),
            triangle: u32::try_from(index).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fits;

    /// A landscape of nine million triangles, as an animated film has, keeps its reflections on a computer.
    #[test]
    fn a_large_landscape_fits_the_reflections() {
        assert!(fits([5_000_000, 4_000_000]));
        assert!(!fits([]));
        assert!(!fits([usize::MAX, 1]));
    }
}
