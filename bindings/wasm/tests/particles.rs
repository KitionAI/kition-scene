//! Particle systems through commands, as the agent and the Particles panel drive them: emitters
//! and hair added and set, particles worked out at any frame from the seed (the same after a
//! save), Particle Edit grooming as one undo step that the file keeps, instances and hair in
//! pictures and exports, and a click on a particle selecting its emitter.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::tools::{KitTools, PointerAction, PointerButton, ToolMods, ToolPointer};
use kition_scene_kit::SceneDocument;
use serde_json::{Value, json};

fn run(doc: &mut SceneDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn reopen(doc: &mut SceneDocument) -> SceneDocument {
    SceneDocument::open("t.kscene", &doc.save_file(None).unwrap()).unwrap()
}

/// The starter scene without its cube, and a default plane.
fn plane() -> SceneDocument {
    let mut doc = SceneDocument::create("Particles.kscene", 640, 480).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addPlane", json!({}));
    doc
}

fn decode(base64: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let clean: Vec<u8> = base64.bytes().filter(|byte| *byte != b'=').collect();
    for chunk in clean.chunks(4) {
        let mut value = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            value |= (TABLE.iter().position(|item| item == byte).unwrap() as u32) << (18 - 6 * index);
        }
        out.extend(value.to_be_bytes().iter().skip(1).take(chunk.len() - 1));
    }
    out
}

/// The objects (`o` lines) and vertices (`v` lines) of an OBJ export: of the objects `only`
/// names, or the whole scene.
fn obj(doc: &mut SceneDocument, only: Option<&str>) -> (usize, usize) {
    let exported = run(
        doc,
        "file.export",
        match only {
            Some(name) => json!({ "format": "obj", "ids": [name] }),
            None => json!({ "format": "obj" }),
        },
    );
    let text = String::from_utf8(decode(exported["base64"].as_str().unwrap())).unwrap();
    (text.lines().filter(|line| line.starts_with("o ")).count(), text.lines().filter(|line| line.starts_with("v ")).count())
}

#[test]
fn an_emitter_matches_the_reference_counts_at_any_frame_and_after_a_save() {
    let mut doc = plane();
    let added = run(&mut doc, "particle.add", json!({}));
    assert_eq!(added["name"], "ParticleSystem");
    assert_eq!(doc.inspect().unwrap()["particles"][0]["count"], 1000);
    // The default emitter on this plane: 46 alive at frame 10, 247 at frame 50.
    let at_10 = run(&mut doc, "particle.stats", json!({ "frame": 10 }));
    let at_50 = run(&mut doc, "particle.stats", json!({ "frame": 50 }));
    assert_eq!((at_10["alive"].as_u64(), at_50["alive"].as_u64()), (Some(46), Some(247)));
    assert!((at_50["meanPosition"][2].as_f64().unwrap() + 5.3187).abs() < 0.01, "{at_50}");
    // Particles are derived: none in the file, the same after opening it.
    let mut again = reopen(&mut doc);
    run(&mut again, "select.objects", json!({ "objects": "Plane" }));
    assert_eq!(run(&mut again, "particle.stats", json!({ "frame": 50 })), at_50);
    // Any frame at once, and a different seed differs.
    run(&mut doc, "frame.set", json!({ "frame": 120 }));
    let jumped = run(&mut doc, "particle.stats", json!({}));
    assert_eq!(jumped, run(&mut doc, "particle.stats", json!({ "frame": 120 })));
    run(&mut doc, "particle.set", json!({ "seed": 3 }));
    assert_ne!(run(&mut doc, "particle.stats", json!({}))["meanPosition"], jumped["meanPosition"]);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(run(&mut doc, "particle.stats", json!({})), jumped);
    // Settings are checked.
    assert!(doc.execute("particle.set", json!({ "lifetimeRandom": 2 })).is_err());
    assert!(doc.execute("particle.set", json!({ "emitFrom": "edges" })).is_err());
    assert!(doc.execute("particle.add", json!({ "object": "Light" })).is_err(), "only meshes emit");
    run(&mut doc, "particle.remove", json!({}));
    assert_eq!(doc.inspect().unwrap()["particles"], json!([]));
}

