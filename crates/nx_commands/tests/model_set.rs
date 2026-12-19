//! Schema-aware `set` / `spawn` coverage for `Entity.model` glTF/GLB asset
//! references (RFC-0009):
//!
//! * `set entities.<id>.model = {path, material?, cast_shadow?}` creates or
//!   replaces the whole object; `null` removes it and omits the key from
//!   serialized JSON;
//! * sub-paths `.path`, `.material` (value or `null` to clear) and
//!   `.cast_shadow`; when `model` is absent a sub-path materializes
//!   `ModelRenderer::default()` (`path: ""`, `cast_shadow: true`) first and
//!   final validation reports `E013` at `.path` until a valid path is set;
//! * `cast_shadow` defaults to true and is omitted on the wire while true;
//!   `material` is omitted when absent; old scenes round-trip unchanged;
//! * invalid paths fail `E013` (`error_code::ASSET`) at `model.path`, unknown
//!   material overrides fail `E004` at `model.material`; both roll back
//!   atomically and are attributed to the op that introduced the failure;
//! * `spawn` accepts an `entity.model` object through the Entity schema;
//! * strict JSON: arrays / wrong types / unknown fields are `C_DESERIALIZE`
//!   via `set` and `C_PARSE` via `spawn`; unknown sub-paths are
//!   `C_PATH_NOT_FOUND`.

use nx_commands::*;
use nx_scene::*;
use serde_json::{Value, json};

/// Base scene: no entity has a `model`, `hero` has a primitive mesh.
const BASE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "materials": {
    "steel": { "base_color": [0.6, 0.65, 0.7, 1.0], "metallic": 0.9, "roughness": 0.25 },
    "glass": { "base_color": [0.8, 0.9, 1.0, 0.35], "roughness": 0.1 }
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

/// Same content as [`BASE`], plus model blocks: `hero` has a model with a
/// material override and `cast_shadow: false`; `pump` has a minimal model
/// (`cast_shadow` defaulted/omitted).
const WITH_MODEL: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "materials": {
    "steel": { "base_color": [0.6, 0.65, 0.7, 1.0], "metallic": 0.9, "roughness": 0.25 },
    "glass": { "base_color": [0.8, 0.9, 1.0, 0.35], "roughness": 0.1 }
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
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "model": {
        "path": "assets/models/nx/pump_station.glb",
        "material": "steel",
        "cast_shadow": false
      },
      "transform": { "translation": [0.0, 0.5, 0.0] }
    },
    "pump": {
      "model": { "path": "assets/models/nx/twin_pump.glb", "material": "steel" }
    }
  }
}"#;

/// A model-only entity whose material is the sole user of `materials.steel`,
/// used to attribute material-reference failures without a mesh error first.
const PUMP_ONLY: &str = r#"{
  "version": 1,
  "revision": 3,
  "materials": { "steel": {}, "glass": {} },
  "entities": {
    "camera": { "camera": {} },
    "pump": {
      "model": { "path": "assets/models/nx/pump.glb", "material": "steel" }
    }
  }
}"#;

fn scene_store() -> SceneStore {
    SceneStore::from_json_str(BASE).unwrap()
}

