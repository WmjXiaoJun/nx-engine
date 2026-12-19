//! Schema-aware `set` coverage for the five Scene material image texture
//! fields (RFC-0011):
//!
//! * `materials.<id>.{base_color_texture, metallic_roughness_texture,
//!   normal_texture, occlusion_texture, emissive_texture}` are optional scalar
//!   fields (`Option<String>`): absent fields can be created directly, values
//!   replaced, and `null` clears (the key is omitted from the serialized
//!   scene again);
//! * invalid paths fail final validation with `E013` at
//!   `materials.<id>.<field>`; `pattern` + `base_color_texture` fails with
//!   `E008` at `materials.<id>.base_color_texture`; both roll back atomically
//!   and are attributed to the op that introduced the failing state;
//! * strict JSON typing (`null` allowed; non-string -> `C_DESERIALIZE`, unknown
//!   sub-paths -> `C_PATH_NOT_FOUND`);
//! * whole `materials` map / whole material / `set_material` semantics and
//!   prompt-independent batch behavior are preserved; `spawn` works with
//!   textured materials;
//! * undo/redo, dry run, failed-apply history, serialized round-trip.

use nx_commands::*;
use nx_scene::*;
use serde_json::{Value, json};

const VALID_A: &str = "assets/textures/nx/twin_telemetry_screen.png";
const VALID_B: &str = "assets/textures/nx/deck_panel.jpg";
const VALID_C: &str = "assets/textures/nx/deck_panel_normal.jpeg";
const VALID_GLOW: &str = "assets/textures/nx/screen_glow.png";

const TEXTURE_FIELDS: [&str; 5] = [
    "base_color_texture",
    "metallic_roughness_texture",
    "normal_texture",
    "occlusion_texture",
    "emissive_texture",
];

/// Base scene: revision 3; `steel` and `glass` have no texture or pattern
/// fields yet, `hero` uses `steel` through a primitive mesh.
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
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0] }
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

fn assert_roundtrip(scene: &Scene) {
    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(&again, scene);
}

fn texture_field(scene: &Scene, material: &str, field: &str) -> Option<String> {
    let material = &scene.materials[material];
    match field {
        "base_color_texture" => material.base_color_texture.clone(),
        "metallic_roughness_texture" => material.metallic_roughness_texture.clone(),
        "normal_texture" => material.normal_texture.clone(),
        "occlusion_texture" => material.occlusion_texture.clone(),
        "emissive_texture" => material.emissive_texture.clone(),
        _ => panic!("unknown texture field {field}"),
    }
}

fn wire_has(store: &SceneStore, material: &str, field: &str) -> bool {
    let wire = serde_json::to_value(store.scene()).unwrap();
    wire["materials"][material].get(field).is_some()
}

/// The four non-base texture fields, as (field, path) pairs.
fn non_base_textures() -> [(&'static str, &'static str); 4] {
    [
        ("metallic_roughness_texture", "assets/textures/nx/all_mr.jpg"),
        ("normal_texture", "assets/textures/nx/all_normal.jpeg"),
        ("occlusion_texture", "assets/textures/nx/all_ao.png"),
        ("emissive_texture", "assets/textures/nx/all_emissive.png"),
    ]
}

// ---------------------------------------------------------------------------
// set / replace / clear on absent OptionalScalar fields
// ---------------------------------------------------------------------------

