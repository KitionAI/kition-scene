//! The Scene kit's shader nodes: a material's shader group (`Tree::Shader`) compiled once into a
//! [`Program`] and evaluated at surface points into a [`Closure`] (the lobes a renderer scatters
//! light with, the light the surface sends out, and what it lets through). The tracer evaluates the group at the hit and
//! scatters light off every lobe. The software rasterizer evaluates it at each point a camera
//! render shows, draws a single representative surface ([`Closure::flatten`]), and reads constant
//! direction settings once per object.
//!
//! The nodes' outputs are checked by the tests of each module and by the renderers' reference
//! tests.

mod brush;
pub mod classic;
pub mod closure;
mod fibres;
pub mod hair;
pub mod noise;
pub mod program;
mod sheen;
pub use sheen::Sheen;
pub mod textures;
pub mod voronoi;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

pub use brush::Brush;
pub use closure::{Closure, Flat, Lobe, Phase, Principled, VolumeLobe, grazing_reflectance, normal_reflectance};
pub use program::{Lit, NODES, Program, Scratch, Shader};
pub use textures::{Kept, Picture, Pictures};

/// Whose space a direction or a place is told in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    World,
    Object,
    Camera,
}

impl Frame {
    pub fn parse(text: &str) -> Self {
        match text {
            "object" => Self::Object,
            "camera" => Self::Camera,
            _ => Self::World,
        }
    }
}

/// Where an object's surface points sit: its transform and the box generated coordinates span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    world_to_object: Mat4,
    object_to_world: Mat4,
    /// Object-space normals to world space.
    normal_to_world: Mat3,
    min: Vec3,
    size: Vec3,
    /// The camera's space: X right, Y up and Z ahead.
    world_to_camera: Mat4,
    camera_to_world: Mat4,
}

impl Space {
    /// An object's space: its world matrix and its (undeformed) bounds in object space.
    pub fn new(object_to_world: Mat4, min: Vec3, max: Vec3) -> Self {
        let world_to_object = object_to_world.inverse();
        let world_to_object = if world_to_object.is_finite() { world_to_object } else { Mat4::IDENTITY };
        let normal_to_world = Mat3::from_mat4(world_to_object).transpose();
        Self {
            world_to_object,
            object_to_world,
            normal_to_world,
            min,
            size: max - min,
            world_to_camera: Mat4::IDENTITY,
            camera_to_world: Mat4::IDENTITY,
        }
    }

    /// The space as the camera at `camera` (looking along its −Z, with Y up) sees it.
    pub fn seen_from(mut self, camera: Mat4) -> Self {
        let ahead = camera * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
        let inverse = ahead.inverse();
        if inverse.is_finite() {
            (self.camera_to_world, self.world_to_camera) = (ahead, inverse);
        }
        self
    }

    /// A world point in the camera's space.
    pub fn view(&self, world: Vec3) -> Vec3 {
        self.world_to_camera.transform_point3(world)
    }

    /// The matrices from a frame to the world and back.
    fn frame(&self, frame: Frame) -> [&Mat4; 2] {
        match frame {
            Frame::World => [&Mat4::IDENTITY; 2],
            Frame::Object => [&self.object_to_world, &self.world_to_object],
            Frame::Camera => [&self.camera_to_world, &self.world_to_camera],
        }
    }

    /// A direction told in another frame.
    pub fn turn_vector(&self, from: Frame, to: Frame, vector: Vec3) -> Vec3 {
        if from == to { vector } else { self.frame(to)[1].transform_vector3(self.frame(from)[0].transform_vector3(vector)) }
    }

    /// A place told in another frame.
    pub fn turn_point(&self, from: Frame, to: Frame, point: Vec3) -> Vec3 {
        if from == to { point } else { self.frame(to)[1].transform_point3(self.frame(from)[0].transform_point3(point)) }
    }

