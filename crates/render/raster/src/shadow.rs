//! Shadow maps: what each light sees, as depth, so shading can tell whether a point is lit.
//! A sun gets one orthographic map fitted around the scene (and, in a camera render of a wide
//! scene, finer ones near the camera), a spot one perspective map along its
//! cone, and point and area lights a cube of six perspective maps. Lookups use a slope-scaled
//! bias, a normal offset, and percentage-closer filtering whose width follows the light's radius.
//!
//! Clipped alpha leaves holes in the depth picture. For blended surfaces the
//! nearest crossing has a fast path. Further crossings keep their own depth,
//! so a receiver between sheets only sees the layers in front of it.

mod clip;
mod coverage;
mod levels;
mod penumbra;
mod solid;
mod strands;
mod wide;

use std::cell::Cell;
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3, Vec4};
use kition_scene_model::{Bounds, LightKind};
use kition_scene_shader::Scratch;

use crate::cache::Prepared;
use crate::nodes::{Gauze, Patch};
use crate::texture::Texture;
pub(crate) use clip::outside;
pub use coverage::Partial;
use kition_scene_model::parallel;
pub(crate) use levels::Viewer;
pub use penumbra::{Footprint as Area, TILE as SQUARE};
use solid::{Solid, texels};
pub use wide::Wide;

/// How a caster lets light through by its alpha.
#[derive(Debug, Clone)]
pub struct CasterAlpha {
    /// The material's alpha, times the base colour image's where it has one.
    pub alpha: f32,
    pub texture: Option<Arc<Texture>>,
    /// Clipped: no shadow where alpha is below this. Otherwise blended.
    pub cutoff: Option<f32>,
}

impl CasterAlpha {
    /// How much of the light the caster stops at a point: its alpha, or for clipped casters 1
    /// at and above the cutoff and 0 below.
    fn at(&self, uv: Option<Vec2>) -> f32 {
        let image = match (&self.texture, uv) {
            (Some(texture), Some(uv)) => texture.sample(uv, 0.0).w,
            _ => 1.0,
        };
        let alpha = (self.alpha * image).clamp(0.0, 1.0);
        match self.cutoff {
            Some(cutoff) => f32::from(u8::from(alpha >= cutoff)),
            None => alpha,
        }
    }
}

/// What each caster lets through, in the casters' order; those left out stop all light.
#[derive(Clone, Copy, Default)]
pub(crate) struct Through<'a> {
    pub(crate) alphas: &'a [Option<CasterAlpha>],
    /// Those whose materials' nodes say it.
    pub(crate) gauzes: &'a [Option<Gauze>],
}

/// What a caster's triangle lets through.
#[derive(Clone, Copy)]
enum Skin<'a> {
    Alpha(&'a CasterAlpha),
    /// With the way to the light: along it, or from its place; and room to work the nodes out in.
    Nodes(Patch<'a>, Vec4, &'a Cell<Scratch>),
}

impl Skin<'_> {
    /// How much of the light it stops at a point: at texture coordinates, or for nodes at the
    /// shares of the triangle's second and third corner.
    fn at(&self, place: Option<Vec2>) -> f32 {
        match self {
            Self::Alpha(alpha) => alpha.at(place),
            Self::Nodes(patch, light, room) => {
                let mut scratch = room.take();
                let stops = patch.stops(place.unwrap_or_default(), |position| towards(*light, position), &mut scratch);
                room.set(scratch);
                stops
            }
        }
    }
}

/// The direction to a light that is at a place (`w` 1) or far off in a direction (`w` 0).
fn towards(light: Vec4, position: Vec3) -> Vec3 {
    (light.truncate() - position * light.w).normalize_or_zero()
}

/// One depth picture from a light: eye depth (distance in front of the light) per texel.
#[derive(Debug, Clone)]
pub(crate) struct Face {
    view: Mat4,
    view_projection: Mat4,
    /// Eye depth as a dot product: `depth_row · (point, 1)`.
    depth_row: Vec4,
    size: u32,
    depth: Vec<f32>,
    /// Conservative depth bounds around each group of local-light texels.
    footprints: Vec<penumbra::Footprint>,
    /// Maximum filter radius, shared by cube overlap, bounds and lookups.
    filter_radius: usize,
    coverage: coverage::Coverage,
    /// Tile columns reached by triangle bounds in each row of tiles, only while drawing.
    tile_rows: Vec<std::ops::Range<usize>>,
    /// The nearest blended surface per texel and the share of light that crossing lets
    /// through (empty when no caster blends).
    near: Vec<f32>,
    pass: Vec<f32>,
    orthographic: bool,
    /// World size of a texel at one metre in front of the light (perspective), or everywhere
    /// (orthographic).
    texel: f32,
}

/// The depth pictures of one light.
#[derive(Debug, Clone)]
pub struct ShadowMap {
    /// The faces of a cube map, or one map; a sun's go from the finest to the one over the scene.
    faces: Vec<Arc<Face>>,
    /// Where a cube map is centred (point and area lights).
    centre: Option<Vec3>,
    /// The light's radius in texels at one metre, for the filter width.
    softness: f32,
    /// Local emitter radius in world space for camera renders.
    source_radius: f32,
    /// World-space half axes of a camera area light, including parent transforms.
    pub(super) rectangle: Option<[Vec3; 2]>,
    /// Filter taps per side (2 in the viewport, 4 in renders).
    taps: u32,
    /// How wide a sun is in a camera render.
    pub(super) wide: Option<Wide>,
}

