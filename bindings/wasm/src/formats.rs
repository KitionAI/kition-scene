//! The exchange formats `file.import` and `file.export` take: glTF, OBJ, and STL (the exchange
//! crate), FBX, and USD.

use kition_scene_exchange::{Format, Imported};
use kition_scene_model::{Id, Scene};

/// Formats `file.export` writes (besides `png`).
pub const EXPORTS: &[&str] = &["glb", "gltf", "obj", "stl", "fbx", "usda", "usdc", "usdz"];
/// Formats `file.import` reads (besides `blend`).
pub const IMPORTS: &[&str] = &["glb", "gltf", "obj", "stl", "fbx", "usd", "usda", "usdc", "usdz"];

#[derive(Debug, Clone, Copy)]
pub enum Exchange {
    Basic(Format),
    Fbx,
    /// USDA text.
    Usd,
    /// A binary USD crate layer.
    Usdc,
    /// A USDZ package: its layer and the images its materials use.
    Usdz,
}

impl Exchange {
    /// The format of an extension (without the dot, any case).
    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        match extension.as_str() {
            "fbx" => Some(Self::Fbx),
            "usd" | "usda" => Some(Self::Usd),
            "usdc" => Some(Self::Usdc),
            "usdz" => Some(Self::Usdz),
            other => Format::from_extension(other).map(Self::Basic),
        }
    }

    /// Reads the file, its separate parts (a glTF file's buffers and images) through `resolve`
    /// by their paths relative to its folder.
    pub fn import_with(self, bytes: &[u8], resolve: kition_scene_exchange::Resolver<'_>) -> Result<Imported, String> {
        match self {
            Self::Basic(format) => kition_scene_exchange::import_with(bytes, format, resolve),
            Self::Fbx => kition_scene_fbx::read(bytes),
            Self::Usd | Self::Usdc | Self::Usdz => kition_scene_usd::read(bytes),
        }
        .map_err(|error| error.to_string())
    }

    /// Name objects with loose edges that the exporter or a reader may omit.
    pub fn edge_warning(self, scene: &Scene, only: Option<&[Id]>) -> Result<Option<String>, String> {
        if matches!(self, Self::Basic(Format::Glb | Format::Gltf | Format::Obj)) {
            return Ok(None);
        }
        let mut names = Vec::new();
        for id in kition_scene_exchange::chosen(scene, only, false).map_err(|error| error.to_string())? {
            let object = scene.object(id).map_err(|error| error.to_string())?;
            if object.hidden && matches!(self, Self::Basic(Format::Stl)) {
                continue;
            }
            let loose = match object.mesh() {
                Some(mesh) if object.modifiers.iter().all(|modifier| !modifier.enabled) => !mesh.loose_edges.is_empty(),
                _ => object.evaluated_mesh(scene).is_some_and(|mesh| !mesh.loose_edges.is_empty()),
            };
            if loose {
                names.push(object.name.as_str());
            }
        }
        if names.is_empty() {
            return Ok(None);
        }
        let names = names.join(", ");
        Ok(Some(match self {
            Self::Fbx => format!("FBX stores loose edges on {names} as two-corner polygons. Some readers may skip them."),
            _ => format!("The export leaves out loose edges on {names}. Use glTF or OBJ to keep them."),
        }))
    }

    /// The file's bytes and media type.
    pub fn export(self, scene: &Scene, only: Option<&[Id]>) -> Result<(Vec<u8>, &'static str), String> {
        match self {
            Self::Basic(format) => kition_scene_exchange::export(scene, format, only).map(|bytes| (bytes, format.mime())),
            Self::Fbx => kition_scene_fbx::write(scene, only).map(|bytes| (bytes, "application/octet-stream")),
            Self::Usd => kition_scene_usd::write(scene, only).map(|bytes| (bytes, "model/vnd.usda")),
            Self::Usdc => kition_scene_usd::write_binary(scene, only).map(|bytes| (bytes, "application/octet-stream")),
            Self::Usdz => kition_scene_usd::write_package(scene, only).map(|bytes| (bytes, "model/vnd.usdz+zip")),
        }
        .map_err(|error| error.to_string())
    }
}

/// "a, b, or c".
pub fn listed(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{}, or {last}", rest.join(", ")),
        None => String::new(),
    }
}
