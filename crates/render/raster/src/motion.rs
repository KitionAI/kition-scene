//! Motion blur in the fast camera. A picture shows one moment; while the shutter is open the
//! camera and the objects go on, and a pixel gets the light of all that passes it. The camera's own
//! way is a short blur of what stands still ([`landscape::blur`]). An object that moves, turns or
//! changes its shape is spread over its whole way: at each of a number of moments a pixel shows the
//! nearest surface that is there then. Only the front surface of the picture is known, so what a
//! moving object uncovers is taken from beside it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3, vec2};
use kition_scene_model::{Id, Object, Scene, parallel};

use crate::landscape::{self, Sight};
use crate::{Canvas, NONE, Prepared, Projector, view};

/// Pixels along the side of a tile, which keeps the ways that lead through it.
const TILE: usize = 16;
/// How many objects' ways a tile keeps, the longest.
const WAYS: usize = 4;
/// The most moments the shutter's time is cut into.
const MOMENTS: f32 = 64.0;
/// How far, in pixels, a surface may miss a pixel's centre and still be on it.
const REACH: f32 = 0.75;
/// How far, in pixels to each side, what is hidden is looked for beside what hides it.
const HIDDEN: u32 = 48;

/// Where a point of the picture is when the shutter opens and when it closes, in pixels from where
/// it is in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Way {
    open: Vec2,
    close: Vec2,
}

impl Way {
    /// How far from its place in the picture the point is at `moment` (0 as the shutter opens, 1 as
    /// it closes; the picture is of `now`): on the curve through the three places, or the line when
    /// the picture is of one of the ends.
    fn at(self, moment: f32, now: f32) -> Vec2 {
        if now <= 0.0 {
            self.close * moment
        } else if now >= 1.0 {
            self.open * (1.0 - moment)
        } else {
            self.open * ((moment - now) * (moment - 1.0) / now) + self.close * (moment * (moment - now) / (1.0 - now))
        }
    }

    fn length(self) -> f32 {
        self.open.length() + self.close.length()
    }

    /// Whether it leaves its pixel.
    fn moves(self) -> bool {
        self.open.length_squared().max(self.close.length_squared()) >= 0.25
    }
}

/// An object that is elsewhere, or has another shape, when the shutter opens or closes.
struct Mover {
    mesh: Arc<Prepared>,
    world: Mat4,
    /// World to its own space, now.
    back: Mat4,
    /// Its own space to the camera's picture as the shutter opens and as it closes.
    ends: [Mat4; 2],
    /// Its vertices then, where its shape changes.
    shapes: [Option<Vec<Vec3>>; 2],
    /// It is see-through: the picture's depth is that of what lies behind it.
    clear: bool,
}

impl Mover {
    /// The corners of `face` that `local` lies between, and how much of each.
    fn corners(&self, face: u32, local: Vec3) -> Option<[(usize, f32); 3]> {
        let positions = &self.mesh.mesh.positions;
        let face = self.mesh.mesh.faces.get(face as usize)?;
        let (&first, rest) = face.split_first()?;
        let mut best: Option<(f32, [(usize, f32); 3])> = None;
        for (&second, &third) in rest.iter().zip(rest.iter().skip(1)) {
            let at = |index: u32| positions.get(index as usize).copied();
            let (a, b, c) = (at(first)?, at(second)?, at(third)?);
            let (along, across, to) = (b - a, c - a, local - a);
            let (aa, ab, bb) = (along.dot(along), along.dot(across), across.dot(across));
            let (ta, tb) = (to.dot(along), to.dot(across));
            let area = aa * bb - ab * ab;
            if area <= f32::MIN_POSITIVE {
                continue;
            }
            let (second_part, third_part) = ((bb * ta - ab * tb) / area, (aa * tb - ab * ta) / area);
            let parts = [1.0 - second_part - third_part, second_part, third_part];
            let inside = parts.iter().copied().fold(f32::INFINITY, f32::min);
            if best.is_none_or(|(most, _)| inside > most) {
                best = Some((inside, [(first as usize, parts[0]), (second as usize, parts[1]), (third as usize, parts[2])]));
            }
        }
        best.map(|(_, corners)| corners)
    }

