//! Boundary and robustness tests for `nx_commands`.
//!
//! These tests lock down the transactional behavior at its edges: empty
//! batches, repeated ops on one entity, validation vs. op errors, schema-aware
//! `set` path resolution, `undo`/`redo`/`restore` combinations, revision /
//! generation CAS and overflow, and parse errors.
//!
//! The P1 fixes changed several formerly surprising behaviors; the tests below
//! now assert the fixed semantics:
//!
//! * `set` resolves paths against the scene schema, so optional/defaulted
//!   fields that are omitted from the serialized JSON are addressable.
//! * Validation failures attribute the surfaced scene error to the op that
//!   introduced it (`op_index`), while still validating only the final state.
//! * `restore` advances the revision (`current + 1`) instead of moving it
//!   backwards; `undo`/`redo` still restore historical revisions (documented)
//!   and the monotonic store `generation` guards CAS across them.
//! * Revision exhaustion (`u64::MAX`) is a `C_REVISION_OVERFLOW` error instead
//!   of silently saturating.
//! * `apply` no longer rewrites `version`; a store must be constructed from a
//!   valid scene (`try_new` / `from_json_str`).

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

fn scene_store() -> SceneStore {
    SceneStore::from_json_str(SAMPLE).unwrap()
}

fn original() -> Scene {
    Scene::from_json_str(SAMPLE).unwrap()
}

fn original_with_version(version: u32) -> Scene {
    let mut scene = original();
    scene.version = version;
    scene
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn typed(ops: Vec<Command>) -> CommandBatch {
    CommandBatch {
        expected_revision: None,
        expected_generation: None,
        dry_run: false,
        ops,
    }
}

fn details_errors(error: &CommandError) -> Vec<SceneError> {
    let details = error
        .details
        .clone()
        .expect("validation error should carry scene error details");
    serde_json::from_value(details).expect("details should deserialize as SceneError list")
}

fn assert_all_diff_lists_empty(diff: &SceneDiff) {
    assert!(diff.added_entities.is_empty(), "added_entities: {:?}", diff.added_entities);
    assert!(diff.removed_entities.is_empty(), "removed_entities: {:?}", diff.removed_entities);
    assert!(diff.changed_entities.is_empty(), "changed_entities: {:?}", diff.changed_entities);
    assert!(diff.added_materials.is_empty(), "added_materials: {:?}", diff.added_materials);
    assert!(diff.removed_materials.is_empty(), "removed_materials: {:?}", diff.removed_materials);
    assert!(diff.changed_materials.is_empty(), "changed_materials: {:?}", diff.changed_materials);
}

// ---------------------------------------------------------------------------
// Empty batches and no-op batches
// ---------------------------------------------------------------------------

#[test]
fn empty_batch_advances_revision_and_reports_only_revision_diff() {
    let mut store = scene_store();
    let before = store.scene().clone();
    assert_eq!(store.generation(), 0);

    let outcome = store.apply(&batch(json!({"ops": []}))).unwrap();

    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert!(!outcome.dry_run);
    assert_eq!(outcome.applied_ops, 0);
    assert!(outcome.preview.is_none());
    // The "diff" is not literally empty: it records the revision move.
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    assert!(!outcome.changed.version_changed);
    assert!(!outcome.changed.settings_changed);
    assert_all_diff_lists_empty(&outcome.changed);

    // An empty batch is still a commit: revision +1, generation +1, one undo
    // entry. `revision` is a commit sequence number, not a content hash.
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
    assert!(store.can_undo());
    assert_eq!(store.scene().revision, 4);
    assert_eq!(store.scene().entities, before.entities);
    assert_eq!(store.scene().materials, before.materials);
    assert_eq!(store.scene().settings, before.settings);

    let undo_diff = store.undo().unwrap();
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 2);
    assert_eq!(undo_diff.revision_before, 4);
    assert_eq!(undo_diff.revision_after, 3);
    assert_all_diff_lists_empty(&undo_diff);
    assert!(!store.can_undo());
    assert!(store.can_redo());

    // A dry-run empty batch reports the same would-be revision/generation but
    // does not commit.
    let mut store = scene_store();
    let outcome = store.apply(&batch(json!({"dry_run": true, "ops": []}))).unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 0);
    let preview = outcome.preview.expect("dry run must include preview");
    assert_eq!(preview.revision, 4);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
    assert!(!store.can_redo());

    // An empty batch with a matching expected_revision also succeeds.
    let outcome = store
        .apply(&batch(json!({"expected_revision": 3, "ops": []})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(store.generation(), 1);
}

#[test]
fn empty_batch_on_default_store() {
    let mut store = SceneStore::default();
    assert_eq!(store.revision(), 0);
    assert_eq!(store.generation(), 0);
    assert_eq!(store.scene(), &Scene::default());
    assert_eq!(store.undo_depth(), 0);

    // CommandBatch::default() has empty ops and no expected revision.
    let outcome = store.apply(&CommandBatch::default()).unwrap();
    assert_eq!(outcome.revision, 1);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 0);
    assert_eq!(store.revision(), 1);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);

    store.undo().unwrap();
    assert_eq!(store.revision(), 0);
    assert_eq!(store.generation(), 2);
    assert_eq!(store.scene(), &Scene::default());
    assert!(!store.can_undo());
    assert!(store.can_redo());

    store.redo().unwrap();
    assert_eq!(store.revision(), 1);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 1);
    assert!(!store.can_redo());
}

#[test]
fn noop_batch_still_advances_revision_and_records_empty_diff() {
    let mut store = scene_store();
    let before = store.scene().clone();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.hidden","value":false},
            {"op":"set","path":"settings.width","value":640}
        ]})))
        .unwrap();
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    assert!(!outcome.changed.version_changed);
    assert!(!outcome.changed.settings_changed);
    assert_all_diff_lists_empty(&outcome.changed);

    // Content is untouched, revision moved, and an undo entry was created.
    assert_eq!(store.scene().entities, before.entities);
    assert_eq!(store.scene().materials, before.materials);
    assert_eq!(store.scene().settings, before.settings);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
}

#[test]
fn new_store_is_unchecked_but_try_new_validates_and_apply_does_not_repair() {
    // SceneStore::new accepts an invalid scene without complaint (it is the
    // unchecked constructor for trusted, already-validated scenes).
    let mut invalid = original();
    invalid
        .entities
        .get_mut("camera")
        .unwrap()
        .camera
        .as_mut()
        .unwrap()
        .fov_deg = 0.0;
    assert!(!invalid.validate().is_empty());

    let mut store = SceneStore::new(invalid.clone());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.scene(), &invalid);

    // The next apply (even an empty one) validates the working copy and fails.
    let err = store.apply(&CommandBatch::default()).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(
        err.path.as_deref(),
        Some("entities.camera.camera.fov_deg")
    );
    assert_eq!(err.hint, None);
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::CAMERA);
    // Failed validation does not commit, does not push undo, does not bump revision.
    assert_eq!(store.scene(), &invalid);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // The pre-existing camera error is not caused by any op (there are none), so
    // attribution leaves op_index as None.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"X"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.camera.camera.fov_deg"));
    assert_eq!(store.scene(), &invalid);
    assert!(!store.can_undo());

    // A valid snapshot can replace the invalid current state through restore
    // (restore validates the snapshot; the restored revision is current + 1).
    store.restore(original()).unwrap();
    let mut expected = original();
    expected.revision = 4;
    assert_eq!(store.scene(), &expected);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert!(store.can_undo());

    // `try_new` validates up front and reports the same structured error.
    let err = SceneStore::try_new(invalid.clone()).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.camera.camera.fov_deg"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::CAMERA);
    let valid = SceneStore::try_new(original()).unwrap();
    assert_eq!(valid.revision(), 3);
    assert_eq!(valid.generation(), 0);
    assert_eq!(valid.scene(), &original());

    // `apply` no longer silently rewrites `version`: a store constructed with
    // the wrong schema version fails validation instead of being "repaired".
    let mut wrong_version = original();
    wrong_version.version = 99;
    assert_eq!(
        wrong_version.validate().first().unwrap().code,
        error_code::SCHEMA_VERSION
    );
    let mut store = SceneStore::new(wrong_version);
    let err = store.apply(&CommandBatch::default()).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("version"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::SCHEMA_VERSION);
    // Failed validation commits nothing and leaves the store at rev 3.
    assert_eq!(store.revision(), 3);
    assert_eq!(store.scene().version, 99);
    assert!(!store.can_undo());
    // `try_new` rejects the same scene up front.
    let err = SceneStore::try_new(original_with_version(99)).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("version"));
}

// ---------------------------------------------------------------------------
// Multiple ops on the same entity / same batch ordering
// ---------------------------------------------------------------------------

#[test]
fn same_entity_multiple_ops_last_write_wins() {
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"p","entity":{}},
            {"op":"set_transform","id":"p","translation":[1.0,2.0,3.0]},
            {"op":"set","path":"entities.p.transform.translation.0","value":7.0},
            {"op":"rename","id":"p","name":"P"},
            {"op":"set","path":"entities.p.tags","value":["x"]},
            {"op":"set_transform","id":"p","rotation_euler_deg":[0.0,90.0,0.0]},
            {"op":"set_light","id":"sun","intensity":2.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.applied_ops, 7);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    // "p" did not exist before: added, not changed. "sun" changed in place.
    assert_eq!(outcome.changed.added_entities, vec!["p".to_string()]);
    assert_eq!(outcome.changed.changed_entities, vec!["sun".to_string()]);
    assert!(outcome.changed.removed_entities.is_empty());

    let p = &store.scene().entities["p"];
    assert_eq!(p.transform.translation, [7.0, 2.0, 3.0]);
    assert_eq!(p.transform.rotation_euler_deg, [0.0, 90.0, 0.0]);
    assert_eq!(p.transform.scale, [1.0, 1.0, 1.0]);
    assert_eq!(p.name.as_deref(), Some("P"));
    assert_eq!(p.tags, vec!["x".to_string()]);
    assert!(p.mesh.is_none());
    assert_eq!(
        store.scene().entities["sun"].light.as_ref().unwrap().intensity(),
        2.0
    );

    // delete + respawn the same id in one batch: the entity existed before and
    // after, so it is reported as changed (not removed + added).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"delete","id":"p"},
            {"op":"spawn","id":"p","entity":{"name":"P2"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.changed.changed_entities, vec!["p".to_string()]);
    assert!(outcome.changed.added_entities.is_empty());
    assert!(outcome.changed.removed_entities.is_empty());
    assert_eq!(store.scene().entities["p"].name.as_deref(), Some("P2"));
    assert_eq!(store.scene().entities["p"].tags, Vec::<String>::new());

    // Undo restores the pre-batch entity (name "P", tags ["x"]).
    let undo_diff = store.undo().unwrap();
    assert_eq!(store.scene().entities["p"].name.as_deref(), Some("P"));
    assert_eq!(store.scene().entities["p"].tags, vec!["x".to_string()]);
    assert_eq!(undo_diff.revision_before, 5);
    assert_eq!(undo_diff.revision_after, 4);
    assert_eq!(undo_diff.changed_entities, vec!["p".to_string()]);
}

#[test]
fn spawn_then_delete_in_one_batch_leaves_no_entity_diff() {
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"temp","entity":{}},
            {"op":"set_transform","id":"temp","translation":[1.0,1.0,1.0]},
            {"op":"delete","id":"temp"}
        ]})))
        .unwrap();
    assert_eq!(outcome.applied_ops, 3);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    // The entity never existed before and does not exist after: no diff entry.
    assert_all_diff_lists_empty(&outcome.changed);
    assert!(store.scene().entities.get("temp").is_none());
    assert_eq!(store.scene().entities.len(), original().entities.len());
    let mut expected = original();
    expected.revision = 4;
    assert_eq!(store.scene(), &expected);
}