fn model_store() -> SceneStore {
    SceneStore::from_json_str(WITH_MODEL).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn set_batch(path: &str, value: Value) -> CommandBatch {
    batch(json!({"ops": [{"op": "set", "path": path, "value": value}]}))
}

fn details_errors(error: &CommandError) -> Vec<SceneError> {
    let details = error
        .details
        .clone()
        .expect("validation error should carry scene error details");
    serde_json::from_value(details).expect("details should deserialize as SceneError list")
}

fn model(path: &str, material: Option<&str>, cast_shadow: bool) -> ModelRenderer {
    ModelRenderer {
        path: path.to_string(),
        material: material.map(str::to_string),
        cast_shadow,
    }
}

fn assert_roundtrip(scene: &Scene) {
    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(&again, scene);
}

// ---------------------------------------------------------------------------
// whole model object: create / replace / null removal
// ---------------------------------------------------------------------------

#[test]
fn whole_model_set_create_replace_remove_and_omit_absent() {
    let mut store = scene_store();
    let original = store.scene().clone();
    assert!(store.scene().entities["hero"].model.is_none());
    assert!(serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]
        .get("model")
        .is_none());

    // Create with all fields (`cast_shadow: false` is serialized).
    let outcome = store
        .apply(&set_batch(
            "entities.hero.model",
            json!({
                "path": "assets/models/nx/pump_station.glb",
                "material": "steel",
                "cast_shadow": false
            }),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 1);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(outcome.changed.added_entities.is_empty());
    assert!(outcome.changed.changed_materials.is_empty());
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model(
            "assets/models/nx/pump_station.glb",
            Some("steel"),
            false
        ))
    );
    assert!(store.scene().validate().is_empty());
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({
            "path": "assets/models/nx/pump_station.glb",
            "material": "steel",
            "cast_shadow": false
        })
    );

    // Replace with a minimal object: the material override is dropped and
    // `cast_shadow` returns to its true default (omitted from JSON).
    let outcome = store
        .apply(&set_batch(
            "entities.hero.model",
            json!({"path": "assets/models/nx/other.gltf"}),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/other.gltf", None, true))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({"path": "assets/models/nx/other.gltf"})
    );
    assert!(wire["entities"]["hero"]["model"].get("material").is_none());
    assert!(wire["entities"]["hero"]["model"]
        .get("cast_shadow")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // null removes the whole model and omits the key from serialized JSON.
    let outcome = store
        .apply(&set_batch("entities.hero.model", Value::Null))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().entities["hero"].model, None);
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire["entities"]["hero"].get("model").is_none());
    assert!(!store.scene().to_json_string_pretty().contains("\"model\""));

    // null on an absent model is an idempotent content no-op commit.
    let outcome = store
        .apply(&set_batch("entities.hero.model", Value::Null))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_eq!(outcome.generation, 4);
    assert!(outcome.changed.changed_entities.is_empty());
    assert_eq!(store.scene().entities["hero"].model, None);

    // Only the model changed: mesh/materials/other entities are untouched.
    assert_eq!(
        store.scene().entities["hero"].mesh,
        original.entities["hero"].mesh
    );
    assert_eq!(store.scene().materials, original.materials);
    assert_eq!(store.scene().entities["sun"], original.entities["sun"]);
    assert_eq!(store.scene().entities["camera"], original.entities["camera"]);
    assert_roundtrip(store.scene());
}

// ---------------------------------------------------------------------------
// sub-paths on an existing model
// ---------------------------------------------------------------------------

