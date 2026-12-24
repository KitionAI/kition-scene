//! Animated, image-free detail in a fast camera render. All positions come
//! from the camera and the evaluated mesh, independently of object names.
use crate::{Canvas, NONE, Prepared, Projector};
use Procedural::{Arch, Boulder, Cloth, Cloud, Flowers, Foliage, Grass, Lake, Masonry, Mountain, None as Plain, River, Rock, Tiles, Waterfall};
use glam::{Mat4, Vec2, Vec3, vec3 as v};
use kition_scene_model::{Bounds, Id, LightKind, Object, ObjectData, Scene, node_tree::Tree, parallel, scene::Procedural};
use kition_scene_shader::{Pictures, Point, Program, Space};
use std::{collections::HashMap, sync::Arc};

/// Small, bounded lists of effects which reach beyond their source mesh.
/// A boulder disturbs the water, an arch shades its opening and a falling
/// sheet scatters spray even when a different object is behind the mist.
#[derive(Default)]
pub(super) struct Terrain {
    time: f32,
    /// Towards the scene's sun.
    sun: Vec3,
    environment: bool,
    surfaces: HashMap<Id, (Procedural, Bounds)>,
    water_gloss: HashMap<Id, f32>,
    courses: HashMap<Id, Course>,
    boulders: Vec<Bounds>,
    sheets: HashMap<Id, Sheet>,
    /// The scene has clouds of its own.
    clouds: bool,
    falls: Vec<Bounds>,
    arches: Vec<Bounds>,
    /// How much light a metre of the world's volume takes, where the world has one.
    haze: Option<f32>,
}

/// How much light a metre of the landscape's own air takes, up to 60 m above the ground.
const AIR: f32 = 0.00115;

/// The world's volume at the origin, at the scene's time: what a metre of it takes from the light.
fn haze(scene: &Scene) -> Option<f32> {
    let group = scene.node_group(scene.world.volume?).filter(|group| group.tree == Tree::Shader)?;
    let program = Program::new(scene, group, &mut Pictures::default());
    if !program.has_volume() {
        return None;
    }
    let lobes = program.eval_volume(&Point::at(Vec3::ZERO, Vec3::Z), &Space::identity()).volume;
    let taken = lobes.iter().map(|lobe| (lobe.absorption + lobe.scattering).element_sum() / 3.).sum::<f32>();
    taken.is_finite().then_some(taken.max(0.))
}

/// Clouds stand kilometres above the land: no shadow of theirs falls on it.
pub(super) fn is_cloud(scene: &Scene, object: &Object) -> bool {
    object.material.and_then(|id| scene.material(id).ok()).is_some_and(|material| material.procedural == Cloud)
}

impl Terrain {
    pub(super) fn gather(scene: &Scene, meshes: &[(&Object, Arc<Prepared>, Mat4)]) -> Self {
        let timeline = scene.animation.timeline;
        let time = (timeline.frame as f32 - 1.) / timeline.fps.max(0.001);
        let sun = scene
            .objects
            .iter()
            .find(|object| !object.hidden && matches!(&object.data, ObjectData::Light(light) if light.kind == LightKind::Sun))
            .and_then(|object| scene.world_matrix(object.id).ok())
            .map_or(v(0.4, -0.5, 0.77), |world| world.transform_vector3(Vec3::Z).normalize_or(Vec3::Z));
        let mut terrain = Self { time, sun, environment: scene.world.image.is_some(), haze: haze(scene), ..Self::default() };
        let materials: HashMap<_, _> = scene.materials.iter().map(|m| (m.id, m)).collect();
        for (object, prepared, world) in meshes {
            let Some(&material) = object.material.and_then(|id| materials.get(&id)) else { continue };
            let paint = material.procedural;
            if paint == Plain {
                continue;
            }
            let bounds = prepared.mesh.bounds(*world);
            if bounds.is_empty() || !bounds.size().is_finite() {
                continue;
            }
            terrain.surfaces.insert(object.id, (paint, bounds));
            match paint {
                Boulder if terrain.boulders.len() < 32 => terrain.boulders.push(bounds),
                Waterfall => {
                    let sheet = Sheet::measure(&prepared.mesh.positions, *world, bounds);
                    terrain.sheets.insert(object.id, sheet);
                    if terrain.falls.len() < 8 {
                        terrain.falls.push(sheet.impact(bounds));
                    }
                }
                River | Lake => {
                    let gloss = (1. - material.roughness.clamp(0., 1.)).powi(2);
                    terrain.water_gloss.insert(object.id, gloss);
                    if let Some(course) = (paint == River).then(|| Course::measure(prepared, *world, bounds)).flatten() {
                        terrain.courses.insert(object.id, course);
                    }
                }
                Cloud => terrain.clouds = true,
                Arch if terrain.arches.len() < 8 => terrain.arches.push(bounds),
                _ => {}
            }
        }
        terrain
    }

    /// The sky in a direction. Where the scene has clouds of its own, no others are painted.
    fn sky(&self, ray: Vec3) -> Vec3 {
        if self.clouds { clear_sky(ray) } else { sky(ray, self.time) }
    }

    fn spray(&self, eye: Vec3, ray: Vec3, depth: f32, mut color: Vec3) -> Vec3 {
        for &fall in &self.falls {
            let tall = tallness(fall);
            if tall < 1. {
                let thick = mist(eye, ray, depth, self.time, fall).clamp(0., 0.92);
                color = color.lerp(v(0.72, 0.968, 1.18), thick * (1. - tall));
            }
            if tall > 0. {
                let (thick, lit) = puffs(eye, ray, depth, self.time, fall, self.sun);
                color = color.lerp(v(0.36, 0.52, 0.71).lerp(v(0.86, 0.94, 1.03), lit), thick * tall);
            }
        }
        color
    }

    /// The light of a see-through surface `depth` ahead: its detail and the air before it. The spray of
    /// the falls is added once for all of them, by [`finish`].
    pub(super) fn before(&self, sight: &Sight, x: f32, y: f32, depth: f32, id: Id, light: Vec3) -> Vec3 {
        let (origin, ray) = sight.ray(x, y);
        shade(self, id, origin + ray * depth, ray, depth, sight.footprint(depth), self.time, light)
    }

    /// The light of a surface that a reflected ray meets: its detail and the air before it, without the spray.
    pub(super) fn air(&self, id: Id, origin: Vec3, ray: Vec3, distance: f32, roughness: f32, light: Vec3) -> Vec3 {
        shade(self, id, origin + ray * distance, ray, distance, distance * roughness * roughness, self.time, light)
    }

