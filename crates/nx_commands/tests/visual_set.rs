//! Schema-aware `set` + typed `set_material` coverage for the visual material
//! extensions and strict scene JSON:
//!
//! * `materials.<id>.pattern` (whole object / `null` / sub-fields `kind`,
//!   `color_a`, `color_b`, `scale`, array elements) with default-Pattern
//!   materialization, plus `materials.<id>.unlit`;
//! * `set_material` optional `pattern` / `unlit` fields;
//! * new primitives (`cylinder` / `cone` / `torus` / `capsule`) through `set`
//!   and `spawn`;
//! * invalid pattern values -> final-state `E008` `C_VALIDATION`, rollback and
//!   op attribution;
//! * strict scene JSON: arrays may not fill structs positionally and duplicate
//!   object keys are rejected (`E000` / `C_PARSE` / `C_DESERIALIZE`).

use nx_commands::*;
use nx_scene::*;
use serde_json::{json, Value};

/// Base scene: revision 3, `steel` material without pattern/unlit.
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

const DEFAULT_A: [f32; 4] = [0.92, 0.9, 0.82, 1.0];
const DEFAULT_B: [f32; 4] = [0.08, 0.09, 0.12, 1.0];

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

fn pattern(kind: PatternKind, color_a: [f32; 4], color_b: [f32; 4], scale: u32) -> Pattern {
    Pattern {
        kind,
        color_a,
        color_b,
        scale,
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
// materials.<id>.pattern
// ---------------------------------------------------------------------------

#[test]
fn pattern_whole_object_create_kinds_clear_and_rebuild() {
    let mut store = scene_store();
    assert_eq!(store.scene().materials["steel"].pattern, None);
    // Old material JSON does not gain pattern/unlit keys.
    let value = serde_json::to_value(store.scene()).unwrap();
    assert!(value["materials"]["steel"].get("pattern").is_none());
    assert!(value["materials"]["steel"].get("unlit").is_none());

    // Whole pattern object.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{
                "kind":"checker",
                "color_a":[0.5, 0.25, 0.75, 1.0],
                "color_b":[0.125, 0.25, 0.5, 1.0],
                "scale":6
            }}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(
            PatternKind::Checker,
            [0.5, 0.25, 0.75, 1.0],
            [0.125, 0.25, 0.5, 1.0],
            6
        ))
    );
    assert!(store.scene().validate().is_empty());
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(value["materials"]["steel"]["pattern"]["kind"], "checker");
    assert_eq!(
        value["materials"]["steel"]["pattern"]["color_a"],
        json!([0.5, 0.25, 0.75, 1.0])
    );
    assert_eq!(
        value["materials"]["steel"]["pattern"]["color_b"],
        json!([0.125, 0.25, 0.5, 1.0])
    );
    assert_eq!(value["materials"]["steel"]["pattern"]["scale"], 6);
    // Other material fields are untouched by a pattern edit.
    assert_eq!(store.scene().materials["steel"].metallic, 0.9);
    assert_eq!(store.scene().materials["steel"].base_color, [0.6, 0.65, 0.7, 1.0]);

    // Minimal pattern: kind is required; colours and scale take Pattern defaults.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"stripes"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(PatternKind::Stripes, DEFAULT_A, DEFAULT_B, 8))
    );

    // Every kind round-trips.
    for (name, expected) in [
        ("checker", PatternKind::Checker),
        ("stripes", PatternKind::Stripes),
        ("grid", PatternKind::Grid),
        ("dots", PatternKind::Dots),
    ] {
        let mut store = scene_store();
        store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":"materials.steel.pattern","value":{"kind": name}}
            ]})))
            .unwrap();
        assert_eq!(
            store.scene().materials["steel"].pattern.as_ref().unwrap().kind,
            expected,
            "kind {name}"
        );
        assert!(store.scene().validate().is_empty());
    }

    // null clears the pattern; the key is omitted from the wire format again.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert!(serde_json::to_value(store.scene()).unwrap()["materials"]["steel"]
        .get("pattern")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // null on an absent pattern is an idempotent no-op commit.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(store.scene().materials["steel"].pattern, None);

    // Clear then rebuild with a whole pattern object.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"dots","scale":12}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 8);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(PatternKind::Dots, DEFAULT_A, DEFAULT_B, 12))
    );

    // `{}` is invalid for a whole pattern: `kind` is required (not defaulted).
    let mut store = scene_store();
    for (value, expected_path) in [
        (json!({}), "materials.steel.pattern"),
        (json!([]), "materials.steel.pattern"),
        (json!({"kind":"plaid"}), "materials.steel.pattern"),
        (json!({"kind":"checker","typo":1}), "materials.steel.pattern"),
        (json!({"kind":"checker","scale":"8"}), "materials.steel.pattern"),
        (json!({"kind":"checker","color_a":[1.0,0.0,0.0]}), "materials.steel.pattern"),
    ] {
        let err = store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":"materials.steel.pattern","value":value.clone()}
            ]})))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "value {value}");
        assert_eq!(err.path.as_deref(), Some(expected_path), "value {value}");
        assert_eq!(err.op_index, Some(0), "value {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "value {value}: {}",
            err.message
        );
        assert_eq!(store.scene(), &original(), "value {value} must not mutate");
        assert_eq!(store.revision(), 3);
        assert!(!store.can_undo());
    }

    // `pattern` is only addressable on an existing material.
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.gold.pattern","value":{"kind":"checker"}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.path.as_deref(), Some("materials.gold.pattern"));
    assert!(err.hint.as_deref().unwrap().contains("materials"));
}

