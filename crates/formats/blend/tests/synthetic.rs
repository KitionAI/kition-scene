//! `.blend` files written here, field by field, with a small structure catalogue of their own:
//! the reader finds fields by name, so these exercise its real paths. Every truncation and many byte flips are refused or read without a panic.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_model::{ObjectData, Scene};

/// A struct in the catalogue: its name and (type, field name) pairs.
type Struct = (&'static str, &'static [(&'static str, &'static str)]);

const STRUCTS: &[Struct] = &[
    ("ID", &[("void", "*lib"), ("char", "name[66]")]),
    ("ListBase", &[("void", "*first"), ("void", "*last")]),
    (
        "Object",
        &[
            ("ID", "id"),
            ("short", "type"),
            ("short", "rotmode"),
            ("int", "restrictflag"),
            ("void", "*data"),
            ("Object", "*parent"),
            ("float", "loc[3]"),
            ("float", "rot[3]"),
            ("float", "size[3]"),
            ("float", "parentinv[4][4]"),
            ("ListBase", "modifiers"),
        ],
    ),
    (
        "Mesh",
        &[
            ("ID", "id"),
            ("int", "totvert"),
            ("int", "totedge"),
            ("int", "totpoly"),
            ("int", "totloop"),
            ("int", "*poly_offset_indices"),
            ("AttributeStorage", "attribute_storage"),
        ],
    ),
    ("AttributeStorage", &[("Attribute", "*dna_attributes"), ("int", "dna_attributes_num"), ("int", "pad")]),
    ("Attribute", &[("char", "*name"), ("short", "data_type"), ("char", "domain"), ("char", "storage_type"), ("int", "pad"), ("void", "*data")]),
    ("AttributeArray", &[("void", "*data"), ("void", "*sharing_info"), ("int64_t", "size")]),
    ("ModifierData", &[("ModifierData", "*next"), ("ModifierData", "*prev"), ("int", "type"), ("int", "mode"), ("char", "name[64]")]),
    ("SubsurfModifierData", &[("ModifierData", "modifier"), ("short", "levels"), ("short", "pad")]),
    ("raw_data", &[]),
];

const PRIMITIVE_SIZES: &[(&str, u16)] = &[("char", 1), ("short", 2), ("int", 4), ("float", 4), ("void", 0), ("int64_t", 8)];

struct Writer {
    types: Vec<(String, u16)>,
    names: Vec<String>,
    structs: Vec<(u16, Vec<(u16, u16)>)>,
}

impl Writer {
    fn new() -> Self {
        Self::with_structs(STRUCTS)
    }

    fn with_structs(structs: &[Struct]) -> Self {
        let mut writer = Writer { types: Vec::new(), names: Vec::new(), structs: Vec::new() };
        for (name, size) in PRIMITIVE_SIZES {
            writer.types.push(((*name).into(), *size));
        }
        for (name, _) in structs {
            writer.types.push(((*name).into(), 0));
        }
        for (name, fields) in structs {
            let mut size = 0u16;
            let mut list = Vec::new();
            for (kind, field) in *fields {
                let type_index = writer.types.iter().position(|(known, _)| known == kind).unwrap() as u16;
                let name_index = writer.names.iter().position(|known| known == field).unwrap_or_else(|| {
                    writer.names.push((*field).into());
                    writer.names.len() - 1
                }) as u16;
                list.push((type_index, name_index));
                let count: u16 = field.split('[').skip(1).map(|part| part.trim_end_matches(']').parse::<u16>().unwrap()).product();
                let element = if field.starts_with('*') { 8 } else { writer.types[type_index as usize].1 };
                size += element * count.max(1);
            }
            let index = writer.types.iter().position(|(known, _)| known == name).unwrap();
            writer.types[index].1 = size;
            writer.structs.push((index as u16, list));
        }
        writer
    }

    fn dna(&self) -> Vec<u8> {
        let mut out = b"SDNANAME".to_vec();
        let pad = |out: &mut Vec<u8>| {
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        };
        out.extend((self.names.len() as u32).to_le_bytes());
        for name in &self.names {
            out.extend(name.as_bytes());
            out.push(0);
        }
        pad(&mut out);
        out.extend(b"TYPE");
        out.extend((self.types.len() as u32).to_le_bytes());
        for (name, _) in &self.types {
            out.extend(name.as_bytes());
            out.push(0);
        }
        pad(&mut out);
        out.extend(b"TLEN");
        for (_, size) in &self.types {
            out.extend(size.to_le_bytes());
        }
        pad(&mut out);
        out.extend(b"STRC");
        out.extend((self.structs.len() as u32).to_le_bytes());
        for (kind, fields) in &self.structs {
            out.extend(kind.to_le_bytes());
            out.extend((fields.len() as u16).to_le_bytes());
            for (field_type, field_name) in fields {
                out.extend(field_type.to_le_bytes());
                out.extend(field_name.to_le_bytes());
            }
        }
        out
    }

    fn sdna(&self, name: &str) -> u32 {
        self.structs.iter().position(|(kind, _)| self.types[*kind as usize].0 == name).unwrap() as u32
    }
}

