//! Texture coordinates and images through glTF and OBJ.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::glam::Vec3;
use kition_scene_model::{Image, Mesh, ObjectData, Primitive, Scene};
use serde_json::Value;

/// Each corner's coordinate, keyed by its face's position set and its own position.
type Corners = BTreeMap<(Vec<[i64; 3]>, [i64; 3]), [i64; 2]>;

/// A 4 × 2 PNG.
fn png_bytes() -> Vec<u8> {
    let pixels: [[u8; 4]; 8] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
        [0, 0, 0, 255],
        [128, 128, 128, 255],
        [255, 255, 0, 255],
        [0, 255, 255, 255],
    ];
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&pixels.concat()).unwrap();
    out
}

fn textured_cube() -> Scene {
    let mut scene = Scene::empty();
    let cube = scene.add_object("Cube", ObjectData::mesh(Primitive::Cube { size: 2.0 }.build().unwrap()));
    let material = scene.add_material("Painted");
    let hash = scene.add_image(Image::new("paint.png", png_bytes()).unwrap());
    scene.material_mut(material).unwrap().base_color_texture = Some(hash);
    scene.object_mut(cube).unwrap().material = Some(material);
    scene
}

/// Each corner's coordinate by (rounded position, face's rounded position set).
fn corners(mesh: &Mesh, offset: Vec3) -> Corners {
    let key = |point: Vec3| [point.x, point.y, point.z].map(|value| ((value - 0.0) * 1000.0).round() as i64);
    let mut out = BTreeMap::new();
    for (face, vertices) in mesh.faces.iter().enumerate() {
        let mut outline: Vec<[i64; 3]> = vertices.iter().map(|vertex| key(mesh.positions[*vertex as usize] + offset)).collect();
        outline.sort_unstable();
        for (corner, vertex) in vertices.iter().enumerate() {
            let uv = mesh.corner_uv(face, corner);
            out.insert((outline.clone(), key(mesh.positions[*vertex as usize] + offset)), [uv.x, uv.y].map(|value| (value * 1000.0).round() as i64));
        }
    }
    out
}

fn first_mesh(scene: &Scene) -> &Mesh {
    scene.objects.iter().find_map(|object| object.mesh()).unwrap()
}

#[test]
fn coordinates_and_images_round_trip() {
    let scene = textured_cube();
    let original = corners(first_mesh(&scene), Vec3::ZERO);
    for format in [Format::Glb, Format::Gltf, Format::Obj] {
        let bytes = export(&scene, format, None).unwrap();
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        let mesh = first_mesh(&back);
        mesh.validate().unwrap();
        assert_eq!(corners(mesh, Vec3::ZERO), original, "{format:?}: coordinates");
        if format != Format::Obj {
            let material = back.materials.first().unwrap();
            let image = back.image(material.base_color_texture.as_deref().unwrap()).unwrap();
            assert_eq!(*image.bytes, png_bytes(), "{format:?}: the image");
        }
    }
}

