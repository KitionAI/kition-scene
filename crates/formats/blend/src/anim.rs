//! Object animation: the keyframes of an object's action on its location, XYZ Euler rotation,
//! scale, and viewport visibility. Actions are read in both layouts a `.blend`
//! file holds: layered actions (layers, strips, and one channel bag per slot) and the older flat
//! list of curves.

use kition_scene_exchange::ImportedChannel;
use kition_scene_model::{Interpolation, Property};

use crate::file::{Block, File, View};

/// The most curves and keys read from one action.
pub(super) const MAX_CURVES: usize = 10_000;
pub(super) const MAX_KEYS: usize = 100_000;

/// The blocks an array of pointers names (`count` of them).
fn pointed<'a>(file: &'a File, view: &View<'a>, field: &str, count: usize) -> Vec<&'a Block> {
    let Some(array) = view.target(field) else { return Vec::new() };
    file.bytes(array)
        .as_chunks::<8>()
        .0
        .iter()
        .take(count.min(MAX_CURVES))
        .filter_map(|bytes| file.block(u64::from_le_bytes(*bytes), array.index))
        .collect()
}

fn count(view: &View<'_>, field: &str) -> usize {
    usize::try_from(view.int(field).unwrap_or(0)).unwrap_or(0)
}

/// The curves of the action an object's animation data names, for the slot it uses.
fn curves<'a>(file: &'a File, animation: &View<'a>) -> Vec<View<'a>> {
    let Some(action) = animation.follow("action") else { return Vec::new() };
    action_curves(file, action, animation.int("slot_handle"))
}

pub(super) fn action_curves<'a>(file: &'a File, action: View<'a>, slot: Option<i64>) -> Vec<View<'a>> {
    let mut out = Vec::new();
    // Layered: layers → strips → the strip's keyframe data → the slot's channel bag.
    let data = pointed(file, &action, "strip_keyframe_data_array", count(&action, "strip_keyframe_data_array_num"));
    for layer in pointed(file, &action, "layer_array", count(&action, "layer_array_num")) {
        let Some(layer) = file.view_in("ActionLayer", layer, 0) else { continue };
        for strip in pointed(file, &layer, "strip_array", count(&layer, "strip_array_num")) {
            let Some(strip) = file.view_in("ActionStrip", strip, 0) else { continue };
            let Some(keyframes) = usize::try_from(strip.int("data_index").unwrap_or(-1)).ok().and_then(|index| data.get(index)) else { continue };
            let Some(keyframes) = file.view_in("ActionStripKeyframeData", keyframes, 0) else { continue };
            for bag in pointed(file, &keyframes, "channelbag_array", count(&keyframes, "channelbag_array_num")) {
                let Some(bag) = file.view_in("ActionChannelBag", bag, 0) else { continue };
                if slot.is_some() && bag.int("slot_handle") != slot {
                    continue;
                }
                for curve in pointed(file, &bag, "fcurve_array", count(&bag, "fcurve_array_num")) {
                    if let Some(curve) = file.view_in("FCurve", curve, 0) {
                        out.push(curve);
                        if out.len() == MAX_CURVES {
                            return out;
                        }
                    }
                }
            }
        }
    }
    // A layered action can also expose its first slot in the legacy list.
    if count(&action, "layer_array_num") > 0 {
        return out;
    }
    // The older flat list.
    let mut next = action.nested("curves").and_then(|list| list.target("first"));
    while let Some(block) = next {
        if out.len() >= MAX_CURVES {
            break;
        }
        let Some(curve) = file.view_in("FCurve", block, 0) else { break };
        next = curve.target("next");
        out.push(curve);
    }
    out
}

/// The keyframed channels of `object` (index `index` among the imported objects), with times in
/// seconds at `fps` frames a second. Rotations are read only for XYZ Euler objects.
pub fn read(file: &File, object: &View<'_>, index: usize, fps: f32) -> Vec<ImportedChannel> {
    let Some(animation) = object.follow("adt") else { return Vec::new() };
    let euler = object.int("rotmode").unwrap_or(1) == 1;
    let mut out = Vec::new();
    for curve in curves(file, &animation) {
        let path = path(file, &curve);
        let property = match path {
            "location" => Property::Location,
            "rotation_euler" if euler => Property::Rotation,
            "scale" => Property::Scale,
            "hide_viewport" => Property::Hidden,
            _ => continue,
        };
        let Ok(component) = u8::try_from(curve.int("array_index").unwrap_or(0)) else { continue };
        if component >= property.components() {
            continue;
        }
        let total = usize::try_from(curve.int("totvert").unwrap_or(0)).unwrap_or(0).min(MAX_KEYS);
        let Some(block) = curve.target("bezt") else { continue };
        let mut keys = Vec::with_capacity(total);
        let mut interpolation = None;
        for slot in 0..total {
            let Some(key) = file.view_in("BezTriple", block, slot) else { break };
            let vec = key.floats("vec").unwrap_or_default();
            let (Some(frame), Some(value)) = (vec.get(3).copied(), vec.get(4).copied()) else { continue };
            if !(frame.is_finite() && value.is_finite()) {
                continue;
            }
            // One interpolation a channel: the first key's.
            interpolation.get_or_insert(match key.int("ipo").unwrap_or(2) {
                0 => Interpolation::Constant,
                1 => Interpolation::Linear,
                _ => Interpolation::Bezier,
            });
            // The file keeps rotations in radians; the scene keeps degrees.
            keys.push((frame / fps, if property == Property::Rotation { value.to_degrees() } else { value }));
        }
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        if keys.is_empty() {
            continue;
        }
        let interpolation = if property == Property::Hidden { Interpolation::Constant } else { interpolation.unwrap_or_default() };
        out.push(ImportedChannel { object: index, property, index: component, path: String::new(), keys, interpolation });
    }
    out
}

pub(super) fn path<'a>(file: &'a File, curve: &View<'a>) -> &'a str {
    let Some(block) = curve.target("rna_path") else { return "" };
    let bytes = file.bytes(block);
    let end = bytes.iter().take(4096).position(|b| *b == 0).unwrap_or(bytes.len().min(4096));
    std::str::from_utf8(bytes.get(..end).unwrap_or_default()).unwrap_or_default()
}
