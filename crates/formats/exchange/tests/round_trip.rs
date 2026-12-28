//! Export, import, and compare: every format gives back the geometry it was given.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use kition_scene_exchange::{Format, export, import, place};
use kition_scene_model::glam::{Mat4, Vec3};
use kition_scene_model::{Fill, LightKind, Mesh, Modifier, ModifierKind, ObjectData, Primitive, Property, Scene};

fn sample() -> Scene {
    let mut scene = Scene::starter();
    let add = |scene: &mut Scene, name: &str, primitive: Primitive| scene.add_object(name, ObjectData::mesh(primitive.build().unwrap()));
    let sphere = add(&mut scene, "Sphere", Primitive::UvSphere { segments: 12, rings: 6, radius: 0.75 });
    let cylinder = add(&mut scene, "Cylinder", Primitive::Cylinder { vertices: 10, radius: 0.5, depth: 1.5, fill: Fill::Ngon });
    let ring = add(&mut scene, "Ring", Primitive::Circle { vertices: 8, radius: 0.4, fill: Fill::Nothing });
    let hidden = add(&mut scene, "Hidden", Primitive::Cube { size: 1.0 });
    let sun = scene.add_object("Sun", ObjectData::Light(kition_scene_model::Light::new(LightKind::Sun)));
    {
        let object = scene.object_mut(sphere).unwrap();
        object.location = Vec3::new(3.0, 1.0, 0.5);
        object.rotation = Vec3::new(17.188734, 11.459156, 63.02536);
        object.scale = Vec3::new(1.0, 2.0, 1.0);
        object.modifiers.push(Modifier::new(ModifierKind::Subdivision { levels: 1 }));
    }
    scene.object_mut(cylinder).unwrap().location = Vec3::new(-2.0, 0.5, 1.0);
    scene.object_mut(cylinder).unwrap().rotation = Vec3::new(0.0, 40.107044, 0.0);
    scene.set_parent(cylinder, Some(sphere)).unwrap();
    scene.object_mut(ring).unwrap().location = Vec3::new(0.0, -3.0, 0.0);
    scene.object_mut(hidden).unwrap().hidden = true;
    scene.object_mut(sun).unwrap().rotation = Vec3::new(28.64789, 5.729578, 11.459156);
    let red = scene.add_material("Red");
    scene.material_mut(red).unwrap().base_color = [0.8, 0.1, 0.1, 1.0];
    scene.material_mut(red).unwrap().metallic = 0.25;
    scene.object_mut(sphere).unwrap().material = Some(red);
    scene
}

/// The world-space positions of a mesh, its sorted face sizes, and its loose edge count.
fn shape(scene: &Scene, name: &str) -> (Vec<Vec3>, Vec<usize>, usize) {
    let object = scene.object_named(name).unwrap_or_else(|| panic!("no {name}"));
    let mut mesh: Mesh = object.evaluated_mesh(scene).unwrap();
    mesh.transform(scene.world_matrix(object.id).unwrap());
    let mut sizes: Vec<usize> = mesh.faces.iter().map(Vec::len).collect();
    sizes.sort_unstable();
    (mesh.positions, sizes, mesh.loose_edges.len())
}

/// Both meshes have the same face sizes and loose edges, and every point of each lies within
/// `tolerance` of a point of the other.
fn assert_same_shape(got: (Vec<Vec3>, Vec<usize>, usize), want: (Vec<Vec3>, Vec<usize>, usize), tolerance: f32, what: &str) {
    assert_eq!((&got.1, got.2), (&want.1, want.2), "{what}: faces");
    for (from, to) in [(&got.0, &want.0), (&want.0, &got.0)] {
        for point in from {
            assert!(to.iter().any(|other| other.distance(*point) <= tolerance), "{what}: {point} has no match");
        }
    }
}

fn reimport(scene: &Scene, format: Format) -> Scene {
    let bytes = export(scene, format, None).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, format).unwrap()).unwrap();
    back.validate().unwrap();
    back
}