    // The reflected ray starts at the mirror. Its first solid surface limits
    // spray just as camera depth does in the primary pass, after the see-through
    // ones before it: their light, and how much they leave of what is behind. Shade
    // one solid hit: the camera's shutter, exposure and focus still run once on the final image.
    pub(super) fn reflected(
        &self,
        origin: Vec3,
        ray: Vec3,
        hit: Option<(Id, f32, Vec3)>,
        (veil, clear): (Vec3, f32),
        roughness: f32,
        world: Vec3,
    ) -> Vec3 {
        let (depth, color) = match hit {
            Some((id, distance, light)) => (distance, self.air(id, origin, ray, distance, roughness, light)),
            None if self.environment => (f32::INFINITY, world),
            None => (f32::INFINITY, self.sky(ray)),
        };
        self.spray(origin, ray, depth, veil + color * clear)
    }
}

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn hash(x: u32, y: u32) -> f32 {
    let mut n: u32 = x.wrapping_mul(1597334677) ^ y.wrapping_mul(3812015801);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    (n >> 8) as f32 / 16777216.
}
fn hash3(x: i32, y: i32, z: i32, k: u32) -> f32 {
    hash(
        (x as u32).wrapping_mul(73856093) ^ (z as u32).wrapping_mul(83492791),
        (y as u32).wrapping_mul(19349663).wrapping_add(k.wrapping_mul(2654435761)),
    )
}
// Nearest and second-nearest jittered cell in space. Returns both distances,
// the offset from the nearest centre, and a stable number for that cell.
fn cells(p: Vec3) -> (f32, f32, Vec3, f32) {
    let base = p.floor();
    let f = p - base;
    let (bx, by, bz) = (base.x as i32, base.y as i32, base.z as i32);
    let (mut near, mut next, mut from, mut id) = (f32::MAX, f32::MAX, Vec3::ZERO, 0.);
    for k in -1..=1 {
        for j in -1..=1 {
            for i in -1..=1 {
                let (x, y, z) = (bx + i, by + j, bz + k);
                let centre =
                    v(i as f32, j as f32, k as f32) + v(0.1 + 0.8 * hash3(x, y, z, 1), 0.1 + 0.8 * hash3(x, y, z, 2), 0.1 + 0.8 * hash3(x, y, z, 3));
                let d = (f - centre).length();
                if d < near {
                    next = near;
                    near = d;
                    from = f - centre;
                    id = hash3(x, y, z, 4);
                } else if d < next {
                    next = d;
                }
            }
        }
    }
    (near, next, from, id)
}
fn noise(x: f32, y: f32) -> f32 {
    let i = x.floor();
    let j = y.floor();
    let u = x - i;
    let t = y - j;
    let u = u * u * (3. - 2. * u);
    let t = t * t * (3. - 2. * t);
    let (i, j) = ((i as i32).wrapping_add(1000000) as u32, (j as i32).wrapping_add(1000000) as u32);
    (hash(i, j) * (1. - u) + hash(i.wrapping_add(1), j) * u) * (1. - t)
        + (hash(i, j.wrapping_add(1)) * (1. - u) + hash(i.wrapping_add(1), j.wrapping_add(1)) * u) * t
}
fn field(x: f32, y: f32) -> f32 {
    0.55 * noise(x, y) + 0.26 * noise(-1.71 * y + 0.91 * x, 0.91 * y + 1.71 * x) + 0.13 * noise(4.67 * x, 4.67 * y) + 0.06 * noise(11. * x, 11. * y)
}
// Two scales of billows travel together. A second sample higher in the
// cloud gives a darker base and a sunlit edge without clipping the whites.
fn cloud_field(x: f32, y: f32) -> f32 {
    0.62 * field(x, y) + 0.28 * field(x * 3.1, y * 3.1) + 0.10 * field(x * 12., y * 12.)
}

/// A cloudless day: pale at the horizon, deep blue overhead.
fn clear_sky(ray: Vec3) -> Vec3 {
    let h = ray.normalize_or(Vec3::Z).z;
    let low = v(0.230, 0.490, 0.850).lerp(v(0.086, 0.246, 0.620), ramp(-0.02, 0.27, h));
    let mid = low.lerp(v(0.024, 0.140, 0.480), ramp(0.16, 0.50, h));
    mid.lerp(v(0.003, 0.092, 0.375), ramp(0.36, 0.80, h))
}
fn sky(ray: Vec3, time: f32) -> Vec3 {
    let dir = ray.normalize();
    let h = dir.z.max(0.035);
    let horizon = v(0.33, 0.63, 1.04).lerp(v(0.003, 0.112, 0.51), ramp(-0.06, 0.30, h));
    let blue = horizon.lerp(v(0.004, 0.042, 0.32), ramp(0.18, 0.78, h));
    // Perspective compresses the distant banks. Limit the projection at
    // low elevation to avoid thin, flickering streaks against the horizon.
    let spread = 1. / (h + 0.19);
    let x = dir.x * 1.38 * spread + time * 0.009 + 0.86;
    let y = dir.y * 1.08 * spread;
    // High, wind-sheared ice clouds remain visible through the gaps in
    // the lower cloud bank. Advect both the strands and their curvature.
    let u = dir.x * spread + time * 0.027;
    let w = y - time * 0.014;
    let shear = noise(u * 1.6, w * 1.2);
    let strands = noise(u * 3.2, w * 12. + 2.4 * shear);
    let veil = ramp(0.39, 0.84, strands) * ramp(0.11, 0.25, h) * ramp(0.76, 0.43, h);
    let clear = blue.lerp(v(0.61, 0.78, 1.), veil * 0.076);
    let vapor = cloud_field(x, y);
    let density = ramp(0.595, 0.651, vapor) * ramp(0.04, 0.14, h) * ramp(0.78, 0.34, h);
    if density <= 0. {
        return clear;
    }
    let overhead = cloud_field(x * 0.957 - 0.048, y * 0.957);
    let light = ramp(-0.065, 0.13, vapor - overhead);
    let cloud = v(0.19, 0.33, 0.59).lerp(v(0.86, 0.93, 1.08), light);
    clear.lerp(cloud, density)
}
// Across a falling sheet, follow each streamline at a fixed fraction of
// its width. The two end sections are measured after posing the mesh.
// Store only the four numbers needed per pixel, plus the impact ordinate.
#[derive(Clone, Copy)]
struct Sheet {
    top: f32,
    bottom: f32,
    top_width: f32,
    bottom_width: f32,
    landing: f32,
}

impl Sheet {
    fn measure(positions: &[Vec3], world: Mat4, bounds: Bounds) -> Self {
        let mut crest = Bounds::EMPTY;
        let mut toe = Bounds::EMPTY;
        // The lip may be slightly uneven. Keep the sampling bands narrow
        // enough to distinguish the foot from an overhanging shelf.
        let band = bounds.size().z * 0.015;
        for &point in positions {
            let p = world.transform_point3(point);
            if !p.is_finite() {
                continue;
            }
            if p.z >= bounds.max.z - band {
                crest = crest.with(p);
            }
            if p.z <= bounds.min.z + band {
                toe = toe.with(p);
            }
        }
        let wide = |section: Bounds| if section.size().x > 0.001 { section } else { bounds };
        let crest = wide(crest);
        let toe = wide(toe);
        Self { top: crest.center().x, bottom: toe.center().x, top_width: crest.size().x, bottom_width: toe.size().x, landing: toe.min.y }
    }

    fn lane(self, x: f32, fraction: f32) -> f32 {
        let centre = self.top + fraction * (self.bottom - self.top);
        let width = self.top_width + fraction * (self.bottom_width - self.top_width);
        (x - centre) * (self.top_width / width.max(0.001))
    }

    fn impact(self, bounds: Bounds) -> Bounds {
        let half = self.bottom_width * 0.5;
        Bounds { min: v(self.bottom - half, self.landing, bounds.min.z), max: v(self.bottom + half, self.landing, bounds.max.z) }
    }
}

fn rush(p: Vec3, t: f32, c: Vec3, bounds: Bounds, sheet: Option<&Sheet>) -> Vec3 {
    let drop = (bounds.max.z - p.z).max(0.);
    let fraction = (drop / bounds.size().z.max(0.001)).min(1.);
    let x = sheet.map_or(p.x - bounds.center().x, |s| s.lane(p.x, fraction));
    // Time of fall from the crest, under constant acceleration.
    let age = (drop / 4.905).sqrt();
    let u = age - t;
    let lane = x + 0.11 * (x * 1.74 + age * 4.).sin();
    // Broad lanes start at persistent gaps in the lip. Smaller bursts
    // travel down each lane with the water, in time-of-flight coordinates.
    let flow = noise(lane * 0.76, u * 1.3);
    let bubbles = noise(lane * 3.2, u * 4.9);
    let foam = 0.19 * flow + 0.114 * bubbles + 0.696 * noise(lane * 0.44, 2.3);
    let f = ramp(0.31, 0.71, foam + 0.053 * ramp(8., 0., drop));
    let spray = ramp(0.57, 0.83, noise(17. * lane, u * 9.)) * 0.28;
    let light = (0.58 + 0.34 * c.y).clamp(0.55, 1.1);
    // Water that runs much further than it falls is broken all over.
    let run = ramp(2.5, 5., bounds.size().y / bounds.size().z.max(0.001));
    let along = p.y + t * 4.;
    let broken = 0.55 * noise(p.x * 0.55 + 0.8 * noise(p.x * 0.3, p.y * 0.2), along * 0.17) + 0.45 * noise(p.x * 1.9, along * 0.46);
    let f = (f * (1. - run)).max(run * (0.14 + 0.58 * ramp(0.30, 0.60, broken)));
    let clear = v(0.034, 0.240, 0.350).lerp(v(0.20, 0.42, 0.57), run);
    let low = clear.lerp(v(1.22, 1.72, 1.94), f * f + spray * f) * light + c * 0.048;
    let tall = tallness(bounds);
    if tall <= 0. { low } else { low.lerp(ribbons(torn(x, drop, u, bounds.size().z), drop, u, light), tall) }
}