#[test]
fn hostile_textures_are_refused_or_skipped() {
    let scene = textured_cube();
    let gltf = String::from_utf8(export(&scene, Format::Gltf, None).unwrap()).unwrap();
    let mut json: Value = serde_json::from_str(&gltf).unwrap();
    // An image in a separate file is refused, naming it.
    json["images"][0] = serde_json::json!({ "uri": "paint.png" });
    let error = import(json.to_string().as_bytes(), Format::Gltf).unwrap_err();
    assert!(error.to_string().contains("paint.png"), "{error}");
    // An image that is not PNG or JPEG is left out.
    json["images"][0] = serde_json::json!({ "uri": "data:image/gif;base64,R0lGODlhAQABAAAAACw=" });
    let imported = import(json.to_string().as_bytes(), Format::Gltf).unwrap();
    assert!(imported.images.is_empty() && imported.materials[0].base_color_texture.is_none());
    // A texture naming an image that is not there is refused.
    json["textures"][0]["source"] = serde_json::json!(7);
    assert!(import(json.to_string().as_bytes(), Format::Gltf).is_err());
    // Coordinates that cannot be read are refused.
    let mut broken: Value = serde_json::from_str(&gltf).unwrap();
    let texcoord = broken["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize;
    broken["accessors"][texcoord]["count"] = serde_json::json!(100_000);
    assert!(import(broken.to_string().as_bytes(), Format::Gltf).is_err());
}

/// A .gltf whose buffer and image are files beside it (the common layout: `scene.gltf`,
/// `scene.bin`, `Textures/paint.png`) reads as the same model as one with them embedded, through
/// a resolver that reads the folder; without one it is refused, naming the file it needs.
#[test]
fn a_gltf_with_separate_files_reads_them_from_its_folder() {
    use kition_scene_exchange::{import_with, relative_path};
    let embedded = export(&textured_cube(), Format::Gltf, None).unwrap();
    let mut json: Value = serde_json::from_slice(&embedded).unwrap();
    let mut folder: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let decode = |uri: &str| {
        let data = uri.split_once(";base64,").unwrap().1;
        let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        let clean: Vec<u8> = data.bytes().filter(|byte| *byte != b'=').collect();
        for chunk in clean.chunks(4) {
            let mut value = 0u32;
            for (index, byte) in chunk.iter().enumerate() {
                value |= (table.iter().position(|item| item == byte).unwrap() as u32) << (18 - 6 * index);
            }
            out.extend(value.to_be_bytes().iter().skip(1).take(chunk.len() - 1));
        }
        out
    };
    let buffer = json["buffers"][0]["uri"].as_str().unwrap().to_owned();
    folder.insert("scene.bin".into(), decode(&buffer));
    json["buffers"][0]["uri"] = "scene.bin".into();
    // The image goes out of the buffer into a file of its own.
    folder.insert("Textures/paint me.png".into(), png_bytes());
    json["images"][0] = serde_json::json!({ "name": "paint.png", "uri": "Textures/paint%20me.png" });
    let separate = serde_json::to_vec(&json).unwrap();
    let resolve = |path: &str| folder.get(path).cloned();
    let read = import_with(&separate, Format::Gltf, &resolve).unwrap();
    let whole = import(&embedded, Format::Gltf).unwrap();
    let (mut a, mut b) = (Scene::empty(), Scene::empty());
    place(&mut a, read).unwrap();
    place(&mut b, whole).unwrap();
    assert_eq!(first_mesh(&a).positions, first_mesh(&b).positions);
    assert_eq!(a.images.len(), 1, "the texture came from Textures/paint me.png");
    assert_eq!(*a.images[0].bytes, png_bytes());
    // Without the folder the file is refused by the name it needs.
    let error = import(&separate, Format::Gltf).unwrap_err().to_string();
    assert!(error.contains("scene.bin"), "{error}");
    // Only paths inside the folder are asked for.
    assert_eq!(relative_path("Textures/a%20b.png").as_deref(), Some("Textures/a b.png"));
    assert_eq!(relative_path("./x/../../etc/passwd"), None);
    assert_eq!(relative_path("/etc/passwd"), None);
    assert_eq!(relative_path("https://example.com/a.png"), None);
    assert_eq!(relative_path("C:/a.png"), None);
}

#[test]
fn emission_map_round_trips_with_its_radiance_and_without_a_base_image() {
    let mut scene = textured_cube();
    let painted = &mut scene.materials[0];
    painted.emission_texture = painted.base_color_texture.take();
    painted.emission = Vec3::new(0.5, 0.75, 1.);
    painted.emission_strength = 3.;
    for format in [Format::Glb, Format::Gltf] {
        let bytes = export(&scene, format, None).unwrap();
        let mut back = Scene::empty();
        place(&mut back, import(&bytes, format).unwrap()).unwrap();
        let material = &back.materials[0];
        let hash = material.emission_texture.as_deref().expect("emission texture");
        assert_eq!(back.image(hash).unwrap().bytes.as_slice(), png_bytes().as_slice());
        assert!(material.base_color_texture.is_none());
        assert_eq!(material.emission * material.emission_strength, Vec3::new(1.5, 2.25, 3.));
    }
}

/// A picture that does not come in is named with why; one shown twice is named once.
#[test]
fn a_picture_left_out_is_named_with_why() {
    use kition_scene_exchange::import_with;
    use serde_json::json;
    let mut json: Value = serde_json::from_slice(&export(&textured_cube(), Format::Gltf, None).unwrap()).unwrap();
    let show = |json: &mut Value, images: Value, textures: Vec<Value>| {
        json["images"] = images;
        json["materials"] = (0..textures.len())
            .chain([1])
            .map(|index| json!({ "name": format!("Material {index}"), "pbrMetallicRoughness": { "baseColorTexture": { "index": index } } }))
            .collect::<Vec<_>>()
            .into();
        json["textures"] = textures.into();
    };
    let resolve = |path: &str| {
        let mut picture = png_bytes();
        match path {
            "bark.png" => picture.truncate(picture.len() - 20),
            "moss.webp" => picture = b"RIFF\x14\0\0\0WEBPVP8 nothing like one".to_vec(),
            "textures/Sky dome.png" => picture.resize(64 * 1024 * 1024 + 1, 0),
            _ => return None,
        }
        Some(picture)
    };
    let read = |json: &Value| import_with(json.to_string().as_bytes(), Format::Gltf, &resolve).unwrap();
    assert_eq!(read(&json).left_out.said(), None);
    let paint = json["images"][0].clone();
    let images = json!([
        paint,
        { "name": "Bark", "uri": "bark.png" },
        { "name": "Banner", "uri": "data:image/gif;base64,R0lGODlhAQABAAAAACw=" },
        { "name": "Gone" },
        { "name": "Moss", "uri": "moss.webp" },
        { "uri": "textures/Sky%20dome.png" },
    ]);
    show(&mut json, images, (0..6).map(|source| json!({ "source": source })).collect());
    let imported = read(&json);
    assert_eq!(
        imported.left_out.said().unwrap(),
        "Pictures left out, so what they cover shows its plain colour: Banner (it is not a PNG, JPEG or WebP picture), Bark (it is damaged), \
         Gone (it is not in the file), Moss (it is a WebP picture that is damaged, animated or more than 8192 pixels on a side), \
         Sky dome.png (it takes more than 64 MiB)."
    );
    assert_eq!(imported.images.len(), 1);
    assert!(imported.materials[0].base_color_texture.is_some() && imported.materials[1].base_color_texture.is_none());
    // One that only an extension names is in that extension's format; a damaged WebP picture with a
    // PNG beside it is not missed.
    let images = json!([json["images"][0], { "name": "Tiles", "uri": "tiles.ktx2" }, { "name": "Moss", "uri": "moss.webp" }]);
    let textures = vec![
        json!({ "source": 0, "extensions": { "EXT_texture_webp": { "source": 2 } } }),
        json!({ "extensions": { "KHR_texture_basisu": { "source": 1 } } }),
    ];
    show(&mut json, images, textures);
    let imported = read(&json);
    assert_eq!(
        imported.left_out.said().unwrap(),
        "Pictures left out, so what they cover shows its plain colour: Tiles (it is not a PNG, JPEG or WebP picture)."
    );
    assert!(imported.materials[0].base_color_texture.is_some());
}

/// A PNG of `width` by 2 grey pixels.
fn wide(width: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, 2);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.write_header().unwrap().write_image_data(&vec![90; 2 * width as usize]).unwrap();
    out
}

