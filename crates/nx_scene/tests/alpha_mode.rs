use nx_scene::*;
use serde_json::json;

fn scene_with_material(material: serde_json::Value) -> String {
    json!({
        "version": 1,
        "revision": 0,
        "settings": { "width": 640, "height": 360, "clear_color": [0.01, 0.01, 0.02] },
        "materials": { "veil": material },
        "entities": {
            "camera": { "camera": { "fov_deg": 45.0, "near": 0.1, "far": 100.0 }, "transform": { "translation": [0.0, 1.0, 4.0] } },
            "sheet": { "mesh": { "primitive": "cube", "material": "veil" }, "transform": { "translation": [0.0, 1.0, 0.0] } }
        }
    })
    .to_string()
}

#[test]
fn alpha_mode_is_optional_omitted_and_roundtrips() {
    let plain = Scene::from_json_str(&scene_with_material(json!({"base_color": [0.5, 0.5, 0.5, 1.0]}))).unwrap();
    assert_eq!(plain.materials["veil"].alpha_mode, None);
    assert!(!plain.to_json_string_pretty().contains("alpha_mode"));

    let material: Material = serde_json::from_value(json!({
        "base_color": [0.1, 0.4, 0.5, 0.13],
        "roughness": 0.22,
        "alpha_mode": "blend"
    }))
    .unwrap();
    assert_eq!(material.alpha_mode, Some(AlphaModeSetting::Blend));
    let scene = Scene::from_json_str(&scene_with_material(json!({
        "base_color": [0.1, 0.4, 0.5, 0.13],
        "roughness": 0.22,
        "alpha_mode": "blend"
    })))
    .unwrap();
    let json = scene.to_json_string_pretty();
    assert!(json.contains("\"alpha_mode\": \"blend\""), "{json}");
    let reparsed: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(scene, reparsed);
}

#[test]
fn alpha_mode_rejects_unknown_values() {
    let bad = scene_with_material(json!({"base_color": [1, 1, 1, 1], "alpha_mode": "screen"}));
    assert!(Scene::from_json_str(&bad).is_err());
}