    /// A normal told in another frame: it stays square to its surface.
    pub fn turn_normal(&self, from: Frame, to: Frame, normal: Vec3) -> Vec3 {
        let turned = |matrix: &Mat4, normal: Vec3| Mat3::from_mat4(*matrix).transpose() * normal;
        (if from == to { normal } else { turned(self.frame(to)[0], turned(self.frame(from)[1], normal)) }).normalize_or_zero()
    }

    /// How a value changes along the world's axes, told how it does along the object's.
    pub fn slope(&self, object: Vec3) -> Vec3 {
        self.normal_to_world * object
    }

    /// World space as the object's, over the unit box around the origin.
    pub fn identity() -> Self {
        Self::new(Mat4::IDENTITY, Vec3::splat(-1.0), Vec3::splat(1.0))
    }

    /// A world point in object space.
    pub fn object(&self, world: Vec3) -> Vec3 {
        self.world_to_object.transform_point3(world)
    }

    /// A world point in generated coordinates: 0 to 1 across the bounds (0.5 across a flat axis).
    pub fn generated(&self, world: Vec3) -> Vec3 {
        let local = self.object(world);
        let axis = |value: f32, min: f32, size: f32| if size.abs() > 1e-8 { (value - min) / size } else { 0.5 };
        Vec3::new(axis(local.x, self.min.x, self.size.x), axis(local.y, self.min.y, self.size.y), axis(local.z, self.min.z, self.size.z))
    }

    /// A world direction (a normal) in object space.
    pub fn object_normal(&self, world: Vec3) -> Vec3 {
        (Mat3::from_mat4(self.object_to_world).transpose() * world).normalize_or_zero()
    }

    /// An object-space normal in world space.
    pub fn world_normal(&self, object: Vec3) -> Vec3 {
        (self.normal_to_world * object).normalize_or_zero()
    }
}

/// What a mesh's attributes are around a point: their values at the corners of its triangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reading<'a> {
    /// The corners' values of each attribute the shader group reads, in [`Program::attributes`]'
    /// order; an attribute the mesh has not is zero.
    pub corners: &'a [[Vec4; 3]],
    /// The second and third corner's share of the point.
    pub weights: Vec2,
    /// How these two change with the position (zero where nothing asks).
    pub across: [Vec3; 2],
    /// The values of the object, or of the instance, as a whole, in [`Program::own`]'s order.
    pub own: &'a [Vec4],
}

/// Something a shader group reads of an object as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Own {
    /// A named value of the instance.
    Named(String),
    /// The object's colour.
    Color,
    /// A number between 0 and 1 for each object and for each instance.
    Random,
}

/// What `program` reads of `object` as a whole, where it stands in place `place` of those it has
/// (0 for an object that stands in one).
pub fn own_values<'a>(program: &'a Program, object: &'a kition_scene_model::Object, place: usize) -> impl Iterator<Item = Vec4> + 'a {
    program.own().iter().map(move |own| match own {
        Own::Named(name) => object.placed.as_ref().and_then(|placed| placed.value(name, place)).unwrap_or(Vec4::ZERO),
        Own::Color => Vec4::from(object.color),
        Own::Random => Vec4::splat(random(object, place)),
    })
}

/// The random number of an object, or of its instance `place`: the same in every picture. The name
/// gives it, so that one more object leaves those of the others as they are.
fn random(object: &kition_scene_model::Object, place: usize) -> f32 {
    let mix = |hash: u64, value: u64| (hash ^ value).wrapping_mul(0x0000_0100_0000_01b3);
    let name = object.name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| mix(hash, u64::from(byte)));
    let mut bits = mix(name, place as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((bits ^ (bits >> 31)) >> 40) as f32 / (1u32 << 24) as f32
}