    /// Where the ray from `from` along `along` meets the plane of `face`, now.
    fn depth(&self, face: u32, from: Vec3, along: Vec3) -> Option<f32> {
        let corners = self.mesh.mesh.faces.get(face as usize)?;
        let point = self.world.transform_point3(*self.mesh.mesh.positions.get(*corners.first()? as usize)?);
        let normal = self.back.transpose().transform_vector3(*self.mesh.face_normals.get(face as usize)?);
        let depth = (point - from).dot(normal) / along.dot(normal);
        (depth.is_finite() && depth > 0.0).then_some(depth)
    }
}

/// Of each pixel, the way of its surface (none for what does not move of itself), its depth, and
/// the place of what moves in [`Shutter::movers`], or [`NONE`].
struct Found {
    ways: Vec<Way>,
    depths: Vec<f32>,
    movers: Vec<u32>,
}

/// What moves while the shutter is open.
pub(super) struct Shutter {
    /// The camera's picture as the shutter opens and as it closes, when they are not the same.
    camera: Option<(Mat4, Mat4)>,
    /// The same, from where the camera is in the picture.
    turns: [Mat4; 2],
    movers: Vec<Mover>,
    /// The place of each moving object in `movers`.
    places: HashMap<Id, u32>,
    /// The moment of the picture: 0 as the shutter opens, 1 as it closes.
    now: f32,
}

impl Shutter {
    /// The shutter of a picture `width` by `height` of `meshes`, of which `clear` tells the
    /// see-through ones; `None` without motion blur, or when nothing moves. The picture is
    /// independent of the playback order, and nothing in the document moves.
    pub(super) fn open(
        scene: &Scene,
        meshes: &[(&Object, Arc<Prepared>, Mat4)],
        clear: impl Fn(usize) -> bool,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        let camera = scene.camera?;
        let frame = scene.animation.timeline.frame as f32;
        let (start, end) = scene.render.motion_blur.interval(frame)?;
        let look = |scene: &Scene| Some(view::camera_view(scene, camera)?.fit(width, height, width, height).view_projection());
        let shown = look(scene)?;
        let keys = parallel::map(meshes, 1, |(object, _, _)| object.evaluation_key(scene));
        let keyed: Vec<_> = meshes.iter().zip(keys).collect();
        let mut sample = scene.clone();
        let mut at = |frame: f32| {
            sample.go_to_frame(frame);
            let places = parallel::map(&keyed, 1, |((object, prepared, world), key)| {
                let place = sample.world_matrix(object.id).unwrap_or(*world);
                let shape = sample
                    .object(object.id)
                    .ok()
                    .filter(|there| there.evaluation_key(&sample) != *key)
                    .and_then(|there| there.evaluated_mesh(&sample))
                    .filter(|there| there.faces == prepared.mesh.faces && there.positions.len() == prepared.mesh.positions.len())
                    .filter(|there| there.positions != prepared.mesh.positions)
                    .map(|there| there.positions);
                (place, shape)
            });
            Some((look(&sample)?, places))
        };
        let ((now, held), (first, opened), (last, closed)) = (at(frame)?, at(start)?, at(end)?);
        // What was moved by hand since its last key goes on from where it was put.
        let from = |end: Mat4, now: Mat4, shown: Mat4| if now == shown { end } else { end * now.inverse() * shown };
        let turns = [from(first, now, shown), from(last, now, shown)];
        let (mut movers, mut places) = (Vec::new(), HashMap::new());
        for (index, ((((object, prepared, world), held), opened), closed)) in meshes.iter().zip(held).zip(opened).zip(closed).enumerate() {
            let ends = [opened.0, closed.0].map(|end| if end == held.0 { *world } else { from(end, held.0, *world) });
            let shapes = if held.1.is_none() { [opened.1, closed.1] } else { [None, None] };
            let back = world.inverse();
            if (ends == [*world; 2] && shapes == [None, None]) || !(back.is_finite() && ends.iter().all(|end| end.is_finite())) {
                continue;
            }
            let [open, close] = ends;
            let mover =
                Mover { mesh: Arc::clone(prepared), world: *world, back, ends: [turns[0] * open, turns[1] * close], shapes, clear: clear(index) };
            places.insert(object.id, u32::try_from(movers.len()).ok()?);
            movers.push(mover);
        }
        let camera = (first != last).then_some((first, last));
        (camera.is_some() || !movers.is_empty()).then_some(Self { camera, turns, movers, places, now: (frame - start) / (end - start) })
    }