fn block(out: &mut Vec<u8>, code: &[u8; 4], sdna: u32, old: u64, body: &[u8], count: u64) {
    out.extend(code);
    out.extend(sdna.to_le_bytes());
    out.extend(old.to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(body);
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn ints(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn id(name: &str) -> Vec<u8> {
    let mut out = 0u64.to_le_bytes().to_vec();
    let mut text = name.as_bytes().to_vec();
    text.resize(66, 0);
    out.extend(text);
    out
}

/// A file with a parent empty and a child triangle mesh with a subdivision modifier.
fn sample() -> Vec<u8> {
    let writer = Writer::new();
    let mut out = b"BLENDER17-01v0502".to_vec();
    let identity: Vec<f32> = (0..16).map(|index| if index % 5 == 0 { 1.0 } else { 0.0 }).collect();
    let object = |name: &str, kind: i16, data: u64, parent: u64, loc: [f32; 3], modifiers: u64| {
        let mut body = id(name);
        body.extend(kind.to_le_bytes());
        body.extend(1i16.to_le_bytes());
        body.extend(0i32.to_le_bytes());
        body.extend(data.to_le_bytes());
        body.extend(parent.to_le_bytes());
        body.extend(floats(&loc));
        body.extend(floats(&[0.0, 0.0, 0.5]));
        body.extend(floats(&[2.0, 2.0, 2.0]));
        body.extend(floats(&identity));
        body.extend(modifiers.to_le_bytes());
        body.extend(modifiers.to_le_bytes());
        body
    };
    block(&mut out, b"OB\0\0", writer.sdna("Object"), 0x100, &object("OBPivot", 0, 0, 0, [0.0, 0.0, 1.0], 0), 1);
    block(&mut out, b"OB\0\0", writer.sdna("Object"), 0x200, &object("OBTri", 1, 0x300, 0x100, [1.0, 0.0, 0.0], 0x900), 1);
    let mut subsurf = 0u64.to_le_bytes().to_vec();
    subsurf.extend(0u64.to_le_bytes());
    subsurf.extend(1i32.to_le_bytes());
    subsurf.extend(1i32.to_le_bytes());
    let mut name = b"Subdivision".to_vec();
    name.resize(64, 0);
    subsurf.extend(name);
    subsurf.extend(2i16.to_le_bytes());
    subsurf.extend(0i16.to_le_bytes());
    block(&mut out, b"DATA", writer.sdna("SubsurfModifierData"), 0x900, &subsurf, 1);
    let mut mesh = id("METri");
    mesh.extend(ints(&[3, 3, 1, 3]));
    mesh.extend(0x400u64.to_le_bytes());
    mesh.extend(0x500u64.to_le_bytes());
    mesh.extend(ints(&[2, 0]));
    block(&mut out, b"ME\0\0", writer.sdna("Mesh"), 0x300, &mesh, 1);
    block(&mut out, b"DATA", writer.sdna("raw_data"), 0x400, &ints(&[0, 3]), 1);
    let mut attributes = Vec::new();
    for (name, data) in [(0x600u64, 0x700u64), (0x610, 0x710)] {
        attributes.extend(name.to_le_bytes());
        attributes.extend(0i16.to_le_bytes());
        attributes.extend([0u8, 0u8]);
        attributes.extend(0i32.to_le_bytes());
        attributes.extend(data.to_le_bytes());
    }
    block(&mut out, b"DATA", writer.sdna("Attribute"), 0x500, &attributes, 2);
    block(&mut out, b"DATA", writer.sdna("raw_data"), 0x600, b"position\0", 1);
    block(&mut out, b"DATA", writer.sdna("raw_data"), 0x610, b".corner_vert\0", 1);
    for (old, data) in [(0x700u64, 0x800u64), (0x710, 0x810)] {
        let mut array = data.to_le_bytes().to_vec();
        array.extend(0u64.to_le_bytes());
        array.extend(3i64.to_le_bytes());
        block(&mut out, b"DATA", writer.sdna("AttributeArray"), old, &array, 1);
    }
    block(&mut out, b"DATA", writer.sdna("raw_data"), 0x800, &floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]), 1);
    block(&mut out, b"DATA", writer.sdna("raw_data"), 0x810, &ints(&[0, 1, 2]), 1);
    block(&mut out, b"DNA1", 0, 0x1, &writer.dna(), 1);
    block(&mut out, b"ENDB", 0, 0, &[], 0);
    out
}

#[test]
fn a_written_file_reads_back() {
    let file = kition_scene_blend::read(&sample()).unwrap();
    assert_eq!(file.imported.objects.len(), 2);
    let tri = &file.imported.objects[1];
    assert_eq!(tri.name, "Tri");
    assert_eq!(tri.parent, Some(0));
    let ObjectData::Mesh(mesh) = &tri.data else { panic!("not a mesh") };
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (3, 1));
    assert_eq!(file.modifiers[1].len(), 1);
    assert_eq!(file.modifiers[1][0].kind, kition_scene_model::ModifierKind::Subdivision { levels: 2 });

    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, file).unwrap();
    let child = scene.object_named("Tri").unwrap();
    let world = scene.world_matrix(child.id).unwrap();
    // The parent sits at (0, 0, 1) turned 0.5 rad round Z and scaled 2; the child at (1, 0, 0)
    // in its space.
    let expected = kition_scene_model::glam::Vec3::new(0.5f32.cos() * 2.0, 0.5f32.sin() * 2.0, 1.0);
    assert!(world.transform_point3(kition_scene_model::glam::Vec3::ZERO).abs_diff_eq(expected, 1e-5));
    assert_eq!(child.modifiers.len(), 1);
}

#[test]
fn compressed_files_read_like_plain_ones() {
    // A zstd frame with no compression (raw blocks), written by hand.
    let plain = sample();
    let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00];
    // Window descriptor (needed without single-segment), then raw blocks of up to 128 KiB.
    frame.push(0x58);
    for (index, chunk) in plain.chunks(100_000).enumerate() {
        let last = (index + 1) * 100_000 >= plain.len();
        let header = (chunk.len() as u32) << 3 | u32::from(last);
        frame.extend(&header.to_le_bytes()[..3]);
        frame.extend(chunk);
    }
    let a = kition_scene_blend::read(&plain).unwrap();
    let b = kition_scene_blend::read(&frame).unwrap();
    assert_eq!(a.imported.objects, b.imported.objects);
}

#[test]
fn other_files_are_refused() {
    for bytes in [&b""[..], b"BLENDER", b"BLENDER_v405", b"BLENDER-V405", b"BLENDER17-01V0502", b"PK\x03\x04", b"\x28\xb5\x2f\xfdgarbage"] {
        assert!(kition_scene_blend::read(bytes).is_err(), "{bytes:?}");
    }
    let mut without_catalogue = b"BLENDER17-01v0502".to_vec();
    block(&mut without_catalogue, b"ENDB", 0, 0, &[], 0);
    assert!(kition_scene_blend::read(&without_catalogue).is_err());
}