/// One of the depth pictures of a lamp with what helps to look it up, for whoever does that elsewhere.
#[derive(Debug)]
pub struct Pane<'a> {
    pub view: Mat4,
    pub view_projection: Mat4,
    /// The depth of a point, as a dot product with (point, 1).
    pub depth_row: Vec4,
    /// Texels each way, and the size of one a metre from the lamp.
    pub size: u32,
    pub texel: f32,
    /// How many texels away a look goes at most.
    pub reach: u32,
    /// The depth of each texel, infinite where there is nothing; none at all where the whole picture is empty.
    pub depth: &'a [f32],
    /// The nearest thing that lets part of the light through at each texel, and that part. None where
    /// there is no such thing.
    pub near: &'a [f32],
    pub pass: &'a [f32],
    /// What a look from each square of [`SQUARE`] texels can meet, for a lamp that has a size.
    pub areas: &'a [Area],
    /// What else lets part of the light through, or covers part of a texel.
    pub coverage: Partial,
}

/// Where one of a sun's depth pictures looks, for whoever draws it elsewhere.
#[derive(Debug, Clone, Copy)]
pub struct Sheet {
    pub view_projection: Mat4,
    /// The depth of a point, as a dot product with (point, 1).
    pub depth_row: Vec4,
    /// Texels each way, and the size of one in the world.
    pub size: u32,
    pub texel: f32,
}

/// A sun's depth pictures before anything is drawn into them.
#[derive(Debug, Clone, Default)]
pub struct Outline {
    /// The finest first.
    pub sheets: Vec<Sheet>,
    /// How wide the shadows' edges are, in texels, and the samples across them.
    pub softness: f32,
    pub taps: u32,
    /// How wide the sun is, unless it is a point.
    pub wide: Option<Wide>,
}

impl Outline {
    /// Those of a sun that shines along `direction` on `casters`, with edges as soft as `radius` says
    /// and as its `angle` (degrees) makes them, with the finer ones that `viewer` needs.
    pub(crate) fn of_sun(direction: Vec3, [radius, angle]: [f32; 2], casters: &Casters, viewer: &Viewer, size: u32, taps: u32) -> Self {
        let bounds = sun_bounds(casters, direction);
        let plan = ShadowPlan::new(LightKind::Sun, Vec3::ZERO, direction, 0.0, radius, bounds, size, taps).filter(|_| !casters.is_empty());
        let Some((plan, view)) = plan.and_then(|plan| Some((plan.faces.first().copied()?, plan))) else { return Self::default() };
        let whole = Face::new(plan.view, plan.projection, plan.size, plan.orthographic, plan.texel);
        let sheet = |face: &Face| Sheet { view_projection: face.view_projection, depth_row: face.depth_row, size: face.size, texel: face.texel };
        let sheets = viewer.nearer(&whole).iter().chain([&whole]).map(sheet).collect();
        Self { sheets, softness: view.softness, taps: view.taps, wide: Wide::of(angle, whole.depth_row, casters) }
    }
}

/// Geometry that casts shadows: prepared meshes and their world matrices.
pub type Casters = [(Arc<Prepared>, Mat4)];

/// The world box of the casters.
pub fn caster_bounds(casters: &Casters) -> Bounds {
    world_bounds(casters).into_iter().fold(Bounds::EMPTY, Bounds::union)
}

/// Each caster's box in its own space.
fn local_bounds(casters: &Casters) -> Vec<Bounds> {
    parallel::map(casters, 1, |(prepared, _)| strands::bounds(&prepared.mesh, Mat4::IDENTITY))
}

/// Each caster's box in the world.
fn world_bounds(casters: &Casters) -> Vec<Bounds> {
    parallel::map(casters, 1, |(prepared, world)| strands::bounds(&prepared.mesh, *world))
}

/// The most faces a caster may have to be left out of a sun map's box (the check visits each).
const MAX_RECEIVER_FACES: usize = 20_000;

/// The box a sun's map covers: the casters' box, leaving out large casters that cannot shadow
/// any other caster, such as a floor or a backdrop under and behind everything, lit from in
/// front. The shadows the others cast on them lie inside the others' box as the sun sees it, so
/// the map's texels go to what casts: a floor 400 m wide would otherwise spread a 2048-texel map
/// over 400 m, and every shadow would turn to blocks. Points of the left-out casters outside the
/// map are lit, which they are (nothing else can shadow them there).
pub fn sun_bounds(casters: &Casters, direction: Vec3) -> Bounds {
    let boxes = world_bounds(casters);
    let all = boxes.iter().copied().fold(Bounds::EMPTY, Bounds::union);
    let to_sun = -direction.normalize_or_zero();
    if to_sun == Vec3::ZERO || casters.len() < 2 || all.is_empty() {
        return all;
    }
    let diagonal = all.size().length();
    let mut kept = Bounds::EMPTY;
    let mut left_out = false;
    for (index, ((prepared, world), own)) in casters.iter().zip(&boxes).enumerate() {
        let large = own.size().length() > diagonal * 0.5;
        let receiver = large
            && !prepared.mesh.hair_ribbons
            && !prepared.mesh.faces.is_empty()
            && prepared.mesh.faces.len() <= MAX_RECEIVER_FACES
            && shadows_nothing(
                prepared,
                *world,
                to_sun,
                boxes.iter().enumerate().filter(|(other, _)| *other != index).map(|(_, bounds)| bounds),
                diagonal,
            );
        if receiver {
            left_out = true;
        } else {
            kept = kept.union(*own);
        }
    }
    if left_out && !kept.is_empty() { kept } else { all }
}

