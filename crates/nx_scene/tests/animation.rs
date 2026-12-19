use nx_scene::{
    AnimEasing, AnimKey, AnimProperty, AnimationClip, AnimationTrack, Animator, Scene, error_code,
};
use serde_json::{Value, json};

fn base_doc() -> Value {
    json!({
        "settings": {"width": 320, "height": 180},
        "entities": {
            "camera": {"camera": {}},
            "hero": {
                "transform": {"translation": [0.0, 1.0, 0.0]},
                "mesh": {"primitive": "cube", "material": "m"}
            }
        },
        "materials": {"m": {}}
    })
}

fn wave_doc() -> Value {
    let mut doc = base_doc();
    doc["animations"] = json!({
        "wave": {
            "duration_s": 2.0,
            "tracks": [
                {
                    "target": "hero",
                    "property": "transform.rotation_euler_deg",
                    "keys": [
                        {"at": 0.0, "value": [0.0, 0.0, 0.0]},
                        {"at": 1.0, "value": [0.0, 90.0, 0.0], "easing": "smooth"},
                        {"at": 2.0, "value": [0.0, 0.0, 0.0]}
                    ]
                }
            ]
        }
    });
    doc["entities"]["hero"]["animator"] = json!({"clip": "wave"});
    doc
}

fn parse(doc: &Value) -> Scene {
    Scene::from_json_str(&doc.to_string()).unwrap()
}

/// Typed decode without running `validate()` (for testing validation paths on
/// scenes that `from_json_str` would reject outright).
fn parse_unvalidated(doc: &Value) -> Scene {
    serde_json::from_str(&doc.to_string()).unwrap()
}

fn error_paths(scene: &Scene) -> Vec<String> {
    scene
        .validate()
        .into_iter()
        .filter_map(|error| error.path)
        .collect()
}

#[test]
fn animation_clip_is_optional_and_roundtrips() {
    let plain = parse(&base_doc());
    assert!(plain.animations.is_empty());
    assert!(plain.entities["hero"].animator.is_none());
    assert!(!plain.has_animation());
    assert!(!plain.supports_runtime_preview());
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("animations").is_none());
    assert!(value["entities"]["hero"].get("animator").is_none());

    let scene = parse(&wave_doc());
    assert!(scene.has_animation());
    assert!(scene.supports_runtime_preview());
    let clip = &scene.animations["wave"];
    assert_eq!(clip.duration_s, 2.0);
    assert!(clip.looping);
    assert_eq!(clip.tracks.len(), 1);
    assert_eq!(clip.tracks[0].property, AnimProperty::RotationEulerDeg);
    assert_eq!(clip.tracks[0].keys[0].easing, AnimEasing::Linear);
    assert_eq!(clip.tracks[0].keys[1].easing, AnimEasing::Smooth);
    let animator = scene.entities["hero"].animator.as_ref().unwrap();
    assert_eq!(animator.clip, "wave");
    assert_eq!(animator.speed, 1.0);
    assert!(animator.looping);
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());

    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(scene, again);
    let value = serde_json::to_value(&scene).unwrap();
    assert_eq!(value["animations"]["wave"]["loop"], true);
    assert!(value["animations"]["wave"]["tracks"][0]["keys"][0]
        .get("easing")
        .is_none());
}

#[test]
fn keyframes_interpolate_linear_step_and_smooth() {
    let keys = |easing: AnimEasing| {
        vec![
            AnimKey { at: 0.0, value: [0.0, 0.0, 0.0], easing },
            AnimKey { at: 1.0, value: [10.0, 2.0, -4.0], easing: AnimEasing::Linear },
            AnimKey { at: 2.0, value: [20.0, 4.0, -8.0], easing: AnimEasing::Linear },
        ]
    };
    let track = |easing| AnimationTrack {
        target: "hero".into(),
        property: AnimProperty::Translation,
        keys: keys(easing),
    };
    let linear = track(AnimEasing::Linear);
    let step = track(AnimEasing::Step);
    let smooth = track(AnimEasing::Smooth);

    // Linear midpoint; boundaries and holds outside the key range.
    assert_eq!(linear.sample(0.5), [5.0, 1.0, -2.0]);
    assert_eq!(linear.sample(-1.0), [0.0, 0.0, 0.0]);
    assert_eq!(linear.sample(0.0), [0.0, 0.0, 0.0]);
    assert_eq!(linear.sample(1.0), [10.0, 2.0, -4.0]);
    assert_eq!(linear.sample(2.0), [20.0, 4.0, -8.0]);
    assert_eq!(linear.sample(99.0), [20.0, 4.0, -8.0]);
    // The first key's step/smooth easing applies to the 0..1 segment only.
    assert_eq!(step.sample(0.99), [0.0, 0.0, 0.0]);
    assert_eq!(step.sample(1.0), [10.0, 2.0, -4.0]);
    assert_eq!(smooth.sample(0.5), [5.0, 1.0, -2.0]);
    assert_eq!(smooth.sample(0.25), [10.0 * 0.15625, 2.0 * 0.15625, -4.0 * 0.15625]);
    // Constant single-key track.
    let one = AnimationTrack {
        target: "hero".into(),
        property: AnimProperty::Scale,
        keys: vec![AnimKey { at: 0.0, value: [2.0, 2.0, 2.0], easing: AnimEasing::Linear }],
    };
    assert_eq!(one.sample(0.0), [2.0, 2.0, 2.0]);
    assert_eq!(one.sample(10.0), [2.0, 2.0, 2.0]);
}

