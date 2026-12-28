//! A two-corner FBX polygon is a loose edge. Its corners count in the file's layers
//! even though only faces have UVs and shading in the scene.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_scene_fbx::node::{self, Prop};
use kition_scene_model::glam::{Vec2, Vec3};
use kition_scene_model::{Fill, Mesh, ObjectData, Primitive, Property, Scene, ShapeKey};

fn read(bytes: &[u8]) -> Scene {
    let imported = kition_scene_fbx::read(bytes).unwrap();
    assert!(imported.left_out.said().is_none());
    let mut scene = Scene::empty();
    kition_scene_exchange::place(&mut scene, imported).unwrap();
    scene.validate().unwrap();
    scene
}

#[test]
fn a_selected_wire_ring_keeps_its_closing_edge_material_and_placement() {
    let mut scene = Scene::empty();
    let holder = scene.add_object("Holder", ObjectData::Empty { size: 1.0 });
    let ring = Primitive::Circle { vertices: 7, radius: 1.0, fill: Fill::Nothing }.build().unwrap();
    let id = scene.add_object("Ring", ObjectData::mesh(ring.clone()));
    let ink = scene.add_material("Ink");
    scene.object_mut(id).unwrap().material = Some(ink);
    scene.set_parent(id, Some(holder)).unwrap();
    scene.object_mut(holder).unwrap().rotation.z = 30.0;
    scene.object_mut(holder).unwrap().scale = Vec3::new(-1.0, 2.0, 1.0);
    let back = read(&kition_scene_fbx::write(&scene, Some(&[id])).unwrap());
    let object = back.object_named("Ring").unwrap();
    assert_eq!(object.parent, Some(back.object_named("Holder").unwrap().id));
    assert_eq!(back.material(object.material.unwrap()).unwrap().name, "Ink");
    assert!(back.world_matrix(object.id).unwrap().abs_diff_eq(scene.world_matrix(id).unwrap(), 1e-4));
    let mesh = object.mesh().unwrap();
    assert!(mesh.faces.is_empty() && !mesh.has_uvs());
    assert_eq!(mesh.loose_edges, ring.loose_edges);
}

fn folded() -> Mesh {
    Mesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Vec3::X * 2.0, Vec3::Z * 2.0],
        faces: vec![vec![0, 1, 2], vec![0, 2, 3]],
        uvs: vec![vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::X, Vec2::ONE, Vec2::Y]],
        loose_edges: vec![[1, 4], [5, 0]],
        smooth: true,
        ..Mesh::default()
    }
}

#[test]
fn mixed_geometry_writes_a_complete_layer_for_every_polygon_corner() {
    let mut scene = Scene::empty();
    scene.add_object("Fold", ObjectData::mesh(folded()));
    let bytes = kition_scene_fbx::write(&scene, None).unwrap();
    let (nodes, _) = node::parse(&bytes).unwrap();
    let geometry = nodes.iter().find(|n| n.name == "Objects").unwrap().child("Geometry").unwrap();
    let indices = geometry.child("PolygonVertexIndex").unwrap().prop(0).and_then(Prop::as_i64s).unwrap();
    assert_eq!(indices, [0, 1, !2, 0, 2, !3, 1, !4, 5, !0]);
    let normals = geometry.child("LayerElementNormal").unwrap().child("Normals").unwrap().prop(0).and_then(Prop::as_f64s).unwrap();
    assert_eq!(normals.len(), 3 * indices.len());
    let layer = geometry.child("LayerElementUV").unwrap();
    let uvs = layer.child("UV").unwrap().prop(0).and_then(Prop::as_f64s).unwrap();
    let slots = layer.child("UVIndex").unwrap().prop(0).and_then(Prop::as_i64s).unwrap();
    assert_eq!(slots.len(), indices.len());
    assert!(slots.iter().all(|slot| (0..uvs.len() / 2).contains(&(*slot as usize))));
}