#[test]
fn gltf_keeps_objects_hierarchy_materials_cameras_and_lights() {
    let scene = sample();
    for format in [Format::Glb, Format::Gltf] {
        let back = reimport(&scene, format);
        assert!(back.object_named("Hidden").is_none(), "hidden objects stay out");
        for name in ["Cube", "Sphere", "Cylinder", "Ring"] {
            assert_same_shape(shape(&back, name), shape(&scene, name), 1e-5, &format!("{format:?}: {name}"));
        }
        // Polygons come back as polygons (the cube's quads, the cylinder's caps).
        assert_eq!(back.object_named("Cube").unwrap().mesh().unwrap().faces.len(), 6);
        assert!(back.object_named("Sphere").unwrap().mesh().unwrap().smooth);
        let cylinder = back.object_named("Cylinder").unwrap();
        assert_eq!(back.object(cylinder.parent.unwrap()).unwrap().name, "Sphere");
        for name in ["Camera", "Light", "Sun", "Cylinder"] {
            let (a, b) = (scene.object_named(name).unwrap(), back.object_named(name).unwrap());
            let (wa, wb) = (scene.world_matrix(a.id).unwrap(), back.world_matrix(b.id).unwrap());
            assert!(wa.abs_diff_eq(wb, 1e-4), "{format:?}: {name} moved\n{wa}\n{wb}");
        }
        let camera = back.object_named("Camera").unwrap();
        let ObjectData::Camera(lens) = &camera.data else { panic!() };
        assert!((lens.lens - 0.05).abs() < 1e-6 && (lens.clip_end - 100.0).abs() < 1e-3);
        assert_eq!(back.camera, Some(camera.id));
        let ObjectData::Light(light) = &back.object_named("Light").unwrap().data else { panic!() };
        assert_eq!(light.kind, LightKind::Point);
        assert!((light.power - 1000.0).abs() < 0.05, "{}", light.power);
        let ObjectData::Light(sun) = &back.object_named("Sun").unwrap().data else { panic!() };
        assert_eq!(sun.kind, LightKind::Sun);
        assert!((sun.power - 1.0).abs() < 1e-4);
        let red = back.material(back.object_named("Sphere").unwrap().material.unwrap()).unwrap();
        assert_eq!(red.name, "Red");
        assert!((red.base_color[1] - 0.1).abs() < 1e-6 && (red.metallic - 0.25).abs() < 1e-6);
    }
}

#[test]
fn only_exports_the_named_objects_and_their_parents() {
    let scene = sample();
    let cylinder = scene.object_named("Cylinder").unwrap().id;
    let back = reimport_only(&scene, Format::Glb, &[cylinder]);
    let names: Vec<&str> = back.objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["Sphere", "Cylinder"]);
    assert!(matches!(back.object_named("Sphere").unwrap().data, ObjectData::Empty { .. }), "the parent is only a node");
    assert_same_shape(shape(&back, "Cylinder"), shape(&scene, "Cylinder"), 1e-5, "Cylinder");
}

fn reimport_only(scene: &Scene, format: Format, only: &[u32]) -> Scene {
    let bytes = export(scene, format, Some(only)).unwrap();
    let mut back = Scene::empty();
    place(&mut back, import(&bytes, format).unwrap()).unwrap();
    back
}

#[test]
fn gltf_parent_axes_when_the_camera_is_only_a_node() {
    let mut scene = Scene::starter();
    let camera = scene.object_named("Camera").unwrap().id;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(cube).unwrap().parent = Some(camera);
    scene.object_mut(cube).unwrap().location = Vec3::new(0.0, 4.0, 0.0);
    for format in [Format::Gltf, Format::Glb] {
        for only in [&[cube][..], &[camera, cube][..]] {
            let back = reimport_only(&scene, format, only);
            let parent = back.object_named("Camera").unwrap();
            let child = back.object_named("Cube").unwrap();
            assert_eq!(child.parent, Some(parent.id));
            assert_eq!(matches!(parent.data, ObjectData::Camera(_)), only.contains(&camera));
            assert!(parent.local_matrix().abs_diff_eq(scene.object(camera).unwrap().local_matrix(), 1e-4), "the camera node changed axes");
            assert!(child.local_matrix().abs_diff_eq(scene.object(cube).unwrap().local_matrix(), 1e-4));
            assert_same_shape(shape(&back, "Cube"), shape(&scene, "Cube"), 1e-4, "Cube");
        }
    }
}