#[test]
fn loop_clamp_and_speed_semantics() {
    let clip = AnimationClip {
        duration_s: 2.0,
        looping: true,
        tracks: vec![],
    };
    let animator = |speed: f32, looping: bool| Animator { clip: "c".into(), speed, looping };
    assert_eq!(clip.local_time_at(&animator(1.0, true), 0.25), 0.25);
    assert_eq!(clip.local_time_at(&animator(2.0, true), 1.5), 1.0);
    assert_eq!(clip.local_time_at(&animator(1.0, true), 5.5), 1.5);
    assert_eq!(clip.local_time_at(&animator(1.0, true), 2.0), 0.0);
    // Non-looping (animator or clip) clamps at duration.
    assert_eq!(clip.local_time_at(&animator(1.0, false), 5.5), 2.0);
    assert_eq!(clip.local_time_at(&animator(1.0, true), 2.0), 0.0);
    assert_eq!(clip.local_time_at(&animator(1.0, false), 2.0), 2.0);
    let non_looping_clip = AnimationClip { looping: false, ..clip.clone() };
    assert_eq!(non_looping_clip.local_time_at(&animator(1.0, true), 5.5), 2.0);
    // Negative / non-finite times clamp to start.
    assert_eq!(clip.local_time_at(&animator(1.0, true), -1.0), 0.0);
    assert_eq!(clip.local_time_at(&animator(1.0, true), f32::NAN), 0.0);
}

#[test]
fn entity_transform_at_applies_animator_and_overrides_tracked_channels() {
    let mut doc = base_doc();
    doc["animations"] = json!({
        "move": {
            "duration_s": 2.0,
            "tracks": [
                {"target": "hero", "property": "transform.translation",
                 "keys": [
                    {"at": 0.0, "value": [5.0, 1.0, 0.0]},
                    {"at": 1.0, "value": [6.0, 1.0, 0.0]},
                    {"at": 2.0, "value": [5.0, 1.0, 0.0]}
                 ]},
                {"target": "hero", "property": "transform.rotation_euler_deg",
                 "keys": [
                    {"at": 0.0, "value": [0.0, 0.0, 0.0]},
                    {"at": 2.0, "value": [0.0, 180.0, 0.0]}
                 ]}
            ]
        }
    });
    doc["entities"]["hero"]["animator"] = json!({"clip": "move", "speed": 1.0});
    let scene = parse(&doc);
    let at0 = scene.entity_transform_at("hero", 0.0).unwrap();
    assert_eq!(at0.translation, [5.0, 1.0, 0.0]);
    assert_eq!(at0.rotation_euler_deg, [0.0, 0.0, 0.0]);
    assert_eq!(at0.scale, [1.0, 1.0, 1.0]);
    let at_half = scene.entity_transform_at("hero", 0.5).unwrap();
    assert_eq!(at_half.translation, [5.5, 1.0, 0.0]);
    assert_eq!(at_half.rotation_euler_deg, [0.0, 45.0, 0.0]);
    let at_15 = scene.entity_transform_at("hero", 1.5).unwrap();
    assert_eq!(at_15.translation, [5.5, 1.0, 0.0]);
    assert_eq!(at_15.rotation_euler_deg, [0.0, 135.0, 0.0]);
    assert_eq!(scene.entity_transform_at("hero", 2.0).unwrap().translation, [5.0, 1.0, 0.0]);
    // Wrap around the 2 s clip.
    assert_eq!(scene.entity_transform_at("hero", 2.25).unwrap().translation, [5.25, 1.0, 0.0]);
    // Static authored transform is untouched; unknown ids still return None.
    assert_eq!(scene.entities["hero"].transform.translation, [0.0, 1.0, 0.0]);
    assert!(scene.entity_transform_at("ghost", 0.0).is_none());

    // speed 2: 0.25 s of preview == 0.5 s of clip.
    let mut fast = doc.clone();
    fast["entities"]["hero"]["animator"]["speed"] = json!(2.0);
    let fast = parse(&fast);
    assert_eq!(fast.entity_transform_at("hero", 0.25).unwrap().translation, [5.5, 1.0, 0.0]);
    assert_eq!(fast.entity_transform_at("hero", 0.25).unwrap().rotation_euler_deg, [0.0, 45.0, 0.0]);

    // Non-looping animator clamps at the end.
    let mut once = doc.clone();
    once["entities"]["hero"]["animator"]["loop"] = json!(false);
    let once = parse(&once);
    assert_eq!(once.entity_transform_at("hero", 2.5).unwrap().translation, [5.0, 1.0, 0.0]);
    assert_eq!(once.entity_transform_at("hero", 2.5).unwrap().rotation_euler_deg, [0.0, 180.0, 0.0]);
}