    /// Blurs `canvas`, a picture seen by `view`, in linear light. Its depth, objects and faces stay
    /// those of its moment.
    pub(super) fn blur(&self, canvas: &mut Canvas, view: &Projector) {
        let width = canvas.width as usize;
        if width == 0 || canvas.height == 0 {
            return;
        }
        if self.movers.is_empty() {
            if let Some(pair) = self.camera {
                landscape::blur(canvas, view, pair, None);
            }
            return;
        }
        let Found { ways, depths, movers } = self.ways(canvas, view);
        if let Some(pair) = self.camera {
            // What moves of itself neither takes part in the blur of what stands still nor gets it.
            let still: Vec<f32> = canvas.depth.iter().zip(&movers).map(|(depth, mover)| if *mover == NONE { *depth } else { f32::NAN }).collect();
            landscape::blur(canvas, view, pair, Some(&still));
        }
        let height = canvas.height as usize;
        let tiles = Tiles::new(&ways, &depths, &movers, width, self.now);
        let moving: BTreeSet<u32> = tiles.passes.iter().flatten().map(|pass| pass.mover).collect();
        let every: Vec<(u32, &Mover)> = (0..).zip(&self.movers).collect();
        let covers = parallel::map(&every, 1, |(place, mover)| moving.contains(place).then(|| Cover::new(mover, view, width, height)));
        let read = canvas.color.clone();
        let seen =
            Seen { colors: &read, depths: &depths, movers: &movers, ways: &ways, covers: &covers, tiles: &tiles, width, height, now: self.now };
        parallel::rows(&mut canvas.color, width, |y, row| {
            for (x, pixel) in row.iter_mut().enumerate() {
                if let Some(light) = seen.through(x, y) {
                    *pixel = [light.x, light.y, light.z, pixel[3]];
                }
            }
        });
    }

    /// What moves in each pixel, where it goes, and how far away it is.
    fn ways(&self, canvas: &Canvas, view: &Projector) -> Found {
        let width = canvas.width as usize;
        let sight = Sight::new(view, canvas.width, canvas.height);
        let limit = landscape::CAMERA_REACH * canvas.width as f32;
        let mut found: Vec<(Way, f32, u32)> = canvas.depth.iter().map(|depth| (Way::default(), *depth, NONE)).collect();
        parallel::rows(&mut found, width, |y, row| {
            // The pixels beside each other are of the same object, as a rule.
            let mut last = (NONE, None);
            for (x, (way, distance, place)) in row.iter_mut().enumerate() {
                let slot = y * width + x;
                let object = canvas.object.get(slot).copied().unwrap_or(NONE);
                if object != last.0 {
                    last = (object, self.places.get(&object).and_then(|place| Some((*place, self.movers.get(*place as usize)?))));
                }
                let Some((index, mover)) = last.1 else { continue };
                *place = index;
                let face = canvas.face.get(slot).copied().unwrap_or(NONE);
                let here = vec2(x as f32 + 0.5, y as f32 + 0.5);
                let (from, along) = sight.ray(here.x, here.y);
                let depth = if mover.clear { mover.depth(face, from, along).unwrap_or(*distance) } else { *distance };
                if let Some(there) = self.way(mover, face, view, here, from + along * depth, limit) {
                    (*way, *distance) = (there, depth);
                }
            }
        });
        let mut out =
            Found { ways: Vec::with_capacity(found.len()), depths: Vec::with_capacity(found.len()), movers: Vec::with_capacity(found.len()) };
        for (way, depth, mover) in found {
            out.ways.push(way);
            out.depths.push(depth);
            out.movers.push(mover);
        }
        out
    }