/// Where a point of a tall fall lies across it: `x` in metres, pushed about where the air tears at the water.
fn torn(x: f32, drop: f32, u: f32, height: f32) -> f32 {
    let size = (height / 16.).max(1.).sqrt();
    let x = x / size;
    let pull = 0.34 * (noise(x * 0.8 + 3.7, u * 1.5) - 0.5) + 0.26 * (noise(x * 2.3, u * 4.1) - 0.5) + 0.12 * (noise(x * 5.7, u * 9.7) - 0.5);
    size * (x + (size - 1.).min(1.) * ramp(0., 6., drop) * pull)
}

/// A tall fall comes down in soft ribbons: each starts at its gap in the lip and keeps its place all the
/// way, white threads with feathered edges over clear water. `x` is metres across at the lip.
fn ribbons(x: f32, drop: f32, u: f32, light: f32) -> Vec3 {
    let torn = ramp(0., 16., drop);
    let thread = noise(x * 4.6, u * 0.30);
    let hair = noise(x * 11., u * 0.55);
    // One side of a ribbon stays clean, the other tears into tongues that trail behind the water.
    let curl = noise(x * 1.1 + 1.7, u * 3.4);
    let bite = ((curl * curl - 0.25) + 0.7 * (noise(x * 2.7 + 5., u * 7.3) - 0.5)) * torn;
    let band = 0.46 * noise(x * 0.23 + 6.1, 5.1) + 0.54 * noise(x * 0.74 + 9., 1.3 + u * 0.05);
    let pulse = 0.5 * noise(x * 0.6 + 2., u * 0.8) + 0.5 * noise(x * 0.24, u * 0.45 + 8.);
    let edge = band + 0.19 * bite + 0.12 * (thread - 0.5) + 0.05 * (hair - 0.5);
    let white = ramp(0.38, 0.56, edge) * (0.55 + 0.45 * ramp(0.28, 0.62, pulse));
    let veil = ramp(0.35, 0.80, 0.6 * thread + 0.4 * hair) * (0.25 + 0.45 * ramp(0.3, 0.6, band));
    let clear = v(0.055, 0.255, 0.410).lerp(v(0.30, 0.58, 0.76), veil);
    let shadow = ramp(0.34, 0.70, 0.6 * noise(x * 1.7 + 3., u * 0.7) + 0.4 * thread) * 0.72;
    let foam = v(0.92, 0.985, 1.05).lerp(v(0.50, 0.74, 0.89), shadow);
    let c = clear.lerp(foam, white);
    c.lerp(v(0.98, 1.01, 1.05), ramp(2.2, 0., drop) * 0.85) * light
}
// In coordinates scaled by the two waterline radii, the upstream bow
// joins a pair of diverging wakes. Travel increases down the river.
fn wake(p: Vec3, t: f32, obstacle: Bounds, turbulence: f32) -> f32 {
    let radius = (obstacle.size() * 0.5).max(Vec3::splat(0.001));
    let local = (p - obstacle.center()) / radius;
    let (x, downstream) = (local.x.abs(), -local.y);
    if local.z.abs() >= 1. || x > 3. || !(-1.6..6.5).contains(&downstream) {
        return 0.;
    }
    let contact = (1. - local.z * local.z).sqrt();
    let distance = local.truncate().length();
    let bow = ramp(0.23, 0.025, (distance - 1.07 * contact).abs());
    let run = downstream.max(0.);
    let phase = (run * radius.y - 3.5 * t) / radius.y.max(0.34);
    let spread = (0.15 + 0.052 * (phase * 3.8).sin()) * run;
    let trail = (x - contact - spread - 0.16 * (turbulence - 0.5)).abs();
    let shoulders = ramp(-0.24, 0.4, downstream) * ramp(6.5, 0.3, run);
    let crest = ramp(0.31 + 0.035 * run, 0.016, trail) * shoulders;
    contact * bow.max(crest) * (0.22 + 0.78 * ramp(0.25, 0.69, turbulence))
}

// Cross two trains of capillary waves on a moving patch of river. The
// convergence bands travel with the water. Average out crests too narrow
// for a projected pixel instead of flickering between white and dark.
fn glints(x: f32, along: f32, scale: f32) -> f32 {
    let visible = ramp(0.12, 0.012, scale);
    if visible <= 0. {
        return 0.;
    }
    let shear = 0.52 * (x * 2.8 + along * 1.33).sin();
    let a = (x * 3.11 - along * 5.3 + shear).sin();
    let b = (x * 5.61 + along * 4.31 - 1.6 * shear).sin();
    let fringe = (a + b * 0.66).abs();
    let caustic = ramp(0.23, 0.02, fringe) * ramp(-0.12, 0.56, b);
    let fine = ramp(0.044, 0.009, scale) * ramp(0.89, 1.36, a + b * 0.52);
    visible * (0.42 * caustic + 0.68 * fine)
}

/// The way a river runs, from its mesh's texture coordinates where they are in metres: U is the
/// distance across it from the middle of the current and V the distance up it. A small map of the ground.
struct Course {
    corner: Vec2,
    cell: f32,
    width: usize,
    places: Vec<Option<Vec2>>,
}

impl Course {
    /// The most cells along the longer side of the map.
    const CELLS: f32 = 512.;

    fn measure(prepared: &Prepared, world: Mat4, bounds: Bounds) -> Option<Self> {
        if prepared.triangle_uvs.len() != prepared.triangles.len() || prepared.triangles.is_empty() {
            return None;
        }
        let size = bounds.size();
        let cell = (size.x.max(size.y) / Self::CELLS).max(0.01);
        let (width, height) = ((size.x / cell).ceil() as usize + 2, (size.y / cell).ceil() as usize + 2);
        let corner = bounds.min.truncate();
        let mut places = vec![None; width * height];
        let (mut mapped, mut ground) = (0., 0.);
        for (([a, b, c], _), uv) in prepared.triangles.iter().zip(&prepared.triangle_uvs) {
            let at = |i: &u32| prepared.mesh.positions.get(*i as usize).map(|p| (world.transform_point3(*p).truncate() - corner) / cell);
            let (Some(a), Some(b), Some(c)) = (at(a), at(b), at(c)) else { continue };
            let area = (b - a).perp_dot(c - a);
            if area.abs() < 1e-9 {
                continue;
            }
            mapped += (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).abs();
            ground += area.abs() * cell * cell;
            let low = a.min(b).min(c).floor().max(Vec2::ZERO);
            let high = (a.max(b).max(c).ceil() + 1.).min(Vec2::new(width as f32 - 1., height as f32 - 1.));
            for j in low.y as usize..=high.y as usize {
                for i in low.x as usize..=high.x as usize {
                    let p = Vec2::new(i as f32, j as f32);
                    let (v, w) = ((p - a).perp_dot(c - a) / area, (b - a).perp_dot(p - a) / area);
                    // reach a cell past the edge, so that the bank has neighbours on every side
                    let slack = -1.5 * (b - a).length().max((c - a).length()) / area.abs();
                    let inside = v >= 0. && w >= 0. && v + w <= 1.;
                    if let Some(place) = places.get_mut(j * width + i)
                        && (inside || (place.is_none() && v >= slack && w >= slack && v + w <= 1. - slack))
                    {
                        *place = Some(uv[0] * (1. - v - w) + uv[1] * v + uv[2] * w);
                    }
                }
            }
        }
        // Coordinates in metres cover as much as the river does. Others are for a picture on it.
        (0.5..2.).contains(&(mapped / ground.max(1e-9))).then_some(Self { corner, cell, width, places })
    }

