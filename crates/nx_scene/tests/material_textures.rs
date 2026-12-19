//! Scene material image texture fields (RFC-0011):
//!
//! * five optional `Option<String>` fields on `Material`
//!   (`base_color_texture`, `metallic_roughness_texture`, `normal_texture`,
//!   `occlusion_texture`, `emissive_texture`), default `None` and omitted from
//!   JSON while absent; old scenes round-trip unchanged;
//! * `is_valid_texture_path` / `MAX_TEXTURE_PATH_BYTES = 240`: `assets/`
//!   relative, forward slashes only, no empty/`.`/`..` segments, `.png` /
//!   `.jpg` / `.jpeg` case-insensitive, at most 240 bytes;
//! * invalid paths are `E013` (`error_code::ASSET`) at
//!   `materials.<id>.<field>`; `pattern` + `base_color_texture` is `E008`
//!   (`error_code::MATERIAL`) at `materials.<id>.base_color_texture`;
//! * validation is pure data validation (missing files are a renderer
//!   preflight error), and texture changes show up in `SceneDiff`;
//! * strict JSON: arrays/objects/numbers for these fields are `E000`, unknown
//!   fields and duplicate keys are rejected with their path.

use nx_scene::{Material, MAX_TEXTURE_PATH_BYTES, Scene, error_code, is_valid_texture_path};
use serde_json::{Value, json};

const TEXTURE_FIELDS: [&str; 5] = [
    "base_color_texture",
    "metallic_roughness_texture",
    "normal_texture",
    "occlusion_texture",
    "emissive_texture",
];

const VALID_PATH: &str = "assets/textures/nx/twin_telemetry_screen.png";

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

fn with_fields(fields: Value) -> Value {
    let mut doc = base_doc();
    for (key, value) in fields.as_object().expect("fields object") {
        doc["materials"]["steel"][key] = value.clone();
    }
    doc
}

