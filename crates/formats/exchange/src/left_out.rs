//! What of a file has no place in a scene, said in a sentence for each kind: the rest of the file
//! comes in, and whoever imported it reads here what does not show.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use kition_scene_model::Image;
use kition_scene_model::pixels::{self, Unreadable};
use kition_scene_model::scene::MAX_IMAGE_BYTES;
use serde_json::{Value, json};

/// How many of a kind are named; the others are counted.
const NAMED: usize = 5;
/// The most characters shown of a name the file gives.
const LONGEST: usize = 60;

/// Why a picture did not come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It lies beside the file, or nowhere.
    NotInFile,
    /// Its bytes end too early or cannot be read.
    Damaged,
    /// It takes more bytes than a scene keeps a picture in ([`MAX_IMAGE_BYTES`]).
    TooLarge,
    /// It has more pixels than are drawn.
    TooManyPixels,
    /// It is a JPEG of a kind that is not read.
    OtherJpeg,
    /// It is not a PNG or a JPEG.
    NotPngOrJpeg,
    /// It is no picture a glTF file's reader takes.
    NotPngJpegOrWebp,
    /// It is a WebP picture that cannot be read.
    Webp,
}

impl Why {
    /// The reason in words, and its name in [`LeftOut::told`].
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::NotInFile => ("it is not in the file", "notInFile"),
            Self::Damaged => ("it is damaged", "damaged"),
            Self::TooLarge => ("it takes more than 64 MiB", "tooLarge"),
            Self::TooManyPixels => ("it has more pixels than Scene draws, 8192 on a side", "tooManyPixels"),
            Self::OtherJpeg => ("it is a kind of JPEG that Scene does not read", "otherJpeg"),
            Self::NotPngOrJpeg => ("it is not a PNG or JPEG picture", "notPngOrJpeg"),
            Self::NotPngJpegOrWebp => ("it is not a PNG, JPEG or WebP picture", "notPngJpegOrWebp"),
            Self::Webp => ("it is a WebP picture that is damaged, animated or more than 8192 pixels on a side", "webp"),
        }
    }
}

/// A picture that lies beside the file, or nowhere.
pub const NOT_IN_FILE: Why = Why::NotInFile;
/// A picture whose bytes end too early or cannot be read.
pub const DAMAGED: Why = Why::Damaged;

/// What faces without a material of the file's are said to have.
pub const DEFAULT_MATERIAL: &str = "the default material";

/// Why a scene does not keep a picture of `size` bytes that [`kition_scene_model::Image::new`]
/// refused.
pub fn refused(size: usize) -> Why {
    if size > MAX_IMAGE_BYTES { Why::TooLarge } else { Why::NotPngOrJpeg }
}

/// How many pixels of a file's pictures are read to see that they can be: those of sixteen of 2048 by
/// 2048. The heads of the others are read alone, so a file of many large pictures comes in as fast.
const READ_PIXELS: usize = 64 * 1024 * 1024;

/// Reads the pictures of one file.
#[derive(Debug, Clone)]
pub struct Pictures {
    /// How many more pixels are read.
    room: Cell<usize>,
}

impl Default for Pictures {
    fn default() -> Self {
        Self { room: Cell::new(READ_PIXELS) }
    }
}

impl Pictures {
    /// The picture in `bytes`, or why it does not come in.
    pub fn read(&self, name: impl Into<String>, bytes: Vec<u8>) -> Result<Image, Why> {
        let size = bytes.len();
        let image = Image::new(name, bytes).map_err(|_| refused(size))?;
        let mut room = self.room.get();
        let problem = pixels::unreadable(&image, &mut room);
        self.room.set(room);
        match problem {
            None => Ok(image),
            Some(Unreadable::Damaged) => Err(Why::Damaged),
            Some(Unreadable::TooManyPixels) => Err(Why::TooManyPixels),
            Some(Unreadable::OtherJpeg) => Err(Why::OtherJpeg),
        }
    }
}

/// What a texture of a material is for that a scene's materials have no texture for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Map {
    /// How dark its corners and folds are.
    Occlusion,
    /// How much light goes through it, from place to place.
    Transmission,
}

impl Map {
    /// Its name in words, and in [`LeftOut::told`].
    fn word(self) -> &'static str {
        match self {
            Self::Occlusion => "occlusion",
            Self::Transmission => "transmission",
        }
    }
}