    /// Across and up the river at a place on it.
    fn place(&self, p: Vec3) -> Option<Vec2> {
        let q = (p.truncate() - self.corner) / self.cell;
        let base = q.floor();
        let f = q - base;
        let (i, j) = (base.x.max(0.) as usize, base.y.max(0.) as usize);
        let mut sum = Vec2::ZERO;
        let mut weight = 0.;
        for (di, dj, w) in [(0, 0, (1. - f.x) * (1. - f.y)), (1, 0, f.x * (1. - f.y)), (0, 1, (1. - f.x) * f.y), (1, 1, f.x * f.y)] {
            if let Some(Some(uv)) = self.places.get((j + dj) * self.width + i + di) {
                sum += *uv * w;
                weight += w;
            }
        }
        (weight > 1e-4).then(|| sum / weight)
    }
}

fn water(p: Vec3, t: f32, c: Vec3, bounds: Bounds, terrain: &Terrain, scale: f32, grazing: f32, course: Option<Vec2>) -> Vec3 {
    let run = course.map_or(p.y, |at| at.y);
    let x = course.map_or(p.x - bounds.center().x, |at| at.x);
    let y = run + t * 3.5;
    let stripe = field(x * 2.75 + 0.26 * (1.65 * y).sin(), y * 1.11);
    let rapid = (x - 2.8 * (run * 0.18).sin() - 0.64 * (run * 0.37).cos() + 0.36 * (y * 1.4).sin()).abs();
    let braid = (rapid - 0.38 - 0.44 * noise(x * 1.7, y * 0.74)).abs();
    let mut foam = (0.81 * ramp(0.256, 0.02, braid) + 0.24 * ramp(0.94, 0.04, rapid))
        * ramp(0.37, 0.77, stripe)
        * if course.is_some() { 1. } else { ramp(0.70, 0.54, (p.y - bounds.min.y) / bounds.size().y.max(0.001)) };

    if course.is_some() {
        // Wisps and patches of broken water ride on either side of the main current.
        let wisp = field(x * 1.25 + 0.6 * (y * 0.31).sin(), y * 0.21);
        let rough = ramp(0.36, 0.66, noise(run * 0.075 + 3., 0.6));
        foam = foam.max(ramp(0.555, 0.665, wisp) * ramp(5.2, 0.7, rapid) * (0.12 + 0.76 * rough));
        foam = foam.max(ramp(1.25, 0.30, rapid + 1.6 * (stripe - 0.5)) * rough * ramp(0.34, 0.56, wisp) * 0.9);
    }
    for obstacle in &terrain.boulders {
        foam = foam.max(wake(p, t, *obstacle, stripe));
    }
    for fall in &terrain.falls {
        let width = fall.size().x.max(0.02);
        let reach = splash_reach(*fall);
        let impact = v(fall.center().x, fall.min.y, fall.min.z);
        let offset = (p - impact) / v(width, reach, reach);
        foam += ramp(0.75, 0., offset.length()) * ramp(0.25, 0.65, stripe);
    }
    // Broken water catches much more light than the quiet banks.
    let streak = glints(x, y, scale) * (0.022 + 0.36 * ramp(1.68, 0.19, rapid) + 0.55 * foam.min(1.));
    let flicker = ramp(0.82, 0.97, stripe) + streak * ramp(0.39, 0.75, stripe);
    let caustic = 0.34 * noise(x * 3.1, y * 1.2) + 0.66 * stripe;
    let colour = c * v(0.125, 1.02, 1.15).lerp(Vec3::ONE, grazing) + v(0.0, 0.045, 0.066) * caustic + v(0.54, 1.12, 1.26) * flicker;
    colour.lerp(v(1.13, 1.55, 1.72), foam.clamp(0., 1.))
}
fn surface(id: Id, p: Vec3, t: f32, c: Vec3, scale: f32, material: (Procedural, Bounds), terrain: &Terrain, grazing: f32) -> Vec3 {
    let (m, bounds) = material;
    let x = p.x + 0.63 * p.y;
    let y = p.z + 0.42 * p.y - 0.29 * p.x;
    let close = ramp(0.22, 0.008, scale);
    match m {
        Rock | Boulder => {
            let strata = field(x * 0.88 + p.z * 0.22, y * 0.28);
            let f = field(x * 2.7, y * 2.);
            let veins = ramp(0.028, 0.003, (strata - 0.47).abs()) * ramp(0.74, 0.39, f);
            let green = ramp(0.64, 0.80, f) * ramp(0.75, 0.37, strata);
            let a = c * v(1.02, 1., 1.03) * (0.27 + 1.08 * strata + 0.36 * f - 0.33 * veins) + v(0.014, 0.019, 0.046);
            a.lerp(a * v(0.46, 0.97, 0.21), green * 0.85)
        }
        Masonry | Arch => {
            let fleck = field(x * 2.4, y * 2.4);
            let pore = noise(x * 20., y * 20.);
            let course = (p.z + (0.03 * fleck)) / 0.78;
            let joint = ramp(0.027, 0.002, (course - course.round()).abs());
            let span = (x + course.floor() * 0.7) * 0.664;
            let edge = ramp(0.024, 0.002, (span - span.round()).abs());
            let seams = (edge + joint).min(1.);
            let stain = noise(x * 0.72, p.z * 0.42);
            let tone = (0.89 + 0.23 * (fleck - 0.5) + 0.13 * (pore - 0.5) * close - 0.15 * stain - 0.34 * seams * close) * v(1., 0.985, 0.96);
            let moss = ramp(0.48, 0.81, fleck + seams * 0.19) * ramp(0.51, 0.82, stain);
            (c * tone + v(0.011, 0.019, 0.039)) * v(1. - 0.72 * moss, 1. - 0.38 * moss, 1. - 0.87 * moss)
        }
        Tiles => {
            let band = (p.z * 3.65).fract();
            c * (0.68 + 0.57 * band + 0.18 * noise(x * 9., p.z * 7.)) + v(0.006, 0.013, 0.039)
        }
        Cloth => c * v(1.26, 0.8, 0.83),
        Foliage => {
            let wobble = v(noise(p.y * 2.3, p.z * 2.3), noise(p.x * 2.3, p.z * 2.3 + 5.), noise(p.x * 2.3 + 9., p.y * 2.3)) - Vec3::splat(0.5);
            let (n1, n2, from, clump) = cells(p * 0.72 + 0.32 * wobble);
            let (l1, l2, leaf, id) = cells(p * 3.1 + 0.5 * wobble);
            let near = ramp(0.16, 0.02, scale);
            let bulge = from.normalize_or(Vec3::Z).dot(terrain.sun);
            let tuft = leaf.normalize_or(Vec3::Z).dot(terrain.sun);
            let sun = 0.60 * bulge + 0.13 * near * tuft + 0.24 * (clump - 0.5) + 0.07 * near * (id - 0.5);
            let shade = ramp(-0.42, -0.10, sun);
            let light = ramp(0.16, 0.38, sun);
            let gap = ramp(0.10, 0.01, n2 - n1) * 0.20 + near * ramp(0.09, 0.01, l2 - l1) * 0.05;
            let direct = ramp(0.03, 0.16, c.y);
            let dark = c * v(0.52, 0.72, 0.84) + v(0.005, 0.026, 0.024);
            let mid = c * v(0.94, 1.04, 0.74);
            let bright = c * v(1.62, 1.34, 0.72) + v(0.045, 0.040, 0.) * direct;
            dark.lerp(mid, shade).lerp(bright, light * (0.25 + 0.75 * direct)) * (1. - gap)
        }
        Grass | Flowers => {
            let l = field(x * 0.98, y * 0.82);
            let fleck = noise(x * 8.9, 7.4 * y);
            let deep = noise(x * 0.44, y * 0.65);
            let highlights = ramp(0.66, 0.92, 0.7 * fleck + 0.3 * l);
            let shadow = ramp(0.52, 0.23, deep);
            let a = if m == Flowers { v(1.12, 0.85, 1.18) } else { v(0.73, 0.94, 0.65) };
            let green = c * a * (0.365 + 0.94 * l + (0.34 * fleck - 0.17) * (0.29 + 0.71 * close) + 0.25 * highlights - 0.24 * shadow)
                + v(0.008, 0.022, 0.015) * (0.4 + shadow);
            if m == Grass {
                // Vary the lean across clumps. The fine layer fades out as
                // its spacing approaches the projected width of a pixel.
                let gust = (p.x * 0.64 + p.y * 0.95 - t * 2.3).sin();
                let along = p.x - 0.58 * p.z + 0.12 * p.y + 0.087 * deep + 0.017 * gust;
                let blades = field(along * 24., p.y * 6. + p.z * 2.);
                let tips = ramp(0.52, 0.84, blades) * ramp(0.032, 0.006, scale);
                green * (1. + (blades - 0.5) * ramp(0.035, 0.006, scale)) + v(0.21, 0.18, 0.034) * tips
            } else {
                green
            }
        }
        Waterfall => rush(p, t, c, bounds, terrain.sheets.get(&id)),
        River => water(p, t, c, bounds, terrain, scale, grazing, terrain.courses.get(&id).and_then(|course| course.place(p))),
        Lake => c * v(0.7, 1.23, 1.31).lerp(Vec3::ONE, grazing) + v(0.005, 0.06, 0.07),
        Mountain => {
            let seam = field(x * 0.17 + p.z * 0.065, y * 0.092);
            let crag = noise(x * 0.6, y * 0.45);
            let snow = ramp(102., 128., p.z + (seam - 0.5) * 56. + 13. * crag);
            let light = (0.25 + c.y + 0.62 * seam).min(1.32);
            let stone = v(0.05, 0.145, 0.32) * (0.41 + 0.93 * seam);
            let slope = v(0.037, 0.175, 0.09) * (0.53 + crag + 0.35 * seam);
            slope.lerp(stone, ramp(20., 57., p.z + seam * 13.)).lerp(v(0.64, 0.8, 1.03), snow) * light
        }
        Cloud | Plain => c,
    }
}