#[test]
fn ops_before_a_failed_op_are_rolled_back_and_later_errors_ignored() {
    let mut store = scene_store();

    // An earlier valid op does not land when a later op fails.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"rename","id":"hero","name":"OK"},
            {"op":"delete","id":"ghost"},
            {"op":"rename","id":"ghost2","name":"AlsoMissing"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.ghost"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());

    // delete then set on the deleted entity: PATH_NOT_FOUND at the set op.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"delete","id":"hero"},
            {"op":"set","path":"entities.hero.name","value":"x"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero.name"));
    assert_eq!(store.scene(), &original());

    // delete then transform the deleted entity: C_MISSING at the transform op.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"delete","id":"hero"},
            {"op":"set_transform","id":"hero","translation":[0.0,0.0,0.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero"));
    assert_eq!(store.scene(), &original());

    // A set that targets an entity spawned later in the same batch fails at op 0.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.newbie.name","value":"x"},
            {"op":"spawn","id":"newbie","entity":{}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.newbie.name"));
    assert_eq!(store.scene(), &original());

    // delete + respawn in the same batch is allowed.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"delete","id":"hero"},
            {"op":"spawn","id":"hero","entity":{"name":"Reborn"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Reborn"));
    assert!(store.scene().entities["hero"].mesh.is_none());
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(outcome.changed.added_entities.is_empty());
    assert!(outcome.changed.removed_entities.is_empty());
}

// ---------------------------------------------------------------------------
// Spawn / validation errors
// ---------------------------------------------------------------------------

#[test]
fn spawn_with_missing_material_fails_validation_with_op_index() {
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"rename","id":"hero","name":"Changed"},
            {"op":"spawn","id":"a","entity":{"mesh":{"primitive":"cube","material":"ghost"}}}
        ]})))
        .unwrap_err();

    assert_eq!(err.code, code::VALIDATION);
    // Validation still runs on the final state only, but the surfaced error is
    // attributed to the op that introduced it: op 1 spawned the dangling
    // material reference.
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.a.mesh.material"));
    assert!(err.message.starts_with("[E004]"));
    assert!(err.message.contains("entity 'a'"));
    assert!(err.message.contains("ghost"));
    assert!(err.message.contains("unknown material"));
    assert!(err
        .hint
        .as_deref()
        .unwrap()
        .contains("add materials.ghost"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert_eq!(
        details[0].path.as_deref(),
        Some("entities.a.mesh.material")
    );

    // Both the rename and the spawn were rolled back.
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
    assert!(!store.can_redo());
}

#[test]
fn validation_error_attribution_follows_the_surfaced_scene_error() {
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"zzz","entity":{"mesh":{"primitive":"cube","material":"missing_z"}}},
            {"op":"spawn","id":"aaa","entity":{"mesh":{"primitive":"cube","material":"missing_a"}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    // The surfaced message/path still describe the lexicographically first
    // failing entity ("aaa"), not the first offending op ("zzz"); the op_index
    // matches the surfaced error, so it points at op 1, the spawn of "aaa".
    // That is consistent (not misleading): details keeps both errors in scene
    // order and the caller can fix them iteratively.
    assert_eq!(err.op_index, Some(1));
    assert!(
        err.message.contains("entity 'aaa'"),
        "message should mention the first scene error: {}",
        err.message
    );
    assert!(
        !err.message.contains("entity 'zzz'"),
        "only the first scene error is in the message: {}",
        err.message
    );
    assert_eq!(err.path.as_deref(), Some("entities.aaa.mesh.material"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].path.as_deref(), Some("entities.aaa.mesh.material"));
    assert_eq!(details[1].path.as_deref(), Some("entities.zzz.mesh.material"));
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert_eq!(details[1].code, error_code::MATERIAL_REF);
    assert_eq!(store.scene(), &original());
}

#[test]
fn validation_error_hint_is_empty_string_when_first_error_has_no_hint() {
    let mut store = scene_store();

    // Camera fov 0: the first scene error has no hint, so from_scene_errors
    // leaves the hint as None.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"a","entity":{"camera":{"fov_deg":0.0}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.a.camera.fov_deg"));
    assert_eq!(err.hint, None);
    assert!(err.message.starts_with("[E006]"));
    assert!(err
        .message
        .contains("camera.fov_deg must be finite and in (0, 180)"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].hint, None);

    // Blank entity name: same empty-hint behavior.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"a","entity":{"name":"  "}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.a.name"));
    assert_eq!(err.hint, None);
    assert!(err.message.contains("entity name must not be empty"));

    // When the first error does carry a hint it is preserved (and contains the
    // material suggestion).
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"a","entity":{"mesh":{"primitive":"cube","material":"ghost"}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert!(err
        .hint
        .as_deref()
        .is_some_and(|hint| hint.contains("add materials.ghost")));

    // A first error with a hint plus a later error without one: the hint comes
    // from the first error only; all errors are in details.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"a","entity":{
                "mesh":{"primitive":"cube","material":"ghost"},
                "camera":{"fov_deg":0.0}
            }}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    // Entity validation order: camera before mesh.
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].code, error_code::CAMERA);
    assert_eq!(details[1].code, error_code::MATERIAL_REF);
    assert_eq!(err.path.as_deref(), Some("entities.a.camera.fov_deg"));
    assert_eq!(err.hint, None);

    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());
}

#[test]
fn command_error_from_scene_errors_direct_edge_cases() {
    // Empty list: no path, no hint, empty details.
    let err = CommandError::from_scene_errors(&[]);
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.message, "scene validation failed");
    assert_eq!(err.path, None);
    assert_eq!(err.hint, None);
    assert_eq!(err.op_index, None);
    assert_eq!(err.details, Some(json!([])));

    // A bare error (no path/hint) leaves both as None.
    let bare = SceneError::new("E999", "bare problem");
    let err = CommandError::from_scene_errors(std::slice::from_ref(&bare));
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.message, "[E999] bare problem");
    assert_eq!(err.path, None);
    assert_eq!(err.hint, None);
    assert_eq!(
        err.details,
        Some(json!([{"code": "E999", "message": "bare problem"}]))
    );
    // With no path/hint, Display omits those sections.
    let rendered = err.to_string();
    assert!(rendered.starts_with("[C_VALIDATION] [E999] bare problem"));
    assert!(!rendered.contains(" at "));
    assert!(!rendered.contains("hint: "));

    // Multiple errors: message/path/hint come from the first, details keeps all.
    let first = SceneError::new(error_code::MATERIAL_REF, "first").with_path("p.first");
    let second = SceneError::new(error_code::VALUE, "second").with_path("p.second");
    let err = CommandError::from_scene_errors(&[first, second]);
    assert_eq!(err.message, "[E004] first at p.first");
    assert_eq!(err.path.as_deref(), Some("p.first"));
    assert_eq!(err.hint, None);
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[1].code, error_code::VALUE);
}

#[test]
fn spawn_invalid_ids_duplicates_and_blank_fields() {
    let mut store = scene_store();

    // Id validation runs inside the op and therefore has an op_index and a path.
    let long_id = "a".repeat(65);
    for id in ["", "1bad", "-bad", "bad.id", "bad id", long_id.as_str()] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"spawn","id":id,"entity":{}}]})))
            .unwrap_err();
        assert_eq!(err.code, code::ID, "id {id:?}");
        assert_eq!(err.path.as_deref(), Some("id"), "id {id:?}");
        assert_eq!(err.op_index, Some(0), "id {id:?}");
        assert!(err.message.contains("invalid entity id"), "id {id:?}");
        assert!(err.hint.as_deref().unwrap().contains("[A-Za-z_]"));
    }
    assert_eq!(store.scene(), &original());

    // Id errors take precedence over scene validation errors in the same op.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"bad.id","entity":{"camera":{"fov_deg":0.0}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::ID);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.details, None);

    // Existing id: C_EXISTS.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"spawn","id":"hero","entity":{}}]})))
        .unwrap_err();
    assert_eq!(err.code, code::EXISTS);
    assert_eq!(err.path.as_deref(), Some("entities.hero"));
    assert_eq!(err.op_index, Some(0));
    assert!(err.hint.as_deref().unwrap().contains("another id"));

    // Spawning the same new id twice in one batch fails on the second op.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"dup","entity":{}},
            {"op":"spawn","id":"dup","entity":{}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::EXISTS);
    assert_eq!(err.op_index, Some(1));
    assert!(store.scene().entities.get("dup").is_none());
    assert_eq!(store.scene(), &original());

    // A 64-char id is accepted.
    let id64 = "a".repeat(64);
    store
        .apply(&batch(json!({"ops": [{"op":"spawn","id":id64,"entity":{}}]})))
        .unwrap();
    assert!(store.scene().entities.contains_key(&id64));

    // Entities that parse but fail validation are attributed to the spawn op
    // and rolled back each time.
    let invalid_entities = [
        (json!({"name": "  "}), "entities.x.name", error_code::ENTITY, "must not be empty"),
        (json!({"name": ""}), "entities.x.name", error_code::ENTITY, "must not be empty"),
        (json!({"tags": ["", "ok"]}), "entities.x.tags[0]", error_code::ENTITY, "tags must not be empty"),
        (json!({"tags": ["ok", " "] }), "entities.x.tags[1]", error_code::ENTITY, "tags must not be empty"),
        (json!({"camera": {"fov_deg": 0.0}}), "entities.x.camera.fov_deg", error_code::CAMERA, "fov_deg"),
        (json!({"transform": {"scale": [0.0, 1.0, 1.0]}}), "entities.x.transform.scale", error_code::VALUE, "non-zero"),
        (json!({"mesh": {"primitive": "cube", "material": "ghost"}}), "entities.x.mesh.material", error_code::MATERIAL_REF, "unknown material"),
    ];
    for (entity, path, expected_code, message_part) in invalid_entities {
        let before = store.scene().clone();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"spawn","id":"x","entity":entity}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details[0].code, expected_code, "path {path}");
        assert!(details[0].message.contains(message_part), "path {path}: {}", details[0].message);
        assert!(!store.scene().entities.contains_key("x"));
        assert_eq!(store.scene(), &before);
        assert_eq!(store.revision(), 4, "only the 64-char spawn committed before this");
    }

    // A blank description is allowed (only names/tags are checked).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"x","entity":{"description":"","tags":[]}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(store.scene().entities.contains_key("x"));
}

// ---------------------------------------------------------------------------
// `set` path resolution and type errors
// ---------------------------------------------------------------------------

#[test]
fn set_number_key_on_object_and_array_index_errors() {
    let mut store = scene_store();

    // Numeric path segments only index arrays inside arrays; a numeric key on an
    // object is PATH_NOT_FOUND. Out-of-bounds, negative and non-numeric indices
    // are also PATH_NOT_FOUND (there is no separate "bad index" code).
    let cases: &[(&str, Value)] = &[
        ("entities.hero.transform.0", json!(1.0)),
        ("entities.hero.0", json!(1.0)),
        ("entities.0", json!({})),
        ("entities.hero.transform.translation.-1", json!(1.0)),
        ("entities.hero.transform.translation.x", json!(1.0)),
        ("entities.hero.transform.translation.3", json!(1.0)),
        ("entities.hero.transform.translation.0.1", json!(1.0)),
        ("entities.hero.tags.1", json!("x")),
        ("entities.hero.tags.9", json!("x")),
        ("entities.hero.tags.-1", json!("x")),
        ("entities.hero.tags.first", json!("x")),
    ];
    for (path, value) in cases {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert_eq!(err.details, None, "path {path}");
        assert!(err.message.contains("does not exist") || err.message.contains("not a valid array index"));
    }
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);

    // Valid direct array element write.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.tags.0","value":"solo"}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().entities["hero"].tags, vec!["solo".to_string()]);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);

    // Wrong element type for a Vec<String>: C_DESERIALIZE.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.tags.0","value":5}]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(err.path.as_deref(), Some("entities.hero.tags.0"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(store.scene().entities["hero"].tags, vec!["solo".to_string()]);

    // Replacing the whole tags list with a non-array is also C_DESERIALIZE.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.tags","value":"nope"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(err.path.as_deref(), Some("entities.hero.tags"));
}

