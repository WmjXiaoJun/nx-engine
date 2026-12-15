use nx_commands::*;
use nx_scene::*;
use serde_json::{json, Value};

const SAMPLE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03] },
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
      "description": "the red metal cube the player controls",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0], "scale": [1.0, 1.0, 1.0] }
    }
  }
}"#;

fn store() -> SceneStore {
    SceneStore::from_json_str(SAMPLE).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn original() -> Scene {
    Scene::from_json_str(SAMPLE).unwrap()
}

#[test]
fn multi_op_batch_commits_and_undo_redo_round_trips() {
    let mut store = store();
    let revision = store.revision();
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": revision,
            "ops": [
                {"op":"spawn","id":"floor","entity":{
                    "mesh":{"primitive":"plane","material":"steel"},
                    "transform":{"translation":[0.0,0.0,0.0]}
                }},
                {"op":"set_transform","id":"hero","translation":[1.0,0.5,0.0]},
                {"op":"set_material","material":"steel","base_color":[0.9,0.1,0.1,1.0]},
                {"op":"set_light","id":"sun","color":[1.0,0.5,0.2],"intensity":4.0},
                {"op":"rename","id":"hero","name":"Hero"},
                {"op":"set","path":"entities.hero.tags","value":["hero","editable"]},
                {"op":"delete","id":"sun"}
            ]
        })))
        .unwrap();

    assert_eq!(outcome.revision, revision + 1);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 7);
    assert!(!outcome.dry_run);
    assert!(outcome.preview.is_none());
    assert!(outcome.changed.added_entities.contains(&"floor".to_string()));
    assert!(outcome.changed.removed_entities.contains(&"sun".to_string()));
    assert!(outcome.changed.changed_entities.contains(&"hero".to_string()));
    assert!(outcome.changed.changed_materials.contains(&"steel".to_string()));

    let scene = store.scene();
    assert_eq!(scene.revision, revision + 1);
    assert!(scene.entities.contains_key("floor"));
    assert!(!scene.entities.contains_key("sun"));
    assert_eq!(scene.entities["hero"].transform.translation, [1.0, 0.5, 0.0]);
    assert_eq!(scene.materials["steel"].base_color, [0.9, 0.1, 0.1, 1.0]);
    assert_eq!(scene.entities["hero"].name.as_deref(), Some("Hero"));
    assert_eq!(
        scene.entities["hero"].tags,
        vec!["hero".to_string(), "editable".to_string()]
    );

    assert!(store.can_undo());
    store.undo().unwrap();
    assert_eq!(store.revision(), revision);
    assert_eq!(store.generation(), 2);
    assert_eq!(store.scene(), &original());
    assert!(!store.can_undo());
    assert!(store.can_redo());

    store.redo().unwrap();
    assert_eq!(store.revision(), revision + 1);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.scene().entities["hero"].transform.translation, [1.0, 0.5, 0.0]);
    assert!(store.can_undo());
    assert!(!store.can_redo());
}

#[test]
fn revision_cas_mismatch_rejects_without_side_effects() {
    let mut store = store();
    let error = store
        .apply(&batch(json!({
            "expected_revision": 999,
            "ops": [{"op":"delete","id":"hero"}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::REVISION);
    assert_eq!(error.path.as_deref(), Some("expected_revision"));
    assert_eq!(store.scene(), &original());
    assert!(!store.can_undo());
}

#[test]
fn dry_run_reports_preview_and_diff_but_does_not_mutate() {
    let mut store = store();
    let revision = store.revision();
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": revision,
            "dry_run": true,
            "ops": [
                {"op":"spawn","id":"floor","entity":{}},
                {"op":"set_transform","id":"hero","translation":[0.0,2.0,0.0]}
            ]
        })))
        .unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, revision + 1);
    assert_eq!(outcome.generation, 1);
    let preview = outcome.preview.expect("dry run must include preview");
    assert_eq!(preview.revision, revision + 1);
    assert!(preview.entities.contains_key("floor"));
    assert_eq!(preview.entities["hero"].transform.translation, [0.0, 2.0, 0.0]);
    assert!(outcome.changed.added_entities.contains(&"floor".to_string()));
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    // Store unchanged.
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), revision);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
}