// The width sets the length of the impact line. The falling distance
// limits how far spray from a shallow ledge can travel above and past it.
fn splash_reach(fall: Bounds) -> f32 {
    fall.size().x.min(fall.size().z * 1.2).max(0.02)
}

/// How far a fall counts as a tall one: 0 up to 16 m, 1 from 34 m.
fn tallness(fall: Bounds) -> f32 {
    ramp(16., 34., fall.size().z)
}

/// The cloud a tall fall throws up: rounded puffs that swell and climb from the basin, thick at the water.
/// Returns how much of the view they cover and how much of that is in the light.
fn puffs(eye: Vec3, ray: Vec3, depth: f32, t: f32, fall: Bounds, sun: Vec3) -> (f32, f32) {
    let width = fall.size().x.max(0.02);
    let reach = splash_reach(fall);
    let foot = v(fall.center().x, fall.min.y, fall.min.z);
    let speed = ray.length().max(1e-6);
    let ray = ray / speed;
    let depth = depth * speed;
    let middle = foot + v(0., -0.45 * reach, 0.45 * reach) - eye;
    let along = middle.dot(ray);
    let wide = 1.55 * width + 0.6 * reach;
    if (middle - ray * along).length_squared() > wide * wide || along < -wide {
        return (0., 0.);
    }
    let from = (foot - eye).length();
    let (mut clear, mut lit, mut weight) = (1f32, 0., 1e-6);
    for i in 0..68 {
        let h = |k: u32| hash3(i, 7, 3, k);
        let base = i < 27;
        let phase = if base { 0.12 } else { (h(5) + t * 0.035).fract() };
        let back = h(2).powf(1.25);
        let r = reach * if base { 0.24 + 0.14 * h(3) } else { (0.15 + 0.20 * h(3)) * (0.75 + 0.75 * phase) };
        let lift = if base { 0.05 * reach } else { reach * (0.05 + phase * (0.34 + 0.86 * h(4) * h(4))) };
        let centre = foot
            + v(
                (h(1) * 2. - 1.) * width * 1.15 + if base { 0.12 * width } else { 0.75 * reach * phase * back },
                -(0.03 + 1.05 * back) * reach,
                lift + 0.3 * r,
            );
        let to = centre - eye;
        let tau = to.dot(ray);
        let near = (ray * tau - to) / r;
        let body = 1. - near.length_squared();
        if tau < 0. || body <= -0.25 {
            continue;
        }
        let half = r * body.max(0.02).sqrt();
        let front = ((depth - tau + half) / (2. * half)).clamp(0., 1.);
        if front <= 0. {
            continue;
        }
        let (x, z) = (near.x - 0.4 * near.y + 9. * h(6), near.z + 7. * h(7) - t * 0.05);
        let curl = 0.52 * noise(x * 1.7, z * 1.7) + 0.31 * noise(x * 4.1, z * 4.1 - t * 0.12) + 0.17 * noise(x * 9.3, z * 9.3);
        let fade = if base { 0.9 } else { ramp(0., 0.18, phase) * ramp(1., 0.50, phase) };
        let part = ramp(-0.05, 0.62, body + 1.15 * (curl - 0.5)) * fade * (0.30 + 0.55 * body.max(0.)) * front;
        let face = near - ray * body.max(0.).sqrt();
        let glow = ramp(-0.66, 0.60, face.dot(sun) + 0.9 * (curl - 0.5));
        let w = part * ((from - tau) / (0.30 * reach)).clamp(-4., 4.).exp();
        lit += w * glow;
        weight += w;
        clear *= 1. - 0.86 * part;
    }
    (1. - clear, lit / weight)
}

fn mist(eye: Vec3, ray: Vec3, depth: f32, t: f32, fall: Bounds) -> f32 {
    // Clip the ray to the splash volume and the first opaque surface. Samples
    // drift upwards through the volume while the falling sheet travels down.
    let width = fall.size().x.max(0.02);
    let reach = splash_reach(fall);
    // Droplets rebound with only a fraction of the falling water's
    // speed. Expanding a wide fan should spread the mist across the
    // basin without filling the air all the way back up to the lip.
    let rise = reach.min(1. + 0.32 * fall.size().z);
    let axes = v(0.54 / width, 0.97 / reach, 1.37 / rise);
    let origin = v(fall.center().x, fall.min.y - 0.27 * reach, fall.min.z + 0.24 * rise);
    let o = (eye - origin) * axes;
    let d = ray * axes;
    let a = d.length_squared();
    let middle = -o.dot(d) / a;
    let half_sq = (1. - (o + middle * d).length_squared()) / a;
    if half_sq <= 0. {
        return 0.;
    }
    let half = half_sq.sqrt();
    let near = (middle - half).max(0.);
    let far = depth.min(middle + half);
    if near >= far {
        return 0.;
    }
    let step = (far - near) / 6.;
    let mut density = 0.;
    for i in 0..6 {
        let tau = near + (0.5 + i as f32) * step;
        let p = eye + tau * ray;
        let q = o + tau * d;
        let billow = field(p.x * 0.17 + p.y * 0.12 - t * 0.23, p.z * 0.27 - t * 0.55);
        let curls = noise(p.x * 0.58 - t * 0.31, p.z * 0.91 + p.y * 0.41 - t * 1.1);
        let edge = q.length_squared() + (0.5 - billow) * 0.66 + (0.5 - curls) * 0.17;
        density += ramp(0.89, 0.04, edge) * (0.074 + billow);
    }
    1. - (-2.68 * density * step * ray.length() / width).exp()
}