fn rising_with_drag() -> SceneDocument {
    let mut doc = plane();
    run(&mut doc, "particle.add", json!({ "count": 1, "frameEnd": 1, "normalVelocity": 4, "timestep": 100, "gravity": 0, "drag": 5 }));
    doc
}

#[test]
fn particle_partial_step_does_not_restart_the_flight() {
    let mut doc = rising_with_drag();
    let at = |doc: &mut SceneDocument, frame: f64| run(doc, "particle.stats", json!({ "frame": frame }));
    let full = at(&mut doc, 2.0);
    let next = at(&mut doc, 2.0001);
    assert!((full["meanSpeed"].as_f64().unwrap() - 2.0).abs() < 1e-5);
    assert!(next["meanSpeed"].as_f64().unwrap() < 2.0, "a particle sped up under drag: {next}");
    // One 100 ms step reaches 0.3 m at 2 m/s. Another 50 ms adds 0.0875 m.
    let half = at(&mut doc, 2.5);
    assert!((half["meanPosition"][2].as_f64().unwrap() - 0.3875).abs() < 1e-5, "{half}");
    assert!((half["meanSpeed"].as_f64().unwrap() - 1.5).abs() < 1e-5, "{half}");
    assert_eq!(at(&mut doc, 2.0), full);
}

#[test]
fn particle_partial_step_reaches_the_collider_in_order() {
    let mut doc = rising_with_drag();
    run(&mut doc, "object.addPlane", json!({ "name": "Ceiling", "size": 20, "location": [0, 0, 0.39] }));
    run(&mut doc, "particle.set", json!({ "object": "Plane", "colliders": ["Ceiling"], "dieOnCollision": true }));
    let alive = |doc: &mut SceneDocument, frame: f64| run(doc, "particle.stats", json!({ "object": "Plane", "frame": frame }))["alive"].clone();
    assert_eq!(alive(&mut doc, 2.6), 0);
    assert_eq!(alive(&mut doc, 2.5), 1, "the particle hit the ceiling too early");
}

#[test]
fn particle_partial_step_meets_a_collider_at_the_top_of_the_flight() {
    let mut doc = plane();
    let settings = json!({ "count": 1, "frameStart": 1.5, "frameEnd": 1.5, "normalVelocity": 0.75, "timestep": 100 });
    run(&mut doc, "particle.add", settings);
    // The particle turns round 28.7 mm up, between two whole steps.
    run(&mut doc, "object.addPlane", json!({ "name": "Ceiling", "size": 20, "location": [0, 0, 0.027] }));
    run(&mut doc, "particle.set", json!({ "object": "Plane", "colliders": ["Ceiling"], "dieOnCollision": true }));
    let at = |doc: &mut SceneDocument, frame: f64| run(doc, "particle.stats", json!({ "object": "Plane", "frame": frame }));
    for frame in [2.0, 2.25, 2.5, 3.0, 2.5, 2.25] {
        assert_eq!(at(&mut doc, frame)["alive"], if frame < 2.1 { 1 } else { 0 }, "at frame {frame}");
    }
    // Bouncing, it stays under the ceiling at every frame.
    run(&mut doc, "particle.set", json!({ "object": "Plane", "dieOnCollision": false, "bounce": 1 }));
    for frame in [2.25, 2.3, 2.4, 2.5, 2.75, 3.0] {
        let shown = at(&mut doc, frame);
        assert_eq!(shown["alive"], 1);
        assert!(shown["meanPosition"][2].as_f64().unwrap() < 0.027, "above the ceiling at frame {frame}: {shown}");
    }
    // A ceiling that the path does not reach changes nothing.
    run(&mut doc, "object.transform", json!({ "objects": ["Ceiling"], "location": [0, 0, 0.029] }));
    run(&mut doc, "particle.set", json!({ "object": "Plane", "dieOnCollision": true }));
    assert_eq!(at(&mut doc, 3.0)["alive"], 1);
}