#[test]
fn pattern_subfields_materialize_default_pattern_and_edit_fields() {
    // A child path on a material without a pattern materializes
    // Pattern::default() (checker, default colours, scale 8) first.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.kind","value":"stripes"}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(PatternKind::Stripes, DEFAULT_A, DEFAULT_B, 8))
    );
    assert!(store.scene().validate().is_empty());

    // Color array element on an absent pattern.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.color_a.0","value":0.25}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(
            PatternKind::Checker,
            [0.25, 0.9, 0.82, 1.0],
            DEFAULT_B,
            8
        ))
    );

    // color_b element and scale.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.color_b.3","value":0.5},
            {"op":"set","path":"materials.steel.pattern.scale","value":16}
        ]})))
        .unwrap();
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(
            PatternKind::Checker,
            DEFAULT_A,
            [0.08, 0.09, 0.12, 0.5],
            16
        ))
    );

    // Whole-array replacements for both colours, scale bound 2, and kind.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.color_a","value":[0.1, 0.2, 0.3, 1.0]},
            {"op":"set","path":"materials.steel.pattern.color_b","value":[0.4, 0.5, 0.6, 1.0]},
            {"op":"set","path":"materials.steel.pattern.scale","value":2},
            {"op":"set","path":"materials.steel.pattern.kind","value":"dots"}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(
            PatternKind::Dots,
            [0.1, 0.2, 0.3, 1.0],
            [0.4, 0.5, 0.6, 1.0],
            2
        ))
    );
    assert!(store.scene().validate().is_empty());

    // Upper scale bound and colour bounds 0.0/1.0 are valid.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":64},
            {"op":"set","path":"materials.steel.pattern.color_a.0","value":0.0},
            {"op":"set","path":"materials.steel.pattern.color_b.1","value":1.0}
        ]})))
        .unwrap();
    let current = store.scene().materials["steel"].pattern.as_ref().unwrap();
    assert_eq!(current.scale, 64);
    assert_eq!(current.color_a[0], 0.0);
    assert_eq!(current.color_b[1], 1.0);
    assert!(store.scene().validate().is_empty());

    // Clear the pattern, then rebuild it through a child path again.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":null}
        ]})))
        .unwrap();
    assert_eq!(store.scene().materials["steel"].pattern, None);
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":32}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(PatternKind::Checker, DEFAULT_A, DEFAULT_B, 32))
    );
}