fn shelter(point: Vec3, arch: Bounds) -> f32 {
    let delta = (point - arch.center()).abs();
    let half = (0.5 * arch.size()).max(Vec3::splat(0.001));
    ramp(1.34, 0.73, delta.x / half.x) * ramp(1.34, 0.73, delta.y / half.y) * ramp(1., 0.73, (point.z - arch.min.z) / half.z / 2.)
}

fn shade(terrain: &Terrain, id: Id, p: Vec3, ray: Vec3, depth: f32, scale: f32, time: f32, color: Vec3) -> Vec3 {
    let (paint, bounds) = terrain.surfaces.get(&id).copied().unwrap_or((Plain, Bounds::EMPTY));
    // The lighting pass already traces the reflection. Only the
    // submerged part receives the water tint and the shelter darkening.
    // Use the mean water plane and the angle term of Schlick's approximation.
    let grazing = if matches!(paint, River | Lake) {
        terrain.water_gloss.get(&id).map_or(0., |gloss| {
            let cosine = ray.normalize_or_zero().z.abs().min(1.);
            gloss * (1. - cosine).powi(5)
        })
    } else {
        0.
    };
    let mut c = surface(id, p, time, color, scale, (paint, bounds), terrain, grazing);
    let distance = ray.length() * depth;
    if paint == Cloud {
        // Low banks sink into the pale air at the horizon.
        return c.lerp(clear_sky(ray), ramp(0.10, -0.02, ray.normalize_or(Vec3::Z).z) * 0.55);
    }
    if paint == Mountain {
        let cloud = field(p.x * 0.034 + p.y * 0.017, p.z * 0.18);
        c = c.lerp(v(0.023, 0.109, 0.234), 0.07 + 0.18 * ramp(76., 13., p.z));
        c = c.lerp(v(0.69, 0.88, 1.07), ramp(0.52, 0.85, cloud) * ramp(71., 36., p.z) * 0.49);
    } else if !matches!(paint, River | Lake | Waterfall) {
        c += v(0.031, 0.042, 0.064) * ramp(53., 4., p.z) * ramp(0.55, 0.04, c.y);
        let dim = ramp(11., 1., p.z) * ramp(14., 45., distance);
        c *= v(1. - 0.28 * dim, 1. - 0.20 * dim, 1. - 0.03 * dim);
    }
    let cover = terrain.arches.iter().map(|&arch| shelter(p, arch)).fold(0., f32::max);
    c *= Vec3::ONE - v(0.74, 0.66, 0.48) * (cover * (1. - grazing));
    let from = p.z - ray.z * depth;
    let (low, high) = (p.z.min(from), p.z.max(from));
    // The world's volume, where it has one, says how thick this air is.
    let thick = terrain.haze.map_or(1., |haze| haze / AIR);
    let fog = if paint == Mountain {
        (ramp(130., 420., distance) * 0.24 + 0.04 + ramp(76., 4., p.z) * 0.08) * thick
    } else {
        // The air thins above 60 m: its density falls by e every 100 m. `above` sums it up to a height.
        let above = |z: f32| if z < 60. { z } else { 160. - 100. * ((60. - z) / 100.).exp() };
        let thin = |z: f32| ((60. - z.max(60.)) / 100.).exp();
        let mean = if high - low < 0.5 { thin(low) } else { (above(high) - above(low)) / (high - low) };
        1. - (-AIR * thick * (distance - 70.).max(0.) * mean).exp()
    };
    // Mist settles in low ground: its density falls by e every 24 m of height.
    let settled = {
        let dense = |z: f32| (-z.max(-70.) / 24.).exp();
        let mean = if high - low < 0.5 { dense(low) } else { 24. * (dense(low) - dense(high)) / (high - low) };
        if paint == Mountain { 0. } else { 1. - (-0.0012 * thick * (distance - 40.).max(0.) * mean).exp() }
    };
    // Its own air never hides the land. A volume may.
    let fog = if terrain.haze.is_some() {
        1. - (1. - fog.min(1.)) * (1. - settled)
    } else {
        (1. - (1. - fog.min(0.70)) * (1. - settled.min(0.72))).min(0.80)
    };
    // Nearby air is a deep blue-green. It pales towards the horizon and with distance.
    let air = v(0.050, 0.200, 0.540).lerp(v(0.20, 0.42, 0.74), ramp(0.10, -0.16, ray.z));
    let air = v(0.036, 0.165, 0.300).lerp(air, ramp(550., 1900., distance));
    c.lerp(air, fog)
}

/// How far the camera's own motion blur reaches to each side, as a share of the picture's width.
pub(super) const CAMERA_REACH: f32 = 0.007;

// Depth is in camera space. Compare ratios so a uniformly scaled scene
// keeps the same edge. Only sky samples may contribute to another sky pixel.
fn shutter_weight(center: f32, sample: f32) -> f32 {
    if center == sample {
        return 1.;
    }
    if !center.is_finite() || !sample.is_finite() {
        return 0.;
    }
    ramp(0.18, 0.025, (center - sample).abs() / center.min(sample).max(f32::EPSILON))
}

fn smear(
    pixels: &[[f32; 4]],
    depths: &[f32],
    depth: f32,
    projection: &Projector,
    pair: (Mat4, Mat4),
    point: Vec3,
    x: usize,
    y: usize,
    base: Vec3,
) -> Vec3 {
    let a = pair.0 * point.extend(1.);
    let b = pair.1 * point.extend(1.);
    if a.w < 0.0001 || b.w < 0.0001 {
        return base;
    }
    let delta = (projection.to_screen(b) - projection.to_screen(a)).truncate() * 0.5;
    if !delta.is_finite() || delta.length_squared() < 0.25 {
        return base;
    }
    let span = delta.clamp_length_max(CAMERA_REACH * projection.width as f32);
    let taps = (span.abs().max_element().ceil() as u32).clamp(1, 9);
    let mut sum = base;
    let mut weight = 1.;
    for i in 1..=taps {
        let offset = span * (i as f32 / taps as f32);
        for sign in [-1., 1.] {
            let u = (x as f32 + offset.x * sign).round().clamp(0., projection.width.saturating_sub(1) as f32) as usize;
            let v = (y as f32 + offset.y * sign).round().clamp(0., projection.height.saturating_sub(1) as f32) as usize;
            let at = v * projection.width as usize + u;
            if let (Some(&[r, g, b, _]), Some(&sample)) = (pixels.get(at), depths.get(at)) {
                let contribution = shutter_weight(depth, sample);
                sum += Vec3::new(r, g, b) * contribution;
                weight += contribution;
            }
        }
    }
    sum / weight
}

/// The rays of a picture `width` by `height`, one unit ahead for each unit of depth.
pub(super) struct Sight {
    eye: Vec3,
    forward: Vec3,
    across: Vec3,
    up: Vec3,
    focal: f32,
    half: Vec2,
    perspective: bool,
}

impl Sight {
    pub(super) fn new(view: &Projector, width: u32, height: u32) -> Self {
        let world = view.view.inverse();
        let focal = (0.5 * width as f32 * view.projection.x_axis.x).max(0.00001);
        Self {
            eye: world.w_axis.truncate(),
            forward: -world.z_axis.truncate(),
            across: world.x_axis.truncate() / focal,
            up: world.y_axis.truncate() / focal,
            focal,
            half: 0.5 * Vec2::new(width as f32, height as f32),
            perspective: view.perspective,
        }
    }

    /// Where the ray through a place of the picture starts, and its way.
    pub(super) fn ray(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        let offset = self.across * (x - self.half.x) + self.up * (self.half.y - y);
        if self.perspective { (self.eye, self.forward + offset) } else { (self.eye + offset, self.forward) }
    }

    /// The width of one pixel at a distance.
    fn footprint(&self, depth: f32) -> f32 {
        if self.perspective { depth / self.focal } else { 1. / self.focal }
    }
}