#[test]
fn particle_partial_step_never_turns_round_under_drag_alone() {
    let mut doc = rising_with_drag();
    // Drag takes more than all the speed in one step of 100 ms.
    for drag in [12.5, 40.0, 1e30] {
        run(&mut doc, "particle.set", json!({ "object": "Plane", "drag": drag }));
        let mut last = (0.0, 4.0);
        for frame in [1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 40.0] {
            let shown = run(&mut doc, "particle.stats", json!({ "object": "Plane", "frame": frame }));
            let now = (shown["meanPosition"][2].as_f64().unwrap(), shown["meanSpeed"].as_f64().unwrap());
            assert!(now.0 >= last.0 - 1e-6 && now.1 <= last.1 + 1e-6, "drag {drag} at frame {frame}: {now:?} after {last:?}");
            last = now;
        }
        if drag < 100.0 {
            // It comes to rest near velocity / drag; whole steps fall short of it by half at most.
            assert!((0.45..=1.0).contains(&(last.0 * drag / 4.0)), "drag {drag}: {last:?}");
        }
    }
}

#[test]
fn colliders_stop_the_fall_and_let_go_when_deleted() {
    let mut doc = plane();
    run(&mut doc, "object.addPlane", json!({ "name": "Floor", "size": 20, "location": [0, 0, -1] }));
    run(&mut doc, "select.objects", json!({ "objects": "Plane" }));
    run(&mut doc, "particle.add", json!({ "colliders": ["Floor"] }));
    let stats = run(&mut doc, "particle.stats", json!({ "frame": 60 }));
    assert!(stats["meanPosition"][2].as_f64().unwrap() > -1.0, "{stats}");
    run(&mut doc, "particle.set", json!({ "dieOnCollision": true }));
    let dying = run(&mut doc, "particle.stats", json!({ "frame": 60 }));
    assert!(dying["alive"].as_u64() < stats["alive"].as_u64(), "{dying} {stats}");
    run(&mut doc, "edit.delete", json!({ "objects": "Floor" }));
    assert_eq!(doc.inspect().unwrap()["particles"][0]["colliders"], Value::Null);
    let free = run(&mut doc, "particle.stats", json!({ "object": "Plane", "frame": 60 }));
    assert!(free["meanPosition"][2].as_f64().unwrap() < -1.0, "{free}");
}

#[test]
fn hair_is_groomed_in_one_undo_step_and_the_file_keeps_it() {
    let mut doc = SceneDocument::create("Hair.kscene", 640, 480).unwrap();
    run(&mut doc, "edit.delete", json!({ "objects": "Cube" }));
    run(&mut doc, "object.addUvSphere", json!({}));
    run(&mut doc, "particle.add", json!({ "kind": "hair", "hairLength": 1, "count": 400 }));
    let grown = run(&mut doc, "particle.stats", json!({}));
    assert_eq!((grown["strands"].as_u64(), grown["meanLength"].as_f64()), (Some(400), Some(1.0)));
    run(&mut doc, "view.front", json!({}));
    run(&mut doc, "view.frameSelected", json!({}));
    run(&mut doc, "mode.particleEdit", json!({}));
    assert_eq!(doc.inspect().unwrap()["mode"]["mode"], "particleEdit");
    let (x, y) = (f64::from(doc.width()) / 2.0, f64::from(doc.height()) / 2.0);
    // A comb stroke across the sphere keeps lengths; cut shortens.
    let combed = run(&mut doc, "particleEdit.stroke", json!({ "kind": "comb", "radius": 150, "points": [[x - 150.0, y], [x, y], [x + 150.0, y]] }));
    assert!(combed["touched"].as_u64().unwrap() > 10, "{combed}");
    let after_comb = run(&mut doc, "particle.stats", json!({}));
    assert!(after_comb["groomed"].as_bool().unwrap());
    assert!((after_comb["meanLength"].as_f64().unwrap() - 1.0).abs() < 1e-3, "{after_comb}");
    run(&mut doc, "particleEdit.stroke", json!({ "kind": "cut", "radius": 2000, "strength": 1, "points": [[x, y]] }));
    let cut = run(&mut doc, "particle.stats", json!({}));
    assert!(cut["meanLength"].as_f64().unwrap() < 0.95, "{cut}");
    // The file keeps the groom; undo takes back one stroke.
    let reopened = run(&mut reopen(&mut doc), "particle.stats", json!({ "object": "Sphere" }));
    assert_eq!(reopened, cut);
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(run(&mut doc, "particle.stats", json!({})), after_comb);
    // The pointer grooms too: a drag is one step.
    let event = |action, x: f64, y: f64| ToolPointer {
        action,
        x,
        y,
        mods: ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: PointerButton::default(),
        clicks: 1,
    };
    run(&mut doc, "particleEdit.brush", json!({ "kind": "length", "radius": 2000, "strength": 1 }));
    doc.pointer(&event(PointerAction::Down, x, y)).unwrap();
    doc.pointer(&event(PointerAction::Drag, x + 10.0, y)).unwrap();
    doc.pointer(&event(PointerAction::Drag, x + 20.0, y)).unwrap();
    doc.pointer(&event(PointerAction::Up, x + 20.0, y)).unwrap();
    let longer = run(&mut doc, "particle.stats", json!({}));
    assert!(longer["meanLength"].as_f64().unwrap() > 1.0, "{longer}");
    assert_eq!(doc.inspect().unwrap()["undo"], "Groom");
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(run(&mut doc, "particle.stats", json!({})), after_comb);
    // Changing the count regrows the hair: the groom goes.
    run(&mut doc, "mode.particleEdit", json!({ "on": false }));
    let set = run(&mut doc, "particle.set", json!({ "count": 500 }));
    assert_eq!(set["groomDropped"], true);
    assert_eq!(run(&mut doc, "particle.stats", json!({}))["groomed"], false);
    // Children multiply the strands.
    run(&mut doc, "particle.set", json!({ "children": "simple", "childCount": 4 }));
    assert_eq!(run(&mut doc, "particle.stats", json!({}))["strands"], 2500);
}