#[test]
fn model_subpaths_edit_path_material_and_cast_shadow() {
    // Setting a valid `.path` on a missing model materializes the default
    // model first: path assigned, material None, cast_shadow true.
    let mut store = scene_store();
    let outcome = store
        .apply(&set_batch(
            "entities.hero.model.path",
            json!("assets/models/nx/a.glb"),
        ))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/a.glb", None, true))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({"path": "assets/models/nx/a.glb"})
    );
    assert!(store.scene().validate().is_empty());

    // `.material = value` creates the optional override.
    let outcome = store
        .apply(&set_batch("entities.hero.model.material", json!("steel")))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/a.glb", Some("steel"), true))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({"path": "assets/models/nx/a.glb", "material": "steel"})
    );

    // `.cast_shadow = false` is serialized; true is omitted again.
    store
        .apply(&set_batch("entities.hero.model.cast_shadow", json!(false)))
        .unwrap();
    assert!(!store.scene().entities["hero"]
        .model
        .as_ref()
        .unwrap()
        .cast_shadow);
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(wire["entities"]["hero"]["model"]["cast_shadow"], false);
    store
        .apply(&set_batch("entities.hero.model.cast_shadow", json!(true)))
        .unwrap();
    assert!(store.scene().entities["hero"]
        .model
        .as_ref()
        .unwrap()
        .cast_shadow);
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire["entities"]["hero"]["model"]
        .get("cast_shadow")
        .is_none());

    // `.material = null` clears the override (key omitted on the wire) and is
    // idempotent once already absent.
    store
        .apply(&set_batch("entities.hero.model.material", Value::Null))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/a.glb", None, true))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire["entities"]["hero"]["model"].get("material").is_none());
    store
        .apply(&set_batch("entities.hero.model.material", Value::Null))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/a.glb", None, true))
    );

    // `.path` replaces the path (extension is case-insensitive).
    store
        .apply(&set_batch(
            "entities.hero.model.path",
            json!("assets/models/nx/b.GLTF"),
        ))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model.as_ref().unwrap().path,
        "assets/models/nx/b.GLTF"
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Existing model (WITH_MODEL): clear material, toggle cast_shadow, replace
    // path; the other fields are preserved by sub-path writes.
    let mut store = model_store();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model(
            "assets/models/nx/pump_station.glb",
            Some("steel"),
            false
        ))
    );
    store
        .apply(&set_batch("entities.hero.model.material", Value::Null))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump_station.glb", None, false))
    );
    store
        .apply(&set_batch("entities.hero.model.cast_shadow", json!(true)))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump_station.glb", None, true))
    );
    store
        .apply(&set_batch(
            "entities.hero.model.path",
            json!("assets/models/nx/pump_v2.glb"),
        ))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump_v2.glb", None, true))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({"path": "assets/models/nx/pump_v2.glb"})
    );
    // `pump`'s model is untouched by edits to `hero`.
    assert_eq!(
        store.scene().entities["pump"].model,
        Some(model("assets/models/nx/twin_pump.glb", Some("steel"), true))
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

#[test]
fn model_unknown_subpaths_are_path_not_found() {
    let mut store = model_store();
    let before = store.scene().clone();
    for path in [
        "entities.hero.model.typo",
        "entities.hero.model.materials",
        "entities.hero.model.path.0",
        "entities.hero.model.material.0",
        "entities.hero.model.material.typo",
        "entities.hero.model.cast_shadow.0",
    ] {
        let err = store.apply(&set_batch(path, json!("x"))).unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "{path}: {err:?}");
        assert_eq!(err.path.as_deref(), Some(path), "{path}");
        assert_eq!(store.scene(), &before, "{path}");
    }
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
}

// ---------------------------------------------------------------------------
// sub-paths on a missing model: default materialization + E013 rollback
// ---------------------------------------------------------------------------

#[test]
fn model_subpaths_on_missing_block_materialize_default_then_fail_e013() {
    let mut store = scene_store();
    let original = store.scene().clone();
    let cases: &[(&str, Value)] = &[
        ("entities.hero.model.cast_shadow", json!(false)),
        ("entities.hero.model.material", json!("steel")),
        ("entities.hero.model.material", Value::Null),
        ("entities.hero.model.path", json!("")),
        ("entities.hero.model.path", json!("../escape.glb")),
    ];
    for (path, value) in cases {
        let err = store
            .apply(&set_batch(path, value.clone()))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "{path} = {value}: {err:?}");
        assert_eq!(err.op_index, Some(0), "{path} = {value}");
        assert_eq!(
            err.path.as_deref(),
            Some("entities.hero.model.path"),
            "{path} = {value}"
        );
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "{path} = {value}: {details:?}");
        assert_eq!(details[0].code, error_code::ASSET);
        assert_eq!(
            details[0].path.as_deref(),
            Some("entities.hero.model.path")
        );
        let hint = details[0].hint.as_deref().unwrap_or_default();
        assert!(hint.contains("assets/models/nx/name.glb"), "{hint}");

        // Atomic rollback: no model appears and nothing was committed.
        assert_eq!(store.scene(), &original, "{path} = {value}");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
        assert!(serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]
            .get("model")
            .is_none());
    }

    // Materializing with an unknown material reports E013 (path) and E004
    // (material) together, and still rolls back.
    let err = store
        .apply(&set_batch("entities.hero.model.material", json!("missing")))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.hero.model.path"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2, "{details:?}");
    assert_eq!(
        (details[0].code.as_str(), details[0].path.as_deref()),
        (error_code::ASSET, Some("entities.hero.model.path"))
    );
    assert_eq!(
        (details[1].code.as_str(), details[1].path.as_deref()),
        (
            error_code::MATERIAL_REF,
            Some("entities.hero.model.material")
        )
    );
    assert_eq!(store.scene(), &original);

    // A single batch that writes path first then the other sub-paths ends in
    // a valid state with the defaults materialized once.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.model.path","value":"assets/models/nx/pump.glb"},
            {"op":"set","path":"entities.hero.model.material","value":"steel"},
            {"op":"set","path":"entities.hero.model.cast_shadow","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 3);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump.glb", Some("steel"), false))
    );
    assert!(store.scene().validate().is_empty());
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({
            "path": "assets/models/nx/pump.glb",
            "material": "steel",
            "cast_shadow": false
        })
    );
    assert_roundtrip(store.scene());
}