    /// The way of the `point` of `mover`'s `face` that the picture shows at `here`.
    fn way(&self, mover: &Mover, face: u32, view: &Projector, here: Vec2, point: Vec3, limit: f32) -> Option<Way> {
        let local = mover.back.transform_point3(point);
        let corners = if mover.shapes.iter().any(Option::is_some) { mover.corners(face, local) } else { None };
        let on_screen = |end: Mat4, point: Vec3| {
            let clip = end * point.extend(1.0);
            let place = view.to_screen(clip).truncate();
            (clip.w > 1e-4 && place.is_finite()).then_some(place - here)
        };
        let carried = |shape: &Option<Vec<Vec3>>| {
            // As far as the corners it lies between have gone.
            let gone = shape.as_ref().zip(corners).map(|(shape, corners)| {
                let gone = |(index, part): (usize, f32)| Some((*shape.get(index)? - *mover.mesh.mesh.positions.get(index)?) * part);
                corners.into_iter().filter_map(gone).sum::<Vec3>()
            });
            local + gone.unwrap_or(Vec3::ZERO)
        };
        let [open, close] = &mover.shapes;
        let way = Way { open: on_screen(mover.ends[0], carried(open))?, close: on_screen(mover.ends[1], carried(close))? };
        // The camera's own way is cut short. What hardly moves of itself goes with what stands
        // still beside it, and what moves as much as the camera has its whole way.
        if self.camera.is_none() {
            return Some(way);
        }
        let passed = Way { open: on_screen(self.turns[0], point)?, close: on_screen(self.turns[1], point)? };
        let most = |way: Way| way.open.length().max(way.close.length());
        let turned = most(passed);
        if turned <= limit {
            return Some(way);
        }
        let own = most(Way { open: way.open - passed.open, close: way.close - passed.close });
        let short = limit / turned;
        let kept = short + (1.0 - short) * (own / turned).min(1.0);
        Some(Way { open: way.open * kept, close: way.close * kept })
    }
}

/// An object's way through a tile, and how far away the object is.
#[derive(Clone, Copy)]
struct Pass {
    /// Its place in [`Shutter::movers`].
    mover: u32,
    way: Way,
    depth: f32,
}

/// The ways that lead through each tile of the picture while the shutter is open.
struct Tiles {
    across: usize,
    passes: Vec<Vec<Pass>>,
}

impl Tiles {
    fn new(ways: &[Way], depths: &[f32], movers: &[u32], width: usize, now: f32) -> Self {
        let across = width.div_ceil(TILE).max(1);
        let down = ways.len().div_ceil(width.max(1)).div_ceil(TILE);
        // The longest way of each object in each tile.
        let bands: Vec<usize> = (0..down).collect();
        let starts: Vec<Vec<Pass>> = parallel::map(&bands, 1, |band| {
            let mut row: Vec<Vec<Pass>> = vec![Vec::new(); across];
            let from = band * TILE * width;
            let pixels = ways.iter().zip(depths).zip(movers).skip(from).take(TILE * width);
            for (at, ((way, depth), mover)) in pixels.enumerate() {
                if way.moves()
                    && let Some(tile) = row.get_mut(at % width / TILE)
                {
                    keep(tile, Pass { mover: *mover, way: *way, depth: *depth });
                }
            }
            row
        })
        .into_iter()
        .flatten()
        .collect();
        // Every tile it passes gets it.
        let mut passes = vec![Vec::new(); starts.len()];
        for (index, start) in starts.iter().enumerate() {
            let corner = vec2((index % across * TILE) as f32, (index / across * TILE) as f32);
            for pass in start {
                let steps = (pass.way.length() / TILE as f32).ceil().clamp(1.0, 512.0) as u32 * 2;
                for step in 0..=steps {
                    let place = (corner + pass.way.at(step as f32 / steps as f32, now)) / TILE as f32;
                    // A turning object's other points go a little beside this one.
                    let (low, high) = (place.floor() - 1.0, place.ceil() + 1.0);
                    let range = |low: f32, high: f32, count: usize| low.max(0.0) as usize..((high + 1.0).max(0.0) as usize).min(count);
                    for row in range(low.y, high.y, down) {
                        for column in range(low.x, high.x, across) {
                            if let Some(tile) = passes.get_mut(row * across + column) {
                                keep(tile, *pass);
                            }
                        }
                    }
                }
            }
        }
        Self { across, passes }
    }

    fn at(&self, x: usize, y: usize) -> &[Pass] {
        self.passes.get(y / TILE * self.across + x / TILE).map(Vec::as_slice).unwrap_or_default()
    }
}

/// Keeps `pass` in `tile`: the longest of each object, of the [`WAYS`] objects that go farthest.
fn keep(tile: &mut Vec<Pass>, pass: Pass) {
    if let Some(kept) = tile.iter_mut().find(|kept| kept.mover == pass.mover) {
        if pass.way.length() > kept.way.length() {
            *kept = pass;
        }
    } else if tile.len() < WAYS {
        tile.push(pass);
    } else if let Some(shortest) = tile.iter_mut().min_by(|a, b| a.way.length().total_cmp(&b.way.length()))
        && shortest.way.length() < pass.way.length()
    {
        *shortest = pass;
    }
}

