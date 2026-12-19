use nx_scene::*;

const BASE: &str = r#"{
  "version": 1,
  "revision": 0,
  "settings": { "width": 640, "height": 360, "clear_color": [0.01, 0.01, 0.02] },
  "materials": { "steel": { "base_color": [0.5, 0.55, 0.6, 1.0], "metallic": 0.8, "roughness": 0.3 } },
  "entities": {
    "camera": { "camera": { "fov_deg": 45.0, "near": 0.1, "far": 100.0 }, "transform": { "translation": [0.0, 1.0, 4.0] } },
    "hero": { "mesh": { "primitive": "cube", "material": "steel" }, "transform": { "translation": [0.0, 0.5, 0.0] } }
  }
}"#;

#[test]
fn bloom_defaults_false_and_is_omitted_when_not_set() {
    let scene = Scene::from_json_str(BASE).expect("base scene");
    assert!(!scene.settings.bloom);
    let json = scene.to_json_string_pretty();
    assert!(!json.contains("\"bloom\""), "false bloom must stay off the wire: {json}");
}

#[test]
fn bloom_true_parses_roundtrips_and_reaches_the_renderer_settings() {
    let mut value: serde_json::Value = serde_json::from_str(BASE).unwrap();
    value["settings"]["bloom"] = serde_json::json!(true);
    let scene = Scene::from_json_str(&value.to_string()).expect("bloom scene");
    assert!(scene.settings.bloom);
    let json = scene.to_json_string_pretty();
    assert!(json.contains("\"bloom\": true"), "{json}");
    let reparsed: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(scene, reparsed);
}

#[test]
fn bloom_rejects_non_boolean_values() {
    let mut value: serde_json::Value = serde_json::from_str(BASE).unwrap();
    value["settings"]["bloom"] = serde_json::json!("yes");
    assert!(Scene::from_json_str(&value.to_string()).is_err());
    value["settings"]["bloom"] = serde_json::json!(1);
    assert!(Scene::from_json_str(&value.to_string()).is_err());
}

#[test]
fn unknown_settings_keys_are_still_rejected_with_bloom_opt_in() {
    let mut value: serde_json::Value = serde_json::from_str(BASE).unwrap();
    value["settings"]["bloom"] = serde_json::json!(true);
    value["settings"]["bloom_radius"] = serde_json::json!(2.0);
    let error = Scene::from_json_str(&value.to_string()).expect_err("unknown setting must fail");
    assert!(
        error.iter().any(|item| {
            item.path.as_deref().is_some_and(|path| path.contains("bloom_radius"))
                || item.message.contains("bloom_radius")
        }),
        "unexpected error: {error:?}"
    );
}
