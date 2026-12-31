//! The scene a KDM state holds (`docs/architecture.md` section 7.1), as stored: animated properties at
//! their stored values and the timeline at frame 1 (the current frame is each person's own).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kition_kit::kdm::asset::{AssetRef, asset_hash_of};
use kition_kit::kdm::{KdmState, ObjectId};
use kition_kit::session::BlobSource;
use kition_scene_model::animation::{Animation, Channel, Timeline};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::particles::ParticleSystem;
use kition_scene_model::{Id, Image, ImageFormat, Material, Modifier, Object, ObjectData, RenderSettings, Scene, SharedMesh, World};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::mesh_blob::MeshCache;
use crate::root_id;
use crate::{geometry, hair_blob, held};

fn field(kdm_state: &KdmState, id: &ObjectId, name: &str) -> Value {
    kdm_state.get(id, name).unwrap_or(Value::Null)
}

fn parse<T: DeserializeOwned>(value: Value, what: &str) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| format!("damaged: {what}: {error}"))
}

fn parse_or<T: DeserializeOwned + Default>(value: Value, what: &str) -> Result<T, String> {
    if value.is_null() { Ok(T::default()) } else { parse(value, what) }
}

/// The items of `owner`'s held list `field`, as JSON.
fn list(kdm_state: &KdmState, owner: &ObjectId, field: &str, shape: &held::Shape, name: &str) -> Result<Vec<Value>, String> {
    held::read(kdm_state, owner, field, shape).map_err(|error| format!("damaged: {name}'s {field}: {error}"))
}

/// The keyframe channels `owner` (whose engine id is `target`) holds.
fn channels_of(kdm_state: &KdmState, owner: &ObjectId, target: Id, name: &str) -> Result<Vec<Channel>, String> {
    let mut items = list(kdm_state, owner, "animation", &held::CHANNEL, name)?;
    for item in &mut items {
        if let Some(members) = item.as_object_mut() {
            members.insert("target".into(), Value::from(target));
        }
    }
    parse(Value::Array(items), &format!("{name}'s animation"))
}

fn key(value: &Value) -> Option<Id> {
    value.as_u64().and_then(|key| u32::try_from(key).ok())
}

/// The SHA-256 an image's record names (its `asset`, `kition-asset:<sha256>`).
pub fn image_hash(kdm_state: &KdmState, id: &ObjectId) -> Option<String> {
    field(kdm_state, id, "asset").as_str().and_then(asset_hash_of).map(str::to_owned)
}

/// Every attachment the KDM state names, each once, as its asset reference (`KitModel` M30) with a
/// name to keep it under: for each mesh and groomed hair ([`geometry`]) its bytes, or its parts
/// list and (once `blobs` holds the list) the parts it names; then the images. The KDM state never
/// holds their bytes.
pub fn assets(kdm_state: &KdmState, blobs: &dyn BlobSource) -> Vec<AssetRef> {
    let root = root_id();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in kdm_state.list(&root, "objects").unwrap_or_default() {
        let object = field(kdm_state, &id, "name").as_str().unwrap_or("Object").to_owned();
        for name in ["mesh", "hair"] {
            let value = field(kdm_state, &id, name);
            let label = format!("{object} {name}");
            let Ok(reference) = serde_json::from_value::<AssetRef>(value.clone()) else { continue };
            let Some(hash) = reference.hash().map(str::to_owned) else { continue };
            if seen.insert(hash) {
                out.push(reference.with_name(&label));
            }
            let Some(manifest) = geometry::manifest(&value, blobs) else { continue };
            for part in manifest.parts {
                if seen.insert(part.clone()) {
                    out.push(AssetRef::new(&part, &manifest.mime).with_name(&label));
                }
            }
        }
    }
    for id in kdm_state.list(&root, "images").unwrap_or_default() {
        let Some(hash) = image_hash(kdm_state, &id) else { continue };
        if seen.insert(hash.clone()) {
            let mime = field(kdm_state, &id, "mime").as_str().unwrap_or_default().to_owned();
            let mut reference = AssetRef::new(&hash, &mime).with_name(field(kdm_state, &id, "name").as_str().unwrap_or("Image"));
            reference.size = field(kdm_state, &id, "size").as_u64();
            out.push(reference);
        }
    }
    out
}

/// Every attachment the KDM state names, by the SHA-256 of its bytes ([`assets`]).
pub fn asset_hashes(kdm_state: &KdmState, blobs: &dyn BlobSource) -> BTreeSet<String> {
    assets(kdm_state, blobs).iter().filter_map(AssetRef::hash).map(str::to_owned).collect()
}