#[test]
fn gltf_parent_axes_when_a_hidden_light_and_its_child_move() {
    let mut scene = Scene::starter();
    let light = scene.object_named("Light").unwrap().id;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(light).unwrap().hidden = true;
    scene.object_mut(cube).unwrap().parent = Some(light);
    for frame in [1.0, 11.0] {
        scene.object_mut(light).unwrap().rotation = Vec3::new(0.0, 0.0, frame * 5.0);
        scene.object_mut(cube).unwrap().location = Vec3::Y * frame;
        scene.insert_key(light, Property::Rotation, frame).unwrap();
        scene.insert_key(cube, Property::Location, frame).unwrap();
    }
    scene.go_to_frame(1.0);
    for format in [Format::Gltf, Format::Glb] {
        let back = reimport(&scene, format);
        assert!(matches!(back.object_named("Light").unwrap().data, ObjectData::Empty { .. }));
        for frame in [1.0, 6.0, 11.0] {
            let (before, after) = (scene.at_frame(frame), back.at_frame(frame));
            for name in ["Cube", "Light"] {
                let local = |s: &Scene| s.object_named(name).unwrap().local_matrix();
                assert!(local(&after).abs_diff_eq(local(&before), 1e-3), "animated {name} changed axes at frame {frame}");
            }
        }
    }
}

/// A turn about Y past 90 degrees reads as a half turn about X and Z with a smaller one about Y. Playing
/// from the key before to those angles turned the object over all three axes.
#[test]
fn gltf_turn_past_a_quarter_keeps_its_axis_between_keys() {
    let mut scene = Scene::starter();
    let camera = scene.object_named("Camera").unwrap().id;
    let cube = scene.object_named("Cube").unwrap().id;
    scene.object_mut(camera).unwrap().rotation = Vec3::ZERO;
    scene.object_mut(cube).unwrap().parent = Some(camera);
    for (frame, turn) in [(1.0, 0.0), (11.0, 120.0), (21.0, 240.0)] {
        scene.object_mut(cube).unwrap().rotation = Vec3::new(0.0, turn, 0.0);
        scene.insert_key(cube, Property::Rotation, frame).unwrap();
    }
    for channel in &mut scene.animation.channels {
        for key in &mut channel.keys {
            key.interpolation = kition_scene_model::Interpolation::Linear;
        }
    }
    scene.go_to_frame(1.0);
    for only in [None, Some(&[cube][..])] {
        let mut back = Scene::empty();
        place(&mut back, import(&export(&scene, Format::Glb, only).unwrap(), Format::Glb).unwrap()).unwrap();
        for frame in [1.0, 6.0, 9.0, 11.0, 16.0, 21.0] {
            let local = |scene: &Scene| scene.at_frame(frame).object_named("Cube").unwrap().local_matrix();
            assert!(local(&back).abs_diff_eq(local(&scene), 1e-3), "frame {frame}, {only:?}: {} for {}", local(&back), local(&scene));
        }
    }
}

#[test]
fn obj_keeps_polygons_in_world_space() {
    let scene = sample();
    let back = reimport(&scene, Format::Obj);
    for name in ["Cube", "Sphere", "Cylinder", "Ring"] {
        let object = back.object_named(name).unwrap();
        assert_eq!(object.location, Vec3::ZERO);
        assert_same_shape(shape(&back, name), shape(&scene, name), 2e-6 * 4.0, name);
    }
    assert_eq!(back.material(back.object_named("Sphere").unwrap().material.unwrap()).unwrap().name, "Red");
    // Y-up on disk: the ring sits at y = -3 in the scene, so at z = +3 in the file.
    let text = String::from_utf8(export(&scene, Format::Obj, Some(&[scene.object_named("Ring").unwrap().id])).unwrap()).unwrap();
    assert!(text.lines().any(|line| line.starts_with("v ") && line.ends_with(" 3.000000")), "{text}");
}