#[test]
fn texture_fields_set_replace_clear_and_omit_absent() {
    for (index, field) in TEXTURE_FIELDS.iter().enumerate() {
        let mut store = scene_store();
        let path = format!("materials.steel.{field}");
        let first = format!("assets/textures/nx/layer_{index}.png");
        let second = format!("assets/textures/nx/layer_{index}_alt.jpeg");

        // Absent field is omitted from the old scene.
        assert_eq!(texture_field(store.scene(), "steel", field), None);
        assert!(!wire_has(&store, "steel", field), "{field}");

        // Create the absent field with a valid path.
        let outcome = store.apply(&set_batch(&path, json!(first))).unwrap();
        assert_eq!(outcome.revision, 4, "{field}");
        assert_eq!(outcome.generation, 1, "{field}");
        assert_eq!(outcome.applied_ops, 1, "{field}");
        assert_eq!(
            outcome.changed.changed_materials,
            vec!["steel".to_string()],
            "{field}"
        );
        assert!(outcome.changed.added_materials.is_empty(), "{field}");
        assert!(outcome.changed.changed_entities.is_empty(), "{field}");
        assert_eq!(
            texture_field(store.scene(), "steel", field).as_deref(),
            Some(first.as_str()),
            "{field}"
        );
        // No other texture field was touched.
        for other in TEXTURE_FIELDS {
            if other != *field {
                assert_eq!(texture_field(store.scene(), "steel", other), None, "{other}");
                assert!(!wire_has(&store, "steel", other), "{other}");
            }
        }
        let wire = serde_json::to_value(store.scene()).unwrap();
        assert_eq!(wire["materials"]["steel"][field], json!(first), "{field}");
        assert!(store.scene().validate().is_empty(), "{field}");
        assert_roundtrip(store.scene());

        // Replace with another valid path.
        let outcome = store.apply(&set_batch(&path, json!(second))).unwrap();
        assert_eq!(outcome.revision, 5, "{field}");
        assert_eq!(outcome.generation, 2, "{field}");
        assert_eq!(
            outcome.changed.changed_materials,
            vec!["steel".to_string()],
            "{field}"
        );
        assert_eq!(
            texture_field(store.scene(), "steel", field).as_deref(),
            Some(second.as_str()),
            "{field}"
        );
        assert!(store.scene().validate().is_empty(), "{field}");
        assert_roundtrip(store.scene());

        // `null` clears the field and omits it from the wire format again.
        let outcome = store.apply(&set_batch(&path, Value::Null)).unwrap();
        assert_eq!(outcome.revision, 6, "{field}");
        assert_eq!(outcome.generation, 3, "{field}");
        assert_eq!(
            outcome.changed.changed_materials,
            vec!["steel".to_string()],
            "{field}"
        );
        assert_eq!(texture_field(store.scene(), "steel", field), None, "{field}");
        assert!(!wire_has(&store, "steel", field), "{field}");
        assert!(store.scene().validate().is_empty(), "{field}");
        assert_roundtrip(store.scene());

        // Clearing an already-absent field is a no-op commit (still no key).
        let outcome = store.apply(&set_batch(&path, Value::Null)).unwrap();
        assert_eq!(outcome.revision, 7, "{field}");
        assert_eq!(outcome.generation, 4, "{field}");
        assert!(outcome.changed.changed_materials.is_empty(), "{field}");
        assert_eq!(texture_field(store.scene(), "steel", field), None, "{field}");
        assert!(!wire_has(&store, "steel", field), "{field}");
    }
}

#[test]
fn all_five_texture_fields_can_be_set_and_cleared_in_one_batch() {
    let mut store = scene_store();
    let mut ops = vec![json!({
        "op": "set",
        "path": "materials.steel.base_color_texture",
        "value": VALID_A
    })];
    for (field, path) in non_base_textures() {
        ops.push(json!({
            "op": "set",
            "path": format!("materials.steel.{field}"),
            "value": path
        }));
    }
    let outcome = store.apply(&batch(json!({"ops": ops}))).unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 5);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    let material = &store.scene().materials["steel"];
    assert_eq!(material.base_color_texture.as_deref(), Some(VALID_A));
    for (field, expected) in non_base_textures() {
        assert_eq!(texture_field(store.scene(), "steel", field).as_deref(), Some(expected), "{field}");
    }
    // Existing scalar fields are preserved by field-level sets.
    assert_eq!(material.base_color, [0.6, 0.65, 0.7, 1.0]);
    assert_eq!(material.metallic, 0.9);
    assert_eq!(material.roughness, 0.25);
    assert!(store.scene().validate().is_empty());
    let wire = serde_json::to_value(store.scene()).unwrap();
    for (field, expected) in non_base_textures() {
        assert_eq!(wire["materials"]["steel"][field], json!(expected), "{field}");
    }
    assert_eq!(wire["materials"]["steel"]["base_color_texture"], json!(VALID_A));
    assert_roundtrip(store.scene());
    let with_textures = store.scene().clone();

    // One batch clearing all five: every key disappears on the wire.
    let mut clear_ops = vec![json!({
        "op": "set",
        "path": "materials.steel.base_color_texture",
        "value": null
    })];
    for (field, _) in non_base_textures() {
        clear_ops.push(json!({
            "op": "set",
            "path": format!("materials.steel.{field}"),
            "value": null
        }));
    }
    let outcome = store.apply(&batch(json!({"ops": clear_ops}))).unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.applied_ops, 5);
    assert_ne!(store.scene(), &with_textures);
    let wire = serde_json::to_value(store.scene()).unwrap();
    for field in TEXTURE_FIELDS {
        assert!(wire["materials"]["steel"].get(field).is_none(), "{field}");
    }
    assert_eq!(store.scene().materials["steel"].base_color, [0.6, 0.65, 0.7, 1.0]);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

