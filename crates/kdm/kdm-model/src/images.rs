//! Images named by the stored scene. Every stored place that names an image names it by its asset
//! reference (`kition-asset:<sha256>`), the same reference the `Image` record's `asset`, the
//! commands and inspect use: a material's image slots, the world's image, the displace modifier's
//! image, and an Image or Image Texture node's `Image` value. The engine names an image by the
//! hash alone; the conversion happens here, when the scene is written and read, and nowhere else.
//! Reading accepts only the reference.

use kition_kit::kdm::asset::{asset_hash_of, asset_ref};
use serde_json::Value;

/// A material's image slots (members of its `data`).
pub const MATERIAL_SLOTS: [&str; 4] = ["baseColorTexture", "metallicRoughnessTexture", "specularTexture", "normalTexture"];

/// The node value that names an image, and the node kinds that have it.
pub const NODE_VALUE: &str = "Image";

/// Whether a node of `kind` names an image in its [`NODE_VALUE`].
pub fn is_image_node(kind: &str) -> bool {
    matches!(kind, "image" | "imageTexture")
}

/// The stored form of an image the engine names by `hash`.
fn stored(value: &mut Value) {
    if let Value::String(hash) = value {
        *value = Value::String(asset_ref(hash));
    }
}

/// The engine's form (the hash) of a stored image reference; `what` names the place for the error.
fn engine(value: &mut Value, what: &str) -> Result<(), String> {
    match value {
        Value::Null => Ok(()),
        Value::String(reference) => match asset_hash_of(reference) {
            Some(hash) => {
                *value = Value::String(hash.to_owned());
                Ok(())
            }
            None => Err(format!("damaged: {what} names the image {reference:?}, not an asset reference (`kition-asset:<sha256>`)")),
        },
        other => Err(format!("damaged: {what} names the image {other}, not an asset reference (`kition-asset:<sha256>`)")),
    }
}

/// `members` of an object value, each converted with `convert`.
fn each_member(value: &mut Value, members: &[&str], mut convert: impl FnMut(&mut Value, &str) -> Result<(), String>) -> Result<(), String> {
    if let Some(map) = value.as_object_mut() {
        for member in members {
            if let Some(found) = map.get_mut(*member) {
                convert(found, member)?;
            }
        }
    }
    Ok(())
}

/// A material's `data` as stored: its image slots as references.
pub fn stored_material(data: &mut Value) {
    let _ = each_member(data, &MATERIAL_SLOTS, |value, _| {
        stored(value);
        Ok(())
    });
}

/// A stored material's `data` in the engine's form (`name` names the material).
pub fn engine_material(data: &mut Value, name: &str) -> Result<(), String> {
    each_member(data, &MATERIAL_SLOTS, |value, slot| engine(value, &format!("material {name}'s {slot}")))
}

/// The world as stored: its image as a reference.
pub fn stored_world(world: &mut Value) {
    let _ = each_member(world, &["image"], |value, _| {
        stored(value);
        Ok(())
    });
}

/// The stored world in the engine's form.
pub fn engine_world(world: &mut Value) -> Result<(), String> {
    each_member(world, &["image"], |value, _| engine(value, "the world's image"))
}

fn is_displace(modifier: &Value) -> bool {
    modifier.get("kind").and_then(Value::as_str) == Some("displace")
}

/// A modifier as stored: a displace modifier's image as a reference.
pub fn stored_modifier(modifier: &mut Value) {
    if is_displace(modifier) {
        let _ = each_member(modifier, &["image"], |value, _| {
            stored(value);
            Ok(())
        });
    }
}

/// Stored modifiers in the engine's form (`owner` names the object that holds them).
pub fn engine_modifiers(modifiers: &mut [Value], owner: &str) -> Result<(), String> {
    for modifier in modifiers.iter_mut().filter(|modifier| is_displace(modifier)) {
        let name = modifier.get("name").and_then(Value::as_str).unwrap_or("displace").to_owned();
        each_member(modifier, &["image"], |value, _| engine(value, &format!("{owner}'s modifier {name}")))?;
    }
    Ok(())
}

/// A node's value `name` as stored (a node of `kind`): an image node's image as a reference.
pub fn stored_node_value(kind: &str, name: &str, mut value: Value) -> Value {
    if is_image_node(kind) && name == NODE_VALUE {
        stored(&mut value);
    }
    value
}

/// A stored node value in the engine's form (`node` names the node for the error).
pub fn engine_node_value(kind: &str, name: &str, mut value: Value, node: &str) -> Result<Value, String> {
    if is_image_node(kind) && name == NODE_VALUE {
        engine(&mut value, &format!("node {node}'s {NODE_VALUE}"))?;
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_material_slot_is_stored_as_a_reference_and_read_back_as_the_hash() {
        let mut data = json!({ "baseColorTexture": HASH, "roughness": 0.5 });
        stored_material(&mut data);
        assert_eq!(data["baseColorTexture"], json!(format!("kition-asset:{HASH}")));
        engine_material(&mut data, "Bricks").unwrap();
        assert_eq!(data, json!({ "baseColorTexture": HASH, "roughness": 0.5 }));
    }

    #[test]
    fn a_bare_hash_is_not_read() {
        let mut world = json!({ "image": HASH });
        assert!(engine_world(&mut world).unwrap_err().contains("kition-asset:<sha256>"));
        let mut modifiers = vec![json!({ "name": "Displace", "kind": "displace", "image": HASH })];
        assert!(engine_modifiers(&mut modifiers, "Plane").is_err());
        assert!(engine_node_value("imageTexture", NODE_VALUE, json!(HASH), "1").is_err());
    }

    #[test]
    fn only_image_nodes_and_displace_modifiers_convert() {
        assert_eq!(stored_node_value("math", NODE_VALUE, json!(HASH)), json!(HASH));
        let mut modifier = json!({ "kind": "boolean", "image": HASH });
        stored_modifier(&mut modifier);
        assert_eq!(modifier["image"], json!(HASH));
    }
}