/// A `usemtl` goes on to the next object, so one without a material is not written after one with it.
#[test]
fn an_object_without_a_material_has_none_in_obj() {
    let mut scene = Scene::empty();
    let red = scene.add_material("Red");
    for (name, material) in [("Painted", Some(red)), ("Bare", None), ("Second", Some(red)), ("Plain", None)] {
        let id = scene.add_object(name, ObjectData::mesh(Primitive::Cube { size: 1.0 }.build().unwrap()));
        scene.object_mut(id).unwrap().material = material;
    }
    let back = reimport(&scene, Format::Obj);
    for (name, painted) in [("Painted", true), ("Bare", false), ("Second", true), ("Plain", false)] {
        assert_eq!(back.object_named(name).unwrap().material.is_some(), painted, "{name}");
        assert_same_shape(shape(&back, name), shape(&scene, name), 1e-5, name);
    }
}

#[test]
fn stl_keeps_triangles_in_world_space() {
    let mut scene = Scene::empty();
    let cube = scene.add_object("Cube", ObjectData::mesh(Primitive::Cube { size: 2.0 }.build().unwrap()));
    scene.object_mut(cube).unwrap().location = Vec3::new(1.0, 2.0, 3.0);
    let bytes = export(&scene, Format::Stl, None).unwrap();
    assert_eq!(bytes.len(), 84 + 12 * 50);
    let imported = import(&bytes, Format::Stl).unwrap();
    let ObjectData::Mesh(mesh) = &imported.objects[0].data else { panic!() };
    assert_eq!((mesh.positions.len(), mesh.faces.len()), (8, 12));
    let bounds = mesh.bounds(Mat4::IDENTITY);
    assert!(bounds.min.abs_diff_eq(Vec3::new(0.0, 1.0, 2.0), 1e-6) && bounds.max.abs_diff_eq(Vec3::new(2.0, 3.0, 4.0), 1e-6));
}

#[test]
fn ascii_stl_and_hand_written_obj_are_read() {
    let stl = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
    let imported = import(stl, Format::Stl).unwrap();
    let ObjectData::Mesh(mesh) = &imported.objects[0].data else { panic!() };
    assert_eq!(mesh.faces.len(), 1);
    let obj = b"# square and a triangle\nv 0 0 0\nv 1 0 0\nv 1 0 -1\nv 0 0 -1\ng first\nusemtl Paint\nf 1/1/1 2/2/1 3/3/1 4/4/1\ng second\nf -4 -3 -2\nl 1 3\n";
    let imported = import(obj, Format::Obj).unwrap();
    assert_eq!(imported.objects.len(), 2);
    assert_eq!(imported.objects[0].name, "first");
    let ObjectData::Mesh(square) = &imported.objects[0].data else { panic!() };
    assert_eq!(square.faces, vec![vec![0, 1, 2, 3]]);
    // OBJ is Y-up: (1, 0, -1) is (1, 1, 0) in the scene.
    assert!(square.positions[2].abs_diff_eq(Vec3::new(1.0, 1.0, 0.0), 1e-6));
    assert_eq!(imported.materials[0].name, "Paint");
    let ObjectData::Mesh(second) = &imported.objects[1].data else { panic!() };
    assert_eq!((second.faces.len(), second.loose_edges.len()), (1, 1));
}

#[test]
fn the_materials_an_obj_object_does_not_show_are_said() {
    let points = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\n";
    let plain = format!("{points}o Chair\nusemtl Wood\nf 1 2 3\nf 2 4 3\no Table\nusemtl Steel\nf 1 2 3\n");
    assert_eq!(import(plain.as_bytes(), Format::Obj).unwrap().left_out.said(), None);
    let two = format!("{points}o Chair\nusemtl Wood\nf 1 2 3\nusemtl Steel\nf 2 4 3\no Table\nusemtl Steel\nf 1 2 3\n");
    let said = import(two.as_bytes(), Format::Obj).unwrap().left_out.said().unwrap();
    assert!(said.contains(": Chair shows Wood, not Steel. "), "{said}");
    // Faces before the first `usemtl` have a material as well: none, or the last one the file named.
    let bare = format!("{points}o Chair\nf 1 2 3\nusemtl Wood\nf 2 4 3\no Table\nf 1 2 3\nusemtl Steel\nf 2 4 3\n");
    let said = import(bare.as_bytes(), Format::Obj).unwrap().left_out.said().unwrap();
    assert!(said.contains(": Chair shows Wood, not the default material; Table shows Steel, not Wood. "), "{said}");
}