#[test]
fn particles_show_in_pictures_and_exports_and_select_their_emitter() {
    let mut doc = plane();
    let (objects, vertices) = obj(&mut doc, None);
    // One particle that drifts along +X for 5 m and never falls, 2 m wide.
    run(
        &mut doc,
        "particle.add",
        json!({ "count": 1, "emitFrom": "verts", "frameStart": 1, "frameEnd": 1, "lifetime": 500, "normalVelocity": 0, "gravity": 0, "objectVelocity": [1.25, 0, 0], "size": 2 }),
    );
    run(&mut doc, "frame.set", json!({ "frame": 101 }));
    // Exports bake the halo; an export of the emitter alone takes its particles with it.
    assert_eq!(obj(&mut doc, None), (objects + 1, vertices + 6));
    run(&mut doc, "select.objects", json!({ "objects": "Plane" }));
    assert_eq!(obj(&mut doc, Some("Plane")).0, 2);
    // The viewport draws it where the particle is; a click there selects the plane.
    run(&mut doc, "view.top", json!({}));
    run(&mut doc, "edit.deselectAll", json!({}));
    let projector = doc.session().editor.view.projector(doc.scene(), doc.width(), doc.height());
    let screen = projector.to_screen(projector.view_projection() * kition_scene_model::glam::Vec4::new(4.0, -1.0, 0.0, 1.0));
    doc.select_tool("select", 1.0).unwrap();
    let event = |action| ToolPointer {
        action,
        x: f64::from(screen.x),
        y: f64::from(screen.y),
        mods: ToolMods::default(),
        pressure: 1.0,
        zoom: 1.0,
        button: PointerButton::default(),
        clicks: 1,
    };
    doc.pointer(&event(PointerAction::Down)).unwrap();
    doc.pointer(&event(PointerAction::Up)).unwrap();
    let plane_id = doc.scene().object_named("Plane").unwrap().id;
    assert_eq!(doc.inspect().unwrap()["selection"]["active"], plane_id);
    // Instances: a copy of a cone at each particle; Convert makes them a real mesh.
    run(&mut doc, "object.addCone", json!({ "name": "Spike", "location": [0, 0, 5] }));
    run(&mut doc, "select.objects", json!({ "objects": "Plane" }));
    run(
        &mut doc,
        "particle.set",
        json!({ "count": 20, "frameEnd": 20, "renderAs": "object", "instanceObject": "Spike", "size": 0.3, "rotationRandom": 1 }),
    );
    let converted = run(&mut doc, "particle.convert", json!({}));
    let cone = doc.scene().object_named("Spike").unwrap().mesh().unwrap().faces.len();
    assert_eq!(converted["faces"].as_u64().unwrap() as usize, cone * 20);
    // A camera render shows them.
    let png = doc.render_png(1).unwrap();
    assert!(png.len() > 100);
}

