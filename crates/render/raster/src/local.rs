//! Nearby specular and diffuse reflections for the fast camera.
//! The secondary surface uses the same lights, textures and shadow maps as the
//! image. Its own reflections stop at the world, bounding work per sample.

mod bounce;
mod satin;

use std::sync::{Arc, Weak};

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::{Id, Object, Scene};
use kition_scene_shader::{Brush, Space};

use crate::bvh::{Bvh, Hit, Triangle};
use crate::{Fragment, Lights, MeshCache, Prepared, Projector, Studio, Surface, SurfacePoint, Terms};

// Bound transient acceleration data in the web worker. A larger scene uses
// the filtered world throughout, never a partial set of possible occluders.
const MAX_TRIANGLES: usize = 524_288;
pub(super) const MIN_METAL: f32 = 0.18;
pub(super) const MAX_ROUGHNESS: f32 = 0.42;

struct Source {
    id: Id,
    prepared: Arc<Prepared>,
    normals: Mat3,
    surface: Surface,
    brush: Option<Box<(Brush, Space)>>,
}

struct Contact<'a> {
    id: Id,
    fragment: Fragment,
    point: SurfacePoint,
    distance: f32,
    brush: Option<&'a (Brush, Space)>,
}

/// A weak reference distinguishes replacements of the same mesh without
/// keeping old vertex data alive. The source order is the triangle id space.
#[derive(Debug)]
pub(crate) struct Geometry {
    layout: Vec<(Weak<Prepared>, Mat4)>,
    tree: Bvh,
    indices: Vec<(u32, u32)>,
}

impl Geometry {
    fn matches(&self, layout: &[(Weak<Prepared>, Mat4)]) -> bool {
        self.layout.len() == layout.len() && self.layout.iter().zip(layout).all(|((a, x), (b, y))| a.ptr_eq(b) && x == y)
    }

    fn build(layout: Vec<(Weak<Prepared>, Mat4)>, sources: &[Source], count: usize) -> Option<Self> {
        let mut triangles = Vec::with_capacity(count);
        let mut indices = Vec::with_capacity(count);
        for (source, (item, (_, world))) in sources.iter().zip(&layout).enumerate() {
            let prepared = &item.prepared;
            let position = |i: u32| prepared.mesh.positions.get(i as usize).map(|p| world.transform_point3(*p)).filter(|p| p.is_finite());
            for (index, ([a, b, c], _)) in prepared.triangles.iter().enumerate() {
                let (Some(a), Some(b), Some(c)) = (position(*a), position(*b), position(*c)) else { continue };
                triangles.push(Triangle::new(a, b, c));
                indices.push((source as u32, index as u32));
            }
        }
        if triangles.is_empty() {
            return None;
        }
        Some(Self { layout, tree: Bvh::build(triangles), indices })
    }
}

pub(super) struct Reflections {
    terrain: Option<Arc<crate::landscape::Terrain>>,
    geometry: Arc<Geometry>,
    sources: Vec<Source>,
    terms: Terms,
    filter: satin::Filter,
    diffuse: Option<bounce::Bounce>,
}

impl Reflections {
    pub(super) fn build(
        scene: &Scene,
        meshes: &[(&Object, Arc<Prepared>, Mat4)],
        cache: &mut MeshCache,
        projector: &Projector,
        samples: u32,
        bounce_distance: Option<f32>,
        terrain: Option<Arc<crate::landscape::Terrain>>,
    ) -> Option<Self> {
        let previous = cache.reflections.take();
        let reflective = meshes.iter().any(|(object, prepared, world)| match cache.programs.of(scene, object.material) {
            Some(program) if program.varying() => program.metal(),
            Some(_) => Surface::drawn(scene, object.material, prepared, *world, cache).glossy_metal(),
            None => object
                .material
                .and_then(|id| scene.material(id).ok())
                .is_some_and(|m| m.metallic > MIN_METAL && (m.roughness < MAX_ROUGHNESS || m.metallic_roughness_texture.is_some())),
        });
        let diffuse = bounce_distance.and_then(|distance| bounce::Bounce::new(projector, samples, distance));
        if !reflective && diffuse.is_none() {
            return None;
        }
        let count = meshes.iter().try_fold(0usize, |total, (_, mesh, _)| total.checked_add(mesh.triangles.len()))?;
        if count == 0 || count > MAX_TRIANGLES {
            return None;
        }
        let mut layout = Vec::new();
        let mut sources = Vec::new();
        for (object, prepared, world) in meshes {
            let surface = Surface::drawn(scene, object.material, prepared, *world, cache);
            if surface.see_through() || prepared.triangles.is_empty() {
                continue;
            }
            let normals = Mat3::from_mat4(*world).inverse().transpose();
            if !normals.is_finite() {
                continue;
            }
            layout.push((Arc::downgrade(prepared), *world));
            // Material edits can reuse the triangle hierarchy. Keep the evaluated
            // finish with this frame's sources, outside the cached geometry.
            let brush = crate::brushing(scene, object.material, *world).map(Box::new);
            sources.push(Source { id: object.id, prepared: Arc::clone(prepared), normals, surface, brush });
        }
        // Drop the old hierarchy before allocating its replacement.
        let geometry = match previous.filter(|g| g.matches(&layout)) {
            Some(geometry) => geometry,
            None => Arc::new(Geometry::build(layout, &sources, count)?),
        };
        cache.reflections = Some(Arc::clone(&geometry));
        Some(Self { terrain, geometry, sources, terms: Terms::default(), filter: satin::Filter::new(projector, samples), diffuse })
    }