#[test]
fn animation_overrides_only_its_tracked_channels_after_motion() {
    let mut doc = base_doc();
    doc["entities"]["hero"]["motion"] = json!({"spin_deg_per_s": [0.0, 90.0, 0.0]});
    doc["animations"] = json!({
        "slide": {
            "duration_s": 1.0,
            "tracks": [{"target": "hero", "property": "transform.translation",
                        "keys": [
                            {"at": 0.0, "value": [0.0, 1.0, 0.0]},
                            {"at": 1.0, "value": [2.0, 1.0, 0.0]}
                        ]}]
        }
    });
    doc["entities"]["hero"]["animator"] = json!({"clip": "slide"});
    let scene = parse(&doc);
    let at = scene.entity_transform_at("hero", 0.5).unwrap();
    assert_eq!(at.translation, [1.0, 1.0, 0.0], "animation replaces translation");
    assert_eq!(at.rotation_euler_deg, [0.0, 45.0, 0.0], "untracked rotation keeps motion");
    assert_eq!(at.scale, [1.0, 1.0, 1.0]);
}

#[test]
fn animator_alone_enables_runtime_preview() {
    let scene = parse(&wave_doc());
    assert!(scene.runtime.is_none());
    assert!(!scene.has_motion());
    assert!(scene.has_animation());
    assert!(scene.supports_runtime_preview());
    // Defaults: 8 fps, 2 s, loop → 16 samples; the animation evaluates at them.
    assert_eq!(scene.preview_times().len(), 16);
    assert!(scene.preview_times().iter().any(|t| *t > 0.0));
    let at_one = scene.entity_transform_at("hero", 1.0).unwrap();
    assert_eq!(at_one.rotation_euler_deg, [0.0, 90.0, 0.0]);
    // A clips map without an animator does not by itself enable the preview.
    let mut doc = wave_doc();
    doc["entities"]["hero"].as_object_mut().unwrap().remove("animator");
    let scene = parse(&doc);
    assert!(!scene.has_animation());
    assert!(!scene.supports_runtime_preview());
    assert_eq!(scene.entity_transform_at("hero", 1.0).unwrap().rotation_euler_deg, [0.0, 0.0, 0.0]);
}