#[test]
fn whole_material_and_whole_materials_map_replacement_support_textures() {
    // Whole material replacement: omitted fields take Material defaults and
    // specified texture fields are kept; absent textures stay omitted.
    let mut store = scene_store();
    let outcome = store
        .apply(&set_batch(
            "materials.steel",
            json!({
                "base_color": [1.0, 1.0, 1.0, 1.0],
                "base_color_texture": VALID_A,
                "emissive_texture": VALID_GLOW,
                "normal_texture": VALID_C
            }),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    let material = &store.scene().materials["steel"];
    assert_eq!(material.base_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(material.metallic, 0.0);
    assert_eq!(material.roughness, 0.5);
    assert_eq!(material.emissive, [0.0, 0.0, 0.0]);
    assert_eq!(material.pattern, None);
    assert!(!material.unlit);
    assert_eq!(material.base_color_texture.as_deref(), Some(VALID_A));
    assert_eq!(material.emissive_texture.as_deref(), Some(VALID_GLOW));
    assert_eq!(material.normal_texture.as_deref(), Some(VALID_C));
    assert_eq!(material.metallic_roughness_texture, None);
    assert_eq!(material.occlusion_texture, None);
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert!(wire["materials"]["steel"]
        .get("metallic_roughness_texture")
        .is_none());
    assert!(wire["materials"]["steel"].get("occlusion_texture").is_none());
    assert!(wire["materials"]["steel"].get("pattern").is_none());
    assert!(!wire["materials"]["steel"]
        .as_object()
        .unwrap()
        .contains_key("unlit"));
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Replacing the whole material with only a texture resets earlier fields.
    store
        .apply(&set_batch(
            "materials.steel",
            json!({ "base_color_texture": VALID_B }),
        ))
        .unwrap();
    let material = &store.scene().materials["steel"];
    assert_eq!(material.base_color_texture.as_deref(), Some(VALID_B));
    assert_eq!(material.emissive_texture, None);
    assert_eq!(material.normal_texture, None);
    assert_eq!(material.base_color, [0.8, 0.8, 0.8, 1.0]);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Whole `materials` map: add a textured `tile` material, replace `steel`,
    // drop `glass`. `hero` still references the existing `steel`.
    let mut store = scene_store();
    let outcome = store
        .apply(&set_batch(
            "materials",
            json!({
                "steel": {
                    "base_color_texture": VALID_A,
                    "emissive_texture": VALID_GLOW
                },
                "tile": {
                    "base_color_texture": "assets/textures/nx/tile.png",
                    "metallic_roughness_texture": "assets/textures/nx/tile_mr.jpg",
                    "normal_texture": "assets/textures/nx/tile_normal.jpeg",
                    "occlusion_texture": "assets/textures/nx/tile_ao.png",
                    "roughness": 0.8
                }
            }),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.changed.removed_materials, vec!["glass".to_string()]);
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    assert_eq!(outcome.changed.added_materials, vec!["tile".to_string()]);
    assert!(outcome.changed.changed_entities.is_empty());
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert_eq!(
        store.scene().materials["tile"].normal_texture.as_deref(),
        Some("assets/textures/nx/tile_normal.jpeg")
    );
    assert!(store.scene().materials.get("glass").is_none());
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

// ---------------------------------------------------------------------------
// E013 path validation: rollback + attribution
// ---------------------------------------------------------------------------

#[test]
fn texture_set_invalid_path_rolls_back_with_e013_and_attribution() {
    // Every field, invalid path on the absent field.
    for field in TEXTURE_FIELDS {
        let mut store = scene_store();
        let before = store.scene().clone();
        let field_path = format!("materials.steel.{field}");
        let err = store
            .apply(&set_batch(&field_path, json!("textures/nx/missing.png")))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "{field}");
        assert_eq!(err.path.as_deref(), Some(field_path.as_str()), "{field}");
        assert_eq!(err.op_index, Some(0), "{field}");
        assert!(err.message.contains(field), "{field}: {}", err.message);
        assert!(err.message.contains("textures/nx/missing.png"), "{field}: {}", err.message);
        let hint = err.hint.as_deref().unwrap_or_default();
        assert!(hint.contains("assets/textures/nx/name.png"), "{field}: {hint}");
        assert!(hint.contains("240"), "{field}: {hint}");
        let details = details_errors(&err);
        assert_eq!(details.len(), 1, "{field}: {details:?}");
        assert_eq!(details[0].code, error_code::ASSET, "{field}");
        assert_eq!(details[0].code, "E013", "{field}");
        assert_eq!(details[0].path.as_deref(), Some(field_path.as_str()), "{field}");
        // Atomic rollback: content, revision, generation, history unchanged.
        assert_eq!(store.scene(), &before, "{field}");
        assert_eq!(store.revision(), 3, "{field}");
        assert_eq!(store.generation(), 0, "{field}");
        assert!(!store.can_undo(), "{field}");
        assert_eq!(store.undo_depth(), 0, "{field}");
    }

    // Invalid replacement of a committed valid path rolls back to that path.
    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    let committed = store.scene().clone();
    let err = store
        .apply(&set_batch(
            "materials.steel.base_color_texture",
            json!("assets/../escape.png"),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].code, "E013");
    assert_eq!(store.scene(), &committed);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );

    // Multi-op batch: only the invalid op is blamed, everything rolls back.
    let mut store = scene_store();
    let before = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A},
            {"op":"set","path":"materials.steel.normal_texture","value":"assets/normal.txt"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.normal_texture"));
    assert_eq!(details_errors(&err).len(), 1);
    assert_eq!(details_errors(&err)[0].code, "E013");
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);

    // Invalid path together with an existing pattern reports E013 + E008 at
    // the same base_color_texture path; the surfaced error is E013.
    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.pattern", json!({"kind":"checker"})))
        .unwrap();
    let patterned = store.scene().clone();
    let err = store
        .apply(&set_batch(
            "materials.steel.base_color_texture",
            json!("pattern/no.png"),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    let details = details_errors(&err);
    assert_eq!(
        details.iter().map(|e| e.code.as_str()).collect::<Vec<_>>(),
        vec!["E013", "E008"]
    );
    assert_eq!(store.scene(), &patterned);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
}

#[test]
fn pre_existing_texture_errors_are_not_misattributed() {
    // Scene from an unchecked store: `steel.base_color_texture` is invalid
    // before any batch.
    let mut invalid = scene_store().scene().clone();
    invalid
        .materials
        .get_mut("steel")
        .unwrap()
        .base_color_texture = Some("bad/no_prefix.png".to_string());
    assert_eq!(invalid.validate().len(), 1);

    let mut store = SceneStore::new(invalid.clone());
    // Unrelated op: the pre-existing E013 stays, and is not attributed.
    let err = store
        .apply(&set_batch("materials.glass.roughness", json!(0.3)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, None);
    assert_eq!(details_errors(&err)[0].code, "E013");
    assert_eq!(store.scene(), &invalid);
    assert_eq!(store.generation(), 0);

    // Rewriting the failing field with another invalid value attributes the
    // error to this op (the state behind the error path changed).
    let err = store
        .apply(&set_batch(
            "materials.steel.base_color_texture",
            json!("also_bad/no_prefix.png"),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E013");
    assert_eq!(store.generation(), 0);

    // Assigning a valid path repairs the pre-existing error and commits.
    let outcome = store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert!(store.scene().validate().is_empty());
}

// ---------------------------------------------------------------------------
// E008 pattern + base_color_texture conflict: rollback, attribution, resolve
// ---------------------------------------------------------------------------

#[test]
fn pattern_base_texture_conflict_rolls_back_with_e008_and_attribution() {
    let original = original();

    // 1) Setting base_color_texture on a material that already has a pattern.
    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.pattern", json!({"kind":"checker"})))
        .unwrap();
    let patterned = store.scene().clone();
    let err = store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::MATERIAL);
    assert_eq!(details[0].code, "E008");
    assert_eq!(
        details[0].path.as_deref(),
        Some("materials.steel.base_color_texture")
    );
    assert!(
        details[0].message.contains("pattern")
            && details[0].message.contains("base_color_texture")
            && details[0].message.contains("mutually exclusive"),
        "{}",
        details[0].message
    );
    assert!(
        details[0].hint.as_deref().unwrap_or_default().contains("null"),
        "{:?}",
        details[0].hint
    );
    assert_eq!(store.scene(), &patterned);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);

    // 2) Reverse direction: setting pattern on a material that already has a
    //    base_color_texture. Error is still reported at base_color_texture.
    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    let textured = store.scene().clone();
    let err = store
        .apply(&set_batch("materials.steel.pattern", json!({"kind":"stripes"})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &textured);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);

    // 3) Sub-path on an absent `pattern` materializes the default pattern
    //    first, which then conflicts with the existing base_color_texture;
    //    the write rolls back and the absent pattern stays absent.
    let err = store
        .apply(&set_batch("materials.steel.pattern.scale", json!(16)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &textured);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );

    // 4) Whole material, whole map and typed `set_material` all go through
    //    final validation and roll back with the same E008 path.
    let mut store = scene_store();
    let err = store
        .apply(&set_batch(
            "materials.steel",
            json!({
                "pattern": {"kind":"grid"},
                "base_color_texture": VALID_A
            }),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &original);

    let mut store = scene_store();
    let err = store
        .apply(&set_batch(
            "materials",
            json!({
                "steel": {"pattern": {"kind":"dots"}, "base_color_texture": VALID_A},
                "glass": {}
            }),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &original);

    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    let textured = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","pattern":{"kind":"checker"}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(0));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &textured);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_eq!(store.undo_depth(), 1);

    // 5) Multi-op attribution: whichever op introduces the second side of the
    //    conflict is blamed; the whole batch rolls back.
    let mut store = scene_store();
    let before = store.scene().clone();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A},
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker"}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(err.op_index, Some(1));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &before);
    assert_eq!(store.generation(), 0);

    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker"}},
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A},
            {"op":"set","path":"materials.steel.emissive_texture","value": VALID_GLOW}
        ]})))
        .unwrap_err();
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.generation(), 0);

    // A transient conflict inside a batch is allowed when the final state is
    // valid (validate final state only): set both, then clear the texture.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker"}},
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A},
            {"op":"set","path":"materials.steel.base_color_texture","value": null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 3);
    assert!(store.scene().materials["steel"].pattern.is_some());
    assert_eq!(store.scene().materials["steel"].base_color_texture, None);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // A transient-conflict batch in the other direction (clear pattern last).
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A},
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker"}},
            {"op":"set","path":"materials.steel.pattern","value": null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

#[test]
fn clearing_either_side_resolves_pattern_texture_conflict() {
    // Unchecked store with a pre-existing conflict: clearing either field is a
    // valid final state.
    let mut conflicting = scene_store().scene().clone();
    {
        let steel = conflicting.materials.get_mut("steel").unwrap();
        steel.pattern = Some(Pattern::default());
        steel.base_color_texture = Some(VALID_A.to_string());
    }
    let errors = conflicting.validate();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].code, "E008");
    assert_eq!(
        errors[0].path.as_deref(),
        Some("materials.steel.base_color_texture")
    );

    // Clear the texture: pattern remains, scene becomes valid.
    let mut store = SceneStore::new(conflicting.clone());
    let outcome = store
        .apply(&set_batch("materials.steel.base_color_texture", Value::Null))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(store.scene().materials["steel"].pattern, Some(Pattern::default()));
    assert_eq!(store.scene().materials["steel"].base_color_texture, None);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Clear the pattern: texture remains, scene becomes valid.
    let mut store = SceneStore::new(conflicting);
    let outcome = store
        .apply(&set_batch("materials.steel.pattern", Value::Null))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Normal flow: clear pattern then set base texture; and set base texture
    // then clear it then set pattern.
    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.pattern", json!({"kind":"checker"})))
        .unwrap();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":null},
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A}
        ]})))
        .unwrap();
    assert_eq!(store.scene().materials["steel"].pattern, None);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert!(store.scene().validate().is_empty());

    let mut store = scene_store();
    store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.base_color_texture","value":null},
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"grid"}}
        ]})))
        .unwrap();
    assert!(store.scene().materials["steel"].pattern.is_some());
    assert_eq!(store.scene().materials["steel"].base_color_texture, None);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