#[test]
fn a_key_moves_the_wire_tip_beside_smooth_faces_with_a_uv_seam() {
    let mut scene = Scene::empty();
    let mut original = folded();
    let mut offsets = vec![Vec3::ZERO; 6];
    offsets[4] = Vec3::Y;
    original.shape_keys.push(ShapeKey { name: "Swing".into(), offsets, value: 0.0 });
    let id = scene.add_object("Fold", ObjectData::mesh(original.clone()));
    scene.insert_key_at(id, Property::ShapeKey, "Swing", 1.0).unwrap();
    scene.object_mut(id).unwrap().mesh_mut().unwrap().shape_keys[0].value = 1.0;
    scene.insert_key_at(id, Property::ShapeKey, "Swing", 11.0).unwrap();
    scene.go_to_frame(1.0);
    let back = read(&kition_scene_fbx::write(&scene, None).unwrap());
    let mesh = back.object_named("Fold").unwrap().mesh().unwrap();
    assert_eq!(mesh.faces, original.faces);
    assert_eq!(mesh.uvs, original.uvs);
    assert!(mesh.smooth);
    assert_eq!(mesh.loose_edges, original.loose_edges);
    for frame in [1.0, 6.0, 11.0] {
        let at = back.at_frame(frame);
        let tip = at.object_named("Fold").unwrap().evaluated_mesh(&at).unwrap().positions[4];
        let want = Vec3::new(2.0, (frame - 1.0) / 10.0, 0.0);
        assert!(tip.abs_diff_eq(want, 1e-4), "at {frame}: {tip:?}");
    }
}

/// Two triangles meet at a UV seam. A wire follows each triangle. The first
/// wire has unassigned layer indices, the last has no layer entries at all.
fn foreign_wires(uv_indices: &str, mapping: &str, normal_indices: &str) -> Mesh {
    let count = normal_indices.split(',').count();
    let file = format!(
        r#"; FBX 7.4.0 project file
Objects: {{
    Model: 1, "Model::Fold", "Mesh" {{}}
    Geometry: 2, "Geometry::Fold", "Mesh" {{
        Vertices: *18 {{ a: 0,0,0, 1,0,0, 0,1,0, 0,0,1, 2,0,0, 0,0,2 }}
        PolygonVertexIndex: *10 {{ a: 0,1,-3, 1,-5, 0,2,-4, 3,-6 }}
        LayerElementUV: 0 {{
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *8 {{ a: 0,0, 1,0, 0,1, 1,1 }}
            UVIndex: *8 {{ a: {uv_indices} }}
        }}
        LayerElementNormal: 0 {{
            MappingInformationType: "{mapping}"
            ReferenceInformationType: "IndexToDirect"
            Normals: *9 {{ a: 0.707,0,0.707, 0,0,1, 1,0,0 }}
            NormalsIndex: *{count} {{ a: {normal_indices} }}
        }}
    }}
}}
Connections: {{
    C: "OO",2,1
    C: "OO",1,0
}}
"#
    );
    let mut scene = Scene::empty();
    kition_scene_exchange::place(&mut scene, kition_scene_fbx::read(file.as_bytes()).unwrap()).unwrap();
    scene.object_named("Fold").unwrap().mesh().unwrap().clone()
}

#[test]
fn face_uvs_use_the_original_corner_slots_across_wires() {
    let mesh = foreign_wires("0,1,2,-1,-1,1,3,2", "ByPolygon", "0,-1,0");
    assert_eq!(mesh.loose_edges, [[1, 4], [3, 5]]);
    assert_eq!(mesh.uvs, [vec![Vec2::ZERO, Vec2::X, Vec2::Y], vec![Vec2::X, Vec2::ONE, Vec2::Y]]);
}

#[test]
fn smooth_faces_ignore_unassigned_wire_normals() {
    for (mapping, indices) in [("ByPolygonVertex", "0,1,0,-1,-1,0,0,2"), ("ByPolygon", "0,-1,0")] {
        let mesh = foreign_wires("0,1,2,-1,-1,1,3,2", mapping, indices);
        assert!(mesh.smooth, "{mapping}");
    }
}

#[test]
fn an_unassigned_face_corner_still_leaves_the_uv_layer_incomplete() {
    let mesh = foreign_wires("0,1,2,-1,-1,1,-1,2", "ByPolygon", "0,-1,0");
    assert!(!mesh.has_uvs());
}
