//! Schema-aware `set` coverage for the optional runtime preview block
//! (`Scene.runtime`) and per-entity `motion` (`Entity.motion`) added by nx_scene.
//!
//! Paths covered:
//! * `runtime`, `runtime.fps`, `runtime.duration_s`, `runtime.loop`
//!   (a missing runtime block materializes `RuntimeSettings::default()` before
//!   a child path is written; `null` clears it and it can be rebuilt).
//! * `entities.<id>.motion`, `.spin_deg_per_s` (+ `.0/.1/.2` elements),
//!   `.orbit`, `.orbit.center` (+ elements), `.orbit.speed_deg_per_s`
//!   (missing `motion`/`orbit` blocks materialize their defaults; `null` clears
//!   them and they can be rebuilt).
//! * Invalid values are validated on the final state only: the batch is rolled
//!   back, `C_VALIDATION` carries the `E005` scene errors and the surfaced
//!   error is attributed to the op that introduced it. `revision`/`version`
//!   remain `C_FORBIDDEN_PATH` and existing ops keep their behavior.

use nx_commands::*;
use nx_scene::*;
use serde_json::{json, Value};

/// Base scene: revision 3, no `runtime` block, no entity `motion`.
const BASE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "materials": {
    "steel": { "base_color": [0.6, 0.65, 0.7, 1.0], "metallic": 0.9, "roughness": 0.25 }
  },
  "entities": {
    "sun": {
      "light": { "type": "directional", "color": [1.0, 0.95, 0.9], "intensity": 3.0 },
      "transform": { "rotation_euler_deg": [-45.0, 30.0, 0.0] }
    },
    "camera": {
      "camera": { "fov_deg": 60.0, "near": 0.1, "far": 1000.0 },
      "transform": { "translation": [0.0, 1.0, 5.0] }
    },
    "hero": {
      "name": "Hero Cube",
      "description": "the red metal cube",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0] }
    }
  }
}"#;

/// Same content as [`BASE`], but already carrying a `runtime` block and a
/// `motion` block on `hero` (the "existing blocks" editing case).
const WITH_BLOCKS: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "runtime": { "fps": 6, "duration_s": 3.0, "loop": false },
  "materials": {
    "steel": { "base_color": [0.6, 0.65, 0.7, 1.0], "metallic": 0.9, "roughness": 0.25 }
  },
  "entities": {
    "sun": {
      "light": { "type": "directional", "color": [1.0, 0.95, 0.9], "intensity": 3.0 },
      "transform": { "rotation_euler_deg": [-45.0, 30.0, 0.0] }
    },
    "camera": {
      "camera": { "fov_deg": 60.0, "near": 0.1, "far": 1000.0 },
      "transform": { "translation": [0.0, 1.0, 5.0] }
    },
    "hero": {
      "name": "Hero Cube",
      "description": "the red metal cube",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0] },
      "motion": {
        "spin_deg_per_s": [0.0, 45.0, 0.0],
        "orbit": { "center": [0.0, 0.0, 0.0], "speed_deg_per_s": 60.0 }
      }
    }
  }
}"#;

fn scene_store() -> SceneStore {
    SceneStore::from_json_str(BASE).unwrap()
}