#[test]
fn damaged_files_never_panic() {
    let file = sample();
    for cut in 0..file.len() {
        let _ = kition_scene_blend::read(&file[..cut]);
    }
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..4000 {
        let mut copy = file.clone();
        for _ in 0..4 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = (seed % copy.len() as u64) as usize;
            copy[at] = (seed >> 32) as u8;
        }
        let _ = kition_scene_blend::read(&copy);
    }
}

fn fixed(name: &str, width: usize) -> Vec<u8> {
    let mut text = name.as_bytes().to_vec();
    text.resize(width, 0);
    text
}

fn pointers(items: &[u64]) -> Vec<u8> {
    items.iter().flat_map(|value| value.to_le_bytes()).collect()
}

// An independent schema keeps the damage and truncation samples above unchanged.
fn bound_quad() -> Vec<u8> {
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(name, _)| !matches!(*name, "Mesh" | "Object")).collect();
    let extra: &[Struct] = &[
        (
            "Object",
            &[
                ("ID", "id"),
                ("int", "type"),
                ("int", "restrictflag"),
                ("void", "*data"),
                ("ListBase", "modifiers"),
                ("void", "*pose"),
                ("Object", "*parent"),
            ],
        ),
        (
            "Mesh",
            &[
                ("ID", "id"),
                ("int", "totvert"),
                ("int", "totedge"),
                ("int", "totpoly"),
                ("int", "totloop"),
                ("int", "*poly_offset_indices"),
                ("AttributeStorage", "attribute_storage"),
                ("char", "*default_uv_map_attribute"),
                ("void", "**mat"),
                ("int", "totcol"),
                ("ListBase", "vertex_group_names"),
                ("void", "*dvert"),
            ],
        ),
        ("bArmature", &[("ListBase", "bonebase")]),
        ("Bone", &[("char", "name[16]"), ("float", "arm_head[3]"), ("float", "arm_tail[3]")]),
        ("bPose", &[("ListBase", "chanbase")]),
        ("bPoseChannel", &[("char", "name[16]"), ("float", "pose_mat[4][4]")]),
        ("bDeformGroup", &[("char", "name[16]")]),
        ("MDeformVert", &[("void", "*dw"), ("int", "totweight")]),
        ("MDeformWeight", &[("int", "def_nr"), ("float", "weight")]),
        ("ArmatureModifierData", &[("ModifierData", "modifier"), ("void", "*object"), ("int", "deformflag")]),
        ("Material", &[("ID", "id"), ("void", "*nodetree")]),
        ("bNodeTree", &[("ListBase", "nodes")]),
        ("bNode", &[("char", "idname[40]"), ("ListBase", "inputs"), ("void", "*id")]),
        ("bNodeSocket", &[("char", "identifier[32]"), ("void", "*link")]),
        ("bNodeLink", &[("void", "*fromnode"), ("void", "*fromsock")]),
        ("Image", &[("ID", "id"), ("ListBase", "packedfiles")]),
        ("ImagePackedFile", &[("void", "*packedfile")]),
        ("PackedFile", &[("void", "*data"), ("int", "size")]),
    ];
    schema.extend_from_slice(extra);
    let writer = Writer::with_structs(&schema);
    let mut out = sample()[..17].to_vec();
    for (address, name, kind, visibility, links) in
        [(1, "OBRig", 25, 0, [4, 0, 0, 6, 3]), (2, "OBQuad", 1, 0, [10, 11, 11, 0, 1]), (3, "OBHandle", 0, 4, [0; 5])]
    {
        block(&mut out, b"OB\0\0", writer.sdna("Object"), address, &[id(name), ints(&[kind, visibility]), pointers(&links)].concat(), 1);
    }
    let mut data = |address, kind: &str, bytes: Vec<u8>, count| block(&mut out, b"DATA", writer.sdna(kind), address, &bytes, count);
    data(4, "bArmature", pointers(&[5, 5]), 1);
    data(5, "Bone", [fixed("Joint", 16), floats(&[0., 0., 0., 0., 1., 0.])].concat(), 1);
    data(6, "bPose", pointers(&[7, 7]), 1);
    data(7, "bPoseChannel", [fixed("Joint", 16), floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 2., 1.])].concat(), 1);
    data(
        10,
        "Mesh",
        [id("MEQuad"), ints(&[4, 0, 2, 6]), pointers(&[12, 13]), ints(&[5, 0]), pointers(&[23, 15]), ints(&[2]), pointers(&[16, 16, 17])].concat(),
        1,
    );
    data(11, "ArmatureModifierData", [pointers(&[0, 0]), ints(&[1, 3]), fixed("Skin", 64), pointers(&[1]), ints(&[1])].concat(), 1);
    data(12, "raw_data", ints(&[0, 3, 6]), 1);
    let mut attrs = Vec::new();
    for (i, (name, kind, domain, values)) in [
        ("position", 7i16, 0u8, floats(&[0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.])),
        (".corner_vert", 3, 3, ints(&[0, 1, 2, 0, 2, 3])),
        ("Other", 6, 3, floats(&[0.; 12])),
        ("Print", 6, 3, floats(&[0., 0., 1., 0., 1., 1., 0.25, 0., 1., 1., 0., 1.])),
        ("material_index", 3, 2, ints(&[0, 1])),
    ]
    .into_iter()
    .enumerate()
    {
        let n = i as u64;
        attrs.extend(pointers(&[20 + n]));
        attrs.extend(kind.to_le_bytes());
        attrs.extend([domain, 0, 0, 0, 0, 0]);
        attrs.extend(pointers(&[30 + n]));
        data(20 + n, "raw_data", fixed(name, name.len() + 1), 1);
        data(30 + n, "AttributeArray", pointers(&[40 + n, 0, 6]), 1);
        data(40 + n, "raw_data", values, 1);
    }
    data(13, "Attribute", attrs, 5);
    data(15, "raw_data", pointers(&[50, 51]), 1);
    data(16, "bDeformGroup", fixed("Joint", 16), 1);
    data(17, "MDeformVert", [pointers(&[18]), ints(&[1]), vec![0; 36]].concat(), 4);
    data(18, "MDeformWeight", [ints(&[0]), floats(&[1.])].concat(), 1);
    data(50, "Material", [id("MAPrint"), pointers(&[52])].concat(), 1);
    data(51, "Material", [id("MAEdge"), pointers(&[0])].concat(), 1);
    data(52, "bNodeTree", pointers(&[53, 53]), 1);
    data(53, "bNode", [fixed("ShaderNodeBsdfPrincipled", 40), pointers(&[54, 54, 0])].concat(), 1);
    data(54, "bNodeSocket", [fixed("Base Color", 32), pointers(&[55])].concat(), 1);
    data(55, "bNodeLink", pointers(&[56, 57]), 1);
    data(56, "bNode", [fixed("ShaderNodeTexImage", 40), pointers(&[0, 0, 58])].concat(), 1);
    data(57, "bNodeSocket", [fixed("Color", 32), pointers(&[0])].concat(), 1);
    data(58, "Image", [id("IMPaper"), pointers(&[59, 59])].concat(), 1);
    data(59, "ImagePackedFile", pointers(&[60]), 1);
    let mut png = vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68,
        65, 84, 120, 156, 99, 16, 247, 85, 252, 15, 0, 2, 137, 1, 133, 88, 176, 64, 188, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    data(60, "PackedFile", [pointers(&[61]), ints(&[png.len() as i32])].concat(), 1);
    png.extend([0; 3]);
    data(61, "raw_data", png, 1);
    block(&mut out, b"DNA1", 0, 90, &writer.dna(), 1);
    block(&mut out, b"ENDB", 0, 0, &[], 0);
    out
}