#[test]
fn strand_material_round_trips_and_counts_as_in_use() {
    let mut doc = plane();
    let slot = run(&mut doc, "material.new", json!({"name":"Velvet","assign":false,"sheenColor":[0.2,0.1,0.0],"sheenRoughness":0.7}));
    let added = run(&mut doc, "particle.add", json!({"kind":"hair","material":"Velvet","count":4,"lengthGroup":"Short"}));
    assert_eq!(added["material"], slot["material"]);
    let mut doc = reopen(&mut doc);
    let particles = &doc.inspect().unwrap()["particles"][0];
    assert_eq!(particles["material"], slot["material"]);
    assert_eq!(particles["lengthGroup"], "Short");
    let material = doc.scene().materials.iter().find(|m| m.name == "Velvet").unwrap();
    assert_eq!(material.sheen_color.to_array(), [0.2, 0.1, 0.]);
    assert_eq!(material.sheen_roughness, 0.7);
    assert!(doc.execute("material.delete", json!({"material":"Velvet"})).is_err());
    run(&mut doc, "material.delete", json!({"material":"Velvet","force":true}));
    assert!(doc.inspect().unwrap()["particles"][0]["material"].is_null());
    run(&mut doc, "edit.undo", json!({}));
    assert_eq!(doc.inspect().unwrap()["particles"][0]["material"], slot["material"]);
}

#[test]
fn hair_profile_and_camera_filter_round_trip_through_commands() {
    let mut doc = plane();
    run(
        &mut doc,
        "particle.add",
        json!({
            "kind":"hair", "count":4, "children":"interpolated", "childCount":3,
            "showParents":false, "tipWidth":0.001, "closeTip":false,
            "childLengthFactor":0.7, "childLengthThreshold":0.4, "strandShape":-0.2,
            "clumpShape":0.35, "strandRoughness":0.01, "roughnessScale":0.5
        }),
    );
    run(&mut doc, "render.set", json!({"filterScale":1.5}));
    let mut again = reopen(&mut doc);
    let state = again.inspect().unwrap();
    assert_eq!(state["render"]["filterScale"], 1.5);
    let system = &state["particles"][0];
    assert_eq!(system["showParents"], false);
    assert_eq!(system["closeTip"], false);
    assert_eq!(system["roughnessScale"], 0.5);
    assert!((system["tipWidth"].as_f64().unwrap() - 0.001).abs() < 1e-8);
    run(&mut again, "select.objects", json!({"objects":"Plane"}));
    assert_eq!(run(&mut again, "particle.stats", json!({}))["strands"], 12);
    run(&mut again, "particle.set", json!({"showParents":true}));
    assert_eq!(run(&mut again, "particle.stats", json!({}))["strands"], 16);
    assert!(again.execute("render.set", json!({"filterScale":-1})).is_err());
    assert_eq!(again.inspect().unwrap()["render"]["filterScale"], 1.5);
    assert!(again.execute("particle.set", json!({"roughnessScale":0})).is_err());
    assert_eq!(again.inspect().unwrap()["particles"][0]["roughnessScale"], 0.5);
}

#[test]
fn posed_growth_round_trips_and_can_be_switched_off() {
    let mut doc = plane();
    run(&mut doc, "particle.add", json!({"kind":"hair","count":4,"useModifierStack":true}));
    let mut doc = reopen(&mut doc);
    assert_eq!(doc.inspect().unwrap()["particles"][0]["useModifierStack"], true);
    run(&mut doc, "select.objects", json!({"objects":"Plane"}));
    run(&mut doc, "particle.set", json!({"useModifierStack":false}));
    assert_eq!(reopen(&mut doc).inspect().unwrap()["particles"][0]["useModifierStack"], false);
}

#[test]
fn hair_root_uv_round_trips_on_the_system() {
    let mut doc = plane();
    run(&mut doc, "particle.add", json!({"kind":"hair","count":3}));
    assert_eq!(doc.inspect().unwrap()["particles"][0]["useEmitterUv"], false);
    run(&mut doc, "particle.set", json!({"useEmitterUv":true}));
    let mut opened = reopen(&mut doc);
    assert_eq!(opened.inspect().unwrap()["particles"][0]["useEmitterUv"], true);
    run(&mut opened, "select.objects", json!({"objects":"Plane"}));
    run(&mut opened, "particle.set", json!({"useEmitterUv":false}));
    assert_eq!(reopen(&mut opened).inspect().unwrap()["particles"][0]["useEmitterUv"], false);
}