fn original() -> Scene {
    Scene::from_json_str(BASE).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn details_errors(error: &CommandError) -> Vec<SceneError> {
    let details = error
        .details
        .clone()
        .expect("validation error should carry scene error details");
    serde_json::from_value(details).expect("details should deserialize as SceneError list")
}

fn runtime(fps: u32, duration_s: f32, looping: bool) -> RuntimeSettings {
    RuntimeSettings {
        fps,
        duration_s,
        looping,
    }
}

fn motion(spin_deg_per_s: [f32; 3], orbit: Option<([f32; 3], f32)>) -> Motion {
    Motion {
        spin_deg_per_s,
        orbit: orbit.map(|(center, speed_deg_per_s)| Orbit {
            center,
            speed_deg_per_s,
        }),
    }
}

fn assert_no_entity_material_changes(diff: &SceneDiff) {
    assert!(diff.added_entities.is_empty(), "added_entities: {:?}", diff.added_entities);
    assert!(diff.removed_entities.is_empty(), "removed_entities: {:?}", diff.removed_entities);
    assert!(diff.changed_entities.is_empty(), "changed_entities: {:?}", diff.changed_entities);
    assert!(diff.added_materials.is_empty(), "added_materials: {:?}", diff.added_materials);
    assert!(diff.removed_materials.is_empty(), "removed_materials: {:?}", diff.removed_materials);
    assert!(diff.changed_materials.is_empty(), "changed_materials: {:?}", diff.changed_materials);
}

// ---------------------------------------------------------------------------
// runtime
// ---------------------------------------------------------------------------

#[test]
fn runtime_whole_object_subfields_materialize_clear_and_rebuild() {
    let mut store = scene_store();
    assert_eq!(store.revision(), 3);
    assert_eq!(store.scene().runtime, None);
    assert!(store.scene().validate().is_empty());

    // Whole object creates the runtime block. The JSON key is `loop`.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime","value":{"fps": 12, "duration_s": 4.0, "loop": false}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, Some(runtime(12, 4.0, false)));
    let mut expected = original();
    expected.revision = 4;
    expected.runtime = Some(runtime(12, 4.0, false));
    assert_eq!(store.scene(), &expected);
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(value["runtime"]["fps"], 12);
    assert_eq!(value["runtime"]["duration_s"], 4.0);
    assert_eq!(value["runtime"]["loop"], false);
    assert!(value["runtime"].get("looping").is_none());
    assert!(store.scene().validate().is_empty());

    // Whole object with omitted fields: other fields take RuntimeSettings defaults.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":{"fps": 10}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, Some(runtime(10, 2.0, true)));

    // null clears the optional block; runtime_changed reports it and the key
    // disappears from the serialized scene.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":null}]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, None);
    assert!(serde_json::to_value(store.scene()).unwrap().get("runtime").is_none());
    assert!(store.scene().validate().is_empty());

    // null again on an absent runtime is an idempotent no-op commit.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":null}]})))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert!(!outcome.changed.runtime_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(store.scene().runtime, None);

    // A child path on a scene without runtime materializes the defaults first.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime.fps","value":12}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, Some(runtime(12, 2.0, true)));

    // Subsequent sub-field edits keep the other fields.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.duration_s","value":3.5},
            {"op":"set","path":"runtime.loop","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(store.scene().runtime, Some(runtime(12, 3.5, false)));

    // Clear and rebuild through another child path: `runtime.loop` materializes
    // the full default block (8 fps, 2 s) and then applies the write.
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":null}]})))
        .unwrap();
    assert_eq!(store.scene().runtime, None);
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime.loop","value":false}]})))
        .unwrap();
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, Some(runtime(8, 2.0, false)));
    assert!(store.scene().validate().is_empty());

    // Empty object -> RuntimeSettings::default().
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":{}}]})))
        .unwrap();
    assert_eq!(store.scene().runtime, Some(RuntimeSettings::default()));
}

// ---------------------------------------------------------------------------
// motion / orbit
// ---------------------------------------------------------------------------

#[test]
fn motion_whole_object_subfields_elements_and_orbit_paths() {
    let mut store = scene_store();

    // Whole motion object on an entity that has none.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion","value":{
                "spin_deg_per_s": [0.0, 45.0, 0.0],
                "orbit": {"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 60.0}
            }}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(!outcome.changed.runtime_changed);
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 45.0, 0.0], Some(([0.0, 0.0, 0.0], 60.0))))
    );
    assert!(store.scene().validate().is_empty());

    // Array element (spin) and orbit fields through dot paths in one batch.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.1","value":120.0},
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":90.0},
            {"op":"set","path":"entities.hero.motion.orbit.center.2","value":1.5}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 120.0, 0.0], Some(([0.0, 0.0, 1.5], 90.0))))
    );

    // Whole-array and whole-center replacements.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s","value":[10.0, 20.0, 30.0]},
            {"op":"set","path":"entities.hero.motion.orbit.center","value":[1.0, 0.0, 2.5]}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([10.0, 20.0, 30.0], Some(([1.0, 0.0, 2.5], 90.0))))
    );

    // Whole orbit replacement; omitted fields take Orbit defaults
    // (center zeros, speed 30).
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit","value":{}}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([10.0, 20.0, 30.0], Some(([0.0, 0.0, 0.0], 30.0))))
    );

    // null clears the orbit but keeps the motion block (and its spin).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit","value":null}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([10.0, 20.0, 30.0], None))
    );
    assert!(outcome.changed.changed_entities.contains(&"hero".to_string()));
    assert!(store.scene().validate().is_empty());

    // null clears the whole motion block; the entity stays valid.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion","value":null}
        ]})))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].motion, None);
    assert!(outcome.changed.changed_entities.contains(&"hero".to_string()));
    assert!(store.scene().validate().is_empty());

    // null on an absent motion is an idempotent no-op.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion","value":null}
        ]})))
        .unwrap();
    assert!(outcome.changed.changed_entities.is_empty());
    assert_eq!(store.scene().entities["hero"].motion, None);
}