/// What a reader left out of a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeftOut {
    /// Pictures that materials show, each with why it did not come in.
    pictures: BTreeSet<(String, Why)>,
    /// The materials with textures of a kind that is not read.
    maps: BTreeMap<Map, BTreeSet<String>>,
    /// Objects with points, and how many.
    points: Vec<(String, usize)>,
    /// Objects with faces of several materials: the one they all show, and the others.
    materials: Vec<(String, String, Vec<String>)>,
    /// Objects of edges alone with several materials, likewise.
    wires: Vec<(String, String, Vec<String>)>,
    /// Objects and bones whose animation has more keys than were left to read.
    animation: BTreeSet<String>,
    /// The glTF extensions a file has that are not read.
    extensions: BTreeSet<String>,
}

impl LeftOut {
    /// The picture `name` did not come in, and `why`.
    pub fn picture(&mut self, name: impl Into<String>, why: Why) {
        self.pictures.insert((name.into(), why));
    }

    /// The texture of `material` for `map` did not come in.
    pub fn map(&mut self, map: Map, material: impl Into<String>) {
        self.maps.entry(map).or_default().insert(material.into());
    }

    /// The `count` points of `object` did not come in.
    pub fn points(&mut self, object: impl Into<String>, count: usize) {
        self.points.push((object.into(), count));
    }

    /// The faces of `object` with the materials `others` show the material `shown`.
    pub fn materials(&mut self, object: impl Into<String>, shown: impl Into<String>, others: Vec<String>) {
        self.materials.push((object.into(), shown.into(), others));
    }

    /// The edges of `object`, which has no faces, with the materials `others` show the material `shown`.
    pub fn wires(&mut self, object: impl Into<String>, shown: impl Into<String>, others: Vec<String>) {
        self.wires.push((object.into(), shown.into(), others));
    }

    /// Animation of `object` did not come in: the file has more keys than a reader takes.
    pub fn animation(&mut self, object: impl Into<String>) {
        self.animation.insert(object.into());
    }

    /// What the file says with the glTF extension `name` did not come in.
    pub fn extension(&mut self, name: impl Into<String>) {
        self.extensions.insert(name.into());
    }

    /// A sentence for each kind of thing left out; `None` when nothing was.
    pub fn said(&self) -> Option<String> {
        let mut said = Vec::new();
        if !self.pictures.is_empty() {
            let named = few(self.pictures.iter().map(|(name, why)| format!("{} ({})", short(name), why.words().0)), ", ");
            said.push(format!("Pictures left out, so what they cover shows its plain colour: {named}."));
        }
        if !self.maps.is_empty() {
            let named = self.maps.iter().map(|(map, materials)| format!("{} of {}", map.word(), few(materials.iter().map(|name| short(name)), ", ")));
            said.push(format!("Textures left out, since a material here has none for them: {}.", named.collect::<Vec<_>>().join("; ")));
        }
        for (objects, part) in [(&self.materials, "faces"), (&self.wires, "edges")] {
            if objects.is_empty() {
                continue;
            }
            let named = few(
                objects.iter().map(|(object, shown, others)| {
                    format!("{} shows {}, not {}", short(object), short(shown), few(others.iter().map(|name| short(name)), ", "))
                }),
                "; ",
            );
            said.push(format!(
                "An object here has one material, so all its {part} show the same: {named}. To keep them, give the {part} of each material an object of their own in the file."
            ));
        }
        if !self.points.is_empty() {
            let named = few(self.points.iter().map(|(object, count)| format!("{count} of {}", short(object))), ", ");
            said.push(format!("Points left out, since a mesh here is faces and edges: {named}."));
        }
        if !self.animation.is_empty() {
            let named = few(self.animation.iter().map(|name| short(name)), ", ");
            said.push(format!("Animation left out, since the file has more keys than Scene reads: {named}."));
        }
        if !self.extensions.is_empty() {
            let named = few(self.extensions.iter().map(|name| short(name)), ", ");
            said.push(format!("Left out, since Scene does not read it: what the file says with {named}."));
        }
        (!said.is_empty()).then(|| said.join(" "))
    }

