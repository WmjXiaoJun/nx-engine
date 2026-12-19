//! RFC-0012: schema-aware `set` for telemetry channels and material bindings.
//!
//! Covers:
//! * whole-map `telemetry` / `bindings` set: replace, add, remove, `{}` and
//!   `null` clear, absent top-level maps materialize as `{}`;
//! * existing entry whole object + every sub-path (`unit`, `interpolation`,
//!   `samples`, `samples[N]`, `.t`/`.v`; `channel`, `target`, `material`,
//!   `input`, `input[0..1]`, `from`, `from[N]`, `to`, `to[N]`);
//! * new entries through `set telemetry.<new>` / `set bindings.<new>` are
//!   `C_PATH_NOT_FOUND` (whole map only);
//! * strict types: non-object whole maps, positional arrays, unknown fields and
//!   wrong types are `C_DESERIALIZE`;
//! * final validation atomically rolls back `E014` with op attribution, and
//!   final-state-only validation accepts intermediate invalid steps;
//! * diff flags `telemetry_changed` / `bindings_changed` on apply, undo, redo
//!   and serialization, mirroring `animations_changed`; round-trips.

use nx_commands::{ApplyOutcome, CommandBatch, CommandError, SceneStore, code};
use nx_scene::{
    MAX_TELEMETRY_SAMPLES, Scene, SceneDiff, SceneError, TelemetryInterpolation, TelemetryTarget,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// Base scene: revision 3, no `telemetry` / `bindings` maps.
const BASE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "materials": {
    "sensor_cyan": { "base_color": [0.08, 0.86, 0.84, 1.0], "metallic": 0.1, "roughness": 0.4, "emissive": [0.0, 0.0, 0.0] },
    "telemetry_board": { "base_color": [0.5, 0.5, 0.5, 1.0], "emissive": [1.0, 1.0, 1.0] },
    "sensor_amber": { "base_color": [1.0, 0.6, 0.05, 1.0], "metallic": 0.2, "roughness": 0.6 }
  },
  "entities": {
    "sun": { "light": { "type": "directional", "color": [1.0, 0.95, 0.9], "intensity": 3.0 }, "transform": { "rotation_euler_deg": [-45.0, 30.0, 0.0] } },
    "camera": { "camera": { "fov_deg": 60.0, "near": 0.1, "far": 1000.0 }, "transform": { "translation": [0.0, 1.0, 5.0] } },
    "sensor": { "mesh": { "primitive": "cube", "material": "sensor_cyan" } },
    "board": { "mesh": { "primitive": "plane", "material": "telemetry_board" } },
    "valve": { "mesh": { "primitive": "sphere", "material": "sensor_amber" } }
  }
}"#;

/// Same as [`BASE`] but with two channels and three bindings (the RFC example).
const WITH_TELEMETRY: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "materials": {
    "sensor_cyan": { "base_color": [0.08, 0.86, 0.84, 1.0], "metallic": 0.1, "roughness": 0.4, "emissive": [0.0, 0.0, 0.0] },
    "telemetry_board": { "base_color": [0.5, 0.5, 0.5, 1.0], "emissive": [1.0, 1.0, 1.0] },
    "sensor_amber": { "base_color": [1.0, 0.6, 0.05, 1.0], "metallic": 0.2, "roughness": 0.6 }
  },
  "entities": {
    "sun": { "light": { "type": "directional", "color": [1.0, 0.95, 0.9], "intensity": 3.0 }, "transform": { "rotation_euler_deg": [-45.0, 30.0, 0.0] } },
    "camera": { "camera": { "fov_deg": 60.0, "near": 0.1, "far": 1000.0 }, "transform": { "translation": [0.0, 1.0, 5.0] } },
    "sensor": { "mesh": { "primitive": "cube", "material": "sensor_cyan" } },
    "board": { "mesh": { "primitive": "plane", "material": "telemetry_board" } },
    "valve": { "mesh": { "primitive": "sphere", "material": "sensor_amber" } }
  },
  "telemetry": {
    "bearing_temp": {
      "unit": "C",
      "interpolation": "linear",
      "samples": [
        { "t": 0.0, "v": 40.0 },
        { "t": 0.9, "v": 86.0 },
        { "t": 1.0, "v": 94.0 },
        { "t": 2.0, "v": 40.0 }
      ]
    },
    "valve_state": {
      "unit": "bool",
      "interpolation": "step",
      "samples": [{ "t": 0.0, "v": 0.0 }, { "t": 0.85, "v": 1.0 }, { "t": 1.55, "v": 0.0 }]
    }
  },
  "bindings": {
    "bearing_sensor": {
      "channel": "bearing_temp",
      "target": "material.base_color",
      "material": "sensor_cyan",
      "input": [40.0, 90.0],
      "from": [0.08, 0.86, 0.84, 1.0],
      "to": [1.0, 0.18, 0.06, 1.0]
    },
    "board_alert": {
      "channel": "bearing_temp",
      "target": "material.emissive",
      "material": "telemetry_board",
      "input": [40.0, 90.0],
      "from": [1.0, 1.0, 1.0],
      "to": [1.0, 0.15, 0.08]
    },
    "valve_alert": {
      "channel": "valve_state",
      "target": "material.base_color",
      "material": "sensor_amber",
      "input": [0.0, 1.0],
      "from": [1.0, 0.6, 0.05, 1.0],
      "to": [1.0, 0.1, 0.05, 1.0]
    }
  }
}"#;

/// Minimal scene where material `solo` exists **only** as a binding target and
/// channel `temp` is only referenced by binding `b`: removing either whole map
/// surfaces a telemetry `E014` (no entity/material-ref error can come first).
const REFERENCE_ONLY: &str = r#"{
  "version": 1,
  "revision": 1,
  "settings": { "width": 320, "height": 180 },
  "materials": { "solo": { "base_color": [0.5, 0.5, 0.5, 1.0] } },
  "entities": { "camera": { "camera": { "active": true } } },
  "telemetry": { "temp": { "samples": [{ "t": 0.0, "v": 0.0 }, { "t": 1.0, "v": 1.0 }] } },
  "bindings": {
    "b": {
      "channel": "temp",
      "target": "material.metallic",
      "material": "solo",
      "input": [0.0, 1.0],
      "from": [0.2],
      "to": [0.8]
    }
  }
}"#;

fn store_with(from: &str) -> SceneStore {
    SceneStore::from_json_str(from).unwrap()
}

fn scene_store() -> SceneStore {
    store_with(BASE)
}

fn telemetry_store() -> SceneStore {
    store_with(WITH_TELEMETRY)
}

