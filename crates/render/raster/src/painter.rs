//! A camera render handed to someone else to draw, such as a GPU: everything that decides a
//! sample's colour, by reference. Only pictures that a painter draws the way this crate does are
//! handed over; the others are drawn here.

use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use kition_scene_model::{AlphaMode, Bounds, Id, LightKind, Object, Scene};
use kition_scene_shader::Program;

use crate::nodes::{Cover, Graph};
use crate::shadow::{Outline, Viewer};
use crate::view::Projector;
use crate::{Canvas, LightInfo, Lights, Prepared, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS, Surface, casts_shadow, emitter};

/// Draws a picture's samples: `None` when it cannot, and the picture is drawn without it.
pub trait Painter {
    fn paint(&self, picture: &Picture) -> Option<Canvas>;
}

/// A picture to draw.
#[derive(Debug)]
pub struct Picture<'a> {
    /// Its size in samples, and how many of them a pixel has each way.
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub view: Mat4,
    pub projection: Mat4,
    pub perspective: bool,
    pub eye: Vec3,
    /// Behind everything, and the light that comes from all around.
    pub background: Vec3,
    pub works: Vec<Work<'a>>,
    pub lamps: Vec<Lamp>,
}

/// The nodes of a surface.
#[derive(Debug, Clone, Copy)]
pub struct Nodes<'a> {
    /// Tells the nodes from any others.
    pub key: u64,
    pub program: &'a Program,
    /// The program that gives how much is there, where that changes from point to point.
    pub sheet: Option<&'a Program>,
    /// How much is there on the front and on the back otherwise.
    pub sides: [f32; 2],
    /// The mesh's attributes that the program reads, each triangle's together.
    pub attributes: &'a [[Vec4; 3]],
}

/// A mesh to draw, with its surface.
#[derive(Debug, Clone, Copy)]
pub struct Work<'a> {
    pub object: Id,
    pub mesh: &'a Arc<Prepared>,
    /// The mesh's box in its own space.
    pub bounds: Bounds,
    pub world: Mat4,
    pub base: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    pub emission: Vec3,
    pub reflectance: Vec3,
    pub alpha: f32,
    pub transmission: f32,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    /// One of its sides is not there at all, and the other hides what is behind it.
    pub one_sided: bool,
    /// It keeps light from what is behind it.
    pub casts: bool,
    /// What gives the values above point by point.
    pub nodes: Option<Nodes<'a>>,
}

impl Work<'_> {
    /// Whether what is behind the surface may show through it.
    pub fn see_through(&self) -> bool {
        self.alpha_mode == AlphaMode::Blend || self.transmission > 0.0
    }
}

/// A sun.
#[derive(Debug)]
pub struct Lamp {
    pub direction: Vec3,
    pub power: Vec3,
    /// The depth pictures to draw for it. Without any, nothing keeps its light away.
    pub shadow: Outline,
}

/// The picture, when a painter would draw it the way this crate does. With a `viewer`, lights cast
/// shadows.
pub(crate) fn picture<'a>(
    scene: &Scene,
    meshes: &'a [(&Object, Arc<Prepared>, Mat4)],
    surfaces: &'a [Surface],
    lights: &Lights,
    projector: &Projector,
    samples: u32,
    viewer: Option<&Viewer>,
) -> Option<Picture<'a>> {
    if lights.environment.is_some() || lights.lights.is_empty() || scene.render.landscape {
        return None;
    }
    let shown = || lights.lights.iter().filter(|light| light.power != Vec3::ZERO);
    if shown().any(|light| light.kind != LightKind::Sun || !matches!(light.emitter, emitter::Emitter::Centre)) {
        return None;
    }
    let casting = |object: &Object, mesh: &Prepared| viewer.is_some() && casts_shadow(scene, object.id, mesh);
    let casters: Vec<_> =
        meshes.iter().filter(|(object, mesh, _)| casting(object, mesh)).map(|(_, mesh, world)| (Arc::clone(mesh), *world)).collect();
    let shadow = |light: &LightInfo| match viewer.filter(|_| light.casts) {
        Some(viewer) => Outline::of_sun(light.direction, light.radius, &casters, viewer, RENDER_SHADOW_SIZE, RENDER_SHADOW_TAPS),
        None => Outline::default(),
    };
    let lamps = shown().map(|light| Lamp { direction: light.direction, power: light.power, shadow: shadow(light) }).collect();
    let works = meshes.iter().zip(surfaces).map(|((object, mesh, world), surface)| {
        let brushed = crate::brushing(scene, object.material, *world).is_some();
        let plain = !(brushed || mesh.mesh.hair_ribbons || surface.textured() || surface.sheen.is_some());
        let nodes = surface.graph.as_ref().map(nodes);
        plain.then_some(Work {
            object: object.id,
            mesh,
            bounds: mesh.bounds,
            world: *world,
            base: surface.base,
            metallic: surface.metallic,
            roughness: surface.roughness,
            emission: surface.emission,
            reflectance: surface.reflectance,
            alpha: surface.alpha,
            transmission: surface.transmission,
            alpha_mode: surface.alpha_mode,
            alpha_cutoff: surface.alpha_cutoff,
            one_sided: surface.one_sided,
            casts: casting(object, mesh),
            nodes,
        })
    });
    let works = works.collect::<Option<Vec<_>>>()?;
    Some(Picture {
        width: projector.width,
        height: projector.height,
        samples,
        view: projector.view,
        projection: projector.projection,
        perspective: projector.perspective,
        eye: projector.eye(),
        background: scene.world.color * scene.world.strength,
        works,
        lamps,
    })
}

fn nodes(graph: &Graph) -> Nodes<'_> {
    let look = &graph.look;
    let (sheet, sides) = match &look.cover {
        Cover::Whole => (None, [1.0; 2]),
        Cover::Sides(sides) => (None, *sides),
        Cover::Nodes(sheet) => (Some(sheet), [1.0; 2]),
    };
    Nodes { key: look.key, program: &look.program, sheet, sides, attributes: graph.attributes() }
}
