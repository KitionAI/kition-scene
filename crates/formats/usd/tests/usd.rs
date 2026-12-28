//! USDA written and read back, stage conventions (up axis, units, transform ops), packages,
//! and damaged or hostile files, which are refused with an error and never a panic.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::Imported;
use kition_scene_model::glam::Vec3;
use kition_scene_model::{ObjectData, Scene, SceneError};

fn placed(imported: Imported) -> Scene {
    let mut scene = Scene::empty();
    kition_scene_exchange::place(&mut scene, imported).unwrap();
    scene
}

fn by_name<'a>(scene: &'a Scene, name: &str) -> &'a kition_scene_model::Object {
    scene.objects.iter().find(|object| object.name == name).unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn the_starter_scene_reads_back() {
    let scene = Scene::starter();
    let text = kition_scene_usd::write(&scene, None).unwrap();
    let back = placed(kition_scene_usd::read(&text).unwrap());
    assert_eq!(back.objects.len(), scene.objects.len());
    for object in &scene.objects {
        let other = by_name(&back, &object.name);
        assert_eq!(object.data.kind(), other.data.kind());
        let (a, b) = (scene.world_matrix(object.id).unwrap(), back.world_matrix(other.id).unwrap());
        assert!(a.abs_diff_eq(b, 1e-4), "{}: {a} {b}", object.name);
        if let (ObjectData::Mesh(a), ObjectData::Mesh(b)) = (&object.data, &other.data) {
            assert_eq!(a.faces, b.faces);
            assert_eq!(a.smooth, b.smooth);
        }
    }
}

#[test]
fn reads_y_up_centimetres_and_every_transform_op() {
    let file = br#"#usda 1.0
(
    metersPerUnit = 0.01
    upAxis = "Y"
    timeCodesPerSecond = 30
)
def Xform "World"
{
    def Xform "Moved"
    {
        double3 xformOp:translate = (0, 100, 0)
        float xformOp:rotateY = 90
        float3 xformOp:scale = (2, 2, 2)
        uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:rotateY", "xformOp:scale"]
    }
    def Xform "Matrix"
    {
        matrix4d xformOp:transform = ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (300, 0, 0, 1) )
        double3 xformOp:translate:pivot = (0, 0, 50)
        uniform token[] xformOpOrder = ["xformOp:transform", "xformOp:translate:pivot", "!invert!xformOp:translate:pivot"]
    }
    def Xform "Animated"
    {
        double3 xformOp:translate.timeSamples = {
            0: (0, 0, 0),
            30: (100, 0, 0),
        }
        quatf xformOp:orient = (0.70710677, 0, 0.70710677, 0)
        uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:orient"]
    }
    def Mesh "Triangle" (
        prepend apiSchemas = ["MaterialBindingAPI"]
    )
    {
        int[] faceVertexCounts = [3, 2]
        int[] faceVertexIndices = [0, 1, 2, 2, 0]
        point3f[] points = [(0, 0, 0), (100, 0, 0), (0, 100, 0)]
        uniform token orientation = "leftHanded"
        texCoord2f[] primvars:uv = [(0, 0), (1, 0), (0, 1)] (
            interpolation = "vertex"
        )
        rel material:binding = </World/Looks/Red>
    }
    def Scope "Looks"
    {
        def Material "Red"
        {
            token outputs:surface.connect = </World/Looks/Red/Surface.outputs:surface>
            def Shader "Surface"
            {
                uniform token info:id = "UsdPreviewSurface"
                color3f inputs:diffuseColor = (1, 0, 0)
                float inputs:roughness = 0.25
                token outputs:surface
            }
        }
    }
}
"#;
    let imported = kition_scene_usd::read(file).unwrap();
    let scene = placed(imported.clone());
    // "World" is a transform of its own (not the default prim), so it is kept as an empty.
    let moved = by_name(&scene, "Moved");
    let world = scene.world_matrix(moved.id).unwrap();
    assert!(world.w_axis.truncate().abs_diff_eq(Vec3::new(0.0, 0.0, 1.0), 1e-5), "{world}");
    assert!((world.x_axis.length() - 0.02).abs() < 1e-5, "centimetres scale the root: {world}");
    let matrix = by_name(&scene, "Matrix");
    assert!(scene.world_matrix(matrix.id).unwrap().w_axis.truncate().abs_diff_eq(Vec3::new(3.0, 0.0, 0.0), 1e-5));
    // Time codes at 30 per second: the move takes a second (in the parent's centimetres).
    let animated = imported.objects.iter().position(|object| object.name == "Animated").unwrap();
    let keys: Vec<_> = imported.animation.iter().filter(|channel| channel.object == animated).collect();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].keys.last().unwrap().0, 1.0);
    assert!((keys[0].keys.last().unwrap().1 - 100.0).abs() < 1e-3);
    let triangle = by_name(&scene, "Triangle");
    let ObjectData::Mesh(mesh) = &triangle.data else { panic!("not a mesh") };
    assert_eq!(mesh.faces, vec![vec![2, 1, 0]]);
    assert_eq!(mesh.loose_edges, vec![[0, 2]]);
    assert_eq!(mesh.uvs[0][0].y, 1.0);
    let material = scene.material(triangle.material.unwrap()).unwrap();
    assert_eq!(material.base_color[0..3], [1.0, 0.0, 0.0]);
    assert_eq!(material.roughness, 0.25);
}