impl Reading<'_> {
    /// How the shares of a triangle's second and third corner change with the position, for the
    /// edges from its first corner to them.
    pub fn slopes(edge1: Vec3, edge2: Vec3) -> [Vec3; 2] {
        let (aa, ab, bb) = (edge1.dot(edge1), edge1.dot(edge2), edge2.dot(edge2));
        let det = aa * bb - ab * ab;
        if det <= 1e-24 { [Vec3::ZERO; 2] } else { [(edge1 * bb - edge2 * ab) / det, (edge2 * aa - edge1 * ab) / det] }
    }

    fn value(&self, index: usize) -> Vec4 {
        let [a, b, c] = self.corners.get(index).copied().unwrap_or([Vec4::ZERO; 3]);
        a + (b - a) * self.weights.x + (c - a) * self.weights.y
    }
}

/// The corners' values of the attributes `program` reads on each of a mesh's `triangles`, all of a
/// triangle's together.
pub fn corner_attributes(program: &Program, mesh: &kition_scene_model::Mesh, triangles: &[([u32; 3], u32)]) -> Vec<[Vec4; 3]> {
    /// Values for each corner of each face, or for each vertex.
    enum Column {
        Corners(Vec<Vec<Vec2>>),
        Vertices(Vec<Vec4>),
    }
    let column = |name: &String| {
        let corners = mesh.uv_set(name).map(Column::Corners);
        corners.or_else(|| kition_scene_model::vertex_data::named(mesh, name).map(Column::Vertices))
    };
    let columns: Vec<Option<Column>> = program.attributes().iter().map(column).collect();
    let mut out = Vec::with_capacity(if columns.is_empty() { 0 } else { triangles.len() * columns.len() });
    for (corners, face) in triangles {
        let slots = mesh.faces.get(*face as usize).map_or([0; 3], |face| corners.map(|vertex| face.iter().position(|at| *at == vertex).unwrap_or(0)));
        for column in &columns {
            out.push(match column {
                Some(Column::Vertices(values)) => corners.map(|vertex| values.get(vertex as usize).copied().unwrap_or(Vec4::ZERO)),
                Some(Column::Corners(faces)) => {
                    let values = faces.get(*face as usize);
                    slots.map(|slot| values.and_then(|values| values.get(slot)).map_or(Vec4::ZERO, |uv| Vec4::new(uv.x, uv.y, 0.0, 1.0)))
                }
                None => [Vec4::ZERO; 3],
            });
        }
    }
    out
}

/// The ray that sees a point: a node can tell what the camera sees from what light does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub kind: RayKind,
    /// It went through the last surface it met.
    pub through: bool,
    /// How far it has come, in metres; 0 for one from the camera when nobody knows.
    pub length: f32,
    /// How many times light turned between it and the camera.
    pub depth: u32,
}

/// Where a ray comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayKind {
    Camera,
    /// It looks whether something is between a place and a light.
    Shadow,
    /// From a matt surface.
    Diffuse,
    /// From a shiny one.
    Glossy,
}

impl Ray {
    pub const CAMERA: Self = Self::new(RayKind::Camera);

    pub const fn new(kind: RayKind) -> Self {
        Self { kind, through: false, length: 0.0, depth: if matches!(kind, RayKind::Camera) { 0 } else { 1 } }
    }
}

/// A surface point being shaded, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point<'a> {
    pub position: Vec3,
    /// The shading normal (interpolated), facing the side the point is seen from.
    pub normal: Vec3,
    /// The face's own normal, on the same side.
    pub true_normal: Vec3,
    /// Towards the viewer.
    pub incoming: Vec3,
    pub uv: Vec2,
    /// How the position changes along U and V (zero without texture coordinates).
    pub dpdu: Vec3,
    pub dpdv: Vec3,
    /// The texture coordinates' tangent with the bitangent's sign in `w` (zero without one).
    pub tangent: Vec4,
    /// Seen from behind the face.
    pub backfacing: bool,
    /// How wide a pixel of the picture is there, in metres; 0 when nobody knows.
    pub footprint: f32,
    /// The mesh's attributes there.
    pub reading: Reading<'a>,
    pub ray: Ray,
}