#[test]
fn pattern_type_errors_are_deserialize_errors() {
    let bad_types: &[(&str, Value)] = &[
        ("materials.steel.pattern", json!("checker")),
        ("materials.steel.pattern", json!(5)),
        ("materials.steel.pattern.kind", json!(1)),
        ("materials.steel.pattern.kind", json!(null)),
        ("materials.steel.pattern.kind", json!("plaid")),
        ("materials.steel.pattern.scale", json!("16")),
        ("materials.steel.pattern.scale", json!(-1)),
        ("materials.steel.pattern.scale", json!(1.5)),
        ("materials.steel.pattern.scale", json!(null)),
        ("materials.steel.pattern.color_a", json!([1.0, 0.0, 0.0])),
        ("materials.steel.pattern.color_a", json!(null)),
        ("materials.steel.pattern.color_a.0", json!(null)),
        ("materials.steel.pattern.color_a.0", json!("red")),
        ("materials.steel.pattern.color_b.1", json!([])),
        ("materials.steel.pattern.color_b", json!("red")),
    ];
    for (path, value) in bad_types {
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
fn pattern_unknown_and_out_of_bounds_paths_are_path_not_found() {
    // Note: `color_a = [1.0, 0.0, 0.0]`/`.3` bounds are type/validation issues;
    // here we only cover paths that do not exist in the schema.
    let bad_paths = [
        "materials.steel.pattern.typo",
        "materials.steel.pattern.kind.x",
        "materials.steel.pattern.scale.0",
        "materials.steel.pattern.color_a.4",
        "materials.steel.pattern.color_a.x",
        "materials.steel.pattern.color_a.0.x",
        "materials.steel.pattern.color_b.4",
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
        assert_eq!(store.revision(), 3);
    }
}

// ---------------------------------------------------------------------------
// materials.<id>.unlit
// ---------------------------------------------------------------------------

#[test]
fn unlit_toggle_whole_material_and_type_errors() {
    let mut store = scene_store();
    assert!(!store.scene().materials["steel"].unlit);

    // Setting unlit true adds `"unlit": true` on the wire.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.unlit","value":true}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert!(store.scene().materials["steel"].unlit);
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["materials"]["steel"]["unlit"],
        true
    );
    assert!(store.scene().validate().is_empty());

    // Setting it back to false omits the key again (default false).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.unlit","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert!(!store.scene().materials["steel"].unlit);
    assert!(serde_json::to_value(store.scene()).unwrap()["materials"]["steel"]
        .get("unlit")
        .is_none());

    // Setting false on an already-false (omitted) field is a no-op commit.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.unlit","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(!store.scene().materials["steel"].unlit);

    // Whole material replacement can set pattern + unlit together; omitted
    // fields take Material defaults.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel","value":{
                "unlit": true,
                "pattern": {"kind":"grid","scale":4}
            }}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    let material = &store.scene().materials["steel"];
    assert!(material.unlit);
    assert_eq!(
        material.pattern,
        Some(pattern(PatternKind::Grid, DEFAULT_A, DEFAULT_B, 4))
    );
    assert_eq!(material.base_color, [0.8, 0.8, 0.8, 1.0]);
    assert_eq!(material.metallic, 0.0);
    assert_eq!(material.roughness, 0.5);
    assert_eq!(material.emissive, [0.0, 0.0, 0.0]);
    assert!(store.scene().validate().is_empty());

    // Type errors and unknown paths for unlit.
    let mut store = scene_store();
    for value in [json!("yes"), json!(1), json!(null), json!([]), json!({})] {
        let err = store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":"materials.steel.unlit","value":value.clone()}
            ]})))
            .unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "value {value}");
        assert_eq!(err.path.as_deref(), Some("materials.steel.unlit"));
        assert_eq!(err.op_index, Some(0));
        assert_eq!(store.scene(), &original(), "value {value} must not mutate");
    }
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.unlit.0","value":true}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.path.as_deref(), Some("materials.steel.unlit.0"));
}

// ---------------------------------------------------------------------------
// set_material typed op: optional pattern/unlit
// ---------------------------------------------------------------------------