#[test]
fn set_creates_and_clears_optional_and_defaulted_fields() {
    // `null` is accepted for Option<T> fields and clears them. The key is then
    // omitted from the serialized JSON, but the schema-aware `set` path still
    // knows the field and can create it again.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.name","value":null}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().entities["hero"].name, None);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]
        .get("name")
        .is_none());
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.name","value":"Hero"}]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Hero"));
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);

    // Setting an already-absent optional component to null is an idempotent
    // no-op: the value clears to None and nothing is added to the JSON.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.camera","value":null}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(store.scene().entities["hero"].camera.is_none());
    assert_all_diff_lists_empty(&outcome.changed);

    // description can be cleared and re-created the same way.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.description","value":null}]})))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].description, None);
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.description","value":"the cube"}]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].description.as_deref(),
        Some("the cube")
    );

    // Clearing a whole optional component through `set ... null` works and
    // validation then sees no camera; the component can be added back by `set`
    // with a whole component value (omitted camera fields take defaults).
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.camera.camera","value":null}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(store.scene().entities["camera"].camera.is_none());
    assert!(store.scene().active_camera().is_none());
    assert_eq!(outcome.changed.changed_entities, vec!["camera".to_string()]);
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.camera.camera","value":{"fov_deg":60.0}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    let camera = store.scene().entities["camera"].camera.as_ref().unwrap();
    assert_eq!(camera.fov_deg, 60.0);
    assert_eq!(camera.near, 0.1);
    assert_eq!(camera.far, 1000.0);
    assert!(camera.active);
    assert!(camera.aspect.is_none());

    // Every optional/defaulted field that is omitted from the serialized SAMPLE
    // scene is now addressable through `set` and yields a valid scene.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            // Optional components omitted when None.
            {"op":"set","path":"entities.hero.camera","value":{"fov_deg":45.0}},
            {"op":"set","path":"entities.hero.light","value":{"type":"directional","color":[1.0,1.0,1.0],"intensity":1.0}},
            // Camera.aspect is None → omitted.
            {"op":"set","path":"entities.camera.camera.aspect","value":1.5},
            // Transform.rotation_euler_deg is all zero → omitted.
            {"op":"set","path":"entities.hero.transform.rotation_euler_deg","value":[0.0, 0.0, 90.0]},
            // RenderSettings.active_camera is None → omitted.
            {"op":"set","path":"settings.active_camera","value":"camera"}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 5);
    let scene = store.scene();
    assert_eq!(scene.entities["hero"].camera.as_ref().unwrap().fov_deg, 45.0);
    assert_eq!(scene.entities["hero"].light.as_ref().unwrap().intensity(), 1.0);
    assert_eq!(scene.entities["camera"].camera.as_ref().unwrap().aspect, Some(1.5));
    assert_eq!(
        scene.entities["hero"].transform.rotation_euler_deg,
        [0.0, 0.0, 90.0]
    );
    assert_eq!(scene.settings.active_camera.as_deref(), Some("camera"));
    assert!(scene.validate().is_empty());

    // A child path into an absent defaulted array materializes the default
    // first, then applies the element write.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.rotation_euler_deg.0","value":45.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(
        store.scene().entities["hero"].transform.rotation_euler_deg,
        [45.0, 0.0, 0.0]
    );

    // Point-light `range` is None → omitted; it can be set through `set` and
    // cleared again with null.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"lamp2","entity":{
                "light":{"type":"point","color":[1.0,1.0,1.0],"intensity":2.0}
            }}
        ]})))
        .unwrap();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.lamp2.light.range","value":5.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    match store.scene().entities["lamp2"].light.as_ref() {
        Some(Light::Point { intensity, range, .. }) => {
            assert_eq!(*intensity, 2.0);
            assert_eq!(*range, Some(5.0));
        }
        other => panic!("expected a point light, got {other:?}"),
    }
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.lamp2.light.range","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert!(matches!(
        store.scene().entities["lamp2"].light.as_ref(),
        Some(Light::Point { range: None, .. })
    ));

    // `range` is not part of a directional light's schema, and a child path
    // cannot dive through an absent component.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.sun.light.range","value":5.0}]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert!(err.hint.as_deref().unwrap().contains("point lights"));
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.light.range","value":5.0}]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert!(err.hint.as_deref().unwrap().contains("entities.hero.light"));
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.camera.fov_deg","value":50.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.path.as_deref(), Some("entities.hero.camera.fov_deg"));
    assert!(err.message.contains("optional component 'entities.hero.camera' is absent"));
    assert!(err.hint.as_deref().unwrap().contains("entities.hero.camera"));
    assert_eq!(store.scene(), &original());

    // Typing mistakes on a creatable optional field still fail deserialization
    // (and never mutate), because schema-aware path resolution does not bypass
    // the type check.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.name","value":5}]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(err.path.as_deref(), Some("entities.hero.name"));
    assert_eq!(err.op_index, Some(0));
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero.camera","value":"nope"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.rotation_euler_deg","value":null}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(
        err.path.as_deref(),
        Some("entities.hero.transform.rotation_euler_deg")
    );
    assert_eq!(store.scene(), &original());

    // Typos are still rejected: schema awareness only creates fields that the
    // schema actually has.
    for path in [
        "entities.hero.trnasform",
        "entities.hero.camera.typo",
        "entities.hero.transform.rotation_deg",
        "entities.hero.mesh.cast_shadow_typo",
    ] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":1.0}]})))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
    }
    assert_eq!(store.scene(), &original());

    // An existing optional component is still addressable: replacing `mesh`
    // wholesale works and omitted fields (`cast_shadow`) fall back to defaults.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.mesh","value":{"primitive":"sphere","material":"steel"}}
        ]})))
        .unwrap();
    let mesh = store.scene().entities["hero"].mesh.as_ref().unwrap();
    assert_eq!(mesh.primitive, Primitive::Sphere);
    assert_eq!(mesh.material, "steel");
    assert!(mesh.cast_shadow);

    // Whole-object replacement still works and makes dot paths addressable.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform","value":{
                "translation": [0.0, 0.0, 0.0],
                "rotation_euler_deg": [0.0, 0.0, 90.0]
            }}
        ]})))
        .unwrap();
    let transform = &store.scene().entities["hero"].transform;
    assert_eq!(transform.rotation_euler_deg, [0.0, 0.0, 90.0]);
    assert_eq!(transform.translation, [0.0, 0.0, 0.0]);
    assert_eq!(transform.scale, [1.0, 1.0, 1.0]); // default restored
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.rotation_euler_deg.0","value":45.0}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].transform.rotation_euler_deg,
        [45.0, 0.0, 90.0]
    );

    // Whole settings replacement also keeps `active_camera` addressable.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings","value":{"active_camera":"camera"}}
        ]})))
        .unwrap();
    assert_eq!(store.scene().settings.active_camera.as_deref(), Some("camera"));
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings.active_camera","value":null}
        ]})))
        .unwrap();
    assert_eq!(store.scene().settings.active_camera, None);
    assert!(outcome.changed.settings_changed);
}

#[test]
fn set_structure_and_forbidden_paths() {
    let mut store = scene_store();

    // revision/version are managed by the transaction system; the check applies
    // to the first path segment only.
    for path in ["revision", "version", "revision.0", "version.x", "revision.foo.bar"] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":1}]})))
            .unwrap_err();
        assert_eq!(err.code, code::FORBIDDEN_PATH, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert!(err.hint.as_deref().unwrap().contains("expected_revision"));
        assert!(!err.message.contains("revision") || err.message.contains("managed by the transaction system"));
    }

    // Empty or malformed paths are PATH_NOT_FOUND (including double/trailing dots).
    for path in [
        "",
        ".",
        "entities.",
        ".entities",
        "entities..hero",
        "entities.hero.",
        "entities.hero.transform.",
        ".revision",
    ] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":1}]})))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path:?}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path:?}");
    }
    // `.revision` is not the root `revision`, so it falls through to not-found.
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
}

#[test]
fn set_type_errors_are_deserialize_and_range_errors_are_validation() {
    let mut store = scene_store();
    let before = store.scene().clone();

    // JSON values that do not fit the schema → C_DESERIALIZE with op_index.
    let bad_types: &[(&str, Value)] = &[
        ("settings.width", json!("640")),
        ("settings.width", json!(-1)),
        ("settings.width", json!([640])),
        ("settings.height", json!(1.5)),
        ("settings", json!("x")),
        ("entities", json!("x")),
        ("entities.hero", json!("x")),
        ("entities.hero.hidden", json!("true")),
        ("entities.hero.hidden", json!(1)),
        ("entities.hero.tags", json!("not-a-list")),
        ("entities.hero.tags", json!([1, 2])),
        ("entities.hero.transform", json!("x")),
        ("entities.hero.transform.translation", json!([1.0, 2.0])),
        ("entities.hero.transform.translation", json!([1.0, 2.0, 3.0, 4.0])),
        ("entities.hero.transform.translation.0", json!(null)),
        ("entities.hero.transform.translation.0", json!(true)),
        ("entities.hero.transform.translation.0", json!("1.5")),
        ("entities.hero.transform.translation.0", json!("NaN")),
        ("entities.hero.transform.translation.0", json!("inf")),
        ("entities.hero.transform.translation.0", json!([])),
        ("entities.hero.transform.scale", json!([1.0, 1.0])),
        ("entities.hero.mesh", json!({})),
        ("entities.hero.mesh.primitive", json!("pyramid")),
        ("entities.hero.mesh.cast_shadow", json!("yes")),
        ("entities.sun.light.type", json!("spot")),
        ("entities.sun.light.intensity", json!("1.0")),
        ("entities.camera.camera.fov_deg", json!("60")),
        ("entities.camera.camera.fov_deg", json!(null)),
        ("entities.camera.camera.near", json!(null)),
        ("materials.steel.metallic", json!("high")),
        ("materials.steel.base_color", json!([1.0, 1.0, 1.0])),
        ("materials.steel.emissive", json!([1.0, 1.0])),
    ];
    for (path, value) in bad_types {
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
        assert!(err.hint.as_deref().unwrap().contains("JSON type/shape"));
        assert_eq!(store.scene(), &before, "path {path} must not mutate");
    }
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());

    // Values that parse but violate scene validation → C_VALIDATION, attributed
    // to the single op that introduced the invalid value.
    let bad_values: &[(&str, Value, &str, &str)] = &[
        ("settings.width", json!(0), "settings.width", error_code::SETTINGS),
        ("settings.width", json!(8193), "settings.width", error_code::SETTINGS),
        ("settings.height", json!(0), "settings.height", error_code::SETTINGS),
        (
            "settings",
            json!({"width": 640, "height": 360, "clear_color": [0.0, 0.0, 0.0], "active_camera": "hero"}),
            "settings.active_camera",
            error_code::CAMERA,
        ),
        (
            "settings",
            json!({"width": 640, "height": 360, "clear_color": [-0.1, 0.0, 0.0]}),
            "settings.clear_color[0]",
            error_code::SETTINGS,
        ),
        (
            "entities.hero.transform.scale",
            json!([0.0, 1.0, 1.0]),
            "entities.hero.transform.scale",
            error_code::VALUE,
        ),
        (
            "materials.steel.metallic",
            json!(1.5),
            "materials.steel.metallic",
            error_code::MATERIAL,
        ),
        (
            "materials.steel.roughness",
            json!(0.0),
            "materials.steel.roughness",
            error_code::MATERIAL,
        ),
        (
            "entities.hero.mesh.material",
            json!("ghost"),
            "entities.hero.mesh.material",
            error_code::MATERIAL_REF,
        ),
    ];
    for (path, value, expected_path, expected_code) in bad_values {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        let details = details_errors(&err);
        assert_eq!(details[0].code, *expected_code, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "path {path}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "path {path}");
        assert_eq!(store.scene(), &before, "path {path} must not mutate");
    }
    assert_eq!(store.revision(), 3);
    assert!(!store.can_undo());

    // Valid boundary values are accepted: 8192 wide, roughness 1.0, metallic 1.0.
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"settings.width","value":8192}]})))
        .unwrap();
    assert_eq!(store.scene().settings.width, 8192);
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.metallic","value":1.0},
            {"op":"set","path":"materials.steel.roughness","value":1.0},
            {"op":"set","path":"settings.width","value":8192}
        ]})))
        .unwrap();
    assert_eq!(store.scene().materials["steel"].metallic, 1.0);
    assert_eq!(store.scene().materials["steel"].roughness, 1.0);
}

