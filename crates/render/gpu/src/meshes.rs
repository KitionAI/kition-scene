//! A picture's meshes, surfaces, lights and shadows as words.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use glam::{Mat3, Mat4, Vec3, Vec4};
use kition_scene_model::{AlphaMode, LightKind, parallel};
use kition_scene_raster::cache::Prepared;
use kition_scene_raster::shadow::ShadowMap;
use kition_scene_raster::shot::{Emitter, Picture, Work};

use crate::shaders::LAMPS;
use crate::words::{Words, placed};

/// The words of a light.
const LAMP: usize = 24;

/// "Not there" as a place among the words.
pub(crate) const NOTHING: u32 = u32::MAX;

/// Where a mesh's parts begin, from the mesh's own beginning.
#[derive(Debug, Clone, Copy)]
struct Places {
    triangles: u32,
    face_normals: u32,
    corner_normals: u32,
    smoothness: u32,
    uvs: u32,
    tangents: u32,
}

/// A mesh as words: its vertices, then its triangles (corners and face), its normals and its
/// texture coordinates.
#[derive(Debug)]
pub(crate) struct Shape {
    words: Words,
    places: Places,
}

impl Shape {
    fn of(mesh: &Prepared, follows_tangent: bool) -> Self {
        let mut words = Words::default();
        let vectors = |words: &mut Words, values: &[Vec3]| {
            let at = words.len();
            words.numbers(values.iter().flat_map(|value| value.to_array()));
            at
        };
        vectors(&mut words, &mesh.mesh.positions);
        let triangles = words.len();
        words.wholes(mesh.triangles.iter().flat_map(|&([a, b, c], face)| [a, b, c, face]));
        let face_normals = vectors(&mut words, &mesh.face_normals);
        let (corner_normals, smoothness) = if mesh.split_normals.len() == mesh.triangles.len() && !mesh.split_normals.is_empty() {
            (vectors(&mut words, mesh.split_normals.as_flattened()), 2)
        } else if mesh.mesh.smooth && mesh.vertex_normals.len() == mesh.mesh.positions.len() {
            (vectors(&mut words, &mesh.vertex_normals), 1)
        } else {
            (NOTHING, 0)
        };
        let whole = |count: usize| count == mesh.triangles.len();
        let mut uvs = NOTHING;
        if whole(mesh.triangle_uvs.len()) {
            uvs = words.len();
            words.numbers(mesh.triangle_uvs.iter().flatten().flat_map(|uv| uv.to_array()));
        }
        let mut tangents = NOTHING;
        if follows_tangent && whole(mesh.triangle_tangents().len()) {
            tangents = words.len();
            words.numbers(mesh.triangle_tangents().iter().flatten().flat_map(|tangent| tangent.to_array()));
        }
        Self { words, places: Places { triangles, face_normals, corner_normals, smoothness, uvs, tangents } }
    }
}

/// The meshes of the last pictures as words: most stand still from one picture to the next.
#[derive(Debug, Default)]
pub(crate) struct Shapes(Mutex<Known>);

#[derive(Debug, Default)]
struct Known {
    shapes: HashMap<(usize, bool), Kept>,
    pictures: u64,
}

#[derive(Debug)]
struct Kept {
    mesh: Weak<Prepared>,
    shape: Arc<Shape>,
    /// The last picture that showed it.
    shown: u64,
}

/// For how many pictures a mesh is kept that none of them shows. Those who draw a movie side by side have
/// meshes of their own each.
const KEPT: u64 = 16;

