//! Boundary and robustness tests for `nx_scene`.
//!
//! These tests lock down the behavior of the scene model at its edges (limits,
//! ordering, parse errors, non-finite input that cannot be expressed in JSON,
//! and strict JSON rules: no positional struct filling with arrays and no
//! duplicate object keys). Tests marked `OBSERVATION:` document remaining
//! behavior worth revisiting; they assert what the code does today so the
//! suite stays green.

use nx_scene::*;
use serde_json::{json, Value};

fn parse(input: &str) -> Result<Scene, SceneErrors> {
    Scene::from_json_str(input)
}

fn parse_value(value: &Value) -> Result<Scene, SceneErrors> {
    Scene::from_json_str(&value.to_string())
}

/// Lets the helpers accept both `SceneErrors` (from parsing) and `Vec<SceneError>`
/// (from `Scene::validate`).
trait ErrorList {
    fn slice(&self) -> &[SceneError];
}

impl ErrorList for SceneErrors {
    fn slice(&self) -> &[SceneError] {
        &self.0
    }
}

impl ErrorList for Vec<SceneError> {
    fn slice(&self) -> &[SceneError] {
        self
    }
}

fn codes<E: ErrorList + ?Sized>(errors: &E) -> Vec<String> {
    errors.slice().iter().map(|error| error.code.clone()).collect()
}

fn paths<E: ErrorList + ?Sized>(errors: &E) -> Vec<String> {
    errors.slice().iter().filter_map(|error| error.path.clone()).collect()
}

/// A fully-populated, valid scene used as a base for mutation tests.
fn base() -> Value {
    json!({
        "version": 1,
        "revision": 1,
        "settings": {
            "width": 640,
            "height": 360,
            "clear_color": [0.0, 0.0, 0.0],
            "active_camera": "camera"
        },
        "materials": {
            "steel": {
                "base_color": [0.5, 0.5, 0.5, 1.0],
                "metallic": 0.5,
                "roughness": 0.5,
                "emissive": [0.0, 0.0, 0.0]
            }
        },
        "entities": {
            "camera": {
                "camera": {
                    "fov_deg": 60.0,
                    "near": 0.1,
                    "far": 100.0,
                    "aspect": 1.5,
                    "active": true
                }
            },
            "hero": {
                "name": "Hero",
                "description": "the hero",
                "tags": ["player"],
                "transform": {
                    "translation": [0.0, 0.5, 0.0],
                    "rotation_euler_deg": [0.0, 0.0, 0.0],
                    "scale": [1.0, 1.0, 1.0]
                },
                "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
                "hidden": false
            },
            "sun": {
                "light": { "type": "directional", "color": [1.0, 1.0, 1.0], "intensity": 1.0 }
            },
            "lamp": {
                "light": {
                    "type": "point",
                    "color": [1.0, 1.0, 1.0],
                    "intensity": 1.0,
                    "range": 5.0
                }
            }
        }
    })
}

#[test]
fn base_scene_is_valid_and_round_trips() {
    let scene = parse_value(&base()).unwrap();
    assert!(scene.validate().is_empty());
    let json = scene.to_json_string_pretty();
    let reparsed: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(scene, reparsed);
    assert_eq!(
        scene.active_camera().map(|(id, _)| id),
        Some("camera"),
        "explicit active_camera should win"
    );
}

#[test]
fn empty_scene_and_malformed_documents() {
    // The empty document is a valid scene: every field has a default.
    let scene = parse("{}").unwrap();
    assert_eq!(scene, Scene::default());
    assert_eq!(scene.version, SCENE_SCHEMA_VERSION);
    assert_eq!(scene.revision, 0);
    assert!(scene.entities.is_empty());
    assert!(scene.materials.is_empty());
    assert!(scene.active_camera().is_none());
    assert!(scene.validate().is_empty());

    // Struct default and empty JSON agree.
    assert!(Scene::default().validate().is_empty());

    // Malformed documents are E000 PARSE errors with a line/column path and a hint.
    for bad in ["", "   ", "{", "null", "{} {}", "{} trailing", "\"scene\""] {
        let errors = parse(bad).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "input: {bad:?}");
        let error = errors.first().unwrap();
        let path = error.path.as_deref().expect("parse error carries location");
        assert!(path.starts_with("line "), "path {path:?} for input {bad:?}");
        assert!(
            error.hint.as_deref().is_some_and(|hint| !hint.is_empty()),
            "parse error must carry a hint for input {bad:?}"
        );
        assert!(!errors.is_empty());
        assert_eq!(errors.len(), 1, "one parse error per document");
    }

    // `[]` is NOT a valid scene: arrays may only fill real array fields, never
    // substitute for a struct positionally. Previously serde's derived struct
    // visitor decoded it to `Scene::default()`; now it is an E000 parse error
    // with the offending JSON path.
    let errors = parse("[]").unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    let error = errors.first().unwrap();
    assert_eq!(error.path.as_deref(), Some("$"));
    assert!(error.message.contains("found an array"), "{}", error.message);
    assert!(error.message.contains("JSON object"), "{}", error.message);
    assert!(error.hint.as_deref().is_some_and(|hint| hint.contains("JSON arrays")));
    // Positional values are rejected too (never field-by-field struct fill).
    let errors = parse("[1, 7]").unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    assert_eq!(errors.first().unwrap().path.as_deref(), Some("$"));
}

