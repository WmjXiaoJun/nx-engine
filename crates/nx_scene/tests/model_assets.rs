//! `Entity.model` glTF/GLB asset references (RFC-0009):
//!
//! * path acceptance/rejection matrix (`assets/...`, `.glb`/`.gltf`, max 240
//!   bytes, forward slashes, no `..`, backslash, colon or leading slash);
//! * `E013` (`error_code::ASSET`) at `entities.<id>.model.path` with a hint;
//! * optional `material` must reference an existing `materials.<id>` (`E004`
//!   at `entities.<id>.model.material`);
//! * strict JSON: `model: []` / positional arrays, wrong types and unknown
//!   fields are `E000`; duplicate keys are rejected with their path;
//! * defaults: `cast_shadow` true and omitted in JSON while true, `material`
//!   omitted when absent, `model` key omitted when None;
//! * additive: mesh + model may coexist, old scenes round-trip unchanged and
//!   changes to `model` show up in `SceneDiff::changed_entities`.

use nx_scene::{
    Entity, MAX_MODEL_PATH_BYTES, ModelRenderer, Scene, error_code, is_valid_model_path,
};
use serde_json::{Value, json};

fn base_doc() -> Value {
    json!({
        "settings": {"width": 320, "height": 180, "active_camera": "camera"},
        "entities": {
            "camera": {"camera": {}},
            "hero": {
                "transform": {"translation": [0.0, 1.0, 0.0]},
                "mesh": {"primitive": "cube", "material": "steel"}
            }
        },
        "materials": {"steel": {}}
    })
}

fn with_model(model: Value) -> Value {
    let mut doc = base_doc();
    doc["entities"]["hero"]["model"] = model;
    doc
}

fn parse(doc: &Value) -> Scene {
    Scene::from_json_str(&doc.to_string()).unwrap()
}

/// Typed decode without running `validate()` (so validation paths can be
/// checked directly on a scene that `from_json_str` would reject).
fn parse_unvalidated(doc: &Value) -> Scene {
    serde_json::from_str(&doc.to_string()).unwrap()
}

fn parse_error(doc: &Value) -> Vec<nx_scene::SceneError> {
    Scene::from_json_str(&doc.to_string())
        .expect_err("document should be rejected")
        .0
}

fn assert_valid(doc: &Value) -> Scene {
    let scene = parse(doc);
    assert!(
        scene.validate().is_empty(),
        "expected valid scene, got {:?}",
        scene.validate()
    );
    scene
}

fn assert_roundtrip(scene: &Scene) {
    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(&again, scene);
}

#[test]
fn model_defaults_are_omitted_and_old_scenes_roundtrip() {
    let default = ModelRenderer::default();
    assert_eq!(default.path, "");
    assert_eq!(default.material, None);
    assert!(default.cast_shadow);
    assert_eq!(Entity::default().model, None);
    // Default model materialization serializes the empty required path and
    // omits cast_shadow while true.
    assert_eq!(
        serde_json::to_value(ModelRenderer::default()).unwrap(),
        json!({"path": ""})
    );

    // An old scene (no `model` anywhere) parses unchanged: model is None and
    // the key is absent from serialized JSON.
    let scene = assert_valid(&base_doc());
    assert!(scene.entities["hero"].model.is_none());
    let value = serde_json::to_value(&scene).unwrap();
    assert!(value["entities"]["hero"].get("model").is_none());
    assert!(!scene.to_json_string_pretty().contains("\"model\""));
    assert_roundtrip(&scene);

    // Entity default round-trips to the same minimal entity as an old scene.
    let minimal = json!({"entities": {"e": {}}, "materials": {}});
    let scene = assert_valid(&minimal);
    assert_eq!(scene.entities["e"], Entity::default());
}

#[test]
fn model_roundtrips_with_defaults_and_optional_fields() {
    // Minimal model: material defaults to None, cast_shadow defaults to true
    // and is omitted from JSON while true.
    let doc = with_model(json!({"path": "assets/models/nx/pump_station.glb"}));
    let scene = assert_valid(&doc);
    assert_eq!(
        scene.entities["hero"].model,
        Some(ModelRenderer {
            path: "assets/models/nx/pump_station.glb".to_string(),
            material: None,
            cast_shadow: true,
        })
    );
    let wire = serde_json::to_value(&scene).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({"path": "assets/models/nx/pump_station.glb"})
    );
    assert!(wire["entities"]["hero"]["model"].get("material").is_none());
    assert!(wire["entities"]["hero"]["model"]
        .get("cast_shadow")
        .is_none());
    assert_roundtrip(&scene);

    // Explicit `material: null` and `cast_shadow: true` parse to the defaults.
    let explicit = with_model(json!({
        "path": "assets/models/nx/pump_station.glb",
        "material": null,
        "cast_shadow": true
    }));
    assert_eq!(assert_valid(&explicit), scene);

    // material override + cast_shadow false are serialized.
    let doc = with_model(json!({
        "path": "assets/models/nx/valve.gltf",
        "material": "steel",
        "cast_shadow": false
    }));
    let scene = assert_valid(&doc);
    let model = scene.entities["hero"].model.as_ref().unwrap();
    assert_eq!(model.material.as_deref(), Some("steel"));
    assert!(!model.cast_shadow);
    let wire = serde_json::to_value(&scene).unwrap();
    assert_eq!(
        wire["entities"]["hero"]["model"],
        json!({
            "path": "assets/models/nx/valve.gltf",
            "material": "steel",
            "cast_shadow": false
        })
    );
    assert_roundtrip(&scene);

    // Model is additive: the entity keeps its mesh as well.
    assert!(scene.entities["hero"].mesh.is_some());
    assert!(scene.entities["hero"].model.is_some());
}