#[test]
fn struct_fields_reject_positional_json_arrays() {
    // JSON arrays may only fill real array fields. A sequence must never stand
    // in for a struct/object positionally (previously `[]` reset a block to its
    // defaults). `set` goes through the same strict scene decoder as
    // `Scene::from_json_str`, so these are C_DESERIALIZE with the command path
    // and the whole batch is rolled back.
    let cases: &[(&str, Value, &str)] = &[
        // (command path, value, expected array path in the strict error)
        ("settings", json!([]), "settings"),
        ("settings", json!([100, 200]), "settings"),
        (
            "settings",
            json!([640, 360, [0.0, 0.0, 0.0], "camera"]),
            "settings",
        ),
        ("entities", json!([]), "entities"),
        ("materials", json!([]), "materials"),
        ("entities.hero", json!([]), "entities.hero"),
        ("entities.hero.transform", json!([]), "entities.hero.transform"),
        ("entities.hero.camera", json!([]), "entities.hero.camera"),
        ("entities.hero.light", json!([]), "entities.hero.light"),
        ("entities.hero.mesh", json!([]), "entities.hero.mesh"),
        ("entities.hero.motion", json!([]), "entities.hero.motion"),
        (
            "entities.hero.motion.orbit",
            json!([]),
            "entities.hero.motion.orbit",
        ),
        ("runtime", json!([]), "runtime"),
        ("materials.steel", json!([]), "materials.steel"),
        (
            "materials.steel",
            json!([[0.1, 0.2, 0.3, 1.0], 0.25, 0.75]),
            "materials.steel",
        ),
        (
            "materials.steel.pattern",
            json!([]),
            "materials.steel.pattern",
        ),
    ];
    for (path, value, reported_path) in cases {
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
        assert!(
            err.message.contains("found an array"),
            "path {path}: {}",
            err.message
        );
        assert!(
            err.message.contains(&format!("at `{reported_path}`")),
            "path {path}: {}",
            err.message
        );
        assert!(err.hint.as_deref().unwrap().contains("JSON type/shape"));
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
    }

    // Real array fields still accept arrays through `set`.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.tags","value":["hero","editable"]},
            {"op":"set","path":"entities.hero.transform.translation","value":[1.0, 2.0, 3.0]},
            {"op":"set","path":"settings.clear_color","value":[0.1, 0.2, 0.3]},
            {"op":"set","path":"entities.hero.motion.spin_deg_per_s","value":[0.0, 90.0, 0.0]},
            {"op":"set","path":"materials.steel.pattern.color_a","value":[1.0, 0.0, 0.0, 1.0]}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 5);
    let scene = store.scene();
    assert_eq!(
        scene.entities["hero"].tags,
        vec!["hero".to_string(), "editable".to_string()]
    );
    assert_eq!(scene.entities["hero"].transform.translation, [1.0, 2.0, 3.0]);
    assert_eq!(scene.settings.clear_color, [0.1, 0.2, 0.3]);
    assert_eq!(
        scene.entities["hero"]
            .motion
            .as_ref()
            .unwrap()
            .spin_deg_per_s,
        [0.0, 90.0, 0.0]
    );
    assert_eq!(
        scene.materials["steel"]
            .pattern
            .as_ref()
            .unwrap()
            .color_a,
        [1.0, 0.0, 0.0, 1.0]
    );
    assert!(scene.validate().is_empty());
}

#[test]
fn set_float_overflow_from_json_becomes_infinity_and_fails_validation() {
    // 1e39 fits in f64 but overflows f32 to +inf. Going through serde_json's
    // value conversion, the f32 cast yields infinity and validation rejects it
    // as a non-finite VALUE error (no C_DESERIALIZE).
    // The error is reported as a scene validation failure even though the
    // value was supplied as JSON (`1e39` is accepted at parse time) and is
    // attributed to the op that wrote it.
    let mut store = scene_store();
    for (path, expected_path) in [
        ("entities.hero.transform.translation.1", "entities.hero.transform.translation[1]"),
        ("entities.hero.transform.translation.0", "entities.hero.transform.translation[0]"),
        ("entities.sun.light.intensity", "entities.sun.light.intensity"),
        ("materials.steel.metallic", "materials.steel.metallic"),
        ("entities.camera.camera.fov_deg", "entities.camera.camera.fov_deg"),
        ("settings.clear_color.1", "settings.clear_color[1]"),
    ] {
        let err = store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":path,"value":1.0e39_f64}
            ]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(expected_path), "path {path}");
        assert!(
            details[0].message.contains("finite"),
            "path {path}: {}",
            details[0].message
        );
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
    }

    // -1e39 overflows to -inf and fails the same way.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.translation.0","value":-1.0e39_f64}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    let details = details_errors(&err);
    assert!(details[0].message.contains("finite"));

    // 1e38 fits in f32 and is accepted.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.translation.0","value":1.0e38_f64}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(
        store.scene().entities["hero"].transform.translation[0],
        1.0e38_f32
    );
}

// ---------------------------------------------------------------------------
// Typed commands and non-finite floats (not expressible as JSON)
// ---------------------------------------------------------------------------

#[test]
fn typed_non_finite_values_are_rejected_by_validation() {
    let mut store = scene_store();
    let before = store.scene().clone();

    // (ops, expected first error path, expected scene error code)
    let cases: Vec<(Vec<Command>, &str, &str)> = vec![
        (
            vec![Command::SetTransform {
                id: "hero".into(),
                translation: Some([f32::NAN, 0.0, 0.0]),
                rotation_euler_deg: None,
                scale: None,
            }],
            "entities.hero.transform.translation[0]",
            error_code::VALUE,
        ),
        (
            vec![Command::SetTransform {
                id: "hero".into(),
                translation: None,
                rotation_euler_deg: Some([0.0, f32::INFINITY, 0.0]),
                scale: None,
            }],
            "entities.hero.transform.rotation_euler_deg[1]",
            error_code::VALUE,
        ),
        (
            vec![Command::SetTransform {
                id: "hero".into(),
                translation: None,
                rotation_euler_deg: None,
                scale: Some([f32::NEG_INFINITY, 1.0, 1.0]),
            }],
            "entities.hero.transform.scale[0]",
            error_code::VALUE,
        ),
        (
            vec![Command::SetLight {
                id: "sun".into(),
                color: None,
                intensity: Some(f32::NAN),
            }],
            "entities.sun.light.intensity",
            error_code::LIGHT,
        ),
        (
            vec![Command::SetLight {
                id: "sun".into(),
                color: Some([f32::NAN, 0.0, 0.0]),
                intensity: None,
            }],
            "entities.sun.light.color[0]",
            error_code::VALUE,
        ),
        (
            vec![Command::SetMaterial {
                material: "steel".into(),
                base_color: Some([f32::NAN, 0.0, 0.0, 1.0]),
                metallic: None,
                roughness: None,
                emissive: None,
                pattern: None,
                unlit: None,
            }],
            "materials.steel.base_color[0]",
            error_code::MATERIAL,
        ),
        (
            vec![Command::SetMaterial {
                material: "steel".into(),
                base_color: None,
                metallic: Some(f32::NAN),
                roughness: None,
                emissive: None,
                pattern: None,
                unlit: None,
            }],
            "materials.steel.metallic",
            error_code::MATERIAL,
        ),
        (
            vec![Command::SetMaterial {
                material: "steel".into(),
                base_color: None,
                metallic: None,
                roughness: Some(f32::INFINITY),
                emissive: None,
                pattern: None,
                unlit: None,
            }],
            "materials.steel.roughness",
            error_code::MATERIAL,
        ),
        (
            vec![Command::SetMaterial {
                material: "steel".into(),
                base_color: None,
                metallic: None,
                roughness: None,
                emissive: Some([f32::NAN, 0.0, 0.0]),
                pattern: None,
                unlit: None,
            }],
            "materials.steel.emissive[0]",
            error_code::VALUE,
        ),
        (
            vec![Command::Spawn {
                id: "x".into(),
                entity: Entity {
                    camera: Some(Camera {
                        fov_deg: f32::NAN,
                        ..Camera::default()
                    }),
                    ..Entity::default()
                },
            }],
            "entities.x.camera.fov_deg",
            error_code::CAMERA,
        ),
        (
            vec![Command::Spawn {
                id: "x".into(),
                entity: Entity {
                    light: Some(Light::Point {
                        color: [1.0, 1.0, 1.0],
                        intensity: 1.0,
                        range: Some(f32::INFINITY),
                    }),
                    ..Entity::default()
                },
            }],
            "entities.x.light.range",
            error_code::LIGHT,
        ),
    ];

    for (ops, expected_path, expected_code) in cases {
        let err = store.apply(&typed(ops)).unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {expected_path}");
        // Each case is a single typed op, which introduced the failing state.
        assert_eq!(err.op_index, Some(0), "path {expected_path}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "path {expected_path}: {details:?}");
        assert_eq!(details[0].code, *expected_code, "path {expected_path}");
        assert_eq!(details[0].path.as_deref(), Some(expected_path));
        assert_eq!(err.path.as_deref(), Some(expected_path));
        assert_eq!(store.scene(), &before, "path {expected_path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert!(!store.can_undo());
    }

    // Typed blank name / tags and zero scale.
    let err = store
        .apply(&typed(vec![Command::Rename {
            id: "hero".into(),
            name: "   ".into(),
        }]))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("entities.hero.name"));
    assert_eq!(err.hint, None);

    let err = store
        .apply(&typed(vec![Command::Spawn {
            id: "x".into(),
            entity: Entity {
                tags: vec!["ok".into(), "  ".into()],
                ..Entity::default()
            },
        }]))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("entities.x.tags[1]"));

    let err = store
        .apply(&typed(vec![Command::SetTransform {
            id: "hero".into(),
            translation: None,
            rotation_euler_deg: None,
            scale: Some([0.0, 0.0, 1.0]),
        }]))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    let details = details_errors(&err);
    // The zero-scale check reports the vector field once, not per component.
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].path.as_deref(), Some("entities.hero.transform.scale"));
    assert!(details[0].message.contains("non-zero"));
    assert_eq!(store.scene(), &before);
}

#[test]
fn set_transform_scale_negative_allowed_and_zero_rejected() {
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","scale":[-1.0, 2.0, -3.0]}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(
        store.scene().entities["hero"].transform.scale,
        [-1.0, 2.0, -3.0]
    );
    assert!(store.scene().validate().is_empty());
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);

    // Zero scale is rejected with a single VALUE error; the store keeps the
    // negative scale from the previous successful batch.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","scale":[0.0, 1.0, 1.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::VALUE);
    assert_eq!(
        details[0].path.as_deref(),
        Some("entities.hero.transform.scale")
    );
    assert!(details[0].message.contains("non-zero"));
    assert_eq!(
        store.scene().entities["hero"].transform.scale,
        [-1.0, 2.0, -3.0]
    );
    assert_eq!(store.revision(), 4);

    // -0.0 is also rejected as zero.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","scale":[-0.0, 1.0, 1.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(
        details_errors(&err)[0].path.as_deref(),
        Some("entities.hero.transform.scale")
    );

    // Translation and rotation accept negative finite values.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","translation":[-5.0, -2.5, -0.5],"rotation_euler_deg":[-90.0, -180.0, -270.0]}
        ]})))
        .unwrap();
    let transform = &store.scene().entities["hero"].transform;
    assert_eq!(transform.translation, [-5.0, -2.5, -0.5]);
    assert_eq!(transform.rotation_euler_deg, [-90.0, -180.0, -270.0]);
}