#[test]
fn validation_reports_animation_paths() {
    // Unknown animator clip + bad speed.
    let mut doc = wave_doc();
    doc["entities"]["hero"]["animator"] = json!({"clip": "missing", "speed": 0.0});
    let scene = parse_unvalidated(&doc);
    let errors = scene.validate();
    assert!(errors.iter().all(|e| e.code == error_code::ANIMATION), "{errors:?}");
    let paths = error_paths(&scene);
    assert!(paths.contains(&"entities.hero.animator.clip".to_string()), "{paths:?}");
    assert!(paths.contains(&"entities.hero.animator.speed".to_string()), "{paths:?}");

    // Bad duration.
    let mut doc = wave_doc();
    doc["animations"]["wave"]["duration_s"] = json!(0.0);
    let scene = parse_unvalidated(&doc);
    let paths = error_paths(&scene);
    assert!(paths.contains(&"animations.wave.duration_s".to_string()), "{paths:?}");

    // Unknown target, empty keys, decreasing/out-of-range keys, duplicate track.
    let mut doc = wave_doc();
    doc["animations"]["wave"]["tracks"] = json!([
        {"target": "ghost", "property": "transform.translation",
         "keys": [{"at": 0.0, "value": [0.0, 0.0, 0.0]}]},
        {"target": "hero", "property": "transform.scale", "keys": []},
        {"target": "hero", "property": "transform.translation",
         "keys": [
            {"at": 0.0, "value": [0.0, 0.0, 0.0]},
            {"at": 3.0, "value": [1.0, 1.0, 1.0]},
            {"at": 2.0, "value": [2.0, 2.0, 2.0]}
         ]},
        {"target": "hero", "property": "transform.translation",
         "keys": [{"at": 0.0, "value": [0.0, 0.0, 0.0]}]},
        {"target": "hero", "property": "transform.rotation_euler_deg",
         "keys": [{"at": 0.0, "value": [0.0, 0.0, 0.0]}]}
    ]);
    let scene = parse_unvalidated(&doc);
    let paths = error_paths(&scene);
    for expected in [
        "animations.wave.tracks[0].target",
        "animations.wave.tracks[1].keys",
        "animations.wave.tracks[2].keys[1].at",
        "animations.wave.tracks[2].keys[2].at",
        "animations.wave.tracks[3]",
    ] {
        assert!(paths.contains(&expected.to_string()), "missing {expected} in {paths:?}");
    }
    assert!(scene.validate().iter().all(|e| e.code == error_code::ANIMATION));

    // Duplicate rotation property as well (reported on tracks[1]).
    let mut doc = wave_doc();
    doc["animations"]["wave"]["tracks"] = json!([
        {"target": "hero", "property": "transform.rotation_euler_deg",
         "keys": [{"at": 0.0, "value": [0.0, 0.0, 0.0]}]},
        {"target": "hero", "property": "transform.rotation_euler_deg",
         "keys": [{"at": 0.0, "value": [0.0, 0.0, 0.0]}]}
    ]);
    let scene = parse_unvalidated(&doc);
    assert!(error_paths(&scene).contains(&"animations.wave.tracks[1]".to_string()));

    // Non-finite key values (not expressible in JSON).
    let mut scene = parse(&wave_doc());
    scene.animations.get_mut("wave").unwrap().tracks[0].keys[0].value[1] = f32::NAN;
    let paths = error_paths(&scene);
    assert!(
        paths.contains(&"animations.wave.tracks[0].keys[0].value[1]".to_string()),
        "{paths:?}"
    );

    // Invalid clip id.
    let mut doc = wave_doc();
    let clip = doc["animations"]["wave"].take();
    doc["animations"] = json!({"bad id": clip});
    let scene = parse_unvalidated(&doc);
    let paths = error_paths(&scene);
    assert!(paths.contains(&"animations.bad id".to_string()), "{paths:?}");
}

#[test]
fn diff_reports_animations_and_animator_changes() {
    let before = parse(&base_doc());
    let after = parse(&wave_doc());
    let diff = before.diff(&after);
    assert!(diff.animations_changed);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);
    assert_eq!(diff.changed_materials.len(), 0);
    let same = before.diff(&before);
    assert!(!same.animations_changed);
    let value = serde_json::to_value(&same).unwrap();
    assert!(value.get("animations_changed").is_none());

    let mut changed_clip = wave_doc();
    changed_clip["animations"]["wave"]["duration_s"] = json!(3.0);
    let diff = after.diff(&parse(&changed_clip));
    assert!(diff.animations_changed);
    assert!(diff.changed_entities.is_empty());
}

#[test]
fn strict_json_rejects_arrays_and_duplicate_keys_in_animation_fields() {
    let bad_docs: Vec<(&str, Value)> = vec![
        ("animations as array", {
            let mut d = wave_doc();
            d["animations"] = json!([]);
            d
        }),
        ("animator as array", {
            let mut d = wave_doc();
            d["entities"]["hero"]["animator"] = json!([]);
            d
        }),
        ("clip as array", {
            let mut d = wave_doc();
            d["animations"]["wave"] = json!([]);
            d
        }),
        ("track as array", {
            let mut d = wave_doc();
            d["animations"]["wave"]["tracks"] = json!([[]]);
            d
        }),
        ("key as array", {
            let mut d = wave_doc();
            d["animations"]["wave"]["tracks"][0]["keys"] = json!([[]]);
            d
        }),
    ];
    for (label, doc) in bad_docs {
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0.len(), 1, "{label}");
        assert_eq!(errors.0[0].code, error_code::PARSE, "{label}");
        let path = errors.0[0].path.clone().unwrap_or_default();
        assert!(
            path.starts_with("animations") || path.starts_with("entities.hero.animator"),
            "{label}: {path:?}"
        );
    }

    // Duplicate keys inside an animator object and animation clip object.
    let text = r#"{"entities":{"cam":{"camera":{}},"hero":{"animator":{"clip":"a","clip":"b"}}},"animations":{"a":{"duration_s":1,"tracks":[]}}}"#;
    let errors = Scene::from_json_str(text).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("entities.hero.animator.clip"));
    let text = r#"{"entities":{"cam":{"camera":{}}},"animations":{"a":{"duration_s":1,"duration_s":2,"tracks":[]}}}"#;
    let errors = Scene::from_json_str(text).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("animations.a.duration_s"));
    let text = r#"{"entities":{"cam":{"camera":{}}},"animations":{"a":{"duration_s":1,"tracks":[]},"a":{"duration_s":2,"tracks":[]}}}"#;
    let errors = Scene::from_json_str(text).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("animations.a"));
}
