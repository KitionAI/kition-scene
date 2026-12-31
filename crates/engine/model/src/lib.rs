//! The Scene kit's document model: a Z-up scene of mesh, light, camera, and empty objects with
//! materials and modifiers, and the mesh operations Edit Mode runs.
#![forbid(unsafe_code)]

pub mod abf;
pub mod animation;
pub mod armature;
pub mod bevel;
pub mod color;
pub mod compositor_kinds;
pub mod constraint_math;
pub mod constraints;
mod copies;
pub mod corner_normals;
pub mod csg;
pub mod curve;
pub mod dissolve;
pub mod drivers;
pub mod dual_quat;
pub mod error;
pub mod expression;
pub mod exr;
pub mod fmodifier;
pub mod hdr;
pub mod heat;
pub mod ik;
pub mod knife;
pub mod lattice;
pub mod mesh;
mod minimum_stretch;
pub mod modifiers;
pub mod modifiers_reshape;
pub mod motion;
pub mod multires;
pub mod nla;
mod nla_groups;
pub mod node_reads;
pub mod node_tree;
pub mod ops;
pub mod ops_topology;
pub mod outline;
pub mod parallel;
pub mod particles;
pub mod physics;
mod physics_weights;
pub mod pixels;
pub mod placements;
pub mod primitives;
pub mod proportional;
pub mod scene;
pub mod sculpt;
pub mod seams;
pub mod sequencer;
pub mod shader_kinds;
pub mod shrinkwrap;
mod spring;
pub mod stitch;
pub mod stored_forms;
pub mod strands;
pub mod surface;
pub mod tangents;
pub mod text;
pub mod tga;
pub mod unwrap;
pub mod uv;
pub mod uv_sets;
pub mod vertex_data;
pub mod weight_paint;

pub use animation::{Animation, Channel, Interpolation, Keyframe, Property, Timeline};
pub use armature::{Armature, ArmatureDeform, Bone, BonePose, BoneShape};
pub use constraints::{Constraint, ConstraintKind, Target};
pub use curve::{BezierPoint, ControlPoint, Curve, CurvePrimitive, HandleType, Spline};
pub use error::{Result, SceneError};
pub use glam;
pub use lattice::{Lattice, LatticeInterpolation};
pub use mesh::{Bounds, Mesh, SharedMesh};
pub use modifiers::{Modifier, ModifierKind};
pub use node_tree::{GroupSocket, Link, Node, NodeGroup, SocketType};
pub use primitives::{Fill, Primitive};
pub use scene::{
    AlphaMode, AmbientOcclusion, Camera, DepthOfField, Freestyle, Id, IdAllocator, Image, ImageFormat, Light, LightKind, LineArtUsage, Material,
    MotionBlur, Object, ObjectData, RenderSettings, Scene, ShutterPosition, TextureSlot, Unseen, World,
};
pub use surface::{Surface, SurfacePrimitive};
pub use text::{Text, TextAlign};
pub use vertex_data::{ShapeKey, VertexAttribute, VertexGroup};
