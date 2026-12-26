//! Rest bones, the pose saved with the object and vertex group weights.

use std::collections::{HashMap, HashSet};

use kition_scene_model::armature::{MAX_BONES, roll_towards};
use kition_scene_model::glam::{Mat3, Mat4, Vec3};
use kition_scene_model::{Armature, Bone, BonePose, Mesh, SceneError, VertexGroup};

use crate::file::{View, invalid};
use crate::{list, matrix, matrix_euler, vector};

pub fn read(object: View<'_>, data: View<'_>) -> Result<Armature, SceneError> {
    let mut rig = Armature::default();
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    if let Some(first) = data.nested("bonebase").and_then(|base| base.follow("first")) {
        pending.push(first);
    }
    // Walk children before siblings. Each parent then has a known pose when its children are read.
    let mut poses = HashMap::new();
    if let Some(pose) = object.follow("pose") {
        for channel in list(pose, "chanbase", MAX_BONES) {
            if let (Some(name), Some(transform)) = (channel.text("name"), matrix(&channel, "pose_mat"))
                && usable(transform)
            {
                poses.insert(name, transform);
            }
        }
    }
    let mut skin = HashMap::<String, Mat4>::new();
    while let Some(view) = pending.pop() {
        if view.info.name != "Bone" || !seen.insert(view.block) || seen.len() > MAX_BONES {
            return Err(invalid("an armature's bone list is invalid or too large"));
        }
        pending.extend(view.follow("next"));
        pending.extend(view.nested("childbase").and_then(|base| base.follow("first")));
        let mut bone = Bone::new(view.text("name").unwrap_or_default(), vector(&view, "arm_head", Vec3::ZERO), vector(&view, "arm_tail", Vec3::ZERO));
        let flags = view.int("flag").unwrap_or_default();
        let segments = view.int("segments").unwrap_or(1).max(1);
        if segments > i64::from(kition_scene_model::armature::MAX_SEGMENTS) {
            return Err(invalid("too many bone segments"));
        }
        bone.segments = segments as u32;
        if bone.segments > 1 {
            let ease = |key| view.f32(key).filter(|v| v.is_finite()).unwrap_or(1.).clamp(0., kition_scene_model::armature::MAX_EASE);
            bone.head_ease = ease("ease1");
            bone.tail_ease = ease("ease2");
            let control = |kind, key| {
                if view.int(kind) != Some(1) {
                    return None;
                }
                let target = view.follow(key)?;
                if target.info.name != "Bone" {
                    return None;
                }
                target.text("name").filter(|name| !name.is_empty() && name != &bone.name)
            };
            bone.head_handle = control("bbone_prev_type", "bbone_prev");
            bone.tail_handle = control("bbone_next_type", "bbone_next");
        }
        bone.deform = flags & (1 << 12) == 0;
        bone.parent = view.follow("parent").and_then(|parent| parent.text("name"));
        bone.connected = bone.parent.is_some() && flags & (1 << 4) != 0;
        if let Some(rest) = matrix(&view, "arm_mat").filter(|rest| usable(*rest)) {
            bone.roll = roll_towards(bone.tail - bone.head, rest.z_axis.truncate());
        }
        // The saved matrix includes the effects of constraints. Convert it to a local pose
        // using the parent's actual transform, so children do not inherit its motion twice.
        let parent = bone.parent.as_ref().and_then(|name| skin.get(name)).copied().unwrap_or(Mat4::IDENTITY);
        let rest = bone.rest_matrix();
        let basis = parent * rest;
        if let Some(target) = poses.get(&bone.name)
            && usable(basis)
        {
            let local = basis.inverse() * *target;
            if usable(local) {
                // A non-uniformly scaled parent can require shear even for an
                // orthogonal world pose. Factor the whole local basis as rotation
                // times upper triangular shear and signed scale (QR).
                let u = local.x_axis.truncate();
                let v = local.y_axis.truncate();
                let w = local.z_axis.truncate();
                let x = u.normalize_or_zero();
                let z = x.cross(v).normalize_or_zero();
                let y = z.cross(x);
                let scale = Vec3::new(u.length(), v.dot(y), w.dot(z));
                if scale.is_finite() && scale.abs().min_element() > 0. {
                    let location = local.w_axis.truncate();
                    bone.connected &= location.length_squared() < 1e-10;
                    bone.pose = BonePose {
                        location,
                        rotation: matrix_euler(Mat3::from_cols(x, y, z)),
                        scale,
                        shear_xy: x.dot(v) / scale.y,
                        shear_xz: x.dot(w) / scale.z,
                        shear_yz: y.dot(w) / scale.z,
                    };
                }
            }
        }
        let transform = basis * bone.pose.matrix(bone.connected) * rest.inverse();
        if !transform.is_finite() {
            return Err(invalid("a bone's pose is not finite"));
        }
        skin.insert(bone.name.clone(), transform);
        rig.bones.push(bone);
    }
    rig.validate()?;
    Ok(rig)
}

fn usable(m: Mat4) -> bool {
    let det = m.determinant();
    m.is_finite() && det.is_finite() && det.abs() > 1e-10 && m.w_axis.w == 1.0
}

// The source stores sparse weights. Limit the dense arrays used by the scene before allocating them.
pub(crate) const MAX_WEIGHTS: usize = 16_000_000;

pub fn weights(data: View<'_>, mesh: &mut Mesh) -> Result<(), SceneError> {
    let file = data.file;
    let Some(vertices) = data.target("dvert").or_else(|| {
        let layers = data.nested("vdata")?.target("layers")?;
        (0..layers.count.min(10_000)).find_map(|i| {
            let layer = file.view_in("CustomDataLayer", layers, i)?;
            layer.target("data").filter(|block| file.struct_of(block) == "MDeformVert")
        })
    }) else {
        return Ok(());
    };
    let count = mesh.positions.len();
    if count == 0 || vertices.count < count {
        return Ok(());
    }
    for group in list(data, "vertex_group_names", 10_000) {
        if mesh.groups.len() >= MAX_WEIGHTS / count {
            return Err(invalid("the mesh has too many vertex weights"));
        }
        mesh.groups.push(VertexGroup { name: group.text("name").unwrap_or_default(), weights: vec![0.0; count] });
    }
    if mesh.groups.is_empty() {
        return Ok(());
    }
    for i in 0..count {
        let Some(vertex) = file.view_in("MDeformVert", vertices, i) else { break };
        let Some(weights) = vertex.target("dw") else { continue };
        let n = usize::try_from(vertex.int("totweight").unwrap_or(0)).unwrap_or(0);
        for j in 0..n.min(weights.count).min(mesh.groups.len()) {
            let Some(item) = file.view_in("MDeformWeight", weights, j) else { break };
            if let Some(index) = item.int("def_nr").and_then(|value| usize::try_from(value).ok())
                && let Some(slot) = mesh.groups.get_mut(index).and_then(|group| group.weights.get_mut(i))
                && let Some(weight) = item.f32("weight").filter(|value| value.is_finite())
            {
                *slot = weight.clamp(0.0, 1.0);
            }
        }
    }
    Ok(())
}