// ---------------------------------------------------------------------------
// set_material, whole-map, spawn and round-trip with textured materials
// ---------------------------------------------------------------------------

#[test]
fn set_material_and_spawn_preserve_textures_and_roundtrip() {
    let mut store = scene_store();

    // Replace the whole materials map: `steel` gets textures, a new textured
    // `tile` material is added, `glass` is dropped.
    store
        .apply(&set_batch(
            "materials",
            json!({
                "steel": {
                    "base_color_texture": VALID_A,
                    "emissive_texture": VALID_GLOW
                },
                "tile": {
                    "base_color_texture": "assets/textures/nx/tile.png",
                    "metallic_roughness_texture": "assets/textures/nx/tile_mr.jpg",
                    "normal_texture": "assets/textures/nx/tile_normal.jpeg",
                    "occlusion_texture": "assets/textures/nx/tile_ao.png",
                    "roughness": 0.8
                }
            }),
        ))
        .unwrap();

    // Typed `set_material` updates scalar/unlit fields and preserves textures.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"tile","base_color":[1.0,1.0,1.0,1.0],"metallic":0.2,"unlit":true}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.generation, 2);
    assert_eq!(outcome.changed.changed_materials, vec!["tile".to_string()]);
    let tile = &store.scene().materials["tile"];
    assert_eq!(tile.base_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(tile.metallic, 0.2);
    assert_eq!(tile.roughness, 0.8);
    assert!(tile.unlit);
    assert_eq!(tile.pattern, None);
    assert_eq!(
        tile.base_color_texture.as_deref(),
        Some("assets/textures/nx/tile.png")
    );
    assert_eq!(
        tile.metallic_roughness_texture.as_deref(),
        Some("assets/textures/nx/tile_mr.jpg")
    );
    assert_eq!(
        tile.normal_texture.as_deref(),
        Some("assets/textures/nx/tile_normal.jpeg")
    );
    assert_eq!(
        tile.occlusion_texture.as_deref(),
        Some("assets/textures/nx/tile_ao.png")
    );
    assert!(store.scene().validate().is_empty());

    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set_material","material":"steel","roughness":0.33}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    let steel = &store.scene().materials["steel"];
    assert_eq!(steel.roughness, 0.33);
    assert_eq!(steel.base_color_texture.as_deref(), Some(VALID_A));
    assert_eq!(steel.emissive_texture.as_deref(), Some(VALID_GLOW));
    assert_eq!(steel.metallic_roughness_texture, None);
    assert!(store.scene().validate().is_empty());

    // `spawn` an entity whose mesh uses the textured `tile` material.
    let outcome = store
        .apply(&batch(json!({"ops": [{
            "op": "spawn",
            "id": "screen",
            "entity": {
                "name": "Telemetry Screen",
                "mesh": {"primitive": "plane", "material": "tile"},
                "transform": {"translation": [0.0, 1.5, -0.5], "scale": [2.0, 1.0, 1.0]}
            }
        }]})))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_eq!(outcome.changed.added_entities, vec!["screen".to_string()]);
    assert!(outcome.changed.changed_materials.is_empty());
    let screen = &store.scene().entities["screen"];
    assert_eq!(
        screen.mesh.as_ref().unwrap().material,
        "tile"
    );
    assert_eq!(
        store.scene().materials["tile"]
            .base_color_texture
            .as_deref(),
        Some("assets/textures/nx/tile.png")
    );
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());

    // Serialized scene reloads into an equal store; texture fields survive.
    let json_text = store.scene().to_json_string_pretty();
    let reloaded = SceneStore::from_json_str(&json_text).unwrap();
    assert_eq!(reloaded.scene(), store.scene());
    let wire: Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(
        wire["materials"]["tile"]["normal_texture"],
        json!("assets/textures/nx/tile_normal.jpeg")
    );
    assert_eq!(
        wire["materials"]["steel"]["emissive_texture"],
        json!(VALID_GLOW)
    );
    // Non-texture defaults are still serialized as before old scenes did.
    assert_eq!(wire["materials"]["steel"]["base_color"], json!([0.8, 0.8, 0.8, 1.0]));
    assert_eq!(wire["materials"]["steel"]["metallic"], json!(0.0));
    assert_eq!(wire["materials"]["steel"]["emissive"], json!([0.0, 0.0, 0.0]));
    assert!(wire["materials"]["tile"].get("pattern").is_none());

    // A reloaded store accepts further field-level texture sets.
    let mut reloaded = reloaded;
    let outcome = reloaded
        .apply(&set_batch(
            "materials.tile.normal_texture",
            json!("assets/textures/nx/tile_v2.png"),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 8);
    assert_eq!(
        reloaded.scene().materials["tile"].normal_texture.as_deref(),
        Some("assets/textures/nx/tile_v2.png")
    );
    assert!(reloaded.scene().validate().is_empty());
    assert_roundtrip(reloaded.scene());

    // Whole material replacement resets unspecified fields and textures.
    store
        .apply(&set_batch(
            "materials.tile",
            json!({
                "base_color_texture": "assets/textures/nx/tile_v2.png",
                "unlit": true
            }),
        ))
        .unwrap();
    let tile = &store.scene().materials["tile"];
    assert_eq!(
        tile.base_color_texture.as_deref(),
        Some("assets/textures/nx/tile_v2.png")
    );
    assert_eq!(tile.metallic_roughness_texture, None);
    assert_eq!(tile.normal_texture, None);
    assert_eq!(tile.occlusion_texture, None);
    assert_eq!(tile.roughness, 0.5);
    assert!(tile.unlit);
    assert!(store.scene().validate().is_empty());
    assert_roundtrip(store.scene());
}

// ---------------------------------------------------------------------------
// strict types / unknown paths / whole-map types
// ---------------------------------------------------------------------------

#[test]
fn texture_set_strict_types_unknown_paths_and_whole_map_types() {
    let mut store = scene_store();
    let original = store.scene().clone();

    // Non-string, non-null values are C_DESERIALIZE at the exact field path and
    // leave the store (and history) untouched.
    for field in TEXTURE_FIELDS {
        let field_path = format!("materials.steel.{field}");
        for value in [
            json!(1),
            json!(1.5),
            json!(true),
            json!([]),
            json!(["assets/textures/nx/a.png"]),
            json!({}),
            json!({"path": VALID_A}),
        ] {
            let err = store
                .apply(&set_batch(&field_path, value.clone()))
                .unwrap_err();
            assert_eq!(err.code, code::DESERIALIZE, "{field} {value}");
            assert_eq!(err.path.as_deref(), Some(field_path.as_str()), "{field} {value}");
            assert_eq!(err.op_index, Some(0), "{field} {value}");
            assert_eq!(store.scene(), &original, "{field} {value}");
            assert_eq!(store.revision(), 3, "{field} {value}");
            assert_eq!(store.generation(), 0, "{field} {value}");
            assert!(!store.can_undo(), "{field} {value}");
        }
    }

    // `null` is allowed on an absent field and keeps it omitted.
    let mut store = scene_store();
    let outcome = store
        .apply(&set_batch(
            "materials.steel.normal_texture",
            Value::Null,
        ))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.changed_materials.is_empty());
    assert!(!wire_has(&store, "steel", "normal_texture"));

    // Unknown sub-paths, typos, pattern nesting and missing material entries
    // are C_PATH_NOT_FOUND.
    let before = store.scene().clone();
    for path in [
        "materials.steel.base_color_texture.0",
        "materials.steel.base_color_texture.png",
        "materials.steel.metallic_roughness_texture.length",
        "materials.steel.normal_texture.0",
        "materials.steel.occlusion_texture.path",
        "materials.steel.emissive_texture.foo",
        "materials.steel.base_color_textur",
        "materials.steel.baseColorTexture",
        "materials.steel.pattern.base_color_texture",
        "materials.gold.base_color_texture",
    ] {
        let err = store
            .apply(&set_batch(path, json!(VALID_A)))
            .unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "{path}");
        assert_eq!(err.path.as_deref(), Some(path), "{path}");
    }
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.undo_depth(), 1);

    // The path hint mentions the five texture fields; the missing-material
    // hint still points at replacing the whole materials object.
    let err = store
        .apply(&set_batch("materials.steel.base_color_textur", json!(VALID_A)))
        .unwrap_err();
    let hint = err.hint.as_deref().unwrap_or_default();
    assert!(hint.contains("base_color_texture"), "{hint}");
    assert!(hint.contains("normal_texture"), "{hint}");
    assert!(hint.contains("occlusion_texture"), "{hint}");
    let err = store
        .apply(&set_batch("materials.gold.base_color_texture", json!(VALID_A)))
        .unwrap_err();
    assert!(
        err.hint
            .as_deref()
            .unwrap_or_default()
            .contains("replacing the whole `materials` object"),
        "{:?}",
        err.hint
    );

    // Whole material / whole map wrong types are C_DESERIALIZE and roll back.
    let before = store.scene().clone();
    for (path, value) in [
        ("materials.steel", json!({"base_color_texture": 7})),
        ("materials.steel", json!({"base_color_texture": []})),
        ("materials.steel", json!({"emissive_texture": {}})),
        ("materials.steel", json!({"normal_texture": true})),
        ("materials.steel", json!("not an object")),
        ("materials", json!({"steel": {"normal_texture": false}})),
        ("materials", json!({"steel": {"normal_texture": ["assets/a.png"]}})),
        (
            "materials",
            json!({"steel": {"base_color_texture": VALID_A, "occlusion_texture": 3}}),
        ),
    ] {
        let err = store.apply(&set_batch(path, value.clone())).unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "{path} {value}");
        assert_eq!(err.path.as_deref(), Some(path), "{path} {value}");
        assert_eq!(err.op_index, Some(0), "{path} {value}");
        assert_eq!(store.scene(), &before, "{path} {value}");
        assert_eq!(store.revision(), 4, "{path} {value}");
        assert_eq!(store.generation(), 1, "{path} {value}");
        assert_eq!(store.undo_depth(), 1, "{path} {value}");
    }
}