#[test]
fn motion_and_orbit_subpaths_materialize_missing_blocks_and_rebuild_after_null() {
    // Child path through a missing motion + orbit: materialize Motion::default()
    // and Orbit::default() (center zeros, speed 30), then write center[0].
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit.center.0","value":2.5}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 0.0, 0.0], Some(([2.5, 0.0, 0.0], 30.0))))
    );
    assert!(store.scene().validate().is_empty());
    let value = serde_json::to_value(store.scene()).unwrap();
    // Zero spin is skipped on the wire; the materialized orbit keeps both fields.
    assert!(value["entities"]["hero"]["motion"]
        .get("spin_deg_per_s")
        .is_none());
    assert_eq!(
        value["entities"]["hero"]["motion"]["orbit"]["center"],
        json!([2.5, 0.0, 0.0])
    );
    assert_eq!(
        value["entities"]["hero"]["motion"]["orbit"]["speed_deg_per_s"],
        30.0
    );

    // Child path through a missing motion + spin: materialize spin [0,0,0] first.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.2","value":60.0}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 0.0, 60.0], None))
    );
    assert!(store.scene().validate().is_empty());

    // `motion.orbit.speed_deg_per_s` through a missing motion + orbit.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":-90.0}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 0.0, 0.0], Some(([0.0, 0.0, 0.0], -90.0))))
    );

    // `motion.orbit.center` whole array through a missing motion + orbit.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit.center","value":[1.0, 0.0, -2.0]}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 0.0, 0.0], Some(([1.0, 0.0, -2.0], 30.0))))
    );

    // `.orbit` whole object through a missing motion.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit","value":{"speed_deg_per_s": 45.0}}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 0.0, 0.0], Some(([0.0, 0.0, 0.0], 45.0))))
    );

    // Setting a zero spin on an absent motion still creates the motion block
    // (`"motion": {}` on the wire): the block exists even though both of its
    // fields are at their defaults. That is valid and enables runtime preview.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s","value":[0.0, 0.0, 0.0]}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(Motion::default())
    );
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]["motion"],
        json!({})
    );
    assert!(store.scene().has_motion());
    assert!(store.scene().supports_runtime_preview());
    assert!(store.scene().validate().is_empty());

    // Whole-object `{}` for motion is Motion::default().
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion","value":{}}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(Motion::default())
    );

    // `motion.orbit = null` through an absent motion materializes the default
    // (empty) Motion block first and then clears orbit: the result is
    // `"motion": {}` (documented materialization semantics for child paths).
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(Motion::default())
    );
    assert!(store.scene().validate().is_empty());
}

