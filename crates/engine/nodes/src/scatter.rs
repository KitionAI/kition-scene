//! A node group's result in parts, for pictures: every mesh that is instanced once, with the places
//! it stands in and the instances' own attributes there, instead of one mesh with all of them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use kition_scene_model::glam::{Mat4, Vec4};
use kition_scene_model::modifiers::NodesCall;
use kition_scene_model::placements::{Extent, Part, Placements};
use kition_scene_model::{Bounds, Id, Mesh, SceneError, SharedMesh, parallel};

use crate::field::Scalar;
use crate::geometry::{Geometry, InstancesComponent, MeshComponent};
use crate::ops::Removal;

/// The most places kept: far more than a picture tells apart.
const MAX_PLACES: usize = 16_000_000;

/// A geometry and where it stands.
struct Set<'a> {
    geometry: &'a Geometry,
    places: Vec<Mat4>,
    values: BTreeMap<&'a str, Vec<Vec4>>,
}

/// The sets met so far, and which of them each geometry has.
#[derive(Default)]
struct Sets<'a> {
    sets: Vec<Set<'a>>,
    of: HashMap<*const Geometry, usize>,
    places: usize,
}

/// What a mesh with a corner that is nowhere is refused with.
fn no_number() -> String {
    SceneError::InvalidFile("a vertex position is not a finite number".into()).to_string()
}

fn four(value: Scalar) -> Vec4 {
    value.vector().extend(1.0)
}

impl<'a> Sets<'a> {
    /// Puts the instances of `component` where `from` says. `given` are the attributes of the
    /// instance they are in, which their own come before.
    fn gather(&mut self, component: &'a InstancesComponent, from: Mat4, given: &[(&'a str, Vec4)]) -> Result<(), String> {
        for (index, item) in component.items.iter().enumerate() {
            let mut values: Vec<(&str, Vec4)> = Vec::with_capacity(component.attributes.len() + given.len());
            for (name, attribute) in component.attributes.iter().filter(|(name, _)| !name.starts_with('.')) {
                values.extend(attribute.values.get(index).map(|value| (name.as_str(), four(*value))));
            }
            for (name, value) in given {
                if !values.iter().any(|(known, _)| known == name) {
                    values.push((name, *value));
                }
            }
            self.places += 1;
            if self.places > MAX_PLACES {
                return Err(format!("the geometry would have more than {MAX_PLACES} instances"));
            }
            let place = from * item.transform;
            if let Some(within) = &item.geometry.instances {
                self.gather(within, place, &values)?;
            }
            let own = &*item.geometry;
            if own.mesh.is_none() && own.points.is_none() && own.curves.is_none() {
                continue;
            }
            if !place.is_finite() {
                return Err(no_number());
            }
            let slot = *self.of.entry(Arc::as_ptr(&item.geometry)).or_insert_with(|| {
                self.sets.push(Set { geometry: own, places: Vec::new(), values: BTreeMap::new() });
                self.sets.len() - 1
            });
            let Some(set) = self.sets.get_mut(slot) else { continue };
            for (name, value) in values {
                let column = set.values.entry(name).or_default();
                column.resize(set.places.len(), Vec4::ZERO);
                column.push(value);
            }
            set.places.push(place);
        }
        Ok(())
    }
}

/// A geometry without its instances.
fn alone(geometry: &Geometry) -> Geometry {
    Geometry { mesh: geometry.mesh.clone(), points: geometry.points.clone(), curves: geometry.curves.clone(), instances: None }
}

/// A geometry without its instances as one mesh for each of its materials.
fn dressed(geometry: &Geometry) -> Vec<(Option<Id>, Mesh)> {
    let whole = alone(geometry);
    let mut materials: Vec<Option<Id>> = whole.mesh.as_ref().map(|mesh| mesh.materials.clone()).unwrap_or_default();
    materials.sort_unstable();
    materials.dedup();
    if materials.len() < 2 {
        return vec![(materials.first().copied().flatten(), crate::finish(whole))];
    }
    let part = |(index, material): (usize, &Option<Id>)| {
        let mut mesh: MeshComponent = whole.mesh.clone().unwrap_or_default();
        let faces = mesh.materials.iter().map(|own| own != material).collect();
        mesh.remove(&Removal { faces, remove_orphans: true, ..Removal::default() });
        // Points and curves have no material of their own: they go with the first part.
        let (points, curves) = if index == 0 { (whole.points.clone(), whole.curves.clone()) } else { (None, None) };
        (*material, crate::finish(Geometry { mesh: Some(mesh), points, curves, instances: None }))
    };
    materials.iter().enumerate().map(part).collect()
}

/// Runs the call's node group on its mesh and gives what comes of it in parts.
pub fn scatter(call: &NodesCall<'_>) -> Result<Vec<Part>, String> {
    let output = crate::output(call)?;
    let mut sets = Sets::default();
    if let Some(instances) = &output.instances {
        sets.gather(instances, Mat4::IDENTITY, &[])?;
    }
    let mut parts = Vec::new();
    let mut add = |geometry: &Geometry, placed: Option<Arc<Placements>>| -> Result<(), String> {
        for (material, mesh) in dressed(geometry) {
            if mesh.faces.is_empty() && mesh.loose_edges.is_empty() {
                continue;
            }
            mesh.validate().map_err(|error| error.to_string())?;
            parts.push(Part { mesh: SharedMesh::from(mesh), material, placed: placed.clone() });
        }
        Ok(())
    };
    add(&output, None)?;
    for mut set in sets.sets {
        let count = set.places.len();
        set.values.values_mut().for_each(|column| column.resize(count, Vec4::ZERO));
        let values = set.values.into_iter().map(|(name, column)| (name.to_owned(), column)).collect();
        add(set.geometry, Some(Arc::new(Placements { places: set.places, values })))?;
    }
    Ok(parts)
}

/// Runs the call's node group on its mesh and tells how much [`crate::evaluate`] would make one mesh
/// of. Fails when that would.
pub fn measure(call: &NodesCall<'_>) -> Result<Extent, String> {
    let output = crate::output(call)?;
    crate::eval::check_laid_out(&output)?;
    let mut sets = Sets::default();
    if let Some(instances) = &output.instances {
        sets.gather(instances, Mat4::IDENTITY, &[])?;
    }
    let mut extent = Extent { vertices: 0, faces: 0, bounds: Bounds::EMPTY };
    let mut add = |geometry: &Geometry, places: &[Mat4]| {
        let mesh = crate::finish(alone(geometry));
        mesh.validate().map_err(|error| error.to_string())?;
        extent.vertices = extent.vertices.saturating_add(mesh.positions.len().saturating_mul(places.len()));
        extent.faces = extent.faces.saturating_add(mesh.faces.len().saturating_mul(places.len()));
        extent.bounds = parallel::map(places, 64, |place| mesh.bounds(*place)).into_iter().fold(extent.bounds, Bounds::union);
        let finite = extent.bounds.is_empty() || extent.bounds.min.is_finite() && extent.bounds.max.is_finite();
        if finite { Ok(()) } else { Err(no_number()) }
    };
    add(&output, &[Mat4::IDENTITY])?;
    for set in &sets.sets {
        add(set.geometry, &set.places)?;
    }
    Ok(extent)
}