impl Shapes {
    /// The words of each mesh, which is given with whether its surface follows its tangents.
    fn of(&self, meshes: &[(&Arc<Prepared>, bool)]) -> Vec<Arc<Shape>> {
        let key = |(mesh, follows): &(&Arc<Prepared>, bool)| (Arc::as_ptr(mesh) as usize, *follows);
        let known = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found: Vec<_> = {
            let known = known();
            let kept = |entry| known.shapes.get(&key(entry)).filter(|kept| kept.mesh.upgrade().is_some_and(|mesh| Arc::ptr_eq(&mesh, entry.0)));
            meshes.iter().map(|entry| (entry, kept(entry).map(|kept| Arc::clone(&kept.shape)))).collect()
        };
        // Others look theirs up meanwhile.
        let shapes = parallel::map(&found, 1, |((mesh, follows), kept)| kept.clone().unwrap_or_else(|| Arc::new(Shape::of(mesh, *follows))));
        let mut known = known();
        known.pictures += 1;
        let shown = known.pictures;
        let entries = meshes.iter().zip(&shapes);
        known.shapes.extend(entries.map(|(entry, shape)| (key(entry), Kept { mesh: Arc::downgrade(entry.0), shape: Arc::clone(shape), shown })));
        known.shapes.retain(|_, kept| kept.mesh.strong_count() > 0 && kept.shown + KEPT > shown);
        shapes
    }
}

/// What a work's program needs of the picture's words.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look<'a> {
    /// The numbers its shader reads, and those of the one that says how much of it is there.
    pub(crate) numbers: &'a [f32],
    pub(crate) sheet: &'a [f32],
    pub(crate) follows_tangent: bool,
    /// Which of the picture's kinds of surface it is.
    pub(crate) kind: u32,
}

/// The meshes with their attributes and numbers, to lay one after another in a buffer.
#[derive(Debug, Default)]
pub(crate) struct Runs {
    runs: Vec<Arc<Shape>>,
    rest: Vec<Words>,
}

impl Runs {
    pub(crate) fn all(&self) -> Vec<&[u32]> {
        self.runs.iter().map(|shape| &shape.words).chain(&self.rest).map(Words::run).collect()
    }
}

/// How the picture's depths are kept: near is 1, and what is farther less.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Depths {
    /// The nearest distance, and how far beyond it a depth of 0 lies along parallel lines.
    pub(crate) near: f32,
    pub(crate) far: f32,
    /// World to clip space.
    pub(crate) clip: Mat4,
}

impl Depths {
    pub(crate) fn of(picture: &Picture) -> Option<Self> {
        let projection = picture.projection;
        let mut near = projection.w_axis.z / projection.z_axis.z;
        let mut clip = (projection * picture.view).transpose();
        let mut far = 0.0;
        if picture.perspective {
            // The depth over the distance: ever finer towards the eye, and never past the farthest.
            clip.z_axis = Vec4::new(0.0, 0.0, 0.0, near);
        } else {
            // Between the nearest corner of a mesh, or where the camera begins to see, and the farthest,
            // with a little room: what the camera could see besides says nothing.
            let row = clip.z_axis;
            let depths = picture.works.iter().flat_map(corners).map(|corner| row.dot(corner.extend(1.0)));
            let (low, high) = depths.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), depth| (low.min(depth), high.max(depth)));
            let room = ((high - low) * 1e-3).max(1e-3 * projection.z_axis.z.abs());
            let low = (low - room).max(0.0);
            let range = (high + room - low).max(room);
            clip.z_axis = Vec4::W - (row - Vec4::W * low) / range;
            near -= low / projection.z_axis.z;
            far = -range / projection.z_axis.z;
            // All depths lie equally far apart. Where that is more than a twentieth of a pixel, what is
            // close together would lie at the same.
            let pixel = 2.0 * picture.samples.max(1) as f32 / (projection.x_axis.x.abs() * picture.width as f32);
            if far * f32::EPSILON / 2.0 > pixel / 20.0 {
                return None;
            }
        }
        let good = near.is_finite() && far.is_finite() && (near > 0.0 || !picture.perspective) && clip.is_finite();
        good.then(|| Self { near, far, clip: clip.transpose() })
    }
}