#[test]
fn array_positional_struct_filling_is_rejected() {
    // (document, expected JSON path of the offending struct/map position)
    let cases: &[(&str, &str)] = &[
        (r#"{"settings": []}"#, "settings"),
        (r#"{"settings": [100, 200]}"#, "settings"),
        (
            r#"{"settings": [640, 360, [0.0, 0.0, 0.0], "camera"]}"#,
            "settings",
        ),
        (r#"{"entities": []}"#, "entities"),
        (r#"{"materials": []}"#, "materials"),
        (r#"{"entities": {"hero": []}}"#, "entities.hero"),
        (r#"{"entities": {"hero": {"transform": []}}}"#, "entities.hero.transform"),
        (r#"{"entities": {"hero": {"camera": []}}}"#, "entities.hero.camera"),
        (r#"{"entities": {"hero": {"light": []}}}"#, "entities.hero.light"),
        (r#"{"entities": {"hero": {"mesh": []}}}"#, "entities.hero.mesh"),
        (r#"{"entities": {"hero": {"motion": []}}}"#, "entities.hero.motion"),
        (
            r#"{"entities": {"hero": {"motion": {"orbit": []}}}}"#,
            "entities.hero.motion.orbit",
        ),
        (r#"{"runtime": []}"#, "runtime"),
        (r#"{"materials": {"m": []}}"#, "materials.m"),
        (r#"{"materials": {"m": {"pattern": []}}}"#, "materials.m.pattern"),
    ];
    for (doc, expected_path) in cases {
        let errors = parse(doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "doc {doc}");
        let error = errors.first().unwrap();
        assert_eq!(error.path.as_deref(), Some(*expected_path), "doc {doc}: {error}");
        assert!(
            error.message.contains("found an array") && error.message.contains("JSON object"),
            "doc {doc}: {}",
            error.message
        );
        assert!(
            error.hint.as_deref().is_some_and(|hint| hint.contains("JSON arrays")),
            "doc {doc}: hint {:?}",
            error.hint
        );
    }

    // Real array fields are unaffected: translation/rotation/scale,
    // clear_color, tags, pattern colours, spin and orbit center still work.
    let scene = parse(
        r#"{
            "settings": {"clear_color": [0.1, 0.2, 0.3]},
            "runtime": {"fps": 8, "duration_s": 2.0, "loop": true},
            "entities": {
                "cam": {"camera": {}},
                "hero": {
                    "tags": ["a", "b"],
                    "transform": {
                        "translation": [1.0, 2.0, 3.0],
                        "rotation_euler_deg": [0.0, 45.0, 0.0],
                        "scale": [1.0, 2.0, 1.0]
                    },
                    "mesh": {"primitive": "torus", "material": "m"},
                    "motion": {
                        "spin_deg_per_s": [0.0, 90.0, 0.0],
                        "orbit": {"center": [1.0, 0.0, 2.0], "speed_deg_per_s": 30.0}
                    }
                }
            },
            "materials": {"m": {"pattern": {
                "kind": "checker",
                "color_a": [1.0, 0.0, 0.0, 1.0],
                "color_b": [0.0, 0.0, 1.0, 1.0],
                "scale": 8
            }}}
        }"#,
    )
    .unwrap();
    assert!(scene.validate().is_empty());
    assert_eq!(scene.settings.clear_color, [0.1, 0.2, 0.3]);
    assert_eq!(scene.entities["hero"].transform.translation, [1.0, 2.0, 3.0]);
    assert_eq!(scene.entities["hero"].tags, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(
        scene.materials["m"].pattern.as_ref().unwrap().color_a,
        [1.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        scene.entities["hero"].motion.as_ref().unwrap().spin_deg_per_s,
        [0.0, 90.0, 0.0]
    );

    // Wrong length/type inside a real array field stays an ordinary typed serde
    // error with its line/column location (never positional struct filling).
    for doc in [
        r#"{"entities": {"hero": {"transform": {"translation": [1.0, 2.0]}}}}"#,
        r#"{"entities": {"hero": {"tags": [1, 2]}}}"#,
        r#"{"materials": {"m": {"pattern": {"kind": "checker", "color_a": [1.0, 0.0, 0.0]}}}}"#,
    ] {
        let errors = parse(doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "doc {doc}");
        assert!(
            errors
                .first()
                .unwrap()
                .path
                .as_deref()
                .unwrap_or_default()
                .starts_with("line "),
            "doc {doc}"
        );
    }
}

#[test]
fn schema_version_boundaries() {
    assert_eq!(parse("{}").unwrap().version, 1);
    assert_eq!(parse(r#"{"version":1}"#).unwrap().version, 1);

    for version in [0u32, 2, 99, u32::MAX] {
        let errors = parse(&format!(r#"{{"version":{version}}}"#)).unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![error_code::SCHEMA_VERSION.to_string()],
            "version {version}"
        );
        let error = errors.first().unwrap();
        assert_eq!(error.path.as_deref(), Some("version"));
        assert!(error.message.contains(&version.to_string()), "{}", error.message);
        assert!(error.message.contains("expected 1"));
    }

    // Wrong JSON type for version is a parse error, not a validation error.
    for bad in [r#"{"version":-1}"#, r#"{"version":"1"}"#, r#"{"version":1.5}"#] {
        let errors = parse(bad).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "input {bad}");
    }
}

#[test]
fn resolution_bounds() {
    let cases: &[(u32, u32, &[(&str, &str)])] = &[
        (0, 720, &[("settings.width", error_code::SETTINGS)]),
        (8193, 720, &[("settings.width", error_code::SETTINGS)]),
        (8192, 720, &[]),
        (1, 720, &[]),
        (640, 0, &[("settings.height", error_code::SETTINGS)]),
        (640, 8193, &[("settings.height", error_code::SETTINGS)]),
        (640, 8192, &[]),
        (
            0,
            0,
            &[
                ("settings.width", error_code::SETTINGS),
                ("settings.height", error_code::SETTINGS),
            ],
        ),
        (u32::MAX, 720, &[("settings.width", error_code::SETTINGS)]),
    ];
    for (width, height, expected) in cases {
        let doc = json!({"settings": {"width": width, "height": height}});
        let result = parse_value(&doc);
        let expected_paths: Vec<&str> = expected.iter().map(|(path, _)| *path).collect();
        let expected_codes: Vec<&str> = expected.iter().map(|(_, code)| *code).collect();
        match result {
            Ok(scene) => {
                assert!(expected.is_empty(), "width {width} height {height} should be valid");
                assert_eq!(scene.settings.width, *width);
                assert_eq!(scene.settings.height, *height);
            }
            Err(errors) => {
                assert!(
                    !expected.is_empty(),
                    "width {width} height {height} should be valid, got {errors}"
                );
                assert_eq!(paths(&errors), expected_paths, "width {width} height {height}");
                assert_eq!(codes(&errors), expected_codes, "width {width} height {height}");
                for error in errors.iter() {
                    assert!(
                        error.message.contains(&width.to_string())
                            || error.message.contains(&height.to_string()),
                        "message should mention the bad dimension: {error}"
                    );
                }
            }
        }
    }

    // Values outside u32 fail at parse time rather than validation (u32::MAX + 1).
    let errors = parse(r#"{"settings":{"width":4294967296}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    let errors = parse(r#"{"settings":{"width":-1}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
}

#[test]
fn clear_color_bounds_and_typed_non_finite_values() {
    // JSON cannot encode NaN/Inf, so negative and out-of-range values are the
    // only violations reachable through JSON.
    let negative = json!({"settings": {"clear_color": [-0.1, 0.0, 0.0]}});
    let errors = parse_value(&negative).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::SETTINGS.to_string()]);
    assert_eq!(paths(&errors), vec!["settings.clear_color[0]".to_string()]);
    assert!(errors.first().unwrap().message.contains("non-negative"));

    // Zero, -0.0 and values > 1.0 are all accepted: only non-negativity is checked.
    // OBSERVATION: clear_color has no upper bound (unlike material base_color in
    // [0, 1]); `[2.0, 0.0, 0.0]` validates even though it is an HDR-ish color.
    for color in [
        json!([0.0, 0.0, 0.0]),
        json!([-0.0, 0.0, 0.0]),
        json!([2.0, 0.0, 0.0]),
        json!([1.0, 1.0, 1.0]),
    ] {
        let doc = json!({"settings": {"clear_color": color}});
        let scene = parse_value(&doc).unwrap_or_else(|errors| panic!("{color} -> {errors}"));
        assert!(scene.settings.clear_color.iter().all(|c| c.is_finite() && *c >= 0.0));
    }

    // Non-finite components can only enter through the typed API.
    let mut scene = parse("{}").unwrap();
    scene.settings.clear_color = [f32::NAN, f32::INFINITY, -1.0];
    let errors = scene.validate();
    assert_eq!(
        codes(&errors),
        vec![
            error_code::SETTINGS.to_string(),
            error_code::SETTINGS.to_string(),
            error_code::SETTINGS.to_string(),
        ]
    );
    assert_eq!(
        paths(&errors),
        vec![
            "settings.clear_color[0]".to_string(),
            "settings.clear_color[1]".to_string(),
            "settings.clear_color[2]".to_string(),
        ]
    );

    // Wrong arity is a parse error, not a validation error.
    let errors = parse(r#"{"settings":{"clear_color":[0.0,0.0]}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    let errors = parse(r#"{"settings":{"clear_color":"black"}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
}

#[test]
fn active_camera_explicit_and_fallback_resolution() {
    // First active camera in id order wins; inactive cameras are skipped.
    let doc = json!({
        "entities": {
            "a": {"camera": {"active": false}},
            "b": {"camera": {"active": true}},
            "c": {"camera": {"active": true}}
        }
    });
    let scene = parse_value(&doc).unwrap();
    assert_eq!(scene.active_camera().map(|(id, _)| id), Some("b"));

    // Explicit selection wins even when the chosen camera's `active` flag is false.
    let mut doc = doc;
    doc["settings"] = json!({"active_camera": "a"});
    let scene = parse_value(&doc).unwrap();
    assert_eq!(scene.active_camera().map(|(id, _)| id), Some("a"));
    doc["settings"] = json!({"active_camera": "c"});
    let scene = parse_value(&doc).unwrap();
    assert_eq!(scene.active_camera().map(|(id, _)| id), Some("c"));

    // Explicit selection of a non-camera entity is rejected by validation, and
    // the resolver returns None for such a hand-built scene.
    let mut doc = doc;
    doc["settings"] = json!({"active_camera": "hero"});
    doc["entities"]["hero"] = json!({});
    let errors = parse_value(&doc).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::CAMERA.to_string()]);
    assert_eq!(paths(&errors), vec!["settings.active_camera".to_string()]);
    assert!(errors.first().unwrap().message.contains("has no camera component"));
    let mut scene = parse("{}").unwrap();
    scene.settings.active_camera = Some("hero".to_string());
    assert!(scene.active_camera().is_none());

    // Unknown explicit id: validation error, resolver returns None.
    let errors = parse(r#"{"entities":{},"settings":{"active_camera":"ghost"}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::CAMERA.to_string()]);
    assert_eq!(paths(&errors), vec!["settings.active_camera".to_string()]);
    assert!(errors.first().unwrap().message.contains("unknown entity 'ghost'"));
    let mut scene = parse("{}").unwrap();
    scene.settings.active_camera = Some("ghost".to_string());
    assert!(scene.active_camera().is_none());

    // Fallback order follows the BTreeMap id order, not insertion order.
    let doc = json!({
        "entities": {
            "z": {"camera": {}},
            "a": {"camera": {}},
            "m": {"camera": {"active": false}}
        }
    });
    let scene = parse_value(&doc).unwrap();
    assert_eq!(scene.active_camera().map(|(id, _)| id), Some("a"));

    // No active camera at all, or no camera entity at all, resolves to None.
    let scene = parse_value(&json!({"entities": {"a": {"camera": {"active": false}}}})).unwrap();
    assert!(scene.active_camera().is_none());
    let scene = parse_value(&json!({
        "entities": {"a": {"mesh": {"primitive": "cube", "material": "m"}}},
        "materials": {"m": {}}
    }))
    .unwrap();
    assert!(scene.active_camera().is_none());
    assert!(Scene::default().active_camera().is_none());
}

#[test]
fn nested_unknown_fields_are_parse_errors() {
    let mutations: Vec<(&str, Box<dyn Fn(&mut Value)>)> = vec![
        ("scene top level", Box::new(|doc| doc["mystery"] = json!(true))),
        ("settings", Box::new(|doc| doc["settings"]["fov"] = json!(70.0))),
        ("entity", Box::new(|doc| doc["entities"]["hero"]["weight"] = json!(1.0))),
        ("transform", Box::new(|doc| doc["entities"]["hero"]["transform"]["w"] = json!(1.0))),
        ("camera", Box::new(|doc| doc["entities"]["camera"]["camera"]["lens"] = json!("wide"))),
        ("directional light", Box::new(|doc| doc["entities"]["sun"]["light"]["range"] = json!(2.0))),
        ("point light", Box::new(|doc| doc["entities"]["lamp"]["light"]["angle"] = json!(30.0))),
        ("mesh", Box::new(|doc| doc["entities"]["hero"]["mesh"]["uv"] = json!(true))),
        ("material", Box::new(|doc| doc["materials"]["steel"]["clearcoat"] = json!(0.5))),
        ("light type variant", Box::new(|doc| doc["entities"]["sun"]["light"]["type"] = json!("spot"))),
        ("primitive variant", Box::new(|doc| doc["entities"]["hero"]["mesh"]["primitive"] = json!("pyramid"))),
    ];

    for (label, mutate) in mutations {
        let mut doc = base();
        mutate(&mut doc);
        let errors = parse_value(&doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "{label}");
        let error = errors.first().unwrap();
        let path = error.path.as_deref().unwrap_or_default();
        assert!(path.starts_with("line "), "{label}: path {path:?}");
        assert!(
            error.message.contains("unknown field") || error.message.contains("unknown variant"),
            "{label}: {}",
            error.message
        );
    }

    // Missing required fields in nested structs are also parse errors.
    for (label, doc) in [
        ("mesh without material", json!({"entities": {"e": {"mesh": {"primitive": "cube"}}}})),
        ("light without color", json!({"entities": {"e": {"light": {"type": "directional", "intensity": 1.0}}}})),
        ("point light without range is fine", json!({"entities": {"e": {"light": {"type": "point", "color": [1.0, 1.0, 1.0], "intensity": 1.0}}}})),
    ] {
        let result = parse_value(&doc);
        if label.starts_with("point light without") {
            assert!(result.is_ok(), "{label}: {result:?}");
        } else {
            let errors = result.unwrap_err();
            assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "{label}");
        }
    }
}

#[test]
fn id_boundaries_and_scene_reporting() {
    // Valid ids.
    for id in ["a", "_", "A1", "a-b", "a_b", "hero_cube-01", "a-", "a--", "A".repeat(64).as_str()] {
        assert!(is_valid_id(id), "expected valid id {id:?}");
    }
    let id64 = "a".repeat(64);
    let id65 = "a".repeat(65);
    assert!(is_valid_id(&id64));
    assert!(!is_valid_id(&id65), "65 chars exceeds the 64-byte limit");

    // Invalid ids: empty, bad first char, dots, whitespace, non-ASCII, 65+ chars.
    let unicode_id = "英雄";
    let mixed_id = "hero熊";
    let accented_id = "café";
    let cases = [
        String::new(),
        "1hero".to_string(),
        "-hero".to_string(),
        "hero.cube".to_string(),
        "hero cube".to_string(),
        "hero\tcube".to_string(),
        "hero\ncube".to_string(),
        "hero/cube".to_string(),
        "hero@cube".to_string(),
        unicode_id.to_string(),
        mixed_id.to_string(),
        accented_id.to_string(),
        id65.clone(),
    ];
    for id in &cases {
        assert!(!is_valid_id(id), "expected invalid id {id:?}");
    }
    // A 64-char id where the 64th char is non-ASCII is still invalid (byte length
    // > 64 and non-ASCII char).
    assert!(!is_valid_id(&format!("{}é", "a".repeat(63))));

    // Entity id: 64 chars accepted, 65 chars reported as E002 with the id in the path.
    let doc64 = json!({"entities": {id64.clone(): {}}});
    let scene = parse_value(&doc64).unwrap();
    assert!(scene.entities.contains_key(&id64));
    let doc65 = json!({"entities": {id65.clone(): {}}});
    let errors = parse_value(&doc65).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::ID.to_string()]);
    assert_eq!(paths(&errors), vec![format!("entities.{id65}")]);
    assert!(errors.first().unwrap().message.contains("invalid entity id"));

    // Material id: same 64/65 boundary; the material error message is terser
    // (no pattern in the text) but still E002.
    let doc64 = json!({"materials": {id64.clone(): {}}});
    assert!(parse_value(&doc64).is_ok());
    let doc65 = json!({"materials": {id65.clone(): {}}});
    let errors = parse_value(&doc65).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::ID.to_string()]);
    assert_eq!(paths(&errors), vec![format!("materials.{id65}")]);
    assert!(errors.first().unwrap().message.contains("invalid material id"));

    // Unicode / whitespace entity ids are reported too.
    for bad in [unicode_id, "hero cube", "hero.cube"] {
        let doc = json!({"entities": {bad: {}}});
        let errors = parse_value(&doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::ID.to_string()], "id {bad:?}");
        assert_eq!(paths(&errors), vec![format!("entities.{bad}")]);
    }
}

#[test]
fn material_reference_errors_are_collected_per_entity() {
    let doc = json!({
        "entities": {
            "gamma": {"mesh": {"primitive": "cube", "material": "nope_g"}},
            "alpha": {"mesh": {"primitive": "sphere", "material": "nope_a"}},
            "beta": {"mesh": {"primitive": "plane", "material": "nope_a"}},
            "ok": {"mesh": {"primitive": "cube", "material": "steel"}}
        },
        "materials": {"steel": {}}
    });
    let errors = parse_value(&doc).unwrap_err();
    // One error per entity, in deterministic BTreeMap id order.
    assert_eq!(
        codes(&errors),
        vec![
            error_code::MATERIAL_REF.to_string(),
            error_code::MATERIAL_REF.to_string(),
            error_code::MATERIAL_REF.to_string(),
        ]
    );
    assert_eq!(
        paths(&errors),
        vec![
            "entities.alpha.mesh.material".to_string(),
            "entities.beta.mesh.material".to_string(),
            "entities.gamma.mesh.material".to_string(),
        ]
    );
    let alpha = errors.first().unwrap();
    assert!(alpha.message.contains("entity 'alpha'"));
    assert!(alpha.message.contains("nope_a"));
    assert!(alpha.message.contains("unknown material"));
    assert!(alpha.hint.as_deref().unwrap().contains("materials.nope_a"));
    assert!(paths(&errors).iter().all(|path| !path.starts_with("entities.ok")));

    // An invalid material id in the map plus a dangling reference: entity errors
    // are emitted before material-map errors.
    let bad_material_id = "m".repeat(65);
    let doc = json!({
        "entities": {
            "a": {"mesh": {"primitive": "cube", "material": "nope"}},
            "b": {"mesh": {"primitive": "cube", "material": bad_material_id}}
        },
        "materials": {bad_material_id.clone(): {}}
    });
    let errors = parse_value(&doc).unwrap_err();
    // "b" references an existing (but badly named) material, so only "a" is a
    // MATERIAL_REF; the material id itself is E002.
    assert_eq!(
        codes(&errors),
        vec![error_code::MATERIAL_REF.to_string(), error_code::ID.to_string()]
    );
    assert_eq!(paths(&errors), vec!["entities.a.mesh.material".to_string(), format!("materials.{bad_material_id}")]);

    // An empty material name is simply a missing reference.
    let errors = parse(r#"{"entities":{"a":{"mesh":{"primitive":"cube","material":""}}}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::MATERIAL_REF.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.a.mesh.material".to_string()]);
}

#[test]
fn validate_reports_all_sections_in_deterministic_order() {
    let doc = json!({
        "version": 99,
        "revision": 1,
        "settings": {
            "width": 0,
            "height": 0,
            "clear_color": [-1.0, -2.0, 2.0],
            "active_camera": "ghost"
        },
        "materials": {
            "m": {
                "base_color": [0.5, 0.5, 0.5, 1.0],
                "metallic": 2.0,
                "roughness": 0.0,
                "emissive": [-1.0, 0.0, 0.0]
            }
        },
        "entities": {
            "a": {
                "tags": ["ok", ""],
                "light": {"type": "directional", "color": [1.0, 1.0, 1.0], "intensity": -1.0}
            },
            "b": {
                "name": "   ",
                "tags": [""],
                "transform": {"scale": [0.0, 1.0, 1.0]},
                "camera": {"fov_deg": 0.0},
                "mesh": {"primitive": "cube", "material": "missing"}
            },
            "bad.id": {}
        }
    });
    let errors = parse_value(&doc).unwrap_err();
    let actual: Vec<(String, String)> = errors
        .iter()
        .map(|error| (error.code.clone(), error.path.clone().unwrap_or_default()))
        .collect();
    let expected: Vec<(&str, &str)> = vec![
        (error_code::SCHEMA_VERSION, "version"),
        (error_code::SETTINGS, "settings.width"),
        (error_code::SETTINGS, "settings.height"),
        (error_code::SETTINGS, "settings.clear_color[0]"),
        (error_code::SETTINGS, "settings.clear_color[1]"),
        (error_code::CAMERA, "settings.active_camera"),
        (error_code::ENTITY, "entities.a.tags[1]"),
        (error_code::LIGHT, "entities.a.light.intensity"),
        (error_code::ENTITY, "entities.b.name"),
        (error_code::ENTITY, "entities.b.tags[0]"),
        (error_code::VALUE, "entities.b.transform.scale"),
        (error_code::CAMERA, "entities.b.camera.fov_deg"),
        (error_code::MATERIAL_REF, "entities.b.mesh.material"),
        (error_code::ID, "entities.bad.id"),
        (error_code::MATERIAL, "materials.m.metallic"),
        (error_code::MATERIAL, "materials.m.roughness"),
        (error_code::VALUE, "materials.m.emissive[0]"),
    ];
    let expected: Vec<(String, String)> = expected
        .into_iter()
        .map(|(code, path)| (code.to_string(), path.to_string()))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(errors.len(), 17);

    // SceneErrors helpers stay consistent with the collected list.
    assert!(!errors.is_empty());
    assert_eq!(errors.first().unwrap().code, error_code::SCHEMA_VERSION);
    let json_value = errors.to_json_value();
    assert_eq!(json_value.as_array().unwrap().len(), errors.len());
    let rendered = errors.to_string();
    assert!(rendered.contains("[E001]"));
    assert!(rendered.lines().count() == errors.len());
}

#[test]
fn large_scene_serialization_is_deterministic() {
    const ENTITY_COUNT: usize = 60;
    const MATERIAL_COUNT: usize = 55;

    fn shuffled(n: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..n).collect();
        // Deterministic Fisher-Yates so the test never depends on the `rand` crate.
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for i in (1..n).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let j = ((state >> 33) as usize) % (i + 1);
            order.swap(i, j);
        }
        order
    }

    fn build(material_order: &[usize], entity_order: &[usize]) -> Scene {
        let mut scene = Scene::default();
        for &index in material_order {
            scene.materials.insert(
                format!("m{index:02}"),
                Material {
                    metallic: (index % 10) as f32 / 10.0,
                    roughness: 0.25 + (index % 5) as f32 / 10.0,
                    ..Material::default()
                },
            );
        }
        for &index in entity_order {
            scene.entities.insert(
                format!("e{index:02}"),
                Entity {
                    name: Some(format!("Entity {index}")),
                    tags: vec![format!("group{}", index % 7), "bulk".to_string()],
                    transform: Transform {
                        translation: [index as f32, (index % 3) as f32, -(index as f32)],
                        rotation_euler_deg: [0.0, (index % 90) as f32, 0.0],
                        scale: [1.0, 1.0, 1.0],
                    },
                    mesh: Some(MeshRenderer {
                        primitive: match index % 3 {
                            0 => Primitive::Cube,
                            1 => Primitive::Sphere,
                            _ => Primitive::Plane,
                        },
                        material: format!("m{:02}", index % MATERIAL_COUNT),
                        cast_shadow: index % 2 == 0,
                    }),
                    hidden: index % 11 == 0,
                    ..Entity::default()
                },
            );
        }
        scene
    }

    let shuffled_materials = shuffled(MATERIAL_COUNT);
    let shuffled_entities = shuffled(ENTITY_COUNT);
    // Sanity: the permutation is not the identity order.
    assert_ne!(shuffled_entities, (0..ENTITY_COUNT).collect::<Vec<_>>());
    assert_ne!(shuffled_materials, (0..MATERIAL_COUNT).collect::<Vec<_>>());

    let scrambled = build(&shuffled_materials, &shuffled_entities);
    let sorted = build(
        &(0..MATERIAL_COUNT).collect::<Vec<_>>(),
        &(0..ENTITY_COUNT).collect::<Vec<_>>(),
    );
    assert!(scrambled.validate().is_empty());
    assert_eq!(scrambled, sorted, "BTreeMap equality is insertion-order independent");

    // Canonical JSON is byte-identical regardless of insertion order.
    let scrambled_json = scrambled.to_json_string_pretty();
    let sorted_json = sorted.to_json_string_pretty();
    assert_eq!(scrambled_json, sorted_json);
    assert_eq!(scrambled_json.len(), sorted_json.len());

    // Keys appear in ascending lexicographic order in the serialized text.
    let mut cursor = 0;
    for index in 0..ENTITY_COUNT {
        let needle = format!("\"e{index:02}\":");
        let found = scrambled_json[cursor..]
            .find(&needle)
            .unwrap_or_else(|| panic!("missing entity key {needle} in serialized JSON"));
        cursor += found + needle.len();
    }
    let mut cursor = 0;
    for index in 0..MATERIAL_COUNT {
        let needle = format!("\"m{index:02}\":");
        let found = scrambled_json[cursor..]
            .find(&needle)
            .unwrap_or_else(|| panic!("missing material key {needle} in serialized JSON"));
        cursor += found + needle.len();
    }

    // The pretty JSON round-trips exactly.
    let reparsed: Scene = serde_json::from_str(&scrambled_json).unwrap();
    assert_eq!(reparsed, scrambled);
    assert_eq!(reparsed.entities.len(), ENTITY_COUNT);
    assert_eq!(reparsed.materials.len(), MATERIAL_COUNT);
}

#[test]
fn diff_order_and_u64_max_revision() {
    // Revision u64::MAX survives JSON round-trips and is copied verbatim into a diff.
    let before = parse(r#"{"revision":18446744073709551615}"#).unwrap();
    assert_eq!(before.revision, u64::MAX);
    let mut after = before.clone();
    after.revision = u64::MAX;
    let diff = before.diff(&after);
    assert_eq!(diff.revision_before, u64::MAX);
    assert_eq!(diff.revision_after, u64::MAX);
    assert!(!diff.version_changed);
    assert!(!diff.settings_changed);
    assert!(diff.added_entities.is_empty());
    assert!(diff.removed_entities.is_empty());
    assert!(diff.changed_entities.is_empty());
    assert!(diff.added_materials.is_empty());
    assert!(diff.removed_materials.is_empty());
    assert!(diff.changed_materials.is_empty());
    let diff_value = serde_json::to_value(&diff).unwrap();
    assert_eq!(diff_value["revision_before"].as_u64(), Some(u64::MAX));
    assert_eq!(diff_value["revision_after"].as_u64(), Some(u64::MAX));
    // Empty change lists are skipped when serialized.
    assert!(diff_value.get("added_entities").is_none());
    assert!(diff_value.get("changed_materials").is_none());

    // u64::MAX + 1 is out of range for the JSON deserializer.
    let errors = parse(r#"{"revision":18446744073709551616}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    let errors = parse(r#"{"revision":-1}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);

    // Diff list ordering follows BTreeMap key order even when changes are inserted
    // in scrambled order.
    let mut base_doc = json!({"entities": {}, "materials": {}});
    for index in 0..4 {
        base_doc["entities"][format!("c{index:02}")] = json!({"name": format!("old {index}")});
        base_doc["entities"][format!("r{index:02}")] = json!({"name": format!("remove {index}")});
        base_doc["entities"][format!("k{index:02}")] = json!({"name": format!("keep {index}")});
        base_doc["materials"][format!("c{index:02}")] = json!({"metallic": 0.0});
        base_doc["materials"][format!("r{index:02}")] = json!({"metallic": 0.0});
    }
    let before = parse_value(&base_doc).unwrap();
    let mut after = before.clone();
    for index in (0..4).rev() {
        after.entities.remove(&format!("r{index:02}"));
        after.entities.get_mut(&format!("c{index:02}")).unwrap().name = Some(format!("new {index}"));
        after.entities.insert(format!("a{index:02}"), Entity::default());
        after.materials.remove(&format!("r{index:02}"));
        after.materials.get_mut(&format!("c{index:02}")).unwrap().metallic = 0.5;
        after.materials.insert(format!("a{index:02}"), Material::default());
    }
    let diff = before.diff(&after);
    assert_eq!(
        diff.added_entities,
        vec!["a00".to_string(), "a01".to_string(), "a02".to_string(), "a03".to_string()]
    );
    assert_eq!(
        diff.removed_entities,
        vec!["r00".to_string(), "r01".to_string(), "r02".to_string(), "r03".to_string()]
    );
    assert_eq!(
        diff.changed_entities,
        vec!["c00".to_string(), "c01".to_string(), "c02".to_string(), "c03".to_string()]
    );
    assert_eq!(
        diff.added_materials,
        vec!["a00".to_string(), "a01".to_string(), "a02".to_string(), "a03".to_string()]
    );
    assert_eq!(
        diff.changed_materials,
        vec!["c00".to_string(), "c01".to_string(), "c02".to_string(), "c03".to_string()]
    );
    assert_eq!(
        diff.removed_materials,
        vec!["r00".to_string(), "r01".to_string(), "r02".to_string(), "r03".to_string()]
    );
    // The diff is a pure summary; it does not mutate either scene.
    assert_eq!(before.entities.len(), 12);
    assert_eq!(after.entities.len(), 12);
}

#[test]
fn diff_reports_version_settings_and_entity_field_changes() {
    let scene = parse_value(&base()).unwrap();

    // A diff of a scene with itself is empty.
    let empty = scene.diff(&scene);
    assert_eq!(empty.revision_before, 1);
    assert_eq!(empty.revision_after, 1);
    assert!(!empty.version_changed);
    assert!(!empty.settings_changed);
    let value = serde_json::to_value(&empty).unwrap();
    assert_eq!(
        value,
        json!({
            "revision_before": 1,
            "revision_after": 1,
            "version_changed": false,
            "settings_changed": false
        })
    );

    // Version and settings changes are separate booleans.
    let mut after = scene.clone();
    after.version = 2;
    after.settings.active_camera = None;
    let diff = scene.diff(&after);
    assert!(diff.version_changed);
    assert!(diff.settings_changed);
    assert_eq!(diff.changed_entities, Vec::<String>::new());

    // Every entity field participates in equality: hidden, name, tags order, mesh.
    let mut after = scene.clone();
    after.entities.get_mut("hero").unwrap().hidden = true;
    assert_eq!(scene.diff(&after).changed_entities, vec!["hero".to_string()]);

    let mut after = scene.clone();
    after.entities.get_mut("hero").unwrap().name = None;
    assert_eq!(scene.diff(&after).changed_entities, vec!["hero".to_string()]);

    let mut after = scene.clone();
    after.entities.get_mut("hero").unwrap().tags = vec!["player".to_string(), "extra".to_string()];
    assert_eq!(scene.diff(&after).changed_entities, vec!["hero".to_string()]);

    // Tag order is significant (Vec equality): reordering counts as a change.
    let mut left = scene.clone();
    left.entities.get_mut("hero").unwrap().tags = vec!["a".to_string(), "b".to_string()];
    let mut right = left.clone();
    right.entities.get_mut("hero").unwrap().tags = vec!["b".to_string(), "a".to_string()];
    assert_eq!(left.diff(&right).changed_entities, vec!["hero".to_string()]);

    // Materials: changed, added, removed; and the reverse direction swaps
    // added/removed while keeping changed.
    let mut after = scene.clone();
    after.materials.get_mut("steel").unwrap().roughness = 0.4;
    after.materials.insert("rubber".to_string(), Material::default());
    let diff = scene.diff(&after);
    assert_eq!(diff.changed_materials, vec!["steel".to_string()]);
    assert_eq!(diff.added_materials, vec!["rubber".to_string()]);
    assert!(diff.removed_materials.is_empty());
    let reverse = after.diff(&scene);
    assert_eq!(reverse.changed_materials, vec!["steel".to_string()]);
    assert_eq!(reverse.removed_materials, vec!["rubber".to_string()]);
    assert!(reverse.added_materials.is_empty());

    // A default-constructed entity inserted into the scene is reported as added.
    let mut after = scene.clone();
    after.entities.insert("floor".to_string(), Entity::default());
    assert_eq!(scene.diff(&after).added_entities, vec!["floor".to_string()]);
    assert_eq!(after.diff(&scene).removed_entities, vec!["floor".to_string()]);
}

#[test]
fn scale_negative_zero_and_non_finite_boundaries() {
    // Negative finite scale is allowed by validation: only zero and non-finite
    // values are rejected. OBSERVATION: negative scale mirrors geometry; this
    // is deliberate (`non-zero`) rather than a range check.
    for scale in [
        json!([-1.0, 1.0, 1.0]),
        json!([-1.0, -2.0, -3.0]),
        json!([-0.001, 0.001, 1.0]),
    ] {
        let doc = json!({"entities": {"hero": {"transform": {"scale": scale}}}});
        let scene = parse_value(&doc).unwrap_or_else(|errors| panic!("{scale} -> {errors}"));
        assert_eq!(scene.entities["hero"].transform.scale.len(), 3);
    }

    // Zero in any component is rejected (including -0.0, which compares equal to 0).
    for scale in [json!([0.0, 1.0, 1.0]), json!([1.0, -0.0, 1.0]), json!([0.0, 0.0, 0.0])] {
        let doc = json!({"entities": {"hero": {"transform": {"scale": scale}}}});
        let errors = parse_value(&doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::VALUE.to_string()], "scale {scale}");
        assert_eq!(paths(&errors), vec!["entities.hero.transform.scale".to_string()]);
        assert!(errors.first().unwrap().message.contains("non-zero"));
    }

    // Non-finite translation/rotation/scale components can only enter via typed
    // APIs; each component is reported with its index.
    let mut scene = parse_value(&base()).unwrap();
    {
        let hero = scene.entities.get_mut("hero").unwrap();
        hero.transform.translation[1] = f32::NAN;
        hero.transform.rotation_euler_deg[2] = f32::NEG_INFINITY;
        hero.transform.scale[0] = f32::INFINITY;
    }
    let errors = scene.validate();
    assert_eq!(
        codes(&errors),
        vec![
            error_code::VALUE.to_string(),
            error_code::VALUE.to_string(),
            error_code::VALUE.to_string(),
        ]
    );
    assert_eq!(
        paths(&errors),
        vec![
            "entities.hero.transform.translation[1]".to_string(),
            "entities.hero.transform.rotation_euler_deg[2]".to_string(),
            "entities.hero.transform.scale[0]".to_string(),
        ]
    );
    assert!(errors.iter().all(|error| error.message.contains("finite")));

    // A NaN scale is reported once as non-finite (the zero check ignores NaN).
    let mut scene = parse_value(&base()).unwrap();
    scene.entities.get_mut("hero").unwrap().transform.scale = [f32::NAN, 1.0, 1.0];
    let errors = scene.validate();
    assert_eq!(codes(&errors), vec![error_code::VALUE.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.hero.transform.scale[0]".to_string()]);

    // Large finite values are accepted for translation/rotation/scale.
    let doc = json!({"entities": {"hero": {"transform": {
        "translation": [1.0e30, -1.0e30, 0.0],
        "rotation_euler_deg": [360.0, -720.0, 1080.0],
        "scale": [1.0e20, -1.0e20, 2.0]
    }}}});
    assert!(parse_value(&doc).is_ok());
}

#[test]
fn camera_fov_near_far_aspect_boundaries() {
    fn camera_doc(camera: Value) -> Value {
        json!({"entities": {"cam": {"camera": camera}}})
    }
    fn first_error(doc: &Value) -> SceneError {
        let errors = parse_value(doc).unwrap_err();
        errors.first().unwrap().clone()
    }

    // fov must be strictly inside (0, 180).
    for fov in [0.0, 180.0, -1.0, 180.0001, 200.0, 1.0e39] {
        let error = first_error(&camera_doc(json!({"fov_deg": fov})));
        assert_eq!(error.code, error_code::CAMERA, "fov {fov}");
        assert_eq!(error.path.as_deref(), Some("entities.cam.camera.fov_deg"), "fov {fov}");
        assert!(error.message.contains("fov_deg"), "fov {fov}: {}", error.message);
    }
    for fov in [0.001, 1.0, 60.0, 90.0, 179.999] {
        let doc = camera_doc(json!({"fov_deg": fov}));
        assert!(parse_value(&doc).is_ok(), "fov {fov} should be valid");
    }

    // near must be finite and > 0; far must be finite and > near.
    let error = first_error(&camera_doc(json!({"near": 0.0})));
    assert_eq!(error.path.as_deref(), Some("entities.cam.camera.near"));
    let error = first_error(&camera_doc(json!({"near": -0.5})));
    assert_eq!(error.path.as_deref(), Some("entities.cam.camera.near"));

    let error = first_error(&camera_doc(json!({"near": 1.0, "far": 1.0})));
    assert_eq!(error.code, error_code::CAMERA);
    assert_eq!(error.path.as_deref(), Some("entities.cam.camera.far"));
    let error = first_error(&camera_doc(json!({"near": 2.0, "far": 1.0})));
    assert_eq!(error.path.as_deref(), Some("entities.cam.camera.far"));
    let error = first_error(&camera_doc(json!({"far": 0.0})));
    assert_eq!(error.path.as_deref(), Some("entities.cam.camera.far"));
    // near == 0 also makes far <= near unsatisfiable when far == 0: two errors.
    let errors = parse_value(&camera_doc(json!({"near": 0.0, "far": 0.0}))).unwrap_err();
    assert_eq!(paths(&errors), vec!["entities.cam.camera.near".to_string(), "entities.cam.camera.far".to_string()]);
    // A tiny valid range is accepted.
    assert!(parse_value(&camera_doc(json!({"near": 0.0001, "far": 0.0002}))).is_ok());

    // aspect is optional: absent or null means "derive from output"; when set it
    // must be finite and > 0.
    assert!(parse_value(&camera_doc(json!({"aspect": null}))).is_ok());
    let scene = parse_value(&camera_doc(json!({"aspect": null}))).unwrap();
    assert_eq!(scene.entities["cam"].camera.as_ref().unwrap().aspect, None);
    for aspect in [0.0, -1.0, 1.0e39] {
        let error = first_error(&camera_doc(json!({"aspect": aspect})));
        assert_eq!(error.path.as_deref(), Some("entities.cam.camera.aspect"), "aspect {aspect}");
        assert_eq!(error.code, error_code::CAMERA);
    }
    assert!(parse_value(&camera_doc(json!({"aspect": 1.5}))).is_ok());
    assert!(parse_value(&camera_doc(json!({"aspect": 0.01}))).is_ok());

    // Non-finite values via the typed API are rejected with the same codes.
    let mut scene = parse("{}").unwrap();
    scene.entities.insert(
        "cam".to_string(),
        Entity {
            camera: Some(Camera {
                fov_deg: f32::NAN,
                ..Camera::default()
            }),
            ..Entity::default()
        },
    );
    let errors = scene.validate();
    assert_eq!(codes(&errors), vec![error_code::CAMERA.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.cam.camera.fov_deg".to_string()]);

    let mut scene = parse("{}").unwrap();
    scene.entities.insert(
        "cam".to_string(),
        Entity {
            camera: Some(Camera {
                fov_deg: 180.0,
                near: f32::INFINITY,
                far: f32::NAN,
                aspect: Some(f32::NAN),
                active: true,
            }),
            ..Entity::default()
        },
    );
    let errors = scene.validate();
    assert_eq!(
        paths(&errors),
        vec![
            "entities.cam.camera.fov_deg".to_string(),
            "entities.cam.camera.near".to_string(),
            "entities.cam.camera.far".to_string(),
            "entities.cam.camera.aspect".to_string(),
        ]
    );

    // near/far are not nullable: JSON null is a parse error.
    for camera in [json!({"near": null}), json!({"far": null}), json!({"fov_deg": null})] {
        let errors = parse_value(&camera_doc(camera)).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    }
}

#[test]
fn light_boundaries() {
    fn light_doc(light: Value) -> Value {
        json!({"entities": {"l": {"light": light}}})
    }
    fn directional(color: Value, intensity: Value) -> Value {
        light_doc(json!({"type": "directional", "color": color, "intensity": intensity}))
    }
    fn point(color: Value, intensity: Value, range: Value) -> Value {
        light_doc(json!({"type": "point", "color": color, "intensity": intensity, "range": range}))
    }

    // intensity: finite and >= 0. Zero and -0.0 are accepted.
    assert!(parse_value(&directional(json!([1.0, 1.0, 1.0]), json!(0.0))).is_ok());
    assert!(parse_value(&directional(json!([1.0, 1.0, 1.0]), json!(-0.0))).is_ok());
    let errors = parse_value(&directional(json!([1.0, 1.0, 1.0]), json!(-0.1))).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::LIGHT.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.l.light.intensity".to_string()]);

    // color: finite and non-negative; no upper bound (HDR-style light colors allowed).
    let errors = parse_value(&directional(json!([-0.1, 0.0, 0.0]), json!(1.0))).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::VALUE.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.l.light.color[0]".to_string()]);
    assert!(parse_value(&directional(json!([2.0, 3.0, 4.0]), json!(1.0))).is_ok());

    // Point light range: optional; when present it must be finite and > 0.
    assert!(parse_value(&point(json!([1.0, 1.0, 1.0]), json!(1.0), json!(null))).is_ok());
    assert!(parse_value(&point(json!([1.0, 1.0, 1.0]), json!(1.0), json!(0.5))).is_ok());
    for range in [json!(0.0), json!(-1.0)] {
        let errors = parse_value(&point(json!([1.0, 1.0, 1.0]), json!(1.0), range)).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::LIGHT.to_string()]);
        assert_eq!(paths(&errors), vec!["entities.l.light.range".to_string()]);
    }

    // A directional light with `range` is a parse error (deny_unknown_fields).
    let errors = parse_value(&directional(json!([1.0, 1.0, 1.0]), json!(1.0))).unwrap();
    assert!(errors.entities["l"].light.is_some());
    let doc = json!({"entities": {"l": {"light": {
        "type": "directional", "color": [1.0, 1.0, 1.0], "intensity": 1.0, "range": 5.0
    }}}});
    let errors = parse_value(&doc).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);

    // Missing required fields are parse errors; unknown light type is a parse error.
    let errors = parse_value(&light_doc(json!({"type": "directional"}))).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    let errors = parse_value(&light_doc(json!({"type": "spot", "color": [1.0, 1.0, 1.0], "intensity": 1.0}))).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);

    // Typed non-finite values are rejected.
    let mut scene = parse("{}").unwrap();
    scene.entities.insert(
        "l".to_string(),
        Entity {
            light: Some(Light::Point {
                color: [1.0, 1.0, 1.0],
                intensity: f32::NAN,
                range: Some(f32::INFINITY),
            }),
            ..Entity::default()
        },
    );
    let errors = scene.validate();
    assert_eq!(
        codes(&errors),
        vec![error_code::LIGHT.to_string(), error_code::LIGHT.to_string()]
    );
    assert_eq!(
        paths(&errors),
        vec![
            "entities.l.light.intensity".to_string(),
            "entities.l.light.range".to_string(),
        ]
    );

    // Light accessors work for both variants.
    let scene = parse_value(&base()).unwrap();
    let sun = scene.entities["sun"].light.as_ref().unwrap();
    assert_eq!(sun.color(), [1.0, 1.0, 1.0]);
    assert_eq!(sun.intensity(), 1.0);
    let lamp = scene.entities["lamp"].light.as_ref().unwrap();
    assert_eq!(lamp.intensity(), 1.0);
    assert!(matches!(lamp, Light::Point { range: Some(5.0), .. }));
}

#[test]
fn material_boundaries() {
    fn material_doc(material: Value) -> Value {
        json!({"materials": {"m": material}})
    }
    fn validate_material(material: Value) -> Result<Scene, SceneErrors> {
        parse_value(&material_doc(material))
    }

    // Empty material uses defaults and is valid.
    let scene = validate_material(json!({})).unwrap();
    assert_eq!(scene.materials["m"], Material::default());
    assert_eq!(scene.materials["m"].base_color, [0.8, 0.8, 0.8, 1.0]);
    assert_eq!(scene.materials["m"].metallic, 0.0);
    assert_eq!(scene.materials["m"].roughness, 0.5);
    assert_eq!(scene.materials["m"].emissive, [0.0, 0.0, 0.0]);

    // base_color components must be finite and in [0, 1]; 0, 1 and -0.0 are fine.
    assert!(validate_material(json!({"base_color": [0.0, 0.0, 0.0, 0.0]})).is_ok());
    assert!(validate_material(json!({"base_color": [1.0, 1.0, 1.0, 1.0]})).is_ok());
    assert!(validate_material(json!({"base_color": [-0.0, 0.0, 0.0, 1.0]})).is_ok());
    for value in [-0.1, 1.0001, 2.0] {
        let errors = validate_material(json!({"base_color": [value, 0.0, 0.0, 1.0]})).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::MATERIAL.to_string()], "base_color {value}");
        assert_eq!(paths(&errors), vec!["materials.m.base_color[0]".to_string()]);
    }

    // metallic: finite and in [0, 1].
    assert!(validate_material(json!({"metallic": 0.0})).is_ok());
    assert!(validate_material(json!({"metallic": 1.0})).is_ok());
    assert!(validate_material(json!({"metallic": -0.0})).is_ok());
    for value in [-0.1, 1.1, 2.0] {
        let errors = validate_material(json!({"metallic": value})).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::MATERIAL.to_string()], "metallic {value}");
        assert_eq!(paths(&errors), vec!["materials.m.metallic".to_string()]);
    }

    // roughness: finite and in (0, 1]; zero is rejected.
    assert!(validate_material(json!({"roughness": 1.0})).is_ok());
    assert!(validate_material(json!({"roughness": 0.001})).is_ok());
    for value in [0.0, -0.0, -0.1, 1.1] {
        let errors = validate_material(json!({"roughness": value})).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::MATERIAL.to_string()], "roughness {value}");
        assert_eq!(paths(&errors), vec!["materials.m.roughness".to_string()]);
    }

    // emissive: finite and non-negative; no upper bound.
    assert!(validate_material(json!({"emissive": [0.0, 0.0, 0.0]})).is_ok());
    assert!(validate_material(json!({"emissive": [2.0, 3.0, 4.0]})).is_ok());
    assert!(validate_material(json!({"emissive": [-0.0, 0.0, 0.0]})).is_ok());
    let errors = validate_material(json!({"emissive": [-0.1, 0.0, 0.0]})).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::VALUE.to_string()]);
    assert_eq!(paths(&errors), vec!["materials.m.emissive[0]".to_string()]);

    // Multiple simultaneous material problems are all collected, in field order
    // (base_color, metallic, roughness, emissive).
    let errors = validate_material(json!({
        "base_color": [-1.0, 2.0, 0.0, 1.0],
        "metallic": 1.5,
        "roughness": 0.0,
        "emissive": [-1.0, 0.0, 0.0]
    }))
    .unwrap_err();
    assert_eq!(
        paths(&errors),
        vec![
            "materials.m.base_color[0]".to_string(),
            "materials.m.base_color[1]".to_string(),
            "materials.m.metallic".to_string(),
            "materials.m.roughness".to_string(),
            "materials.m.emissive[0]".to_string(),
        ]
    );
    assert_eq!(
        codes(&errors),
        vec![
            error_code::MATERIAL.to_string(),
            error_code::MATERIAL.to_string(),
            error_code::MATERIAL.to_string(),
            error_code::MATERIAL.to_string(),
            error_code::VALUE.to_string(),
        ]
    );

    // Typed non-finite values (NaN/Inf are not expressible in JSON).
    let mut scene = parse("{}").unwrap();
    scene.materials.insert(
        "m".to_string(),
        Material {
            base_color: [f32::NAN, 0.0, 0.0, 1.0],
            metallic: f32::INFINITY,
            roughness: f32::NAN,
            emissive: [f32::NAN, 0.0, 0.0],
            ..Material::default()
        },
    );
    let errors = scene.validate();
    assert_eq!(
        codes(&errors),
        vec![
            error_code::MATERIAL.to_string(),
            error_code::MATERIAL.to_string(),
            error_code::MATERIAL.to_string(),
            error_code::VALUE.to_string(),
        ]
    );
    assert_eq!(
        paths(&errors),
        vec![
            "materials.m.base_color[0]".to_string(),
            "materials.m.metallic".to_string(),
            "materials.m.roughness".to_string(),
            "materials.m.emissive[0]".to_string(),
        ]
    );

    // Wrong shapes are parse errors.
    for bad in [
        json!({"base_color": [0.0, 0.0, 0.0]}),
        json!({"base_color": [0.0, 0.0, 0.0, 1.0, 1.0]}),
        json!({"emissive": [0.0, 0.0]}),
        json!({"metallic": "high"}),
    ] {
        let errors = validate_material(bad.clone()).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "material {bad}");
    }
}