#[test]
fn set_material_typed_op_supports_pattern_and_unlit() {
    // pattern only: other material fields stay untouched.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","pattern":{"kind":"dots","scale":12}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    let material = &store.scene().materials["steel"];
    assert_eq!(
        material.pattern,
        Some(pattern(PatternKind::Dots, DEFAULT_A, DEFAULT_B, 12))
    );
    assert_eq!(material.base_color, [0.6, 0.65, 0.7, 1.0]);
    assert_eq!(material.metallic, 0.9);
    assert_eq!(material.roughness, 0.25);
    assert!(!material.unlit);
    assert!(store.scene().validate().is_empty());

    // unlit only: pattern stays unchanged.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","unlit":true}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    let material = &store.scene().materials["steel"];
    assert!(material.unlit);
    assert_eq!(
        material.pattern,
        Some(pattern(PatternKind::Dots, DEFAULT_A, DEFAULT_B, 12))
    );

    // Combined with existing fields; explicit unlit:false turns it off.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","base_color":[1.0,1.0,1.0,1.0],"metallic":0.0,"unlit":false,"pattern":{"kind":"checker"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    let material = &store.scene().materials["steel"];
    assert_eq!(material.base_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(material.metallic, 0.0);
    assert!(!material.unlit);
    assert_eq!(
        material.pattern,
        Some(pattern(PatternKind::Checker, DEFAULT_A, DEFAULT_B, 8))
    );

    // `pattern: null` is treated as "not provided" by the typed op (serde
    // Option); clearing uses `set materials.<id>.pattern = null`.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","pattern":null}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("materials.steel"));
    // With another field present, a null pattern is simply ignored.
    store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","pattern":null,"unlit":true}
        ]})))
        .unwrap();
    assert!(store.scene().materials["steel"].unlit);
    assert_eq!(store.scene().materials["steel"].pattern, None);

    // No fields at all -> C_NO_CHANGES (message mentions the new fields too).
    let err = store
        .apply(&batch(json!({"ops": [{"op":"set_material","material":"steel"}]})))
        .unwrap_err();
    assert_eq!(err.code, code::NO_CHANGES);
    assert_eq!(err.path.as_deref(), Some("materials.steel"));
    assert!(err
        .message
        .contains("base_color, metallic, roughness, emissive, pattern, unlit"));

    // Missing material: C_MISSING (even when only the new fields are given).
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"gold","pattern":{"kind":"checker"}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::MISSING);
    assert_eq!(err.path.as_deref(), Some("materials.gold"));

    // Invalid pattern shapes are rejected at batch parse time (C_PARSE) before
    // any op runs: unknown kind, unknown field, wrong type.
    for input in [
        r#"{"ops":[{"op":"set_material","material":"steel","pattern":{"kind":"plaid"}}]}"#,
        r#"{"ops":[{"op":"set_material","material":"steel","pattern":{"kind":"checker","typo":1}}]}"#,
        r#"{"ops":[{"op":"set_material","material":"steel","pattern":[]}]}"#,
        r#"{"ops":[{"op":"set_material","material":"steel","unlit":"yes"}]}"#,
    ] {
        let err = CommandBatch::parse(input).unwrap_err();
        assert_eq!(err.code, code::PARSE, "input {input}");
        assert_eq!(err.path.as_deref().unwrap_or_default().starts_with("line "), true, "input {input}");
        assert!(err.message.contains("command batch JSON is invalid"), "input {input}");
    }
}

// ---------------------------------------------------------------------------
// New primitives
// ---------------------------------------------------------------------------