/// Whether no ray from a point of `others` towards the sun can meet the caster: for each of its
/// faces, every corner of every other box is on the sun's side of the face's plane (or on it).
fn shadows_nothing<'a>(prepared: &Prepared, world: Mat4, to_sun: Vec3, others: impl Iterator<Item = &'a Bounds>, diagonal: f32) -> bool {
    let corners: Vec<Vec3> = others
        .filter(|bounds| !bounds.is_empty())
        .flat_map(|bounds| {
            let (a, b) = (bounds.min, bounds.max);
            [
                Vec3::new(a.x, a.y, a.z),
                Vec3::new(b.x, a.y, a.z),
                Vec3::new(a.x, b.y, a.z),
                Vec3::new(b.x, b.y, a.z),
                Vec3::new(a.x, a.y, b.z),
                Vec3::new(b.x, a.y, b.z),
                Vec3::new(a.x, b.y, b.z),
                Vec3::new(b.x, b.y, b.z),
            ]
        })
        .collect();
    let positions: Vec<Vec3> = prepared.mesh.positions.iter().map(|point| world.transform_point3(*point)).collect();
    let tolerance = diagonal.max(1e-3) * 1e-4;
    for face in &prepared.mesh.faces {
        let points: Vec<Vec3> = face.iter().filter_map(|index| positions.get(*index as usize).copied()).collect();
        let normal = kition_scene_model::mesh::newell_normal(&points);
        let Some(origin) = points.first().copied() else { continue };
        let toward = normal.dot(to_sun);
        if normal == Vec3::ZERO || toward.abs() < 1e-6 {
            continue;
        }
        // A ray from a corner towards the sun crosses the plane when the corner is on its other
        // side.
        if corners.iter().any(|corner| {
            let side = normal.dot(*corner - origin);
            side.abs() > tolerance && (side < 0.0) == (toward > 0.0)
        }) {
            return false;
        }
    }
    true
}

/// Vertices shared by the parts of one object in a light's view.
struct Projected<'a> {
    mesh: &'a Prepared,
    clips: Vec<Vec4>,
    eyes: Vec<Vec3>,
    depths: Vec<f32>,
    mirrored: bool,
    alpha: Option<&'a CasterAlpha>,
    gauze: Option<&'a Gauze>,
}

impl Face {
    fn new(view: Mat4, projection: Mat4, size: u32, orthographic: bool, texel: f32) -> Self {
        let depth_row = -view.row(2);
        Self {
            view,
            view_projection: projection * view,
            depth_row,
            size,
            depth: Vec::new(),
            footprints: Vec::new(),
            filter_radius: penumbra::TILE,
            coverage: coverage::Coverage::default(),
            tile_rows: Vec::new(),
            near: Vec::new(),
            pass: Vec::new(),
            orthographic,
            texel,
        }
    }

    /// Draws the casters' depth. A closed mesh draws only its faces turned away from the light:
    /// its lit side can then never shadow itself (no acne along edges and grazing faces), and
    /// the far side still blocks the light. Open meshes draw both sides, so nothing leaks.
    fn draw(&mut self, casters: &Casters, through: Through, bounds: &[Bounds]) {
        // The nearest depth does not depend on the order: what lets no light through is drawn together.
        let mut solid = Vec::new();
        for (index, (prepared, world)) in casters.iter().enumerate() {
            let matrix = self.view_projection * *world;
            if bounds.get(index).is_some_and(|bounds| outside(matrix, *bounds)) {
                continue;
            }
            // An empty cube face needs neither storage nor filtering.
            if self.depth.is_empty() {
                self.depth = vec![f32::INFINITY; (self.size as usize).saturating_mul(self.size as usize)];
            }
            let alpha = through.alphas.get(index).and_then(Option::as_ref);
            let gauze = through.gauzes.get(index).and_then(Option::as_ref);
            let eye = self.view * *world;
            let soft = !self.tile_rows.is_empty();
            let mirrored = world.determinant() < 0.0;
            if self.orthographic && !soft && alpha.is_none() && gauze.is_none() {
                solid.push(Solid { mesh: prepared, matrix, eye, mirrored });
                continue;
            }
            // A camera rotates the visible strip but never a lamp's view of a hair.
            let rotated = strands::facing(&prepared.mesh, eye, self.orthographic);
            let positions = rotated.as_deref().unwrap_or(&prepared.mesh.positions);
            let ribbons = if soft { strips(prepared) } else { None };
            let parts = if soft && ribbons.is_none() { prepared.shadow_parts() } else { &[] };
            let mut eyes = Vec::new();
            let depths = if prepared.closed || parts.iter().any(|part| part.closed) {
                eyes = positions.iter().map(|point| eye.transform_point3(*point)).collect();
                eyes.iter().map(|p| -p.z).collect()
            } else {
                positions.iter().map(|point| -eye.transform_point3(*point).z).collect()
            };
            let caster = Projected {
                mesh: prepared,
                clips: positions.iter().map(|point| matrix * point.extend(1.0)).collect(),
                eyes,
                depths,
                mirrored,
                alpha,
                gauze,
            };
            // The far side of a closed mesh stands for all of it only where both sides are alike.
            let closed = |closed: bool| closed && gauze.is_none();
            // A closed texture can have different opacity on entry and exit.
            // Keep its two independent texture samples on the regular path.
            let textured = alpha.is_some_and(|a| a.cutoff.is_none() && a.texture.is_some());
            if let Some(ranges) = ribbons {
                for (vertices, triangles) in ranges {
                    let footprint = caster.clips.get(vertices).and_then(|clips| self.coverage.footprint(clips.iter(), self.size as usize));
                    self.draw_part(&caster, false, footprint, triangles);
                }
            } else if parts.is_empty() {
                let footprint = if soft && !(closed(prepared.closed) && textured) {
                    self.coverage.footprint(caster.clips.iter(), self.size as usize)
                } else {
                    None
                };
                self.draw_part(&caster, closed(prepared.closed), footprint, 0..prepared.triangles.len());
            } else {
                for part in parts {
                    let footprint = if closed(part.closed) && textured {
                        None
                    } else {
                        self.coverage.footprint(part.vertices.iter().filter_map(|&i| caster.clips.get(i)), self.size as usize)
                    };
                    self.draw_part(&caster, closed(part.closed), footprint, part.triangles.iter().copied());
                }
            }
        }
        self.draw_solid(&solid);
    }