// ---------------------------------------------------------------------------
// set_transform / set_light / set_material / rename / delete
// ---------------------------------------------------------------------------

#[test]
fn command_missing_targets_and_no_change_errors() {
    let mut store = scene_store();

    // set_transform on a missing entity: C_MISSING; on an existing entity with no
    // fields: C_NO_CHANGES (checked before the entity lookup).
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"ghost","translation":[0.0,0.0,0.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("entities.ghost"));
    assert_eq!(err.op_index, Some(0));

    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_transform","id":"ghost"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("entities.ghost.transform"));
    assert_eq!(err.op_index, Some(0));
    assert!(err.message.contains("at least one of translation, rotation_euler_deg, scale"));
    assert_eq!(err.details, None);

    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_transform","id":"hero"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("entities.hero.transform"));

    // set_light errors.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_light","id":"hero","intensity":1.0}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_COMPONENT);
    assert_eq!(err.path.as_deref(), Some("entities.hero.light"));
    assert_eq!(err.op_index, Some(0));
    assert!(err.hint.as_deref().unwrap().contains("spawn a light entity"));

    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_light","id":"ghost","intensity":1.0}]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("entities.ghost"));

    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_light","id":"sun"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("entities.sun.light"));
    assert!(err.message.contains("requires color and/or intensity"));

    // set_material errors.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_material","material":"gold","metallic":1.0}]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("materials.gold"));
    assert_eq!(err.op_index, Some(0));

    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_material","material":"steel"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("materials.steel"));
    assert!(err.message.contains("requires at least one of base_color"));

    // rename / delete on missing entities.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"ghost","name":"x"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("entities.ghost"));
    assert_eq!(err.op_index, Some(0));

    let err = store
        .apply(&batch(json!({"ops": [{"op":"delete","id":"ghost"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("entities.ghost"));
    assert_eq!(err.op_index, Some(0));

    assert_eq!(store.scene(), &original());
    assert!(!store.can_undo());
}

#[test]
fn set_light_updates_existing_variant_and_preserves_range() {
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_light","id":"sun","color":[2.0, 0.5, 0.25],"intensity":0.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    let sun = store.scene().entities["sun"].light.as_ref().unwrap();
    assert_eq!(sun.color(), [2.0, 0.5, 0.25]);
    assert_eq!(sun.intensity(), 0.0);
    assert_eq!(outcome.changed.changed_entities, vec!["sun".to_string()]);

    // Negative intensity: validation error attributed to the op, rollback.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_light","id":"sun","intensity":-0.1}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.sun.light.intensity"));
    assert_eq!(err.hint, None);
    assert_eq!(store.scene().entities["sun"].light.as_ref().unwrap().intensity(), 0.0);

    // set_light does not expose range; spawning a point light with range and
    // then updating intensity leaves the range untouched.
    store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"lamp2","entity":{
                "light":{"type":"point","color":[1.0,1.0,1.0],"intensity":2.0,"range":7.0}
            }}
        ]})))
        .unwrap();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set_light","id":"lamp2","intensity":3.0}]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    match store.scene().entities["lamp2"].light.as_ref() {
        Some(Light::Point { intensity, range, .. }) => {
            assert_eq!(*intensity, 3.0);
            assert_eq!(*range, Some(7.0));
        }
        other => panic!("expected a point light, got {other:?}"),
    }

    // A light color with a negative component is rejected (VALUE, not LIGHT).
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_light","id":"lamp2","color":[-1.0, 0.0, 0.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("entities.lamp2.light.color[0]"));
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::VALUE);
}

#[test]
fn set_material_boundaries_and_atomicity() {
    let mut store = scene_store();

    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","base_color":[1.0,1.0,1.0,0.5],"metallic":0.0,"roughness":1.0,"emissive":[0.0,0.0,0.0]}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(
        store.scene().materials["steel"],
        Material {
            base_color: [1.0, 1.0, 1.0, 0.5],
            metallic: 0.0,
            roughness: 1.0,
            emissive: [0.0, 0.0, 0.0],
            ..Material::default()
        }
    );
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert!(outcome.changed.changed_entities.is_empty());
    let after_success = store.scene().clone();

    // Out-of-range values parse and then fail scene validation (attributed to the op).
    // Each probe is atomic, so the material stays at the successful state above.
    let bad: &[(&str, Value, &str, &str)] = &[
        (
            "materials.steel.metallic",
            json!(1.5),
            "materials.steel.metallic",
            error_code::MATERIAL,
        ),
        (
            "materials.steel.roughness",
            json!(0.0),
            "materials.steel.roughness",
            error_code::MATERIAL,
        ),
        (
            "materials.steel.base_color",
            json!([-0.1, 0.0, 0.0, 1.0]),
            "materials.steel.base_color[0]",
            error_code::MATERIAL,
        ),
        (
            "materials.steel.emissive",
            json!([-1.0, 0.0, 0.0]),
            "materials.steel.emissive[0]",
            error_code::VALUE,
        ),
    ];
    for (path, value, expected_path, expected_code) in bad {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details[0].code, *expected_code, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "path {path}");
        assert_eq!(store.scene(), &after_success, "path {path} must not mutate");
    }
    // set_material itself also rejects out-of-range values atomically.
    for (field, value, expected_path, expected_code) in [
        ("metallic", json!(1.5), "materials.steel.metallic", error_code::MATERIAL),
        ("roughness", json!(0.0), "materials.steel.roughness", error_code::MATERIAL),
        ("base_color", json!([-0.1, 0.0, 0.0, 1.0]), "materials.steel.base_color[0]", error_code::MATERIAL),
        ("emissive", json!([-1.0, 0.0, 0.0]), "materials.steel.emissive[0]", error_code::VALUE),
    ] {
        let mut op = serde_json::Map::new();
        op.insert("op".into(), json!("set_material"));
        op.insert("material".into(), json!("steel"));
        op.insert(field.into(), value);
        let err = store
            .apply(&batch(json!({"ops": [Value::Object(op)]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "field {field}");
        assert_eq!(err.op_index, Some(0), "field {field}");
        let details = details_errors(&err);
        assert_eq!(details[0].code, *expected_code, "field {field}");
        assert_eq!(details[0].path.as_deref(), Some(expected_path), "field {field}");
        assert_eq!(store.scene(), &after_success, "field {field} must not mutate");
    }

    // Empty set_material: C_NO_CHANGES.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_material","material":"steel"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("materials.steel"));
    assert_eq!(err.op_index, Some(0));

    // `set` on a material field is atomic with other ops in the same batch: a
    // valid set followed by an invalid material value rolls both back.
    let before = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.transform.translation.0","value":10.0},
            {"op":"set_material","material":"steel","metallic":2.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.metallic"));
    assert_eq!(err.op_index, Some(1));
    assert_eq!(store.scene(), &before);

    // Typed NaN metallic is rejected as MATERIAL.
    let err = store
        .apply(&typed(vec![Command::SetMaterial {
            material: "steel".into(),
            base_color: None,
            metallic: Some(f32::NAN),
            roughness: None,
            emissive: None,
            pattern: None,
            unlit: None,
        }]))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::MATERIAL);
    assert_eq!(details[0].path.as_deref(), Some("materials.steel.metallic"));
}

#[test]
fn rename_and_delete_edge_cases() {
    let mut store = scene_store();

    // rename to blank is caught by scene validation: C_VALIDATION attributed
    // to the rename op, path entities.<id>.name, empty hint.
    for name in ["", "   ", "\t"] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":name}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "name {name:?}");
        assert_eq!(err.op_index, Some(0), "name {name:?}");
        assert_eq!(err.path.as_deref(), Some("entities.hero.name"));
        assert_eq!(err.hint, None);
        assert!(err.message.contains("entity name must not be empty"));
    }
    assert_eq!(store.scene(), &original());

    // Names are stored verbatim; whitespace is preserved and not an error as
    // long as something non-blank is present.
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"  Hero Cube  "}]})))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].name.as_deref(),
        Some("  Hero Cube  ")
    );

    // A failed rename later in a batch rolls back an earlier rename.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"rename","id":"hero","name":"New"},
            {"op":"rename","id":"hero","name":""}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(store.scene(), &original());

    // Deleting the camera that settings.active_camera points at fails validation.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings","value":{
                "width":640,"height":360,"clear_color":[0.0,0.0,0.0],"active_camera":"camera"
            }},
            {"op":"delete","id":"camera"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("settings.active_camera"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::CAMERA);
    assert_eq!(details[0].path.as_deref(), Some("settings.active_camera"));
    assert!(details[0].message.contains("unknown entity 'camera'"));
    assert_eq!(store.scene(), &original());

    // Two-step version: selecting the camera is fine; deleting it afterwards is
    // rejected atomically (the entity stays).
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings","value":{"active_camera":"camera"}}
        ]})))
        .unwrap();
    assert_eq!(store.scene().settings.active_camera.as_deref(), Some("camera"));
    let err = store
        .apply(&batch(json!({"ops": [{"op":"delete","id":"camera"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert!(store.scene().entities.contains_key("camera"));
    assert_eq!(store.scene().settings.active_camera.as_deref(), Some("camera"));

    // Deleting the selected camera and also clearing active_camera in one batch
    // succeeds, because validation sees the final state.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings.active_camera","value":null},
            {"op":"delete","id":"camera"}
        ]})))
        .unwrap();
    assert!(outcome.changed.removed_entities.contains(&"camera".to_string()));
    assert!(outcome.changed.settings_changed);
    assert!(!store.scene().entities.contains_key("camera"));
    assert_eq!(store.scene().settings.active_camera, None);
}

// ---------------------------------------------------------------------------
// Whole-object / whole-map replacement through `set`
// ---------------------------------------------------------------------------

#[test]
fn set_whole_collections_and_object_replacements() {
    // Replacing the whole entities map is a bulk delete (valid when no explicit
    // active_camera is set).
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities","value":{}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(store.scene().entities.is_empty());
    assert_eq!(
        outcome.changed.removed_entities,
        vec!["camera".to_string(), "hero".to_string(), "sun".to_string()]
    );
    assert!(outcome.changed.changed_entities.is_empty());
    assert_eq!(store.scene().materials.len(), 1);
    assert_eq!(store.scene().settings.width, 640);
    store.undo().unwrap();
    assert_eq!(store.scene(), &original());

    // Replacing materials while entities still reference them fails validation
    // with MATERIAL_REF (entities are validated before materials).
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"materials","value":{}}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.hero.mesh.material"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert_eq!(store.scene(), &original());

    // Replacing one entity wholesale clears its components and fills defaults.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.hero","value":{}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().entities["hero"], Entity::default());
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    // Replacing one material wholesale fills Material defaults.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"materials.steel","value":{}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(store.scene().materials["steel"], Material::default());
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);

    // Creating new map entries through `set` is not supported.
    for (path, value) in [
        ("entities.newthing", json!({})),
        ("materials.gold", json!({})),
        ("materials.steel.clearcoat", json!(0.5)),
    ] {
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value}]})))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
    }
    // ...and the hints point at the right workaround.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"entities.newthing","value":{}}]})))
        .unwrap_err();
    assert!(err.hint.as_deref().unwrap().contains("spawn"));
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"materials.gold","value":{}}]})))
        .unwrap_err();
    assert!(err.hint.as_deref().unwrap().contains("materials"));

    // Replacing settings resets omitted fields to their defaults.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"settings","value":{"width":100}}]})))
        .unwrap();
    assert_eq!(store.scene().settings.width, 100);
    assert_eq!(store.scene().settings.height, 720);
    assert_eq!(store.scene().settings.clear_color, [0.02, 0.02, 0.03]);
    assert_eq!(store.scene().settings.active_camera, None);
    assert!(outcome.changed.settings_changed);
    assert_eq!(outcome.changed.changed_entities, Vec::<String>::new());

    // Replacing settings with an active_camera that has no camera fails validation.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"settings","value":{"active_camera":"hero"}}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("settings.active_camera"));
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::CAMERA);
    assert!(details[0].message.contains("has no camera component"));
    assert_eq!(store.scene().settings.width, 100);

    // Setting active_camera to a real camera works; an unknown one fails.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"settings","value":{"active_camera":"ghost"}}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("settings.active_camera"));
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"settings","value":{"active_camera":"camera"}}]})))
        .unwrap();
    assert_eq!(
        store.scene().active_camera().map(|(id, _)| id),
        Some("camera")
    );
}