#[test]
fn existing_runtime_and_motion_blocks_are_editable_and_clearable() {
    let mut store = SceneStore::from_json_str(WITH_BLOCKS).unwrap();
    assert_eq!(store.revision(), 3);
    assert_eq!(store.scene().runtime, Some(runtime(6, 3.0, false)));
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 45.0, 0.0], Some(([0.0, 0.0, 0.0], 60.0))))
    );

    // Edit existing sub-fields in one batch.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":12},
            {"op":"set","path":"runtime.loop","value":true},
            {"op":"set","path":"runtime.duration_s","value":4.0},
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.2","value":90.0},
            {"op":"set","path":"entities.hero.motion.orbit.center.0","value":1.0},
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":-90.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 6);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().runtime, Some(runtime(12, 4.0, true)));
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([0.0, 45.0, 90.0], Some(([1.0, 0.0, 0.0], -90.0))))
    );
    assert!(store.scene().validate().is_empty());

    // Clear orbit, then motion, then runtime; the final scene round-trips
    // without runtime/motion keys.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit","value":null},
            {"op":"set","path":"entities.hero.motion","value":null},
            {"op":"set","path":"runtime","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(outcome.changed.runtime_changed);
    assert_eq!(store.scene().runtime, None);
    assert_eq!(store.scene().entities["hero"].motion, None);
    let value = serde_json::to_value(store.scene()).unwrap();
    assert!(value.get("runtime").is_none());
    assert!(value["entities"]["hero"].get("motion").is_none());
    assert!(store.scene().validate().is_empty());
    assert_eq!(
        Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap(),
        *store.scene()
    );
}

// ---------------------------------------------------------------------------
// Invalid values: rollback + E005 + op attribution
// ---------------------------------------------------------------------------

#[test]
fn runtime_invalid_values_roll_back_with_op_attribution() {
    // (command path, value, expected SceneError path, message fragment)
    let cases: &[(&str, Value, &str, &str)] = &[
        ("runtime.fps", json!(0), "runtime.fps", "1..=12"),
        ("runtime.fps", json!(13), "runtime.fps", "1..=12"),
        ("runtime.duration_s", json!(0.5), "runtime.duration_s", "1..=4"),
        ("runtime.duration_s", json!(5.0), "runtime.duration_s", "1..=4"),
        ("runtime.duration_s", json!(1.0e39_f64), "runtime.duration_s", "finite"),
    ];
    for (path, value, expected_path, message_part) in cases {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "path {path}: {details:?}");
        assert_eq!(details[0].code, error_code::VALUE, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "path {path}");
        assert!(
            details[0].message.contains(message_part),
            "path {path}: {}",
            details[0].message
        );
        // Atomic rollback: no runtime block was committed.
        assert_eq!(store.scene(), &original(), "path {path}");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
    }

    // A whole runtime object with out-of-range fields reports every scene error
    // (fps is validated before duration_s) and is attributed to the setting op.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime","value":{"fps": 0, "duration_s": 5.0, "loop": true}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("runtime.fps"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].code, error_code::VALUE);
    assert_eq!(details[0].path.as_deref(), Some("runtime.fps"));
    assert_eq!(details[1].code, error_code::VALUE);
    assert_eq!(details[1].path.as_deref(), Some("runtime.duration_s"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());
}