fn telemetry_original() -> Scene {
    Scene::from_json_str(WITH_TELEMETRY).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn set_batch(path: &str, value: Value) -> CommandBatch {
    batch(json!({"ops": [{"op": "set", "path": path, "value": value}]}))
}

fn ops_batch(ops: &[(&str, Value)]) -> CommandBatch {
    batch(json!({
        "ops": ops.iter().map(|(path, value)| json!({"op": "set", "path": path, "value": value})).collect::<Vec<_>>()
    }))
}

fn details_errors(error: &CommandError) -> Vec<SceneError> {
    let details = error
        .details
        .clone()
        .expect("validation error should carry scene error details");
    serde_json::from_value(details).expect("details should deserialize as SceneError list")
}

fn samples_json(samples: &[(f32, f32)]) -> Value {
    Value::Array(samples.iter().map(|(t, v)| json!({"t": t, "v": v})).collect())
}

fn channel_json(samples: &[(f32, f32)], interpolation: Option<&str>, unit: Option<&str>) -> Value {
    let mut channel = json!({"samples": samples_json(samples)});
    if let Some(interpolation) = interpolation {
        channel["interpolation"] = json!(interpolation);
    }
    if let Some(unit) = unit {
        channel["unit"] = json!(unit);
    }
    channel
}

fn binding_json(
    channel: &str,
    target: &str,
    material: &str,
    input: [f32; 2],
    from: &[f32],
    to: &[f32],
) -> Value {
    json!({
        "channel": channel,
        "target": target,
        "material": material,
        "input": input,
        "from": from,
        "to": to
    })
}

fn bearing_temp_json() -> Value {
    channel_json(
        &[(0.0, 40.0), (0.9, 86.0), (1.0, 94.0), (2.0, 40.0)],
        Some("linear"),
        Some("C"),
    )
}

fn valve_state_json() -> Value {
    channel_json(
        &[(0.0, 0.0), (0.85, 1.0), (1.55, 0.0)],
        Some("step"),
        Some("bool"),
    )
}

fn telemetry_json() -> Value {
    json!({"bearing_temp": bearing_temp_json(), "valve_state": valve_state_json()})
}

fn bearing_sensor_json() -> Value {
    binding_json(
        "bearing_temp",
        "material.base_color",
        "sensor_cyan",
        [40.0, 90.0],
        &[0.08, 0.86, 0.84, 1.0],
        &[1.0, 0.18, 0.06, 1.0],
    )
}

fn board_alert_json() -> Value {
    binding_json(
        "bearing_temp",
        "material.emissive",
        "telemetry_board",
        [40.0, 90.0],
        &[1.0, 1.0, 1.0],
        &[1.0, 0.15, 0.08],
    )
}

fn valve_alert_json() -> Value {
    binding_json(
        "valve_state",
        "material.base_color",
        "sensor_amber",
        [0.0, 1.0],
        &[1.0, 0.6, 0.05, 1.0],
        &[1.0, 0.1, 0.05, 1.0],
    )
}

fn bindings_json() -> Value {
    json!({
        "bearing_sensor": bearing_sensor_json(),
        "board_alert": board_alert_json(),
        "valve_alert": valve_alert_json()
    })
}

fn assert_no_other_changes(diff: &SceneDiff) {
    assert!(diff.settings_changed == false, "{diff:?}");
    assert!(diff.runtime_changed == false, "{diff:?}");
    assert!(diff.animations_changed == false, "{diff:?}");
    assert!(diff.added_entities.is_empty(), "{diff:?}");
    assert!(diff.removed_entities.is_empty(), "{diff:?}");
    assert!(diff.changed_entities.is_empty(), "{diff:?}");
    assert!(diff.added_materials.is_empty(), "{diff:?}");
    assert!(diff.removed_materials.is_empty(), "{diff:?}");
    assert!(diff.changed_materials.is_empty(), "{diff:?}");
}

fn expect_c_deserialize(store: &mut SceneStore, path: &str, value: Value) {
    let before = store.scene().clone();
    let revision = store.revision();
    let generation = store.generation();
    let error = store
        .apply(&set_batch(path, value))
        .expect_err(&format!("set {path} should be C_DESERIALIZE"));
    assert_eq!(error.code, code::DESERIALIZE, "set {path}: {error:?}");
    assert_eq!(store.scene(), &before, "set {path}: scene must roll back");
    assert_eq!(store.revision(), revision);
    assert_eq!(store.generation(), generation);
}

fn expect_path_not_found(store: &mut SceneStore, path: &str, value: Value) -> CommandError {
    let before = store.scene().clone();
    let revision = store.revision();
    let generation = store.generation();
    let error = store
        .apply(&set_batch(path, value))
        .expect_err(&format!("set {path} should be C_PATH_NOT_FOUND"));
    assert_eq!(error.code, code::PATH_NOT_FOUND, "set {path}: {error:?}");
    assert_eq!(error.path.as_deref(), Some(path));
    assert_eq!(store.scene(), &before, "set {path}: scene must roll back");
    assert_eq!(store.revision(), revision);
    assert_eq!(store.generation(), generation);
    error
}

fn expect_e014(
    store: &mut SceneStore,
    path: &str,
    value: Value,
    expected_error_path: &str,
    expected_op_index: Option<usize>,
) -> CommandError {
    let before = store.scene().clone();
    let revision = store.revision();
    let generation = store.generation();
    let error = store
        .apply(&set_batch(path, value))
        .expect_err(&format!("set {path} should fail E014"));
    assert_eq!(error.code, code::VALIDATION, "set {path}: {error:?}");
    assert_eq!(error.path.as_deref(), Some(expected_error_path), "set {path}: {error:?}");
    assert_eq!(error.op_index, expected_op_index, "set {path}: {error:?}");
    let details = details_errors(&error);
    assert!(!details.is_empty(), "details should list scene errors");
    assert!(
        details.iter().any(|scene_error| {
            scene_error.code == nx_scene::error_code::TELEMETRY
                && scene_error.path.as_deref() == Some(expected_error_path)
        }),
        "E014 detail for {expected_error_path} missing: {details:?}"
    );
    assert_eq!(store.scene(), &before, "set {path}: scene must roll back");
    assert_eq!(store.revision(), revision);
    assert_eq!(store.generation(), generation);
    error
}

// ---------------------------------------------------------------------------
// Whole-map telemetry
// ---------------------------------------------------------------------------

#[test]
fn telemetry_whole_map_replaces_adds_removes_and_clears() {
    let mut store = scene_store();
    assert!(store.scene().telemetry.is_empty());
    assert!(store.scene().bindings.is_empty());
    assert!(!store.scene().has_telemetry());
    assert!(!store.scene().supports_runtime_preview());
    assert!(serde_json::to_value(store.scene()).unwrap().get("telemetry").is_none());
    assert!(serde_json::to_value(store.scene()).unwrap().get("bindings").is_none());

    // Absent top-level `telemetry` materializes for the whole-map set.
    let outcome = store
        .apply(&set_batch("telemetry", json!({"bearing_temp": bearing_temp_json()})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 1);
    assert!(outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_no_other_changes(&outcome.changed);
    assert_eq!(store.scene().telemetry.len(), 1);
    assert!(store.scene().telemetry.contains_key("bearing_temp"));
    assert!(store.scene().bindings.is_empty());
    assert!(store.scene().has_telemetry());
    // Telemetry alone now enables runtime preview; sample times come from the
    // defaulted runtime settings (8 fps / 2 s).
    assert!(store.scene().supports_runtime_preview());
    assert_eq!(store.scene().runtime_settings().fps, 8);
    assert_eq!(store.scene().runtime_settings().duration_s, 2.0);
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire.get("telemetry").is_some());
    assert!(wire.get("bindings").is_none());
    assert!(wire["telemetry"].get("valve_state").is_none());
    assert!((wire["telemetry"]["bearing_temp"]["samples"][1]["t"].as_f64().unwrap() - 0.9).abs() < 1e-6);
    // Linear interpolation is omitted on the wire.
    assert!(wire["telemetry"]["bearing_temp"].get("interpolation").is_none());

    // Whole-map replace adds `valve_state` and removes `bearing_temp`.
    let outcome = store
        .apply(&set_batch("telemetry", json!({"valve_state": valve_state_json()})))
        .unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_eq!(store.scene().telemetry.len(), 1);
    assert!(store.scene().telemetry.contains_key("valve_state"));
    let old = store.scene().telemetry.get("bearing_temp").cloned();
    assert!(old.is_none());
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(wire["telemetry"]["valve_state"]["interpolation"], "step");

    // `{}` clears the map; the key is omitted again.
    let outcome = store.apply(&set_batch("telemetry", json!({}))).unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(store.scene().telemetry.is_empty());
    assert!(!store.scene().has_telemetry());
    assert!(!store.scene().supports_runtime_preview());
    assert!(serde_json::to_value(store.scene()).unwrap().get("telemetry").is_none());

    // `null` also clears a whole map (RFC-0012; unlike `animations`).
    store
        .apply(&set_batch("telemetry", json!({"bearing_temp": bearing_temp_json()})))
        .unwrap();
    let outcome = store.apply(&set_batch("telemetry", json!(null))).unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(store.scene().telemetry.is_empty());
    assert!(serde_json::to_value(store.scene()).unwrap().get("telemetry").is_none());

    // `null` on the already-absent map is a valid no-op clear.
    let outcome = store.apply(&set_batch("telemetry", json!(null))).unwrap();
    assert!(!outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_eq!(outcome.revision, 9);

    // The final store round-trips through strict parsing.
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(&reparsed, store.scene());
}

#[test]
fn bindings_whole_map_replaces_adds_removes_and_clears() {
    let mut store = telemetry_store();
    assert_eq!(store.scene().bindings.len(), 3);

    // Whole-map replace removes the other two bindings and keeps telemetry.
    let outcome = store
        .apply(&set_batch("bindings", json!({"bearing_sensor": bearing_sensor_json()})))
        .unwrap();
    assert!(!outcome.changed.telemetry_changed);
    assert!(outcome.changed.bindings_changed);
    assert_no_other_changes(&outcome.changed);
    assert_eq!(store.scene().bindings.len(), 1);
    assert!(store.scene().bindings.contains_key("bearing_sensor"));
    assert_eq!(store.scene().telemetry.len(), 2, "telemetry unchanged");
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(wire["bindings"].as_object().unwrap().len(), 1);
    assert!(wire["bindings"].get("board_alert").is_none());

    // Whole-map replace can add a new binding (roughness, arity 1) referencing
    // an existing channel and material.
    let rough = binding_json("bearing_temp", "material.roughness", "sensor_cyan", [40.0, 90.0], &[0.4], &[1.0]);
    let outcome = store
        .apply(&set_batch(
            "bindings",
            json!({"bearing_sensor": bearing_sensor_json(), "rough": rough}),
        ))
        .unwrap();
    assert!(outcome.changed.bindings_changed);
    assert_eq!(store.scene().bindings.len(), 2);
    assert_eq!(store.scene().bindings["rough"].target, TelemetryTarget::MaterialRoughness);
    let updates = store.scene().telemetry_material_updates_at(0.0);
    assert_eq!(updates.len(), 2);

    // `{}` clears the bindings map; telemetry stays and the key is omitted.
    let outcome = store.apply(&set_batch("bindings", json!({}))).unwrap();
    assert!(outcome.changed.bindings_changed);
    assert!(!outcome.changed.telemetry_changed);
    assert!(store.scene().bindings.is_empty());
    assert_eq!(store.scene().telemetry.len(), 2);
    assert!(store.scene().has_telemetry());
    assert!(store.scene().supports_runtime_preview());
    assert!(serde_json::to_value(store.scene()).unwrap().get("bindings").is_none());

    // `null` also clears the whole bindings map.
    store
        .apply(&set_batch("bindings", bindings_json()))
        .unwrap();
    let outcome = store.apply(&set_batch("bindings", json!(null))).unwrap();
    assert!(outcome.changed.bindings_changed);
    assert!(store.scene().bindings.is_empty());
    assert!(serde_json::to_value(store.scene()).unwrap().get("bindings").is_none());

    // `null` on the already-absent map is a valid no-op clear.
    let outcome = store.apply(&set_batch("bindings", json!(null))).unwrap();
    assert!(!outcome.changed.bindings_changed);
    assert!(!outcome.changed.telemetry_changed);

    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(&reparsed, store.scene());
}

#[test]
fn absent_top_level_maps_materialize_for_whole_map_set_and_final_state_only_validation() {
    // `{}` and `null` on absent maps are valid clears, not "missing field".
    let mut store = scene_store();
    for path in ["telemetry", "bindings"] {
        for value in [json!({}), json!(null)] {
            let outcome = store.apply(&set_batch(path, value)).unwrap();
            assert!(!outcome.changed.telemetry_changed);
            assert!(!outcome.changed.bindings_changed);
            assert!(serde_json::to_value(store.scene()).unwrap().get(path).is_none());
        }
    }

    // Setting bindings before channels is intermediate-invalid; final-state-only
    // validation accepts the batch because the second op adds the channels.
    let mut store = scene_store();
    let outcome = store
        .apply(&ops_batch(&[
            ("bindings", bindings_json()),
            ("telemetry", telemetry_json()),
        ]))
        .unwrap();
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.telemetry_changed);
    assert!(outcome.changed.bindings_changed);
    assert_eq!(store.scene().telemetry.len(), 2);
    assert_eq!(store.scene().bindings.len(), 3);
    assert!(store.scene().validate().is_empty());

    // The reverse order (bindings first, no channels yet) fails atomically when
    // the batch ends: E014 at the dangling channel, attributed to the only op.
    let mut store = scene_store();
    let before = store.scene().clone();
    let error = store
        .apply(&set_batch("bindings", bindings_json()))
        .expect_err("bindings without channels must fail E014");
    assert_eq!(error.code, code::VALIDATION);
    // First validation error is telemetry (channels none) then bindings in id
    // order: bearing_sensor.channel.
    assert_eq!(error.path.as_deref(), Some("bindings.bearing_sensor.channel"), "{error:?}");
    assert_eq!(error.op_index, Some(0));
    let details = details_errors(&error);
    assert_eq!(details.len(), 3, "{details:?}");
    assert!(details.iter().all(|e| e.code == nx_scene::error_code::TELEMETRY));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // A single whole-map telemetry set with only bindings to add is fine.
    let mut store = scene_store();
    let outcome = store
        .apply(&set_batch("telemetry", telemetry_json()))
        .unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
}

// ---------------------------------------------------------------------------
// Existing channel: whole object + sub-paths
// ---------------------------------------------------------------------------

#[test]
fn telemetry_existing_channel_whole_object_and_subpaths() {
    let mut store = telemetry_store();

    // Whole existing channel object replaces every field.
    let replacement = channel_json(&[(0.0, 10.0), (1.0, 20.0)], Some("step"), Some("K"));
    let outcome = store
        .apply(&set_batch("telemetry.bearing_temp", replacement.clone()))
        .unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_eq!(store.scene().telemetry["bearing_temp"].unit.as_deref(), Some("K"));
    assert_eq!(store.scene().telemetry["bearing_temp"].interpolation, TelemetryInterpolation::Step);
    assert_eq!(store.scene().telemetry["bearing_temp"].samples.len(), 2);
    // Other channels/bindings untouched.
    assert_eq!(store.scene().telemetry["valve_state"], telemetry_original().telemetry["valve_state"]);
    assert_eq!(store.scene().bindings, telemetry_original().bindings);

    // `.unit` creates an absent optional unit and `null` clears it.
    store
        .apply(&set_batch("telemetry.bearing_temp.unit", json!(null)))
        .unwrap();
    assert!(store.scene().telemetry["bearing_temp"].unit.is_none());
    assert!(serde_json::to_value(store.scene()).unwrap()["telemetry"]["bearing_temp"].get("unit").is_none());
    store
        .apply(&set_batch("telemetry.bearing_temp.unit", json!("degC")))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].unit.as_deref(), Some("degC"));

    // `.interpolation` can be set directly even when omitted (linear default).
    store
        .apply(&set_batch("telemetry.bearing_temp.interpolation", json!("linear")))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].interpolation, TelemetryInterpolation::Linear);
    assert!(serde_json::to_value(store.scene()).unwrap()["telemetry"]["bearing_temp"]
        .get("interpolation")
        .is_none());
    store
        .apply(&set_batch("telemetry.bearing_temp.interpolation", json!("step")))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].interpolation, TelemetryInterpolation::Step);
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["telemetry"]["bearing_temp"]["interpolation"],
        "step"
    );
    // Invalid enum / null -> C_DESERIALIZE.
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.interpolation", json!("cubic"));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.interpolation", json!(null));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.interpolation", json!(1));

    // `.samples` whole array (valid, including a single sample; t may start > 0).
    store
        .apply(&set_batch("telemetry.bearing_temp.samples", shapecover_samples()))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].samples.len(), 2);
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[0].t, 0.25);

    // `.samples.N` whole object replaces one sample.
    store
        .apply(&set_batch("telemetry.bearing_temp.samples.1", json!({"t": 1.5, "v": 99.0})))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[1].t, 1.5);
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[1].v, 99.0);

    // `.samples.N.t` / `.samples.N.v`.
    store
        .apply(&set_batch("telemetry.bearing_temp.samples.1.t", json!(2.5)))
        .unwrap();
    store
        .apply(&set_batch("telemetry.bearing_temp.samples.1.v", json!(-12.5)))
        .unwrap();
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[1].t, 2.5);
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[1].v, -12.5);
    assert!(store.scene().validate().is_empty());

    // Out-of-range / non-numeric indexes are C_PATH_NOT_FOUND.
    expect_path_not_found(&mut store, "telemetry.bearing_temp.samples.2", json!({"t": 3.0, "v": 0.0}));
    expect_path_not_found(&mut store, "telemetry.bearing_temp.samples.2.t", json!(3.0));
    expect_path_not_found(&mut store, "telemetry.bearing_temp.samples.x", json!(0.0));
    // Unknown channel field.
    expect_path_not_found(&mut store, "telemetry.bearing_temp.label", json!("x"));

    // Whole channel / samples / sample cannot be null or a positional array.
    expect_c_deserialize(&mut store, "telemetry.bearing_temp", json!(null));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp", json!([]));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples", json!(null));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples", json!({}));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples.0", json!(null));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples.0", json!([]));
    // Positional array would otherwise fill TelemetrySample {t, v}.
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples.0", json!([0.0, 1.0]));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples.0.t", json!("0.5"));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.unit", json!(5));

    // E014 validation failures roll back atomically with attribution.
    expect_e014(
        &mut store,
        "telemetry.bearing_temp.unit",
        json!("x".repeat(33)),
        "telemetry.bearing_temp.unit",
        Some(0),
    );
    expect_e014(
        &mut store,
        "telemetry.bearing_temp.samples",
        json!([]),
        "telemetry.bearing_temp.samples",
        Some(0),
    );
    let big: Vec<Value> = (0..=MAX_TELEMETRY_SAMPLES)
        .map(|index| json!({"t": index as f64 * 0.001, "v": 0.0}))
        .collect();
    expect_e014(
        &mut store,
        "telemetry.bearing_temp.samples",
        Value::Array(big),
        "telemetry.bearing_temp.samples",
        Some(0),
    );
    expect_e014(
        &mut store,
        "telemetry.bearing_temp.samples.0.t",
        json!(-1.0),
        "telemetry.bearing_temp.samples[0].t",
        Some(0),
    );
    // Current samples: [{t:0.25,v:...},{t:2.5,v:...}] -> setting sample 1 to
    // 0.25 violates strict increase at samples[1].t.
    expect_e014(
        &mut store,
        "telemetry.bearing_temp.samples.1.t",
        json!(0.25),
        "telemetry.bearing_temp.samples[1].t",
        Some(0),
    );

    // Multi-op batch: a valid op before the failing one is rolled back too, and
    // the error is attributed to op index 1.
    let before = store.scene().clone();
    let generation_before = store.generation();
    let error = store
        .apply(&ops_batch(&[
            ("telemetry.bearing_temp.unit", json!("K2")),
            ("telemetry.bearing_temp.samples.0.t", json!(-5.0)),
        ]))
        .expect_err("invalid second op must roll back the whole batch");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("telemetry.bearing_temp.samples[0].t"));
    assert_eq!(error.op_index, Some(1), "{error:?}");
    assert_eq!(store.scene(), &before, "valid first op must also roll back");
    assert_eq!(store.revision(), before.revision);
    assert_eq!(store.generation(), generation_before);

    // Final-state-only validation: an intermediate invalid value may be fixed
    // by a later op in the same batch.
    let outcome = store
        .apply(&ops_batch(&[
            ("telemetry.bearing_temp.samples.0.t", json!(-5.0)),
            ("telemetry.bearing_temp.samples.0.t", json!(0.0)),
        ]))
        .unwrap();
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(store.scene().telemetry["bearing_temp"].samples[0].t, 0.0);
    assert!(store.scene().validate().is_empty());

    // Final store round-trips.
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(&reparsed, store.scene());
}

