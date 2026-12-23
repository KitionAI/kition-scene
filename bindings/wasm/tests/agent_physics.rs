//! Cloth, soft bodies, joints and force fields as an agent works with them: objects by typed ids,
//! nothing selected, and the simulation kept in the scene by `physics.bakeToKeys`. Rigid bodies
//! alone are in `physics_keys.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::session::KitSessionDocument;
use kition_scene_kit::SceneDocument;
use kition_scene_model::glam::Vec3;
use serde_json::{Value, json};

const LAST: i32 = 48;

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute_as(command, params.clone(), &Origin::agent("agent:physics")).unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

/// What `command` is refused with; the scene stays as it was.
fn refused(doc: &mut SceneDocument, command: &str, params: Value) -> String {
    let before = doc.scene().clone();
    let error = doc.execute_as(command, params.clone(), &Origin::agent("agent:physics")).expect_err(&format!("{command} {params} ran"));
    assert_eq!(doc.scene(), &before, "a refusal changes nothing");
    error.to_string()
}

fn person(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params.clone()).unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

/// An empty scene simulated from frame 1 to [`LAST`].
fn empty() -> SceneDocument {
    let mut doc = SceneDocument::create("Physics.kscene", 96, 54).unwrap();
    let ids: Vec<Value> = doc.agent_inspect().unwrap()["objects"].as_array().unwrap().iter().map(|object| object["id"].clone()).collect();
    run(&mut doc, "edit.delete", json!({ "ids": ids }));
    run(&mut doc, "physics.world.set", json!({ "frameStart": 1, "frameEnd": LAST }));
    doc
}

fn made(doc: &mut SceneDocument, params: Value) -> Value {
    run(doc, "mesh.add", params)["id"].clone()
}

fn object<'a>(read: &'a Value, id: &Value) -> &'a Value {
    read["objects"].as_array().unwrap().iter().find(|object| object["id"] == *id).unwrap_or_else(|| panic!("no {id}"))
}

/// Where every vertex of `id` is drawn at `frame`, in the world.
fn drawn(doc: &mut SceneDocument, id: &Value, frame: i32) -> Vec<Vec3> {
    person(doc, "frame.set", json!({ "frame": frame }));
    let key: u32 = id.as_str().unwrap().strip_prefix("object:").unwrap().parse().unwrap();
    let scene = doc.scene();
    let world = scene.world_matrix(key).unwrap();
    let mesh = scene.object(key).unwrap().evaluated_mesh(scene).unwrap();
    mesh.positions.iter().map(|point| world.transform_point3(*point)).collect()
}

fn motion(doc: &mut SceneDocument, id: &Value) -> Vec<Vec<Vec3>> {
    (1..=LAST).map(|frame| drawn(doc, id, frame)).collect()
}

/// The farthest any vertex is from where it should be, over all frames.
fn apart(got: &[Vec<Vec3>], wanted: &[Vec<Vec3>]) -> f32 {
    assert_eq!(got.len(), wanted.len());
    let vertices = got.iter().flatten().zip(wanted.iter().flatten());
    vertices.map(|(got, wanted)| got.distance(*wanted)).fold(0.0, f32::max)
}

/// A sheet of 2 m, 0.9 m above the middle of a ball of 0.6 m.
fn sheet_over_a_ball() -> (SceneDocument, Value, Value) {
    let mut doc = empty();
    let ball = made(&mut doc, json!({ "shape": "uvSphere", "radius": 0.6, "name": "Ball" }));
    let sheet =
        made(&mut doc, json!({ "shape": "grid", "size": 2, "xSubdivisions": 12, "ySubdivisions": 12, "location": [0, 0, 0.9], "name": "Sheet" }));
    run(&mut doc, "physics.collision.add", json!({ "ids": [ball] }));
    run(&mut doc, "physics.cloth.add", json!({ "ids": [sheet], "quality": 4 }));
    (doc, sheet, ball)
}