#[test]
fn motion_invalid_values_roll_back_with_op_attribution() {
    // (command path, value, expected SceneError path, message fragment)
    let cases: &[(&str, Value, &str, &str)] = &[
        (
            "entities.hero.motion.spin_deg_per_s.0",
            json!(3601.0),
            "entities.hero.motion.spin_deg_per_s[0]",
            "within ±3600",
        ),
        (
            "entities.hero.motion.spin_deg_per_s.1",
            json!(-3601.0),
            "entities.hero.motion.spin_deg_per_s[1]",
            "within ±3600",
        ),
        (
            "entities.hero.motion.spin_deg_per_s.2",
            json!(1.0e39_f64),
            "entities.hero.motion.spin_deg_per_s[2]",
            "finite",
        ),
        (
            "entities.hero.motion.orbit.speed_deg_per_s",
            json!(4000.0),
            "entities.hero.motion.orbit.speed_deg_per_s",
            "within ±3600",
        ),
        (
            "entities.hero.motion.orbit.speed_deg_per_s",
            json!(-4000.0),
            "entities.hero.motion.orbit.speed_deg_per_s",
            "within ±3600",
        ),
        (
            "entities.hero.motion.orbit.speed_deg_per_s",
            json!(1.0e39_f64),
            "entities.hero.motion.orbit.speed_deg_per_s",
            "finite",
        ),
        (
            "entities.hero.motion.orbit.center.0",
            json!(1.0e39_f64),
            "entities.hero.motion.orbit.center[0]",
            "finite",
        ),
    ];
    for (path, value, expected_path, message_part) in cases {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "path {path}: {details:?}");
        assert_eq!(details[0].code, error_code::VALUE, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "path {path}");
        assert!(
            details[0].message.contains(message_part),
            "path {path}: {}",
            details[0].message
        );
        // Atomic rollback: motion/orbit materialization was not committed.
        assert_eq!(store.scene(), &original(), "path {path}");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
    }

    // Boundary values are accepted: ±3600 deg/s and the duration/fps limits.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.0","value":3600.0},
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.1","value":-3600.0},
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":3600.0}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].motion,
        Some(motion([3600.0, -3600.0, 0.0], Some(([0.0, 0.0, 0.0], 3600.0))))
    );
    assert!(store.scene().validate().is_empty());
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":1},
            {"op":"set","path":"runtime.duration_s","value":1.0}
        ]})))
        .unwrap();
    assert_eq!(store.scene().runtime, Some(runtime(1, 1.0, true)));
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":12},
            {"op":"set","path":"runtime.duration_s","value":4.0}
        ]})))
        .unwrap();
    assert_eq!(store.scene().runtime, Some(runtime(12, 4.0, true)));
    assert!(store.scene().validate().is_empty());
}

#[test]
fn runtime_and_motion_validation_attribution_across_ops() {
    // (a) Invalid fps first, then an unrelated valid motion edit: the runtime
    // error already existed before the last op and is attributed to op 0.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":0},
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.0","value":30.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("runtime.fps"));
    assert_eq!(store.scene(), &original());

    // (b) Valid motion edit first, then invalid fps: attributed to op 1.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s.0","value":30.0},
            {"op":"set","path":"runtime.fps","value":0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("runtime.fps"));
    assert_eq!(store.scene(), &original());

    // (c) Two invalid ops: runtime is validated before entities, so the runtime
    // error is surfaced and attributed to op 0; details keeps both errors.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.duration_s","value":5.0},
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":4000.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("runtime.duration_s"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].path.as_deref(), Some("runtime.duration_s"));
    assert_eq!(
        details[1].path.as_deref(),
        Some("entities.hero.motion.orbit.speed_deg_per_s")
    );
    assert_eq!(store.scene(), &original());

    // (d) A failing state introduced by op 0 and rewritten by op 1 with another
    // invalid value is attributed to the most recent op. The ±3600 error has the
    // same path/message for both values, so attribution relies on the changed
    // value at the error path.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":4000.0},
            {"op":"set","path":"entities.hero.motion.orbit.speed_deg_per_s","value":5000.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.hero.motion.orbit.speed_deg_per_s")
    );
    assert_eq!(store.scene(), &original());

    // (e) An invalid intermediate fps fixed by a later op is allowed: only the
    // final state is validated.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":0},
            {"op":"set","path":"runtime.fps","value":12}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(store.scene().runtime, Some(runtime(12, 2.0, true)));
    assert!(store.scene().validate().is_empty());

    // (f) Valid fps then invalid fps: attributed to op 1.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.fps","value":12},
            {"op":"set","path":"runtime.fps","value":0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("runtime.fps"));
    assert_eq!(store.scene(), &original());
}

// ---------------------------------------------------------------------------
// Type errors / unknown paths / whole-object strictness
// ---------------------------------------------------------------------------