/// A `usemtl` holds until the next one, also over the `o` or the `g` of another object.
#[test]
fn an_obj_material_goes_on_to_the_next_object() {
    let points = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\n";
    let file = format!(
        "{points}o Bare\nf 1 2 3\nusemtl Wood\no Chair\nf 1 2 3\nf 2 4 3\no Table\nf 1 2 3\no Lamp\nusemtl Steel\nf 1 2 3\no Shade\nf 2 4 3\n"
    );
    let imported = import(file.as_bytes(), Format::Obj).unwrap();
    let materials: Vec<(&str, Option<&str>)> =
        imported.objects.iter().map(|object| (object.name.as_str(), object.material.map(|index| imported.materials[index].name.as_str()))).collect();
    assert_eq!(materials, [("Bare", None), ("Chair", Some("Wood")), ("Table", Some("Wood")), ("Lamp", Some("Steel")), ("Shade", Some("Steel"))]);
    assert_eq!(imported.materials.len(), 2);
    assert_eq!(imported.left_out.said(), None);
}

/// `l` lines after faces show the material of the faces, and the import says which one they had.
#[test]
fn the_material_an_obj_objects_wires_lose_is_said() {
    let said = |rest: &str| {
        let file = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\n{rest}");
        import(file.as_bytes(), Format::Obj).unwrap().left_out.said()
    };
    let sentence = |so: &str, shown: &str, parts: &str| {
        Some(format!(
            "An object here has one material, so {so}: {shown}. To keep them, give the {parts} of each material an object of their own in the file."
        ))
    };
    let beside = "its edges without a face show that of its faces";
    // Two edges of one material are one thing to say, and each object has its own.
    assert_eq!(
        said("o Chair\nusemtl Wood\nf 1 2 3\nusemtl Steel\nl 2 4 3\no Table\nusemtl Oak\nf 1 2 3\nusemtl Brass\nl 2 4\n"),
        sentence(beside, "Chair shows Wood, not Steel; Table shows Oak, not Brass", "edges")
    );
    assert_eq!(
        said("o Chair\nusemtl Wood\nf 1 2 3\nusemtl Steel\nf 2 4 3\nusemtl Brass\nl 1 4\n"),
        sentence("all its faces and edges show the same", "Chair shows Wood, not Steel, Brass", "faces and edges")
    );
    assert_eq!(
        said("o Frame\nusemtl Wood\nl 1 2\nusemtl Steel\nl 2 4\n"),
        sentence("all its edges show the same", "Frame shows Wood, not Steel", "edges")
    );
    // An object shows the first material the file names in it: here the one of its edge, which a face loses.
    assert_eq!(
        said("o Chair\nusemtl Steel\nl 2 4\nusemtl Wood\nf 1 2 3\n"),
        sentence("all its faces show the same", "Chair shows Steel, not Wood", "faces")
    );
    // One material for both, and an edge without a length.
    assert_eq!(said("o Chair\nusemtl Wood\nf 1 2 3\nl 2 4\n"), None);
    assert_eq!(said("o Chair\nusemtl Wood\nf 1 2 3\nusemtl Steel\nl 4 4\n"), None);
}