#[test]
fn new_primitives_work_through_set_and_spawn() {
    // `set entities.<id>.mesh.primitive` accepts every new variant.
    for (name, expected) in [
        ("cylinder", Primitive::Cylinder),
        ("cone", Primitive::Cone),
        ("torus", Primitive::Torus),
        ("capsule", Primitive::Capsule),
    ] {
        let mut store = scene_store();
        let outcome = store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":"entities.hero.mesh.primitive","value":name}
            ]})))
            .unwrap();
        assert_eq!(outcome.revision, 4, "primitive {name}");
        assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
        assert_eq!(
            store.scene().entities["hero"].mesh.as_ref().unwrap().primitive,
            expected,
            "primitive {name}"
        );
        assert!(store.scene().validate().is_empty(), "primitive {name}");
        assert_eq!(
            serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]["mesh"]["primitive"],
            name
        );
    }

    // Old variants still work too.
    for name in ["cube", "sphere", "plane"] {
        let mut store = scene_store();
        store
            .apply(&batch(json!({"ops": [
                {"op":"set","path":"entities.hero.mesh.primitive","value":name}
            ]})))
            .unwrap();
        assert!(store.scene().validate().is_empty(), "primitive {name}");
    }

    // Unknown primitive through `set` -> C_DESERIALIZE, rollback.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.mesh.primitive","value":"pyramid"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(err.path.as_deref(), Some("entities.hero.mesh.primitive"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(store.scene(), &original());
    assert_eq!(store.revision(), 3);

    // spawn with the new primitives.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"spawn","id":"pillar","entity":{"mesh":{"primitive":"cylinder","material":"steel"}}},
            {"op":"spawn","id":"cone_tree","entity":{"mesh":{"primitive":"cone","material":"steel"}}},
            {"op":"spawn","id":"ring","entity":{"mesh":{"primitive":"torus","material":"steel"}}},
            {"op":"spawn","id":"pill","entity":{"mesh":{"primitive":"capsule","material":"steel"}}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 4);
    let scene = store.scene();
    assert_eq!(scene.entities["pillar"].mesh.as_ref().unwrap().primitive, Primitive::Cylinder);
    assert_eq!(scene.entities["cone_tree"].mesh.as_ref().unwrap().primitive, Primitive::Cone);
    assert_eq!(scene.entities["ring"].mesh.as_ref().unwrap().primitive, Primitive::Torus);
    assert_eq!(scene.entities["pill"].mesh.as_ref().unwrap().primitive, Primitive::Capsule);
    assert!(scene.validate().is_empty());

    // spawn with an unknown primitive is a batch parse error (C_PARSE).
    let err = CommandBatch::parse(
        r#"{"ops":[{"op":"spawn","id":"bad","entity":{"mesh":{"primitive":"pyramid","material":"steel"}}}]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, code::PARSE);
    assert!(err.message.contains("unknown variant") || err.message.contains("pyramid"));
}

// ---------------------------------------------------------------------------
// Invalid pattern values: E008 + rollback + op attribution
// ---------------------------------------------------------------------------

#[test]
fn pattern_invalid_values_roll_back_with_e008_and_op_attribution() {
    // (command path or set_material op, expected SceneError path, message part)
    let set_cases: &[(&str, Value, &str, &str)] = &[
        (
            "materials.steel.pattern.scale",
            json!(1),
            "materials.steel.pattern.scale",
            "2..=64",
        ),
        (
            "materials.steel.pattern.scale",
            json!(0),
            "materials.steel.pattern.scale",
            "2..=64",
        ),
        (
            "materials.steel.pattern.scale",
            json!(65),
            "materials.steel.pattern.scale",
            "2..=64",
        ),
        (
            "materials.steel.pattern.color_a.0",
            json!(2.0),
            "materials.steel.pattern.color_a[0]",
            "pattern.color_a",
        ),
        (
            "materials.steel.pattern.color_a.1",
            json!(-0.1),
            "materials.steel.pattern.color_a[1]",
            "pattern.color_a",
        ),
        (
            "materials.steel.pattern.color_b.2",
            json!(1.5),
            "materials.steel.pattern.color_b[2]",
            "pattern.color_b",
        ),
        (
            "materials.steel.pattern.color_b.3",
            json!(1.0e39_f64),
            "materials.steel.pattern.color_b[3]",
            "finite",
        ),
        (
            "materials.steel.pattern",
            json!({"kind":"checker","color_a":[2.0,0.0,0.0,1.0],"color_b":[0.0,0.0,0.0,1.0],"scale":8}),
            "materials.steel.pattern.color_a[0]",
            "pattern.color_a",
        ),
        (
            "materials.steel.pattern",
            json!({"kind":"checker","scale":1}),
            "materials.steel.pattern.scale",
            "2..=64",
        ),
        (
            "materials.steel",
            json!({"pattern":{"kind":"dots","scale":100}}),
            "materials.steel.pattern.scale",
            "2..=64",
        ),
    ];
    for (path, value, expected_path, message_part) in set_cases {
        let mut store = scene_store();
        let err = store
            .apply(&batch(json!({"ops": [{"op":"set","path":path,"value":value.clone()}]})))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "path {path}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "path {path}: {details:?}");
        assert_eq!(details[0].code, error_code::MATERIAL, "path {path}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "path {path}");
        assert!(
            details[0].message.contains(message_part),
            "path {path}: {}",
            details[0].message
        );
        // Atomic rollback: no pattern was committed.
        assert_eq!(store.scene(), &original(), "path {path}");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
    }

    // Invalid pattern through the typed `set_material` op as well.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","pattern":{"kind":"dots","scale":1}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.scale"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, error_code::MATERIAL);
    assert_eq!(details[0].path.as_deref(), Some("materials.steel.pattern.scale"));
    assert_eq!(store.scene(), &original());

    // Whole pattern with several invalid fields: all errors are reported in
    // validation order (color_a, color_b, scale) and the surfaced one is
    // attributed to the op.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{
                "kind":"checker",
                "color_a":[2.0, 0.5, 0.5, 1.0],
                "color_b":[0.5, -0.1, 0.5, 1.5],
                "scale":1
            }}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.color_a[0]"));
    let details = details_errors(&err);
    let paths: Vec<&str> = details.iter().filter_map(|e| e.path.as_deref()).collect();
    assert_eq!(
        paths,
        vec![
            "materials.steel.pattern.color_a[0]",
            "materials.steel.pattern.color_b[1]",
            "materials.steel.pattern.color_b[3]",
            "materials.steel.pattern.scale",
        ]
    );
    assert!(details.iter().all(|e| e.code == error_code::MATERIAL));
    assert_eq!(store.scene(), &original());
}