#[test]
fn binary_crate_headers_are_checked() {
    // A version older than the reader knows.
    let mut file = b"PXR-USDC".to_vec();
    file.extend_from_slice(&[0; 80]);
    assert!(matches!(kition_scene_usd::read(&file), Err(SceneError::Unsupported(_))));
    // A current version whose table of contents points past the file, or holds absurd counts.
    let mut header = b"PXR-USDC".to_vec();
    header.extend_from_slice(&[0, 8, 0, 0, 0, 0, 0, 0]);
    let mut past = header.clone();
    past.extend_from_slice(&u64::MAX.to_le_bytes());
    past.extend_from_slice(&[0; 64]);
    assert!(matches!(kition_scene_usd::read(&past), Err(SceneError::InvalidFile(_))));
    let mut huge = header.clone();
    huge.extend_from_slice(&88u64.to_le_bytes());
    huge.extend_from_slice(&[0; 64]);
    huge.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(kition_scene_usd::read(&huge), Err(SceneError::InvalidFile(_))));
    // A section whose span passes the file's end.
    let mut section = header.clone();
    section.extend_from_slice(&88u64.to_le_bytes());
    section.extend_from_slice(&[0; 64]);
    section.extend_from_slice(&1u64.to_le_bytes());
    section.extend_from_slice(b"TOKENS\0\0\0\0\0\0\0\0\0\0");
    section.extend_from_slice(&0u64.to_le_bytes());
    section.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(kition_scene_usd::read(&section), Err(SceneError::InvalidFile(_))));
}

/// A stored (uncompressed) zip holding `name`.
fn package(name: &str, data: &[u8]) -> Vec<u8> {
    let mut zip = b"PK\x03\x04".to_vec();
    zip.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(name.as_bytes());
    zip.extend_from_slice(data);
    zip
}

#[test]
fn packages_are_read_through_their_first_layer() {
    let text = kition_scene_usd::write(&Scene::starter(), None).unwrap();
    let scene = placed(kition_scene_usd::read(&package("scene.usda", &text)).unwrap());
    assert_eq!(scene.objects.len(), 3);
    assert!(kition_scene_usd::read(&package("texture.png", &text)).is_err());
    // A package inside a package is not opened.
    assert!(kition_scene_usd::read(&package("a.usd", &package("b.usda", &text))).is_err());
}

#[test]
fn damaged_files_never_panic() {
    let text = kition_scene_usd::write(&Scene::starter(), None).unwrap();
    for end in (0..text.len()).step_by(3) {
        let _ = kition_scene_usd::read(&text[..end]);
    }
    let alphabet = b"0123456789-.,:()[]{}<>@\"'=#aZ \n";
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..3000 {
        let mut damaged = text.clone();
        for _ in 0..1 + (state % 3) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let at = (state % damaged.len() as u64) as usize;
            damaged[at] = alphabet[((state >> 40) % alphabet.len() as u64) as usize];
        }
        let _ = kition_scene_usd::read(&damaged);
    }
}

#[test]
fn hostile_meshes_are_refused() {
    let mesh = |body: &str| format!("#usda 1.0\ndef Mesh \"m\" {{\n{body}\n}}\n");
    let cases = [
        // A corner past the points.
        "int[] faceVertexCounts = [3]\nint[] faceVertexIndices = [0, 1, 7]\npoint3f[] points = [(0,0,0), (1,0,0), (0,1,0)]",
        // Faces that need more corners than there are.
        "int[] faceVertexCounts = [3, 4000000000]\nint[] faceVertexIndices = [0, 1, 2]\npoint3f[] points = [(0,0,0), (1,0,0), (0,1,0)]",
        // A negative face size and index.
        "int[] faceVertexCounts = [-3]\nint[] faceVertexIndices = [0, 1, 2]\npoint3f[] points = [(0,0,0), (1,0,0), (0,1,0)]",
        "int[] faceVertexCounts = [3]\nint[] faceVertexIndices = [0, 1, -2]\npoint3f[] points = [(0,0,0), (1,0,0), (0,1,0)]",
        // A point that is not a number.
        "int[] faceVertexCounts = [3]\nint[] faceVertexIndices = [0, 1, 2]\npoint3f[] points = [(0,0,0), (1,0,0), (0,inf,0)]",
    ];
    for case in cases {
        assert!(kition_scene_usd::read(mesh(case).as_bytes()).is_err(), "{case}");
    }
    // Deep nesting of prims and values.
    let deep = format!("#usda 1.0\n{}{}", "def Xform \"a\" {\n".repeat(400), "}\n".repeat(400));
    assert!(kition_scene_usd::read(deep.as_bytes()).is_err());
    // Bad UVs, normals, materials, and transform ops are ignored rather than refused.
    let lenient = mesh(
        "int[] faceVertexCounts = [3]\nint[] faceVertexIndices = [0, 1, 2]\npoint3f[] points = [(0,0,0), (1,0,0), (0,1,0)]\n\
         texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"faceVarying\")\nint[] primvars:st:indices = [5, -1, 9]\n\
         normal3f[] normals = [(0, 0)]\nrel material:binding = </nowhere>\n\
         float3 xformOp:rotateXYZ = (1)\nmatrix4d xformOp:transform = ((1, 2))\nuniform token[] xformOpOrder = [\"xformOp:rotateXYZ\", \"xformOp:transform\", \"xformOp:\", \"bad\"]",
    );
    let scene = placed(kition_scene_usd::read(lenient.as_bytes()).unwrap());
    assert_eq!(scene.objects.len(), 1);
}