#[test]
fn packed_surfaces_keep_the_render_uv_map_and_face_assignments() {
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bound_quad()).unwrap()).unwrap();
    assert!(scene.object_named("Handle").unwrap().hidden);
    let quad = scene.object_named("Quad").unwrap();
    assert!(!quad.hidden);
    let first = quad.mesh().unwrap();
    assert_eq!(first.faces.len(), 1);
    assert_eq!(first.uvs[0][1].x, 1.);
    let material = scene.material(quad.material.unwrap()).unwrap();
    assert_eq!(material.name, "Print");
    let image = scene.image(material.base_color_texture.as_ref().unwrap()).unwrap();
    assert_eq!(image.bytes.len(), 70);
    let edge = scene.objects.iter().find(|o| o.parent == Some(quad.id)).unwrap();
    assert_eq!(scene.material(edge.material.unwrap()).unwrap().name, "Edge");
    let second = edge.mesh().unwrap();
    assert_eq!(second.faces.len(), 1);
    assert_eq!(second.uvs[0][0].x, 0.25);
}

#[test]
fn a_packed_picture_that_cannot_be_read_is_named() {
    let mut bytes = bound_quad();
    assert_eq!(kition_scene_blend::read(&bytes).unwrap().imported.left_out.said(), None);
    let at = bytes.windows(4).position(|four| four == [137, 80, 78, 71]).unwrap();
    bytes[at] = 0;
    let imported = kition_scene_blend::read(&bytes).unwrap().imported;
    assert!(imported.images.is_empty());
    assert_eq!(
        imported.left_out.said().unwrap(),
        "Pictures left out, so what they cover shows its plain colour: Paper (it is not a PNG or JPEG picture)."
    );
}

#[test]
fn saved_pose_deforms_the_weighted_vertices_of_each_part() {
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bound_quad()).unwrap()).unwrap();
    let ObjectData::Armature(rig) = &scene.object_named("Rig").unwrap().data else { panic!("missing rig") };
    assert_eq!(rig.bones.len(), 1);
    let meshes: Vec<_> = scene.objects.iter().filter(|o| o.mesh().is_some()).collect();
    assert_eq!(meshes.len(), 2);
    for part in meshes {
        assert_eq!(part.mesh().unwrap().positions[0].z, 0.);
        let mesh = part.evaluated_mesh(&scene).unwrap();
        assert_eq!(mesh.positions[0].z, 2.);
        assert_eq!(mesh.positions[1].z, 0.);
    }
}