fn shapecover_samples() -> Value {
    json!([{"t": 0.25, "v": 10.0}, {"t": 1.25, "v": 20.0}])
}

#[test]
fn telemetry_new_entry_via_set_id_is_path_not_found() {
    // Existing map: a new channel id is not created by `set`.
    let mut store = telemetry_store();
    let before = store.scene().clone();
    let error = expect_path_not_found(
        &mut store,
        "telemetry.new_channel",
        channel_json(&[(0.0, 0.0)], None, None),
    );
    let hint = error.hint.clone().unwrap_or_default();
    assert!(hint.contains("replacing the whole `telemetry`"), "{hint}");
    assert_eq!(store.scene(), &before);

    let error = expect_path_not_found(&mut store, "telemetry.new_channel.unit", json!("C"));
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `telemetry`"));
    assert_eq!(store.scene(), &before);

    // Absent map: child path materializes `{}` only for lookup and still fails
    // C_PATH_NOT_FOUND; nothing is committed.
    let mut store = scene_store();
    let before = store.scene().clone();
    let error = expect_path_not_found(
        &mut store,
        "telemetry.new_channel",
        channel_json(&[(0.0, 0.0)], None, None),
    );
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `telemetry`"));
    let error = expect_path_not_found(&mut store, "telemetry.new_channel.unit", json!("C"));
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `telemetry`"));
    assert_eq!(store.scene(), &before);
    assert!(serde_json::to_value(store.scene()).unwrap().get("telemetry").is_none());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
}