#[test]
fn skeletons_skins_and_blend_shapes_read_back() {
    use kition_scene_model::armature::{Armature, Bone, bind};
    use kition_scene_model::{Fill, Modifier, ModifierKind, Primitive, Property, ShapeKey};
    let mut scene = Scene::empty();
    let mut column = Primitive::Cylinder { vertices: 8, radius: 0.3, depth: 2.0, fill: Fill::Ngon }.build().unwrap();
    for point in &mut column.positions {
        point.z += 1.0;
    }
    let mut rig = Armature { bones: vec![Bone::new("Lower", Vec3::ZERO, Vec3::Z), Bone::new("Upper", Vec3::Z, Vec3::Z * 2.0)] };
    rig.bones[1].parent = Some("Lower".into());
    rig.bones[1].connected = true;
    let rig = scene.add_object("Rig", ObjectData::Armature(rig));
    let wide = column.positions.iter().map(|point| Vec3::new(point.x, point.y, 0.0) * 0.5).collect();
    column.shape_keys.push(ShapeKey { name: "Wide".into(), offsets: wide, value: 0.0 });
    let body = scene.add_object("Column", ObjectData::mesh(column));
    bind(&mut scene, body, rig, false).unwrap();
    scene.object_mut(body).unwrap().modifiers.push(Modifier {
        key: None,
        name: "Armature".into(),
        enabled: true,
        kind: ModifierKind::Armature { object: Some(rig), preserve_volume: false, deform: Default::default() },
    });
    let flat = Primitive::Plane { size: 1.0 }.build().unwrap();
    let mut flag = flat.clone();
    flag.shape_keys.push(ShapeKey { name: "Lift".into(), offsets: flat.positions.iter().map(|point| Vec3::Z * point.x).collect(), value: 0.2 });
    let flag = scene.add_object("Flag", ObjectData::mesh(flag));
    scene.insert_key_at(body, Property::ShapeKey, "Wide", 1.0).unwrap();
    scene.insert_key_at(rig, Property::BoneRotation, "Upper", 1.0).unwrap();
    scene.insert_key_at(flag, Property::ShapeKey, "Lift", 1.0).unwrap();
    for (key, value) in kition_scene_model::armature::armature_mut(&mut scene, rig).unwrap().bones.iter_mut().zip([0.0, 40.107044]) {
        key.pose.rotation.x = value;
    }
    if let ObjectData::Mesh(mesh) = &mut scene.object_mut(body).unwrap().data {
        mesh.shape_keys[0].value = 1.0;
    }
    if let ObjectData::Mesh(mesh) = &mut scene.object_mut(flag).unwrap().data {
        mesh.shape_keys[0].value = 0.9;
    }
    scene.insert_key_at(body, Property::ShapeKey, "Wide", 11.0).unwrap();
    scene.insert_key_at(rig, Property::BoneRotation, "Upper", 11.0).unwrap();
    scene.insert_key_at(flag, Property::ShapeKey, "Lift", 11.0).unwrap();

    let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, None).unwrap()).unwrap());
    assert!(matches!(by_name(&back, "Rig").data, ObjectData::Armature(_)));
    for frame in [1.0, 4.0, 11.0] {
        let (a, b) = (scene.at_frame(frame), back.at_frame(frame));
        for name in ["Column", "Flag"] {
            let (one, other) = (by_name(&a, name), by_name(&b, name));
            let (one_world, other_world) = (a.world_matrix(one.id).unwrap(), b.world_matrix(other.id).unwrap());
            let mine = one.evaluated_mesh(&a).unwrap();
            let theirs = other.evaluated_mesh(&b).unwrap();
            assert_eq!(mine.positions.len(), theirs.positions.len());
            for (p, q) in mine.positions.iter().zip(&theirs.positions) {
                let (p, q) = (one_world.transform_point3(*p), other_world.transform_point3(*q));
                assert!(p.distance(q) < 2e-3, "{name} at frame {frame}: {p} and {q}");
            }
        }
    }
}

/// A stage with a mesh of two parts, one with a material of its own, and a picture beside the file.
const PARTS: &str = r#"#usda 1.0
(
    metersPerUnit = 1
    upAxis = "Z"
)

def Mesh "Chair"
{
    int[] faceVertexCounts = [3, 3]
    int[] faceVertexIndices = [0, 1, 2, 0, 2, 3]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
    rel material:binding = </Wood>

    def GeomSubset "Back"
    {
        uniform token elementType = "face"
        int[] indices = [0]
        rel material:binding = </Wood>
    }

    def GeomSubset "Seat"
    {
        uniform token elementType = "face"
        int[] indices = [1]
        rel material:binding = </Steel>
    }
}

def Material "Wood"
{
    token outputs:surface.connect = </Wood/Surface.outputs:surface>

    def Shader "Surface"
    {
        uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor.connect = </Wood/Grain.outputs:rgb>
        token outputs:surface
    }

    def Shader "Grain"
    {
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @./textures/grain.png@
        float3 outputs:rgb
    }
}

def Material "Steel"
{
}
"#;

