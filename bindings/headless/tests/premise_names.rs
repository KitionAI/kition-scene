//! Typed names, field-aware carries and object-model limits.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod common;
use common::*;
use kition_kit::KitDocument;
use serde_json::json;

/// After another writer gives a material an object's name, an agent's `object.hide` of
/// `objects: ["C0"]` is refused, naming object.set (a name names nothing for an agent), and the
/// file is unchanged. (By the typed id: premises.rs `object_properties_hold_the_field_they_write`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_hide_by_a_name_a_material_took_is_refused_naming_object_set() {
    let mut doc = scene_doc(2);
    let material = doc.execute("material.new", json!({"name":"M","assign":false})).unwrap()["material"].clone();
    let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
    let (details, basis) = f.inspect().await;
    let cube = ids_by_name(&details)["C0"];
    let other = f.call_by("other", "batch", json!({"ops":[{"op":"set","target":format!("material:{material}"),"field":"name","value":"C0"}]})).await;
    assert!(other.get("error").is_none(), "{other}");
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"object.hide","params":{"objects":["C0"]}}]})).await;
    assert_names_the_kept_way(&refused, "object.set");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    assert!(!object_on_disk(&f.file(), cube).unwrap().get("hidden").and_then(serde_json::Value::as_bool).unwrap_or(false));
    f.shutdown().await;
}

/// After another writer renames or deletes material M, an agent's `material.set` naming
/// `material: "M"` is refused, naming the material's `id`, and the file is unchanged. (What
/// material.set rests on: wasm `declarations_independent` row material.set.)
async fn an_agents_material_write_by_a_name_is_refused(deleted: bool) {
    let mut doc = scene_doc(2);
    let material = doc.execute("material.new", json!({"name":"M","assign":false})).unwrap()["material"].clone();
    let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
    let (_, basis) = f.inspect().await;
    let typed_material = format!("material:{material}");
    let op = if deleted {
        json!({"op":"delete","target":typed_material})
    } else {
        json!({"op":"set","target":typed_material,"field":"name","value":"Away"})
    };
    let other = f.call_by("other", "batch", json!({"ops":[op]})).await;
    assert!(other.get("error").is_none(), "{other}");
    let before = std::fs::read(f.file()).unwrap();
    let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"material.set","params":{"material":"M","roughness":0.9}}]})).await;
    assert_names_the_kept_way(&refused, "`id`");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_material_write_by_a_renamed_name_is_refused_naming_id() {
    an_agents_material_write_by_a_name_is_refused(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_material_write_by_a_deleted_name_is_refused_naming_id() {
    an_agents_material_write_by_a_name_is_refused(true).await;
}

/// A name in a point-or-object member names nothing for an agent: `light.studio {target: "C0"}`
/// after a colleague's rename or delete of C0 is refused, naming `object:<n>`, and the file is
/// unchanged. (The typed id: premise_guards `references_points_do_not_name_objects_but_scalar_references_do`.)
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_light_rig_aimed_at_a_name_is_refused_naming_a_typed_id() {
    for deleted in [false, true] {
        let f = Fixture::new(2);
        let (details, basis) = f.inspect().await;
        let cube = ids_by_name(&details)["C0"];
        if deleted {
            f.colleague(&[("edit.delete", json!({"objects":[cube]}))]);
        } else {
            f.colleague(&[("object.rename", json!({"object":cube,"name":"Away"}))]);
        }
        let before = std::fs::read(f.file()).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[{"command":"light.studio","params":{"target":"C0"}}]})).await;
        assert_names_the_kept_way(&refused, "object:<n>");
        assert_eq!(std::fs::read(f.file()).unwrap(), before);
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parent_rename_carries_no_world_transforms() {
    for outside in [false, true] {
        let mut doc = scene_doc(3);
        let names = typed_ids_by_name(&doc.inspect().unwrap());
        let parent = names["C1"].clone();
        doc.execute("object.parent", json!({"objects":[names["C0"]],"parent":parent})).unwrap();
        let f = Fixture::from_bytes(&doc.save_package().unwrap(), Default::default());
        let (_, basis) = f.inspect().await;
        if outside {
            f.colleague(&[("object.rename", json!({"object":parent,"name":"Renamed"}))]);
        } else {
            let renamed = f.call_by("other", "run", json!({"steps":[{"command":"object.set","params":{"ids":[parent],"name":"Renamed"}}]})).await;
            assert!(entry(&renamed["changes"]["changed"], &parent).get("carries").is_none(), "{renamed}");
        }
        let ran = f.ok("run", json!({"basis":basis,"steps":[{"command":"object.set","params":{"ids":[names["C2"]],"hidden":true}}]})).await;
        assert!(entry(&ran["others"]["changed"], &parent).get("carries").is_none(), "{ran}");
        f.shutdown().await;
    }
}
