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
pub mod closure;
mod fibres;
pub mod noise;
pub mod program;
mod sheen;
pub use sheen::Sheen;
pub mod textures;
pub mod voronoi;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

pub use brush::Brush;
pub use closure::{Closure, Flat, Lobe, Phase, Principled, VolumeLobe, grazing_reflectance, normal_reflectance};
pub use program::Program;
pub use textures::{Picture, Pictures};

/// Where an object's surface points sit: its transform and the box generated coordinates span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    world_to_object: Mat4,
    object_to_world: Mat4,
    /// Object-space normals to world space.
    normal_to_world: Mat3,
    min: Vec3,
    size: Vec3,
}

impl Space {
    /// An object's space: its world matrix and its (undeformed) bounds in object space.
    pub fn new(object_to_world: Mat4, min: Vec3, max: Vec3) -> Self {
        let world_to_object = object_to_world.inverse();
        let world_to_object = if world_to_object.is_finite() { world_to_object } else { Mat4::IDENTITY };
        let normal_to_world = Mat3::from_mat4(world_to_object).transpose();
        Self { world_to_object, object_to_world, normal_to_world, min, size: max - min }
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
    let columns: Vec<Option<Vec<Vec4>>> = program.attributes().iter().map(|name| kition_scene_model::vertex_data::named(mesh, name)).collect();
    let mut out = Vec::with_capacity(if columns.is_empty() { 0 } else { triangles.len() * columns.len() });
    for (corners, _) in triangles {
        for column in &columns {
            let at = |vertex: u32| column.as_ref().and_then(|values| values.get(vertex as usize)).copied().unwrap_or(Vec4::ZERO);
            out.push(corners.map(at));
        }
    }
    out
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