/// A picture that is whole and still not drawn: one with too many pixels, one whose pixels do not
/// decode behind a head that reads, and a JPEG of a kind that is not read, which is not damaged.
#[test]
fn a_picture_that_cannot_be_drawn_is_left_out_with_why() {
    use kition_scene_exchange::import_with;
    use serde_json::json;
    let mut json: Value = serde_json::from_slice(&export(&textured_cube(), Format::Gltf, None).unwrap()).unwrap();
    let names = ["wide.png", "widest.png", "torn.png", "scan.jpg", "cut.jpg"];
    json["images"] = names.iter().map(|name| json!({ "uri": name })).collect();
    json["textures"] = (0..names.len()).map(|source| json!({ "source": source })).collect();
    json["materials"] =
        (0..names.len()).map(|index| json!({ "name": names[index], "pbrMetallicRoughness": { "baseColorTexture": { "index": index } } })).collect();
    let resolve = |path: &str| {
        Some(match path {
            "wide.png" => wide(8192),
            "widest.png" => wide(8193),
            "torn.png" => {
                // The parts stay as long as they were; what the picture's one holds is no picture.
                let mut picture = png_bytes();
                let at = picture.windows(4).position(|word| word == b"IDAT").unwrap() + 4;
                picture[at..at + 6].fill(0xff);
                picture
            }
            // A frame of 16 by 16 points, 8 bits in one colour: arithmetic coded, and one that ends in its head.
            "scan.jpg" => [&[0xff, 0xd8, 0xff, 0xc9, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0][..], &[0xff, 0xd9]].concat(),
            "cut.jpg" => vec![0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0],
            _ => return None,
        })
    };
    let imported = import_with(json.to_string().as_bytes(), Format::Gltf, &resolve).unwrap();
    assert_eq!(
        imported.left_out.said().unwrap(),
        "Pictures left out, so what they cover shows its plain colour: cut.jpg (it is damaged), scan.jpg (it is a kind of JPEG that Scene \
         does not read), torn.png (it is damaged), widest.png (it has more pixels than Scene draws, 8192 on a side)."
    );
    assert_eq!(imported.images.len(), 1);
    assert!(imported.materials[0].base_color_texture.is_some());
}