impl Point<'_> {
    /// A point at `position` facing `normal`, seen along it, with no texture coordinates.
    pub fn at(position: Vec3, normal: Vec3) -> Self {
        Self {
            position,
            normal,
            true_normal: normal,
            incoming: normal,
            uv: Vec2::ZERO,
            dpdu: Vec3::ZERO,
            dpdv: Vec3::ZERO,
            tangent: Vec4::ZERO,
            backfacing: false,
            footprint: 0.0,
            reading: Reading::default(),
            ray: Ray::CAMERA,
        }
    }

    /// The point moved by `offset` along the surface: its texture coordinates follow.
    pub fn moved(&self, offset: Vec3) -> Self {
        let mut out = *self;
        out.position += offset;
        let [u, v] = self.reading.across;
        out.reading.weights += Vec2::new(u.dot(offset), v.dot(offset));
        let (uu, uv, vv) = (self.dpdu.dot(self.dpdu), self.dpdu.dot(self.dpdv), self.dpdv.dot(self.dpdv));
        let det = uu * vv - uv * uv;
        if det.abs() > 1e-20 {
            let (a, b) = (self.dpdu.dot(offset), self.dpdv.dot(offset));
            out.uv += Vec2::new((vv * a - uv * b) / det, (uu * b - uv * a) / det);
        }
        out
    }

    /// A tangent along the surface: the texture coordinates' when there is one, else one around
    /// the object's up axis.
    pub fn tangent_axis(&self) -> Vec3 {
        let normal = self.normal;
        let along = |t: Vec3| (t - normal * normal.dot(t)).normalize_or_zero();
        let from_uv = along(self.tangent.truncate());
        if from_uv != Vec3::ZERO {
            return from_uv;
        }
        let around = along(Vec3::Z.cross(self.position));
        if around != Vec3::ZERO { around } else { along(if normal.x.abs() < 0.9 { Vec3::X } else { Vec3::Y }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_space_turns_what_it_is_told_between_its_frames() {
        // An object twice as wide, a quarter turn about Z, and a camera that looks along world X.
        let object = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0))
            * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0));
        let camera = Mat4::look_to_rh(Vec3::X * -4.0, Vec3::X, Vec3::Z).inverse();
        let space = Space::new(object, Vec3::splat(-1.0), Vec3::splat(1.0)).seen_from(camera);
        let close = |found: Vec3, expected: Vec3| assert!(found.abs_diff_eq(expected, 1e-5), "{found}, not {expected}");
        // Ahead of the camera is Z, its right X (world −Y here) and its up Y.
        close(space.view(Vec3::new(6.0, -1.0, 2.0)), Vec3::new(1.0, 2.0, 10.0));
        close(space.turn_vector(Frame::World, Frame::Camera, Vec3::X), Vec3::Z);
        close(space.turn_point(Frame::Object, Frame::World, Vec3::X), Vec3::new(1.0, 4.0, 3.0));
        close(space.turn_vector(Frame::Object, Frame::World, Vec3::X), Vec3::Y * 2.0);
        // A slope of the object keeps square to its surface though the object is drawn out.
        let (along, across) = (Vec3::new(1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.0));
        let (surface, normal) = (space.turn_vector(Frame::Object, Frame::Camera, along), space.turn_normal(Frame::Object, Frame::Camera, across));
        assert!(surface.dot(normal).abs() < 1e-5 && (normal.length() - 1.0).abs() < 1e-5, "{surface} {normal}");
        for (from, to) in [(Frame::World, Frame::Object), (Frame::Object, Frame::Camera), (Frame::Camera, Frame::World)] {
            let there = space.turn_point(from, to, Vec3::new(0.3, -0.2, 0.9));
            close(space.turn_point(to, from, there), Vec3::new(0.3, -0.2, 0.9));
        }
    }
}