// ---------------------------------------------------------------------------
// Existing binding: whole object + sub-paths
// ---------------------------------------------------------------------------

#[test]
fn binding_existing_whole_object_and_channel_target_material_subpaths() {
    let mut store = telemetry_store();

    // Whole existing binding object.
    let replacement = binding_json(
        "valve_state",
        "material.metallic",
        "sensor_cyan",
        [0.0, 1.0],
        &[0.2],
        &[0.8],
    );
    let outcome = store
        .apply(&set_batch("bindings.bearing_sensor", replacement.clone()))
        .unwrap();
    assert!(outcome.changed.bindings_changed);
    assert!(!outcome.changed.telemetry_changed);
    assert_eq!(store.scene().bindings["bearing_sensor"].channel, "valve_state");
    assert_eq!(store.scene().bindings["bearing_sensor"].target, TelemetryTarget::MaterialMetallic);
    assert_eq!(store.scene().bindings["bearing_sensor"].material, "sensor_cyan");
    assert_eq!(store.scene().bindings["bearing_sensor"].input, [0.0, 1.0]);
    assert_eq!(store.scene().bindings["bearing_sensor"].from, vec![0.2]);
    assert_eq!(store.scene().bindings["bearing_sensor"].to, vec![0.8]);
    // Other bindings and telemetry untouched.
    assert_eq!(store.scene().bindings["board_alert"], telemetry_original().bindings["board_alert"]);
    assert_eq!(store.scene().telemetry, telemetry_original().telemetry);

    // Restore bearing_sensor via whole object for the remaining sub-path tests.
    store
        .apply(&set_batch("bindings.bearing_sensor", bearing_sensor_json()))
        .unwrap();

    // `.channel`: existing channel works; missing channel -> E014 at `.channel`.
    store
        .apply(&set_batch("bindings.bearing_sensor.channel", json!("valve_state")))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].channel, "valve_state");
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.channel",
        json!("definitely_missing"),
        "bindings.bearing_sensor.channel",
        Some(0),
    );
    store
        .apply(&set_batch("bindings.bearing_sensor.channel", json!("bearing_temp")))
        .unwrap();

    // `.material`: existing material works; missing -> E014 at `.material`.
    store
        .apply(&set_batch("bindings.bearing_sensor.material", json!("sensor_amber")))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].material, "sensor_amber");
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.material",
        json!("missing_material"),
        "bindings.bearing_sensor.material",
        Some(0),
    );
    store
        .apply(&set_batch("bindings.bearing_sensor.material", json!("sensor_cyan")))
        .unwrap();

    // `.target`: changing arity without updating from/to fails E014 at `.from`
    // (and `.to` in details), attributed to the target op even though the
    // from value itself did not change.
    let before = store.scene().clone();
    let error = store
        .apply(&set_batch("bindings.bearing_sensor.target", json!("material.emissive")))
        .expect_err("base_color from/to have arity 4; emissive needs 3");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.bearing_sensor.from"), "{error:?}");
    assert_eq!(error.op_index, Some(0), "{error:?}");
    let details = details_errors(&error);
    let detail_paths: Vec<&str> = details.iter().filter_map(|e| e.path.as_deref()).collect();
    assert_eq!(detail_paths, vec!["bindings.bearing_sensor.from", "bindings.bearing_sensor.to"]);
    assert!(details.iter().all(|e| e.code == nx_scene::error_code::TELEMETRY));
    assert_eq!(store.scene(), &before);
    // A batch fixing target + from + to together is valid.
    store
        .apply(&ops_batch(&[
            ("bindings.bearing_sensor.target", json!("material.emissive")),
            ("bindings.bearing_sensor.from", json!([0.0, 0.0, 0.0])),
            ("bindings.bearing_sensor.to", json!([1.0, 0.5, 0.25])),
        ]))
        .unwrap();
    assert_eq!(
        store.scene().bindings["bearing_sensor"].target,
        TelemetryTarget::MaterialEmissive
    );
    assert_eq!(store.scene().bindings["bearing_sensor"].from, vec![0.0, 0.0, 0.0]);

    // Invalid target string / null -> C_DESERIALIZE.
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.target", json!("material.color"));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.target", json!(null));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.target", json!(3));
    // Restore base_color binding for the element/range tests below.
    store
        .apply(&set_batch("bindings.bearing_sensor", bearing_sensor_json()))
        .unwrap();

    // `.input` whole array + `.input[0]` / `.input[1]`.
    store
        .apply(&set_batch("bindings.bearing_sensor.input", json!([0.0, 100.0])))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].input, [0.0, 100.0]);
    store
        .apply(&set_batch("bindings.bearing_sensor.input.0", json!(-10.0)))
        .unwrap();
    store
        .apply(&set_batch("bindings.bearing_sensor.input.1", json!(110.0)))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].input, [-10.0, 110.0]);
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.input.1",
        json!(-10.0),
        "bindings.bearing_sensor.input",
        Some(0),
    );
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.input.1",
        json!(-20.0),
        "bindings.bearing_sensor.input",
        Some(0),
    );
    expect_path_not_found(&mut store, "bindings.bearing_sensor.input.2", json!(0.0));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.input", json!([0.0]));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.input", json!([0.0, 1.0, 2.0]));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.input", json!(null));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.input.0", json!("0"));
    // Restore input.
    store
        .apply(&set_batch("bindings.bearing_sensor.input", json!([40.0, 90.0])))
        .unwrap();

    // `.from` whole array + elements.
    store
        .apply(&set_batch("bindings.bearing_sensor.from", json!([0.1, 0.2, 0.3, 1.0])))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].from, vec![0.1, 0.2, 0.3, 1.0]);
    store
        .apply(&set_batch("bindings.bearing_sensor.from.0", json!(0.0)))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].from[0], 0.0);
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.from.0",
        json!(1.5),
        "bindings.bearing_sensor.from",
        Some(0),
    );
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.from",
        json!([0.5, 0.5]),
        "bindings.bearing_sensor.from",
        Some(0),
    );
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.from",
        json!([]),
        "bindings.bearing_sensor.from",
        Some(0),
    );
    expect_path_not_found(&mut store, "bindings.bearing_sensor.from.4", json!(0.5));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.from", json!(null));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.from.0", json!("x"));

    // `.to` whole array + elements; base_color upper bound 1.
    store
        .apply(&set_batch("bindings.bearing_sensor.to", json!([1.0, 0.2, 0.1, 1.0])))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].to, vec![1.0, 0.2, 0.1, 1.0]);
    store
        .apply(&set_batch("bindings.bearing_sensor.to.1", json!(0.5)))
        .unwrap();
    assert_eq!(store.scene().bindings["bearing_sensor"].to[1], 0.5);
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.to.0",
        json!(1.5),
        "bindings.bearing_sensor.to",
        Some(0),
    );
    expect_e014(
        &mut store,
        "bindings.bearing_sensor.to",
        json!([1.0, 1.0]),
        "bindings.bearing_sensor.to",
        Some(0),
    );
    expect_path_not_found(&mut store, "bindings.bearing_sensor.to.4", json!(0.5));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.to", json!(null));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.to.0", json!(true));

    // Unknown binding field.
    expect_path_not_found(&mut store, "bindings.bearing_sensor.gain", json!(1.0));

    // Emissive range: >= 0 (no upper bound).
    expect_e014(
        &mut store,
        "bindings.board_alert.to.1",
        json!(-0.1),
        "bindings.board_alert.to",
        Some(0),
    );
    store
        .apply(&set_batch("bindings.board_alert.to.1", json!(2.5)))
        .unwrap();
    assert_eq!(store.scene().bindings["board_alert"].to[1], 2.5);

    // Roughness alias: range (0, 1]; zero from and >1 to fail at the array paths.
    store
        .apply(&set_batch(
            "bindings",
            json!({
                "bearing_sensor": bearing_sensor_json(),
                "board_alert": board_alert_json(),
                "valve_alert": valve_alert_json(),
                "rough": binding_json("bearing_temp", "material.roughness", "sensor_cyan", [40.0, 90.0], &[0.5], &[1.0])
            }),
        ))
        .unwrap();
    expect_e014(
        &mut store,
        "bindings.rough.from.0",
        json!(0.0),
        "bindings.rough.from",
        Some(0),
    );
    expect_e014(
        &mut store,
        "bindings.rough.to.0",
        json!(1.2),
        "bindings.rough.to",
        Some(0),
    );
    store
        .apply(&set_batch("bindings.rough.from.0", json!(1.0)))
        .unwrap();
    assert_eq!(store.scene().bindings["rough"].from, vec![1.0]);

    // Whole binding cannot be null / positional array.
    expect_c_deserialize(&mut store, "bindings.bearing_sensor", json!(null));
    expect_c_deserialize(
        &mut store,
        "bindings.bearing_sensor",
        json!(["bearing_temp", "material.base_color", "sensor_cyan", [40.0, 90.0], [0.08, 0.86, 0.84, 1.0], [1.0, 0.18, 0.06, 1.0]]),
    );
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.channel", json!(null));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.material", json!(null));

    // Final store round-trips.
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(&reparsed, store.scene());
}