/// Work in linear light after reconstruction, before depth of field, compositing
/// and display conversion. Depth and coverage are left intact. `veil` holds the
/// see-through surfaces, which stand in the air of their own distance.
pub(super) fn finish(scene: &Scene, canvas: &mut Canvas, veil: Option<&Canvas>, view: &Projector, terrain: &Terrain) {
    let time = terrain.time;
    let (width, height) = (canvas.width, canvas.height);
    if width == 0 || height == 0 {
        return;
    }
    let sight = Sight::new(view, width, height);
    let eye = sight.eye;
    let altitude = ramp(25., 70., eye.z);
    let cover = terrain.arches.iter().map(|&arch| shelter(eye, arch)).fold(0., f32::max);
    let gain = (1. - 0.225 * cover) * (1. + 0.06 * altitude) * v(1. + 0.05 * altitude, 1., 1. - 0.03 * altitude);
    let w = width as usize;
    let h = height as usize;
    let (depths, objects) = (&canvas.depth, &canvas.object);
    let paint = |x: usize, y: usize, pixel: &mut [f32; 4]| {
        let index = y * w + x;
        let (Some(&depth), Some(&id)) = (depths.get(index), objects.get(index)) else { return };
        let (origin, ray) = sight.ray(x as f32 + 0.5, y as f32 + 0.5);
        // What see-through surfaces show and hide here, with the spray before them.
        let sheer = veil.and_then(|veil| Some((*veil.color.get(index)?, *veil.depth.get(index)?))).filter(|(light, _)| light[3] > 0.);
        let through = |behind: Vec3| {
            sheer.map_or(behind, |([red, green, blue, part], depth)| {
                behind * (1. - part) + terrain.spray(origin, ray, depth, v(red, green, blue) / part) * part
            })
        };
        let [red, green, blue, alpha] = *pixel;
        // How much of the pixel things cover: the sky shows through the rest.
        let covered = alpha.clamp(0., 1.);
        let empty = id == NONE || !depth.is_finite();
        let behind = (scene.world.image.is_none() && (empty || covered < 1.)).then(|| terrain.sky(ray));
        let mut c = if empty {
            let Some(sky) = behind else {
                *pixel = through(v(red, green, blue)).extend(alpha).to_array();
                return;
            };
            sky * (1. - covered) + v(red, green, blue)
        } else {
            let [red, green, blue] = [red, green, blue].map(|part| part / covered.max(0.001));
            let p = origin + ray * depth;
            let footprint = sight.footprint(depth);
            let mut color = shade(terrain, id, p, ray, depth, footprint, time, v(red, green, blue));
            let cloud = terrain.surfaces.get(&id).is_some_and(|surface| surface.0 == Cloud);
            // A dark line where one thing stands close before another, only where it is wider than the
            // clutter behind it.
            let outline = if cloud { 0. } else { ramp(420., 90., depth) };
            if outline > 0. && x >= 3 && y >= 3 && x + 3 < w && y + 3 < h {
                let mut contact = 0.;
                for (at, across) in [(index - 3, index + 3), (index + 3, index - 3), (index - 3 * w, index + 3 * w), (index + 3 * w, index - 3 * w)] {
                    if let (Some(near), Some(far)) = (depths.get(at), depths.get(across)) {
                        let pixels = |distance: f32| distance / footprint.max(0.00001);
                        let diff = pixels(depth - near);
                        // A surface that runs away from the camera goes on as far on the other side: only
                        // what is nearer than its slope makes it stands before it. The line comes in
                        // gradually, or its start would show as a step.
                        let step = diff - pixels(far - depth).max(0.);
                        contact += 0.122 * ramp(0.5, 2.5, step) * ramp(26., 2., diff);
                    }
                }
                color *= 1. - contact * outline;
            }
            behind.map_or(color, |sky| sky.lerp(color, covered))
        };
        c = through(terrain.spray(origin, ray, depth, c));
        let luminance = c.dot(v(0.2126, 0.7152, 0.0722));
        let vignette = (1. - 0.052 * (ray.length_squared() - 1.)).max(0.81);
        c = (Vec3::splat(luminance).lerp(c, 1.018) * gain * v(1.045, 1.012, 0.998) - Vec3::splat(0.008)) * vignette;
        *pixel = c.max(Vec3::ZERO).extend(if scene.world.image.is_none() { 1. } else { alpha }).to_array();
    };
    parallel::rows(&mut canvas.color, w, |y, row| row.iter_mut().enumerate().for_each(|(x, pixel)| paint(x, y, pixel)));
    // A see-through surface that hides more than it shows is what a pixel is said to be of.
    if let Some(veil) = veil {
        for (seen, over) in [(&mut canvas.object, &veil.object), (&mut canvas.face, &veil.face)] {
            for (seen, over) in seen.iter_mut().zip(over).filter(|(_, over)| **over != NONE) {
                *seen = *over;
            }
        }
    }
}

