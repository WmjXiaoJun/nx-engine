use nx_scene::{
    Motion, Orbit, RuntimeSettings, Scene, Transform, error_code,
};
use serde_json::json;

fn base_doc() -> serde_json::Value {
    json!({
        "settings": {"width": 320, "height": 180},
        "entities": {
            "cam": {"camera": {}},
            "hero": {"mesh": {"primitive": "cube", "material": "m"}}
        },
        "materials": {"m": {}}
    })
}

fn scene_with(extra: serde_json::Value) -> Scene {
    let mut doc = base_doc();
    for (key, value) in extra.as_object().unwrap() {
        doc[key] = value.clone();
    }
    // Deserialize directly so validation-order tests can inspect `validate()`.
    serde_json::from_value(doc).expect("runtime test scene JSON")
}

fn paths(scene: &Scene) -> Vec<String> {
    scene
        .validate()
        .into_iter()
        .filter_map(|error| error.path)
        .collect()
}

fn approx(a: [f32; 3], b: [f32; 3]) {
    for (x, y) in a.iter().zip(b.iter()) {
        assert!((x - y).abs() < 1e-4, "{a:?} != {b:?}");
    }
}

#[test]
fn runtime_and_motion_are_optional_and_roundtrip() {
    let plain = Scene::from_json_str(&base_doc().to_string()).unwrap();
    assert!(plain.runtime.is_none());
    assert!(!plain.has_motion());
    assert!(!plain.supports_runtime_preview());
    let plain_json = plain.to_json_string_pretty();
    assert!(!plain_json.contains("\"runtime\""));
    assert!(!plain_json.contains("\"motion\""));

    let doc = json!({
        "settings": {"width": 320, "height": 180},
        "runtime": {"fps": 6, "duration_s": 1.5, "loop": false},
        "entities": {
            "cam": {"camera": {}},
            "hero": {
                "mesh": {"primitive": "cube", "material": "m"},
                "motion": {
                    "spin_deg_per_s": [0.0, 90.0, 0.0],
                    "orbit": {"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 90.0}
                }
            }
        },
        "materials": {"m": {}}
    });
    let scene = Scene::from_json_str(&doc.to_string()).unwrap();
    let runtime = scene.runtime.clone().unwrap();
    assert_eq!(runtime.fps, 6);
    assert_eq!(runtime.duration_s, 1.5);
    assert!(!runtime.looping);
    assert!(scene.has_motion());
    assert!(scene.supports_runtime_preview());
    let motion = scene.entities["hero"].motion.as_ref().unwrap();
    assert_eq!(motion.spin_deg_per_s, [0.0, 90.0, 0.0]);
    assert_eq!(motion.orbit.as_ref().unwrap().speed_deg_per_s, 90.0);

    // Round-trip: runtime, loop (JSON keyword), motion and orbit survive.
    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(scene, again);
    let value = serde_json::to_value(&scene).unwrap();
    assert_eq!(value["runtime"]["loop"], false);
    assert_eq!(value["entities"]["hero"]["motion"]["orbit"]["speed_deg_per_s"], 90.0);

    // Empty runtime block and empty motion use documented defaults.
    let defaults = scene_with(json!({
        "runtime": {},
        "entities": {
            "cam": {"camera": {}},
            "hero": {"motion": {}}
        }
    }));
    let runtime = defaults.runtime.clone().unwrap();
    assert_eq!(runtime, RuntimeSettings::default());
    assert_eq!(runtime.fps, 8);
    assert_eq!(runtime.duration_s, 2.0);
    assert!(runtime.looping);
    assert_eq!(
        defaults.entities["hero"].motion.as_ref().unwrap(),
        &Motion::default()
    );
    assert!(defaults.validate().is_empty());
}

#[test]
fn preview_times_are_deterministic_and_bounded() {
    let four = RuntimeSettings {
        fps: 4,
        duration_s: 1.0,
        looping: true,
    };
    assert_eq!(four.frame_count(), 4);
    assert_eq!(four.sample_times(), vec![0.0, 0.25, 0.5, 0.75]);

    let quick = RuntimeSettings {
        fps: 4,
        duration_s: 1.1,
        looping: true,
    };
    assert_eq!(quick.frame_count(), 5);
    assert_eq!(quick.sample_times(), vec![0.0, 0.25, 0.5, 0.75, 1.0]);

    // Minimum two samples even for a one-frame-per-second, one-second config.
    let slow = RuntimeSettings {
        fps: 1,
        duration_s: 1.0,
        looping: false,
    };
    assert_eq!(slow.frame_count(), 2);
    assert_eq!(slow.sample_times(), vec![0.0, 1.0]);

    // Maximum validated: 12 fps × 4 s = 48 frames, last sample = 47/12 s.
    let max = RuntimeSettings {
        fps: 12,
        duration_s: 4.0,
        looping: true,
    };
    assert_eq!(max.frame_count(), 48);
    let times = max.sample_times();
    assert_eq!(times[0], 0.0);
    assert!((times[47] - 47.0 / 12.0).abs() < 1e-6);
    assert!(times.windows(2).all(|pair| (pair[1] - pair[0] - 1.0 / 12.0).abs() < 1e-6));

    // Without a runtime block, the scene falls back to defaults: 8 fps, 2 s.
    let plain = scene_with(json!({}));
    assert_eq!(plain.preview_times().len(), 16);
    assert_eq!(plain.preview_times()[0], 0.0);
    assert!((plain.preview_times()[15] - 15.0 / 8.0).abs() < 1e-6);
}

#[test]
fn motion_at_time_matches_expected_transforms() {
    let base = Transform {
        translation: [1.0, 2.0, 0.0],
        rotation_euler_deg: [10.0, 20.0, 30.0],
        scale: [1.0, 1.0, 1.0],
    };

    // Spin only.
    let spin = Motion {
        spin_deg_per_s: [0.0, 90.0, 0.0],
        orbit: None,
    };
    assert_eq!(spin.transform_at(&base, 0.0), base);
    let rotated = spin.transform_at(&base, 1.0);
    approx(rotated.rotation_euler_deg, [10.0, 110.0, 30.0]);
    approx(rotated.translation, [1.0, 2.0, 0.0]);

    // Orbit only, starting on +X around origin: +90° sends x -> z.
    let orbit = Motion {
        spin_deg_per_s: [0.0, 0.0, 0.0],
        orbit: Some(Orbit {
            center: [0.0, 0.0, 0.0],
            speed_deg_per_s: 90.0,
        }),
    };
    let start = Transform {
        translation: [1.0, 2.0, 0.0],
        ..Transform::default()
    };
    assert_eq!(orbit.transform_at(&start, 0.0), start);
    approx(orbit.transform_at(&start, 1.0).translation, [0.0, 2.0, 1.0]);
    approx(orbit.transform_at(&start, 2.0).translation, [-1.0, 2.0, 0.0]);

    // Offset center: radius 1 around (1, *, 0), 180° lands on the other side.
    let offset = Orbit {
        center: [1.0, 0.0, 0.0],
        speed_deg_per_s: 180.0,
    };
    let offset_motion = Motion {
        spin_deg_per_s: [0.0, 0.0, 0.0],
        orbit: Some(offset),
    };
    let offset_start = Transform {
        translation: [2.0, 3.0, 0.0],
        ..Transform::default()
    };
    approx(offset_motion.transform_at(&offset_start, 1.0).translation, [0.0, 3.0, 0.0]);

    // Combined spin + orbit: both apply, y is preserved.
    let combined = Motion {
        spin_deg_per_s: [0.0, 180.0, 0.0],
        orbit: Some(Orbit {
            center: [0.0, 0.0, 0.0],
            speed_deg_per_s: 90.0,
        }),
    };
    let result = combined.transform_at(&start, 1.0);
    approx(result.translation, [0.0, 2.0, 1.0]);
    approx(result.rotation_euler_deg, [0.0, 180.0, 0.0]);

    // Scene-level helper: t=0 equals the authored transform; static entities
    // never change; unknown ids return None.
    let scene = scene_with(json!({
        "entities": {
            "cam": {"camera": {}},
            "hero": {
                "transform": {"translation": [1.0, 2.0, 0.0], "rotation_euler_deg": [10.0, 20.0, 30.0]},
                "motion": {"spin_deg_per_s": [0.0, 90.0, 0.0]}
            }
        }
    }));
    assert_eq!(
        scene.entity_transform_at("hero", 0.0).unwrap(),
        scene.entities["hero"].transform
    );
    approx(
        scene.entity_transform_at("hero", 1.0).unwrap().rotation_euler_deg,
        [10.0, 110.0, 30.0],
    );
    assert_eq!(
        scene.entity_transform_at("cam", 5.0).unwrap(),
        scene.entities["cam"].transform
    );
    assert!(scene.entity_transform_at("missing", 1.0).is_none());
}

#[test]
fn invalid_runtime_and_motion_report_paths_and_codes() {
    for (runtime, expected_path) in [
        (json!({"fps": 0}), "runtime.fps"),
        (json!({"fps": 13}), "runtime.fps"),
        (json!({"duration_s": 0.5}), "runtime.duration_s"),
        (json!({"duration_s": 4.5}), "runtime.duration_s"),
    ] {
        let scene = scene_with(json!({"runtime": runtime}));
        let errors = scene.validate();
        assert!(
            errors.iter().any(|e| e.code == error_code::VALUE && e.path.as_deref() == Some(expected_path)),
            "expected {expected_path}, got {errors:?}"
        );
    }

    // Invalid motion entries are reported at their exact field paths.
    let mut scene = scene_with(json!({
        "entities": {
            "cam": {"camera": {}},
            "hero": {
                "motion": {
                    "spin_deg_per_s": [0.0, 4000.0, 0.0],
                    "orbit": {"center": [0.0, 0.0, 0.0], "speed_deg_per_s": 4000.0}
                }
            }
        }
    }));
    let found = scene.validate();
    assert!(found.iter().any(|e| e.path.as_deref() == Some("entities.hero.motion.spin_deg_per_s[1]")));
    assert!(found.iter().any(|e| e.path.as_deref() == Some("entities.hero.motion.orbit.speed_deg_per_s")));

    // NaN / infinity in Rust-constructed values report the same paths.
    let mut hero = scene.entities["hero"].clone();
    hero.motion = Some(Motion {
        spin_deg_per_s: [f32::NAN, 0.0, 0.0],
        orbit: Some(Orbit {
            center: [0.0, f32::INFINITY, 0.0],
            speed_deg_per_s: f32::NAN,
        }),
    });
    scene.entities.insert("hero".into(), hero);
    let found = scene.validate();
    for path in [
        "entities.hero.motion.spin_deg_per_s[0]",
        "entities.hero.motion.orbit.center[1]",
        "entities.hero.motion.orbit.speed_deg_per_s",
    ] {
        assert!(
            found.iter().any(|e| e.path.as_deref() == Some(path)),
            "expected {path}, got {found:?}"
        );
    }

    // JSON type errors are parse errors (E000).
    let bad = json!({"runtime": {"fps": "fast"}});
    let mut doc = base_doc();
    doc["runtime"] = bad["runtime"].clone();
    let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
}

#[test]
fn diff_tracks_runtime_block_changes() {
    let before = scene_with(json!({}));
    let after = scene_with(json!({"runtime": {"fps": 6}}));
    let diff = before.diff(&after);
    assert!(diff.runtime_changed);
    assert!(!diff.settings_changed);
    let value = serde_json::to_value(&diff).unwrap();
    assert_eq!(value["runtime_changed"], true);

    let unchanged = before.diff(&before);
    assert!(!unchanged.runtime_changed);
    let value = serde_json::to_value(&unchanged).unwrap();
    assert!(value.get("runtime_changed").is_none(), "false should be omitted for compatibility");
}