fn with_field(field: &str, value: Value) -> Value {
    let mut doc = base_doc();
    doc["materials"]["steel"][field] = value;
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

fn error_pairs(errors: &[nx_scene::SceneError]) -> Vec<(String, String)> {
    errors
        .iter()
        .map(|error| {
            (
                error.code.clone(),
                error.path.clone().unwrap_or_default(),
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// defaults, omission, round-trip and old scenes
// ---------------------------------------------------------------------------

#[test]
fn material_texture_defaults_are_none_and_omitted_from_old_scenes() {
    let default = Material::default();
    assert_eq!(default.base_color_texture, None);
    assert_eq!(default.metallic_roughness_texture, None);
    assert_eq!(default.normal_texture, None);
    assert_eq!(default.occlusion_texture, None);
    assert_eq!(default.emissive_texture, None);

    // Default material serializes without any texture key.
    let value = serde_json::to_value(Material::default()).unwrap();
    for field in TEXTURE_FIELDS {
        assert!(
            value.get(field).is_none(),
            "default material must omit {field}: {value}"
        );
    }

    // An old scene (no texture fields anywhere) parses unchanged.
    let scene = assert_valid(&base_doc());
    assert_eq!(scene.materials["steel"], Material::default());
    let wire = serde_json::to_value(&scene).unwrap();
    for field in TEXTURE_FIELDS {
        assert!(
            wire["materials"]["steel"].get(field).is_none(),
            "old scene must omit {field}: {wire}"
        );
        assert!(!scene.to_json_string_pretty().contains(field));
    }
    assert_roundtrip(&scene);

    // Explicit `null` parses to None and is omitted again on serialization.
    for field in TEXTURE_FIELDS {
        let doc = with_field(field, Value::Null);
        let scene = assert_valid(&doc);
        assert_eq!(scene.materials["steel"], Material::default(), "{field}");
        let wire = serde_json::to_value(&scene).unwrap();
        assert!(wire["materials"]["steel"].get(field).is_none(), "{field}");
        assert_roundtrip(&scene);
    }
}

#[test]
fn each_material_texture_field_roundtrips_and_all_five_coexist() {
    // Each field individually: only that key appears on the wire.
    for (index, field) in TEXTURE_FIELDS.iter().enumerate() {
        let path = format!("assets/textures/nx/layer_{index}.png");
        let scene = assert_valid(&with_field(field, json!(path)));
        let material = &scene.materials["steel"];
        let stored = match *field {
            "base_color_texture" => &material.base_color_texture,
            "metallic_roughness_texture" => &material.metallic_roughness_texture,
            "normal_texture" => &material.normal_texture,
            "occlusion_texture" => &material.occlusion_texture,
            "emissive_texture" => &material.emissive_texture,
            _ => unreachable!("unknown texture field"),
        };
        assert_eq!(stored.as_deref(), Some(path.as_str()), "{field}");
        let wire = serde_json::to_value(&scene).unwrap();
        assert_eq!(wire["materials"]["steel"][field], json!(path));
        for other in TEXTURE_FIELDS {
            if other != *field {
                assert!(wire["materials"]["steel"].get(other).is_none(), "{other}");
            }
        }
        assert_roundtrip(&scene);
    }

    // All five fields together validate and round-trip; existing material
    // fields are preserved.
    let doc = with_fields(json!({
        "base_color": [1.0, 0.9, 0.8, 1.0],
        "metallic": 0.25,
        "roughness": 0.45,
        "emissive": [1.0, 1.0, 1.0],
        "base_color_texture": "assets/textures/nx/twin_telemetry_screen.png",
        "metallic_roughness_texture": "assets/textures/nx/deck_panel.jpg",
        "normal_texture": "assets/textures/nx/deck_panel_normal.jpeg",
        "occlusion_texture": "assets/textures/nx/deck_panel_ao.png",
        "emissive_texture": "assets/textures/nx/twin_telemetry_screen.png"
    }));
    let scene = assert_valid(&doc);
    let material = &scene.materials["steel"];
    assert_eq!(material.base_color, [1.0, 0.9, 0.8, 1.0]);
    assert_eq!(material.metallic, 0.25);
    assert_eq!(material.roughness, 0.45);
    assert_eq!(material.emissive, [1.0, 1.0, 1.0]);
    assert_eq!(
        material.base_color_texture.as_deref(),
        Some("assets/textures/nx/twin_telemetry_screen.png")
    );
    assert_eq!(
        material.metallic_roughness_texture.as_deref(),
        Some("assets/textures/nx/deck_panel.jpg")
    );
    assert_eq!(
        material.normal_texture.as_deref(),
        Some("assets/textures/nx/deck_panel_normal.jpeg")
    );
    assert_eq!(
        material.occlusion_texture.as_deref(),
        Some("assets/textures/nx/deck_panel_ao.png")
    );
    assert_eq!(
        material.emissive_texture.as_deref(),
        Some("assets/textures/nx/twin_telemetry_screen.png")
    );
    let wire = serde_json::to_value(&scene).unwrap();
    for field in TEXTURE_FIELDS {
        assert!(wire["materials"]["steel"].get(field).is_some(), "{field}");
    }
    assert_roundtrip(&scene);
}

// ---------------------------------------------------------------------------
// path matrix
// ---------------------------------------------------------------------------

#[test]
fn valid_texture_paths_accept_png_jpg_jpeg_and_the_240_byte_boundary() {
    assert_eq!(MAX_TEXTURE_PATH_BYTES, 240);
    let prefix = "assets/";
    let max_png = format!(
        "{prefix}{}{}",
        "a".repeat(MAX_TEXTURE_PATH_BYTES - prefix.len() - ".png".len()),
        ".png"
    );
    assert_eq!(max_png.len(), MAX_TEXTURE_PATH_BYTES);
    let max_jpeg = format!(
        "{prefix}{}{}",
        "b".repeat(MAX_TEXTURE_PATH_BYTES - prefix.len() - ".jpeg".len()),
        ".jpeg"
    );
    assert_eq!(max_jpeg.len(), MAX_TEXTURE_PATH_BYTES);
    let almost = format!(
        "{prefix}{}{}",
        "c".repeat(MAX_TEXTURE_PATH_BYTES - prefix.len() - ".jpg".len() - 1),
        ".jpg"
    );
    assert_eq!(almost.len(), MAX_TEXTURE_PATH_BYTES - 1);

    let valid = vec![
        "assets/a.png".to_string(),
        "assets/a.jpg".to_string(),
        "assets/a.jpeg".to_string(),
        "assets/textures/nx/twin_telemetry_screen.png".to_string(),
        "assets/textures/nx/deck_panel.jpg".to_string(),
        "assets/textures/nx/deck_panel.jpeg".to_string(),
        "assets/textures/nx/DECK_PANEL.PNG".to_string(),
        "assets/textures/nx/Photo.JpG".to_string(),
        "assets/textures/nx/SCREEN.JPEG".to_string(),
        "assets/a.b.png".to_string(),
        "assets/deep/nested/dir/unit.jpeg".to_string(),
        "assets/models/设备.png".to_string(),
        max_png,
        max_jpeg,
        almost,
    ];

    for path in &valid {
        assert!(
            is_valid_texture_path(path),
            "expected valid texture path: {path:?}"
        );
        // Every texture field accepts the same path matrix.
        for field in TEXTURE_FIELDS {
            let doc = with_field(field, json!(path));
            let scene = assert_valid(&doc);
            let wire = serde_json::to_value(&scene).unwrap();
            assert_eq!(wire["materials"]["steel"][field], json!(path), "{field}");
            assert_roundtrip(&scene);
        }
    }
}

#[test]
fn invalid_texture_paths_are_e013_at_the_material_field_path() {
    let prefix = "assets/";
    let too_long = format!(
        "{prefix}{}{}",
        "a".repeat(MAX_TEXTURE_PATH_BYTES - prefix.len() - ".png".len() + 1),
        ".png"
    );
    assert_eq!(too_long.len(), MAX_TEXTURE_PATH_BYTES + 1);
    // 7 ASCII prefix bytes + 120 two-byte chars + 4 ASCII suffix bytes = 251.
    let multibyte_too_long = format!("assets/{}.png", "é".repeat(120));
    assert!(multibyte_too_long.chars().count() < MAX_TEXTURE_PATH_BYTES);
    assert!(multibyte_too_long.len() > MAX_TEXTURE_PATH_BYTES);

    let invalid = vec![
        // empty / missing or wrongly-cased `assets/` prefix
        "".to_string(),
        "texture.png".to_string(),
        "textures/nx/screen.png".to_string(),
        "models/assets/screen.png".to_string(),
        "Assets/textures/nx/screen.png".to_string(),
        "assets".to_string(),
        "assets/".to_string(),
        // leading slash, backslash, drive / colon / URL
        "/assets/textures/nx/screen.png".to_string(),
        "\\assets\\textures\\nx\\screen.png".to_string(),
        "assets\\textures\\nx\\screen.png".to_string(),
        "assets/textures\\nx/screen.png".to_string(),
        "C:/assets/textures/nx/screen.png".to_string(),
        "C:\\assets\\textures\\nx\\screen.png".to_string(),
        "assets/textures/nx/a:b.png".to_string(),
        "http://example.com/assets/a.png".to_string(),
        // empty, `.` and `..` segments / traversal
        "assets//textures/nx/screen.png".to_string(),
        "assets/./textures/nx/screen.png".to_string(),
        "assets/textures/./screen.png".to_string(),
        "assets/../textures/nx/screen.png".to_string(),
        "assets/textures/../textures/nx/screen.png".to_string(),
        "assets/textures/nx/..".to_string(),
        "assets/.".to_string(),
        "assets/..".to_string(),
        // bad / missing / misplaced extensions
        "assets/textures/nx/screen.bmp".to_string(),
        "assets/textures/nx/screen.webp".to_string(),
        "assets/textures/nx/screen.gif".to_string(),
        "assets/textures/nx/screen.tga".to_string(),
        "assets/textures/nx/screen.tiff".to_string(),
        "assets/textures/nx/screen.exr".to_string(),
        "assets/textures/nx/screen.png.txt".to_string(),
        "assets/textures/nx/screen.jpg.bak".to_string(),
        "assets/textures/nx/screen.jpeg.tmp".to_string(),
        "assets/textures/nx/screen".to_string(),
        "assets/textures/nx/screen.png/evil".to_string(),
        "assets/textures/nx/screen.png/".to_string(),
        "assets/textures/nx/screen.png\n".to_string(),
        "assets/textures/nx/screen.pn".to_string(),
        // surrounding whitespace
        " assets/textures/nx/screen.png".to_string(),
        "assets/textures/nx/screen.png ".to_string(),
        // over the 240-byte limit (ASCII and multibyte)
        too_long,
        multibyte_too_long,
    ];

    for path in &invalid {
        assert!(
            !is_valid_texture_path(path),
            "expected invalid texture path: {path:?}"
        );
        let doc = with_field("base_color_texture", json!(path));
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{path:?} -> {errors:?}");
        let error = &errors[0];
        assert_eq!(error.code, error_code::ASSET, "{path:?}");
        assert_eq!(error.code, "E013", "{path:?}");
        assert_eq!(
            error.path.as_deref(),
            Some("materials.steel.base_color_texture"),
            "{path:?}"
        );
        assert!(
            error.message.contains("material 'steel'"),
            "{}",
            error.message
        );
        assert!(
            error.message.contains("base_color_texture"),
            "{}",
            error.message
        );
        assert!(error.message.contains("assets/"), "{}", error.message);
        assert!(error.message.contains("invalid"), "{}", error.message);
        let hint = error.hint.as_deref().unwrap_or_default();
        assert!(
            hint.contains("assets/textures/nx/name.png"),
            "hint for {path:?}: {hint}"
        );
        assert!(hint.contains(".png"), "hint for {path:?}: {hint}");
        assert!(hint.contains(".jpg"), "hint for {path:?}: {hint}");
        assert!(hint.contains("240"), "hint for {path:?}: {hint}");

        // `validate()` itself (not only the parser) reports the same issue.
        let direct = parse_unvalidated(&doc).validate();
        assert_eq!(direct, errors, "{path:?}");
    }
}

#[test]
fn each_texture_field_reports_e013_at_its_own_path_in_field_order() {
    // Distinct invalid paths per field, all five at once.
    let doc = with_fields(json!({
        "base_color_texture": "textures/no_prefix.png",
        "metallic_roughness_texture": "assets/textures/mr.webp",
        "normal_texture": "assets/../normal.png",
        "occlusion_texture": "assets/textures/ao.png/evil",
        "emissive_texture": "assets/textures/emissive.bmp"
    }));
    let errors = parse_error(&doc);
    assert_eq!(
        error_pairs(&errors),
        vec![
            (error_code::ASSET.to_string(), "materials.steel.base_color_texture".to_string()),
            (
                error_code::ASSET.to_string(),
                "materials.steel.metallic_roughness_texture".to_string()
            ),
            (error_code::ASSET.to_string(), "materials.steel.normal_texture".to_string()),
            (error_code::ASSET.to_string(), "materials.steel.occlusion_texture".to_string()),
            (error_code::ASSET.to_string(), "materials.steel.emissive_texture".to_string()),
        ]
    );
    for (error, field) in errors.iter().zip(TEXTURE_FIELDS) {
        assert_eq!(error.code, "E013");
        let expected_path = format!("materials.steel.{field}");
        assert_eq!(error.path.as_deref(), Some(expected_path.as_str()));
        assert!(error.message.contains(field), "{}", error.message);
        assert_eq!(error.hint.as_deref().map(|h| h.contains("240")), Some(true));
    }
    assert_eq!(parse_unvalidated(&doc).validate(), errors);

    // Errors are reported per material in id order, field order within each.
    let mut doc = base_doc();
    doc["materials"]["beta"] = json!({"normal_texture": "beta/no.png"});
    doc["materials"]["alpha"] = json!({
        "emissive_texture": "alpha/no.png",
        "base_color_texture": "alpha/also_no.png"
    });
    let errors = parse_error(&doc);
    assert_eq!(
        error_pairs(&errors),
        vec![
            (error_code::ASSET.to_string(), "materials.alpha.base_color_texture".to_string()),
            (error_code::ASSET.to_string(), "materials.alpha.emissive_texture".to_string()),
            (error_code::ASSET.to_string(), "materials.beta.normal_texture".to_string()),
        ]
    );
}

// ---------------------------------------------------------------------------
// pattern + base_color_texture conflict (E008)
// ---------------------------------------------------------------------------

#[test]
fn pattern_and_base_color_texture_conflict_is_e008_at_base_color_texture() {
    let doc = with_fields(json!({
        "base_color_texture": VALID_PATH,
        "metallic_roughness_texture": "assets/textures/nx/mr.png",
        "normal_texture": "assets/textures/nx/n.png",
        "occlusion_texture": "assets/textures/nx/ao.png",
        "emissive_texture": "assets/textures/nx/e.png",
        "pattern": {"kind": "checker", "scale": 8}
    }));
    let errors = parse_error(&doc);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(error.code, error_code::MATERIAL);
    assert_eq!(error.code, "E008");
    assert_eq!(
        error.path.as_deref(),
        Some("materials.steel.base_color_texture")
    );
    assert!(
        error.message.contains("pattern") && error.message.contains("base_color_texture"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("mutually exclusive"),
        "{}",
        error.message
    );
    let hint = error.hint.as_deref().unwrap_or_default();
    assert!(hint.contains("null"), "{hint}");
    assert_eq!(parse_unvalidated(&doc).validate(), errors);

    // The same conflict is reported regardless of JSON key order / which
    // field was authored last.
    let reversed = with_fields(json!({
        "pattern": {"kind": "stripes"},
        "base_color_texture": VALID_PATH
    }));
    assert_eq!(parse_error(&reversed), errors);

    // Each factor alone is valid, and pattern only conflicts with the
    // base-colour slot (the other four texture fields are fine alongside it).
    let pattern_only = with_fields(json!({"pattern": {"kind": "checker"}}));
    assert_valid(&pattern_only);
    assert_valid(&with_fields(json!({"base_color_texture": VALID_PATH})));
    assert_valid(&with_fields(json!({
        "pattern": {"kind": "checker"},
        "metallic_roughness_texture": "assets/textures/nx/mr.png",
        "normal_texture": "assets/textures/nx/n.png",
        "occlusion_texture": "assets/textures/nx/ao.png",
        "emissive_texture": "assets/textures/nx/e.png"
    })));

    // Removing either side resolves the conflict.
    let no_pattern = with_fields(json!({"base_color_texture": VALID_PATH}));
    assert_valid(&no_pattern);
    let cleared_texture = with_fields(json!({
        "pattern": {"kind": "checker"},
        "base_color_texture": null
    }));
    assert_valid(&cleared_texture);

    // An invalid base_color_texture alongside pattern reports both errors at
    // the same path: E013 first (field validation), then the E008 conflict.
    let both = with_fields(json!({
        "pattern": {"kind": "checker"},
        "base_color_texture": "pattern/no.png"
    }));
    let errors = parse_error(&both);
    assert_eq!(
        error_pairs(&errors),
        vec![
            (error_code::ASSET.to_string(), "materials.steel.base_color_texture".to_string()),
            (error_code::MATERIAL.to_string(), "materials.steel.base_color_texture".to_string()),
        ]
    );
}

// ---------------------------------------------------------------------------
// scene diff + pure data validation
// ---------------------------------------------------------------------------

#[test]
fn texture_changes_show_up_in_scene_diff_and_files_are_not_required() {
    let before = assert_valid(&base_doc());
    let mut after = before.clone();
    after
        .materials
        .get_mut("steel")
        .unwrap()
        .base_color_texture = Some("assets/textures/nx/future_file.png".to_string());
    after
        .materials
        .get_mut("steel")
        .unwrap()
        .emissive_texture = Some("assets/textures/nx/also_future.jpg".to_string());
    // Pure data validation: a syntactically valid path need not exist on disk.
    assert!(after.validate().is_empty());
    let diff = before.diff(&after);
    assert_eq!(diff.changed_materials, vec!["steel".to_string()]);
    assert!(diff.added_materials.is_empty());
    assert!(diff.removed_materials.is_empty());
    assert!(diff.changed_entities.is_empty());
    assert_signature(&after);

    // Programmatic construction via the public fields works and round-trips.
    let material = &after.materials["steel"];
    assert_eq!(
        material.base_color_texture.as_deref(),
        Some("assets/textures/nx/future_file.png")
    );
    assert_eq!(
        material.emissive_texture.as_deref(),
        Some("assets/textures/nx/also_future.jpg")
    );
    assert_roundtrip(&after);
}

fn assert_signature(scene: &Scene) {
    let wire = serde_json::to_value(scene).unwrap();
    assert_eq!(
        wire["materials"]["steel"]["base_color_texture"],
        json!("assets/textures/nx/future_file.png")
    );
    assert_eq!(
        wire["materials"]["steel"]["emissive_texture"],
        json!("assets/textures/nx/also_future.jpg")
    );
    assert!(wire["materials"]["steel"].get("normal_texture").is_none());
}

// ---------------------------------------------------------------------------
// strict JSON: arrays / objects / wrong types / unknown fields / duplicates
// ---------------------------------------------------------------------------

#[test]
fn material_texture_strict_json_rejects_wrong_types_arrays_and_objects() {
    for field in TEXTURE_FIELDS {
        for value in [
            json!(1),
            json!(1.5),
            json!(true),
            json!([]),
            json!(["assets/a.png"]),
            json!({}),
            json!({"path": "assets/a.png"}),
        ] {
            let doc = with_field(field, value.clone());
            let errors = parse_error(&doc);
            assert_eq!(errors.len(), 1, "{field} {value} -> {errors:?}");
            assert_eq!(
                errors[0].code,
                error_code::PARSE,
                "{field} {value} -> {errors:?}"
            );
            assert!(
                errors[0].message.contains("does not match schema"),
                "{field} {value} -> {}",
                errors[0].message
            );
            // The custom `Deserialize` (used by `set`/`from_value`) rejects it
            // too, so a batch cannot smuggle a non-string texture value.
            assert!(serde_json::from_str::<Scene>(&doc.to_string()).is_err());
        }
        // `null` is explicitly allowed and means "absent".
        let scene = assert_valid(&with_field(field, Value::Null));
        assert_eq!(scene.materials["steel"], Material::default());
    }

    // Unknown fields (including near-miss texture names) are rejected.
    for field in [
        "extra",
        "base_color_textur",
        "baseColorTexture",
        "texture",
        "normal_maps",
    ] {
        let doc = with_fields(json!({field: "assets/a.png"}));
        let errors = parse_error(&doc);
        assert_eq!(errors.len(), 1, "{field} -> {errors:?}");
        assert_eq!(errors[0].code, error_code::PARSE, "{field} -> {errors:?}");
        assert!(
            errors[0].message.contains("does not match schema"),
            "{field} -> {}",
            errors[0].message
        );
    }
}

#[test]
fn material_texture_duplicate_keys_are_rejected_with_their_path() {
    for field in TEXTURE_FIELDS {
        let duplicate = format!(
            r#"{{
                "materials": {{
                    "steel": {{
                        "{field}": "assets/a.png",
                        "{field}": "assets/b.png"
                    }}
                }}
            }}"#
        );
        let errors = Scene::from_json_str(&duplicate).unwrap_err().0;
        assert_eq!(errors.len(), 1, "{field} -> {errors:?}");
        assert_eq!(errors[0].code, error_code::PARSE);
        let expected_path = format!("materials.steel.{field}");
        assert_eq!(errors[0].path.as_deref(), Some(expected_path.as_str()));
        assert!(
            errors[0].message.contains("duplicate object key"),
            "{field} -> {}",
            errors[0].message
        );
    }
}