#[test]
fn valid_model_paths_accept_glb_and_gltf_under_assets() {
    assert_eq!(MAX_MODEL_PATH_BYTES, 240);
    let prefix = "assets/";
    let suffix = ".glb";
    let max_path = format!(
        "{prefix}{}{suffix}",
        "a".repeat(MAX_MODEL_PATH_BYTES - prefix.len() - suffix.len())
    );
    assert_eq!(max_path.len(), MAX_MODEL_PATH_BYTES);

    let valid = vec![
        "assets/a.glb".to_string(),
        "assets/a.gltf".to_string(),
        "assets/models/nx/pump_station.glb".to_string(),
        "assets/models/nx/pump-station_v2.GLB".to_string(),
        "assets/models/nx/equipment.gltf".to_string(),
        "assets/deep/nested/dir/unit.GLTF".to_string(),
        "assets/models/设备.glb".to_string(),
        max_path,
    ];

    for path in &valid {
        assert!(is_valid_model_path(path), "expected valid path: {path:?}");
        let doc = with_model(json!({"path": path}));
        let scene = assert_valid(&doc);
        assert_eq!(scene.entities["hero"].model.as_ref().unwrap().path, *path);
        assert_roundtrip(&scene);
    }
}

#[test]
fn invalid_model_paths_are_e013_at_model_path() {
    let prefix = "assets/";
    let suffix = ".glb";
    let too_long = format!(
        "{prefix}{}{suffix}",
        "a".repeat(MAX_MODEL_PATH_BYTES - prefix.len() - suffix.len() + 1)
    );
    assert_eq!(too_long.len(), MAX_MODEL_PATH_BYTES + 1);
    // 7 ASCII prefix bytes + 120 two-byte chars + 4 ASCII suffix bytes = 251.
    let multibyte_too_long = format!("assets/{}.glb", "é".repeat(120));
    assert!(multibyte_too_long.chars().count() < MAX_MODEL_PATH_BYTES);
    assert!(multibyte_too_long.len() > MAX_MODEL_PATH_BYTES);

    let invalid = vec![
        // empty / missing or wrongly-cased `assets/` prefix
        "".to_string(),
        "pump.glb".to_string(),
        "models/nx/pump.glb".to_string(),
        "models/assets/pump.glb".to_string(),
        "Assets/models/nx/pump.glb".to_string(),
        "assets".to_string(),
        "assets/".to_string(),
        // leading slash, backslash, drive / colon
        "/assets/models/nx/pump.glb".to_string(),
        "\\assets\\models\\nx\\pump.glb".to_string(),
        "assets\\models\\nx\\pump.glb".to_string(),
        "assets/models\\nx/pump.glb".to_string(),
        "C:/assets/models/nx/pump.glb".to_string(),
        "C:\\assets\\models\\nx\\pump.glb".to_string(),
        "assets/models/nx/a:b.glb".to_string(),
        "http://example.com/assets/a.glb".to_string(),
        // empty, `.` and `..` segments
        "assets//models/nx/pump.glb".to_string(),
        "assets/./models/nx/pump.glb".to_string(),
        "assets/models/./nx/pump.glb".to_string(),
        "assets/../models/nx/pump.glb".to_string(),
        "assets/models/../models/nx/pump.glb".to_string(),
        "assets/models/nx/..".to_string(),
        "assets/.".to_string(),
        "assets/..".to_string(),
        // bad / missing extension
        "assets/models/nx/pump.obj".to_string(),
        "assets/models/nx/pump.glb.txt".to_string(),
        "assets/models/nx/pump.gltf.bak".to_string(),
        "assets/models/nx/pump".to_string(),
        "assets/models/nx/pump.GLB/evil".to_string(),
        "assets/models/nx/pump.glb/".to_string(),
        "assets/models/nx/pump.glb\n".to_string(),
        // surrounding whitespace
        " assets/models/nx/pump.glb".to_string(),
        "assets/models/nx/pump.glb ".to_string(),
        // over the 240-byte limit (ASCII and multibyte)
        too_long,
        multibyte_too_long,
    ];

    for path in &invalid {
        assert!(
            !is_valid_model_path(path),
            "expected invalid path: {path:?}"
        );
        let doc = with_model(json!({"path": path}));
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{path:?} -> {errors:?}");
        let error = &errors[0];
        assert_eq!(error.code, error_code::ASSET, "{path:?}");
        assert_eq!(
            error.path.as_deref(),
            Some("entities.hero.model.path"),
            "{path:?}"
        );
        assert!(error.message.contains("model.path"), "{}", error.message);
        let hint = error.hint.as_deref().unwrap_or_default();
        assert!(
            hint.contains("assets/models/nx/name.glb"),
            "hint for {path:?}: {hint}"
        );
        assert!(hint.contains(".glb"), "hint for {path:?}: {hint}");
        assert!(hint.contains("240"), "hint for {path:?}: {hint}");

        // `validate()` itself (not only the parser) reports the same issue.
        let direct = parse_unvalidated(&doc).validate();
        assert_eq!(direct.len(), 1, "{path:?} -> {direct:?}");
        assert_eq!(direct[0].code, error_code::ASSET);
        assert_eq!(
            direct[0].path.as_deref(),
            Some("entities.hero.model.path")
        );
        assert_eq!(direct, errors);
    }
}