/// An object of a scene has one material, for its faces and its edges alike: the formats that hold
/// edges give it to both, so nothing is lost on the way out.
#[test]
fn an_export_gives_the_wires_the_material_of_the_faces() {
    let mut scene = Scene::empty();
    let mesh =
        Mesh { positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ONE], faces: vec![vec![0, 1, 2]], loose_edges: vec![[0, 3]], ..Mesh::default() };
    let id = scene.add_object("Kite", ObjectData::mesh(mesh));
    let material = scene.add_material("Copper");
    scene.object_mut(id).unwrap().material = Some(material);
    for format in [Format::Gltf, Format::Glb, Format::Obj] {
        let bytes = export(&scene, format, None).unwrap();
        if format == Format::Gltf {
            let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let written: Vec<_> =
                file["meshes"][0]["primitives"].as_array().unwrap().iter().map(|part| (part["mode"].as_u64(), part["material"].as_u64())).collect();
            assert_eq!(written, [(Some(4), Some(0)), (Some(1), Some(0))]);
        }
        let back = import(&bytes, format).unwrap();
        let ObjectData::Mesh(kite) = &back.objects[0].data else { panic!("no mesh") };
        assert_eq!((kite.faces.len(), kite.loose_edges.len()), (1, 1), "{format:?}");
        assert_eq!(back.materials[back.objects[0].material.unwrap()].name, "Copper", "{format:?}");
        assert_eq!(back.left_out.said(), None, "{format:?}");
    }
}

#[test]
fn formats_name_themselves() {
    for format in [Format::Glb, Format::Gltf, Format::Obj, Format::Stl] {
        assert_eq!(Format::from_extension(format.extension()), Some(format));
        assert!(format.mime().starts_with("model/"));
    }
    assert_eq!(Format::from_extension(".GLB"), Some(Format::Glb));
    assert_eq!(Format::from_extension("fbx"), None);
}

#[test]
fn gltf_keeps_the_material_of_a_wire_ring() {
    use serde_json::{Value, json};

    let mut scene = Scene::empty();
    let ring = Primitive::Circle { vertices: 6, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    let id = scene.add_object("Wire", ObjectData::mesh(ring));
    let material = scene.add_material("Copper");
    scene.object_mut(id).unwrap().material = Some(material);

    for format in [Format::Gltf, Format::Glb] {
        let back = reimport(&scene, format);
        let wire = back.object_named("Wire").unwrap();
        assert_eq!(wire.mesh().unwrap().loose_edges.len(), 6);
        assert!(wire.material.is_some(), "{format:?} line primitive lost its material");
        assert_eq!(back.material(wire.material.unwrap()).unwrap().name, "Copper");
    }

    // A mixed mesh has one material in Scene. Its triangles still take precedence
    // even when a file puts the line primitive first.
    let mut file: Value = serde_json::from_slice(&export(&scene, Format::Gltf, None).unwrap()).unwrap();
    file["materials"].as_array_mut().unwrap().push(json!({"name": "Paint"}));
    let primitives = file["meshes"][0]["primitives"].as_array_mut().unwrap();
    assert_eq!(primitives[0]["material"], 0);
    let attributes = primitives[0]["attributes"].clone();
    primitives.push(json!({"attributes": attributes, "mode": 4, "material": 1}));
    let mixed = import(&serde_json::to_vec(&file).unwrap(), Format::Gltf).unwrap();
    assert_eq!(mixed.objects[0].material, Some(1));
}

#[test]
fn obj_export_materials_do_not_spread_to_unpainted_faces() {
    let back = reimport(&sample(), Format::Obj);
    assert_eq!(back.object_named("Cylinder").unwrap().material, None);
}

#[test]
fn obj_export_materials_do_not_spread_to_unpainted_wires() {
    let back = reimport(&sample(), Format::Obj);
    assert_eq!(back.object_named("Ring").unwrap().material, None);
}

#[test]
fn obj_export_materials_distinguish_sanitized_names_and_preserve_sharing() {
    let mut scene = Scene::empty();
    let red = scene.add_material("Red Panel");
    let green = scene.add_material("Red_Panel");
    let first = scene.add_material("Tint#1");
    let second = scene.add_material("Tint#2");
    for (name, material) in [("One", red), ("Two", green), ("Three", first), ("Four", second), ("Five", red)] {
        let id = scene.add_object(name, ObjectData::mesh(Primitive::Plane { size: 1.0 }.build().unwrap()));
        scene.object_mut(id).unwrap().material = Some(material);
    }
    let back = reimport(&scene, Format::Obj);
    let material = |name| back.object_named(name).unwrap().material.unwrap();
    assert_eq!(material("One"), material("Five"));
    let distinct: std::collections::BTreeSet<_> = ["One", "Two", "Three", "Four"].map(material).into_iter().collect();
    assert_eq!(distinct.len(), 4, "{:?}", back.materials);
}

#[test]
fn obj_export_materials_keep_literal_tokens_and_stable_selected_names() {
    let mut scene = Scene::empty();
    let mut ids = Vec::new();
    for (index, label) in ["Part 1", "Part_1", "Part_1.001", "Part#1", "Part\u{2003}1", "Part\t1", "Tail\\", "off"].into_iter().enumerate() {
        let id = scene.add_object(label, ObjectData::mesh(Primitive::Plane { size: 1.0 }.build().unwrap()));
        let material = scene.add_material(label);
        scene.object_mut(id).unwrap().material = Some(material);
        scene.object_mut(id).unwrap().location.x = 2.0 * index as f32;
        ids.push(id);
    }
    let tokens = |only: Option<&[u32]>| {
        let text = String::from_utf8(export(&scene, Format::Obj, only).unwrap()).unwrap();
        let names = |prefix: &str| text.lines().filter_map(|line| line.strip_prefix(prefix)).map(str::to_owned).collect::<Vec<_>>();
        (names("o "), names("usemtl "))
    };
    let all = tokens(None);
    assert_eq!(tokens(None), all);
    let selected = tokens(Some(&[ids[0], ids[3]]));
    for (names, subset) in [(&all.0, selected.0), (&all.1, selected.1)] {
        assert_eq!(names.len(), ids.len());
        assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), ids.len());
        assert_eq!([&names[1], &names[2], &names[7]], ["Part_1", "Part_1.001", "off"]);
        assert_eq!(subset, [names[0].clone(), names[3].clone()]);
        for name in names {
            assert!(!name.is_empty() && !name.contains(['#', '\\']) && !name.contains(char::is_whitespace), "{name:?}");
        }
    }
}