// ---------------------------------------------------------------------------
// undo / redo / dry run / history + round-trip
// ---------------------------------------------------------------------------

#[test]
fn texture_set_undo_redo_dry_run_and_roundtrip() {
    let mut store = scene_store();
    let original = store.scene().clone();

    // Dry run: validates and previews the texture, but commits nothing.
    let outcome = store
        .apply(&batch(json!({"dry_run": true, "ops": [
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A}
        ]})))
        .unwrap();
    assert!(outcome.dry_run);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    let preview = outcome.preview.expect("dry-run preview");
    assert_eq!(
        preview.materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
    assert!(!store.can_redo());

    // A: set base texture.
    let outcome = store
        .apply(&set_batch("materials.steel.base_color_texture", json!(VALID_A)))
        .unwrap();
    assert_eq!((outcome.revision, outcome.generation), (4, 1));
    assert_eq!(outcome.changed.changed_materials, vec!["steel".to_string()]);
    // B: set emissive texture.
    let outcome = store
        .apply(&set_batch("materials.steel.emissive_texture", json!(VALID_GLOW)))
        .unwrap();
    assert_eq!((outcome.revision, outcome.generation), (5, 2));
    // C: clear base texture.
    let outcome = store
        .apply(&set_batch("materials.steel.base_color_texture", Value::Null))
        .unwrap();
    assert_eq!((outcome.revision, outcome.generation), (6, 3));
    assert_eq!(
        store.scene().materials["steel"].base_color_texture,
        None
    );
    assert_eq!(
        store.scene().materials["steel"].emissive_texture.as_deref(),
        Some(VALID_GLOW)
    );
    assert_roundtrip(store.scene());

    // Failed applies (E013 path, E008 conflict) do not touch history/state.
    let before = store.scene().clone();
    let err = store
        .apply(&set_batch("materials.steel.base_color_texture", json!("bad/bad.png")))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("materials.steel.base_color_texture"));
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 3);

    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"materials.steel.pattern","value":{"kind":"checker"}},
            {"op":"set","path":"materials.steel.base_color_texture","value": VALID_A}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(details_errors(&err)[0].code, "E008");
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 3);
    assert_eq!(store.undo_depth(), 3);

    // undo C -> B: base texture restored, emissive kept.
    let diff = store.undo().unwrap();
    assert_eq!(diff.changed_materials, vec!["steel".to_string()]);
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 4);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert_eq!(
        store.scene().materials["steel"].emissive_texture.as_deref(),
        Some(VALID_GLOW)
    );
    // undo B -> A: only base texture.
    store.undo().unwrap();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 5);
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert_eq!(store.scene().materials["steel"].emissive_texture, None);
    // undo A -> original.
    store.undo().unwrap();
    assert_eq!(store.scene(), &original);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 6);
    assert!(!store.can_undo());
    assert!(store.can_redo());
    assert_roundtrip(store.scene());

    // redo A, B, C.
    store.redo().unwrap();
    assert_eq!(
        store.scene().materials["steel"].base_color_texture.as_deref(),
        Some(VALID_A)
    );
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 7);
    store.redo().unwrap();
    assert_eq!(
        store.scene().materials["steel"].emissive_texture.as_deref(),
        Some(VALID_GLOW)
    );
    assert_eq!(store.revision(), 5);
    assert_eq!(store.generation(), 8);
    store.redo().unwrap();
    assert_eq!(store.scene().materials["steel"].base_color_texture, None);
    assert_eq!(
        store.scene().materials["steel"].emissive_texture.as_deref(),
        Some(VALID_GLOW)
    );
    assert_eq!(store.revision(), 6);
    assert_eq!(store.generation(), 9);
    assert!(!store.can_redo());
    assert_roundtrip(store.scene());

    // Serialization omits cleared/absent textures and keeps set ones; reload
    // gives an equal scene with fresh history that still accepts texture sets.
    let json_text = store.scene().to_json_string_pretty();
    assert!(!json_text.contains("base_color_texture"));
    assert!(json_text.contains("emissive_texture"));
    assert!(json_text.contains(VALID_GLOW));
    let mut reloaded = SceneStore::from_json_str(&json_text).unwrap();
    assert_eq!(reloaded.scene(), store.scene());
    assert!(!reloaded.can_undo());
    let outcome = reloaded
        .apply(&set_batch("materials.steel.normal_texture", json!(VALID_C)))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert_eq!(
        reloaded.scene().materials["steel"].normal_texture.as_deref(),
        Some(VALID_C)
    );
    assert_eq!(
        reloaded.scene().materials["steel"].emissive_texture.as_deref(),
        Some(VALID_GLOW)
    );
    assert_eq!(reloaded.scene().materials["steel"].base_color_texture, None);
    assert!(reloaded.scene().validate().is_empty());
    assert_roundtrip(reloaded.scene());
}