fn emit_pair(doc: &mut SceneDocument, source: &str) {
    run(
        doc,
        "particle.add",
        json!({ "object": "Plane", "count": 2, "frameStart": 1, "frameEnd": 1, "renderAs": "object", "instanceObject": source }),
    );
    run(doc, "frame.set", json!({ "frame": 3 }));
}

#[test]
fn particle_instance_mesh_keeps_unfilled_rings() {
    let mut doc = plane();
    run(&mut doc, "object.addCircle", json!({ "name": "Wire", "vertices": 8, "fill": "nothing" }));
    emit_pair(&mut doc, "Wire");
    let exported = run(&mut doc, "file.export", json!({ "format": "obj", "ids": ["Plane"] }));
    let text = String::from_utf8(decode(exported["base64"].as_str().unwrap())).unwrap();
    assert_eq!(text.lines().filter(|line| line.starts_with("l ")).count(), 16, "the emitter export lost the two wire rings");
    let made = run(&mut doc, "particle.convert", json!({ "object": "Plane" }));
    let mesh = doc.scene().object(made["object"].as_u64().unwrap() as u32).unwrap().mesh().unwrap();
    assert!(mesh.faces.is_empty());
    assert_eq!((mesh.positions.len(), mesh.loose_edges.len()), (16, 16));
    assert!(mesh.loose_edges[8..].iter().flatten().all(|index| (8..16).contains(index)));
}

#[test]
fn particle_instance_mesh_keeps_smooth_shading() {
    let mut doc = plane();
    run(&mut doc, "object.addCone", json!({ "name": "Spike" }));
    run(&mut doc, "object.shadeSmoothByAngle", json!({ "objects": "Spike", "angle": 42 }));
    emit_pair(&mut doc, "Spike");
    let made = run(&mut doc, "particle.convert", json!({ "object": "Plane" }));
    let doc = reopen(&mut doc);
    let mesh = doc.scene().object(made["object"].as_u64().unwrap() as u32).unwrap().mesh().unwrap();
    assert_eq!((mesh.smooth, mesh.smooth_angle), (true, Some(42.0)), "the converted cones lost their smoothing angle");
    assert_eq!(mesh.faces.len(), 2 * doc.scene().object_named("Spike").unwrap().mesh().unwrap().faces.len());
}

#[test]
fn particle_instance_reads_only_the_selected_systems_source_geometry() {
    let mut doc = plane();
    for name in ["Cone", "Spike"] {
        run(&mut doc, "object.addCone", json!({ "name": name }));
        run(&mut doc, "particle.add", json!({ "object": "Plane", "name": name, "renderAs": "object", "instanceObject": name }));
    }
    let reads = |doc: &SceneDocument, params: Value, name: &str, field: &str| {
        let source = doc.scene().object_named(name).unwrap();
        let id = json!(format!("object:{}", source.id));
        let under = doc.under("particle.convert", &params).unwrap().unwrap();
        under.premises.iter().any(|p| p.id == id && p.fields.as_ref().is_none_or(|fields| fields.iter().any(|f| f == field)))
    };
    for system in [json!("Spike"), json!(1)] {
        let params = json!({ "object": "Plane", "system": system });
        for field in ["mesh", "modifiers", "material"] {
            assert!(reads(&doc, params.clone(), "Spike", field), "conversion did not track the source {field}");
            assert!(!reads(&doc, params.clone(), "Cone", field));
        }
    }
    let first = json!({ "object": "Plane" });
    assert!(reads(&doc, first.clone(), "Cone", "mesh"));
    run(&mut doc, "particle.set", json!({ "object": "Plane", "system": 0, "renderAs": "halo" }));
    assert!(!reads(&doc, first, "Cone", "mesh"));
}

fn instance_input(doc: &SceneDocument, name: &str) -> kition_kit::Premise {
    let id = json!(format!("object:{}", doc.scene().object_named(name).unwrap().id));
    let under = doc.under("particle.convert", &json!({ "object": "Plane" })).unwrap().unwrap();
    under.premises.into_iter().find(|p| p.id == id).unwrap()
}