/// Lays out the meshes with their surfaces: the words they are read from, and a record for each.
/// `None` when they are too many for 32-bit places.
pub(crate) fn lay_out(works: &[Work], looks: &[Look], depths: &Depths, shapes: &Shapes) -> Option<(Runs, Words, Words)> {
    let entries: Vec<_> = works.iter().zip(looks).map(|(work, look)| (work.mesh, look.follows_tangent)).collect();
    let runs = shapes.of(&entries);
    let pairs: Vec<_> = works.iter().zip(looks).collect();
    // The attributes and the numbers of each surface.
    let rest = parallel::map(&pairs, 1, |(work, look)| {
        let mut words = Words::default();
        if let Some(nodes) = &work.nodes {
            words.numbers(nodes.attributes.iter().flatten().flat_map(|value| value.to_array()));
        }
        words.numbers(look.numbers.iter().chain(look.sheet).copied());
        words
    });
    let mut records = Words::default();
    let mut names = Words::default();
    let mut at = 0u64;
    let mut starts = Vec::with_capacity(runs.len());
    for length in runs.iter().map(|shape| shape.words.0.len()).chain(rest.iter().map(|words| words.0.len())) {
        starts.push(u32::try_from(at).ok()?);
        at += placed(length as u64);
    }
    u32::try_from(at).ok()?;
    let (starts, rest_starts) = starts.split_at_checked(runs.len())?;
    for ((((work, look), shape), start), own) in works.iter().zip(looks).zip(&runs).zip(starts).zip(rest_starts) {
        let places = shape.places;
        let place = |at: u32| if at == NOTHING { NOTHING } else { start + at };
        let from_world = work.world.inverse();
        let from_world = if from_world.is_finite() { from_world } else { Mat4::IDENTITY };
        let attributes = work.nodes.map_or(0, |nodes| nodes.attributes.len());
        let count = attributes.checked_div(work.mesh.triangles.len()).unwrap_or(0);
        let (sides, least) = there(work);
        records.matrix(work.world).matrix(from_world).matrix(depths.clip * work.world);
        records.turn(Mat3::from_mat4(work.world).inverse().transpose());
        records.vector(work.bounds.min).whole(*start);
        records.vector(work.bounds.max - work.bounds.min).whole(place(places.triangles));
        records.wholes([place(places.face_normals), place(places.corner_normals), places.smoothness, place(places.uvs)]);
        let numbers = own + 12 * attributes as u32;
        records.wholes([place(places.tangents), *own, count as u32, numbers]);
        records.numbers(sides).number(least).number(if work.world.determinant() < 0.0 { -1.0 } else { 1.0 });
        let mode = match work.alpha_mode {
            AlphaMode::Opaque => 0,
            AlphaMode::Clip => 1,
            AlphaMode::Blend => 2,
        };
        records.wholes([work.object, look.kind, u32::from(work.mesh.closed), mode]);
        records.number(work.alpha_cutoff).wholes([u32::from(far_side(work)), numbers + look.numbers.len() as u32, u32::from(work.receives)]);
        names.wholes([work.object, place(places.triangles)]);
    }
    Some((Runs { runs, rest }, records, names))
}

/// How much of a surface is there on its front and its back where its nodes do not say so point by
/// point, and how much must be there for it to hide what is behind. A side with nothing there is not
/// drawn at all.
fn there(work: &Work) -> ([f32; 2], f32) {
    let sides = match (&work.nodes, work.alpha_mode) {
        (Some(nodes), _) => nodes.sides,
        (None, AlphaMode::Opaque) => [1.0; 2],
        (None, AlphaMode::Clip) => [f32::from(u8::from(work.alpha >= work.alpha_cutoff)); 2],
        (None, AlphaMode::Blend) => [work.alpha; 2],
    };
    let least = match work.alpha_mode {
        AlphaMode::Opaque => f32::MIN_POSITIVE,
        AlphaMode::Clip => work.alpha_cutoff.max(f32::MIN_POSITIVE),
        AlphaMode::Blend => 0.999,
    };
    (sides, least)
}

/// How a surface keeps light from what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stops {
    Nothing,
    /// All of it everywhere.
    All,
    /// All of it, or with `some` part of it, from place to place, as its nodes or its side say.
    Parts {
        some: bool,
    },
}

impl Stops {
    pub(crate) fn of(work: &Work) -> Self {
        if !work.casts {
            return Self::Nothing;
        }
        let nodes = work.nodes.filter(|_| work.one_sided || work.alpha_mode != AlphaMode::Opaque);
        if nodes.is_none() && work.alpha_mode == AlphaMode::Opaque {
            return Self::All;
        }
        let sides = nodes.map_or([work.alpha; 2], |nodes| nodes.sides);
        let varies = nodes.is_some_and(|nodes| nodes.sheet.is_some());
        if work.alpha_mode == AlphaMode::Clip {
            return Self::Parts { some: false };
        }
        if !varies && sides.iter().all(|side| *side <= 0.0) {
            return Self::Nothing;
        }
        Self::Parts { some: varies || sides.iter().any(|side| *side > 0.0 && *side < 1.0) }
    }

