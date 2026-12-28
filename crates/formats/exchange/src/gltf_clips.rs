//! glTF animations by name: the keys that play, and the clips stashed on the objects' NLA.
//!
//! A clip is a muted NLA track holding action strips (how an imported file's animations are
//! kept); the tracks of one name on the exported objects make one clip, named after them. Each
//! clip goes out as its own animation from a copy of the scene in which only the clip plays: on
//! every object that stashes it, the track's one plain strip becomes the object's own keys (its
//! action's keys, as sparse as they are), or any other track plays alone and is baked; nothing
//! else is keyed. The scene's own animation (the keys that play, its NLA and F-curve modifiers
//! baked) goes out as `Animation`, without the own keys of objects that are exactly a clip they
//! stash (that clip carries them).

use kition_scene_model::animation::{Action, ActionChannel};
use kition_scene_model::nla::{BlendType, Nla, NlaTrack, StripKind};
use kition_scene_model::{Channel, Id, Scene, SceneError};

/// One clip: its name, and the scene in which only it plays (its layers baked).
pub(super) struct Clip {
    pub name: String,
    pub scene: Scene,
}

/// Whether a track is a stashed clip: muted, holding action strips.
fn stashed(track: &NlaTrack) -> bool {
    track.muted && !track.strips.is_empty() && track.strips.iter().any(|strip| strip.kind != StripKind::Transition)
}

/// The action a track plays as it is (one strip of all its keys, at their own frames, at full
/// influence, replacing), if it is that plain.
fn plain<'a>(scene: &'a Scene, track: &NlaTrack) -> Option<&'a Action> {
    let [strip] = track.strips.as_slice() else { return None };
    let action = scene.animation.action(&strip.action)?;
    let (first, last) = action.range()?;
    let whole = strip.kind == StripKind::Action
        && !strip.muted
        && !strip.reversed
        && strip.scale == 1.0
        && strip.repeat == 1.0
        && strip.blend_in == 0.0
        && strip.blend_out == 0.0
        && strip.blend == BlendType::Replace
        && strip.influence.is_none_or(|influence| influence == 1.0)
        && strip.start == strip.action_start
        && strip.action_start == first
        && strip.action_end == last;
    whole.then_some(action)
}

/// An object's own keys as the NLA (and shape keys) play them: keyed, not driven, not a
/// material's.
fn own(channel: &Channel, id: Id) -> bool {
    channel.target == id && channel.driver.is_none() && !channel.property.on_material()
}

/// Whether `id` plays only its own keys (its NLA does nothing) and they are exactly the keys of
/// a clip it stashes.
fn covered(scene: &Scene, id: Id) -> bool {
    let Ok(object) = scene.object(id) else { return false };
    let nla = &object.nla;
    if nla.tweak.is_some() || nla.solo().is_some() || nla.tracks.iter().any(|track| !track.muted) || nla.action != Default::default() {
        return false;
    }
    let key = |channel: &ActionChannel| (channel.property, channel.index, channel.path.clone());
    let mut mine: Vec<ActionChannel> = scene
        .animation
        .channels
        .iter()
        .filter(|channel| own(channel, id) && !channel.keys.is_empty())
        .map(|channel| ActionChannel {
            property: channel.property,
            index: channel.index,
            path: channel.path.clone(),
            keys: channel.keys.clone(),
            modifiers: channel.modifiers.clone(),
        })
        .collect();
    if mine.is_empty() {
        return false;
    }
    mine.sort_by_key(key);
    nla.tracks.iter().filter(|track| stashed(track)).filter_map(|track| plain(scene, track)).any(|action| {
        let mut theirs: Vec<ActionChannel> = action.channels.iter().filter(|channel| !channel.keys.is_empty()).cloned().collect();
        theirs.sort_by_key(key);
        theirs == mine
    })
}

/// The scene whose animation goes out as `Animation`: the own keys of objects a clip covers
/// left out, and muted tracks (which play nothing) dropped where that changes nothing.
pub(super) fn active(scene: &Scene, ids: &[Id]) -> Scene {
    let mut out = scene.clone();
    for id in ids {
        if covered(scene, *id) {
            out.animation.channels.retain(|channel| !own(channel, *id));
        }
    }
    for object in &mut out.objects {
        let nla = &mut object.nla;
        if nla.tweak.is_none() && nla.solo().is_none() {
            nla.tracks.retain(|track| !track.muted);
        }
    }
    out
}

/// The clips stashed on the exported objects, in the order of the scene's actions they play
/// (an imported file's clips in the file's order).
pub(super) fn clips(scene: &Scene, ids: &[Id]) -> Result<Vec<Clip>, SceneError> {
    // (the first action a clip plays, its name)
    let mut found: Vec<(usize, String)> = Vec::new();
    for id in ids {
        for track in scene.object(*id)?.nla.tracks.iter().filter(|track| stashed(track)) {
            let first = track
                .strips
                .iter()
                .filter_map(|strip| scene.animation.actions.iter().position(|action| action.name == strip.action))
                .min()
                .unwrap_or(usize::MAX);
            match found.iter_mut().find(|(_, name)| *name == track.name) {
                Some(entry) => entry.0 = entry.0.min(first),
                None => found.push((first, track.name.clone())),
            }
        }
    }
    found.sort_by_key(|(first, _)| *first);
    let names: Vec<String> = found.into_iter().map(|(_, name)| name).collect();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        if let Some(scene) = clip_scene(scene, ids, &name)? {
            out.push(Clip { name, scene });
        }
    }
    Ok(out)
}

/// The scene in which only the clip `name` plays, over the clip's frames (its layers baked).
fn clip_scene(scene: &Scene, ids: &[Id], name: &str) -> Result<Option<Scene>, SceneError> {
    let mut out = scene.clone();
    // Nothing is keyed but the clip (drivers stay).
    out.animation.channels.retain(|channel| channel.driver.is_some());
    for object in &mut out.objects {
        object.nla = Nla::default();
    }
    let mut range: Option<(f32, f32)> = None;
    for id in ids {
        let Some(track) = scene.object(*id)?.nla.tracks.iter().find(|track| track.name == name && stashed(track)) else { continue };
        let (Some(first), Some(last)) = (track.strips.first(), track.strips.last()) else { continue };
        let span = (first.start, last.end());
        range = Some(range.map_or(span, |(a, b)| (a.min(span.0), b.max(span.1))));
        match plain(scene, track) {
            Some(action) => {
                for channel in &action.channels {
                    if channel.keys.is_empty() || out.driver_of(*id, channel.property, channel.index, &channel.path).is_some() {
                        continue;
                    }
                    out.animation.channels.push(Channel {
                        target: *id,
                        property: channel.property,
                        index: channel.index,
                        path: channel.path.clone(),
                        keys: channel.keys.clone(),
                        driver: None,
                        modifiers: channel.modifiers.clone(),
                    });
                }
            }
            None => {
                out.object_mut(*id)?.nla = Nla { tracks: vec![NlaTrack { muted: false, solo: false, ..track.clone() }], ..Nla::default() };
            }
        }
    }
    let Some((first, last)) = range.filter(|(first, last)| first.is_finite() && last.is_finite()) else { return Ok(None) };
    // Layers and modifiers bake over the clip's frames only.
    let limit = kition_scene_model::animation::MAX_FRAME;
    let timeline = &mut out.animation.timeline;
    timeline.start = (first.floor() as i32).clamp(-limit, limit);
    timeline.end = (last.ceil() as i32).clamp(timeline.start, limit);
    Ok(Some(match out.baked_animation_of(ids)? {
        Some(baked) => baked,
        None => out,
    }))
}