fn reads_input(doc: &SceneDocument, name: &str, field: &str) -> bool {
    instance_input(doc, name).fields.is_none_or(|fields| fields.iter().any(|f| f == field))
}

#[test]
fn particle_instance_operand_lattice_changes_the_converted_mesh_after_reopening() {
    let mut doc = plane();
    run(&mut doc, "object.addCube", json!({ "name": "Box", "size": 2 }));
    run(&mut doc, "object.addLattice", json!({ "resolution": { "u": 3, "v": 3, "w": 3 }, "scale": [2, 2, 2] }));
    run(&mut doc, "modifier.add", json!({ "object": "Box", "kind": "lattice", "operand": "Lattice" }));
    emit_pair(&mut doc, "Box");
    let converted = |doc: &mut SceneDocument| {
        let made = run(doc, "particle.convert", json!({ "object": "Plane" }));
        let id = made["object"].as_u64().unwrap() as u32;
        doc.scene().object(id).unwrap().mesh().unwrap().positions.clone()
    };
    let before = converted(&mut doc);
    let top: Vec<u32> = (18..27).collect();
    run(&mut doc, "lattice.movePoints", json!({ "object": "Lattice", "points": top, "offset": [0, 0, 0.25] }));
    let after = converted(&mut doc);
    assert!(before.iter().zip(&after).any(|(a, b)| a.distance(*b) > 1e-4));
    let mut opened = reopen(&mut doc);
    run(&mut opened, "frame.set", json!({ "frame": 3 }));
    let again = converted(&mut opened);
    assert_eq!(after.len(), again.len());
    assert!(after.iter().zip(&again).all(|(a, b)| a.distance(*b) < 1e-5));
    assert!(reads_input(&opened, "Lattice", "data"), "the converted shape depends on the lattice points");
    for name in ["Box", "Lattice"] {
        assert!(instance_input(&opened, name).positions.is_none(), "the deformation depends on the placement of {name}");
    }
}

#[test]
fn particle_instance_operand_chain_follows_only_enabled_surface_modifiers() {
    let mut doc = plane();
    for name in ["Box", "Cutter", "Guide", "Spare"] {
        run(&mut doc, "object.addCube", json!({ "name": name }));
    }
    run(&mut doc, "modifier.add", json!({ "object": "Cutter", "kind": "shrinkwrap", "operand": "Guide" }));
    run(&mut doc, "modifier.add", json!({ "object": "Box", "kind": "boolean", "operand": "Cutter" }));
    emit_pair(&mut doc, "Box");
    for name in ["Cutter", "Guide"] {
        assert!(reads_input(&doc, name, "mesh"), "missing mesh of {name}");
        assert!(reads_input(&doc, name, "modifiers"));
        assert!(instance_input(&doc, name).positions.is_none());
        assert!(!reads_input(&doc, name, "material"));
    }
    assert!(!reads_input(&doc, "Spare", "mesh"));
    run(&mut doc, "modifier.set", json!({ "object": "Cutter", "index": 0, "enabled": false }));
    assert!(reads_input(&doc, "Cutter", "mesh"));
    assert!(!reads_input(&doc, "Guide", "mesh"));
    run(&mut doc, "modifier.set", json!({ "object": "Box", "index": 0, "enabled": false }));
    assert!(!reads_input(&doc, "Cutter", "mesh"));
    assert!(instance_input(&doc, "Box").positions.is_some());
}

#[test]
fn particle_instance_operand_rig_tracks_the_pose_only_while_it_deforms_the_source() {
    let mut doc = plane();
    run(&mut doc, "object.addCube", json!({ "name": "Box" }));
    run(&mut doc, "object.addArmature", json!({ "name": "Rig" }));
    run(&mut doc, "modifier.add", json!({ "object": "Box", "kind": "armature", "operand": "Rig" }));
    emit_pair(&mut doc, "Box");
    assert!(reads_input(&doc, "Rig", "bones"));
    assert!(instance_input(&doc, "Rig").positions.is_none());
    run(&mut doc, "modifier.set", json!({ "object": "Box", "index": 0, "enabled": false }));
    assert!(!reads_input(&doc, "Rig", "bones"));
}