#[test]
fn model_material_must_reference_existing_material() {
    let doc = with_model(json!({
        "path": "assets/models/nx/pump.glb",
        "material": "missing"
    }));
    let errors = parse_error(&doc);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].code, error_code::MATERIAL_REF);
    assert_eq!(
        errors[0].path.as_deref(),
        Some("entities.hero.model.material")
    );
    assert!(
        errors[0].message.contains("unknown material 'missing'"),
        "{}",
        errors[0].message
    );
    let hint = errors[0].hint.as_deref().unwrap_or_default();
    assert!(hint.contains("materials.missing"), "{hint}");
    // Direct validation reports the exact same E004 issue.
    assert_eq!(parse_unvalidated(&doc).validate(), errors);

    // Existing material override is accepted.
    let ok = with_model(json!({
        "path": "assets/models/nx/pump.glb",
        "material": "steel"
    }));
    let scene = assert_valid(&ok);
    assert_eq!(
        scene.entities["hero"].model.as_ref().unwrap().material.as_deref(),
        Some("steel")
    );
    assert_roundtrip(&scene);

    // Empty material id is still a missing reference.
    let empty = with_model(json!({
        "path": "assets/models/nx/pump.glb",
        "material": ""
    }));
    let errs = parse_error(&empty);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].code, error_code::MATERIAL_REF);
    assert_eq!(
        errs[0].path.as_deref(),
        Some("entities.hero.model.material")
    );
    assert!(
        errs[0].message.contains("unknown material ''"),
        "{}",
        errs[0].message
    );

    // Invalid path AND missing material are both reported, path first.
    let both = with_model(json!({
        "path": "not-assets.glb",
        "material": "missing"
    }));
    let errs = parse_error(&both);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert_eq!(
        (errs[0].code.as_str(), errs[0].path.as_deref()),
        (error_code::ASSET, Some("entities.hero.model.path"))
    );
    assert_eq!(
        (errs[1].code.as_str(), errs[1].path.as_deref()),
        (
            error_code::MATERIAL_REF,
            Some("entities.hero.model.material")
        )
    );
}

#[test]
fn model_errors_are_reported_for_each_entity_in_id_order() {
    let mut doc = base_doc();
    doc["entities"]["beta"] = json!({
        "model": {"path": "assets/models/b.glb", "material": "missing"}
    });
    doc["entities"]["alpha"] = json!({"model": {"path": "/abs/x.glb"}});
    let expected = vec![
        (error_code::ASSET, "entities.alpha.model.path"),
        (error_code::MATERIAL_REF, "entities.beta.model.material"),
    ];
    let pairs = |errors: &[nx_scene::SceneError]| -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    error.code.clone(),
                    error.path.clone().unwrap_or_default(),
                )
            })
            .collect()
    };
    let expected: Vec<(String, String)> = expected
        .into_iter()
        .map(|(code, path)| (code.to_string(), path.to_string()))
        .collect();
    // `validate()` on a typed-decoded scene and `from_json_str` both report
    // all entity errors in deterministic (BTreeMap id) order.
    let direct = parse_unvalidated(&doc).validate();
    assert_eq!(pairs(&direct), expected);
    let parsed = parse_error(&doc);
    assert_eq!(pairs(&parsed), expected);
}