    pub(crate) fn some(self) -> bool {
        matches!(self, Self::Parts { some: true })
    }
}

/// Whether lights see only the far side of a mesh. Its near side then never shadows itself.
fn far_side(work: &Work) -> bool {
    work.mesh.closed && work.alpha_mode != AlphaMode::Blend && !(work.nodes.is_some() && (work.one_sided || work.alpha_mode != AlphaMode::Opaque))
}

/// The lamps, and the shadow maps of suns; `panes` says where those of the others are. `dimmed` says
/// whether something lets part of a sun's light through: the maps then have a list for each texel.
pub(crate) fn lamps(picture: &Picture, panes: &[[u32; 2]], dimmed: bool) -> Option<(Words, Words)> {
    if picture.lamps.len() > LAMPS {
        return None;
    }
    let (mut lamps, mut sheets) = (Words::default(), Words::default());
    let (mut first, mut lists) = (0u32, 1u32);
    let mut panes = panes.iter();
    for lamp in &picture.lamps {
        let count = u32::try_from(lamp.shadow.sheets.len()).ok()?;
        let map = lamp.map.as_deref();
        let [begin, many] = match map {
            Some(_) => *panes.next()?,
            None => [first, count],
        };
        let kind = match lamp.kind {
            LightKind::Sun => 0,
            LightKind::Spot => 1,
            LightKind::Area => 2,
            LightKind::Point => 3,
        };
        let (shape, u, v) = match lamp.emitter {
            Emitter::Centre => (0, Vec3::ZERO, Vec3::ZERO),
            Emitter::Sphere { radius } => (1, Vec3::splat(radius), Vec3::ZERO),
            Emitter::Rectangle { u, v } => (2, u, v),
        };
        let (softness, radius, taps) = map.map_or((lamp.shadow.softness, 0.0, lamp.shadow.taps), ShadowMap::filter);
        lamps.vector(lamp.direction).whole(begin).vector(lamp.power).whole(many).vector(lamp.position).whole(kind);
        lamps.vector(u).whole(shape).vector(v).number((lamp.spot_size / 2.0).cos()).numbers([softness, taps as f32, radius, 0.0]);
        first = first.checked_add(count)?;
        let Some(row) = lamp.shadow.sheets.first().map(|sheet| sheet.depth_row) else { continue };
        let depths = picture.works.iter().filter(|work| work.casts).flat_map(corners).map(|corner| row.dot(corner.extend(1.0)));
        let (low, high) = depths.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), depth| (low.min(depth), high.max(depth)));
        let room = ((high - low) * 1e-3).max(1e-3);
        if !(low.is_finite() && high.is_finite()) {
            return None;
        }
        for sheet in &lamp.shadow.sheets {
            sheets.matrix(sheet.view_projection).four(sheet.depth_row).vector(-lamp.direction).whole(sheet.size);
            sheets.numbers([sheet.texel, low - room, high - low + 2.0 * room]).whole(if dimmed { lists } else { NOTHING });
            lists = lists.checked_add(sheet.size.checked_mul(sheet.size)?)?;
        }
    }
    // As many as the shader's list has places for.
    lamps.0.resize(LAMPS * LAMP, 0);
    Some((lamps, sheets))
}

/// The corners of a mesh's box, in the world.
fn corners<'a>(work: &'a Work) -> impl Iterator<Item = Vec3> + 'a {
    let (low, high) = (work.bounds.min, work.bounds.max);
    let count = if work.bounds.is_empty() { 0 } else { 8u8 };
    (0..count).map(move |corner| {
        let pick = |bit: u8, low: f32, high: f32| if corner & bit == 0 { low } else { high };
        work.world.transform_point3(Vec3::new(pick(1, low.x, high.x), pick(2, low.y, high.y), pick(4, low.z, high.z)))
    })
}