#[test]
fn binding_new_entry_via_set_id_is_path_not_found() {
    let mut store = telemetry_store();
    let before = store.scene().clone();
    let error = expect_path_not_found(
        &mut store,
        "bindings.new_binding",
        binding_json("bearing_temp", "material.metallic", "sensor_cyan", [40.0, 90.0], &[0.1], &[0.9]),
    );
    let hint = error.hint.clone().unwrap_or_default();
    assert!(hint.contains("replacing the whole `bindings`"), "{hint}");
    assert_eq!(store.scene(), &before);

    let error = expect_path_not_found(&mut store, "bindings.new_binding.channel", json!("bearing_temp"));
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `bindings`"));
    assert_eq!(store.scene(), &before);

    // Absent bindings map: child path materializes `{}` only for lookup.
    let mut store = scene_store();
    store
        .apply(&set_batch("telemetry", telemetry_json()))
        .unwrap();
    let outcome = store
        .apply(&set_batch(
            "bindings",
            json!({"bearing_sensor": bearing_sensor_json()}),
        ))
        .unwrap();
    assert!(outcome.changed.bindings_changed);
    // Now an existing map: new id still fails.
    let error = expect_path_not_found(
        &mut store,
        "bindings.new_binding",
        binding_json("bearing_temp", "material.metallic", "sensor_cyan", [40.0, 90.0], &[0.1], &[0.9]),
    );
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `bindings`"));

    // Fresh store where `bindings` is absent altogether.
    let mut store = scene_store();
    let before = store.scene().clone();
    let error = expect_path_not_found(
        &mut store,
        "bindings.new_binding",
        binding_json("bearing_temp", "material.metallic", "sensor_cyan", [40.0, 90.0], &[0.1], &[0.9]),
    );
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `bindings`"));
    let error = expect_path_not_found(&mut store, "bindings.new_binding.channel", json!("bearing_temp"));
    assert!(error.hint.clone().unwrap_or_default().contains("replacing the whole `bindings`"));
    assert_eq!(store.scene(), &before);
    assert!(serde_json::to_value(store.scene()).unwrap().get("bindings").is_none());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
}