#[test]
fn failure_in_the_middle_rolls_back_the_whole_batch() {
    let mut store = store();
    let error = store
        .apply(&batch(json!({
            "ops": [
                {"op":"spawn","id":"temp","entity":{}},
                {"op":"set_transform","id":"ghost","translation":[0.0,0.0,0.0]}
            ]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::MISSING);
    assert_eq!(error.op_index, Some(1));
    assert!(!store.scene().entities.contains_key("temp"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());
}

#[test]
fn validation_failure_rolls_back_with_details() {
    let mut store = store();
    let error = store
        .apply(&batch(json!({
            "ops": [
                {"op":"set_transform","id":"hero","translation":[0.0,1.0,0.0]},
                {"op":"set_material","material":"steel","base_color":[2.0,0.0,0.0,1.0]}
            ]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::VALIDATION);
    // The surfaced error comes from op 1 (set_material).
    assert_eq!(error.op_index, Some(1));
    let details = error.details.expect("validation details");
    let errors: Vec<SceneError> = serde_json::from_value(details).unwrap();
    assert!(errors.iter().any(|item| item.code == error_code::MATERIAL));
    assert!(errors
        .iter()
        .any(|item| item.path.as_deref() == Some("materials.steel.base_color[0]")));
    // Neither op was committed.
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());
}

#[test]
fn light_intensity_validation_is_atomic() {
    let mut store = store();
    let error = store
        .apply(&batch(json!({
            "ops": [{"op":"set_light","id":"sun","intensity":-1.0}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.op_index, Some(0));
    assert_eq!(store.scene().entities["sun"].light.as_ref().unwrap().intensity(), 3.0);
}

#[test]
fn set_path_validates_shape_and_forbids_revision() {
    let mut store = store();
    let error = store
        .apply(&batch(json!({
            "ops": [{"op":"set","path":"revision","value": 99}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::FORBIDDEN_PATH);
    assert_eq!(store.revision(), 3);

    let error = store
        .apply(&batch(json!({
            "ops": [{"op":"set","path":"entities.hero.transform.translation.1","value":"oops"}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::DESERIALIZE);
    assert_eq!(store.scene(), &original());

    let error = store
        .apply(&batch(json!({
            "ops": [{"op":"set","path":"entities.hero.transform.translation.9","value":1.0}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::PATH_NOT_FOUND);

    let error = store
        .apply(&batch(json!({
            "ops": [{"op":"set","path":"entities.hero.unknown","value":1}]
        })))
        .unwrap_err();
    assert_eq!(error.code, code::PATH_NOT_FOUND);

    let outcome = store
        .apply(&batch(json!({
            "ops": [{"op":"set","path":"entities.hero.transform.translation.1","value":2.5}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().entities["hero"].transform.translation, [0.0, 2.5, 0.0]);
}

#[test]
fn common_command_errors_are_explicit() {
    let mut store = store();

    let error = store
        .apply(&batch(json!({"ops":[{"op":"spawn","id":"hero","entity":{}}]})))
        .unwrap_err();
    assert_eq!(error.code, code::EXISTS);

    let error = store
        .apply(&batch(json!({"ops":[{"op":"delete","id":"ghost"}]})))
        .unwrap_err();
    assert_eq!(error.code, code::MISSING);

    let error = store
        .apply(&batch(json!({"ops":[{"op":"set_light","id":"hero","intensity":1.0}]})))
        .unwrap_err();
    assert_eq!(error.code, code::NO_COMPONENT);

    let error = store
        .apply(&batch(json!({"ops":[{"op":"set_material","material":"gold","metallic":1.0}]})))
        .unwrap_err();
    assert_eq!(error.code, code::MISSING);

    let error = store
        .apply(&batch(json!({"ops":[{"op":"set_transform","id":"hero"}]})))
        .unwrap_err();
    assert_eq!(error.code, code::NO_CHANGES);

    let error = store
        .apply(&batch(json!({"ops":[{"op":"spawn","id":"bad.id","entity":{}}]})))
        .unwrap_err();
    assert_eq!(error.code, code::ID);

    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());
}

#[test]
fn undo_redo_stacks_and_new_apply_clears_redo() {
    let mut store = store();
    let error = store.undo().unwrap_err();
    assert_eq!(error.code, code::NO_UNDO);
    let error = store.redo().unwrap_err();
    assert_eq!(error.code, code::NO_REDO);

    store
        .apply(&batch(json!({"ops":[{"op":"set_transform","id":"hero","translation":[1.0,0.0,0.0]}]})))
        .unwrap();
    store
        .apply(&batch(json!({"ops":[{"op":"set_transform","id":"hero","translation":[2.0,0.0,0.0]}]})))
        .unwrap();
    store.undo().unwrap();
    assert_eq!(store.scene().entities["hero"].transform.translation, [1.0, 0.0, 0.0]);
    assert!(store.can_redo());
    assert_eq!(store.undo_depth(), 1);

    // A new apply invalidates the redo branch.
    store
        .apply(&batch(json!({"ops":[{"op":"rename","id":"hero","name":"New"}]})))
        .unwrap();
    assert!(!store.can_redo());
    assert_eq!(store.undo_depth(), 2);
}

#[test]
fn undo_limit_drops_oldest_history() {
    let mut store = store();
    store.set_undo_limit(2);
    for index in 0..3 {
        store
            .apply(&batch(json!({"ops":[{"op":"set_transform","id":"hero","translation":[index as f32,0.0,0.0]}]})))
            .unwrap();
    }
    assert_eq!(store.undo_depth(), 2);
    store.undo().unwrap();
    store.undo().unwrap();
    assert!(!store.can_undo());
    // The oldest snapshot (before the first edit, translation 0.0) was dropped
    // by the undo limit, so the earliest reachable state is after edit #1.
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 0.0);
}

#[test]
fn restore_snapshot_is_undoable() {
    let mut store = store();
    store
        .apply(&batch(json!({"ops":[{"op":"spawn","id":"floor","entity":{}}]})))
        .unwrap();
    let checkpoint = store.scene().clone();
    store
        .apply(&batch(json!({"ops":[{"op":"delete","id":"hero"}]})))
        .unwrap();
    assert!(!store.scene().entities.contains_key("hero"));

    store.restore(checkpoint).unwrap();
    // restore() advances the revision instead of rewinding to the checkpoint's
    // revision (4 → 5 here); the checkpoint's content is adopted.
    assert!(store.scene().entities.contains_key("hero"));
    assert_eq!(store.revision(), 6);
    assert_eq!(store.scene().revision, 6);
    assert_eq!(store.generation(), 3);
    assert!(store.can_undo());
    store.undo().unwrap();
    assert!(!store.scene().entities.contains_key("hero"));
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 4);
}

#[test]
fn parse_errors_have_line_column_and_hint() {
    let error = CommandBatch::parse(r#"{"ops": [{"op":"set_light","id":"sun","intensity":1.0,"typo":true}]}"#)
        .unwrap_err();
    assert_eq!(error.code, code::PARSE);
    assert!(error.hint.is_some());

    let error = CommandBatch::parse(r#"{"ops": [{"op":"teleport","id":"hero"}]}"#).unwrap_err();
    assert_eq!(error.code, code::PARSE);

    let error = CommandBatch::parse(r#"{"expected_revision": 1, "ops": "nope"}"#).unwrap_err();
    assert_eq!(error.code, code::PARSE);
    assert!(error.path.unwrap().starts_with("line "));

    let error = CommandBatch::parse(r#"{"mystery": true, "ops": []}"#).unwrap_err();
    assert_eq!(error.code, code::PARSE);
}

#[test]
fn json_round_trip_of_batch_and_outcome() {
    let batch = batch(json!({
        "ops": [
            {"op":"set_transform","id":"hero","translation":[1.0,2.0,3.0]},
            {"op":"set_material","material":"steel","roughness":0.7}
        ]
    }));
    let text = serde_json::to_string(&batch).unwrap();
    let parsed = CommandBatch::parse(&text).unwrap();
    assert_eq!(batch, parsed);

    let mut store = store();
    let outcome = store.apply(&parsed).unwrap();
    let text = serde_json::to_string(&outcome).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["revision"], 4);
    assert_eq!(value["changed"]["changed_entities"][0], "hero");
    assert_eq!(value["changed"]["changed_materials"][0], "steel");
    assert!(value.get("preview").is_none());
}