#[test]
fn runtime_and_motion_type_errors_are_deserialize_errors() {
    let bad_types: &[(&str, Value)] = &[
        ("runtime", json!("x")),
        ("runtime", json!(5)),
        ("runtime.fps", json!("8")),
        ("runtime.fps", json!(-1)),
        ("runtime.fps", json!(1.5)),
        ("runtime.fps", json!(null)),
        ("runtime.duration_s", json!("2.0")),
        ("runtime.duration_s", json!(null)),
        ("runtime.loop", json!("yes")),
        ("runtime.loop", json!(1)),
        ("runtime.loop", json!(null)),
        ("entities.hero.motion", json!("x")),
        ("entities.hero.motion", json!([1, 2])),
        ("entities.hero.motion.spin_deg_per_s", json!([1.0, 2.0])),
        ("entities.hero.motion.spin_deg_per_s", json!([1.0, 2.0, 3.0, 4.0])),
        ("entities.hero.motion.spin_deg_per_s", json!(null)),
        ("entities.hero.motion.spin_deg_per_s.0", json!(null)),
        ("entities.hero.motion.spin_deg_per_s.0", json!("30")),
        ("entities.hero.motion.orbit", json!("x")),
        ("entities.hero.motion.orbit", json!(5)),
        ("entities.hero.motion.orbit.center", json!([1.0, 2.0])),
        ("entities.hero.motion.orbit.center", json!(null)),
        ("entities.hero.motion.orbit.center.0", json!(null)),
        ("entities.hero.motion.orbit.speed_deg_per_s", json!("fast")),
        ("entities.hero.motion.orbit.speed_deg_per_s", json!(null)),
    ];
    for (path, value) in bad_types {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path} value {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "path {path}: {}",
            err.message
        );
        assert!(
            err.hint.as_deref().unwrap().contains("JSON type/shape"),
            "path {path}: hint {:?}",
            err.hint
        );
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
    }
}

#[test]
fn runtime_and_motion_unknown_paths_are_path_not_found() {
    let bad_paths = [
        "runtime.typo",
        "runtime.fps.0",
        "runtime.loop.x",
        "entities.hero.motion.typo",
        "entities.hero.motion.spin_deg_per_s.0.x",
        "entities.hero.motion.spin_deg_per_s.3",
        "entities.hero.motion.spin_deg_per_s.x",
        "entities.hero.motion.orbit.typo",
        "entities.hero.motion.orbit.center.3",
        "entities.hero.motion.orbit.center.x",
        "entities.hero.motion.orbit.speed_deg_per_s.0",
        "entities.missing.motion",
        "entities.missing.motion.spin_deg_per_s.0",
    ];
    for path in bad_paths {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":1.0}]})))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3, "path {path}");
    }

    // Missing map entry hints still point at spawn.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.missing.motion","value":{}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert!(err.hint.as_deref().unwrap().contains("spawn"));
}