    fn draw_part(&mut self, caster: &Projected<'_>, closed: bool, footprint: Option<coverage::Footprint>, numbers: impl Iterator<Item = usize>) {
        let alpha = caster.alpha;
        let blended = alpha.is_some_and(|a| a.cutoff.is_none()) || caster.gauze.is_some_and(Gauze::blends);
        // The way to the light: out of the picture, or to where all its rays meet.
        let light =
            if self.orthographic { (-self.depth_row.truncate()).extend(0.0) } else { self.view.inverse().transform_point3(Vec3::ZERO).extend(1.0) };
        if blended && footprint.is_none() && self.near.is_empty() {
            self.near = vec![f32::INFINITY; self.depth.len()];
            self.pass = vec![1.0; self.depth.len()];
        }
        let corner = |index: u32| -> Option<(Vec4, f32)> { Some((*caster.clips.get(index as usize)?, *caster.depths.get(index as usize)?)) };
        if let Some(gauze) = caster.gauze.filter(|gauze| gauze.varies() && footprint.is_none() && self.orthographic && self.tile_rows.is_empty()) {
            return self.draw_varying(caster.mesh, gauze, corner, light, blended, &numbers.collect::<Vec<_>>());
        }
        let room = Cell::default();
        for number in numbers {
            let Some(&([i, j, k], _)) = caster.mesh.triangles.get(number) else { continue };
            // A narrow closed part with uniform alpha accounts for both
            // crossings at the exit without counting projected area twice.
            if closed && (!blended || footprint.is_some()) {
                let (Some(pa), Some(pb), Some(pc)) = (caster.eyes.get(i as usize), caster.eyes.get(j as usize), caster.eyes.get(k as usize)) else {
                    continue;
                };
                let mut normal = (*pb - *pa).cross(*pc - *pa);
                if caster.mirrored {
                    normal = -normal;
                }
                let toward = if self.orthographic { Vec3::Z } else { -*pa };
                if normal.dot(toward) > 0.0 {
                    continue;
                }
            }
            let (Some(a), Some(b), Some(c)) = (corner(i), corner(j), corner(k)) else { continue };
            let mut uvs = caster.mesh.triangle_uvs.get(number).copied();
            let mut skin = alpha.map(Skin::Alpha);
            if let Some(patch) = caster.gauze.and_then(|gauze| gauze.patch(number)) {
                skin = match patch.even(|position| towards(light, position)) {
                    Some(stops) if stops <= 0.0 => continue,
                    Some(stops) if stops >= 1.0 => None,
                    _ => Some(Skin::Nodes(patch, light, &room)),
                };
                uvs = Some([Vec2::ZERO, Vec2::X, Vec2::Y]);
            }
            let (vertices, skin) = ([a, b, c], skin.as_ref());
            if let Some(footprint) = footprint {
                self.coverage.draw(footprint, vertices.map(|v| v.0), uvs, skin, closed && blended);
            } else if !self.orthographic && vertices.iter().any(|v| v.0.z < 0.0) {
                if vertices.iter().any(|v| v.0.z >= 0.0) {
                    self.clipped(vertices, uvs, skin, blended);
                }
            } else {
                self.project(vertices, uvs, skin, blended);
            }
        }
    }

    fn project(&mut self, vertices: [(Vec4, f32); 3], uvs: Option<[Vec2; 3]>, skin: Option<&Skin>, blended: bool) {
        let size = self.size as f32;
        let screen = vertices.map(|(clip, depth)| {
            let ndc = clip.truncate() / clip.w;
            (Vec3::new((ndc.x + 1.0) * 0.5 * size, (1.0 - ndc.y) * 0.5 * size, depth), 1.0 / clip.w)
        });
        match skin {
            None => self.raster(screen, None, &|_| 1.0),
            Some(skin) => self.raster(screen, Some((uvs, blended)), &|place| skin.at(place)),
        }
    }

    /// Draws a triangle's depth. With `alpha` (the corners' texture coordinates, and whether it
    /// blends), `opacity` gives the alpha at a point: clipped casters leave texels below their
    /// cutoff (`opacity` answers 0 there). Only partial transmission needs the second layer.
    fn raster(&mut self, corners: [(Vec3, f32); 3], alpha: Option<(Option<[Vec2; 3]>, bool)>, opacity: &dyn Fn(Option<Vec2>) -> f32) {
        let [(a, _), (b, _), (c, _)] = corners;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if !area.is_finite() || area.abs() < 1e-12 {
            return;
        }
        let size = self.size as i64;
        let min_x = (a.x.min(b.x).min(c.x).floor() as i64).max(0);
        let max_x = (a.x.max(b.x).max(c.x).ceil() as i64).min(size);
        let min_y = (a.y.min(b.y).min(c.y).floor() as i64).max(0);
        let max_y = (a.y.max(b.y).max(c.y).ceil() as i64).min(size);
        if min_x >= max_x || min_y >= max_y {
            return;
        }
        if !self.tile_rows.is_empty() {
            self.touch_tiles(min_x as usize..max_x as usize, min_y as usize..max_y as usize);
        }
        let Some((uvs, blended)) = alpha else {
            let orthographic = self.orthographic;
            return self.rows().triangle(corners, area, min_x..max_x, min_y..max_y, orthographic);
        };
        texels(corners, area, min_x..max_x, min_y..max_y, |x, y, depth, [pa, pb, pc], inverse| {
            let slot = (y * size + x) as usize;
            // Texture coordinates over w are linear across the picture too.
            let uv = uvs.map(|[ta, tb, tc]| (ta * pa + tb * pb + tc * pc) / inverse);
            self.stop(slot, depth, opacity(uv), blended);
        });
    }

