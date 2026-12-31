//! Strands (fur, hair, grass) as round fibres: each piece of one is a straight, tapered band that
//! is turned to every ray that comes by, with the normals of a cylinder. The pieces of a mesh and
//! their hierarchy are kept once, in the mesh's space, for every place it stands in.
//!
//! The pieces are numbered past the world's triangles. A hit on one has as `u` how far along the
//! piece it is, and as `v` how far from its middle line, -1 to 1.

use std::sync::Arc;

use glam::{Affine3A, Mat3, Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::strands::STRAND;
use kition_scene_raster::cache::Prepared;
use kition_scene_shader::Program;

use crate::Shading;
use crate::bvh::{BoxBvh, Hit};

/// The strands of a mesh, for one material.
#[derive(Debug)]
struct Form {
    prepared: Arc<Prepared>,
    /// Each point with its strand's radius there, and which way the strand goes.
    points: Vec<Vec4>,
    along: Vec<Vec3>,
    tree: BoxBvh,
    /// What each point has of the attributes the material reads, one list for each: `None` for what
    /// it has of its strand, which the mesh keeps.
    read: Vec<Option<Vec<Vec4>>>,
}

#[derive(Debug)]
struct Place {
    first: u32,
    form: usize,
    world: Affine3A,
    inverse: Affine3A,
    normal: Mat3,
    /// How much wider the strands are in the world.
    scale: f32,
    material: u32,
    object: u32,
}

/// A place on a strand.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    /// The middle of the strand there, its radius, and which way it goes.
    pub centre: Vec3,
    pub radius: f32,
    pub along: Vec3,
    /// The normal, on the side it is seen from.
    pub normal: Vec3,
}

impl Spot {
    /// Where the way towards `direction` leaves the strand.
    pub fn start(&self, direction: Vec3) -> Vec3 {
        let across = (direction - self.along * self.along.dot(direction)).normalize_or(self.normal);
        self.centre + across * (self.radius * 1.001 + 1e-6 * self.centre.abs().max_element())
    }
}

#[derive(Debug, Default)]
pub struct Strands {
    forms: Vec<Form>,
    places: Vec<Place>,
    bounds: Vec<(Vec3, Vec3)>,
    tree: BoxBvh,
    /// The number of the first piece in the world.
    first: u32,
}

/// Where a ray meets the piece from `a` to `b` (each with its radius) nearer than `far`: its middle
/// line comes nearer to the ray than it is thick. The ray's frame has it start at nothing, along Z.
fn meet(a: Vec4, b: Vec4, far: f32) -> Option<(f32, f32, f32)> {
    let (from, to) = (a.truncate().truncate(), b.truncate().truncate());
    let way = to - from;
    let long = way.length_squared();
    let u = if long > 0.0 { (-from.dot(way) / long).clamp(0.0, 1.0) } else { 0.0 };
    let nearest = from + way * u;
    let radius = a.w + (b.w - a.w) * u;
    let depth = a.z + (b.z - a.z) * u;
    if nearest.length_squared() >= radius * radius || depth <= 0.0 || depth >= far {
        return None;
    }
    let across = if long > 0.0 { nearest.dot(Vec2::new(way.y, -way.x)) / (radius * long.sqrt()) } else { nearest.length() / radius };
    Some((depth, u, across.clamp(-1.0, 1.0)))
}

impl Form {
    fn new(prepared: Arc<Prepared>, program: Option<&Program>) -> Option<Self> {
        let mesh = &prepared.mesh;
        let values = mesh.strands()?;
        let points: Vec<Vec4> = mesh.positions.iter().zip(values).map(|(at, value)| at.extend(value.w)).collect();
        let mut along = vec![Vec3::ZERO; points.len()];
        let mut bounds = Vec::with_capacity(mesh.loose_edges.len());
        for [a, b] in &mesh.loose_edges {
            let (from, to) = (points.get(*a as usize)?, points.get(*b as usize)?);
            let way = (to - from).truncate().normalize_or_zero();
            for end in [a, b] {
                if let Some(sum) = along.get_mut(*end as usize) {
                    *sum += way;
                }
            }
            let (low, high) = (from.truncate() - from.w, from.truncate() + from.w);
            bounds.push((low.min(to.truncate() - to.w), high.max(to.truncate() + to.w)));
        }
        for way in &mut along {
            *way = way.normalize_or_zero();
        }
        let names = program.map_or(&[][..], Program::attributes);
        let read =
            names.iter().map(|name| (name != STRAND).then(|| kition_scene_model::vertex_data::named(mesh, name).unwrap_or_default())).collect();
        Some(Self { points, along, tree: BoxBvh::build(&bounds), read, prepared })
    }

    fn piece(&self, number: u32) -> Option<[usize; 2]> {
        self.prepared.mesh.loose_edges.get(number as usize).map(|ends| ends.map(|end| end as usize))
    }

    fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool) -> Option<Hit> {
        let length = direction.length();
        let ahead = (direction / length).try_normalize()?;
        let (right, up) = ahead.any_orthonormal_pair();
        let turned = |point: Vec4| {
            let from = point.truncate() - origin;
            Vec4::new(from.dot(right), from.dot(up), from.dot(ahead), point.w)
        };
        self.tree.intersect(origin, direction, far, any, |number, far| {
            let [a, b] = self.piece(number)?;
            let (depth, u, v) = meet(turned(*self.points.get(a)?), turned(*self.points.get(b)?), far * length)?;
            Some(Hit { distance: depth / length, triangle: number, u, v })
        })
    }
}