#[test]
fn runtime_and_motion_whole_objects_reject_unknown_fields() {
    let cases: &[(&str, Value)] = &[
        (
            "runtime",
            json!({"fps": 8, "duration_s": 2.0, "loop": true, "typo": 1}),
        ),
        // The JSON key is `loop`, not the Rust field name `looping`.
        ("runtime", json!({"fps": 8, "looping": true})),
        (
            "entities.hero.motion",
            json!({"spin_deg_per_s": [0.0, 0.0, 0.0], "typo": 1}),
        ),
        (
            "entities.hero.motion",
            json!({"orbit": {"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 30.0, "typo": 1}}),
        ),
        (
            "entities.hero.motion.orbit",
            json!({"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 30.0, "typo": 1}),
        ),
        (
            "entities.hero.motion.orbit",
            json!({"center": [0.0, 0.0, 0.0], "speed": 30.0}),
        ),
    ];
    for (path, value) in cases {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "path {path}: {}",
            err.message
        );
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert!(!store.can_undo());
    }
}

// ---------------------------------------------------------------------------
// revision/version, existing ops, diff and serialization
// ---------------------------------------------------------------------------

#[test]
fn revision_version_and_existing_ops_are_unaffected() {
    let mut store = scene_store();

    // revision/version remain transaction-managed.
    for path in ["revision", "version", "revision.0", "version.x"] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":1}]})))
            .unwrap_err();
        assert_eq!(err.code, code::FORBIDDEN_PATH, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
    }
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // Setting runtime/motion is a normal commit: revision advances by 1 via the
    // transaction system (the set never writes the scene's revision field), and
    // expected_revision CAS still applies.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "ops": [
                {"op":"set","path":"runtime.fps","value":8},
                {"op":"set","path":"entities.hero.motion.spin_deg_per_s","value":[0.0, 0.0, 45.0]}
            ]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.scene().revision, 4);

    // Stale expected_revision is still rejected and leaves runtime/motion intact.
    let before = store.scene().clone();
    let err = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "ops": [{"op":"set","path":"runtime.fps","value":12}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(store.scene(), &before);

    // set_transform keeps the authored transform separate from motion.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 4,
            "ops": [{"op":"set_transform","id":"hero","translation":[1.0, 0.5, -2.0]}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    let hero = &store.scene().entities["hero"];
    assert_eq!(hero.transform.translation, [1.0, 0.5, -2.0]);
    assert_eq!(hero.motion, Some(motion([0.0, 0.0, 45.0], None)));
    assert!(store.scene().validate().is_empty());

    // spawn with a valid motion block; the spawned motion is editable through
    // the same paths and delete removes it.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"orbiter","entity":{
                "motion": {
                    "spin_deg_per_s": [0.0, 30.0, 0.0],
                    "orbit": {"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 90.0}
                }
            }}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_eq!(
        store.scene().entities["orbiter"].motion,
        Some(motion([0.0, 30.0, 0.0], Some(([0.0, 0.0, 0.0], 90.0))))
    );
    assert!(store.scene().validate().is_empty());
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.orbiter.motion.spin_deg_per_s.0","value":15.0}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["orbiter"].motion,
        Some(motion([15.0, 30.0, 0.0], Some(([0.0, 0.0, 0.0], 90.0))))
    );
    store
        .apply(&batch(json!({"ops": [{"op":"delete","id":"orbiter"}]})))
        .unwrap();
    assert!(!store.scene().entities.contains_key("orbiter"));
    assert!(store.scene().validate().is_empty());

    // spawn with an invalid motion block fails final validation, attributed to
    // the spawn op and rolled back together with the earlier valid op.
    let before = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime.loop","value":false},
            {"op":"spawn","id":"bad","entity":{
                "motion": {"spin_deg_per_s": [0.0, 3601.0, 0.0]}
            }}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.bad.motion.spin_deg_per_s[1]")
    );
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::VALUE);
    assert_eq!(
        details[0].path.as_deref(),
        Some("entities.bad.motion.spin_deg_per_s[1]")
    );
    assert_eq!(store.scene(), &before);
}

#[test]
fn runtime_motion_diff_serialization_and_roundtrip() {
    let mut store = scene_store();

    // Creating the runtime block sets runtime_changed only.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime","value":{"fps": 10, "duration_s": 3.0, "loop": true}}
        ]})))
        .unwrap();
    assert!(outcome.changed.runtime_changed);
    assert!(!outcome.changed.settings_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);

    // Setting the identical runtime block is a no-op content commit:
    // runtime_changed is false, revision still advances.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"runtime","value":{"fps": 10, "duration_s": 3.0, "loop": true}}
        ]})))
        .unwrap();
    assert!(!outcome.changed.runtime_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(outcome.revision, 5);
    assert_eq!(store.undo_depth(), 2);

    // Motion edit changes only the entity.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.motion","value":{"spin_deg_per_s":[0.0, 90.0, 0.0]}}
        ]})))
        .unwrap();
    assert!(!outcome.changed.runtime_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(store.scene().validate().is_empty());

    // Wire format: `runtime.loop` (not `looping`); zero spin omitted; motion is
    // present as an object.
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        value["runtime"],
        json!({"fps": 10, "duration_s": 3.0, "loop": true})
    );
    assert_eq!(
        value["entities"]["hero"]["motion"],
        json!({"spin_deg_per_s": [0.0, 90.0, 0.0]})
    );

    // Canonical JSON round-trips through Scene::from_json_str unchanged.
    let text = store.scene().to_json_string_pretty();
    let reparsed = Scene::from_json_str(&text).unwrap();
    assert_eq!(reparsed, *store.scene());

    // Clearing runtime reports runtime_changed again, and the round-trip still
    // holds without the runtime key.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"runtime","value":null}]})))
        .unwrap();
    assert!(outcome.changed.runtime_changed);
    assert!(serde_json::to_value(store.scene()).unwrap().get("runtime").is_none());
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(reparsed, *store.scene());
}