#[test]
fn what_a_stage_shows_and_the_scene_does_not_is_said() {
    let imported = kition_scene_usd::read(PARTS.as_bytes()).unwrap();
    assert_eq!(
        imported.left_out.said().unwrap(),
        "Pictures left out, so what they cover shows its plain colour: grain.png (it is not in the file). An object here has one material, so all its \
         faces show the same: Chair shows Wood, not Steel. To keep them, give the faces of each material an object of their own in the file."
    );
    let whole = kition_scene_usd::write(&placed(imported), None).unwrap();
    assert_eq!(kition_scene_usd::read(&whole).unwrap().left_out.said(), None);
    // A part with no face of the mesh, or one of its points, takes no material from a face.
    let seat = "int[] indices = [1]";
    for (from, to) in [(seat, "int[] indices = []"), (seat, "int[] indices = [2, -1]"), ("\"face\"", "\"point\"")] {
        let said = kition_scene_usd::read(PARTS.replace(from, to).as_bytes()).unwrap().left_out.said().unwrap();
        assert!(said.contains("grain.png") && !said.contains("Steel"), "{to}: {said}");
    }
}

/// A face of two corners comes in as an edge: a part of the mesh with a material of its own may hold
/// edges, faces or both, and what the import says names those that came in.
#[test]
fn the_material_of_a_part_of_edges_is_said() {
    let said = |sizes: &str, corners: &str, part: &str| {
        let mut stage = PARTS.to_string();
        for (from, to) in [("[3, 3]", sizes), ("[0, 1, 2, 0, 2, 3]", corners), ("int[] indices = [1]", part)] {
            assert_eq!(stage.matches(from).count(), 1, "{from}");
            stage = stage.replace(from, to);
        }
        let said = kition_scene_usd::read(stage.as_bytes()).unwrap().left_out.said().unwrap();
        said.strip_prefix("Pictures left out, so what they cover shows its plain colour: grain.png (it is not in the file).").unwrap().to_string()
    };
    let sentence = |so: &str, parts: &str| {
        format!(
            " An object here has one material, so {so}: Chair shows Wood, not Steel. To keep them, give the {parts} of each material an object of \
             their own in the file."
        )
    };
    let part = "int[] indices = [1]";
    assert_eq!(said("[3, 2]", "[0, 1, 2, 0, 3]", part), sentence("its edges without a face show that of its faces", "edges"));
    let two = "int[] indices = [1, 2]";
    assert_eq!(said("[3, 3, 2]", "[0, 1, 2, 0, 2, 3, 0, 3]", two), sentence("all its faces and edges show the same", "faces and edges"));
    assert_eq!(said("[2, 2]", "[0, 1, 2, 3]", part), sentence("all its edges show the same", "edges"));
    assert_eq!(said("[3, 2]", "[0, 1, 2, 3, 3]", part), "", "an edge without a length");
    assert_eq!(said("[3, 3]", "[0, 1, 2, 0, 3, 3]", part), "", "a face without an area");
}

#[test]
fn distinct_skel_names_keep_a_child_on_the_second_joint() {
    use kition_scene_model::armature::{Armature, Bone};
    let mut scene = Scene::empty();
    let first = Bone::new("Arm.L", Vec3::ZERO, Vec3::Z);
    let second = Bone::new("Arm_L", Vec3::X, Vec3::X + Vec3::Z);
    let mut child = Bone::new("Hand", second.tail, second.tail + Vec3::Z);
    child.parent = Some(second.name.clone());
    scene.add_object("Rig", ObjectData::Armature(Armature { bones: vec![first, second, child] }));
    for bytes in [kition_scene_usd::write(&scene, None).unwrap(), kition_scene_usd::write_binary(&scene, None).unwrap()] {
        let back = placed(kition_scene_usd::read(&bytes).unwrap());
        let ObjectData::Armature(rig) = &by_name(&back, "Rig").data else { panic!() };
        assert_eq!(rig.bones[2].parent.as_deref(), Some(rig.bones[1].name.as_str()), "the hand belongs to the second arm");
    }
}

#[test]
fn distinct_skel_names_keep_blend_shape_offsets_and_weights() {
    use kition_scene_model::{Primitive, ShapeKey};
    let mut scene = Scene::empty();
    let mut mesh = Primitive::Plane { size: 1.0 }.build().unwrap();
    for (name, offset, value) in [("Smile.L", Vec3::X, 0.25), ("Smile_L", Vec3::Y, 0.75), ("Smile_L_1", Vec3::Z, 0.5)] {
        mesh.shape_keys.push(ShapeKey { name: name.into(), offsets: vec![offset; mesh.positions.len()], value });
    }
    scene.add_object("Face", ObjectData::mesh(mesh));
    let text = kition_scene_usd::write(&scene, None).unwrap();
    let layer = std::str::from_utf8(&text).unwrap();
    let prims: std::collections::BTreeSet<_> = layer.lines().filter_map(|line| line.trim().strip_prefix("def BlendShape ")).collect();
    assert_eq!(prims.len(), 3, "each blend shape needs a distinct target");
    for bytes in [text, kition_scene_usd::write_binary(&scene, None).unwrap()] {
        let back = placed(kition_scene_usd::read(&bytes).unwrap());
        let keys = &by_name(&back, "Face").mesh().unwrap().shape_keys;
        assert_eq!(keys.len(), 3);
        for (key, (offset, value)) in keys.iter().zip([(Vec3::X, 0.25), (Vec3::Y, 0.75), (Vec3::Z, 0.5)]) {
            assert_eq!(key.offsets[0], offset);
            assert!((key.value - value).abs() < 1e-6);
        }
    }
}