// ---------------------------------------------------------------------------
// Strict types -> C_DESERIALIZE
// ---------------------------------------------------------------------------

#[test]
fn whole_map_and_value_type_errors_are_c_deserialize() {
    let mut store = telemetry_store();

    // telemetry whole map + channel values.
    for bad in [
        json!([1]),
        json!([]),
        json!("x"),
        json!(5),
        json!(true),
        json!({"bearing_temp": "x"}),
        json!({"bearing_temp": []}),
        json!({"bearing_temp": [1, 2]}),
        json!({"bearing_temp": {"samples": "x"}}),
        json!({"bearing_temp": {"samples": {}}}),
        json!({"bearing_temp": {"samples": [{"t": 0.0}]}}),
        json!({"bearing_temp": {"samples": [{"t": 0.0, "v": 0.0}], "extra": 1}}),
        json!({"bearing_temp": {"samples": [{"t": 0.0, "v": 0.0}], "interpolation": "cubic"}}),
        json!({"bearing_temp": {"samples": [{"t": "0", "v": 0.0}]}}),
    ] {
        expect_c_deserialize(&mut store, "telemetry", bad);
    }

    // bindings whole map + binding values.
    for bad in [
        json!([1]),
        json!([]),
        json!("x"),
        json!(5),
        json!(true),
        json!({"b": "x"}),
        json!({"b": []}),
        json!({"b": ["bearing_temp", "material.metallic", "sensor_cyan", [0.0, 1.0], [0.1], [0.9]]}),
        json!({"b": {"channel": 5, "target": "material.metallic", "material": "sensor_cyan", "input": [0.0, 1.0], "from": [0.1], "to": [0.9]}}),
        json!({"b": {"channel": "bearing_temp", "target": "material.metal", "material": "sensor_cyan", "input": [0.0, 1.0], "from": [0.1], "to": [0.9]}}),
        json!({"b": {"channel": "bearing_temp", "target": "material.metallic", "material": "sensor_cyan", "input": [0.0], "from": [0.1], "to": [0.9]}}),
        json!({"b": {"channel": "bearing_temp", "target": "material.metallic", "material": "sensor_cyan", "input": [0.0, 1.0], "from": [0.1]}}),
        json!({"b": {"channel": "bearing_temp", "target": "material.metallic", "material": "sensor_cyan", "input": [0.0, 1.0], "from": [0.1], "to": [0.9], "gain": 2}}),
    ] {
        expect_c_deserialize(&mut store, "bindings", bad);
    }

    // `animations = null` keeps its existing strict behavior (not a clear).
    expect_c_deserialize(&mut store, "animations", json!(null));

    // Existing entries: positional arrays for structs are C_DESERIALIZE, and
    // `null` is not a valid whole value for required fields.
    expect_c_deserialize(&mut store, "telemetry.bearing_temp", json!([]));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp", json!(["C", "step", []]));
    expect_c_deserialize(&mut store, "telemetry.bearing_temp.samples.0", json!([0.0, 1.0]));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor", json!([]));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.from", json!({}));
    expect_c_deserialize(&mut store, "bindings.bearing_sensor.to", json!("x"));

    // No state changed after all the rejected attempts.
    assert_eq!(store.scene(), &telemetry_original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
}