/// The pixels an object covers in the picture, those something in front hides too, and how far away
/// it is in each.
struct Cover {
    left: usize,
    top: usize,
    width: usize,
    /// Infinite where it is not.
    depths: Vec<f32>,
}

impl Cover {
    /// What `mover` covers of a picture `width` by `height`, seen by `view`. A triangle that reaches
    /// behind the eye is left out.
    fn new(mover: &Mover, view: &Projector, width: usize, height: usize) -> Self {
        let to_clip = view.view_projection() * mover.world;
        let sight = Sight::new(view, width as u32, height as u32);
        let corners: Vec<Option<Vec2>> = mover
            .mesh
            .mesh
            .positions
            .iter()
            .map(|point| {
                let clip = to_clip * point.extend(1.0);
                let place = view.to_screen(clip).truncate();
                (clip.w > 1e-4 && place.is_finite()).then_some(place)
            })
            .collect();
        let size = vec2(width as f32, height as f32);
        let (low, high) = corners.iter().flatten().fold((size, Vec2::ZERO), |(low, high), place| (low.min(*place), high.max(*place)));
        let (low, high) = (low.max(Vec2::ZERO).floor(), high.min(size).ceil());
        let (left, top) = (low.x as usize, low.y as usize);
        let (across, down) = ((high.x - low.x).max(0.0) as usize, (high.y - low.y).max(0.0) as usize);
        let mut depths = vec![f32::INFINITY; across * down];
        for (triangle, _) in &mover.mesh.triangles {
            let corner = |index: u32| corners.get(index as usize).copied().flatten().map(|place| place - low);
            let [Some(a), Some(b), Some(c)] = triangle.map(corner) else { continue };
            let range = |low: f32, high: f32, count: usize| (low - 0.5).ceil().max(0.0) as usize..((high + 0.5).floor().max(0.0) as usize).min(count);
            let (rows, columns) =
                (range(a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y), down), range(a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x), across));
            if rows.is_empty() || columns.is_empty() {
                continue;
            }
            let point = |index: u32| mover.mesh.mesh.positions.get(index as usize).map(|point| mover.world.transform_point3(*point));
            let [Some(first), Some(second), Some(third)] = triangle.map(point) else { continue };
            let normal = (second - first).cross(third - first);
            for y in rows {
                for x in columns.clone() {
                    let here = vec2(x as f32 + 0.5, y as f32 + 0.5);
                    let sides = [(b - a).perp_dot(here - a), (c - b).perp_dot(here - b), (a - c).perp_dot(here - c)];
                    if (sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0))
                        && let Some(nearest) = depths.get_mut(y * across + x)
                    {
                        let (from, along) = sight.ray(here.x + low.x, here.y + low.y);
                        let depth = (first - from).dot(normal) / along.dot(normal);
                        if depth > 0.0 && depth < *nearest {
                            *nearest = depth;
                        }
                    }
                }
            }
        }
        Self { left, top, width: across, depths }
    }

    /// How far away it is in the pixel (`x`, `y`) of the picture; `None` where it is not.
    fn depth(&self, x: usize, y: usize) -> Option<f32> {
        let (x, y) = (x.checked_sub(self.left)?, y.checked_sub(self.top)?);
        (x < self.width).then(|| self.depths.get(y * self.width + x).copied())?.filter(|depth| depth.is_finite())
    }
}

/// The picture of one moment, from which the others are read.
struct Seen<'a> {
    colors: &'a [[f32; 4]],
    depths: &'a [f32],
    movers: &'a [u32],
    ways: &'a [Way],
    /// What each moving object covers.
    covers: &'a [Option<Cover>],
    tiles: &'a Tiles,
    width: usize,
    height: usize,
    now: f32,
}