#[test]
fn cloth_falls_over_a_ball_and_keeps_its_shapes() {
    let (mut watched, sheet, _) = sheet_over_a_ball();
    person(&mut watched, "physics.bake", json!({}));
    let wanted = motion(&mut watched, &sheet);

    let (mut doc, sheet, ball) = sheet_over_a_ball();
    let before = doc.scene().clone();
    let answer = run(&mut doc, "physics.bakeToKeys", json!({}));
    assert_eq!((&answer["ids"], &answer["frameStart"], &answer["frameEnd"]), (&json!([sheet]), &json!(1), &json!(LAST)), "{answer}");
    let kept = motion(&mut doc, &sheet);
    // The keyed shapes are the simulated ones, within a share of the sheet's 2 m.
    let far = apart(&kept, &wanted);
    assert!(far < 0.009, "{far} m from the simulation");
    // It lies on the ball: none of it is inside, its middle is on top, and its corners hang.
    let (first, last) = (&kept[0], &kept[LAST as usize - 1]);
    assert!(first.iter().all(|point| (point.z - 0.9).abs() < 1e-4), "flat at the first frame");
    assert!(last.iter().all(|point| point.length() > 0.57), "nothing goes through the ball");
    let top = last.iter().map(|point| point.z).fold(f32::NEG_INFINITY, f32::max);
    let low = last.iter().map(|point| point.z).fold(f32::INFINITY, f32::min);
    assert!((0.57..0.7).contains(&top) && low < 0.2, "from {low} to {top} m");

    // Read: a plain mesh with a shape for the frames that need one; only the ball is physics.
    let read = doc.agent_inspect().unwrap();
    let shapes = object(&read, &sheet)["shapeKeys"].as_array().unwrap().len();
    assert!(shapes > 3 && shapes < LAST as usize, "{shapes} shapes");
    assert_eq!(read["physics"]["objects"].as_array().unwrap().iter().map(|body| &body["id"]).collect::<Vec<_>>(), [&ball]);

    // Saved and opened again it moves alike, with nothing to simulate, and the model has the shapes.
    let bytes = doc.save_package().unwrap();
    let mut reopened = SceneDocument::open("Physics.kscene", &bytes).unwrap();
    assert!(apart(&motion(&mut reopened, &sheet), &kept) < 1e-5);
    let model = person(&mut reopened, "file.export", json!({ "format": "gltf" }));
    let still = person(&mut sheet_over_a_ball().0, "file.export", json!({ "format": "gltf" }));
    let length = |answer: &Value| answer["base64"].as_str().unwrap().len();
    assert!(length(&model) > length(&still) + shapes * 13 * 13 * 12, "{} for {}", length(&model), length(&still));

    // Simulated again from the first shape: the same, in place of the old shapes.
    run(&mut doc, "physics.cloth.add", json!({ "ids": [sheet], "quality": 4 }));
    run(&mut doc, "physics.bakeToKeys", json!({ "ids": [sheet] }));
    let far = apart(&motion(&mut doc, &sheet), &wanted);
    assert!(far < 0.02, "{far} m from the first simulation");
    assert!(object(&doc.agent_inspect().unwrap(), &sheet)["shapeKeys"].as_array().unwrap().len() < shapes + 5);

    // One step each.
    for command in ["edit.undo"; 3] {
        run(&mut doc, command, json!({}));
    }
    assert_eq!(doc.scene().objects, before.objects);
    assert_eq!(doc.scene().animation.channels, before.animation.channels);
}

#[test]
fn a_flag_holds_at_its_pins_and_blows_in_the_wind() {
    let mut doc = empty();
    let flag = made(&mut doc, json!({ "shape": "grid", "size": 1, "xSubdivisions": 8, "ySubdivisions": 8, "rotation": [90, 0, 0], "name": "Flag" }));
    let start = drawn(&mut doc, &flag, 1);
    let pins: Vec<usize> = (0..start.len()).filter(|vertex| start[*vertex].x < -0.499).collect();
    assert_eq!(pins.len(), 9);
    run(&mut doc, "vertexGroup.assign", json!({ "id": flag, "name": "Pins", "vertices": pins }));
    assert_eq!(object(&doc.agent_inspect().unwrap(), &flag)["vertexGroups"], json!([{ "name": "Pins", "vertices": 9 }]));
    // Along Y, across the flag.
    let wind = run(&mut doc, "physics.field.new", json!({ "kind": "wind", "strength": 60, "rotation": [-90, 0, 0], "name": "Wind" }));
    assert_eq!(wind.as_object().unwrap().len(), 1, "its id alone: {wind}");
    run(&mut doc, "physics.cloth.add", json!({ "ids": [flag], "pinGroup": "Pins" }));
    run(&mut doc, "physics.bakeToKeys", json!({ "ids": [flag] }));
    let kept = motion(&mut doc, &flag);
    for (frame, points) in kept.iter().enumerate() {
        for pin in &pins {
            assert!(points[*pin].distance(start[*pin]) < 1e-3, "pin {pin} at frame {}", frame + 1);
        }
    }
    let blown = (0..start.len()).map(|vertex| kept[LAST as usize - 1][vertex].y).fold(f32::NEG_INFINITY, f32::max);
    assert!(blown > 0.2, "its free side goes with the wind: {blown} m");

    // Weight 0 takes a vertex out; a group goes by its name.
    run(&mut doc, "vertexGroup.assign", json!({ "id": flag, "name": "Pins", "vertices": [pins[0]], "weight": 0 }));
    assert_eq!(object(&doc.agent_inspect().unwrap(), &flag)["vertexGroups"], json!([{ "name": "Pins", "vertices": 8 }]));
    run(&mut doc, "vertexGroup.remove", json!({ "id": flag, "name": "Pins" }));
    assert!(object(&doc.agent_inspect().unwrap(), &flag)["vertexGroups"].is_null());
    run(&mut doc, "physics.field.remove", json!({ "ids": [wind["id"]] }));
    assert_eq!(doc.agent_inspect().unwrap()["physics"]["objects"], json!([]));
}