#[test]
fn unknown_fields_are_rejected_with_c_path_not_found_on_subpaths() {
    let mut store = telemetry_store();
    for (path, value) in [
        ("telemetry.bearing_temp.extra", json!(1)),
        ("telemetry.bearing_temp.samples.0.extra", json!(1)),
        ("bindings.bearing_sensor.extra", json!(1)),
        ("telemetry.extra", json!(1)),
        ("bindings.extra", json!(1)),
    ] {
        let error = store
            .apply(&set_batch(path, value))
            .expect_err(&format!("unknown field {path} should fail"));
        assert!(
            error.code == code::PATH_NOT_FOUND || error.code == code::DESERIALIZE,
            "{path}: {error:?}"
        );
        assert_eq!(store.scene(), &telemetry_original(), "{path} must not mutate");
    }
}

// ---------------------------------------------------------------------------
// Atomic E014 rollback + attribution
// ---------------------------------------------------------------------------

#[test]
fn whole_map_e014_rolls_back_with_op_attribution() {
    // Unknown channel via whole-map bindings replacement: op 0 owns the error.
    let mut store = telemetry_store();
    let before = store.scene().clone();
    let error = store
        .apply(&set_batch(
            "bindings",
            json!({"new_bad": binding_json("missing_channel", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9])}),
        ))
        .expect_err("unknown channel should fail E014");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.new_bad.channel"));
    assert_eq!(error.op_index, Some(0));
    let details = details_errors(&error);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, nx_scene::error_code::TELEMETRY);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // Removing the referenced channel through a whole-map telemetry replace
    // attributes the dangling `bindings.<id>.channel` to that op.
    let mut store = store_with(REFERENCE_ONLY);
    let before = store.scene().clone();
    let error = store
        .apply(&set_batch("telemetry", json!({})))
        .expect_err("removing the channel should fail E014");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.b.channel"), "{error:?}");
    assert_eq!(error.op_index, Some(0));
    assert_eq!(details_errors(&error)[0].code, nx_scene::error_code::TELEMETRY);
    assert_eq!(store.scene(), &before);

    // Removing the referenced material through a whole-map material replace
    // attributes the dangling `bindings.<id>.material` to that op.
    let mut store = store_with(REFERENCE_ONLY);
    let error = store
        .apply(&set_batch("materials", json!({})))
        .expect_err("removing the material should fail E014");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.b.material"), "{error:?}");
    assert_eq!(error.op_index, Some(0));
    assert_eq!(details_errors(&error)[0].code, nx_scene::error_code::TELEMETRY);
    assert_eq!(store.scene(), &before);

    // Two-op batch: op0 drops the channel, op1 drops the material. Both E014
    // errors are in details; the first (channel) is attributed to op0.
    let error = store
        .apply(&ops_batch(&[
            ("telemetry", json!({})),
            ("materials", json!({})),
        ]))
        .expect_err("both references dangling");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.b.channel"));
    assert_eq!(error.op_index, Some(0), "{error:?}");
    let details = details_errors(&error);
    assert_eq!(details.len(), 2, "{details:?}");
    assert_eq!(details[0].path.as_deref(), Some("bindings.b.channel"));
    assert_eq!(details[1].path.as_deref(), Some("bindings.b.material"));
    assert_eq!(store.scene(), &before);

    // Reverse batch: op0 drops material, op1 drops channel. First error is
    // still the channel path but now introduced by op1 -> attributed to op1.
    let error = store
        .apply(&ops_batch(&[
            ("materials", json!({})),
            ("telemetry", json!({})),
        ]))
        .expect_err("both references dangling");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.b.channel"));
    assert_eq!(error.op_index, Some(1), "{error:?}");
    let details = details_errors(&error);
    assert_eq!(details.len(), 2, "{details:?}");
    assert_eq!(store.scene(), &before);
}