#[test]
fn strand_import_uses_the_coat_slot_after_placement() {
    use kition_scene_model::particles::{Cache, Children, Kind, View, realize};
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(name, _)| !matches!(*name, "Mesh" | "Object")).collect();
    let extra: &[Struct] = &[
        ("Object", &[("ID", "id"), ("int", "type"), ("void", "*data"), ("ListBase", "particlesystem")]),
        (
            "Mesh",
            &[
                ("ID", "id"),
                ("int", "totvert"),
                ("int", "totedge"),
                ("int", "totpoly"),
                ("int", "totloop"),
                ("int", "*poly_offset_indices"),
                ("AttributeStorage", "attribute_storage"),
                ("void", "**mat"),
                ("ListBase", "vertex_group_names"),
            ],
        ),
        ("bDeformGroup", &[("char", "name[12]")]),
        ("Material", &[("ID", "id")]),
        ("ParticleSystem", &[("char", "name[12]"), ("void", "*part"), ("short", "vgroup[2]"), ("int", "seed")]),
        (
            "ParticleSettings",
            &[
                ("int", "type"),
                ("int", "ren_as"),
                ("int", "totpart"),
                ("int", "childtype"),
                ("int", "ren_child_nbr"),
                ("int", "omat"),
                ("float", "normfac"),
                ("float", "rad_root"),
                ("float", "rad_scale"),
            ],
        ),
    ];
    schema.extend_from_slice(extra);
    let writer = Writer::with_structs(&schema);
    let mut bytes = sample()[..17].to_vec();
    block(&mut bytes, b"OB\0\0", writer.sdna("Object"), 1, &[id("OBPatch"), ints(&[1]), pointers(&[2, 7, 7])].concat(), 1);
    let mut data = |at, kind: &str, body: Vec<u8>| block(&mut bytes, b"DATA", writer.sdna(kind), at, &body, 1);
    data(2, "Mesh", [id("MEPatch"), ints(&[3, 3, 1, 3]), pointers(&[10, 11, 2, 3, 6, 6])].concat());
    data(3, "raw_data", pointers(&[4, 5]));
    data(4, "Material", id("MABacking"));
    data(5, "Material", id("MACoat"));
    data(6, "bDeformGroup", fixed("Top", 12));
    data(7, "ParticleSystem", [fixed("Fibres", 12), pointers(&[8]), ints(&[1, 31])].concat());
    data(8, "ParticleSettings", [ints(&[2, 6, 4, 2, 3, 2]), floats(&[0.01, 0.003, 0.5])].concat());
    data(10, "raw_data", ints(&[0, 3]));
    data(12, "raw_data", fixed("position", 10));
    data(13, "raw_data", fixed(".corner_vert", 14));
    data(14, "AttributeArray", pointers(&[16, 0, 3]));
    data(15, "AttributeArray", pointers(&[17, 0, 3]));
    data(16, "raw_data", floats(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]));
    data(17, "raw_data", ints(&[0, 1, 2]));
    block(&mut bytes, b"DATA", writer.sdna("Attribute"), 11, &pointers(&[12, 7, 14, 13, 2, 15]), 2);
    block(&mut bytes, b"DNA1", 0, 90, &writer.dna(), 1);
    block(&mut bytes, b"ENDB", 0, 0, &[], 0);
    let mut scene = Scene::empty();
    scene.add_material("Existing");
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    let patch = scene.object_named("Patch").unwrap();
    assert_eq!(scene.material(patch.material.unwrap()).unwrap().name, "Backing");
    let coat = patch.particles.first().expect("missing hair");
    assert_eq!(coat.kind, Kind::Hair);
    assert_eq!((coat.count, coat.seed, coat.children, coat.child_count), (4, 31, Children::Interpolated, 3));
    assert_eq!(coat.density_group.as_deref(), Some("Top"));
    assert!((coat.hair_length - 0.04).abs() < 1e-6);
    assert!((coat.strand_width - 0.003).abs() < 1e-6);
    let shown = realize(&scene, View::default(), &mut Cache::default()).unwrap();
    let made = shown.scene.object(*shown.owners.keys().next().unwrap()).unwrap();
    assert_eq!(scene.material(made.material.unwrap()).unwrap().name, "Coat");
}

#[test]
fn lamp_power_uses_the_current_field_and_applies_exposure_once() {
    fn power(values: &[f32]) -> f32 {
        let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(name, _)| *name != "Object").collect();
        let fields: &'static [(&str, &str)] = &[("ID", "id"), ("int", "type"), ("float", "energy"), ("float", "energy_new"), ("float", "exposure")];
        schema.push(("Object", &[("ID", "id"), ("int", "type"), ("void", "*data")]));
        schema.push(("Light", &fields[..2 + values.len()]));
        let writer = Writer::with_structs(&schema);
        let mut bytes = sample()[..17].to_vec();
        block(&mut bytes, b"OB\0\0", writer.sdna("Object"), 1, &[id("OBSoftbox"), ints(&[10]), pointers(&[2])].concat(), 1);
        block(&mut bytes, b"LA\0\0", writer.sdna("Light"), 2, &[id("LASource"), ints(&[4]), floats(values)].concat(), 1);
        block(&mut bytes, b"DNA1", 0, 90, &writer.dna(), 1);
        block(&mut bytes, b"ENDB", 0, 0, &[], 0);
        let mut scene = Scene::empty();
        kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
        let ObjectData::Light(lamp) = &scene.object_named("Softbox").unwrap().data else { panic!("missing light") };
        lamp.power
    }
    assert_eq!(power(&[90.]), 90.);
    assert_eq!(power(&[90., 12.]), 12.);
    assert_eq!(power(&[90., 0., 2.]), 0.);
    assert_eq!(power(&[90., 12., 2.]), 48.);
    assert_eq!(power(&[90., 32., -1.]), 16.);
    assert_eq!(power(&[90., f32::NAN, 0.]), 90.);
}