    /// Lets a crossing at `depth` stop a share of the light at a texel.
    fn stop(&mut self, slot: usize, depth: f32, opacity: f32, blended: bool) {
        if opacity <= 0.0 {
            return;
        }
        // Opaque texels keep their own depth even under a faint translucent layer.
        if blended && opacity < 1.0 {
            if let (Some(near), Some(pass)) = (self.near.get_mut(slot), self.pass.get_mut(slot)) {
                let (mut z, mut transmission) = (depth, 1. - opacity);
                if z < *near {
                    std::mem::swap(&mut z, near);
                    std::mem::swap(&mut transmission, pass);
                }
                // Keep coincident crossings together. Only overdraw
                // between distinct depths needs extra storage.
                let (size, across) = (self.size as usize, slot % self.size.max(1) as usize);
                if z.is_finite() && (z == *near || !self.coverage.crossing(size, across, slot / size.max(1), z, 1. - transmission)) {
                    *pass *= transmission;
                }
            }
            return;
        }
        if let Some(stored) = self.depth.get_mut(slot)
            && depth < *stored
        {
            *stored = depth;
        }
    }

    /// The share of a point's filter footprint that the light reaches, or `None` when the point
    /// is outside this face.
    fn visibility(&self, point: Vec3, normal: Vec3, to_light: Vec3, map: &ShadowMap, phase: Option<usize>) -> Option<f32> {
        let depth = self.depth_row.dot(point.extend(1.0));
        if self.depth.is_empty() || depth <= 0.0 {
            return None;
        }
        // A texel's world size where the point is.
        let texel = if self.orthographic { self.texel } else { self.texel * depth };
        // Move the point off its surface, then allow for the texel's slope across it.
        // The local-light filter compares against the receiver plane itself.
        let shift = if map.source_radius > 0.0 { Vec3::ZERO } else { normal * texel * 1.5 };
        let clip = self.view_projection * (point + shift).extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0 {
            return None;
        }
        let size = self.size as f32;
        let (sx, sy) = ((ndc.x + 1.0) * 0.5 * size, (1.0 - ndc.y) * 0.5 * size);
        let shifted = depth + self.depth_row.truncate().dot(shift);
        if map.source_radius > 0.0 {
            return Some(self.penumbra(Vec2::new(sx, sy), normal, shifted, map, phase));
        }
        let cosine = normal.dot(to_light).clamp(0.05, 1.0);
        let slope = (1.0 - cosine * cosine).sqrt() / cosine;
        let (softness, taps) = (map.softness, map.taps);
        let reference = shifted - texel * (1.0 + 2.0 * slope.min(8.0));
        let spread = if self.orthographic { softness } else { softness / depth.max(0.1) }.clamp(0.75, 6.0);
        if self.orthographic && taps >= 4 {
            return Some(self.sun_disc(Vec2::new(sx, sy), reference, spread * taps as f32 * 0.5, phase));
        }
        // The material viewport and hard local lights use the regular grid.
        let middle = (taps as f32 - 1.0) / 2.0;
        let (size, stride) = (self.size as i64, self.size as usize);
        let mut lit = 0.0f32;
        for j in 0..taps {
            let y = (sy + (j as f32 - middle) * spread) as i64;
            if y < 0 || y >= size {
                lit += taps as f32;
                continue;
            }
            let start = y as usize * stride;
            let row = self.depth.get(start..start + stride).unwrap_or(&[]);
            for i in 0..taps {
                let x = (sx + (i as f32 - middle) * spread) as i64;
                if x < 0 || x >= size {
                    lit += 1.0;
                } else if reference <= row.get(x as usize).copied().unwrap_or(f32::INFINITY) {
                    // Apply only crossings between the light and the receiver.
                    let slot = start + x as usize;
                    let behind = self.near.get(slot).is_some_and(|near| reference > *near);
                    lit += if behind {
                        let extra = self.coverage.blocker(x as usize, y as usize, 1., Vec2::ZERO, reference, (0., 0.)).0;
                        self.pass.get(slot).copied().unwrap_or(1.) * (1. - extra)
                    } else {
                        1.
                    };
                }
            }
        }
        Some(lit / (taps * taps) as f32)
    }
}

/// An up vector not parallel to `direction`.
fn up_for(direction: Vec3) -> Vec3 {
    if direction.cross(Vec3::Z).length_squared() < 1e-6 { Vec3::Y } else { Vec3::Z }
}

/// Where one depth picture of a light looks: its view and projection, its size in texels, and a
/// texel's world size (at one metre in front of the light, or everywhere when orthographic).
#[derive(Debug, Clone, Copy)]
pub struct FacePlan {
    pub view: Mat4,
    pub projection: Mat4,
    pub size: u32,
    pub orthographic: bool,
    pub texel: f32,
}

/// The depth pictures a light's shadow map is made of, before anything is drawn into them (the
/// GPU viewport draws them itself, the same way).
#[derive(Debug, Clone)]
pub struct ShadowPlan {
    pub faces: Vec<FacePlan>,
    /// Where a cube map is centred (point and area lights): lookups choose the face by the
    /// largest axis of the direction from it.
    pub centre: Option<Vec3>,
    /// The light's radius in texels at one metre, for the filter width.
    pub softness: f32,
    /// Filter taps per side.
    pub taps: u32,
}