// ---------------------------------------------------------------------------
// invalid model values: rollback + E013/E004 + op attribution
// ---------------------------------------------------------------------------

#[test]
fn invalid_model_values_roll_back_with_e013_and_e004_attribution() {
    let mut store = scene_store();
    let original = store.scene().clone();

    // Invalid paths through whole-object and sub-path writes: E013 at
    // entities.hero.model.path, attributed to the single op, nothing committed.
    let bad_paths = [
        (
            "entities.hero.model",
            json!({"path": "../models/pump.glb"}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/pump.obj"}),
        ),
        (
            "entities.hero.model.path",
            json!("assets/models/../../pump.glb"),
        ),
        (
            "entities.hero.model.path",
            json!("/assets/models/pump.glb"),
        ),
    ];
    for (path, value) in &bad_paths {
        let err = store
            .apply(&set_batch(path, value.clone()))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "{path} = {value}: {err:?}");
        assert_eq!(err.op_index, Some(0), "{path} = {value}");
        assert_eq!(
            err.path.as_deref(),
            Some("entities.hero.model.path"),
            "{path} = {value}"
        );
        assert!(
            err.hint
                .as_deref()
                .unwrap_or_default()
                .contains("assets/models/nx/name.glb"),
            "{:?}",
            err.hint
        );
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "{path} = {value}: {details:?}");
        assert_eq!(details[0].code, error_code::ASSET);
        assert_eq!(
            details[0].path.as_deref(),
            Some("entities.hero.model.path")
        );
        assert_eq!(store.scene(), &original, "{path} = {value}");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
    }

    // Unknown material on a whole object: E004 at entities.hero.model.material.
    let err = store
        .apply(&set_batch(
            "entities.hero.model",
            json!({
                "path": "assets/models/nx/pump.glb",
                "material": "missing"
            }),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.hero.model.material")
    );
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert_eq!(
        details[0].path.as_deref(),
        Some("entities.hero.model.material")
    );
    assert!(
        details[0].message.contains("unknown material 'missing'"),
        "{}",
        details[0].message
    );
    assert!(details[0]
        .hint
        .as_deref()
        .unwrap_or_default()
        .contains("materials.missing"));
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // Existing model (WITH_MODEL): invalid path / unknown material replacements
    // roll back to the stored model.
    let mut store = model_store();
    let original = store.scene().clone();
    let err = store
        .apply(&set_batch(
            "entities.hero.model.path",
            json!("assets/models/nx/../../etc/passwd.glb"),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.hero.model.path"));
    assert_eq!(details_errors(&err)[0].code, error_code::ASSET);
    assert_eq!(store.scene(), &original);
    let err = store
        .apply(&set_batch("entities.hero.model.material", json!("missing")))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.hero.model.material")
    );
    assert_eq!(details_errors(&err)[0].code, error_code::MATERIAL_REF);
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // Multi-op batch: the op that writes the invalid path is blamed, and the
    // whole batch (including the earlier valid model and transform edits)
    // rolls back atomically.
    let mut store = scene_store();
    let original = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.model","value":{"path":"assets/models/nx/good.glb","material":"steel"}},
            {"op":"set","path":"entities.hero.transform.translation","value":[9.0, 9.0, 9.0]},
            {"op":"set","path":"entities.hero.model.path","value":"assets/models/nx/bad.obj"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(2));
    assert_eq!(err.path.as_deref(), Some("entities.hero.model.path"));
    assert_eq!(details_errors(&err)[0].code, error_code::ASSET);
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // Same for material: op 0 creates a valid model, op 1 breaks the ref.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.model","value":{"path":"assets/models/nx/good.glb","material":"steel"}},
            {"op":"set","path":"entities.hero.model.material","value":"missing"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.hero.model.material")
    );
    assert_eq!(details_errors(&err)[0].code, error_code::MATERIAL_REF);
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);

    // Removing a material that a model references attributes the E004 to the
    // op that replaced the materials map (the reference string itself is
    // unchanged; the map no longer contains it).
    let mut store = SceneStore::from_json_str(PUMP_ONLY).unwrap();
    let original = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.pump.transform.translation","value":[1.0, 0.0, 0.0]},
            {"op":"set","path":"materials","value":{"glass":{}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.pump.model.material")
    );
    let details = details_errors(&err);
    assert_eq!(details[0].code, error_code::MATERIAL_REF);
    assert!(
        details[0].message.contains("unknown material 'steel'"),
        "{}",
        details[0].message
    );
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);

    // Changing the model's material id while dropping the previous material in
    // the same batch: E004 is attributed to the map-replacing op.
    let mut store = SceneStore::from_json_str(PUMP_ONLY).unwrap();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.pump.model.material","value":"glass"},
            {"op":"set","path":"materials","value":{"steel":{}}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("entities.pump.model.material")
    );
    assert_eq!(details_errors(&err)[0].code, error_code::MATERIAL_REF);
    assert_eq!(store.revision(), 3);

    // A pre-existing invalid model (unchecked SceneStore::new) is not
    // attributed to a batch that never touches the model.
    let bad = r#"{
      "version": 1,
      "revision": 3,
      "materials": {},
      "entities": {
        "hero": {"model": {"path": "bad/path.glb"}}
      }
    }"#;
    let unvalidated: Scene = serde_json::from_str(bad).unwrap();
    assert!(!unvalidated.validate().is_empty());
    let mut store = SceneStore::new(unvalidated);
    let err = store
        .apply(&set_batch(
            "entities.hero.transform.translation",
            json!([1.0, 2.0, 3.0]),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.hero.model.path"));
    assert_eq!(details_errors(&err)[0].code, error_code::ASSET);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
}

// ---------------------------------------------------------------------------
// spawn with model
// ---------------------------------------------------------------------------

#[test]
fn spawn_accepts_model_and_validates_it_atomically() {
    let mut store = scene_store();
    let original = store.scene().clone();

    let outcome = store
        .apply(&batch(json!({"ops": [{
            "op": "spawn",
            "id": "pump",
            "entity": {
                "name": "Pump Station",
                "transform": {"translation": [1.0, 0.0, -2.0]},
                "model": {
                    "path": "assets/models/nx/pump_station.glb",
                    "material": "steel",
                    "cast_shadow": false
                }
            }
        }]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.changed.added_entities, vec!["pump".to_string()]);
    assert_eq!(
        store.scene().entities["pump"].model,
        Some(model(
            "assets/models/nx/pump_station.glb",
            Some("steel"),
            false
        ))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["pump"]["model"],
        json!({
            "path": "assets/models/nx/pump_station.glb",
            "material": "steel",
            "cast_shadow": false
        })
    );
    assert!(store.scene().validate().is_empty());

    // Spawn with a minimal model: cast_shadow defaults true and is omitted;
    // a mesh may coexist with the model.
    let outcome = store
        .apply(&batch(json!({"ops": [{
            "op": "spawn",
            "id": "valve",
            "entity": {
                "model": {"path": "assets/models/nx/valve.gltf"},
                "mesh": {"primitive": "cylinder", "material": "steel"}
            }
        }]})))
        .unwrap();
    assert_eq!(outcome.changed.added_entities, vec!["valve".to_string()]);
    assert_eq!(
        store.scene().entities["valve"].model,
        Some(model("assets/models/nx/valve.gltf", None, true))
    );
    assert!(store.scene().entities["valve"].mesh.is_some());
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        wire["entities"]["valve"]["model"],
        json!({"path": "assets/models/nx/valve.gltf"})
    );
    assert!(wire["entities"]["valve"]["model"]
        .get("cast_shadow")
        .is_none());
    assert_roundtrip(store.scene());

    let before = store.scene().clone();

    // Invalid path → E013 at entities.<id>.model.path, attributed to spawn.
    let err = store
        .apply(&batch(json!({"ops": [{
            "op": "spawn",
            "id": "bad",
            "entity": {"model": {"path": "../bad.glb"}}
        }]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.bad.model.path"));
    assert_eq!(details_errors(&err)[0].code, error_code::ASSET);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 2);

    // Unknown material → E004 at entities.<id>.model.material.
    let err = store
        .apply(&batch(json!({"ops": [{
            "op": "spawn",
            "id": "bad",
            "entity": {"model": {"path": "assets/models/nx/a.glb", "material": "missing"}}
        }]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.bad.model.material"));
    assert_eq!(details_errors(&err)[0].code, error_code::MATERIAL_REF);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 2);

    // Strict JSON for spawn: arrays / missing path / wrong types / unknown
    // fields are batch parse errors (the Entity schema is embedded in spawn).
    // Nothing parses, so nothing mutates.
    let bad_spawns = [
        json!({"op":"spawn","id":"bad","entity":{"model": []}}),
        json!({"op":"spawn","id":"bad","entity":{"model": ["assets/models/nx/a.glb"]}}),
        json!({"op":"spawn","id":"bad","entity":{"model": {}}}),
        json!({"op":"spawn","id":"bad","entity":{"model": {"path": 1}}}),
        json!({"op":"spawn","id":"bad","entity":{"model": {"path": "assets/models/nx/a.glb", "material": 1}}}),
        json!({"op":"spawn","id":"bad","entity":{"model": {"path": "assets/models/nx/a.glb", "cast_shadow": "yes"}}}),
        json!({"op":"spawn","id":"bad","entity":{"model": {"path": "assets/models/nx/a.glb", "extra": true}}}),
    ];
    for op in &bad_spawns {
        let text = json!({"ops": [op]}).to_string();
        let err = CommandBatch::parse(&text).unwrap_err();
        assert_eq!(err.code, code::PARSE, "{op} -> {err:?}");
        assert_eq!(store.scene(), &before, "{op}");
    }
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 2);

    // The original scene content other than the two spawned entities is
    // unchanged, and a dry-run spawn reports a preview without committing.
    assert_eq!(store.scene().materials, original.materials);
    assert_eq!(store.scene().entities["hero"], original.entities["hero"]);
    let outcome = store
        .apply(&batch(json!({"dry_run": true, "ops": [{
            "op": "spawn",
            "id": "ghost",
            "entity": {"model": {"path": "assets/models/nx/ghost.glb"}}
        }]})))
        .unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, 6);
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 2);
    let preview = outcome.preview.expect("dry run preview");
    assert_eq!(preview.revision, 6);
    assert_eq!(
        preview.entities["ghost"].model,
        Some(model("assets/models/nx/ghost.glb", None, true))
    );
    assert!(store.scene().entities.get("ghost").is_none());
}

// ---------------------------------------------------------------------------
// strict type / shape errors through `set`
// ---------------------------------------------------------------------------

#[test]
fn model_set_strict_type_and_shape_errors_are_deserialize() {
    let mut store = scene_store();
    let before = store.scene().clone();
    let bad: &[(&str, Value)] = &[
        // whole model must be an object or null
        ("entities.hero.model", json!([])),
        ("entities.hero.model", json!(["assets/models/nx/a.glb"])),
        ("entities.hero.model", json!("assets/models/nx/a.glb")),
        ("entities.hero.model", json!(5)),
        ("entities.hero.model", json!(true)),
        // required path / wrong types / unknown fields
        ("entities.hero.model", json!({})),
        ("entities.hero.model", json!({"material": "steel"})),
        ("entities.hero.model", json!({"cast_shadow": false})),
        ("entities.hero.model", json!({"path": 7})),
        ("entities.hero.model", json!({"path": null})),
        ("entities.hero.model", json!({"path": []})),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "material": 1}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "material": []}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "cast_shadow": "false"}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "cast_shadow": null}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "cast_shadow": 0}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "extra": 1}),
        ),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "material": "steel", "extra": {}}),
        ),
        // sub-path scalar types (`material` is nullable; path/cast_shadow are not)
        ("entities.hero.model.path", Value::Null),
        ("entities.hero.model.path", json!(5)),
        ("entities.hero.model.path", json!([])),
        ("entities.hero.model.material", json!(5)),
        ("entities.hero.model.material", json!(true)),
        ("entities.hero.model.material", json!([])),
        ("entities.hero.model.material", json!({})),
        ("entities.hero.model.cast_shadow", Value::Null),
        ("entities.hero.model.cast_shadow", json!("false")),
        ("entities.hero.model.cast_shadow", json!(0)),
        ("entities.hero.model.cast_shadow", json!([])),
    ];
    for (path, value) in bad {
        let err = store
            .apply(&set_batch(path, value.clone()))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "{path} = {value}: {err:?}");
        assert_eq!(err.path.as_deref(), Some(*path), "{path} = {value}");
        assert_eq!(err.op_index, Some(0), "{path} = {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "{path} = {value}: {}",
            err.message
        );
        assert!(
            err.hint
                .as_deref()
                .unwrap_or_default()
                .contains("JSON type/shape"),
            "{path} = {value}: {:?}",
            err.hint
        );
        assert_eq!(
            store.scene(),
            &before,
            "{path} = {value} must not mutate"
        );
    }
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // The same errors are C_DESERIALIZE for a store that already has a model.
    let mut store = model_store();
    let before = store.scene().clone();
    for (path, value) in [
        ("entities.hero.model", json!([])),
        ("entities.hero.model.path", Value::Null),
        ("entities.hero.model.cast_shadow", json!("no")),
        ("entities.hero.model.material", json!({})),
        (
            "entities.hero.model",
            json!({"path": "assets/models/nx/a.glb", "extra": 1}),
        ),
    ] {
        let err = store
            .apply(&set_batch(path, value.clone()))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "{path} = {value}: {err:?}");
        assert_eq!(err.path.as_deref(), Some(path));
        assert_eq!(store.scene(), &before);
    }
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
}