// ---------------------------------------------------------------------------
// Undo / redo / restore / undo_limit
// ---------------------------------------------------------------------------

#[test]
fn undo_limit_one_and_zero_are_clamped_to_one() {
    // set_undo_limit(0) is clamped to 1; only the most recent snapshot survives.
    let mut store = scene_store();
    store.set_undo_limit(0);
    for i in 1..=3 {
        store
            .apply(&batch(json!({"ops": [
                {"op":"set_transform","id":"hero","translation":[i as f32,0.0,0.0]}
            ]})))
            .unwrap();
    }
    assert_eq!(store.revision(), 6);
    assert_eq!(store.undo_depth(), 1);
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 3.0);

    let diff = store.undo().unwrap();
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 2.0);
    assert_eq!(store.revision(), 5);
    assert_eq!(diff.revision_before, 6);
    assert_eq!(diff.revision_after, 5);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);
    assert!(!store.can_undo());
    assert!(store.can_redo());

    store.redo().unwrap();
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 3.0);
    assert_eq!(store.revision(), 6);
    assert_eq!(store.undo_depth(), 1);

    // Shrinking the limit drops oldest history immediately.
    let mut store = scene_store();
    for i in 1..=3 {
        store
            .apply(&batch(json!({"ops": [
                {"op":"set_transform","id":"hero","translation":[i as f32,0.0,0.0]}
            ]})))
            .unwrap();
    }
    assert_eq!(store.undo_depth(), 3);
    store.set_undo_limit(1);
    assert_eq!(store.undo_depth(), 1);
    store.undo().unwrap();
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 2.0);
    assert_eq!(store.revision(), 5);
    assert!(!store.can_undo());
    let err = store.undo().unwrap_err();
    assert_eq!(err.code, code::NO_UNDO);
    assert_eq!(store.revision(), 5);

    // restore() also respects the undo limit and advances the revision
    // (current + 1) instead of reusing the snapshot's revision.
    let mut store = scene_store();
    store.set_undo_limit(1);
    store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","translation":[9.0,0.0,0.0]}
        ]})))
        .unwrap();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    store.restore(original()).unwrap();
    assert_eq!(store.revision(), 5);
    assert_eq!(store.scene().revision, 5);
    assert_eq!(store.generation(), 2);
    assert_eq!(store.undo_depth(), 1);
    assert!(!store.can_redo());
    store.undo().unwrap();
    // Undo of the restore returns to the replaced state (revision 4, translation 9).
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.scene().entities["hero"].transform.translation[0], 9.0);
    assert!(!store.can_undo());
    assert!(store.can_redo());
}

#[test]
fn restore_undo_redo_combinations() {
    let mut store = scene_store(); // S0, revision 3, generation 0

    // S1: spawn floor (rev 4). S2: move hero (rev 5).
    store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"floor","entity":{"name":"Floor"}}
        ]})))
        .unwrap(); // rev 4, gen 1
    store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","translation":[0.0,2.0,0.0]}
        ]})))
        .unwrap(); // rev 5, gen 2
    store.undo().unwrap(); // back to S1 (rev 4, gen 3), S2 in redo
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 1);
    assert!(store.can_redo());

    let checkpoint = store.scene().clone();
    assert_eq!(checkpoint.revision, 4);
    assert!(checkpoint.entities.contains_key("floor"));
    assert_eq!(checkpoint.entities["hero"].transform.translation, [0.0, 0.5, 0.0]);

    // restore() adopts the snapshot's content but advances the revision
    // (current + 1 = 5), clears the redo branch, records the replaced state on
    // the undo stack and advances the generation.
    store.restore(checkpoint.clone()).unwrap();
    let mut restored_checkpoint = checkpoint.clone();
    restored_checkpoint.revision = 5;
    assert_eq!(store.scene(), &restored_checkpoint);
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 4);
    assert!(!store.can_redo());
    assert_eq!(store.undo_depth(), 2); // S0 and the replaced S1

    // Undo of a restore with an identical snapshot: no content diff, revision
    // steps back from the restored revision 5 to the replaced state's rev 4.
    let diff = store.undo().unwrap();
    assert_eq!(store.scene(), &checkpoint); // exact S1 state, revision 4
    assert_eq!(diff.revision_before, 5);
    assert_eq!(diff.revision_after, 4);
    assert_all_diff_lists_empty(&diff);
    assert_eq!(store.generation(), 5);
    assert!(store.can_redo());
    store.redo().unwrap();
    assert_eq!(store.scene(), &restored_checkpoint);
    assert_eq!(store.generation(), 6);
    assert_eq!(store.undo_depth(), 2);
    assert!(!store.can_redo());

    // Make a real change after the checkpoint, then restore it and undo/redo.
    store
        .apply(&batch(json!({"ops": [{"op":"delete","id":"hero"}]})))
        .unwrap(); // rev 6, gen 7 from the restored rev-5 state
    assert!(!store.scene().entities.contains_key("hero"));
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 7);

    store.restore(checkpoint.clone()).unwrap();
    assert_eq!(store.revision(), 7);
    assert_eq!(store.generation(), 8);
    assert!(store.scene().entities.contains_key("hero"));
    assert!(!store.can_redo());

    // Undo of the restore: current (restored rev 7) → previous (deleted-hero
    // state rev 6).
    // The diff is current.diff(previous): relative to the current state the hero
    // is gone in the previous state, so it is reported as removed.
    let undo_diff = store.undo().unwrap();
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 9);
    assert_eq!(undo_diff.revision_before, 7);
    assert_eq!(undo_diff.revision_after, 6);
    assert_eq!(undo_diff.removed_entities, vec!["hero".to_string()]);
    assert!(undo_diff.added_entities.is_empty());
    assert!(!store.scene().entities.contains_key("hero"));

    // Redo of the restore: current (rev 6) → re-applied (restored rev 7); hero
    // comes back, so the diff reports it as added.
    let redo_diff = store.redo().unwrap();
    assert_eq!(store.revision(), 7);
    assert_eq!(store.generation(), 10);
    assert_eq!(redo_diff.revision_before, 6);
    assert_eq!(redo_diff.revision_after, 7);
    assert_eq!(redo_diff.added_entities, vec!["hero".to_string()]);
    assert!(redo_diff.removed_entities.is_empty());
    assert!(store.scene().entities.contains_key("hero"));

    // Restoring an identical snapshot creates an undo entry and advances the
    // revision (4) even though the content did not change; undoing/redoing it
    // leaves content intact and moves between historical revisions 4 and 3.
    let mut store = scene_store();
    store.restore(original()).unwrap();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.scene().entities, original().entities);
    assert_eq!(store.scene().materials, original().materials);
    assert_eq!(store.scene().settings, original().settings);
    assert_eq!(store.undo_depth(), 1);
    assert!(!store.can_redo());
    let diff = store.undo().unwrap();
    assert_eq!(diff.revision_before, 4);
    assert_eq!(diff.revision_after, 3);
    assert_all_diff_lists_empty(&diff);
    assert_eq!(store.scene(), &original());
    assert_eq!(store.generation(), 2);
    assert!(store.can_redo());
    store.redo().unwrap();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.scene().entities, original().entities);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 1);
}

#[test]
fn failed_restore_is_atomic_and_preserves_redo() {
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"A"}]})))
        .unwrap(); // rev 4, gen 1
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"B"}]})))
        .unwrap(); // rev 5, gen 2
    store.undo().unwrap(); // back to rev 4 ("A"), redo holds "B"; gen 3
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
    assert!(store.can_undo());
    assert!(store.can_redo());

    let mut invalid = original();
    invalid
        .entities
        .get_mut("camera")
        .unwrap()
        .camera
        .as_mut()
        .unwrap()
        .fov_deg = 0.0;
    let err = store.restore(invalid).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.camera.camera.fov_deg"));
    assert_eq!(err.hint, None);
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::CAMERA);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3, "failed restore must not advance the generation");
    assert!(store.can_undo());
    assert!(store.can_redo(), "failed restore must not clear the redo branch");

    // Redo still works after the failed restore.
    store.redo().unwrap();
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("B"));
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 4);

    // Restoring an invalid scene with the wrong version is also C_VALIDATION.
    let mut wrong_version = original();
    wrong_version.version = 42;
    let err = store.restore(wrong_version).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("version"));
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::SCHEMA_VERSION);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("B"));
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 4);
}

#[test]
fn restore_advances_revision_and_generation_guards_history_navigation() {
    // restore() adopts the snapshot's content but not its revision: the
    // restored scene gets current.revision + 1, so revision never moves
    // backwards and a snapshot's old revision number is never reused.
    let mut store = scene_store(); // rev 3, gen 0
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"A"}]})))
        .unwrap(); // rev 4, gen 1
    let snapshot_rev4 = store.scene().clone();
    assert_eq!(snapshot_rev4.revision, 4);
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"B"}]})))
        .unwrap(); // rev 5, gen 2
    assert_eq!(store.revision(), 5);

    store.restore(snapshot_rev4).unwrap();
    assert_eq!(store.revision(), 6, "restore advances the revision instead of moving it backwards");
    assert_eq!(store.scene().revision, 6);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 3); // S0, S1 (snapshot rev 4) and S2 (rev 5)
    assert!(!store.can_redo());

    // Both the snapshot's old revision (4) and the pre-restore revision (5) are
    // stale now: the store is at 6.
    for stale in [4_u64, 5] {
        let err = store
            .apply(&batch(json!({
                "expected_revision": stale,
                "ops": [{"op":"rename","id":"hero","name":"Stale"}]
            })))
            .unwrap_err();
        assert_eq!(err.code, code::REVISION, "stale revision {stale}");
        assert_eq!(err.path.as_deref(), Some("expected_revision"));
        assert_eq!(err.op_index, None);
        assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
        assert_eq!(store.revision(), 6);
        assert_eq!(store.generation(), 3);
    }

    // A batch planned against the new revision commits and advances 6 → 7.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 6,
            "ops": [{"op":"rename","id":"hero","name":"C"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_eq!(outcome.generation, 4);
    assert_eq!(outcome.changed.revision_before, 6);
    assert_eq!(outcome.changed.revision_after, 7);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("C"));

    // Undo is explicit history navigation: it returns to the post-restore
    // state (revision 6, content "A"). The revision number 6 becomes current
    // again, but the generation advanced from 3 to 5, so it was never reused.
    let undo_diff = store.undo().unwrap();
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 5);
    assert_eq!(undo_diff.revision_before, 7);
    assert_eq!(undo_diff.revision_after, 6);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));

    // A stale client that read the store right after restore (revision 6,
    // generation 3) can still match the numeric revision after the undo, but
    // its generation is rejected by the strict CAS guard.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 6,
            "expected_generation": 3,
            "ops": [{"op":"rename","id":"hero","name":"Stale"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::GENERATION);
    assert_eq!(err.path.as_deref(), Some("expected_generation"));
    assert_eq!(err.op_index, None);
    assert!(err.hint.as_deref().unwrap().contains("generation"));
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 5);

    // With the current revision and generation the commit succeeds (6 → 7).
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 6,
            "expected_generation": 5,
            "ops": [{"op":"rename","id":"hero","name":"D"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_eq!(outcome.generation, 6);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("D"));

    // A revision number from an abandoned branch is rejected.
    let err = store
        .apply(&batch(json!({"expected_revision": 5, "ops": []})))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(store.revision(), 7);

    // Documented caveat: `expected_revision` alone is only as strong as the
    // numeric revision. Undo makes 4 current again, so a stale client holding
    // only `expected_revision: 4` (from before the restore) is accepted;
    // strict clients should send `expected_generation` (or re-read state after
    // history navigation).
    let mut store = scene_store(); // rev 3, gen 0
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"A"}]})))
        .unwrap(); // rev 4, gen 1
    store.restore(original()).unwrap(); // content "Hero Cube", rev 5, gen 2
    store.undo().unwrap(); // back to rev 4 ("A"), gen 3
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    // Revision-only CAS: stale expected_revision 4 is numerically current again.
    let outcome = store
        .apply(&batch(json!({"expected_revision": 4, "ops": [{"op":"rename","id":"hero","name":"B"}]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.generation, 4);

    let mut store = scene_store(); // rev 3, gen 0
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"A"}]})))
        .unwrap(); // rev 4, gen 1
    store.restore(original()).unwrap(); // rev 5, gen 2
    store.undo().unwrap(); // rev 4, gen 3
    // Generation-aware CAS: the stale generation 1 is rejected.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 4,
            "expected_generation": 1,
            "ops": [{"op":"rename","id":"hero","name":"B"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::GENERATION);
    assert_eq!(err.path.as_deref(), Some("expected_generation"));
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("A"));
}