#[test]
fn entity_name_tag_and_description_boundaries() {
    // Name: optional; when present it must not be blank after trimming.
    for name in ["", " ", "   ", "\t", "\n", " \t\n "] {
        let doc = json!({"entities": {"e": {"name": name}}});
        let errors = parse_value(&doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::ENTITY.to_string()], "name {name:?}");
        assert_eq!(paths(&errors), vec!["entities.e.name".to_string()]);
        assert!(errors.first().unwrap().message.contains("must not be empty"));
    }
    // Names are NOT trimmed: surrounding whitespace is preserved.
    for name in ["Hero", " Hero ", "  two words  ", "🎮"] {
        let doc = json!({"entities": {"e": {"name": name}}});
        let scene = parse_value(&doc).unwrap_or_else(|errors| panic!("name {name:?} -> {errors}"));
        assert_eq!(scene.entities["e"].name.as_deref(), Some(name));
    }
    // null and omission both mean "no name".
    let scene = parse(r#"{"entities":{"e":{"name":null}}}"#).unwrap();
    assert_eq!(scene.entities["e"].name, None);
    let scene = parse(r#"{"entities":{"e":{}}}"#).unwrap();
    assert_eq!(scene.entities["e"].name, None);

    // Tags: each tag must be non-blank; the failing index is reported.
    for tags in [json!([""]), json!([" "]), json!(["\t\n"])] {
        let doc = json!({"entities": {"e": {"tags": tags}}});
        let errors = parse_value(&doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::ENTITY.to_string()], "tags {tags}");
        assert_eq!(paths(&errors), vec!["entities.e.tags[0]".to_string()]);
        assert!(errors.first().unwrap().message.contains("tags must not be empty"));
    }
    let errors = parse(r#"{"entities":{"e":{"tags":["ok","","also ok"," "]}}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::ENTITY.to_string(), error_code::ENTITY.to_string()]);
    assert_eq!(paths(&errors), vec!["entities.e.tags[1]".to_string(), "entities.e.tags[3]".to_string()]);
    // Tags are not trimmed either.
    let scene = parse(r#"{"entities":{"e":{"tags":[" padded "]}}}"#).unwrap();
    assert_eq!(scene.entities["e"].tags, vec![" padded ".to_string()]);
    let scene = parse(r#"{"entities":{"e":{"tags":[]}}}"#).unwrap();
    assert!(scene.entities["e"].tags.is_empty());

    // OBSERVATION: `description` has no blank check at all (unlike name/tags).
    for description in ["", "   ", " anything "] {
        let doc = json!({"entities": {"e": {"description": description}}});
        let scene = parse_value(&doc).unwrap_or_else(|errors| panic!("description {description:?} -> {errors}"));
        assert_eq!(scene.entities["e"].description.as_deref(), Some(description));
    }
    let scene = parse(r#"{"entities":{"e":{"description":null}}}"#).unwrap();
    assert_eq!(scene.entities["e"].description, None);
}

#[test]
fn defaults_roundtrip_and_omitted_fields() {
    // Minimal scene: all defaults are filled in.
    let scene = parse("{}").unwrap();
    assert_eq!(scene.settings.width, 1280);
    assert_eq!(scene.settings.height, 720);
    assert_eq!(scene.settings.clear_color, [0.02, 0.02, 0.03]);
    assert_eq!(scene.settings.active_camera, None);
    assert_eq!(scene.entities.len(), 0);
    assert_eq!(scene.materials.len(), 0);

    // Default serialization omits absent optional fields but keeps required defaults.
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(value["version"], 1);
    assert_eq!(value["revision"], 0);
    assert!(value["settings"].get("active_camera").is_none());
    assert_eq!(value["settings"]["width"], 1280);
    assert_eq!(value["settings"]["height"], 720);
    assert_eq!(value["entities"], json!({}));
    assert_eq!(value["materials"], json!({}));

    // Entity with all defaults: optional components omitted, required defaults kept.
    let scene = parse(r#"{"entities":{"e":{}}}"#).unwrap();
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    let entity = &value["entities"]["e"];
    for omitted in ["name", "description", "camera", "light", "mesh"] {
        assert!(entity.get(omitted).is_none(), "{omitted} should be skipped when absent");
    }
    for omitted in ["translation", "rotation_euler_deg", "scale"] {
        if omitted == "rotation_euler_deg" {
            assert!(entity["transform"].get(omitted).is_none(), "zero rotation is skipped");
        } else {
            assert!(entity["transform"].get(omitted).is_some(), "{omitted} is always serialized");
        }
    }
    assert_eq!(entity["tags"], json!([]));
    assert_eq!(entity["hidden"], false);
    assert_eq!(entity["transform"]["translation"], json!([0.0, 0.0, 0.0]));
    assert_eq!(entity["transform"]["scale"], json!([1.0, 1.0, 1.0]));
    // Round-trip still equals the original (omitted = default).
    let reparsed: Scene = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(reparsed, scene);

    // Camera: active defaults to true and is always serialized; aspect is skipped
    // when None and present when set.
    let scene = parse(r#"{"entities":{"c":{"camera":{}}}}"#).unwrap();
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    let camera = &value["entities"]["c"]["camera"];
    assert_eq!(camera["fov_deg"], 60.0);
    assert_eq!(camera["near"], 0.1);
    assert_eq!(camera["far"], 1000.0);
    assert_eq!(camera["active"], true);
    assert!(camera.get("aspect").is_none());

    // Material default fields are all serialized (no skip).
    let scene = parse(r#"{"materials":{"m":{}}}"#).unwrap();
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(
        value["materials"]["m"],
        json!({
            "base_color": [0.8, 0.8, 0.8, 1.0],
            "metallic": 0.0,
            "roughness": 0.5,
            "emissive": [0.0, 0.0, 0.0]
        })
    );

    // Mesh cast_shadow defaults to true and is serialized; point light range is
    // omitted when None.
    let scene = parse(
        r#"{"entities":{"e":{"mesh":{"primitive":"cube","material":"m"}},
            "l":{"light":{"type":"point","color":[1.0,1.0,1.0],"intensity":1.0}}},
            "materials":{"m":{}}}"#,
    )
    .unwrap();
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(value["entities"]["e"]["mesh"]["cast_shadow"], true);
    assert_eq!(value["entities"]["e"]["mesh"]["primitive"], "cube");
    assert_eq!(value["entities"]["l"]["light"]["type"], "point");
    assert!(value["entities"]["l"]["light"].get("range").is_none());

    // Transform rotation is serialized as soon as it is non-zero and round-trips.
    let scene = parse(r#"{"entities":{"e":{"transform":{"rotation_euler_deg":[0.0,45.0,0.0]}}}}"#).unwrap();
    let value: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(value["entities"]["e"]["transform"]["rotation_euler_deg"], json!([0.0, 45.0, 0.0]));
    let reparsed: Scene = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(reparsed, scene);
}

#[test]
fn duplicate_json_keys_are_rejected() {
    // Duplicate *map* keys (entity / material ids) must not silently last-win:
    // the earlier object would be dropped without validation ever seeing it.
    // Duplicate struct fields are rejected through the same E000 + JSON-path
    // mechanism (previously serde reported "duplicate field" with a line/column).
    let cases: &[(&str, &str)] = &[
        (
            r#"{"entities": {"a": {"name": "first"}, "a": {"name": "second"}}}"#,
            "entities.a",
        ),
        (
            r#"{"materials": {"m": {"metallic": 0.0}, "m": {"metallic": 0.5}}}"#,
            "materials.m",
        ),
        (
            r#"{"runtime": {"fps": 8}, "runtime": {"fps": 12}}"#,
            "runtime",
        ),
        (r#"{"settings": {}, "settings": {}}"#, "settings"),
        (r#"{"revision": 1, "revision": 2}"#, "revision"),
        (r#"{"version": 1, "version": 1}"#, "version"),
        (r#"{"settings": {"width": 640, "width": 1280}}"#, "settings.width"),
        (
            r#"{"entities": {"a": {"name": "one", "name": "two"}}}"#,
            "entities.a.name",
        ),
        (
            r#"{"materials": {"m": {"metallic": 0.1, "metallic": 0.2}}}"#,
            "materials.m.metallic",
        ),
        (
            r#"{"entities": {"a": {"camera": {"fov_deg": 60.0, "fov_deg": 90.0}}}}"#,
            "entities.a.camera.fov_deg",
        ),
        (r#"{"entities": {}, "entities": {}}"#, "entities"),
        (
            r#"{"materials": {"m": {"pattern": {"kind": "checker", "kind": "dots"}}}}"#,
            "materials.m.pattern.kind",
        ),
        (r#"{"runtime": {"fps": 8, "fps": 12}}"#, "runtime.fps"),
        (
            r#"{"entities": {"a": {"motion": {"orbit": {"center": [0, 0, 0], "center": [1, 0, 0]}}}}}"#,
            "entities.a.motion.orbit.center",
        ),
    ];
    for (doc, expected_path) in cases {
        let errors = parse(doc).unwrap_err();
        assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()], "doc {doc}");
        let error = errors.first().unwrap();
        assert_eq!(error.path.as_deref(), Some(*expected_path), "doc {doc}: {error}");
        assert!(
            error.message.contains("duplicate"),
            "doc {doc}: {}",
            error.message
        );
        assert!(
            error.hint.as_deref().is_some_and(|hint| hint.contains("unique")),
            "doc {doc}: hint {:?}",
            error.hint
        );
    }

    // Rejection happens before semantic validation: a duplicated invalid id is
    // a duplicate-key E000 (not E002), and a duplicate key never reaches the
    // last-wins map.
    let errors = parse(r#"{"entities": {"bad.id": {}, "bad.id": {}}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    assert_eq!(errors.first().unwrap().path.as_deref(), Some("entities.bad.id"));
    assert!(errors.first().unwrap().message.contains("duplicate"));

    // Duplicate keys inside unknown/ignored objects are still rejected (a
    // generator or editor must not silently drop one of them).
    let errors = parse(r#"{"mystery": {"x": 1, "x": 2}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE.to_string()]);
    assert_eq!(errors.first().unwrap().path.as_deref(), Some("mystery.x"));
    assert!(errors.first().unwrap().message.contains("duplicate"));

    // Valid scenes without duplicate keys still parse and validate.
    let scene = parse_value(&base()).unwrap();
    assert!(scene.validate().is_empty());
}

#[test]
fn strict_json_applies_to_direct_serde_entry_points_too() {
    // The custom `Deserialize` for `Scene` runs the same strict pass, so callers
    // using `serde_json::from_str::<Scene>` / `from_value::<Scene>` cannot bypass
    // the object-only / duplicate-key rules either.
    let err = serde_json::from_str::<Scene>("[]").unwrap_err();
    let message = err.to_string();
    assert!(message.contains("found an array"), "{message}");
    assert!(message.contains("at `$`"), "{message}");

    let err = serde_json::from_str::<Scene>(r#"{"entities": {"a": {}, "a": {}}}"#).unwrap_err();
    let message = err.to_string();
    assert!(message.contains("duplicate object key `a`"), "{message}");
    assert!(message.contains("entities.a"), "{message}");

    for bad in [
        json!({"settings": []}),
        json!({"entities": {"hero": []}}),
        json!({"materials": {"m": {"pattern": []}}}),
    ] {
        let err = Scene::from_json_str(&bad.to_string()).unwrap_err();
        assert_eq!(codes(&err), vec![error_code::PARSE.to_string()]);
        let err = serde_json::from_value::<Scene>(bad.clone()).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("found an array"), "{bad}: {message}");
    }

    // Valid documents still round-trip through direct serde.
    let scene = parse_value(&base()).unwrap();
    let direct: Scene = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(direct, scene);

    // The internal mirror type never leaks into user-facing messages.
    for bad in ["null", "\"scene\""] {
        let errors = parse(bad).unwrap_err();
        let error = errors.first().unwrap();
        assert!(error.path.as_deref().unwrap_or_default().starts_with("line "));
        assert!(
            !error.message.contains("SceneMirror"),
            "input {bad}: {}",
            error.message
        );
    }
}

#[test]
fn f32_json_overflow_behavior() {
    // 1e39 fits in f64 but overflows f32 to +inf. serde_json parses the number
    // and the f32 cast yields infinity, so the document reaches scene validation
    // and is rejected as a non-finite SETTINGS value (E007), not as E000.
    // OBSERVATION: the error is a validation error even though the bad value was
    // supplied as JSON text; the message does not mention overflow.
    let doc = json!({"settings": {"clear_color": [0.0, 1.0e39_f64, 0.0]}});
    let errors = parse_value(&doc).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::SETTINGS.to_string()]);
    assert_eq!(paths(&errors), vec!["settings.clear_color[1]".to_string()]);
    assert!(errors
        .first()
        .unwrap()
        .message
        .contains("must be finite and non-negative"));

    // The same overflow when set through the typed API is always a validation
    // error, never a parse error.
    let mut scene = parse("{}").unwrap();
    scene.settings.clear_color[2] = f32::INFINITY;
    let errors = scene.validate();
    assert_eq!(codes(&errors), vec![error_code::SETTINGS.to_string()]);
    assert_eq!(paths(&errors), vec!["settings.clear_color[2]".to_string()]);
}