impl ShadowPlan {
    /// The pictures of one light at `position` shining along `direction` (unit), over `bounds`,
    /// with `size` texels per side (cube faces get half), filtered with `taps` × `taps` lookups.
    pub fn new(kind: LightKind, position: Vec3, direction: Vec3, spot_size: f32, radius: f32, bounds: Bounds, size: u32, taps: u32) -> Option<Self> {
        let taps = taps.clamp(1, 6);
        if bounds.is_empty() {
            return None;
        }
        let size = size.clamp(64, 4096);
        let centre = bounds.center();
        let reach = (bounds.size().length() / 2.0).max(0.01);
        match kind {
            LightKind::Sun => {
                let eye = centre - direction * reach * 2.0;
                let view = Mat4::look_at_rh(eye, centre, up_for(direction));
                let projection = Mat4::orthographic_rh(-reach, reach, -reach, reach, 0.0, reach * 4.0);
                let face = FacePlan { view, projection, size, orthographic: true, texel: 2.0 * reach / size as f32 };
                // A sun's softness is its angle (radius stands for it): a little blur only.
                Some(Self { faces: vec![face], centre: None, softness: 1.0 + radius * 4.0, taps })
            }
            LightKind::Spot => {
                let far = (position.distance(centre) + reach).max(0.1);
                let fov = (spot_size + 0.1).clamp(0.05, 3.0);
                let view = Mat4::look_at_rh(position, position + direction, up_for(direction));
                let projection = Mat4::perspective_rh(fov, 1.0, far * 1e-4, far * 1.01);
                let texel = 2.0 * (fov / 2.0).tan() / size as f32;
                let face = FacePlan { view, projection, size, orthographic: false, texel };
                Some(Self { faces: vec![face], centre: None, softness: radius / texel.max(1e-6) * 0.5, taps })
            }
            LightKind::Point | LightKind::Area => {
                let size = (size / 2).max(64);
                let far = (position.distance(centre) + reach).max(0.1);
                let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, far * 1e-4, far * 1.01);
                // The two-tap preview on CPU and GPU chooses a face before the normal offset.
                // Overlap each edge by three texels for that offset in perspective and three
                // for half the maximum filter spread. Keep the allocation per face unchanged.
                let scale = if taps == 2 { 1.0 - 2.0 * 6.0 / size as f32 } else { 1.0 };
                let projection = Mat4::from_scale(Vec3::new(scale, scale, 1.0)) * projection;
                let texel = 2.0 / (size as f32 * scale);
                let axes = [
                    (Vec3::X, Vec3::NEG_Z),
                    (Vec3::NEG_X, Vec3::NEG_Z),
                    (Vec3::Y, Vec3::NEG_Z),
                    (Vec3::NEG_Y, Vec3::NEG_Z),
                    (Vec3::Z, Vec3::Y),
                    (Vec3::NEG_Z, Vec3::Y),
                ];
                let faces = axes
                    .iter()
                    .map(|(forward, up)| FacePlan {
                        view: Mat4::look_at_rh(position, position + *forward, *up),
                        projection,
                        size,
                        orthographic: false,
                        texel,
                    })
                    .collect();
                Some(Self { faces, centre: Some(position), softness: radius / texel * 0.5, taps })
            }
        }
    }
}

impl ShadowMap {
    /// The map of one light at `position` shining along `direction` (unit), over `bounds`, with
    /// `size` texels per side (cube faces get half), filtered with `taps` × `taps` lookups.
    /// `alphas` says how each caster lets light through (none: opaque; may be empty).
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        kind: LightKind,
        position: Vec3,
        direction: Vec3,
        spot_size: f32,
        radius: f32,
        bounds: Bounds,
        casters: &Casters,
        alphas: &[Option<CasterAlpha>],
        size: u32,
        taps: u32,
    ) -> Option<Self> {
        Self::build_through(kind, position, direction, spot_size, radius, bounds, casters, Through { alphas, gauzes: &[] }, size, taps)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_through(
        kind: LightKind,
        position: Vec3,
        direction: Vec3,
        spot_size: f32,
        radius: f32,
        bounds: Bounds,
        casters: &Casters,
        through: Through,
        size: u32,
        taps: u32,
    ) -> Option<Self> {
        if casters.is_empty() {
            return None;
        }
        let plan = ShadowPlan::new(kind, position, direction, spot_size, radius, bounds, size, taps)?;
        // Two-tap maps are the material viewport, whose filter matches the GPU.
        let source_radius = if plan.taps >= 4 && radius.is_finite() {
            match kind {
                LightKind::Sun => 0.0,
                LightKind::Area => radius * 0.5,
                LightKind::Point | LightKind::Spot => radius,
            }
        } else {
            0.0
        };
        if source_radius > 0.0 {
            // Every face asks for the casters' parts: make them once.
            parallel::map(casters, 1, |(prepared, _)| prepared.shadow_parts().len());
        }
        let local_bounds = local_bounds(casters);
        let faces = parallel::map(&plan.faces, 1, |face| {
            // Overlap cube faces so the whole filter footprint sees actual
            // geometry at a seam. Keep the allocation per face unchanged.
            let mut projection = face.projection;
            let mut texel = face.texel;
            // A fixed texel limit makes area shadows sharper as the map
            // resolution rises. Reserve the same angular span per face.
            let filter_radius = if kind == LightKind::Area { (face.size as usize / 16).clamp(penumbra::TILE, 64) } else { penumbra::TILE };
            if source_radius > 0.0 && plan.centre.is_some() {
                let scale = 1.0 - 2.0 * (filter_radius as f32 + 2.0) / face.size as f32;
                projection = Mat4::from_scale(Vec3::new(scale, scale, 1.0)) * projection;
                texel /= scale;
            }
            let mut drawn = Face::new(face.view, projection, face.size, face.orthographic, texel);
            if source_radius > 0.0 {
                drawn.filter_radius = filter_radius;
                drawn.begin_footprints();
            }
            drawn.draw(casters, through, &local_bounds);
            if source_radius > 0.0 {
                drawn.prepare_footprints();
            } else {
                drawn.coverage.pack();
            }
            Arc::new(drawn)
        });
        Some(Self { faces, centre: plan.centre, softness: plan.softness, taps: plan.taps, source_radius, rectangle: None, wide: None })
    }

    /// The same map for a sun seen under `angle` degrees, which shines on `casters`. The viewport's
    /// coarser filter leaves suns points.
    pub(crate) fn with_width(mut self, angle: f32, casters: &Casters) -> Self {
        self.wide = self.faces.last().filter(|face| face.orthographic && self.taps >= 4).and_then(|face| Wide::of(angle, face.depth_row, casters));
        self
    }

    /// Its depth pictures: six around a point or an area light, one ahead of a spot.
    pub fn panes(&self) -> impl Iterator<Item = Pane<'_>> {
        self.faces.iter().map(|face| Pane {
            view: face.view,
            view_projection: face.view_projection,
            depth_row: face.depth_row,
            size: face.size,
            texel: face.texel,
            reach: face.filter_radius as u32,
            depth: &face.depth,
            near: &face.near,
            pass: &face.pass,
            areas: &face.footprints,
            coverage: face.coverage.partial(),
        })
    }

    /// The lamp's radius in texels a metre away, its radius where its shadows have soft edges, or 0,
    /// and how many places a hard one is looked up at each way.
    pub fn filter(&self) -> (f32, f32, u32) {
        (self.softness, self.source_radius, self.taps)
    }

    /// How much of the light reaches `point` (0 in full shadow, 1 fully lit).
    pub fn visibility(&self, point: Vec3, normal: Vec3, to_light: Vec3) -> f32 {
        self.sample(point, normal, to_light, None)
    }

    pub(super) fn sample(&self, point: Vec3, normal: Vec3, to_light: Vec3, phase: Option<usize>) -> f32 {
        let normal = if normal.dot(to_light) < 0.0 { -normal } else { normal };
        match self.centre {
            Some(centre) => {
                // The cube face the point is on, by the largest axis of its direction.
                let offset = point - centre;
                let abs = offset.abs();
                let index = if abs.x >= abs.y && abs.x >= abs.z {
                    if offset.x >= 0.0 { 0 } else { 1 }
                } else if abs.y >= abs.z {
                    if offset.y >= 0.0 { 2 } else { 3 }
                } else if offset.z >= 0.0 {
                    4
                } else {
                    5
                };
                self.faces.get(index).and_then(|face| face.visibility(point, normal, to_light, self, phase)).unwrap_or(1.0)
            }
            None => match self.wide {
                Some(wide) => self.widened(wide, point, normal, to_light, phase),
                None => self.nested(point, normal, to_light, phase),
            },
        }
    }
}