#[test]
fn undo_redo_without_history_and_diff_directions() {
    let mut store = scene_store();
    let err = store.undo().unwrap_err();
    assert_eq!(err.code, code::NO_UNDO);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path, None);
    assert_eq!(err.details, None);
    assert!(err.message.contains("nothing to undo"));
    let err = store.redo().unwrap_err();
    assert_eq!(err.code, code::NO_REDO);
    assert_eq!(err.path, None);
    assert!(err.message.contains("nothing to redo"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // undo diff is current → previous; redo diff is previous → restored.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set_transform","id":"hero","translation":[1.0,0.0,0.0]}
        ]})))
        .unwrap();
    assert_eq!(store.generation(), 1);
    let undo_diff = store.undo().unwrap();
    assert_eq!(undo_diff.revision_before, 4);
    assert_eq!(undo_diff.revision_after, 3);
    assert_eq!(undo_diff.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 2);
    assert_eq!(store.scene(), &original());
    assert_eq!(store.undo_depth(), 0);

    let redo_diff = store.redo().unwrap();
    assert_eq!(redo_diff.revision_before, 3);
    assert_eq!(redo_diff.revision_after, 4);
    assert_eq!(redo_diff.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 1);
    assert_eq!(
        store.scene().entities["hero"].transform.translation,
        [1.0, 0.0, 0.0]
    );
}

// ---------------------------------------------------------------------------
// Revision CAS, dry_run, and u64::MAX
// ---------------------------------------------------------------------------

#[test]
fn expected_revision_compare_and_swap() {
    let mut store = scene_store();

    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "ops": [{"op":"rename","id":"hero","name":"R"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);

    // A stale expected revision is rejected with a descriptive message.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "ops": [{"op":"rename","id":"hero","name":"R2"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(err.path.as_deref(), Some("expected_revision"));
    assert_eq!(err.op_index, None);
    assert_eq!(
        err.message,
        "expected revision 3, but the scene is at revision 4"
    );
    assert!(err.hint.as_deref().unwrap().contains("retry with the current revision"));
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("R"));
    assert_eq!(store.revision(), 4);
    assert_eq!(store.undo_depth(), 1);

    // Omitting expected_revision bypasses the CAS guard entirely.
    store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"R3"}]})))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("R3"));
    assert_eq!(store.revision(), 5);
}