#[test]
fn multi_op_e014_reports_first_error_and_rolls_back_everything() {
    let mut store = telemetry_store();
    let before = store.scene().clone();

    // op0 valid channel edit; op1 invalid binding target (arity mismatch);
    // op2 another valid edit. Final validation fails at op1's `.from` path and
    // attribution must point at op1, with all ops rolled back.
    let error = store
        .apply(&ops_batch(&[
            ("telemetry.bearing_temp.unit", json!("K")),
            ("bindings.bearing_sensor.target", json!("material.roughness")),
            ("bindings.valve_alert.to.1", json!(0.2)),
        ]))
        .expect_err("arity mismatch must fail E014");
    assert_eq!(error.code, code::VALIDATION);
    assert_eq!(error.path.as_deref(), Some("bindings.bearing_sensor.from"));
    assert_eq!(error.op_index, Some(1), "{error:?}");
    let details = details_errors(&error);
    assert_eq!(details.len(), 2, "from and to arity errors: {details:?}");
    assert!(details.iter().all(|e| e.code == nx_scene::error_code::TELEMETRY));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // Intermediate-invalid values fixed later in the same batch are accepted
    // (final-state-only validation): remove a channel then re-add it with the
    // same bindings still reference it.
    let outcome = store
        .apply(&ops_batch(&[
            ("telemetry", json!({})),
            ("telemetry", telemetry_json()),
        ]))
        .unwrap();
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(store.scene(), &before_with_revision(&before, 4));
    // The final value is identical to the original (minus the revision bump).
    assert!(!outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
}

fn before_with_revision(scene: &Scene, revision: u64) -> Scene {
    let mut out = scene.clone();
    out.revision = revision;
    out
}

// ---------------------------------------------------------------------------
// Diff flags, undo/redo
// ---------------------------------------------------------------------------

#[test]
fn diff_flags_mirror_animations_for_apply_undo_redo() {
    let mut store = scene_store();
    assert!(!store.can_undo());

    let outcome: ApplyOutcome = store
        .apply(&set_batch("telemetry", json!({"bearing_temp": bearing_temp_json()})))
        .unwrap();
    assert!(outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_no_other_changes(&outcome.changed);
    // Serialized outcome only includes the flags that are true.
    let value = serde_json::to_value(&outcome).unwrap();
    assert_eq!(value["changed"]["telemetry_changed"], true);
    assert!(value["changed"].get("bindings_changed").is_none());
    assert!(value["changed"].get("animations_changed").is_none());

    // Undo restores the previous snapshot and reports the telemetry change.
    let undo = store.undo().unwrap();
    assert!(undo.telemetry_changed);
    assert!(!undo.bindings_changed);
    assert!(store.scene().telemetry.is_empty());
    assert_eq!(store.revision(), 3);

    // Redo reports it again.
    let redo = store.redo().unwrap();
    assert!(redo.telemetry_changed);
    assert!(!redo.bindings_changed);
    assert_eq!(store.scene().telemetry.len(), 1);

    // Binding sub-path change flags bindings_changed only.
    let outcome = store
        .apply(&set_batch("bindings", json!({"bearing_sensor": binding_json("bearing_temp", "material.base_color", "sensor_cyan", [40.0, 90.0], &[0.1, 0.2, 0.3, 1.0], &[1.0, 0.5, 0.25, 1.0])})))
        .unwrap();
    assert!(!outcome.changed.telemetry_changed);
    assert!(outcome.changed.bindings_changed);
    let value = serde_json::to_value(&outcome).unwrap();
    assert!(value["changed"].get("telemetry_changed").is_none());
    assert_eq!(value["changed"]["bindings_changed"], true);

    let outcome = store
        .apply(&set_batch("bindings.bearing_sensor.to.1", json!(0.75)))
        .unwrap();
    assert!(outcome.changed.bindings_changed);
    assert!(!outcome.changed.telemetry_changed);

    // Unrelated edit flags neither.
    let outcome = store
        .apply(&set_batch("materials.sensor_cyan.metallic", json!(0.5)))
        .unwrap();
    assert!(!outcome.changed.telemetry_changed);
    assert!(!outcome.changed.bindings_changed);
    assert_eq!(outcome.changed.changed_materials, vec!["sensor_cyan".to_string()]);
    assert_eq!(outcome.changed.animations_changed, false);
    let value = serde_json::to_value(&outcome).unwrap();
    assert!(value["changed"].get("telemetry_changed").is_none());
    assert!(value["changed"].get("bindings_changed").is_none());

    // Whole-map clear via null: undo/redo report bindings_changed only when the
    // binding map itself changed.
    let outcome = store.apply(&set_batch("bindings", json!(null))).unwrap();
    assert!(outcome.changed.bindings_changed);
    assert!(!outcome.changed.telemetry_changed);
    let undo = store.undo().unwrap();
    assert!(undo.bindings_changed);
    assert!(!undo.telemetry_changed);
    assert_eq!(store.scene().bindings.len(), 1);
    let redo = store.redo().unwrap();
    assert!(redo.bindings_changed);
    assert!(!redo.telemetry_changed);
    assert!(store.scene().bindings.is_empty());

    // Setting the whole maps to their current content is a no-op diff (though
    // the revision still advances).
    let mut store = telemetry_store();
    let before_revision = store.revision();
    let outcome = store
        .apply(&ops_batch(&[
            ("telemetry", telemetry_json()),
            ("bindings", bindings_json()),
        ]))
        .unwrap();
    assert_eq!(outcome.revision, before_revision + 1);
    assert!(!outcome.changed.telemetry_changed, "{:?}", outcome.changed);
    assert!(!outcome.changed.bindings_changed, "{:?}", outcome.changed);
    assert_no_other_changes(&outcome.changed);
}

#[test]
fn telemetry_subpath_edits_affect_runtime_sampling_and_roundtrip() {
    let mut store = telemetry_store();
    // At t = 0.9 bearing_temp is 86 -> base_color k = 0.92.
    let updates = store.scene().telemetry_material_updates_at(0.9);
    assert_eq!(updates[0].0, "sensor_cyan");
    assert_eq!(updates[0].1, TelemetryTarget::MaterialBaseColor);
    assert!((updates[0].2[0] - 0.9264).abs() < 1e-4, "{:?}", updates[0].2);

    // Change the samples via `set`: the deterministic updates follow.
    store
        .apply(&set_batch(
            "telemetry.bearing_temp.samples",
            json!([{"t": 0.0, "v": 40.0}, {"t": 1.0, "v": 90.0}]),
        ))
        .unwrap();
    let updates = store.scene().telemetry_material_updates_at(0.5);
    // v = 65 -> k = (65 - 40) / 50 = 0.5 -> base_color red = 0.08 + 0.5 * 0.92.
    assert_eq!(updates[0].0, "sensor_cyan");
    assert!((updates[0].2[0] - 0.54).abs() < 1e-4, "{:?}", updates[0].2);

    // Change the binding input via `set`; clamping now applies differently.
    store
        .apply(&set_batch("bindings.bearing_sensor.input.1", json!(65.0)))
        .unwrap();
    let updates = store.scene().telemetry_material_updates_at(0.5);
    assert!((updates[0].2[0] - 1.0).abs() < 1e-4, "v == max -> to: {:?}", updates[0].2);

    // Switch interpolation to step: mid-segment values hold the previous sample.
    store
        .apply(&set_batch("telemetry.bearing_temp.interpolation", json!("step")))
        .unwrap();
    let updates = store.scene().telemetry_material_updates_at(0.5);
    assert!((updates[0].2[0] - 0.08).abs() < 1e-4, "step holds from: {:?}", updates[0].2);

    // Round-trip through JSON.
    let wire = store.scene().to_json_string_pretty();
    let reparsed = Scene::from_json_str(&wire).unwrap();
    assert_eq!(&reparsed, store.scene());
    assert_eq!(reparsed.telemetry["bearing_temp"].interpolation, TelemetryInterpolation::Step);

    // `set telemetry = null` + binding cleanup together clear both maps and
    // bring runtime preview availability back down.
    store
        .apply(&ops_batch(&[("bindings", json!({})), ("telemetry", json!(null))]))
        .unwrap();
    assert!(!store.scene().has_telemetry());
    assert!(!store.scene().supports_runtime_preview());
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire.get("telemetry").is_none());
    assert!(wire.get("bindings").is_none());
}