/// The premise `command` holds for the object `name`, if any.
fn premise(doc: &SceneDocument, command: &str, params: Value, name: &str) -> Option<kition_kit::Premise> {
    let id = json!(format!("object:{}", doc.scene().object_named(name).unwrap().id));
    doc.under(command, &params).unwrap().unwrap().premises.into_iter().find(|p| p.id == id)
}

fn holds_shape(premise: &Option<kition_kit::Premise>) -> bool {
    let Some(premise) = premise else { return false };
    premise.positions.is_none() && premise.fields.as_ref().is_none_or(|fields| fields.iter().any(|field| field == "mesh"))
}

#[test]
fn converted_particles_hold_what_they_fly_through() {
    let mut doc = plane();
    for name in ["Ceiling", "Wall", "Goal", "Aside"] {
        run(&mut doc, "object.addCube", json!({ "name": name, "location": [0, 0, 5] }));
    }
    run(&mut doc, "physics.field.new", json!({ "kind": "wind", "name": "Breeze" }));
    run(&mut doc, "physics.collision.add", json!({ "objects": ["Ceiling"] }));
    run(&mut doc, "particle.add", json!({ "object": "Plane", "colliders": ["Wall"] }));
    let convert = |doc: &SceneDocument, name: &str| premise(doc, "particle.convert", json!({ "object": "Plane" }), name);
    assert!(holds_shape(&convert(&doc, "Ceiling")), "an object that collides");
    assert!(holds_shape(&convert(&doc, "Wall")), "the system's own collider");
    assert!(convert(&doc, "Breeze").unwrap().positions.is_none(), "where a force field is");
    for name in ["Goal", "Aside"] {
        assert!(convert(&doc, name).unwrap().positions.is_some(), "{name} does nothing to the particles");
    }
    run(&mut doc, "object.hide", json!({ "objects": ["Ceiling", "Breeze"] }));
    for name in ["Ceiling", "Breeze"] {
        assert!(convert(&doc, name).unwrap().positions.is_some(), "hidden, {name} does nothing");
    }
}

#[test]
fn converted_particles_and_applied_modifiers_hold_what_their_node_groups_read() {
    let mut doc = plane();
    for name in ["Box", "Guide", "Aside"] {
        run(&mut doc, "object.addCube", json!({ "name": name }));
    }
    let guide = doc.scene().object_named("Guide").unwrap().id;
    let made = run(&mut doc, "node.newGroup", json!({ "object": "Box", "name": "Copy" }));
    run(&mut doc, "node.addInput", json!({ "group": "Copy", "name": "Source", "kind": "object", "default": guide }));
    let info = run(&mut doc, "node.addNode", json!({ "group": "Copy", "kind": "objectInfo" }))["node"].clone();
    run(&mut doc, "node.link", json!({ "group": "Copy", "from": made["input"], "fromSocket": "Source", "to": info, "toSocket": "Object" }));
    run(&mut doc, "node.link", json!({ "group": "Copy", "from": info, "fromSocket": "Geometry", "to": made["output"], "toSocket": "Geometry" }));
    emit_pair(&mut doc, "Box");
    for (command, params) in [("particle.convert", json!({ "object": "Plane" })), ("modifier.apply", json!({ "object": "Box", "index": 0 }))] {
        assert!(holds_shape(&premise(&doc, command, params.clone(), "Guide")), "{command} copies the guide");
        assert!(!holds_shape(&premise(&doc, command, params.clone(), "Aside")), "{command}");
        let held = doc.under(command, &params).unwrap().unwrap().premises;
        let fields = |id: String| held.iter().find(|premise| premise.id == json!(id)).and_then(|premise| premise.fields.clone()).unwrap_or_default();
        assert_eq!(fields(format!("nodeGroup:{}", made["group"])), ["inputs", "links", "nodes"], "{command}");
        assert_eq!(fields(format!("node:{info}")), ["kind", "values"], "{command}");
    }
    // The first modifier alone does not read what the second one uses.
    run(&mut doc, "modifier.add", json!({ "object": "Box", "kind": "boolean", "operand": "Aside" }));
    let apply = |index: u32| holds_shape(&premise(&doc, "modifier.apply", json!({ "object": "Box", "index": index }), "Aside"));
    assert!(!apply(0) && apply(1), "a Boolean cuts with the shape and place of its operand");
}