/// Consecutive quad strips have two new vertices per step and four at
/// the start of each strip. Recognising this layout lets large coats keep
/// fractional coverage without building two vectors per strand.
fn strips(mesh: &Prepared) -> Option<impl Iterator<Item = (std::ops::Range<usize>, std::ops::Range<usize>)> + '_> {
    let faces = &mesh.mesh.faces;
    if mesh.closed || faces.len() < 8192 || mesh.triangles.len() != 2 * faces.len() {
        return None;
    }
    let mut end = 0;
    for face in faces {
        let &[a, b, c, d] = face.as_slice() else { return None };
        let mut vertices = [a, b, c, d];
        vertices.sort_unstable();
        let [start, x, y, z] = vertices.map(|v| v as usize);
        if z >= mesh.mesh.positions.len() || !(start == end || (end > 0 && start + 2 == end)) || [x, y, z] != [start + 1, start + 2, start + 3] {
            return None;
        }
        end = z + 1;
    }
    let mut next = 0;
    let mut first = 0;
    Some(std::iter::from_fn(move || {
        let start = first;
        let mut end = start + 4;
        let index = next;
        faces.get(next)?;
        next += 1;
        while let Some(face) = faces.get(next) {
            if face.iter().all(|v| *v as usize >= end) {
                break;
            }
            end += 2;
            next += 1;
        }
        first = end;
        Some((start..end, 2 * index..2 * next))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_scene_model::Primitive;

    #[test]
    fn area_filter_width_changes_smoothly_where_two_depths_meet() {
        let strip = Arc::new(Prepared::new(Primitive::Plane { size: 1. }.build().unwrap()));
        let pose = |x, z, width| Mat4::from_translation(Vec3::new(x, 0., z)) * Mat4::from_scale(Vec3::new(width, 2., 1.));
        let casters = [(strip.clone(), pose(-0.09, 1.2, 0.18)), (strip, pose(0.11, 0.36, 0.14))];
        let lamp = Vec3::Z * 4.;
        let mut map = ShadowMap::build(LightKind::Area, lamp, Vec3::NEG_Z, 1., 2., caster_bounds(&casters), &casters, &[], 2048, 4).unwrap();
        map.rectangle = Some([Vec3::X, Vec3::Y]);
        let sample = |i: i32| {
            let p = Vec3::X * (i as f32 / 4096.);
            map.visibility(p, Vec3::Z, (lamp - p).normalize())
        };
        let mut previous = sample(-1000);
        for i in -999..1000 {
            let next = sample(i);
            assert!((next - previous).abs() < 0.04, "{previous} to {next} at {i}");
            previous = next;
        }
    }

    #[test]
    fn area_filter_width_does_not_pull_in_a_low_ledge_outside_the_light_cone() {
        // The overhead strip at z=1.2 blocks 0.09 / 0.60 of the emitter.
        // At z=0.04 its rays only reach x=±0.01, clear of the ledge.
        let mesh = Arc::new(Prepared::new(Primitive::Plane { size: 1. }.build().unwrap()));
        let strip = |x, z, width| (mesh.clone(), Mat4::from_translation(Vec3::new(x, 0., z)) * Mat4::from_scale(Vec3::new(width, 2., 1.)));
        let casters = [strip(-0.13, 1.2, 0.09), strip(0.09, 0.04, 0.14)];
        let mut map = ShadowMap::build(LightKind::Area, Vec3::Z * 4., Vec3::NEG_Z, 1., 2., caster_bounds(&casters), &casters, &[], 2048, 4).unwrap();
        map.rectangle = Some([Vec3::X, Vec3::Y]);
        let visible = map.visibility(Vec3::ZERO, Vec3::Z, Vec3::Z);
        assert!((visible - 0.85).abs() < 0.08, "{visible}");
    }

    #[test]
    fn area_filter_width_tracks_the_projected_lamp() {
        // At z = 1.2 the rays from the origin to a 2 m wide lamp at z = 4
        // span 0.6 m. A 0.18 m strip therefore leaves 70% of the lamp visible.
        let strip = Arc::new(Prepared::new(Primitive::Plane { size: 1. }.build().unwrap()));
        let transform = Mat4::from_translation(Vec3::Z * 1.2) * Mat4::from_scale(Vec3::new(0.18, 2., 1.));
        let casters = [(strip, transform)];
        for size in [512, 1024, 2048] {
            let mut map =
                ShadowMap::build(LightKind::Area, Vec3::Z * 4., Vec3::NEG_Z, 1., 2., caster_bounds(&casters), &casters, &[], size, 4).unwrap();
            map.rectangle = Some([Vec3::X, Vec3::Y]);
            let visible = map.visibility(Vec3::ZERO, Vec3::Z, Vec3::Z);
            assert!((visible - 0.7).abs() < 0.08, "{visible} at {size}");
        }
    }

    #[test]
    fn four_subpixel_phases_cover_the_disc_and_leave_unused_faces_empty() {
        let plane = Arc::new(Prepared::new(Primitive::Plane { size: 2.0 }.build().unwrap()));
        let casters = [(plane, Mat4::from_translation(Vec3::Z * 1.5))];
        let source = Vec3::Z * 4.0;
        let map = ShadowMap::build(LightKind::Point, source, Vec3::NEG_Z, 1.0, 0.8, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
        assert_eq!(map.faces.iter().filter(|face| !face.depth.is_empty()).count(), 1);
        for i in 120..200 {
            let p = Vec3::new(i as f32 * 0.01, 0.12, 0.0);
            let light = (source - p).normalize();
            let full = map.visibility(p, Vec3::Z, light);
            let split = (0..4).map(|phase| map.sample(p, Vec3::Z, light, Some(phase))).sum::<f32>() * 0.25;
            assert!((full - split).abs() < 1e-6);
        }
    }

    #[test]
    fn a_run_of_texels_draws_the_same_depths_as_the_texels_one_by_one() {
        let mut seed = 7u32;
        let mut random = |scale: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0 * scale
        };
        let mut covered = 0;
        for number in 0..4000 {
            let reach = [3.0, 14.0, 90.0, 400.0][number % 4];
            let corner = Vec3::new(random(140.0) - 20.0, random(140.0) - 20.0, random(30.0));
            let mut points = [0, 1, 2].map(|_| corner + Vec3::new(random(reach) - 0.5 * reach, random(reach) - 0.5 * reach, random(4.0)));
            if number % 5 == 0 {
                // Corners on texel centres and level edges.
                points = points.map(|p| Vec3::new(p.x.floor() + 0.5, p.y.floor() + 0.5, p.z));
                points[1].y = points[0].y;
            }
            let draw = |alpha| {
                let mut face = Face::new(Mat4::IDENTITY, Mat4::IDENTITY, 100, true, 1.0);
                face.depth = vec![f32::INFINITY; 100 * 100];
                face.raster(points.map(|p| (p, 1.0)), alpha, &|_| 1.0);
                face.depth
            };
            for (at, (run, single)) in draw(None).into_iter().zip(draw(Some((None, false)))).enumerate() {
                assert_eq!(run.is_finite(), single.is_finite(), "triangle {number} {points:?} at {}, {}", at % 100, at / 100);
                if run.is_finite() {
                    covered += 1;
                    assert!((run - single).abs() < 2e-3, "triangle {number} at {}, {}: {run}, {single}", at % 100, at / 100);
                }
            }
        }
        assert!(covered > 100_000, "{covered} texels");
    }

    #[test]
    fn a_sun_map_shadows_the_floor_behind_a_cube() {
        let cube = Arc::new(Prepared::new(Primitive::Cube { size: 2.0 }.build().unwrap()));
        let floor = Arc::new(Prepared::new(Primitive::Plane { size: 12.0 }.build().unwrap()));
        let casters = vec![(cube, Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0))), (floor, Mat4::IDENTITY)];
        let direction = Vec3::new(0.0, -1.0, -1.0).normalize();
        let map = ShadowMap::build(LightKind::Sun, Vec3::ZERO, direction, 0.7, 0.1, caster_bounds(&casters), &casters, &[], 512, 4).unwrap();
        let to_light = -direction;
        assert_eq!(map.visibility(Vec3::new(0.0, -2.5, 0.0), Vec3::Z, to_light), 0.0, "in the cube's shadow");
        assert_eq!(map.visibility(Vec3::new(3.5, 0.0, 0.0), Vec3::Z, to_light), 1.0, "open floor");
        assert_eq!(map.visibility(Vec3::new(0.0, 0.0, 2.0), Vec3::Z, to_light), 1.0, "the cube's lit top does not shadow itself");
    }

    #[test]
    fn a_point_light_shadows_through_its_cube_faces() {
        let cube = Arc::new(Prepared::new(Primitive::Cube { size: 2.0 }.build().unwrap()));
        let floor = Arc::new(Prepared::new(Primitive::Plane { size: 20.0 }.build().unwrap()));
        let casters = vec![(cube, Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0))), (floor, Mat4::IDENTITY)];
        let light = Vec3::new(0.0, 4.0, 3.0);
        let map = ShadowMap::build(LightKind::Point, light, Vec3::NEG_Z, 0.7, 0.05, caster_bounds(&casters), &casters, &[], 1024, 4).unwrap();
        let behind = Vec3::new(0.0, -2.0, 0.0);
        let beside = Vec3::new(4.0, 4.0, 0.0);
        assert_eq!(map.visibility(behind, Vec3::Z, (light - behind).normalize()), 0.0);
        assert_eq!(map.visibility(beside, Vec3::Z, (light - beside).normalize()), 1.0);
    }
}
