//! Named attributes stay with their vertices through edits, joins and modifiers.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use kition_scene_model::glam::{Vec3, Vec4};
use kition_scene_model::modifiers::{Modifier, ModifierKind};
use kition_scene_model::{Mesh, ObjectData, Primitive, Scene, VertexAttribute, ops, vertex_data};

/// A colour that is the vertex's own place, so where it went can be told from it.
fn placed(mesh: Mesh) -> Mesh {
    let values = mesh.positions.iter().map(|point| point.extend(0.5)).collect();
    Mesh { attributes: vec![VertexAttribute { name: "place".into(), values }], ..mesh }
}

fn values(mesh: &Mesh) -> &[Vec4] {
    mesh.validate().unwrap();
    assert_eq!(mesh.attributes[0].values.len(), mesh.positions.len());
    &mesh.attributes[0].values
}

#[test]
fn edits_carry_attributes() {
    let sheet = || placed(Primitive::Plane { size: 2.0 }.build().unwrap());
    let mut cut = sheet();
    ops::subdivide(&mut cut, &[0]).unwrap();
    for (value, point) in values(&cut).iter().zip(&cut.positions) {
        assert_eq!(*value, point.extend(0.5), "a new vertex takes the mean of those it lies between");
    }
    let mut raised = sheet();
    ops::extrude_region(&mut raised, &[0], 1.0, Vec3::ZERO).unwrap();
    for (value, point) in values(&raised).iter().zip(&raised.positions) {
        assert_eq!(*value, point.with_z(0.0).extend(0.5), "a copy keeps its vertex's value");
    }
    let mut fewer = cut.clone();
    ops::delete_faces(&mut fewer, &[0, 1]).unwrap();
    for (value, point) in values(&fewer).iter().zip(&fewer.positions) {
        assert_eq!(*value, point.extend(0.5));
    }
    let part = cut.part(&cut.faces[2].iter().copied().collect::<BTreeSet<u32>>(), &[2]).unwrap();
    for (value, point) in values(&part).iter().zip(&part.positions) {
        assert_eq!(*value, point.extend(0.5));
    }
}

#[test]
fn a_joined_mesh_without_the_attribute_reads_zero() {
    let mut joined = placed(Primitive::Plane { size: 2.0 }.build().unwrap());
    joined.append(&Primitive::Plane { size: 1.0 }.build().unwrap());
    assert_eq!(values(&joined)[4..], [Vec4::ZERO; 4]);
    let mut other = Primitive::Plane { size: 1.0 }.build().unwrap();
    other.append(&placed(Primitive::Plane { size: 2.0 }.build().unwrap()));
    assert_eq!(values(&other)[..4], [Vec4::ZERO; 4]);
    assert_eq!(values(&other)[4], other.positions[4].extend(0.5));
}

#[test]
fn modifiers_leave_attributes_for_the_material() {
    let mut scene = Scene::empty();
    let id = scene.add_object("Sheet", ObjectData::mesh(placed(Primitive::Plane { size: 2.0 }.build().unwrap())));
    let mesh = scene.object(id).unwrap().mesh().unwrap().clone();
    let array = Modifier::new(ModifierKind::Array { count: 2, relative_offset: Vec3::new(1.5, 0.0, 0.0), constant_offset: Vec3::ZERO, merge: false });
    let twice = array.apply(&mesh, scene.object(id).unwrap(), &scene);
    assert_eq!(values(&twice).len(), 8);
}

#[test]
fn a_name_gives_an_attribute_before_a_vertex_group() {
    let mut mesh = Primitive::Plane { size: 2.0 }.build().unwrap();
    vertex_data::group_mut(&mut mesh, "wear").unwrap().weights = vec![0.0, 0.25, 0.5, 1.0];
    assert_eq!(vertex_data::named(&mesh, "wear").unwrap()[1], Vec4::new(0.25, 0.25, 0.25, 1.0));
    assert!(vertex_data::named(&mesh, "none").is_none());
    mesh.attributes.push(VertexAttribute { name: "wear".into(), values: vec![Vec4::ONE; 4] });
    assert_eq!(vertex_data::named(&mesh, "wear").unwrap(), [Vec4::ONE; 4]);
}

#[test]
fn attributes_that_do_not_fit_are_refused() {
    let good = placed(Primitive::Plane { size: 2.0 }.build().unwrap());
    let refused = |change: fn(&mut VertexAttribute)| {
        let mut mesh = good.clone();
        change(&mut mesh.attributes[0]);
        vertex_data::check(&mesh).is_err()
    };
    assert!(!refused(|_| {}));
    assert!(refused(|attribute| attribute.name.clear()));
    assert!(refused(|attribute| attribute.values.truncate(3)));
    assert!(refused(|attribute| attribute.values[0].x = f32::NAN));
    let mut twice = good.clone();
    twice.attributes.push(good.attributes[0].clone());
    assert!(vertex_data::check(&twice).is_err());
}