#[test]
fn distinct_skel_names_keep_weights_separate_across_meshes_on_one_rig() {
    use kition_scene_model::armature::{Armature, Bone};
    use kition_scene_model::{Modifier, ModifierKind, Primitive, ShapeKey};
    let mut scene = Scene::empty();
    let armature = Armature { bones: vec![Bone::new("Root", Vec3::ZERO, Vec3::Z)] };
    let rig = scene.add_object("Rig", ObjectData::Armature(armature));
    let eyes = [("Left", 0.25), ("Right", 0.75)];
    for (name, value) in eyes {
        let mut mesh = Primitive::Plane { size: 1.0 }.build().unwrap();
        mesh.shape_keys.push(ShapeKey { name: "Blink".into(), offsets: vec![Vec3::Z; mesh.positions.len()], value });
        let id = scene.add_object(name, ObjectData::mesh(mesh));
        scene.object_mut(id).unwrap().modifiers.push(Modifier {
            key: None,
            name: "Armature".into(),
            enabled: true,
            kind: ModifierKind::Armature { object: Some(rig), preserve_volume: false, deform: Default::default() },
        });
    }
    for bytes in [kition_scene_usd::write(&scene, None).unwrap(), kition_scene_usd::write_binary(&scene, None).unwrap()] {
        let back = placed(kition_scene_usd::read(&bytes).unwrap());
        for (name, expected) in eyes {
            let key = &by_name(&back, name).mesh().unwrap().shape_keys[0];
            assert!((key.value - expected).abs() < 1e-6, "sharing a rig must not link the blink weights");
        }
    }
}

/// A layer holds no modifiers: the mesh goes out as they leave it and its shape key goes on playing.
#[test]
fn a_shape_key_plays_on_under_a_modifier() {
    use kition_scene_model::{Modifier, ModifierKind, Primitive, Property, ShapeKey};
    let mut scene = Scene::empty();
    let mut mesh = Primitive::Plane { size: 2.0 }.build().unwrap();
    let mut offsets = vec![Vec3::ZERO; mesh.positions.len()];
    offsets[0] = Vec3::Z;
    mesh.shape_keys.push(ShapeKey { name: "Corner".into(), offsets, value: 0.0 });
    let id = scene.add_object("Sheet", ObjectData::mesh(mesh));
    scene.object_mut(id).unwrap().modifiers.push(Modifier::new(ModifierKind::Subdivision { levels: 2 }));
    scene.insert_key_at(id, Property::ShapeKey, "Corner", 1.0).unwrap();
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
    scene.insert_key_at(id, Property::ShapeKey, "Corner", 11.0).unwrap();
    scene.go_to_frame(1.0);
    let highest = |scene: &Scene, frame: f32| {
        let at = scene.at_frame(frame);
        let positions = by_name(&at, "Sheet").evaluated_mesh(&at).unwrap().positions;
        (positions.len(), positions.iter().map(|point| point.z).fold(f32::MIN, f32::max))
    };
    assert!(highest(&scene, 11.0).1 > 0.4, "the key does something");
    for bytes in [kition_scene_usd::write(&scene, None).unwrap(), kition_scene_usd::write_binary(&scene, None).unwrap()] {
        let back = placed(kition_scene_usd::read(&bytes).unwrap());
        assert_eq!(by_name(&back, "Sheet").mesh().unwrap().shape_keys.len(), 1);
        for frame in [1.0, 11.0] {
            let (want, got) = (highest(&scene, frame), highest(&back, frame));
            assert!(want.0 == got.0 && (want.1 - got.1).abs() < 1e-4, "frame {frame}: {got:?} is not {want:?}");
        }
    }
}

/// The keys and layers of an object that is not written do not keep a chosen one from moving.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_the_chosen_object_moving() {
    use kition_scene_model::fmodifier::{FModifier, FModifierKind};
    use kition_scene_model::{Primitive, Property};
    let mut scene = Scene::empty();
    let mut plane = |name: &str| scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let (chosen, other) = (plane("Chosen"), plane("Other"));
    for (id, frame) in [(chosen, 1.0), (chosen, 10.0), (other, 1.0), (other, 200_000.0)] {
        scene.object_mut(id).unwrap().location.x = frame;
        scene.insert_key(id, Property::Location, frame).unwrap();
    }
    for layered in [false, true] {
        for channel in scene.animation.channels.iter_mut().filter(|_| layered) {
            channel.modifiers.push(FModifier::new(FModifierKind::new("cycles").unwrap()));
        }
        let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, Some(&[chosen])).unwrap()).unwrap());
        for frame in [1.0, 10.0] {
            let at = back.at_frame(frame);
            let x = by_name(&at, "Chosen").location.x;
            assert!((x - frame).abs() < 1e-3, "layered {layered}, frame {frame}: {x}");
        }
    }
}