/// Blurs a picture of the fast camera, in linear light, along the way the camera takes while the
/// shutter is open (`pair`: its picture as it opens and as it closes, [`crate::motion::Shutter`]),
/// which takes the same world point through both. Every picture gets it, with the landscape or
/// without. `still` is the depth of what stands still, NaN where something moves of itself; without
/// it all does.
pub(super) fn blur(canvas: &mut Canvas, view: &Projector, pair: (Mat4, Mat4), still: Option<&[f32]>) {
    let (width, height) = (canvas.width, canvas.height);
    if width == 0 || height == 0 {
        return;
    }
    let Sight { eye, forward, across, up, .. } = Sight::new(view, width, height);
    let w = width as usize;
    let read = canvas.color.clone();
    let depths = still.unwrap_or(&canvas.depth);
    let smudge = |x: usize, y: usize, pixel: &mut [f32; 4]| {
        let Some(&depth) = depths.get(y * w + x).filter(|depth| !depth.is_nan()) else { return };
        let offset = across * (x as f32 + 0.5 - 0.5 * width as f32) + up * (0.5 * height as f32 - 0.5 - y as f32);
        let distance = depth.min(1000.);
        let point = eye + forward * distance + offset * if view.perspective { distance } else { 1. };
        let [r, g, b, a] = *pixel;
        *pixel = smear(&read, depths, depth, view, pair, point, x, y, v(r, g, b)).extend(a).to_array();
    };
    parallel::rows(&mut canvas.color, w, |y, row| row.iter_mut().enumerate().for_each(|(x, pixel)| smudge(x, y, pixel)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waterfall_profile_tracks_world_space_lanes_and_landing() {
        // The water shifts to the right, with half the width at the bottom.
        let at = Mat4::from_translation(v(19., -11., 13.));
        let positions = [v(-4., 2., 10.), v(4., 2., 10.), v(0., -4., 4.), v(1., 0., 0.), v(5., 0., 0.)];
        let bounds = positions.iter().fold(Bounds::EMPTY, |b, &p| b.with(at.transform_point3(p)));
        let profile = Sheet::measure(&positions, at, bounds);
        let foot = profile.impact(bounds);
        assert_eq!(foot.min, v(20., -11., 13.));
        assert_eq!(foot.max, v(24., -11., 23.));
        for (drop, x) in [(0., 2.), (0.5, 3.), (1., 4.)] {
            assert!((profile.lane(19. + x, drop) - 2.).abs() < 1e-5);
        }
        // Fanning water carries the same two streaks away from each other.
        let fan = Sheet::measure(
            &[v(-1., 0., 5.), v(1., 0., 5.), v(-3., -2., 0.), v(3., -2., 0.)],
            Mat4::IDENTITY,
            Bounds { min: v(-3., -2., 0.), max: v(3., 0., 5.) },
        );
        for side in [-1., 1.] {
            assert_eq!(fan.lane(side * 1.5, 1.), fan.lane(side * 0.5, 0.));
        }
    }

    #[test]
    fn waterfall_profile_keeps_the_air_above_the_spray_clear() {
        let fall = Bounds { min: v(-20., 0., 0.), max: v(20., 2., 20.) };
        let sample = |height| mist(v(0., -60., height), Vec3::Y, 100., 1.25, fall);
        assert!(sample(1.) > 0.);
        assert_eq!(sample(14.), 0.);
        // A single point at the crest does not collapse the whole stream.
        let profile = Sheet::measure(&[v(0., 1., 20.), v(-20., 0., 0.), v(20., 0., 0.)], Mat4::IDENTITY, fall);
        assert_eq!(profile.lane(3., 0.), 3.);
        assert_eq!(profile.lane(3., 1.), 3.);
    }

    #[test]
    fn a_wide_shallow_cascade_has_a_low_bank_of_spray() {
        let ledge = Bounds { min: v(-6., 0., 0.), max: v(6., 1., 1.) };
        let cliff = Bounds { max: v(6., 1., 17.), ..ledge };
        let column = |fall, x, z| mist(v(x, -20., z), Vec3::Y, 30., 0., fall);
        assert!(column(ledge, 4., 0.3) > 0.);
        assert_eq!(column(ledge, 0., 3.), 0.);
        assert!(column(cliff, 0., 3.) > 0.);
        assert!(splash_reach(Bounds { min: Vec3::ZERO, max: Vec3::ZERO }) > 0.);
    }

    #[test]
    fn landscape_reflection_stops_spray_at_the_first_hit() {
        let origin = v(0., -10., 1.);
        let fall = Bounds { min: v(-2., 0., 0.), max: v(2., 2., 9.) };
        let plain = Terrain::default();
        let wet = Terrain { falls: vec![fall], ..Terrain::default() };
        let reflected =
            |terrain: &Terrain, distance| terrain.reflected(origin, Vec3::Y, Some((1, distance, Vec3::ZERO)), (Vec3::ZERO, 1.), 0.07, Vec3::ZERO);
        assert_eq!(reflected(&plain, 2.), reflected(&wet, 2.));
        assert!(reflected(&wet, 14.).y > reflected(&plain, 14.).y);
        let ray = v(0., -0.8, 0.6);
        assert_eq!(wet.reflected(origin, ray, None, (Vec3::ZERO, 1.), 0.07, Vec3::ZERO), sky(ray, 0.));
        let environment = Terrain { environment: true, ..wet };
        assert_eq!(environment.reflected(origin, ray, None, (Vec3::ZERO, 1.), 0.07, Vec3::X), Vec3::X);
    }

    #[test]
    fn landscape_reflection_tracks_the_waterfall_material_and_time() {
        let fall = Bounds { min: v(-2., 0., 0.), max: v(2., 2., 9.) };
        let render = |time| {
            let mut terrain = Terrain { time, ..Terrain::default() };
            terrain.surfaces.insert(3, (Waterfall, fall));
            let origin = v(0., -5., 6.);
            let mut samples = Vec::new();
            for i in -12..=12 {
                let ray = v(i as f32 * 0.028, 1., 0.).normalize();
                let distance = 5. / ray.y;
                let hit = Some((3, distance, Vec3::Y));
                let color = terrain.reflected(origin, ray, hit, (Vec3::ZERO, 1.), 0.05, Vec3::ZERO);
                assert_eq!(color, shade(&terrain, 3, origin + ray * distance, ray, distance, 0., time, Vec3::Y));
                samples.push(color);
            }
            samples
        };
        let first = render(0.);
        assert_ne!(first, render(0.4));
        assert_eq!(first, render(0.));
    }

    #[test]
    fn water_reflection_preserves_grazing_light_under_an_arch() {
        let bounds = Bounds::EMPTY.with(v(-12., -9., 0.)).with(v(12., 9., 0.));
        // Sheltered, clear water away from the main current.
        let p = v(-9., 7., 0.);
        let arch = Bounds::EMPTY.with(p - v(2., 2., 0.)).with(p + v(2., 2., 5.));
        for paint in [River, Lake] {
            let mut terrain = Terrain::default();
            terrain.surfaces.insert(7, (paint, bounds));
            terrain.arches.push(arch);
            let sample = |t: &Terrain, ray| shade(t, 7, p, ray, 0., 0.02, 0., Vec3::ONE);
            let matte = sample(&terrain, Vec3::X);
            terrain.water_gloss.insert(7, 1.);
            let overhead = sample(&terrain, -Vec3::Z);
            let grazing = sample(&terrain, Vec3::X);
            assert_eq!(overhead, matte);
            assert!(grazing.x > overhead.x + 0.6);
            assert!(grazing.y > overhead.y && grazing.z > overhead.z);
            assert_eq!(grazing, sample(&terrain, 4. * Vec3::X));
            let oblique = sample(&terrain, v(1., 0., -0.18));
            assert!(matte.x < oblique.x && oblique.x < grazing.x);
            terrain.water_gloss.insert(7, 0.25);
            let satin = sample(&terrain, Vec3::X);
            assert!(matte.x < satin.x && satin.x < grazing.x);
            terrain.water_gloss.insert(7, 0.);
            assert_eq!(sample(&terrain, Vec3::X), matte);
        }
    }

    #[test]
    fn river_glints_resolve_the_current_without_distant_sparkle() {
        let mut visible = false;
        let mut travelling = false;
        for i in -32..=32 {
            let x = i as f32 * 0.085;
            for j in 0..16 {
                let y = j as f32 * 0.125;
                let close = glints(x, y, 0.004);
                let middle = glints(x, y, 0.05);
                assert!(close.is_finite() && close >= middle && middle >= 0.);
                assert_eq!(glints(x, y, 0.15), 0.);
                assert_eq!(glints(x, y, 0.004), close);
                visible |= close > 0.25;
                travelling |= (close - glints(x, y + 0.125, 0.004)).abs() > 0.1;
            }
        }
        assert!(visible && travelling);
    }

    #[test]
    fn wake_follows_the_waterline_and_trails_downstream() {
        let rock = Bounds { min: v(-3., -1., -0.5), max: v(3., 1., 0.5) };
        let foam = |x, y, z| wake(v(x, y, z), 0., rock, 0.5);
        assert!(foam(3.21, 0., 0.) > 0.35);
        assert_eq!(foam(3.21, 0., 0.), foam(-3.21, 0., 0.));
        assert!(foam(3.9, -2., 0.) > 0.);
        assert_eq!(foam(3.9, 2., 0.), 0.);
        assert_eq!(foam(3.21, 0., 0.6), 0.);
        assert_eq!(foam(3.21, 0., -0.6), 0.);
    }

    #[test]
    fn shutter_preserves_depth_edges_but_blurs_the_same_surface() {
        let projection = Projector { view: Mat4::IDENTITY, projection: Mat4::IDENTITY, width: 512, height: 1, frame: None, perspective: false };
        let mut colors = vec![[0., 1., 0., 1.]; 512];
        colors[256] = [1., 0., 0., 1.];
        let shutter = (Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 0.04));
        let blurred = |center, neighbor| {
            let mut depths = vec![neighbor; 512];
            depths[256] = center;
            smear(&colors, &depths, center, &projection, shutter, Vec3::ZERO, 256, 0, Vec3::X)
        };
        assert_eq!(blurred(2., 20.), Vec3::X);
        assert_eq!(blurred(20., 2.), Vec3::X);
        assert_eq!(blurred(f32::INFINITY, 10.), Vec3::X);
        assert_eq!(blurred(10., f32::INFINITY), Vec3::X);
        assert!(blurred(f32::INFINITY, f32::INFINITY).y > 0.5);
        let slope = blurred(2., 2.2);
        assert!(slope.y > 0. && slope.y < blurred(2., 2.).y);
        assert!(slope.abs_diff_eq(blurred(20., 22.), 1e-5));
    }

    #[test]
    fn sky_is_directional_and_repeatable_across_seeks() {
        let ray = v(0.17, 0.93, 0.32);
        let mut changed = false;
        for i in -20..=20 {
            let direction = ray + Vec3::X * (i as f32 * 0.04);
            let first = sky(direction, 1.);
            assert!(first.is_finite() && first.min_element() >= 0.);
            changed |= first.distance(sky(direction, 6.)) > 0.01;
            assert_eq!(first, sky(direction * 2., 1.));
        }
        assert!(changed);
    }
}