#[test]
fn obj_export_materials_keep_indexed_uvs_and_edges_when_plain_objects_follow_painted_ones() {
    let mut scene = Scene::empty();
    let paint = scene.add_material("off");
    let plane = Primitive::Plane { size: 1.0 }.build().unwrap();
    let mut ids = vec![];
    for (i, name) in ["First", "Plain", "Second", "Wire"].into_iter().enumerate() {
        let mut mesh = plane.clone();
        for uv in mesh.uvs.iter_mut().flatten() {
            uv.x += i as f32;
        }
        if name == "Wire" {
            mesh = Primitive::Circle { vertices: 5, radius: 0.5, fill: Fill::Nothing }.build().unwrap();
        }
        let id = scene.add_object(name, ObjectData::mesh(mesh));
        let object = scene.object_mut(id).unwrap();
        object.location.x = 3.0 * i as f32;
        object.material = (i % 2 == 0).then_some(paint);
        ids.push(id);
    }
    let invisible = scene.add_object("Hidden", ObjectData::mesh(plane));
    scene.object_mut(invisible).unwrap().hidden = true;
    ids.push(invisible);
    ids.push(ids[0]);
    let back = reimport_only(&scene, Format::Obj, &ids);
    assert_eq!(back.objects.len(), 4);
    assert_eq!(back.materials.len(), 1);
    assert_eq!(back.materials[0].name, "off");
    for name in ["First", "Plain", "Second", "Wire"] {
        let original = scene.object_named(name).unwrap();
        let object = back.object_named(name).unwrap();
        assert_eq!(object.material.is_some(), original.material.is_some(), "{name}");
        assert_same_shape(shape(&back, name), shape(&scene, name), 1e-5, name);
        assert_eq!(object.mesh().unwrap().uvs, original.mesh().unwrap().uvs);
    }
}