/// Each object's KDM id by its key (presence shares selections as KDM ids).
pub fn object_ids(kdm_state: &KdmState) -> std::collections::BTreeMap<Id, ObjectId> {
    let root = root_id();
    kdm_state
        .list(&root, "objects")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| key(&field(kdm_state, &id, "key")).map(|object| (object, id)))
        .collect()
}

/// What a scene names and the session has no bytes for (the host's asset store has not handed them
/// over, or does not have them): each reads as empty, and nothing may take that for its content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Absent {
    /// The mesh objects whose mesh reads as empty.
    pub meshes: BTreeSet<Id>,
    /// The mesh objects whose groomed hair reads as generated.
    pub hair: BTreeSet<Id>,
    /// The images without bytes, by the hash of their bytes.
    pub images: BTreeSet<String>,
}

impl Absent {
    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty() && self.hair.is_empty() && self.images.is_empty()
    }

    /// Whether the mesh or the hair of `object` is absent.
    pub fn object(&self, object: Id) -> bool {
        self.meshes.contains(&object) || self.hair.contains(&object)
    }

    /// Forgets what `scene` no longer names.
    pub fn retain(&mut self, scene: &Scene) {
        if self.is_empty() {
            return;
        }
        self.meshes.retain(|id| scene.object(*id).is_ok());
        self.hair.retain(|id| scene.object(*id).is_ok());
        self.images.retain(|hash| scene.images.iter().any(|image| image.hash == *hash));
    }
}

/// Whether the geometry the register `value` names lacks bytes (its parts list, or a part).
fn lacks_bytes(value: &Value, blobs: &dyn BlobSource) -> bool {
    match geometry::named(value, blobs) {
        geometry::Named::None => false,
        geometry::Named::List(_) => true,
        geometry::Named::Parts(manifest) => !manifest.missing(blobs).is_empty(),
    }
}

/// The meshes of the mesh objects among `ids`, by object, and the keys their geometries have. A
/// mesh whose bytes have not all arrived is left out. The meshes a scene opens with are decoded
/// side by side.
fn read_meshes(
    kdm_state: &KdmState,
    ids: &[ObjectId],
    blobs: &dyn BlobSource,
    meshes: &mut MeshCache,
) -> Result<(HashMap<ObjectId, SharedMesh>, BTreeSet<String>), String> {
    let wanted: Vec<(&ObjectId, geometry::Manifest)> = ids
        .iter()
        .filter(|id| field(kdm_state, id, "kind").as_str() == Some("mesh"))
        .filter_map(|id| Some((id, geometry::manifest(&field(kdm_state, id, "mesh"), blobs)?)))
        .collect();
    meshes.decode_ahead(wanted.iter().map(|(_, manifest)| manifest), blobs);
    let mut decoded = Vec::with_capacity(wanted.len());
    for (id, manifest) in &wanted {
        if let Some(mesh) = meshes.get(&manifest.key, || manifest.assemble(blobs)) {
            decoded.push(((*id).clone(), mesh.map_err(|error| error.to_string())?));
        }
    }
    Ok((decoded.into_iter().collect(), wanted.into_iter().map(|(_, manifest)| manifest.key).collect()))
}

/// The scene the KDM state holds ([`read`]).
pub fn read_scene(kdm_state: &KdmState, blobs: &dyn BlobSource, meshes: &mut MeshCache) -> Result<Scene, String> {
    read(kdm_state, blobs, meshes).map(|(scene, _)| scene)
}