// ---------------------------------------------------------------------------
// old scenes, diff, dry run, undo / redo
// ---------------------------------------------------------------------------

#[test]
fn old_scene_roundtrip_undo_redo_and_dry_run() {
    // An old scene (no model) round-trips through the wire format unchanged.
    let store = scene_store();
    let roundtrip = store.scene().to_json_string_pretty();
    assert!(!roundtrip.contains("\"model\""));
    let reparsed = Scene::from_json_str(&roundtrip).unwrap();
    assert_eq!(reparsed, *store.scene());
    assert_eq!(Scene::from_json_str(BASE).unwrap(), *store.scene());

    let mut store = scene_store();
    // Dry run: reports the would-be scene/model and does not mutate.
    let outcome = store
        .apply(&batch(json!({"dry_run": true, "ops": [
            {"op":"set","path":"entities.hero.model","value":{"path":"assets/models/nx/pump.glb","material":"steel"}}
        ]})))
        .unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().entities["hero"].model, None);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
    let preview = outcome.preview.expect("dry run preview");
    assert_eq!(preview.revision, 4);
    assert_eq!(
        preview.entities["hero"].model,
        Some(model("assets/models/nx/pump.glb", Some("steel"), true))
    );

    // Commit, undo and redo all restore the right model state and revisions.
    let outcome = store
        .apply(&set_batch(
            "entities.hero.model",
            json!({"path": "assets/models/nx/pump.glb"}),
        ))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump.glb", None, true))
    );
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
    store.undo().unwrap();
    assert_eq!(store.scene().entities["hero"].model, None);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 2);
    store.redo().unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/pump.glb", None, true))
    );
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 3);

    // A later batch clears the model via null and re-creates it via a
    // materializing `.path` sub-path.
    store
        .apply(&set_batch("entities.hero.model", Value::Null))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].model, None);
    store
        .apply(&set_batch(
            "entities.hero.model.path",
            json!("assets/models/nx/other.glb"),
        ))
        .unwrap();
    assert_eq!(
        store.scene().entities["hero"].model,
        Some(model("assets/models/nx/other.glb", None, true))
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}
