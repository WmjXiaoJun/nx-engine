//! P2-48 / RFC 0060: `CameraShot.fade_s` — optional per-shot transition override.
//!
//! `fade_s` is omitted from JSON while `None` (follow the Studio's global
//! crossfade preference), accepts 0.0 (hard cut for this shot) and is validated
//! as finite within 0..=2 seconds. `duration_s` and the other shot fields are
//! unchanged.

use nx_scene::*;
use serde_json::Value;

const SHOTS: &str = r#"{
  "entities": { "camera": { "camera": {} } },
  "materials": {},
  "shots": [
    { "id": "wide", "name": "Wide", "camera_id": "camera", "translation": [3.2, 1.65, 4.6], "rotation_euler_deg": [-4, 34.8, 0], "duration_s": 1.5, "fade_s": 0.2 },
    { "id": "close", "name": "Close", "camera_id": "camera", "translation": [0.2, 3.2, 7.6], "rotation_euler_deg": [-16, 8, 0], "duration_s": 0.2 },
    { "id": "cut", "name": "Cut", "camera_id": "camera", "duration_s": 1.5, "fade_s": 0 }
  ]
}"#;

fn scene_with_fade(fade: &str) -> String {
    format!(
        r#"{{"entities":{{"camera":{{"camera":{{}}}}}},"materials":{{}},"shots":[{{"id":"a","name":"A","camera_id":"camera","duration_s":1.5,"fade_s":{fade}}}]}}"#
    )
}

#[test]
fn shot_fade_s_parses_round_trips_and_is_omitted_when_none() {
    let scene = Scene::from_json_str(SHOTS).unwrap();
    assert_eq!(scene.shots.len(), 3);
    assert_eq!(scene.shots[0].fade_s, Some(0.2));
    assert_eq!(scene.shots[1].fade_s, None);
    assert_eq!(scene.shots[2].fade_s, Some(0.0));

    let json: Value = serde_json::from_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(json["shots"][0]["fade_s"].as_f64(), Some(0.2));
    assert!(
        json["shots"][1].get("fade_s").is_none(),
        "None must be omitted from JSON, got: {}",
        json["shots"][1]
    );
    assert_eq!(
        json["shots"][2]["fade_s"].as_f64(),
        Some(0.0),
        "explicit 0 (hard cut) must be preserved, not omitted"
    );

    let reparsed = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(scene, reparsed);
}

#[test]
fn shot_fade_s_bounds_zero_and_two_are_accepted() {
    for fade in ["0", "2", "0.0", "1.25", "2.0"] {
        let scene = Scene::from_json_str(&scene_with_fade(fade)).unwrap();
        assert_eq!(
            scene.shots[0].fade_s,
            Some(fade.parse::<f32>().unwrap()),
            "fade_s accepted: {fade}"
        );
    }
}

#[test]
fn shot_fade_s_out_of_range_is_rejected_at_its_path() {
    for fade in ["-0.01", "-1", "2.01", "3", "20"] {
        let errors = Scene::from_json_str(&scene_with_fade(fade)).unwrap_err();
        let error = errors
            .iter()
            .find(|error| error.path.as_deref() == Some("shots[0].fade_s"))
            .unwrap_or_else(|| panic!("no shots[0].fade_s error for fade_s={fade}: {errors}"));
        assert!(
            error.message.contains("fade_s must be in 0..=2"),
            "unexpected message for fade_s={fade}: {}",
            error.message
        );
        assert_eq!(error.code, "E005", "fade_s uses the VALUE code");
    }
}

#[test]
fn shot_duration_range_and_unknown_shot_fields_are_unchanged() {
    // Adding fade_s must not relax the existing duration or strict decode rules.
    let errors = Scene::from_json_str(
        r#"{"entities":{"camera":{"camera":{}}},"materials":{},"shots":[{"id":"a","name":"A","camera_id":"camera","duration_s":0.1}]}"#,
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.path.as_deref() == Some("shots[0].duration_s")),
        "{errors}"
    );

    let errors = Scene::from_json_str(
        r#"{"entities":{"camera":{"camera":{}}},"materials":{},"shots":[{"id":"a","name":"A","camera_id":"camera","duration_s":1.5,"fade_s":0.2,"fade":1}]}"#,
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("unknown field") && error.message.contains("fade")),
        "unknown shot field must still be rejected: {errors}"
    );
}