/// An object that only follows a moving one by a constraint moves; one whose constraint is off has no
/// samples.
#[test]
fn what_only_follows_by_a_constraint_moves() {
    use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, TrackAxis};
    use kition_scene_model::{Primitive, Property};
    let mut scene = Scene::empty();
    let mut plane = |name: &str| scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let (goal, led, still) = (plane("Goal"), plane("Led"), plane("Still"));
    for (frame, x) in [(1.0, 0.0), (11.0, 10.0)] {
        scene.object_mut(goal).unwrap().location = Vec3::new(x, 3.0, 0.0);
        scene.insert_key(goal, Property::Location, frame).unwrap();
    }
    scene.go_to_frame(1.0);
    for (id, enabled) in [(led, true), (still, false)] {
        let kind = ConstraintKind::DampedTrack { target: Some(Target { object: goal, bone: None }), track_axis: TrackAxis::Y };
        scene.object_mut(id).unwrap().constraints.push(Constraint { enabled, ..Constraint::new(kind) });
    }
    let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, None).unwrap()).unwrap());
    let ahead = |scene: &Scene, name: &str, frame: f32| {
        let at = scene.at_frame(frame);
        at.world_matrix(by_name(&at, name).id).unwrap().transform_vector3(Vec3::Y).normalize()
    };
    for name in ["Led", "Still"] {
        for frame in [1.0, 6.0, 11.0] {
            let (ours, theirs) = (ahead(&scene, name, frame), ahead(&back, name, frame));
            assert!(ours.abs_diff_eq(theirs, 2e-3), "{name} at {frame}: {ours} and {theirs}");
        }
    }
    assert!(ahead(&back, "Led", 1.0).distance(ahead(&back, "Led", 11.0)) > 0.1);
    let still = by_name(&back, "Still").id;
    assert!(!back.animation.channels.iter().any(|channel| channel.target == still));
}

/// The same after a body that has no keys and moves in a simulation, and the body itself.
#[test]
fn what_only_follows_by_a_constraint_moves_after_a_simulated_body() {
    use kition_scene_model::Primitive;
    use kition_scene_model::constraints::{Constraint, ConstraintKind, Target, TrackAxis};
    use kition_scene_model::glam::Quat;
    use kition_scene_model::physics::{Baked, BodyTrack, PhysicsCache};
    let mut scene = Scene::empty();
    let mut plane = |name: &str| scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let (goal, led) = (plane("Goal"), plane("Led"));
    let kind = ConstraintKind::DampedTrack { target: Some(Target { object: goal, bone: None }), track_axis: TrackAxis::Y };
    scene.object_mut(led).unwrap().constraints.push(Constraint::new(kind));
    scene.object_mut(goal).unwrap().location = Vec3::new(0.0, 3.0, 0.0);
    let frames: Vec<_> = (0..11).map(|step| (Vec3::new(step as f32, 3.0, 0.0), Quat::IDENTITY)).collect();
    let bodies = [(goal, BodyTrack { scale: Vec3::ONE, frames })].into_iter().collect();
    let baked = Baked { start: 1, frames: 11, bodies, ..Baked::default() };
    scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
    let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, None).unwrap()).unwrap());
    let world = |scene: &Scene, name: &str, frame: f32| {
        let at = scene.at_frame(frame);
        at.world_matrix(by_name(&at, name).id).unwrap()
    };
    for name in ["Goal", "Led"] {
        for frame in [1.0, 6.0, 11.0] {
            let (ours, theirs) = (world(&scene, name, frame), world(&back, name, frame));
            assert!(ours.abs_diff_eq(theirs, 2e-3), "{name} at {frame}: {ours} and {theirs}");
        }
        assert!(!world(&back, name, 1.0).abs_diff_eq(world(&back, name, 11.0), 0.1), "{name}");
    }
}

/// One object with keys far from the frames of a simulation that moves another: both move, each over
/// its own frames.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_far_keys_and_a_simulation_moving() {
    use kition_scene_model::glam::Quat;
    use kition_scene_model::physics::{Baked, BodyTrack, PhysicsCache};
    use kition_scene_model::{Primitive, Property};
    let mut scene = Scene::empty();
    let mut plane = |name: &str| scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let (keyed, body) = (plane("Keyed"), plane("Body"));
    // A short way: so far out a frame number is exact to a sixtieth of a frame only.
    for (frame, x) in [(200_000.0, 0.0), (200_010.0, 1.0)] {
        scene.object_mut(keyed).unwrap().location.x = x;
        scene.insert_key(keyed, Property::Location, frame).unwrap();
    }
    let frames: Vec<_> = (0..11).map(|step| (Vec3::new(step as f32, 3.0, 0.0), Quat::IDENTITY)).collect();
    let bodies = [(body, BodyTrack { scale: Vec3::ONE, frames })].into_iter().collect();
    let baked = Baked { start: 1, frames: 11, bodies, ..Baked::default() };
    scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
    // The body alone, too: keys that are not written do not matter to it.
    for (only, name, from) in [(None, "Keyed", 200_000.0), (None, "Body", 1.0), (Some(&[body][..]), "Body", 1.0)] {
        let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, only).unwrap()).unwrap());
        for step in [0.0, 5.0, 10.0] {
            let at = back.at_frame(from + step);
            let x = by_name(&at, name).location.x;
            let ours = scene.at_frame(from + step).world_matrix(by_name(&scene, name).id).unwrap().w_axis.x;
            assert!((x - ours).abs() < 1e-2, "{name} at {}: {x}, not {ours}", from + step);
        }
    }
}