    /// The same for an editor that says it in the person's language: a list for each kind of thing left
    /// out, its first items as [`LeftOut::said`] names them and how many `more` there are.
    pub fn told(&self) -> Option<Value> {
        let mut told = Vec::new();
        if !self.pictures.is_empty() {
            let pictures = self.pictures.iter().map(|(name, why)| json!({ "name": short(name), "why": why.words().1 }));
            told.push(first("pictures", pictures));
        }
        for (map, materials) in &self.maps {
            let (items, more) = begins(materials.iter().map(|name| json!(short(name))));
            told.push(json!({ "kind": "maps", "map": map.word(), "items": items, "more": more }));
        }
        for (kind, objects) in [("materials", &self.materials), ("wires", &self.wires)] {
            if objects.is_empty() {
                continue;
            }
            // `null` is the default material.
            let named = |name: &str| if name == DEFAULT_MATERIAL { Value::Null } else { json!(short(name)) };
            let objects = objects.iter().map(|(object, shown, others)| {
                let (others, more) = begins(others.iter().map(|name| named(name)));
                json!({ "object": short(object), "shown": named(shown), "others": others, "more": more })
            });
            told.push(first(kind, objects));
        }
        if !self.points.is_empty() {
            told.push(first("points", self.points.iter().map(|(object, count)| json!({ "object": short(object), "count": count }))));
        }
        for (kind, names) in [("animation", &self.animation), ("extensions", &self.extensions)] {
            if !names.is_empty() {
                told.push(first(kind, names.iter().map(|name| json!(short(name)))));
            }
        }
        (!told.is_empty()).then_some(Value::Array(told))
    }
}

/// The first of `items` as [`LeftOut::told`] lists them.
fn first(kind: &str, items: impl ExactSizeIterator<Item = Value>) -> Value {
    let (items, more) = begins(items);
    json!({ "kind": kind, "items": items, "more": more })
}

/// The first of `items`, and how many more there are.
fn begins(items: impl ExactSizeIterator<Item = Value>) -> (Vec<Value>, usize) {
    let more = items.len().saturating_sub(NAMED);
    (items.take(NAMED).collect(), more)
}

/// The same as one text.
fn few(items: impl ExactSizeIterator<Item = String>, between: &str) -> String {
    let more = items.len().saturating_sub(NAMED);
    let mut named: Vec<String> = items.take(NAMED).collect();
    if more > 0 {
        named.push(format!("and {more} more"));
    }
    named.join(between)
}

fn short(name: &str) -> String {
    let mut out: String = name.chars().take(LONGEST).collect();
    if out.len() < name.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_everything_says_nothing() {
        assert_eq!(LeftOut::default().said(), None);
    }

    #[test]
    fn the_first_few_are_named_and_the_others_counted() {
        let mut left_out = LeftOut::default();
        for object in 0..8 {
            left_out.points(format!("Scan {object}"), 100 + object);
        }
        // A name in the file can be as long as the file.
        left_out.picture("x".repeat(1_000_000), DAMAGED);
        left_out.picture("Sky", refused(MAX_IMAGE_BYTES + 1));
        left_out.picture("Sky", refused(MAX_IMAGE_BYTES + 1));
        let said = left_out.said().unwrap_or_default();
        assert!(said.contains("100 of Scan 0, 101 of Scan 1") && said.contains("104 of Scan 4, and 3 more."), "{said}");
        assert!(!said.contains("Scan 5"), "{said}");
        assert_eq!(said.matches("Sky (it takes more than 64 MiB)").count(), 1, "{said}");
        assert!(said.contains(&format!("{}… (it is damaged)", "x".repeat(60))) && said.len() < 600, "{said}");
    }
    #[test]
    fn an_editor_is_told_the_same_in_parts() {
        let mut left_out = LeftOut::default();
        assert_eq!(left_out.told(), None);
        for object in 0..8 {
            left_out.points(format!("Scan {object}"), 100 + object);
        }
        left_out.picture("Sky", refused(MAX_IMAGE_BYTES + 1));
        left_out.materials("Chair", "Wood", vec!["Steel".into(), DEFAULT_MATERIAL.into()]);
        left_out.wires("Fence", "Wood", vec!["Steel".into()]);
        left_out.extension("ACME_own_format");
        left_out.animation("Arm");
        let points: Vec<Value> = (0..5).map(|object| json!({ "object": format!("Scan {object}"), "count": 100 + object })).collect();
        let chair = json!({ "object": "Chair", "shown": "Wood", "others": ["Steel", null], "more": 0 });
        assert_eq!(
            left_out.told(),
            Some(json!([
                { "kind": "pictures", "items": [{ "name": "Sky", "why": "tooLarge" }], "more": 0 },
                { "kind": "materials", "items": [chair], "more": 0 },
                { "kind": "wires", "items": [{ "object": "Fence", "shown": "Wood", "others": ["Steel"], "more": 0 }], "more": 0 },
                { "kind": "points", "items": points, "more": 3 },
                { "kind": "animation", "items": ["Arm"], "more": 0 },
                { "kind": "extensions", "items": ["ACME_own_format"], "more": 0 },
            ]))
        );
    }
}