#[test]
fn model_changes_show_up_in_scene_diff() {
    let before = assert_valid(&base_doc());
    let mut after = before.clone();
    after.entities.get_mut("hero").unwrap().model = Some(ModelRenderer {
        path: "assets/models/nx/pump.glb".to_string(),
        material: None,
        cast_shadow: true,
    });
    let diff = before.diff(&after);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);
    assert!(diff.added_entities.is_empty());
    assert!(diff.removed_entities.is_empty());
    assert!(diff.changed_materials.is_empty());
}

#[test]
fn model_strict_json_rejects_arrays_unknown_fields_and_wrong_types() {
    // Positional arrays at the model object position are never accepted: a
    // plain serde struct derive would silently fill `model: []` with defaults.
    for value in [
        json!([]),
        json!(["assets/models/nx/pump.glb"]),
        json!(["assets/models/nx/pump.glb", "steel", false]),
    ] {
        let doc = with_model(value.clone());
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{value} -> {errors:?}");
        assert_eq!(errors[0].code, error_code::PARSE, "{value} -> {errors:?}");
        // The message may come from the typed struct decode ("invalid type:
        // sequence, expected a model object ...") or from a strict shape pass
        // ("found an array"); both are E000 parse errors.
        assert!(
            errors[0].message.contains("model object")
                || errors[0].message.contains("array")
                || errors[0].message.contains("sequence"),
            "{}",
            errors[0].message
        );
        // Both the document parser and the custom `Deserialize` reject it.
        assert!(serde_json::from_str::<Scene>(&doc.to_string()).is_err());
    }

    let invalid_models = vec![
        // `path` is required
        json!({}),
        json!({"material": "steel"}),
        json!({"cast_shadow": false}),
        // wrong scalar types
        json!({"path": 1}),
        json!({"path": null}),
        json!({"path": true}),
        json!({"path": []}),
        json!({"path": {}}),
        json!({"path": "assets/models/nx/pump.glb", "material": 1}),
        json!({"path": "assets/models/nx/pump.glb", "material": []}),
        json!({"path": "assets/models/nx/pump.glb", "material": {}}),
        json!({"path": "assets/models/nx/pump.glb", "material": false}),
        json!({"path": "assets/models/nx/pump.glb", "cast_shadow": "false"}),
        json!({"path": "assets/models/nx/pump.glb", "cast_shadow": 0}),
        json!({"path": "assets/models/nx/pump.glb", "cast_shadow": null}),
        json!({"path": "assets/models/nx/pump.glb", "cast_shadow": []}),
        // unknown fields (`deny_unknown_fields`)
        json!({"path": "assets/models/nx/pump.glb", "extra": 1}),
        json!({"path": "assets/models/nx/pump.glb", "cast_shadows": true}),
        json!({
            "path": "assets/models/nx/pump.glb",
            "material": "steel",
            "scale": 1.0
        }),
        json!({"path": "assets/models/nx/pump.glb", "extra": {}}),
    ];
    for model in &invalid_models {
        let doc = with_model(model.clone());
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{model} -> {errors:?}");
        assert_eq!(errors[0].code, error_code::PARSE, "{model} -> {errors:?}");
        assert!(
            errors[0].message.contains("does not match schema"),
            "{model} -> {}",
            errors[0].message
        );
        assert!(serde_json::from_str::<Scene>(&doc.to_string()).is_err());
    }

    // Non-object non-null model values are E000 too.
    for value in [
        json!("assets/models/nx/pump.glb"),
        json!(5),
        json!(true),
    ] {
        let doc = with_model(value.clone());
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{value} -> {errors:?}");
        assert_eq!(errors[0].code, error_code::PARSE, "{value} -> {errors:?}");
    }

    // Duplicate keys inside the model object are E000 with the duplicated path
    // (strict pass runs before serde's last-wins map filling).
    let duplicate = r#"{
        "entities": {"hero": {"model": {"path": "assets/a.glb", "path": "assets/b.glb"}}},
        "materials": {"steel": {}}
    }"#;
    let errors = Scene::from_json_str(duplicate).unwrap_err();
    let errors = errors.0;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].code, error_code::PARSE);
    assert_eq!(
        errors[0].path.as_deref(),
        Some("entities.hero.model.path")
    );
    assert!(
        errors[0].message.contains("duplicate object key `path`"),
        "{}",
        errors[0].message
    );

    // The same holds through the custom `Deserialize` (`from_value` path used
    // by nx_commands `set`): `model: []` cannot fill a default model.
    let value = serde_json::to_value(with_model(json!([]))).unwrap();
    let error = serde_json::from_value::<Scene>(value).unwrap_err();
    assert!(
        error.to_string().contains("array") || error.to_string().contains("sequence"),
        "{error}"
    );
}
