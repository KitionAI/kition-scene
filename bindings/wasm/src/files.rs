//! The parameters of this kit's commands that name files or folders on disk (KHP A28), declared
//! as typed files in the commands' schemas (`kition_kit::files`): a host lends them, and a
//! headless kit keeps those commands from agents (the host opens, saves and exports documents).

use kition_kit::files::FileParam;

/// Every file or folder parameter of the kit's commands.
/// The scene formats `file.import` reads, and the pictures images take (`ImageFormat`; the world's
/// environment also takes Radiance `.hdr` and OpenEXR `.exr`).
const SCENES: &[&str] = &["glb", "gltf", "obj", "stl", "fbx", "usd", "usda", "usdc", "usdz", "blend"];
const PICTURES: &[&str] = &["png", "jpg", "jpeg"];
const ENVIRONMENTS: &[&str] = &["png", "jpg", "jpeg", "hdr", "exr"];

pub const FILES: &[FileParam] = &[
    FileParam::read("file.import", "path", SCENES),
    FileParam::read("material.setTexture", "path", PICTURES),
    FileParam::read("modifier.setImage", "path", PICTURES),
    FileParam::read("world.setImage", "path", ENVIRONMENTS),
    FileParam::read("compositor.setImage", "path", PICTURES),
];

#[cfg(test)]
mod tests {
    use kition_kit::KitDocument;

    use super::*;

    /// Parameters whose names read like files but are not: ids, property paths, directions,
    /// folders of the kit's own panels, in-memory data.
    const NOT_FILES: &[(&str, &str)] = &[
        ("graph.moveKey", "path"),
        ("graph.deleteKey", "path"),
        ("graph.setInterpolation", "path"),
        ("graph.addModifier", "path"),
        ("graph.setModifier", "path"),
        ("graph.removeModifier", "path"),
    ];

    #[test]
    fn every_file_parameter_is_declared() {
        let doc = crate::SceneDocument::create("Untitled.kscene", 64, 64).unwrap_or_else(|error| panic!("{error}"));
        let problems = kition_kit::files::check(&doc.commands(), FILES, NOT_FILES);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// The agent names a file by its path in the workspace, and its host turns that into the path
    /// the kit reads: a description that says anything else has it write a path nothing is at.
    #[test]
    fn a_file_parameter_says_its_path_is_the_workspaces() {
        let doc = crate::SceneDocument::create("Untitled.kscene", 64, 64).unwrap_or_else(|error| panic!("{error}"));
        let commands = doc.commands();
        for file in FILES {
            let command = commands.iter().find(|command| command.id == file.command).unwrap_or_else(|| panic!("no {}", file.command));
            let says = command.schema.as_ref().and_then(|schema| schema[file.param]["description"].as_str()).unwrap_or_default();
            assert!(says.contains("path in the workspace"), "{}: {says}", file.command);
        }
    }
}