#[test]
fn strand_profile_and_pixel_filter_are_read_from_the_file() {
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(name, _)| !matches!(*name, "Object" | "Mesh")).collect();
    let extra: &[Struct] = &[
        ("Object", &[("ID", "id"), ("int", "type"), ("void", "*data"), ("ListBase", "particlesystem")]),
        ("Mesh", &[("ID", "id"), ("int", "totvert"), ("int", "totedge"), ("int", "totpoly"), ("int", "totloop")]),
        ("ParticleSystem", &[("void", "*part")]),
        (
            "ParticleSettings",
            &[
                ("int", "type"),
                ("int", "ren_as"),
                ("int", "totpart"),
                ("int", "draw"),
                ("int", "shape_flag"),
                ("float", "rad_scale"),
                ("float", "rad_tip"),
                ("float", "shape"),
                ("float", "clength"),
                ("float", "clength_thres"),
                ("float", "rough1"),
                ("float", "rough1_size"),
                ("float", "clumppow"),
            ],
        ),
        ("RenderData", &[("int", "xsch"), ("int", "ysch"), ("float", "gauss")]),
        ("Scene", &[("RenderData", "r")]),
    ];
    schema.extend_from_slice(extra);
    let writer = Writer::with_structs(&schema);
    let mut bytes = sample()[..17].to_vec();
    block(&mut bytes, b"OB\0\0", writer.sdna("Object"), 1, &[id("OBPatch"), ints(&[1]), pointers(&[2, 3, 3])].concat(), 1);
    block(&mut bytes, b"ME\0\0", writer.sdna("Mesh"), 2, &[id("MEPatch"), ints(&[0, 0, 0, 0])].concat(), 1);
    block(&mut bytes, b"DATA", writer.sdna("ParticleSystem"), 3, &pointers(&[4]), 1);
    block(
        &mut bytes,
        b"DATA",
        writer.sdna("ParticleSettings"),
        4,
        &[ints(&[2, 6, 3, 1, 0]), floats(&[0.125, 0.25, -0.5, 0.75, 0.5, 0.125, 0.25, -0.25])].concat(),
        1,
    );
    block(&mut bytes, b"SC\0\0", writer.sdna("Scene"), 5, &[ints(&[96, 64]), floats(&[1.25])].concat(), 1);
    block(&mut bytes, b"DNA1", 0, 90, &writer.dna(), 1);
    block(&mut bytes, b"ENDB", 0, 0, &[], 0);
    let imported = kition_scene_blend::read(&bytes).unwrap();
    assert_eq!(imported.render.unwrap().filter_scale, 1.25);
    let system = &imported.coats.first().unwrap().system;
    assert!(!system.show_parents && !system.close_tip);
    assert_eq!((system.strand_width, system.tip_width, system.strand_shape), (0.25, 0.0625, -0.5));
    assert_eq!((system.child_length_factor, system.child_length_threshold), (0.75, 0.5));
    assert_eq!((system.strand_roughness, system.roughness_scale, system.clump_shape), (0.125, 0.25, -0.25));
}

#[test]
fn pose_shear_retains_the_full_local_basis() {
    let mut bytes = bound_quad();
    let original = [fixed("Joint", 16), floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 2., 1.])].concat();
    let at = bytes.windows(original.len()).position(|v| v == original).unwrap() + 16;
    let transform = [1., 0., 0., 0., 0.5, 2., 0., 0., -0.5, 0.75, 1., 0., 0., 0., 2., 1.];
    bytes[at..at + 64].copy_from_slice(&floats(&transform));
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&bytes).unwrap()).unwrap();
    let ObjectData::Armature(rig) = &scene.object_named("Rig").unwrap().data else { panic!("missing rig") };
    for (a, b) in rig.pose_matrices()["Joint"].to_cols_array().into_iter().zip(transform) {
        assert!((a - b).abs() < 1e-5);
    }
}

fn bone_action_file(euler: bool) -> Vec<u8> {
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(n, _)| *n != "Object").collect();
    let extra: &[Struct] = &[
        ("Object", &[("ID", "id"), ("int", "type"), ("void", "*data"), ("void", "*pose")]),
        ("bPose", &[("ListBase", "chanbase")]),
        ("bPoseChannel", &[("char", "name[16]"), ("int", "rotmode")]),
        ("bArmature", &[("ListBase", "bonebase")]),
        ("Bone", &[("char", "name[16]"), ("float", "arm_head[3]"), ("float", "arm_tail[3]")]),
        (
            "bAction",
            &[
                ("ID", "id"),
                ("ListBase", "curves"),
                ("void", "**layer_array"),
                ("int", "layer_array_num"),
                ("void", "**strip_keyframe_data_array"),
                ("int", "strip_keyframe_data_array_num"),
            ],
        ),
        ("ActionLayer", &[("void", "**strip_array"), ("int", "strip_array_num")]),
        ("ActionStrip", &[("int", "data_index")]),
        ("ActionStripKeyframeData", &[("void", "**channelbag_array"), ("int", "channelbag_array_num")]),
        ("ActionChannelBag", &[("void", "**fcurve_array"), ("int", "fcurve_array_num")]),
        ("FCurve", &[("void", "*next"), ("void", "*rna_path"), ("void", "*bezt"), ("int", "totvert"), ("int", "array_index")]),
        ("BezTriple", &[("float", "vec[3][3]"), ("int", "ipo")]),
    ];
    schema.extend_from_slice(extra);
    let w = Writer::with_structs(&schema);
    let mut out = b"BLENDER17-01v0502".to_vec();
    let rig = [id("OBRig"), ints(&[25]), pointers(&[2, 5])].concat();
    block(&mut out, b"DATA", w.sdna("bPose"), 5, &pointers(&[6, 6]), 1);
    block(&mut out, b"DATA", w.sdna("bPoseChannel"), 6, &[fixed("Joint", 16), ints(&[if euler { 5 } else { 0 }])].concat(), 1);
    block(&mut out, b"OB\0\0", w.sdna("Object"), 1, &rig, 1);
    block(&mut out, b"AR\0\0", w.sdna("bArmature"), 2, &pointers(&[3, 3]), 1);
    block(&mut out, b"DATA", w.sdna("Bone"), 3, &[fixed("Joint", 16), floats(&[0., 0., 0., 0., 1., 0.])].concat(), 1);
    // A layered file can repeat its curves in the flat list.
    let layers = i32::from(euler);
    let action = [id("ACTurn"), pointers(&[10, 12, 40]), ints(&[layers]), pointers(&[41]), ints(&[layers])].concat();
    block(&mut out, b"AC\0\0", w.sdna("bAction"), 4, &action, 1);
    if euler {
        for (address, pointer) in [(40, 50), (41, 51), (42, 52), (43, 53)] {
            block(&mut out, b"DATA", w.sdna("raw_data"), address, &pointers(&[pointer]), 1);
        }
        block(&mut out, b"DATA", w.sdna("raw_data"), 44, &pointers(&[10, 11, 12]), 1);
        for (address, kind, array, count) in [(50, "ActionLayer", 42, 1), (51, "ActionStripKeyframeData", 43, 1), (53, "ActionChannelBag", 44, 3)] {
            block(&mut out, b"DATA", w.sdna(kind), address, &[pointers(&[array]), ints(&[count])].concat(), 1);
        }
        block(&mut out, b"DATA", w.sdna("ActionStrip"), 52, &ints(&[0]), 1);
    }
    // At frame 4 the handle parameter is 1/2: x = (1 + 3*2 + 3*4 + 13)/8.
    let properties = if euler {
        [("rotation_euler", 0, 0.4, 0.4), ("rotation_euler", 1, 0.8, 0.8), ("rotation_euler", 2, 0.7, 0.7)]
    } else {
        [("rotation_quaternion", 0, 0.1, -0.1), ("rotation_quaternion", 3, 1., 1.), ("location", 0, 0., 2.)]
    };
    for (i, (property, axis, a, b)) in properties.into_iter().enumerate() {
        let n = i as u64;
        let curve = [pointers(&[if i < 2 { 11 + n } else { 0 }, 20 + n, 30 + n]), ints(&[2, axis])].concat();
        block(&mut out, b"DATA", w.sdna("FCurve"), 10 + n, &curve, 1);
        let path = format!("pose.bones[\"Joint\"].{property}\0");
        block(&mut out, b"DATA", w.sdna("raw_data"), 20 + n, path.as_bytes(), 1);
        let keys = [floats(&[1., a, 0., 1., a, 0., 2., a, 0.]), ints(&[2]), floats(&[4., b, 0., 13., b, 0., 13., b, 0.]), ints(&[2])].concat();
        block(&mut out, b"DATA", w.sdna("BezTriple"), 30 + n, &keys, 2);
    }
    block(&mut out, b"DNA1", 0, 90, &w.dna(), 1);
    block(&mut out, b"ENDB", 0, 0, &[], 0);
    out
}