#[test]
fn a_soft_body_falls_and_is_pressed_by_the_ground() {
    let mut doc = empty();
    let ground = made(&mut doc, json!({ "shape": "plane", "size": 6, "name": "Ground" }));
    let jelly = made(&mut doc, json!({ "shape": "grid", "size": 1, "xSubdivisions": 6, "ySubdivisions": 6, "location": [0, 0, 1], "name": "Jelly" }));
    run(&mut doc, "physics.collision.add", json!({ "ids": [ground] }));
    run(&mut doc, "physics.softBody.add", json!({ "ids": [jelly], "goal": false, "bending": 1 }));
    run(&mut doc, "physics.bakeToKeys", json!({}));
    let kept = motion(&mut doc, &jelly);
    let mean = |points: &[Vec3]| points.iter().map(|point| point.z).sum::<f32>() / points.len() as f32;
    assert!(mean(&kept[0]) > 0.99, "{}", mean(&kept[0]));
    assert!((-0.1..0.3).contains(&mean(&kept[LAST as usize - 1])), "on the ground: {}", mean(&kept[LAST as usize - 1]));
}

#[test]
fn bodies_swing_on_a_joint() {
    let mut doc = empty();
    let hook = made(&mut doc, json!({ "shape": "cube", "size": 0.2, "location": [0, 0, 2], "name": "Hook" }));
    let weight = made(&mut doc, json!({ "shape": "cube", "size": 0.4, "location": [1, 0, 2], "name": "Weight" }));
    run(&mut doc, "physics.rigidBody.add", json!({ "ids": [hook], "kind": "passive" }));
    run(&mut doc, "physics.rigidBody.add", json!({ "ids": [weight], "kind": "active" }));
    let joints = run(&mut doc, "physics.constraint.connect", json!({ "ids": [hook, weight], "kind": "point" }));
    let joint = joints["ids"][0].clone();
    assert_eq!(joints, json!({ "ids": [joint] }));
    assert!(joint.as_str().unwrap().starts_with("object:"));
    // At the hook, not halfway.
    run(&mut doc, "object.transform", json!({ "ids": [joint], "location": [0, 0, 2] }));
    run(&mut doc, "physics.constraint.add", json!({ "ids": [joint], "object1": hook, "object2": weight, "disableCollisions": true }));
    let settings = doc.agent_inspect().unwrap()["physics"]["objects"].as_array().unwrap().iter().find(|body| body["id"] == joint).unwrap().clone();
    assert_eq!((&settings["rigidConstraint"]["object1"], &settings["rigidConstraint"]["object2"]), (&hook, &weight), "{settings}");
    run(&mut doc, "physics.bakeToKeys", json!({}));
    let middle = |points: Vec<Vec3>| points.iter().sum::<Vec3>() / points.len() as f32;
    let mut lowest = f32::INFINITY;
    for frame in 1..=LAST {
        let place = middle(drawn(&mut doc, &weight, frame));
        let length = place.distance(Vec3::new(0.0, 0.0, 2.0));
        assert!((length - 1.0).abs() < 0.05, "it stays 1 m from the hook: {length} at frame {frame}");
        lowest = lowest.min(place.z);
    }
    assert!(lowest < 1.2, "and swings down: {lowest}");
}

#[test]
fn what_cannot_be_simulated_is_refused_with_the_way() {
    let (mut doc, sheet, ball) = sheet_over_a_ball();
    let said = refused(&mut doc, "physics.bakeToKeys", json!({ "ids": [ball] }));
    assert!(said.contains("Ball is not moved by the simulation") && said.contains("cloth or a soft body"), "{said}");
    let said = refused(&mut doc, "physics.softBody.add", json!({ "ids": [sheet] }));
    assert!(said.contains("cloth"), "{said}");
    let said = refused(&mut doc, "vertexGroup.assign", json!({ "id": sheet, "name": "Pins" }));
    assert!(said.contains("`vertices` is required") && !said.contains("selection"), "{said}");
    // A person's own shape, keyed, would move the sheet on top of the simulation.
    person(&mut doc, "shapeKey.add", json!({ "object": "Sheet", "name": "Fold", "expression": { "z": "x" } }));
    person(&mut doc, "shapeKey.insertKey", json!({ "object": "Sheet", "name": "Fold", "frame": 5 }));
    let said = refused(&mut doc, "physics.bakeToKeys", json!({}));
    assert!(said.contains("Fold") && said.contains("animated"), "{said}");
}