    pub(super) fn begin(&mut self, surface: &Surface) {
        self.filter.begin(surface);
        if let Some(bounce) = &mut self.diffuse {
            bounce.filter.begin_diffuse(surface);
        }
    }

    pub(super) fn finish(&mut self, canvas: &mut crate::Canvas) {
        self.filter.finish(canvas, true);
        if let Some(bounce) = &mut self.diffuse {
            bounce.filter.finish(canvas, false);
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
        let contact = if let Some(Contact { id, fragment, point: mut sample, brush, distance }) =
            self.geometry.nearest(&self.sources, primary, origin, direction, bias, f32::INFINITY, point.roughness)
        {
            // The secondary gloss is seen through both finishes.
            sample.roughness = (sample.roughness.powi(2) + point.roughness.powi(2)).sqrt().min(1.0);
            lights.terms(scene, studio, origin, fragment, &sample, &mut self.terms, None, brush);
            let local = Vec3::from(lights.resolve(&self.terms, fragment, 1.0));
            Some((id, distance, local))
        } else {
            None
        };
        let reflected = match &self.terrain {
            Some(terrain) => Some(terrain.reflected(origin, direction, contact, point.roughness, world)),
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

impl Geometry {
    fn nearest<'a>(
        &self,
        sources: &'a [Source],
        primary: Fragment,
        origin: Vec3,
        direction: Vec3,
        bias: f32,
        far: f32,
        roughness: f32,
    ) -> Option<Contact<'a>> {
        let mut near = bias;
        // A clipped texel does not block the next surface. Limit the work of
        // repeatedly crossing stacks of masked geometry.
        for _ in 0..8 {
            let hit = self.tree.intersect(origin, direction, near, far, false)?;
            let &(slot, triangle) = self.indices.get(hit.triangle as usize)?;
            let source = sources.get(slot as usize)?;
            let at = origin + direction * hit.distance;
            let fragment = source.fragment(triangle as usize, hit, at, roughness)?;
            // The lighting sample belongs to the same camera subpixel.
            let mut fragment = Fragment { x: primary.x, y: primary.y, ..fragment };
            let sample = source.surface.at(&fragment, origin);
            if source.surface.coverage(&sample, &fragment, origin) <= 0.001 {
                near = hit.distance;
                continue;
            }
            let brush = source.brush.as_deref();
            if brush.is_some()
                && let Some(corners) = source.prepared.triangle_tangents().get(triangle as usize)
            {
                // Match the primary pass: transform each UV tangent before
                // interpolation. A missing UV leaves the object's own fallback.
                let turn = Mat3::from_mat4(self.layout.get(slot as usize)?.1);
                let [a, b, c] = corners.map(|t| (turn * t.truncate()).normalize_or_zero());
                fragment.tangent = (a * (1.0 - hit.u - hit.v) + b * hit.u + c * hit.v).extend(0.0);
            }
            return Some(Contact { id: source.id, fragment, point: sample, distance: hit.distance, brush });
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
        // Approximate the cone footprint on the reflected triangle in UV space.
        let uv_per_pixel = if mesh.triangle_uvs.is_empty() {
            0.0
        } else {
            let [a, b, c] = vertices.map(|i| mesh.mesh.positions.get(i as usize).copied().unwrap_or_default());
            let area = self.normals.mul_vec3((b - a).cross(c - a)).length() / self.normals.determinant().abs();
            let density = (q - p).perp_dot(r - p).abs() / area.max(1e-12);
            hit.distance * roughness.powi(2) * density.sqrt()
        };
        Some(Fragment { position, normal, x: 0, y: 0, uv, uv_per_pixel, tangent: Vec4::ZERO, face: self.normals * flat })
    }
}
