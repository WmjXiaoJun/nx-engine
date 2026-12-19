use nx_scene::*;
use serde_json::json;

fn base() -> serde_json::Value {
    json!({
        "version": 1,
        "revision": 0,
        "settings": { "width": 640, "height": 360, "clear_color": [0.01, 0.01, 0.02] },
        "telemetry": {
            "temp": { "unit": "C", "samples": [ {"t": 0.0, "v": 40.0}, {"t": 1.0, "v": 90.0} ] }
        },
        "materials": {},
        "entities": {
            "camera": { "camera": { "fov_deg": 45.0, "near": 0.1, "far": 100.0 }, "transform": { "translation": [0.0, 1.0, 4.0] } }
        }
    })
}

#[test]
fn overlays_parse_validate_roundtrip_and_default_omitted() {
    let plain = Scene::from_json_str(&base().to_string()).unwrap();
    assert!(plain.overlays.is_empty());
    assert!(!plain.to_json_string_pretty().contains("\"overlays\""));

    let mut value = base();
    value["overlays"] = json!({
        "temp_hud": {
            "channel": "temp",
            "format": "{value:.0} C",
            "position": [0.5, 1.0, 0.2],
            "rotation_euler_deg": [0.0, 30.0, 0.0],
            "world_height": 0.08,
            "erase": [0.3, 0.12],
            "background": [0.03, 0.1, 0.16],
            "color": [0.9, 0.96, 1.0],
            "alert_color": [1.0, 0.45, 0.32],
            "alert_above": 80.0
        }
    });
    let scene = Scene::from_json_str(&value.to_string()).expect("overlay scene validates");
    let overlay = scene.overlays.get("temp_hud").unwrap();
    assert_eq!(overlay.channel, "temp");
    assert_eq!(overlay.world_height, 0.08);
    assert_eq!(overlay.erase, Some([0.3, 0.12]));
    let json = scene.to_json_string_pretty();
    assert!(json.contains("\"overlays\""), "{json}");
    let reparsed: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(scene, reparsed);
    assert_eq!(scene.telemetry["temp"].value_at(1.0), Some(90.0));
}

#[test]
fn overlay_rejects_unknown_channel_and_missing_value_placeholder() {
    let mut value = base();
    value["overlays"] = json!({
        "bad_channel": { "channel": "missing", "format": "{value:.0}" }
    });
    let error = Scene::from_json_str(&value.to_string()).expect_err("unknown channel must fail");
    assert!(
        error
            .iter()
            .any(|item| item.code == error_code::TELEMETRY && item.path.as_deref() == Some("overlays.bad_channel.channel")),
        "{error:?}"
    );

    let mut value = base();
    value["overlays"] = json!({
        "bad_format": { "channel": "temp", "format": "TEMP" }
    });
    let error = Scene::from_json_str(&value.to_string()).expect_err("missing placeholder must fail");
    assert!(
        error
            .iter()
            .any(|item| item.path.as_deref() == Some("overlays.bad_format.format")),
        "{error:?}"
    );
}

#[test]
fn overlay_rejects_unknown_fields_and_bad_ranges() {
    let mut value = base();
    value["overlays"] = json!({
        "o": { "channel": "temp", "format": "{value}", "bogus": 1 }
    });
    assert!(Scene::from_json_str(&value.to_string()).is_err());

    let mut value = base();
    value["overlays"] = json!({
        "o": { "channel": "temp", "format": "{value}", "world_height": 0.0 }
    });
    assert!(Scene::from_json_str(&value.to_string()).is_err());

    let mut value = base();
    value["overlays"] = json!({
        "o": { "channel": "temp", "format": "{value}", "erase": [0.0, 0.2] }
    });
    assert!(Scene::from_json_str(&value.to_string()).is_err());
}