/// The textures of a glTF material that a scene's materials have no place for, each named with its
/// materials.
#[test]
fn a_texture_without_a_place_is_said() {
    use serde_json::json;
    let mut json: Value = serde_json::from_slice(&export(&textured_cube(), Format::Gltf, None).unwrap()).unwrap();
    let map = json!({ "index": 0 });
    json["materials"] = json!([
        { "name": "Wood", "occlusionTexture": map, "pbrMetallicRoughness": { "baseColorTexture": map } },
        { "name": "Glass", "extensions": { "KHR_materials_transmission": { "transmissionFactor": 1, "transmissionTexture": map } } },
        { "name": "Steel", "occlusionTexture": map },
        { "name": "Ice", "extensions": { "KHR_materials_transmission": { "transmissionFactor": 1 } } },
    ]);
    let left_out = import(json.to_string().as_bytes(), Format::Gltf).unwrap().left_out;
    assert_eq!(
        left_out.said().unwrap(),
        "Textures left out, since a material here has none for them: occlusion of Steel, Wood; transmission of Glass."
    );
    assert_eq!(
        left_out.told().unwrap(),
        json!([
            { "kind": "maps", "map": "occlusion", "items": ["Steel", "Wood"], "more": 0 },
            { "kind": "maps", "map": "transmission", "items": ["Glass"], "more": 0 },
        ])
    );
}

/// glTF asks for coordinates on every line whose material shows a picture; reading them back gives no
/// face any.
#[test]
fn a_wire_with_a_picture_is_written_with_coordinates() {
    let mut scene = textured_cube();
    let material = scene.objects[0].material;
    let points = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
    let lone = Mesh { positions: points.clone(), loose_edges: vec![[0, 1], [1, 2]], ..Mesh::default() };
    let beside = Mesh { positions: points, faces: vec![vec![0, 1, 2]], loose_edges: vec![[0, 3]], ..Mesh::default() };
    for (name, mesh) in [("Wire", lone), ("Kite", beside)] {
        let id = scene.add_object(name, ObjectData::mesh(mesh));
        scene.object_mut(id).unwrap().material = material;
    }
    let json: Value = serde_json::from_slice(&export(&scene, Format::Gltf, None).unwrap()).unwrap();
    let count = |accessor: &Value| json["accessors"][accessor.as_u64().unwrap() as usize]["count"].clone();
    let primitives = json["meshes"].as_array().unwrap().iter().flat_map(|mesh| mesh["primitives"].as_array().unwrap());
    let lines: Vec<&Value> = primitives.filter(|primitive| primitive["mode"] == 1).collect();
    assert_eq!(lines.len(), 2);
    for line in lines {
        assert!(line["attributes"]["TEXCOORD_0"].is_u64(), "a line shows a picture without coordinates: {line}");
        assert_eq!(count(&line["attributes"]["TEXCOORD_0"]), count(&line["attributes"]["POSITION"]));
    }
    let mut back = Scene::empty();
    place(&mut back, import(json.to_string().as_bytes(), Format::Gltf).unwrap()).unwrap();
    for (name, faces, edges) in [("Wire", 0, 2), ("Kite", 1, 1)] {
        let object = back.object_named(name).unwrap();
        let mesh = object.mesh().unwrap();
        assert_eq!((mesh.faces.len(), mesh.loose_edges.len(), mesh.has_uvs()), (faces, edges, false), "{name}");
        assert!(back.material(object.material.unwrap()).unwrap().base_color_texture.is_some());
    }
    assert!(back.object_named("Cube").unwrap().mesh().unwrap().has_uvs());
}
