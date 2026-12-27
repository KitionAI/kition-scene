//! What of a file has no place in a scene, said in a sentence for each kind: the rest of the file
//! comes in, and whoever imported it reads here what does not show.

use std::collections::BTreeSet;

use kition_scene_model::scene::MAX_IMAGE_BYTES;

/// How many of a kind are named; the others are counted.
const NAMED: usize = 5;
/// The most characters shown of a name the file gives.
const LONGEST: usize = 60;

/// A picture that lies beside the file, or nowhere.
pub const NOT_IN_FILE: &str = "it is not in the file";
/// A picture whose bytes end too early or cannot be read.
pub const DAMAGED: &str = "it is damaged";
/// The most bytes a scene keeps a picture in ([`MAX_IMAGE_BYTES`]).
const TOO_LARGE: &str = "it takes more than 64 MiB";

/// Why a scene does not keep a picture of `size` bytes that [`kition_scene_model::Image::new`]
/// refused.
pub fn refused(size: usize) -> &'static str {
    if size > MAX_IMAGE_BYTES { TOO_LARGE } else { "it is not a PNG or JPEG picture" }
}

/// What a polygon of a file comes in as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polygon {
    Face,
    /// An edge without a face: a line is a polygon of two corners.
    Edge,
}

impl Polygon {
    /// What a polygon with these corners is; `None` when a corner repeats, which shows nowhere.
    pub fn of(corners: &[u32]) -> Option<Self> {
        if corners.iter().collect::<BTreeSet<_>>().len() != corners.len() {
            return None;
        }
        match corners.len() {
            0 | 1 => None,
            2 => Some(Self::Edge),
            _ => Some(Self::Face),
        }
    }
}

/// The parts of an object that show another material than they have in the file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Parts {
    Faces,
    /// Edges of an object without faces.
    Edges,
    /// Edges without a face, of an object with faces that show their own material.
    EdgesBesideFaces,
    FacesAndEdges,
}

impl Parts {
    const ALL: [Self; 4] = [Self::Faces, Self::Edges, Self::EdgesBesideFaces, Self::FacesAndEdges];

    /// What an object with one material does to them, and what to call them.
    fn said(self) -> (&'static str, &'static str) {
        match self {
            Self::Faces => ("all its faces show the same", "faces"),
            Self::Edges => ("all its edges show the same", "edges"),
            Self::EdgesBesideFaces => ("its edges without a face show that of its faces", "edges"),
            Self::FacesAndEdges => ("all its faces and edges show the same", "faces and edges"),
        }
    }
}

/// What a reader left out of a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeftOut {
    /// Pictures that materials show, each with why it did not come in.
    pictures: BTreeSet<(String, &'static str)>,
    /// Objects with points, and how many.
    points: Vec<(String, usize)>,
    /// Objects with several materials: what lost its own, the one they show, and the others.
    materials: Vec<(Parts, String, String, Vec<String>)>,
    /// Objects and bones whose animation has more keys than were left to read.
    animation: BTreeSet<String>,
    /// The glTF extensions a file requires that are not read.
    extensions: BTreeSet<String>,
}

impl LeftOut {
    /// The picture `name` did not come in, and `why`.
    pub fn picture(&mut self, name: impl Into<String>, why: &'static str) {
        self.pictures.insert((name.into(), why));
    }

    /// The `count` points of `object` did not come in.
    pub fn points(&mut self, object: impl Into<String>, count: usize) {
        self.points.push((object.into(), count));
    }

    /// `object` shows the material `shown` on all of it. In the file it has faces with the materials
    /// `faces` and edges without a face with the materials `edges`, beside those with `shown`: without
    /// any, nothing is lost and nothing said. `wire`: it has no faces.
    pub fn materials(&mut self, object: impl Into<String>, shown: impl Into<String>, wire: bool, faces: Vec<String>, edges: Vec<String>) {
        let parts = match (faces.is_empty(), edges.is_empty()) {
            (true, true) => return,
            (false, true) => Parts::Faces,
            (true, false) if wire => Parts::Edges,
            (true, false) => Parts::EdgesBesideFaces,
            (false, false) => Parts::FacesAndEdges,
        };
        let mut others = faces;
        for edge in edges {
            if !others.contains(&edge) {
                others.push(edge);
            }
        }
        self.materials.push((parts, object.into(), shown.into(), others));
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
            let named = few(self.pictures.iter().map(|(name, why)| format!("{} ({why})", short(name))), ", ");
            said.push(format!("Pictures left out, so what they cover shows its plain colour: {named}."));
        }
        for parts in Parts::ALL {
            let objects: Vec<_> = self.materials.iter().filter(|(lost, ..)| *lost == parts).collect();
            if objects.is_empty() {
                continue;
            }
            let named = few(
                objects.into_iter().map(|(_, object, shown, others)| {
                    format!("{} shows {}, not {}", short(object), short(shown), few(others.iter().map(|name| short(name)), ", "))
                }),
                "; ",
            );
            let (so, parts) = parts.said();
            said.push(format!(
                "An object here has one material, so {so}: {named}. To keep them, give the {parts} of each material an object of their own in the file."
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
}

/// The first of `items`, and how many more there are.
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
}