#[test]
fn bone_action_is_opt_in_and_keeps_a_short_turn() {
    use kition_scene_model::Property;
    let bytes = bone_action_file(false);
    assert!(kition_scene_blend::read(&bytes).unwrap().imported.clips.is_empty());
    assert!(kition_scene_blend::read_with_action(&bytes, "Missing").is_err());
    let file = kition_scene_blend::read_with_action(&bytes, "Turn").unwrap();
    let mut scene = Scene::default();
    scene.animation.timeline.fps = 24.;
    kition_scene_blend::place(&mut scene, file).unwrap();
    let action = scene.animation.action("Turn").unwrap();
    let angle = |frame| action.value(Property::BoneRotation, 2, "Joint", frame).unwrap();
    assert!((angle(4.) - 180.).abs() < 0.001);
    assert!((angle(1.) - 168.5788).abs() < 0.001);
    assert!((angle(13.) - 191.4212).abs() < 0.001);
    assert!((action.value(Property::BoneLocation, 0, "Joint", 4.).unwrap() - 1.).abs() < 0.001);
    let rig = scene.object_named("Rig").unwrap();
    assert!(rig.nla.tracks[0].muted);
    let ObjectData::Armature(arm) = &rig.data else { panic!("missing rig") };
    assert_eq!(arm.bones[0].pose.rotation, kition_scene_model::glam::Vec3::ZERO);
}

#[test]
fn posed_growth_reads_the_emitter_option() {
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(n, _)| !matches!(*n, "Object" | "Mesh")).collect();
    let extra: &[Struct] = &[
        ("Object", &[("ID", "id"), ("int", "type"), ("void", "*data"), ("ListBase", "particlesystem")]),
        ("Mesh", &[("ID", "id"), ("int", "totvert"), ("int", "totedge"), ("int", "totpoly"), ("int", "totloop")]),
        ("ParticleSystem", &[("void", "*part")]),
        ("ParticleSettings", &[("int", "type"), ("int", "ren_as"), ("int", "totpart"), ("int", "use_modifier_stack")]),
    ];
    schema.extend_from_slice(extra);
    let w = Writer::with_structs(&schema);
    for enabled in [0, 1] {
        let mut bytes = sample()[..17].to_vec();
        block(&mut bytes, b"OB\0\0", w.sdna("Object"), 1, &[id("OBPatch"), ints(&[1]), pointers(&[2, 3, 3])].concat(), 1);
        block(&mut bytes, b"ME\0\0", w.sdna("Mesh"), 2, &[id("MEPatch"), ints(&[0, 0, 0, 0])].concat(), 1);
        block(&mut bytes, b"DATA", w.sdna("ParticleSystem"), 3, &pointers(&[4]), 1);
        block(&mut bytes, b"DATA", w.sdna("ParticleSettings"), 4, &ints(&[2, 6, 4, enabled]), 1);
        block(&mut bytes, b"DNA1", 0, 90, &w.dna(), 1);
        block(&mut bytes, b"ENDB", 0, 0, &[], 0);
        let scene = kition_scene_blend::read(&bytes).unwrap();
        assert_eq!(scene.coats[0].system.use_modifier_stack, enabled == 1);
    }
}

#[test]
fn bone_action_respects_the_bone_order_and_reads_each_layered_curve_once() {
    use kition_scene_model::glam::Mat4;
    let mut scene = Scene::empty();
    let file = kition_scene_blend::read_with_action(&bone_action_file(true), "Turn").unwrap();
    kition_scene_blend::place(&mut scene, file).unwrap();
    let action = scene.animation.action("Turn").unwrap();
    assert_eq!(action.channels.len(), 3);
    let expected = Mat4::from_rotation_y(0.8) * Mat4::from_rotation_x(0.4) * Mat4::from_rotation_z(0.7);
    assert!(action.matrix_at(5., Some("Joint")).abs_diff_eq(expected, 1e-5));
}

