//! Whole property keys from a scene where only individual axes have curves.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::{ActorId, DocId, KDM_VERSION, KdmState, Origin};
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::{ObjectData, Property, Scene, glam::vec3};
use serde_json::json;

#[test]
fn unkeyed_components_survive_agent_key_edits() {
    kition_scene_kit::agent_reads(true);
    let mut scene = Scene::empty();
    let id = scene.add_object("Pack", ObjectData::Empty { size: 0.1 });
    for (frame, height, width) in [(1., -1.25, 1.5), (9., -1., 2.)] {
        let pack = scene.object_mut(id).unwrap();
        pack.location = vec3(-0.5, 0.75, height);
        pack.scale = vec3(width, 0.5, 1.25);
        scene.insert_key(id, Property::Location, frame).unwrap();
        scene.insert_key(id, Property::Scale, frame).unwrap();
    }
    scene.animation.channels.retain(|c| matches!((c.property, c.index), (Property::Location, 2) | (Property::Scale, 0)));
    scene.go_to_frame(5.);
    let (kdm_state, _) = KdmState::create_with(kition_scene_kdm::schema(), DocId::new(), ActorId::random(), &Origin::system("create"), |tx| {
        kition_scene_kdm::write::write_scene(tx, &scene)
    })
    .unwrap();
    let file = kition_scene_kscene::Container {
        meta: kition_scene_kscene::Meta {
            kdm: KDM_VERSION,
            schema_version: kdm_state.schema().schema_version,
            doc_id: kdm_state.doc_id().to_string(),
            ..Default::default()
        },
        content: kdm_state.content_snapshot().unwrap(),
        ..Default::default()
    };
    let mut doc = SceneDocument::open("Pack.kscene", &kition_scene_kscene::write(&file).unwrap()).unwrap();
    let read = doc.agent_inspect().unwrap();
    let channels = read["animation"]["channels"].as_array().unwrap();
    for (property, first, last) in
        [("location", json!([-0.5, 0.75, -1.25]), json!([-0.5, 0.75, -1.0])), ("scale", json!([1.5, 0.5, 1.25]), json!([2.0, 0.5, 1.25]))]
    {
        let track = channels.iter().find(|c| c["property"] == property).unwrap();
        assert_eq!(track["keys"][0]["value"], first);
        assert_eq!(track["keys"][1]["value"], last);
        for key in track["keys"].as_array().unwrap() {
            doc.execute_as(
                "animation.setKey",
                json!({"id":track["id"], "property":property, "frame":key["frame"], "value":key["value"]}),
                &Origin::agent("agent:edit"),
            )
            .unwrap();
        }
    }
    let saved = SceneDocument::open("Saved.kscene", &doc.save_package().unwrap()).unwrap();
    for frame in [1., 5., 9.] {
        assert_eq!(saved.scene().at_frame(frame).world_matrix(id).unwrap(), scene.at_frame(frame).world_matrix(id).unwrap());
    }
}
