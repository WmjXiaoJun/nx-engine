//! P2-48 / RFC 0060: `set shots` accepts the optional `fade_s` override,
//! child-path updates set/clear it (0 = hard cut, null = follow global), and
//! out-of-range values are rejected with the existing validation path.

use nx_commands::*;
use serde_json::{json, Value};

const SAMPLE: &str = r#"{ "entities": { "camera": { "camera": {} } }, "materials": {} }"#;

fn store() -> SceneStore {
    SceneStore::from_json_str(SAMPLE).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

#[test]
fn set_shots_fade_s_round_trips_child_paths_and_undo() {
    let mut store = store();
    let revision = store.revision();
    let shots = json!([
        {
            "id": "wide", "name": "Wide", "camera_id": "camera",
            "translation": [3.2, 1.65, 4.6], "rotation_euler_deg": [-4.0, 34.8, 0.0],
            "duration_s": 1.5, "fade_s": 0.2
        },
        { "id": "close", "name": "Close", "camera_id": "camera", "duration_s": 0.2 }
    ]);
    let outcome = store
        .apply(&batch(json!({
            "expected_revision": revision,
            "ops": [{"op": "set", "path": "shots", "value": shots}]
        })))
        .unwrap();
    assert_eq!(outcome.revision, revision + 1);
    assert_eq!(store.scene().shots.len(), 2);
    assert_eq!(store.scene().shots[0].fade_s, Some(0.2));
    assert_eq!(store.scene().shots[1].fade_s, None);

    let json: Value = serde_json::from_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(json["shots"][0]["fade_s"].as_f64(), Some(0.2));
    assert!(
        json["shots"][1].get("fade_s").is_none(),
        "an absent override must stay omitted: {}",
        json["shots"][1]
    );

    // Child path: 0 = hard cut for this shot.
    store
        .apply(&batch(json!({
            "expected_revision": store.revision(),
            "ops": [{"op": "set", "path": "shots.1.fade_s", "value": 0}]
        })))
        .unwrap();
    assert_eq!(store.scene().shots[1].fade_s, Some(0.0));
    let json: Value = serde_json::from_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(json["shots"][1]["fade_s"].as_f64(), Some(0.0));

    // null clears the override back to follow-global.
    store
        .apply(&batch(json!({
            "expected_revision": store.revision(),
            "ops": [{"op": "set", "path": "shots.1.fade_s", "value": null}]
        })))
        .unwrap();
    assert_eq!(store.scene().shots[1].fade_s, None);

    // Undo the null, the 0, and the original set; redo restores the override.
    store.undo().unwrap();
    assert_eq!(store.scene().shots[1].fade_s, Some(0.0));
    store.undo().unwrap();
    assert_eq!(store.scene().shots[1].fade_s, None);
    store.undo().unwrap();
    assert!(store.scene().shots.is_empty());
    store.redo().unwrap();
    assert_eq!(store.scene().shots[0].fade_s, Some(0.2));
    assert_eq!(store.scene().shots[1].fade_s, None);
}

#[test]
fn set_shots_fade_s_out_of_range_is_rejected_without_committing() {
    for fade in [-0.01_f64, 2.01, 3.0] {
        let mut store = store();
        let revision = store.revision();
        let error = store
            .apply(&batch(json!({
                "expected_revision": revision,
                "ops": [{"op": "set", "path": "shots", "value": [{
                    "id": "a", "name": "A", "camera_id": "camera",
                    "duration_s": 1.5, "fade_s": fade
                }]}]
            })))
            .unwrap_err();
        assert_eq!(error.code, code::VALIDATION);
        assert_eq!(error.path.as_deref(), Some("shots[0].fade_s"));
        assert!(
            error.message.contains("fade_s must be in 0..=2"),
            "unexpected message for fade_s={fade}: {}",
            error.message
        );
        assert_eq!(store.revision(), revision, "failed apply must not commit");
        assert!(store.scene().shots.is_empty());
    }
}

#[test]
fn set_shots_fade_s_rejects_bad_scalar_types() {
    let mut store = store();
    let revision = store.revision();
    let error = store
        .apply(&batch(json!({
            "expected_revision": revision,
            "ops": [{"op": "set", "path": "shots", "value": [{
                "id": "a", "name": "A", "camera_id": "camera",
                "duration_s": 1.5, "fade_s": "0.2"
            }]}]
        })))
        .unwrap_err();
    assert!(
        error.code == code::VALIDATION || error.code == code::DESERIALIZE,
        "unexpected code: {} ({})",
        error.code,
        error.message
    );
    assert_eq!(store.revision(), revision);
    assert!(store.scene().shots.is_empty());
}