#[test]
fn corrective_smooth_imports_original_rest_and_group_settings() {
    use kition_scene_model::ModifierKind;
    // Keep the triangle and replace its modifier block and structure catalogue.
    let mut types = STRUCTS.to_vec();
    types.push((
        "CorrectiveSmoothModifierData",
        &[
            ("ModifierData", "modifier"),
            ("float", "lambda"),
            ("float", "scale"),
            ("short", "repeat"),
            ("short", "flag"),
            ("char", "smooth_type"),
            ("char", "rest_source"),
            ("char", "defgrp_name[64]"),
        ],
    ));
    let writer = Writer::with_structs(&types);
    let source = sample();
    let start = source.windows(4).position(|b| b == b"DATA").unwrap();
    let next = start + 32 + u64::from_le_bytes(source[start + 16..start + 24].try_into().unwrap()) as usize;
    let dna = source.windows(4).position(|b| b == b"DNA1").unwrap();
    for (flags, rest, expected) in [(1i16, 0, Some(true)), (3, 0, Some(false)), (1, 1, None), (4, 0, None)] {
        let mut bytes = source[..start].to_vec();
        let modifier = [
            pointers(&[0, 0]),
            ints(&[51, 1]),
            fixed("Joint", 64),
            floats(&[0.25, 1.0]),
            4i16.to_le_bytes().to_vec(),
            flags.to_le_bytes().to_vec(),
            vec![0, rest],
            fixed("Elbow", 64),
        ]
        .concat();
        block(&mut bytes, b"DATA", writer.sdna("CorrectiveSmoothModifierData"), 0x900, &modifier, 1);
        bytes.extend(&source[next..dna]);
        block(&mut bytes, b"DNA1", 0, 0x1, &writer.dna(), 1);
        block(&mut bytes, b"ENDB", 0, 0, &[], 0);
        let file = kition_scene_blend::read(&bytes).unwrap();
        let mods = &file.modifiers[1];
        if let Some(preserve_volume) = expected {
            assert_eq!(mods.len(), 1);
            assert_eq!(
                mods[0].kind,
                ModifierKind::Smooth { factor: 0.25, iterations: 4, preserve_volume, vertex_group: Some("Elbow".into()), invert_vertex_group: true }
            );
        } else {
            assert!(mods.is_empty());
        }
    }
}

/// An object that slides from 0 at frame 1 to 8 at frame 9, saved at `frame` of 1 to 40.
fn sliding_file(frame: i32) -> Vec<u8> {
    let mut schema: Vec<_> = STRUCTS.iter().copied().filter(|(name, _)| *name != "Object").collect();
    let extra: &[Struct] = &[
        ("Object", &[("ID", "id"), ("int", "type"), ("void", "*data"), ("void", "*adt")]),
        ("AnimData", &[("void", "*action")]),
        ("bAction", &[("ID", "id"), ("ListBase", "curves")]),
        ("FCurve", &[("void", "*next"), ("void", "*rna_path"), ("void", "*bezt"), ("int", "totvert"), ("int", "array_index")]),
        ("BezTriple", &[("float", "vec[3][3]"), ("int", "ipo")]),
        ("RenderData", &[("int", "sfra"), ("int", "efra"), ("int", "cfra"), ("float", "frs_sec"), ("float", "frs_sec_base")]),
        ("Scene", &[("RenderData", "r")]),
    ];
    schema.extend_from_slice(extra);
    let w = Writer::with_structs(&schema);
    let mut out = b"BLENDER17-01v0502".to_vec();
    block(&mut out, b"SC\0\0", w.sdna("Scene"), 1, &[ints(&[1, 40, frame]), floats(&[30., 1.])].concat(), 1);
    block(&mut out, b"OB\0\0", w.sdna("Object"), 2, &[id("OBSled"), ints(&[0]), pointers(&[0, 3])].concat(), 1);
    block(&mut out, b"DATA", w.sdna("AnimData"), 3, &pointers(&[4]), 1);
    block(&mut out, b"AC\0\0", w.sdna("bAction"), 4, &[id("ACSlide"), pointers(&[5, 5])].concat(), 1);
    block(&mut out, b"DATA", w.sdna("FCurve"), 5, &[pointers(&[0, 6, 7]), ints(&[2, 0])].concat(), 1);
    block(&mut out, b"DATA", w.sdna("raw_data"), 6, b"location\0", 1);
    let keys = [floats(&[1., 0., 0., 1., 0., 0., 1., 0., 0.]), ints(&[1]), floats(&[9., 8., 0., 9., 8., 0., 9., 8., 0.]), ints(&[1])].concat();
    block(&mut out, b"DATA", w.sdna("BezTriple"), 7, &keys, 2);
    block(&mut out, b"DNA1", 0, 90, &w.dna(), 1);
    block(&mut out, b"ENDB", 0, 0, &[], 0);
    out
}

#[test]
fn an_empty_scene_takes_the_files_frames_and_stands_where_it_was_saved() {
    use kition_scene_model::Timeline;
    for (frame, x) in [(1, 0.0), (4, 3.0), (9, 8.0), (30, 8.0)] {
        let mut scene = Scene::empty();
        kition_scene_blend::place(&mut scene, kition_scene_blend::read(&sliding_file(frame)).unwrap()).unwrap();
        assert_eq!(scene.animation.timeline, Timeline { start: 1, end: 40, fps: 30.0, frame });
        let sled = scene.object_named("Sled").unwrap();
        assert!((sled.location.x - x).abs() < 1e-4, "frame {frame}: {}", sled.location.x);
        let keys: Vec<f32> = scene.animation.channels[0].keys.iter().map(|key| key.frame).collect();
        assert!((keys[0] - 1.0).abs() < 1e-4 && (keys[1] - 9.0).abs() < 1e-4, "{keys:?}");
    }
}

#[test]
fn a_scene_with_objects_keeps_its_own_frames() {
    let mut scene = Scene::empty();
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&sliding_file(4)).unwrap()).unwrap();
    scene.animation.timeline.fps = 24.0;
    let before = scene.animation.timeline;
    kition_scene_blend::place(&mut scene, kition_scene_blend::read(&sliding_file(30)).unwrap()).unwrap();
    assert_eq!(scene.animation.timeline, before);
}