#[test]
fn pattern_validation_attribution_across_ops() {
    // (a) Valid scale then invalid scale -> attributed to op 1.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":8},
            {"op":"set","path":"materials.steel.pattern.scale","value":1}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.scale"));
    assert_eq!(store.scene(), &original());

    // (b) Invalid pattern first, then an unrelated valid material edit: the
    // pattern error existed before the last op and is attributed to op 0.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":1},
            {"op":"set","path":"materials.steel.base_color","value":[0.5, 0.5, 0.5, 1.0]}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.scale"));
    assert_eq!(store.scene(), &original());

    // (c) The same out-of-range colour is rewritten with another invalid value:
    // same path/message, so attribution relies on the changed value at the
    // error path -> the most recent op (1) is blamed.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.color_a.0","value":2.0},
            {"op":"set","path":"materials.steel.pattern.color_a.0","value":3.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.color_a[0]"));
    assert_eq!(store.scene(), &original());

    // (d) Out-of-range scale rewritten with another out-of-range scale: the
    // message includes the value ("got 1" vs "got 100"), so the error is
    // re-introduced by op 1.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":1},
            {"op":"set","path":"materials.steel.pattern.scale","value":100}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    let details = details_errors(&err);
    assert!(details[0].message.contains("got 100"), "{:?}", details[0].message);
    assert_eq!(store.scene(), &original());

    // (e) Two independent invalid ops: base_color is validated before pattern,
    // so the base_color error is surfaced and attributed to op 0; details keeps
    // both errors in validation order.
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color","value":[2.0, 0.0, 0.0, 1.0]},
            {"op":"set","path":"materials.steel.pattern.scale","value":1}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color[0]"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].path.as_deref(), Some("materials.steel.base_color[0]"));
    assert_eq!(details[1].path.as_deref(), Some("materials.steel.pattern.scale"));
    assert_eq!(store.scene(), &original());

    // (f) An invalid intermediate pattern fixed by a later op is allowed:
    // only the final state is validated.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.scale","value":1},
            {"op":"set","path":"materials.steel.pattern.scale","value":8}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(
        store.scene().materials["steel"].pattern,
        Some(pattern(PatternKind::Checker, DEFAULT_A, DEFAULT_B, 8))
    );
    assert!(store.scene().validate().is_empty());

    // (g) An invalid pattern introduced and then cleared in the same batch is
    // valid as well: the final state has no pattern (so no material change).
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker","scale":1}},
            {"op":"set","path":"materials.steel.pattern","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(store.scene().validate().is_empty());

    // (h) The typed `set_material` invalid pattern after a valid op is
    // attributed to the set_material op (index 1).
    let mut store = scene_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color","value":[0.5, 0.5, 0.5, 1.0]},
            {"op":"set_material","material":"steel","pattern":{"kind":"dots","scale":1}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.pattern.scale"));
    assert_eq!(store.scene(), &original());
}

// ---------------------------------------------------------------------------
// Strict scene JSON through the command layer
// ---------------------------------------------------------------------------

#[test]
fn scene_store_from_json_str_rejects_positional_structs_and_duplicate_keys() {
    // `SceneStore::from_json_str` maps the single E000 scene error to C_PARSE
    // and preserves the JSON path chosen by the strict parser.
    let cases: &[(&str, &str, &str)] = &[
        // (document, expected error path, expected message fragment)
        ("[]", "$", "found an array"),
        ("[1, 7]", "$", "found an array"),
        (r#"{"settings": []}"#, "settings", "found an array"),
        (
            r#"{"settings": [640, 360, [0.0, 0.0, 0.0], "camera"]}"#,
            "settings",
            "found an array",
        ),
        (r#"{"entities": []}"#, "entities", "found an array"),
        (r#"{"materials": []}"#, "materials", "found an array"),
        (
            r#"{"entities": {"hero": []}}"#,
            "entities.hero",
            "found an array",
        ),
        (
            r#"{"entities": {"hero": {"transform": []}}}"#,
            "entities.hero.transform",
            "found an array",
        ),
        (
            r#"{"entities": {"hero": {"motion": []}}}"#,
            "entities.hero.motion",
            "found an array",
        ),
        (r#"{"runtime": []}"#, "runtime", "found an array"),
        (
            r#"{"materials": {"steel": []}}"#,
            "materials.steel",
            "found an array",
        ),
        (
            r#"{"materials": {"steel": {"pattern": []}}}"#,
            "materials.steel.pattern",
            "found an array",
        ),
        // Duplicate object keys (entity/material ids, struct fields, containers).
        (
            r#"{"entities": {"a": {"name": "first"}, "a": {"name": "second"}}}"#,
            "entities.a",
            "duplicate object key `a`",
        ),
        (
            r#"{"materials": {"m": {"metallic": 0.0}, "m": {"metallic": 0.5}}}"#,
            "materials.m",
            "duplicate object key `m`",
        ),
        (
            r#"{"settings": {"width": 640, "width": 1280}}"#,
            "settings.width",
            "duplicate object key `width`",
        ),
        (
            r#"{"runtime": {"fps": 8, "fps": 12}}"#,
            "runtime.fps",
            "duplicate object key `fps`",
        ),
        (
            r#"{"materials": {"m": {"pattern": {"kind": "checker", "kind": "dots"}}}}"#,
            "materials.m.pattern.kind",
            "duplicate object key `kind`",
        ),
        (
            r#"{"entities": {}, "entities": {}}"#,
            "entities",
            "duplicate object key `entities`",
        ),
        // Duplicate keys win over semantic validation: the duplicated invalid
        // id is a duplicate E000 instead of E002.
        (
            r#"{"entities": {"bad.id": {}, "bad.id": {}}}"#,
            "entities.bad.id",
            "duplicate object key `bad.id`",
        ),
    ];
    for (doc, expected_path, message_part) in cases {
        let err = SceneStore::from_json_str(doc).unwrap_err();
        assert_eq!(err.code, code::PARSE, "doc {doc}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "doc {doc}: {err}");
        assert!(
            err.message.starts_with("[E000]"),
            "doc {doc}: {}",
            err.message
        );
        assert!(
            err.message.contains(message_part),
            "doc {doc}: {}",
            err.message
        );
        assert!(err.op_index.is_none(), "doc {doc}");
        assert!(
            err.hint.as_deref().is_some_and(|hint| !hint.is_empty()),
            "doc {doc}"
        );
        // E000 details preserve the scene error (path + code).
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "doc {doc}");
        assert_eq!(details[0].code, error_code::PARSE, "doc {doc}");
        assert_eq!(details[0].path.as_deref(), Some(*expected_path), "doc {doc}");
    }

    // Valid documents still load, including real array fields and new visuals.
    let store = SceneStore::from_json_str(
        r#"{
            "version": 1,
            "revision": 3,
            "settings": {"width": 640, "height": 360, "clear_color": [0.1, 0.2, 0.3], "active_camera": "cam"},
            "runtime": {"fps": 8, "duration_s": 2.0, "loop": true},
            "entities": {
                "cam": {"camera": {"fov_deg": 60.0}},
                "hero": {
                    "tags": ["a", "b"],
                    "transform": {"translation": [1.0, 2.0, 3.0], "rotation_euler_deg": [0.0, 45.0, 0.0], "scale": [1.0, 2.0, 1.0]},
                    "mesh": {"primitive": "capsule", "material": "m"},
                    "motion": {"spin_deg_per_s": [0.0, 90.0, 0.0], "orbit": {"center": [1.0, 0.0, 2.0], "speed_deg_per_s": 30.0}}
                }
            },
            "materials": {"m": {"pattern": {"kind": "checker", "color_a": [1.0, 0.0, 0.0, 1.0], "color_b": [0.0, 0.0, 1.0, 1.0], "scale": 8}, "unlit": true}}
        }"#,
    )
    .unwrap();
    assert_eq!(store.revision(), 3);
    assert_eq!(
        store.scene().entities["hero"].mesh.as_ref().unwrap().primitive,
        Primitive::Capsule
    );
    assert!(store.scene().materials["m"].pattern.is_some());
    assert!(store.scene().materials["m"].unlit);
    assert!(store.scene().validate().is_empty());
    // Serialize -> strict parse round-trips.
    let again = SceneStore::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(again.scene(), store.scene());
}

#[test]
fn diff_and_roundtrip_for_pattern_and_unlit() {
    let mut store = scene_store();

    // Adding a pattern reports only the material change.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"stripes","scale":8}}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert!(outcome.changed.changed_entities.is_empty());
    assert!(!outcome.changed.settings_changed);
    assert!(!outcome.changed.runtime_changed);

    // Same pattern again: a no-op content commit (revision advances).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"stripes","scale":8}}
        ]})))
        .unwrap();
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(outcome.revision, 5);

    // Changing a colour is a material change; unlit too.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern.color_a.0","value":0.0},
            {"op":"set","path":"materials.steel.unlit","value":true}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert!(!outcome.changed.changed_entities.contains(&"hero".to_string()));

    // Canonical JSON round-trips through the strict parser and keeps the key
    // names (`pattern`, `kind`, `color_a`, `unlit`; `cast_shadow`, etc.).
    let text = store.scene().to_json_string_pretty();
    let reparsed = Scene::from_json_str(&text).unwrap();
    assert_eq!(reparsed, *store.scene());
    let value: Value = serde_json::from_str(&text).unwrap();
    // f32 colours serialize as f64 (e.g. 0.9_f32 -> 0.8999999761581421), so
    // compare through the typed Pattern instead of raw JSON number equality.
    let wire_pattern: Pattern =
        serde_json::from_value(value["materials"]["steel"]["pattern"].clone()).unwrap();
    assert_eq!(
        wire_pattern,
        pattern(
            PatternKind::Stripes,
            [0.0, 0.9, 0.82, 1.0],
            DEFAULT_B,
            8
        )
    );
    assert_eq!(value["materials"]["steel"]["pattern"]["kind"], "stripes");
    assert_eq!(value["materials"]["steel"]["pattern"]["scale"], 8);
    assert_eq!(value["materials"]["steel"]["unlit"], true);

    // Clearing pattern + unlit returns the material to the pre-extension JSON
    // (no pattern/unlit keys) and reports the material change.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":null},
            {"op":"set","path":"materials.steel.unlit","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    let value = serde_json::to_value(store.scene()).unwrap();
    assert!(value["materials"]["steel"].get("pattern").is_none());
    assert!(value["materials"]["steel"].get("unlit").is_none());
    assert!(store.scene().validate().is_empty());
}