/// The scene the KDM state holds, and what of it has no bytes here. A mesh or image whose bytes (a
/// part of them) have not arrived yet reads as empty; it fills in when they come (the document reads
/// the KDM state again then).
pub fn read(kdm_state: &KdmState, blobs: &dyn BlobSource, meshes: &mut MeshCache) -> Result<(Scene, Absent), String> {
    let root = root_id();
    if !kdm_state.exists(&root) {
        return Err("damaged: the KDM state has no scene".into());
    }
    let mut scene = Scene::empty();
    let mut absent = Absent::default();
    let mut world = field(kdm_state, &root, "world");
    crate::images::engine_world(&mut world)?;
    scene.world = parse_or::<World>(world, "the world")?;
    scene.render = parse_or::<RenderSettings>(field(kdm_state, &root, "render"), "the render settings")?;
    scene.camera = key(&field(kdm_state, &root, "camera"));
    scene.physics = parse_or::<kition_scene_model::physics::PhysicsWorld>(field(kdm_state, &root, "physics"), "the physics world")?;
    // The current frame is each person's own: the KDM state keeps the range and the rate.
    let timeline = match field(kdm_state, &root, "timeline") {
        Value::Object(mut fields) => {
            fields.insert("frame".into(), Value::from(Timeline::default().frame));
            parse::<Timeline>(Value::Object(fields), "the timeline")?
        }
        _ => Timeline::default(),
    };
    let mut channels: Vec<Channel> = Vec::new();
    let ids = kdm_state.list(&root, "objects").map_err(|error| error.to_string())?;
    let (mut own, named) = read_meshes(kdm_state, &ids, blobs, meshes)?;

    for id in ids {
        let Some(object_key) = key(&field(kdm_state, &id, "key")) else { continue };
        let name = field(kdm_state, &id, "name").as_str().unwrap_or("Object").to_owned();
        let data = match field(kdm_state, &id, "kind").as_str() {
            Some("mesh") => {
                let mesh = own.remove(&id);
                if mesh.is_none() && lacks_bytes(&field(kdm_state, &id, "mesh"), blobs) {
                    absent.meshes.insert(object_key);
                }
                ObjectData::Mesh(mesh.unwrap_or_default())
            }
            kind => {
                let mut data = field(kdm_state, &id, "data");
                if let Some(members) = data.as_object_mut() {
                    match kind {
                        Some("armature") => {
                            members.insert("bones".into(), Value::Array(list(kdm_state, &id, "bones", &held::BONE, &name)?));
                        }
                        Some("text") => {
                            members.insert("text".into(), Value::String(kdm_state.text(&id, "text").unwrap_or_default()));
                        }
                        _ => {}
                    }
                }
                parse::<ObjectData>(data, &format!("{name}'s data"))?
            }
        };
        let mut object = Object::new(object_key, name.clone(), data);
        object.location = parse_or::<Vec3>(field(kdm_state, &id, "location"), "a location")?;
        object.rotation = parse_or::<Vec3>(field(kdm_state, &id, "rotation"), "a rotation")?;
        object.scale = match field(kdm_state, &id, "scale") {
            Value::Null => Vec3::ONE,
            value => parse::<Vec3>(value, "a scale")?,
        };
        object.parent = key(&field(kdm_state, &id, "parent"));
        object.parent_inverse = match field(kdm_state, &id, "parentInverse") {
            Value::Null => Mat4::IDENTITY,
            value => {
                kition_scene_model::stored_forms::matrix::deserialize(value).map_err(|error| format!("damaged: {name}'s parent inverse: {error}"))?
            }
        };
        object.hidden = field(kdm_state, &id, "hidden").as_bool().unwrap_or(false);
        object.casts_shadow = field(kdm_state, &id, "castsShadow").as_bool().unwrap_or(true);
        object.unseen = parse_or(field(kdm_state, &id, "unseenBy"), "what does not see an object")?;
        object.line_art = match field(kdm_state, &id, "lineArt") {
            Value::Null => kition_scene_model::LineArtUsage::Include,
            Value::String(usage) => {
                kition_scene_model::LineArtUsage::from_name(&usage).ok_or_else(|| format!("damaged: {name}'s line art usage {usage:?} is unknown"))?
            }
            _ => return Err(format!("damaged: {name}'s line art usage is not a name")),
        };
        object.color = match field(kdm_state, &id, "color") {
            Value::Null => [1.0; 4],
            value => kition_scene_model::stored_forms::rgba::deserialize(value).map_err(|error| format!("damaged: {name}'s own colour: {error}"))?,
        };
        object.material = key(&field(kdm_state, &id, "material"));
        let mut modifiers = list(kdm_state, &id, "modifiers", &held::MODIFIER, &name)?;
        crate::images::engine_modifiers(&mut modifiers, &name)?;
        object.modifiers = parse::<Vec<Modifier>>(Value::Array(modifiers), &format!("{name}'s modifiers"))?;
        object.constraints = parse::<Vec<kition_scene_model::Constraint>>(
            Value::Array(list(kdm_state, &id, "constraints", &held::CONSTRAINT, &name)?),
            &format!("{name}'s constraints"),
        )?;
        object.physics = match field(kdm_state, &id, "physics") {
            Value::Null => None,
            value => Some(parse::<kition_scene_model::physics::ObjectPhysics>(crate::write::engine_physics(value), &format!("{name}'s physics"))?),
        };
        if matches!(object.data, ObjectData::Mesh(_)) {
            object.particles = parse::<Vec<ParticleSystem>>(
                Value::Array(list(kdm_state, &id, "particles", &held::PARTICLE_SYSTEM, &name)?),
                &format!("{name}'s particle systems"),
            )?;
            // Groomed hair whose bytes have not arrived yet shows as generated until they do.
            let hair = field(kdm_state, &id, "hair");
            if let Some(bytes) = geometry::manifest(&hair, blobs).and_then(|manifest| manifest.assemble(blobs)) {
                hair_blob::apply(&mut object, &bytes).map_err(|error| format!("damaged: {name}'s hair: {error}"))?;
            } else if lacks_bytes(&hair, blobs) {
                absent.hair.insert(object_key);
            }
        }
        channels.extend(channels_of(kdm_state, &id, object_key, &name)?);
        let mut nla = serde_json::Map::new();
        nla.insert("tracks".into(), Value::Array(list(kdm_state, &id, "nla", &held::NLA_TRACK, &name)?));
        let action = field(kdm_state, &id, "nlaAction");
        if !action.is_null() {
            nla.insert("action".into(), action);
        }
        let nla = Value::Object(nla);
        kition_scene_model::nla::Nla::check_json_structure(&nla).map_err(|reason| format!("damaged: {name}'s NLA: {reason}"))?;
        object.nla = parse::<kition_scene_model::nla::Nla>(nla, &format!("{name}'s NLA"))?;
        object.nla.tweak = match field(kdm_state, &id, "tweak") {
            Value::Null => None,
            value => Some(parse::<kition_scene_model::nla::Tweak>(value, &format!("{name}'s tweak mode"))?),
        };
        scene.objects.push(object);
    }

    for id in kdm_state.list(&root, "materials").map_err(|error| error.to_string())? {
        let Some(material_key) = key(&field(kdm_state, &id, "key")) else { continue };
        let name = field(kdm_state, &id, "name").as_str().unwrap_or("Material").to_owned();
        let mut material: Material = match field(kdm_state, &id, "data") {
            Value::Object(mut fields) => {
                fields.insert("id".into(), Value::from(material_key));
                fields.insert("name".into(), Value::String(name.clone()));
                let mut data = Value::Object(fields);
                crate::images::engine_material(&mut data, &name)?;
                parse(data, &format!("material {name}"))?
            }
            _ => Material::new(material_key, name.clone()),
        };
        material.id = material_key;
        channels.extend(channels_of(kdm_state, &id, material_key, &name)?);
        scene.materials.push(material);
    }

    for id in kdm_state.list(&root, "images").map_err(|error| error.to_string())? {
        let Some(hash) = image_hash(kdm_state, &id) else { continue };
        let name = field(kdm_state, &id, "name").as_str().unwrap_or("Image").to_owned();
        let format: ImageFormat = parse(field(kdm_state, &id, "format"), &format!("image {name}'s format"))?;
        // The bytes are the session's (the host's asset store hands them over); until they come the
        // image is kept, empty.
        let held = blobs.get(&hash);
        if held.is_none() {
            absent.images.insert(hash.clone());
        }
        let bytes = held.map(|bytes| Arc::new(bytes.to_vec())).unwrap_or_default();
        scene.images.push(Image { hash, name, format, bytes });
    }
    meshes.retain(&named);
    // Colliders and instanced objects a peer deleted at the same time let go (repair writes it).
    let ids: Vec<Id> = scene.objects.iter().map(|object| object.id).collect();
    for object in &mut scene.objects {
        let own = object.id;
        for system in &mut object.particles {
            system.colliders.retain(|collider| *collider != own && ids.contains(collider));
            system.material = system.material.filter(|id| scene.materials.iter().any(|material| material.id == *id));
            system.instance_object = system.instance_object.filter(|source| *source != own && ids.contains(source));
        }
    }
    // Rigid body constraints naming an object a peer deleted (or their own) let go of it too.
    for object in &mut scene.objects {
        let own = object.id;
        let Some(constraint) = object.physics.as_mut().and_then(|physics| physics.rigid_constraint.as_mut()) else { continue };
        for slot in [&mut constraint.object1, &mut constraint.object2] {
            *slot = slot.filter(|id| *id != own && ids.contains(id));
        }
    }
    scene.node_groups = crate::nodes::read_groups(kdm_state)?;

    let actions = parse::<Vec<kition_scene_model::animation::Action>>(
        Value::Array(list(kdm_state, &root, "actions", &held::ACTION, "the scene")?),
        "the actions",
    )?;
    let keying_sets = kition_scene_model::animation::KeyingSets {
        sets: parse(Value::Array(list(kdm_state, &root, "keyingSets", &held::KEYING_SET, "the scene")?), "the keying sets")?,
        active: match field(kdm_state, &root, "activeKeyingSet") {
            Value::Null => None,
            value => Some(parse(value, "the active keying set")?),
        },
    };
    scene.animation = Animation { timeline, channels, actions, keying_sets };
    let highest = scene
        .objects
        .iter()
        .map(|object| object.id)
        .chain(scene.materials.iter().map(|material| material.id))
        .chain(crate::nodes::ids(&scene))
        // Modifiers' keys are in the same id space.
        .chain(scene.objects.iter().flat_map(|object| object.modifiers.iter().filter_map(|modifier| modifier.key)))
        .max()
        .unwrap_or(0);
    scene.next_id = highest.saturating_add(1).max(1);
    Ok((scene, absent))
}