impl Strands {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Keeps the strands of a mesh as the material with `program` reads them, and answers their
    /// number and how many pieces they have.
    pub fn keep(&mut self, prepared: &Arc<Prepared>, program: Option<&Program>) -> Option<(usize, usize)> {
        self.forms.push(Form::new(Arc::clone(prepared), program)?);
        Some((self.forms.len() - 1, prepared.mesh.loose_edges.len()))
    }

    /// Puts the strands `form` where `world` says.
    pub fn place(&mut self, form: usize, world: Mat4, material: u32, object: u32) {
        let Some(strands) = self.forms.get(form) else { return };
        let turn = Mat3::from_mat4(world);
        let scale = turn.determinant().abs().cbrt();
        // How far a ball of the mesh's space reaches along each axis of the world.
        let across = turn.transpose();
        let reach = Vec3::new(across.x_axis.length(), across.y_axis.length(), across.z_axis.length());
        let ends = strands.points.iter().map(|point| (world.transform_point3(point.truncate()), point.w * reach));
        let (low, high) = ends.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), (at, wide)| (low.min(at - wide), high.max(at + wide)));
        if scale <= 0.0 || !scale.is_finite() || !(high - low).is_finite() {
            return;
        }
        self.bounds.push((low, high));
        self.places.push(Place {
            first: 0,
            form,
            world: Affine3A::from_mat4(world),
            inverse: Affine3A::from_mat4(world.inverse()),
            normal: turn.inverse().transpose(),
            scale,
            material,
            object,
        });
    }

    /// Numbers the places' pieces from `first`, and builds the hierarchy over the places. `None` when
    /// there are more than numbers.
    pub fn finish(&mut self, first: u32) -> Option<()> {
        self.first = first;
        let mut next = first;
        for place in &mut self.places {
            place.first = next;
            let count = self.forms.get(place.form).map_or(0, |form| form.prepared.mesh.loose_edges.len());
            next = next.checked_add(u32::try_from(count).ok()?)?;
        }
        self.tree = BoxBvh::build(&std::mem::take(&mut self.bounds));
        Some(())
    }

    /// The nearest hit nearer than `far`, or with `any`, the first one found.
    pub fn intersect(&self, origin: Vec3, direction: Vec3, far: f32, any: bool) -> Option<Hit> {
        self.tree.intersect(origin, direction, far, any, |index, far| {
            let place = self.places.get(index as usize)?;
            // The direction keeps its length in the mesh's space, so distances stay the world's.
            let (from, along) = (place.inverse.transform_point3(origin), place.inverse.transform_vector3(direction));
            let hit = self.forms.get(place.form)?.intersect(from, along, far, any)?;
            Some(Hit { triangle: hit.triangle + place.first, ..hit })
        })
    }

    /// Whether `index` of the world is a piece of a strand.
    pub fn has(&self, index: u32) -> bool {
        index >= self.first && !self.places.is_empty()
    }

    fn find(&self, index: u32) -> Option<(&Place, &Form, [usize; 2])> {
        if !self.has(index) {
            return None;
        }
        let place = self.places.get(self.places.partition_point(|place| place.first <= index).checked_sub(1)?)?;
        let form = self.forms.get(place.form)?;
        Some((place, form, form.piece(index - place.first)?))
    }

    /// The place a ray going along `direction` met.
    pub fn spot(&self, hit: &Hit, direction: Vec3) -> Option<Spot> {
        let (place, form, [a, b]) = self.find(hit.triangle)?;
        let middle = form.points.get(a)?.lerp(*form.points.get(b)?, hit.u);
        let along = form.along.get(a)?.lerp(*form.along.get(b)?, hit.u);
        // The normal is made in the mesh's space, where the hit was found.
        let back = -place.inverse.transform_vector3(direction);
        let own = along.normalize_or(back.any_orthonormal_vector());
        let towards = (back - own * own.dot(back)).normalize_or(own.any_orthonormal_vector());
        let normal = towards * (1.0 - hit.v * hit.v).max(0.0).sqrt() + own.cross(towards) * hit.v;
        let along = place.world.transform_vector3(own).normalize_or_zero();
        let normal = place.normal * normal;
        Some(Spot {
            centre: place.world.transform_point3(middle.truncate()),
            radius: middle.w * place.scale,
            along,
            normal: (normal - along * along.dot(normal)).normalize_or(along.any_orthonormal_vector()),
        })
    }

    /// What piece `index` of the world is shaded with; a [`Spot`] has its normal.
    pub fn shading(&self, index: u32) -> Option<Shading> {
        let (place, form, [a, b]) = self.find(index)?;
        let way = |point: usize| form.along.get(point).map(|along| place.world.transform_vector3(*along).normalize_or_zero().extend(1.0));
        let (from, to) = (way(a)?, way(b)?);
        Some(Shading {
            normals: [Vec3::ZERO; 3],
            uvs: None,
            tangents: Some([from, to, from]),
            geometric: Vec3::ZERO,
            material: place.material,
            object: place.object,
            read: u32::MAX,
        })
    }

    /// What the material reads at the ends of piece `index`, as a triangle has it that has the first
    /// end for its third corner too.
    pub fn attributes(&self, index: u32) -> Vec<[Vec4; 3]> {
        let Some((_, form, [a, b])) = self.find(index) else { return Vec::new() };
        let strand = form.prepared.mesh.strands();
        let lists = form.read.iter().map(|read| read.as_deref().or(strand));
        lists
            .map(|list| {
                let at = |point: usize| list.and_then(|list| list.get(point)).copied().unwrap_or(Vec4::ZERO);
                [at(a), at(b), at(a)]
            })
            .collect()
    }
}