/// A child with keys far from the simulation that moves its parent keeps its own motion beside it.
#[test]
fn an_animation_with_too_many_frames_elsewhere_leaves_the_child_of_a_simulated_body_moving() {
    use kition_scene_model::glam::Quat;
    use kition_scene_model::physics::{Baked, BodyTrack, PhysicsCache};
    use kition_scene_model::{Primitive, Property};
    let mut scene = Scene::empty();
    let mut plane = |name: &str| scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 2.0 }.build().unwrap()));
    let (child, body) = (plane("Child"), plane("Body"));
    scene.object_mut(child).unwrap().parent = Some(body);
    for (frame, x) in [(200_000.0, 0.0), (200_010.0, 1.0)] {
        scene.object_mut(child).unwrap().location.x = x;
        scene.insert_key(child, Property::Location, frame).unwrap();
    }
    let frames: Vec<_> = (0..11).map(|step| (Vec3::new(step as f32, 3.0, 0.0), Quat::IDENTITY)).collect();
    let bodies = [(body, BodyTrack { scale: Vec3::ONE, frames })].into_iter().collect();
    let baked = Baked { start: 1, frames: 11, bodies, ..Baked::default() };
    scene.physics_cache = PhysicsCache { baked: Some(std::sync::Arc::new(baked)), frame: Some(1.0), current: true };
    let back = placed(kition_scene_usd::read(&kition_scene_usd::write(&scene, None).unwrap()).unwrap());
    for (name, frame, x) in [("Child", 200_000.0, 0.0), ("Child", 200_010.0, 1.0), ("Body", 1.0, 0.0), ("Body", 11.0, 10.0)] {
        let at = back.at_frame(frame);
        assert!((by_name(&at, name).location.x - x).abs() < 1e-2, "{name} at {frame}: {}", by_name(&at, name).location.x);
    }
}