#[test]
fn dry_run_and_revision_mismatch() {
    let mut store = scene_store();

    // dry_run + mismatched expected_revision: the CAS check runs first.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 999,
            "dry_run": true,
            "ops": [{"op":"rename","id":"hero","name":"Preview"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(err.path.as_deref(), Some("expected_revision"));
    assert_eq!(err.op_index, None);
    assert_eq!(store.scene(), &original());
    assert!(!store.can_undo());
    assert_eq!(store.generation(), 0);

    // Mismatch also wins over an invalid op in the same batch.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 0,
            "ops": [{"op":"delete","id":"ghost"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(err.op_index, None);

    // Dry run with valid ops: preview + diff, no mutation, no undo entry.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "dry_run": true,
            "ops": [
                {"op":"spawn","id":"temp","entity":{}},
                {"op":"set_transform","id":"hero","translation":[0.0,9.0,0.0]}
            ]
        })))
        .unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1, "dry run reports the would-be generation");
    assert_eq!(outcome.applied_ops, 2);
    let preview = outcome.preview.clone().expect("dry run preview");
    assert_eq!(preview.revision, 4);
    assert!(preview.entities.contains_key("temp"));
    assert_eq!(preview.entities["hero"].transform.translation, [0.0, 9.0, 0.0]);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    assert_eq!(outcome.changed.added_entities, vec!["temp".to_string()]);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene(), &original());
    assert!(store.scene().entities.get("temp").is_none());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0, "dry run does not advance the store generation");
    assert!(!store.can_undo());
    assert!(!store.can_redo());

    // Dry run with an op error: op_index set, store unchanged.
    let err = store
        .apply(&batch(json!({
            "dry_run": true,
            "ops": [
                {"op":"spawn","id":"temp","entity":{}},
                {"op":"set_transform","id":"ghost","translation":[0.0,0.0,0.0]}
            ]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(store.scene(), &original());

    // Dry run with a validation error: attributed to the op, store unchanged.
    let err = store
        .apply(&batch(json!({
            "dry_run": true,
            "ops": [{"op":"spawn","id":"temp","entity":{"camera":{"fov_deg":0.0}}}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.generation(), 0);

    // After dry runs the real batch still applies at the original revision.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "ops": [{"op":"rename","id":"hero","name":"Real"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert!(!outcome.dry_run);
    assert!(outcome.preview.is_none());
    assert_eq!(store.generation(), 1);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Real"));
}

#[test]
fn revision_u64_max_checked_add_reports_overflow() {
    let mut scene = original();
    scene.revision = u64::MAX;
    let mut store = SceneStore::new(scene);
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.generation(), 0);
    let before = store.scene().clone();

    // Revision u64::MAX cannot advance: apply fails with C_REVISION_OVERFLOW
    // instead of saturating and leaving CAS permanently permissive.
    let err = store
        .apply(&batch(json!({
            "expected_revision": u64::MAX,
            "ops": [{"op":"rename","id":"hero","name":"Max"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(err.path.as_deref(), Some("revision"));
    assert_eq!(err.op_index, None);
    assert_eq!(err.details, None);
    assert!(err.hint.as_deref().unwrap().contains("u64::MAX"));
    assert!(err.message.contains("maximum u64"));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // Without expected_revision the overflow is still reported.
    let err = store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"Max"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.generation(), 0);

    // A dry run would overflow too, so it reports the same error and mutates nothing.
    let err = store
        .apply(&batch(json!({
            "expected_revision": u64::MAX,
            "dry_run": true,
            "ops": [{"op":"rename","id":"hero","name":"Max2"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(store.scene(), &before);

    // An empty batch cannot commit at u64::MAX either.
    let err = store.apply(&CommandBatch::default()).unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(store.scene(), &before);
    assert!(!store.can_undo());

    // CAS still runs before the overflow check: a stale revision is C_REVISION.
    let err = store
        .apply(&batch(json!({
            "expected_revision": u64::MAX - 1,
            "ops": []
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(err.path.as_deref(), Some("expected_revision"));
    assert_eq!(store.scene(), &before);

    // restore() also cannot advance the revision past u64::MAX (and leaves the
    // store untouched, including the redo branch).
    let err = store.restore(original()).unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(err.path.as_deref(), Some("revision"));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.generation(), 0);

    // u64::MAX round-trips through command batch JSON; MAX + 1 is a parse error.
    let parsed = CommandBatch::parse(
        r#"{"expected_revision":18446744073709551615,"ops":[]}"#,
    )
    .unwrap();
    assert_eq!(parsed.expected_revision, Some(u64::MAX));
    let err = CommandBatch::parse(
        r#"{"expected_revision":18446744073709551616,"ops":[]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, code::PARSE);

    // A store at MAX - 1 can commit exactly once, reaching u64::MAX...
    let mut scene = original();
    scene.revision = u64::MAX - 1;
    let mut store = SceneStore::new(scene);
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": u64::MAX - 1,
            "ops": [{"op":"rename","id":"hero","name":"Last"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, u64::MAX);
    assert_eq!(outcome.generation, 1);
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Last"));

    // ...and the next apply is rejected.
    let err = store
        .apply(&batch(json!({
            "expected_revision": u64::MAX,
            "ops": [{"op":"rename","id":"hero","name":"No"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Last"));
    assert_eq!(store.revision(), u64::MAX);

    // Undo/redo at u64::MAX still work because they restore recorded snapshots
    // (revision moves back to MAX - 1 and forward again to MAX); the generation
    // keeps advancing.
    let diff = store.undo().unwrap();
    assert_eq!(store.revision(), u64::MAX - 1);
    assert_eq!(store.generation(), 2);
    assert_eq!(diff.revision_before, u64::MAX);
    assert_eq!(diff.revision_after, u64::MAX - 1);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Hero Cube"));
    let redo_diff = store.redo().unwrap();
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.generation(), 3);
    assert_eq!(redo_diff.revision_before, u64::MAX - 1);
    assert_eq!(redo_diff.revision_after, u64::MAX);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Last"));

    // A restore from MAX - 1 also reaches u64::MAX exactly once.
    let mut scene = original();
    scene.revision = u64::MAX - 1;
    let mut store = SceneStore::new(scene);
    store.restore(original()).unwrap();
    assert_eq!(store.revision(), u64::MAX);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("Hero Cube"));
    let err = store.restore(original()).unwrap_err();
    assert_eq!(err.code, code::REVISION_OVERFLOW);
    assert_eq!(store.revision(), u64::MAX);
}

// ---------------------------------------------------------------------------
// Parsing and serialization
// ---------------------------------------------------------------------------

#[test]
fn parse_errors_for_unknown_ops_fields_and_bad_shapes() {
    let bad_inputs = [
        // Unknown / misspelled op tags.
        r#"{"ops":[{"op":"teleport","id":"hero"}]}"#,
        r#"{"ops":[{"op":"Set","id":"hero","name":"x"}]}"#,
        // Missing required command fields.
        r#"{"ops":[{"op":"delete"}]}"#,
        r#"{"ops":[{"op":"rename","id":"hero"}]}"#,
        r#"{"ops":[{"op":"spawn","id":"x"}]}"#,
        r#"{"ops":[{"op":"spawn","entity":{}}]}"#,
        r#"{"ops":[{"op":"set","path":"entities.hero.name"}]}"#,
        r#"{"ops":[{"op":"set","path":1,"value":2}]}"#,
        // Unknown fields on commands and nested entities.
        r#"{"ops":[{"op":"delete","id":"hero","extra":1}]}"#,
        r#"{"ops":[{"op":"set_transform","id":"hero","typo":1}]}"#,
        r#"{"ops":[{"op":"set_material","material":"steel","typo":1}]}"#,
        r#"{"ops":[{"op":"set_light","id":"sun","intensity":1.0,"typo":true}]}"#,
        r#"{"ops":[{"op":"spawn","id":"x","entity":{"typo":1}}]}"#,
        // Unknown fields on the batch itself.
        r#"{"mystery":true,"ops":[]}"#,
        // Wrong shapes for ops / individual ops.
        r#"{"ops":null}"#,
        r#"{"ops":"nope"}"#,
        r#"{"ops":[null]}"#,
        r#"{"ops":[{"op":"set_transform","id":"hero","translation":[1.0,2.0]}]}"#,
        // Wrong types for batch fields.
        r#"{"expected_revision":"3","ops":[]}"#,
        r#"{"expected_revision":-1,"ops":[]}"#,
        r#"{"expected_revision":1.5,"ops":[]}"#,
        r#"{"dry_run":"yes","ops":[]}"#,
        r#"{"dry_run":1,"ops":[]}"#,
        // Missing `ops`.
        r#"{"expected_revision":3}"#,
        // Malformed JSON / trailing data.
        r#"{"ops":[]} trailing"#,
        r#"{"ops":[]"#,
        r#""#,
        r#"null"#,
    ];
    for input in bad_inputs {
        let err = CommandBatch::parse(input).unwrap_err();
        assert_eq!(err.code, code::PARSE, "input {input:?}");
        assert_eq!(err.op_index, None, "input {input:?}");
        assert_eq!(err.details, None, "input {input:?}");
        assert!(!err.message.is_empty(), "input {input:?}");
        assert!(err.message.contains("command batch JSON is invalid"), "input {input:?}: {}", err.message);
        let path = err.path.as_deref().unwrap_or_default();
        assert!(path.starts_with("line "), "input {input:?}: path {path:?}");
        assert!(
            err.hint.as_deref().is_some_and(|hint| hint.contains("expected {")),
            "input {input:?}: hint {:?}",
            err.hint
        );
    }

    // Valid minimal batches.
    let parsed = CommandBatch::parse(r#"{"ops":[]}"#).unwrap();
    assert_eq!(parsed, CommandBatch::default());
    assert_eq!(parsed.expected_revision, None);
    assert!(!parsed.dry_run);
    assert!(parsed.ops.is_empty());

    let parsed = CommandBatch::parse(r#"{"expected_revision":null,"dry_run":true,"ops":[]}"#).unwrap();
    assert_eq!(parsed.expected_revision, None);
    assert!(parsed.dry_run);

    // Default serialization keeps dry_run and omits the absent expected revision.
    assert_eq!(
        serde_json::to_string(&CommandBatch::default()).unwrap(),
        r#"{"dry_run":false,"ops":[]}"#
    );
}

#[test]
fn command_roundtrip_with_all_variants() {
    let value = json!({
        "expected_revision": 3,
        "expected_generation": 5,
        "dry_run": true,
        "ops": [
            {"op":"spawn","id":"floor","entity":{
                "name":"Floor",
                "mesh":{"primitive":"plane","material":"steel"}
            }},
            {"op":"delete","id":"sun"},
            {"op":"set","path":"entities.hero.transform.translation.1","value":2.5},
            {"op":"set_transform","id":"hero","translation":[1.0,2.0,3.0],"rotation_euler_deg":[0.0,45.0,0.0],"scale":[2.0,1.0,1.0]},
            {"op":"set_light","id":"sun","color":[1.0,0.5,0.2],"intensity":3.0},
            {"op":"set_material","material":"steel","base_color":[0.9,0.1,0.1,1.0],"metallic":0.8,"roughness":0.3,"emissive":[0.1,0.0,0.0],"pattern":{"kind":"checker","color_a":[1.0,0.0,0.0,1.0],"color_b":[0.0,0.0,1.0,1.0],"scale":8},"unlit":true},
            {"op":"rename","id":"hero","name":"Hero"}
        ]
    });
    let parsed = batch(value);
    assert_eq!(parsed.expected_revision, Some(3));
    assert_eq!(parsed.expected_generation, Some(5));
    assert!(parsed.dry_run);
    assert_eq!(parsed.ops.len(), 7);

    let text = serde_json::to_string(&parsed).unwrap();
    let reparsed = CommandBatch::parse(&text).unwrap();
    assert_eq!(reparsed, parsed);

    // Every Command round-trips on its own, too.
    for op in &parsed.ops {
        let text = serde_json::to_string(op).unwrap();
        let back: Command = serde_json::from_str(&text).unwrap();
        assert_eq!(&back, op);
    }

    // None-valued optional fields are omitted from JSON.
    let minimal = batch(json!({
        "ops": [{"op":"set_transform","id":"hero","translation":[1.0,0.0,0.0]}]
    }));
    let value: Value = serde_json::to_value(&minimal).unwrap();
    assert_eq!(
        value["ops"][0],
        json!({"op":"set_transform","id":"hero","translation":[1.0,0.0,0.0]})
    );
    assert!(value["ops"][0].get("scale").is_none());
    assert!(value["ops"][0].get("rotation_euler_deg").is_none());
    assert!(value.get("expected_revision").is_none());
    assert!(value.get("expected_generation").is_none());
    assert_eq!(value["dry_run"], false);

    // A batch with all ops present sets `dry_run` explicitly when true.
    let value: Value = serde_json::to_value(&parsed).unwrap();
    assert_eq!(value["dry_run"], true);
    assert_eq!(value["expected_revision"], 3);
    assert_eq!(value["expected_generation"], 5);
    // `set_material` round-trips its optional pattern/unlit fields.
    assert_eq!(value["ops"][5]["pattern"]["kind"], "checker");
    assert_eq!(value["ops"][5]["unlit"], true);
    // ...and omits them when not provided.
    let minimal_material = batch(json!({
        "ops": [{"op":"set_material","material":"steel","metallic":0.5}]
    }));
    let value: Value = serde_json::to_value(&minimal_material).unwrap();
    assert_eq!(
        value["ops"][0],
        json!({"op":"set_material","material":"steel","metallic":0.5})
    );
}

#[test]
fn validation_error_attribution_tracks_the_op_that_introduced_the_failure() {
    // 1) A dangling reference introduced by removing the referenced material:
    // op 0 spawns a valid entity, op 1 replaces the materials map.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"lamp","entity":{"mesh":{"primitive":"cube","material":"steel"}}},
            {"op":"set","path":"materials","value":{}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero.mesh.material"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].path.as_deref(), Some("entities.hero.mesh.material"));
    assert_eq!(details[1].path.as_deref(), Some("entities.lamp.mesh.material"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // 2) An op that rewrites an already-invalid field with another invalid
    // value is the most recent cause: op 0 sets metallic 2.0, op 1 sets 3.0.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","metallic":2.0},
            {"op":"set_material","material":"steel","metallic":3.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.metallic"));
    assert_eq!(store.scene(), &original());

    // 3) An invalid intermediate state that a later op fixes is allowed:
    // deleting the active camera and then clearing the reference validates only
    // the final state.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings.active_camera","value":"camera"}
        ]})))
        .unwrap(); // rev 4
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"delete","id":"camera"},
            {"op":"set","path":"settings.active_camera","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(!store.scene().entities.contains_key("camera"));
    assert_eq!(store.scene().settings.active_camera, None);

    // 4) The reverse order leaves the final state invalid; the op that deleted
    // the referenced camera is the most recent cause.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings.active_camera","value":"camera"}
        ]})))
        .unwrap(); // rev 4
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"settings.active_camera","value":null},
            {"op":"set","path":"settings.active_camera","value":"camera"},
            {"op":"delete","id":"camera"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(2));
    assert_eq!(err.path.as_deref(), Some("settings.active_camera"));
    // Atomic rollback: the camera and the explicit active_camera remain.
    assert!(store.scene().entities.contains_key("camera"));
    assert_eq!(store.scene().settings.active_camera.as_deref(), Some("camera"));
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);

    // 5) A pre-existing error on an unchecked store is not attributed to an
    // unrelated op (op_index stays None, so the caller is not misled).
    let mut invalid = original();
    invalid
        .entities
        .get_mut("camera")
        .unwrap()
        .camera
        .as_mut()
        .unwrap()
        .fov_deg = 0.0;
    let mut store = SceneStore::new(invalid.clone());
    let err = store
        .apply(&batch(json!({"ops": [{"op":"rename","id":"hero","name":"Ok"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.camera.camera.fov_deg"));
    assert_eq!(store.scene(), &invalid);
}

#[test]
fn expected_generation_is_a_strict_cas_guard() {
    let mut store = scene_store(); // rev 3, gen 0

    // Generation mismatch alone → C_GENERATION, checked before any op runs.
    let err = store
        .apply(&batch(json!({
            "expected_generation": 1,
            "ops": [{"op":"delete","id":"hero"}]
        })))
        .unwrap_err();
    assert_eq!(err.code, code::GENERATION);
    assert_eq!(err.path.as_deref(), Some("expected_generation"));
    assert_eq!(err.op_index, None);
    assert_eq!(err.details, None);
    assert!(err.hint.as_deref().unwrap().contains("generation"));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.generation(), 0);

    // Matching generation (0) with matching revision commits.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "expected_generation": 0,
            "ops": [{"op":"rename","id":"hero","name":"G"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(store.generation(), 1);

    // Revision mismatch is reported before generation mismatch.
    let err = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "expected_generation": 0,
            "ops": []
        })))
        .unwrap_err();
    assert_eq!(err.code, code::REVISION);
    assert_eq!(err.path.as_deref(), Some("expected_revision"));

    // Dry run checks the same guards and reports the would-be generation
    // without advancing the store.
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 4,
            "expected_generation": 1,
            "dry_run": true,
            "ops": [{"op":"rename","id":"hero","name":"Preview"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.generation, 2);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.scene().entities["hero"].name.as_deref(), Some("G"));
    let err = store
        .apply(&batch(json!({
            "expected_generation": 0,
            "dry_run": true,
            "ops": []
        })))
        .unwrap_err();
    assert_eq!(err.code, code::GENERATION);

    // Undo advances the generation; a client holding the pre-undo generation
    // is rejected even though the revision is current again.
    store.undo().unwrap(); // rev 3, gen 2
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 2);
    let err = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "expected_generation": 1,
            "ops": []
        })))
        .unwrap_err();
    assert_eq!(err.code, code::GENERATION);
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": 3,
            "expected_generation": 2,
            "ops": [{"op":"rename","id":"hero","name":"H"}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 3);
    assert_eq!(store.generation(), 3);

    // The generation is store-local and never persisted in the scene JSON; a
    // freshly loaded store starts at generation 0.
    let reloaded = SceneStore::from_json_str(SAMPLE).unwrap();
    assert_eq!(reloaded.generation(), 0);
    assert!(serde_json::to_value(reloaded.scene())
        .unwrap()
        .get("generation")
        .is_none());
}

#[test]
fn scene_store_from_json_str_maps_errors_to_validation() {
    // Malformed scene JSON is reported as C_PARSE with an E000 detail.
    let err = SceneStore::from_json_str("{not json").unwrap_err();
    assert_eq!(err.code, code::PARSE);
    assert_eq!(err.op_index, None);
    assert!(err.message.starts_with("[E000]"));
    assert!(err.message.contains("does not match schema"));
    let path = err.path.as_deref().unwrap_or_default();
    assert!(path.starts_with("line "), "path {path:?}");
    assert!(err.hint.as_deref().unwrap().contains("unknown fields"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::PARSE);

    // A structurally invalid scene: first error is surfaced in message/path/hint,
    // every error is preserved in details.
    let doc = json!({
        "materials": {"steel": {"metallic": 1.5, "roughness": 0.0}},
        "entities": {"e": {"mesh": {"primitive": "cube", "material": "ghost"}}}
    });
    let err = SceneStore::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    // Entities are validated before materials, so the dangling reference is first.
    assert_eq!(err.path.as_deref(), Some("entities.e.mesh.material"));
    assert!(err.message.starts_with("[E004]"));
    assert!(err.hint.as_deref().unwrap().contains("materials.ghost"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 3);
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert_eq!(details[1].code, error_code::MATERIAL);
    assert_eq!(details[2].code, error_code::MATERIAL);
    assert_eq!(details[1].path.as_deref(), Some("materials.steel.metallic"));
    assert_eq!(details[2].path.as_deref(), Some("materials.steel.roughness"));

    // First error without a hint → hint stays None.
    let doc = json!({"materials": {"steel": {"metallic": 1.5}}});
    let err = SceneStore::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.metallic"));
    assert_eq!(err.hint, None);
    assert!(err.message.starts_with("[E008]"));

    // A valid scene loads and keeps its revision.
    let store = SceneStore::from_json_str(SAMPLE).unwrap();
    assert_eq!(store.revision(), 3);
    assert_eq!(store.scene(), &original());
}