impl Seen<'_> {
    /// The light a pixel gets while the shutter is open; `None` where nothing moves.
    fn through(&self, x: usize, y: usize) -> Option<Vec3> {
        let slot = y * self.width + x;
        let passing = self.tiles.at(x, y);
        if passing.is_empty() {
            return None;
        }
        let own = Pass { mover: *self.movers.get(slot)?, way: *self.ways.get(slot)?, depth: *self.depths.get(slot)? };
        let farthest = passing.iter().map(|pass| pass.way.length()).fold(own.way.length(), f32::max);
        let moments = farthest.ceil().clamp(2.0, MOMENTS);
        let light = |slot: usize| self.colors.get(slot).map_or(Vec3::ZERO, |[r, g, b, _]| Vec3::new(*r, *g, *b));
        let base = light(slot);
        let mut change = Vec3::ZERO;
        let here = vec2(x as f32 + 0.5, y as f32 + 0.5);
        for moment in 0..moments as u32 {
            let shown = self.shown(here, slot, own, passing, (moment as f32 + 0.5) / moments);
            if shown != slot {
                change += light(shown) - base;
            }
        }
        (change != Vec3::ZERO).then(|| base + change / moments)
    }

    /// The pixel of the picture `at` is in.
    fn slot(&self, at: Vec2) -> Option<usize> {
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < self.width as f32 && at.y < self.height as f32;
        inside.then(|| at.y as usize * self.width + at.x as usize)
    }

    /// The pixel of the picture whose surface is at `here` at `moment`, the nearest one: that of the
    /// pixel itself (`slot`, `own`) or one of those `passing`.
    fn shown(&self, here: Vec2, slot: usize, own: Pass, passing: &[Pass], moment: f32) -> usize {
        let stays = !own.way.moves();
        let mut front = stays.then_some((own.depth, slot));
        let mut uncovered = None;
        for pass in (!stays).then_some(&own).into_iter().chain(passing) {
            let mut way = pass.way;
            // The way of the point that will be here is known only at that point: go and look.
            for _ in 0..4 {
                let from = here - way.at(moment, self.now);
                let Some(found) = self.slot(from) else {
                    // It came from beyond the picture, whose edge shows what lies there.
                    if pass.mover == own.mover && uncovered.is_none() {
                        let size = vec2(self.width as f32, self.height as f32);
                        uncovered = self.slot(from.clamp(Vec2::ZERO, size - 0.5)).filter(|found| self.lies_behind(*found, own));
                    }
                    break;
                };
                let (Some(&mover), Some(&depth), Some(&theirs)) = (self.movers.get(found), self.depths.get(found), self.ways.get(found)) else {
                    break;
                };
                if mover == pass.mover {
                    if (from.floor() + 0.5 + theirs.at(moment, self.now) - here).abs().max_element() <= REACH {
                        if front.is_none_or(|(nearest, _)| depth < nearest) {
                            front = Some((depth, found));
                        }
                        break;
                    }
                    way = theirs;
                    continue;
                }
                let cover = self.covers.get(pass.mover as usize).and_then(Option::as_ref);
                let there = cover.and_then(|cover| cover.depth(found % self.width, found / self.width));
                // In front of what is seen there it has a hole.
                if let Some(depth) = there.filter(|there| *there > depth) {
                    // It is there, behind something: it looks as it does beside that.
                    if front.is_none_or(|(nearest, _)| depth < nearest)
                        && let Some(beside) = self.beside(from, way, |found| self.movers.get(found) == Some(&pass.mover))
                    {
                        front = Some((depth, beside));
                    }
                } else if pass.mover == own.mover && uncovered.is_none() {
                    // It has left the pixel, or has yet to come: what lies beside it shows.
                    let behind = |found| self.lies_behind(found, own);
                    uncovered = if behind(found) { Some(found) } else { self.beside(from, way, behind) };
                }
                break;
            }
        }
        front.map(|(_, found)| found).or(uncovered).unwrap_or(slot)
    }

    /// Whether the pixel `found` shows another object than `own`, farther away: what `own` hides.
    fn lies_behind(&self, found: usize, own: Pass) -> bool {
        self.movers.get(found) != Some(&own.mover) && self.depths.get(found).is_some_and(|depth| *depth > own.depth)
    }

    /// The pixel nearest to `from`, to either side of it along `way`, that `is` what is looked for.
    fn beside(&self, from: Vec2, way: Way, is: impl Fn(usize) -> bool) -> Option<usize> {
        let along = (way.close - way.open).normalize_or_zero();
        (1..=HIDDEN)
            .find_map(|step| [1.0, -1.0].into_iter().filter_map(|sign| self.slot(from + along * (step as f32 * sign))).find(|found| is(*found)))
    }
}