/// Pictures of one grey point, and one of eight by eight.
const BRICKS: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00:~\x9bU\x00\x00\x00\x0a\
      IDATx\xdac\x88\x02\x00\x00\x5c\x00[u<,\xd7\x00\x00\x00\x00IEND\xaeB`\x82";
const PACKED: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00:~\x9bU\x00\x00\x00\x0a\
      IDATx\xdac8\x01\x00\x00\xca\x00\xc94B'\xf3\x00\x00\x00\x00IEND\xaeB`\x82";
const BUMPS: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xdb\x00C\x00\x10\x0b\x0c\x0e\x0c\x0a\x10\x0e\
      \x0d\x0e\x12\x11\x10\x13\x18(\x1a\x18\x16\x16\x181#%\x1d(:3=<9387@H\x5cN@DWE78PmQW_bghg>Mqypdx\x5cegc\xff\xc0\x00\x0b\
      \x08\x00\x08\x00\x08\x01\x01\x11\x00\xff\xc4\x00\x14\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
      \x00\x05\xff\xc4\x00\x14\x10\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xff\xda\x00\x08\x01\
      \x01\x00\x00?\x001\xff\xd9";

#[test]
fn packages_carry_their_materials_images() {
    let mut scene = Scene::starter();
    let base = scene.add_image(kition_scene_model::Image::new("Bricks.png", BRICKS.to_vec()).unwrap());
    let packed = scene.add_image(kition_scene_model::Image::new("Packed.png", PACKED.to_vec()).unwrap());
    let normal = scene.add_image(kition_scene_model::Image::new("Bumps.jpg", BUMPS.to_vec()).unwrap());
    let cube = scene.objects.iter().find(|object| object.name == "Cube").unwrap().id;
    let material = scene.object(cube).unwrap().material.unwrap();
    let material = scene.materials.iter_mut().find(|other| other.id == material).unwrap();
    material.base_color = [0.5, 0.25, 1.0, 1.0];
    material.metallic = 0.6;
    material.roughness = 0.3;
    material.normal_strength = 0.5;
    material.base_color_texture = Some(base.clone());
    material.metallic_roughness_texture = Some(packed.clone());
    material.normal_texture = Some(normal.clone());
    let package = kition_scene_usd::write_package(&scene, None).unwrap();
    let back = placed(kition_scene_usd::read(&package).unwrap());
    let material = back.material(by_name(&back, "Cube").material.unwrap()).unwrap();
    assert_eq!(material.base_color_texture.as_deref(), Some(base.as_str()));
    assert_eq!(material.metallic_roughness_texture.as_deref(), Some(packed.as_str()));
    assert_eq!(material.normal_texture.as_deref(), Some(normal.as_str()));
    assert!((material.base_color[1] - 0.25).abs() < 1e-6 && (material.metallic - 0.6).abs() < 1e-6 && (material.roughness - 0.3).abs() < 1e-6);
    assert!((material.normal_strength - 0.5).abs() < 1e-6);
    assert_eq!(back.image(&base).unwrap().bytes.as_slice(), BRICKS);
    // The text alone names no images (it has nowhere to keep them).
    let text = kition_scene_usd::write(&scene, None).unwrap();
    assert!(!String::from_utf8(text).unwrap().contains("UsdUVTexture"));
}

#[test]
fn usd_hierarchy_data_prims_keep_their_children_and_material_paths() {
    // A camera is a parent both on its own and inside an exporter's wrapper.
    for wrapper in [false, true] {
        let camera = r#"
        def Camera "Lens" {
            double3 xformOp:translate.timeSamples = {0: (0, 0, 0), 24: (4, 0, 0)}
            uniform token[] xformOpOrder = ["xformOp:translate"]
            def Scope "Lights" {
                def SphereLight "Lamp" {
                    double3 xformOp:translate = (1, 0, 0)
                    uniform token[] xformOpOrder = ["xformOp:translate"]
                    def Mesh "Flag" {
                        int[] faceVertexCounts = [3]
                        int[] faceVertexIndices = [0, 1, 2]
                        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
                        rel material:binding = <Paint>
                        def Material "Paint" {
                            def Shader "Surface" {
                                uniform token info:id = "UsdPreviewSurface"
                            }
                        }
                        def Xform "Pivot" {}
                    }
                }
            }
        }
        "#;
        let prim = if wrapper { format!("def Xform \"Lens\" {{ {camera} }}") } else { camera.to_string() };
        let file = format!("#usda 1.0\n(metersPerUnit = 1\nupAxis = \"Z\"\ntimeCodesPerSecond = 24)\n{prim}");
        let scene = placed(kition_scene_usd::read(file.as_bytes()).unwrap());
        scene.validate().unwrap();
        assert_eq!(scene.objects.len(), 4, "wrapped: {wrapper}");
        let flag = by_name(&scene, "Flag");
        assert_eq!(scene.material(flag.material.unwrap()).unwrap().name, "Paint");
        for (child, parent) in [("Lamp", "Lens"), ("Flag", "Lamp"), ("Pivot", "Flag")] {
            assert_eq!(by_name(&scene, child).parent, Some(by_name(&scene, parent).id));
        }
        for (frame, x) in [(0.0, 1.0), (0.5, 3.0), (1.0, 5.0)] {
            let at = scene.at_frame(frame * scene.animation.timeline.fps);
            assert!((at.world_matrix(by_name(&at, "Pivot").id).unwrap().w_axis.x - x).abs() < 1e-5);
        }
    }
}

#[test]
fn usd_hierarchy_a_data_transform_only_moves_its_own_branch() {
    let file = br#"#usda 1.0
(metersPerUnit = 1
upAxis = "Z"
timeCodesPerSecond = 24)
def Xform "Rig" {
    double3 xformOp:translate = (10, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Camera "Rig" {
        custom string userProperties:blender:object_name = "Lens"
        double3 xformOp:translate.timeSamples = {0: (2, 0, 0), 24: (6, 0, 0)}
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }
    def Xform "Fill" {
        double3 xformOp:translate = (1, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
        def SphereLight "Fill" {}
    }
}
"#;
    let scene = placed(kition_scene_usd::read(file).unwrap());
    for (second, lens) in [(0.0, 12.0), (0.5, 14.0), (1.0, 16.0)] {
        let at = scene.at_frame(second * scene.animation.timeline.fps);
        for (name, x) in [("Fill", 11.0), ("Lens", lens)] {
            let object = by_name(&at, name);
            assert_eq!(at.world_matrix(object.id).unwrap().w_axis.x, x, "{name} at {second}s");
            assert_eq!(object.parent, Some(by_name(&at, "Rig").id));
        }
    }
}

#[test]
fn usd_hierarchy_reset_starts_a_new_transform_chain() {
    let file = br#"#usda 1.0
(metersPerUnit = 0.01
upAxis = "Y"
timeCodesPerSecond = 24)
def Xform "Truck" {
    double3 xformOp:translate.timeSamples = {0: (200, 0, 0), 24: (600, 0, 0)}
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Xform "Stand" {
        double3 xformOp:translate = (300, 100, 0)
        uniform token[] xformOpOrder = ["!resetXformStack!", "xformOp:translate"]
        def Camera "Viewer" {}
        def Xform "Top" {
            double3 xformOp:translate = (0, 50, 0)
            uniform token[] xformOpOrder = ["xformOp:translate"]
        }
    }
}
"#;
    let scene = placed(kition_scene_usd::read(file).unwrap());
    for second in [0.0, 0.5, 1.0] {
        let at = scene.at_frame(second * scene.animation.timeline.fps);
        let top = at.world_matrix(by_name(&at, "Top").id).unwrap().w_axis.truncate();
        assert!(top.abs_diff_eq(Vec3::new(3.0, 0.0, 1.5), 1e-5), "{top} at {second}s");
    }
}

#[test]
fn usd_hierarchy_a_child_orbits_its_rotating_parent_between_keys() {
    let file = br#"#usda 1.0
(metersPerUnit = 1
upAxis = "Z"
timeCodesPerSecond = 24)
def Xform "Arm" {
    float xformOp:rotateZ.timeSamples = {0: 0, 24: 90}
    uniform token[] xformOpOrder = ["xformOp:rotateZ"]
    def Camera "Lens" {
        double3 xformOp:translate = (2, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }
}
"#;
    let scene = placed(kition_scene_usd::read(file).unwrap());
    let at = scene.at_frame(scene.animation.timeline.fps * 0.5);
    let camera = at.objects.iter().find(|o| matches!(o.data, ObjectData::Camera(_))).unwrap();
    let lens = at.world_matrix(camera.id).unwrap().w_axis.truncate();
    assert!(lens.abs_diff_eq(Vec3::new(2.0_f32.sqrt(), 2.0_f32.sqrt(), 0.0), 1e-5), "{lens}");
}
