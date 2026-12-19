//! RFC-0012 telemetry channels and material bindings (`nx_scene`).
//!
//! Covers:
//! * optional top-level `telemetry` / `bindings` maps, serde defaults, omission
//!   and round-trips (old scenes unchanged);
//! * `TelemetryChannel` / `TelemetrySample` / `TelemetryBinding` /
//!   `TelemetryTarget` shapes, serde names and `E014` validation paths;
//! * strict JSON: positional arrays, unknown fields, wrong types, missing
//!   required fields and duplicate keys are `E000`;
//! * deterministic linear/step sampling (`TelemetryChannel::value_at`),
//!   clamping and non-finite time handling;
//! * `Scene::telemetry_material_updates_at` order/mapping, later bindings
//!   winning, defensive skipping of invalid refs;
//! * runtime-preview availability and semantic diff flags.

use nx_scene::error_code;
use nx_scene::{
    MAX_TELEMETRY_SAMPLES, MAX_TELEMETRY_UNIT_BYTES, Scene, SceneDiff, TelemetryBinding,
    TelemetryChannel, TelemetryInterpolation, TelemetrySample, TelemetryTarget,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Fixtures and helpers
// ---------------------------------------------------------------------------

const TEMP_SAMPLES: [(f32, f32); 4] = [(0.0, 40.0), (0.9, 86.0), (1.0, 94.0), (2.0, 40.0)];
const VALVE_SAMPLES: [(f32, f32); 3] = [(0.0, 0.0), (0.85, 1.0), (1.55, 0.0)];

fn base_doc() -> Value {
    json!({
        "version": 1,
        "revision": 0,
        "settings": {"width": 320, "height": 180},
        "materials": {
            "sensor_cyan": {
                "base_color": [0.08, 0.86, 0.84, 1.0],
                "metallic": 0.1,
                "roughness": 0.4,
                "emissive": [0.0, 0.0, 0.0]
            },
            "telemetry_board": {
                "base_color": [0.5, 0.5, 0.5, 1.0],
                "emissive": [1.0, 1.0, 1.0]
            },
            "sensor_amber": {
                "base_color": [1.0, 0.6, 0.05, 1.0],
                "metallic": 0.2,
                "roughness": 0.6
            }
        },
        "entities": {
            "camera": {"camera": {"active": true}},
            "sensor": {"mesh": {"primitive": "cube", "material": "sensor_cyan"}},
            "board": {"mesh": {"primitive": "plane", "material": "telemetry_board"}},
            "valve": {"mesh": {"primitive": "sphere", "material": "sensor_amber"}}
        }
    })
}

fn samples_json(samples: &[(f32, f32)]) -> Value {
    Value::Array(
        samples
            .iter()
            .map(|(t, v)| json!({"t": t, "v": v}))
            .collect(),
    )
}

fn channel_json(samples: &[(f32, f32)], interpolation: Option<&str>, unit: Option<&str>) -> Value {
    let mut channel = json!({"samples": samples_json(samples)});
    if let Some(interpolation) = interpolation {
        channel["interpolation"] = json!(interpolation);
    }
    if let Some(unit) = unit {
        channel["unit"] = json!(unit);
    }
    channel
}

fn binding_json(
    channel: &str,
    target: &str,
    material: &str,
    input: [f32; 2],
    from: &[f32],
    to: &[f32],
) -> Value {
    json!({
        "channel": channel,
        "target": target,
        "material": material,
        "input": input,
        "from": from,
        "to": to
    })
}

fn telemetry_doc() -> Value {
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "bearing_temp": channel_json(&TEMP_SAMPLES, Some("linear"), Some("C")),
        "valve_state": channel_json(&VALVE_SAMPLES, Some("step"), Some("bool"))
    });
    doc["bindings"] = json!({
        "bearing_sensor": binding_json(
            "bearing_temp",
            "material.base_color",
            "sensor_cyan",
            [40.0, 90.0],
            &[0.08, 0.86, 0.84, 1.0],
            &[1.0, 0.18, 0.06, 1.0]
        ),
        "board_alert": binding_json(
            "bearing_temp",
            "material.emissive",
            "telemetry_board",
            [40.0, 90.0],
            &[1.0, 1.0, 1.0],
            &[1.0, 0.15, 0.08]
        ),
        "valve_alert": binding_json(
            "valve_state",
            "material.base_color",
            "sensor_amber",
            [0.0, 1.0],
            &[1.0, 0.6, 0.05, 1.0],
            &[1.0, 0.1, 0.05, 1.0]
        )
    });
    doc
}

fn binding_only_doc(binding: Value) -> Value {
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": channel_json(&[(0.0, 0.0)], None, None)});
    doc["bindings"] = json!({"b": binding});
    doc
}

fn parse(doc: &Value) -> Scene {
    Scene::from_json_str(&doc.to_string()).expect("scene should be valid")
}

/// Typed decode without running `validate()` (for non-finite values that JSON
/// cannot express). Strict decode still applies.
fn parse_unvalidated(doc: &Value) -> Scene {
    serde_json::from_str(&doc.to_string()).expect("strict decode should succeed")
}

fn validation_errors(doc: &Value) -> Vec<(String, String)> {
    let errors = Scene::from_json_str(&doc.to_string()).expect_err("scene should be invalid");
    errors
        .0
        .into_iter()
        .map(|error| (error.code, error.path.unwrap_or_default()))
        .collect()
}

fn pairs(scene: &Scene) -> Vec<(String, String)> {
    scene
        .validate()
        .into_iter()
        .map(|error| (error.code, error.path.unwrap_or_default()))
        .collect()
}

fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= 1e-4,
        "expected {expected}, got {actual}"
    );
}

fn assert_values_close(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len(), "len: {actual:?} vs {expected:?}");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "component {index}: expected {expected}, got {actual} ({actual:?} vs {expected:?})"
        );
    }
}

fn channel(samples: &[(f32, f32)], interpolation: TelemetryInterpolation) -> TelemetryChannel {
    TelemetryChannel {
        unit: None,
        interpolation,
        samples: samples
            .iter()
            .map(|(t, v)| TelemetrySample { t: *t, v: *v })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Schema / serde
// ---------------------------------------------------------------------------

#[test]
fn telemetry_maps_are_optional_empty_and_omitted_for_old_scenes() {
    let scene = parse(&base_doc());
    assert!(scene.telemetry.is_empty());
    assert!(scene.bindings.is_empty());
    assert!(!scene.has_telemetry());
    assert!(!scene.supports_runtime_preview());
    let value = serde_json::to_value(&scene).unwrap();
    assert!(value.get("telemetry").is_none(), "{value}");
    assert!(value.get("bindings").is_none(), "{value}");

    // Default scene carries both empty maps and omits them on the wire.
    let default = Scene::default();
    assert!(default.telemetry.is_empty());
    assert!(default.bindings.is_empty());
    let value = serde_json::to_value(&default).unwrap();
    assert!(value.get("telemetry").is_none());
    assert!(value.get("bindings").is_none());

    // Explicit empty maps deserialize to the same default state.
    let mut doc = base_doc();
    doc["telemetry"] = json!({});
    doc["bindings"] = json!({});
    let explicit = parse(&doc);
    assert_eq!(explicit, scene);
    let value = serde_json::to_value(&explicit).unwrap();
    assert!(value.get("telemetry").is_none());
    assert!(value.get("bindings").is_none());
}

#[test]
fn telemetry_document_parses_types_defaults_and_roundtrips() {
    let doc = telemetry_doc();
    let scene = parse(&doc);
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());
    assert!(scene.has_telemetry());
    assert!(scene.supports_runtime_preview());

    assert_eq!(scene.telemetry.len(), 2);
    let temp = &scene.telemetry["bearing_temp"];
    assert_eq!(temp.unit.as_deref(), Some("C"));
    assert_eq!(temp.interpolation, TelemetryInterpolation::Linear);
    assert_eq!(
        temp.samples,
        vec![
            TelemetrySample { t: 0.0, v: 40.0 },
            TelemetrySample { t: 0.9, v: 86.0 },
            TelemetrySample { t: 1.0, v: 94.0 },
            TelemetrySample { t: 2.0, v: 40.0 },
        ]
    );
    let valve = &scene.telemetry["valve_state"];
    assert_eq!(valve.unit.as_deref(), Some("bool"));
    assert_eq!(valve.interpolation, TelemetryInterpolation::Step);
    assert_eq!(valve.samples.len(), 3);

    assert_eq!(scene.bindings.len(), 3);
    let bearing = &scene.bindings["bearing_sensor"];
    assert_eq!(bearing.channel, "bearing_temp");
    assert_eq!(bearing.target, TelemetryTarget::MaterialBaseColor);
    assert_eq!(bearing.material, "sensor_cyan");
    assert_eq!(bearing.input, [40.0, 90.0]);
    assert_eq!(bearing.from, vec![0.08, 0.86, 0.84, 1.0]);
    assert_eq!(bearing.to, vec![1.0, 0.18, 0.06, 1.0]);

    // Canonical serialization: linear interpolation is omitted, step kept;
    // unit kept; both maps present; wire output reparses to an equal scene.
    let pretty = scene.to_json_string_pretty();
    let value: Value = serde_json::from_str(&pretty).unwrap();
    assert!(value["telemetry"]["bearing_temp"].get("interpolation").is_none());
    assert_eq!(value["telemetry"]["valve_state"]["interpolation"], "step");
    assert_eq!(value["telemetry"]["bearing_temp"]["unit"], "C");
    assert_eq!(value["telemetry"]["valve_state"]["unit"], "bool");
    assert_eq!(value["telemetry"]["bearing_temp"]["samples"][1]["t"], 0.9);
    assert_eq!(value["bindings"]["bearing_sensor"]["target"], "material.base_color");
    assert_eq!(value["bindings"]["board_alert"]["target"], "material.emissive");
    assert_eq!(value["bindings"]["valve_alert"]["target"], "material.base_color");
    let reparsed = Scene::from_json_str(&pretty).unwrap();
    assert_eq!(reparsed, scene);
}

#[test]
fn interpolation_defaults_to_linear_and_accepts_explicit_linear_or_step() {
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "omitted": {"samples": [{"t": 0.0, "v": 1.0}]},
        "explicit_linear": {"interpolation": "linear", "samples": [{"t": 0.0, "v": 1.0}]},
        "step": {"interpolation": "step", "samples": [{"t": 0.0, "v": 1.0}]}
    });
    let scene = parse(&doc);
    assert_eq!(scene.telemetry["omitted"].interpolation, TelemetryInterpolation::Linear);
    assert_eq!(scene.telemetry["explicit_linear"].interpolation, TelemetryInterpolation::Linear);
    assert_eq!(scene.telemetry["step"].interpolation, TelemetryInterpolation::Step);

    let value = serde_json::to_value(&scene).unwrap();
    assert!(value["telemetry"]["omitted"].get("interpolation").is_none());
    assert!(value["telemetry"]["explicit_linear"].get("interpolation").is_none());
    assert_eq!(value["telemetry"]["step"]["interpolation"], "step");

    // Invalid enum values are strict-JSON parse errors, not E014.
    for bad in [json!("cubic"), json!("Linear"), json!("STEP"), json!(""), json!(1)] {
        let mut bad_doc = base_doc();
        bad_doc["telemetry"] = json!({
            "temp": {"interpolation": bad, "samples": [{"t": 0.0, "v": 1.0}]}
        });
        let errors = Scene::from_json_str(&bad_doc.to_string()).unwrap_err();
        assert_eq!(errors.0.len(), 1, "{bad}: {errors}");
        assert_eq!(errors.0[0].code, error_code::PARSE, "{bad}: {errors}");
    }
}

#[test]
fn unit_is_optional_clears_on_null_and_is_limited_to_32_bytes() {
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "absent": {"samples": [{"t": 0.0, "v": 1.0}]},
        "null_unit": {"unit": null, "samples": [{"t": 0.0, "v": 1.0}]},
        "empty_unit": {"unit": "", "samples": [{"t": 0.0, "v": 1.0}]},
        "exact32": {"unit": "x".repeat(32), "samples": [{"t": 0.0, "v": 1.0}]},
        "unicode_exact32": {"unit": "°".repeat(16), "samples": [{"t": 0.0, "v": 1.0}]} // 16 * 2 = 32 bytes
    });
    let scene = parse(&doc);
    assert!(scene.telemetry["absent"].unit.is_none());
    assert!(scene.telemetry["null_unit"].unit.is_none());
    assert_eq!(scene.telemetry["empty_unit"].unit.as_deref(), Some(""));
    assert_eq!(scene.telemetry["exact32"].unit.as_deref(), Some("x".repeat(32).as_str()));
    // 16 * 2 = 32 bytes exactly.
    assert_eq!(scene.telemetry["unicode_exact32"].unit.as_deref(), Some("°".repeat(16).as_str()));
    let value = serde_json::to_value(&scene).unwrap();
    assert!(value["telemetry"]["absent"].get("unit").is_none());
    assert!(value["telemetry"]["null_unit"].get("unit").is_none());

    // 33 ASCII bytes -> E014 at telemetry.<id>.unit.
    let mut bad = base_doc();
    bad["telemetry"] = json!({
        "long": {"unit": "x".repeat(33), "samples": [{"t": 0.0, "v": 1.0}]}
    });
    let errors = validation_errors(&bad);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, error_code::TELEMETRY);
    assert_eq!(errors[0].1, "telemetry.long.unit");

    // 17 two-byte characters = 34 bytes (chars would be 17 < 32): caught by byte length.
    let mut bad = base_doc();
    bad["telemetry"] = json!({
        "long": {"unit": "°".repeat(17), "samples": [{"t": 0.0, "v": 1.0}]}
    });
    let errors = validation_errors(&bad);
    assert_eq!(errors, vec![(error_code::TELEMETRY.to_string(), "telemetry.long.unit".to_string())]);
    assert_eq!(MAX_TELEMETRY_UNIT_BYTES, 32);
}

#[test]
fn telemetry_target_serde_names_and_arity() {
    let targets = [
        ("material.base_color", TelemetryTarget::MaterialBaseColor, 4),
        ("material.emissive", TelemetryTarget::MaterialEmissive, 3),
        ("material.metallic", TelemetryTarget::MaterialMetallic, 1),
        ("material.roughness", TelemetryTarget::MaterialRoughness, 1),
    ];
    for (name, target, arity) in targets {
        assert_eq!(target.as_str(), name);
        assert_eq!(target.arity(), arity);
        assert_eq!(serde_json::to_value(target).unwrap(), json!(name));
        assert_eq!(
            serde_json::from_value::<TelemetryTarget>(json!(name)).unwrap(),
            target
        );
    }
    assert_eq!(error_code::TELEMETRY, "E014");
    // Unknown targets are strict-JSON enum errors (E000 / C_DESERIALIZE in set).
    for bad in ["material.color", "base_color", "MaterialBaseColor"] {
        let doc = binding_only_doc(binding_json("temp", bad, "sensor_cyan", [0.0, 1.0], &[0.5; 4], &[0.2; 4]));
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0[0].code, error_code::PARSE, "{bad}: {errors}");
    }
    let mut numeric_target = binding_only_doc(binding_json(
        "temp", "material.base_color", "sensor_cyan", [0.0, 1.0], &[0.5; 4], &[0.2; 4],
    ));
    numeric_target["bindings"]["b"]["target"] = json!(4);
    let errors = Scene::from_json_str(&numeric_target.to_string()).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE, "numeric target: {errors}");
}

// ---------------------------------------------------------------------------
// Validation (E014)
// ---------------------------------------------------------------------------

#[test]
fn channel_samples_must_be_non_empty_and_within_the_4096_limit() {
    // Empty samples -> E014 at telemetry.<id>.samples.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"empty": {"samples": []}});
    assert_eq!(
        validation_errors(&doc),
        vec![(error_code::TELEMETRY.to_string(), "telemetry.empty.samples".to_string())]
    );

    // One sample is fine.
    let mut one = base_doc();
    one["telemetry"] = json!({"one": {"samples": [{"t": 5.0, "v": -3.5}]}});
    let scene = parse(&one);
    assert_eq!(scene.telemetry["one"].samples.len(), 1);

    // Exactly 4096 samples is accepted.
    let make_samples = |count: usize| -> Value {
        Value::Array(
            (0..count)
                .map(|index| json!({"t": index as f64 * 0.001, "v": index as f64}))
                .collect(),
        )
    };
    let mut max = base_doc();
    max["telemetry"] = json!({"max": {"samples": make_samples(MAX_TELEMETRY_SAMPLES)}});
    let scene = parse(&max);
    assert_eq!(scene.telemetry["max"].samples.len(), MAX_TELEMETRY_SAMPLES);

    // 4097 -> E014 at telemetry.<id>.samples (only, since all samples are valid).
    let mut over = base_doc();
    over["telemetry"] = json!({"over": {"samples": make_samples(MAX_TELEMETRY_SAMPLES + 1)}});
    assert_eq!(
        validation_errors(&over),
        vec![(error_code::TELEMETRY.to_string(), "telemetry.over.samples".to_string())]
    );
}

#[test]
fn channel_sample_times_must_be_finite_non_negative_and_strictly_increasing() {
    // Negative t (first sample) -> telemetry.<id>.samples[0].t.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": -0.1, "v": 1.0}, {"t": 1.0, "v": 2.0}]}});
    assert_eq!(
        validation_errors(&doc),
        vec![(
            error_code::TELEMETRY.to_string(),
            "telemetry.temp.samples[0].t".to_string()
        )]
    );

    // Equal times -> offending second sample.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": 1.0, "v": 1.0}, {"t": 1.0, "v": 2.0}]}});
    assert_eq!(
        validation_errors(&doc),
        vec![(
            error_code::TELEMETRY.to_string(),
            "telemetry.temp.samples[1].t".to_string()
        )]
    );

    // Decreasing times -> every later non-increasing sample is reported.
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "temp": {"samples": [{"t": 0.0, "v": 0.0}, {"t": 2.0, "v": 1.0}, {"t": 1.0, "v": 2.0}, {"t": 1.0, "v": 3.0}]}
    });
    assert_eq!(
        validation_errors(&doc),
        vec![
            (error_code::TELEMETRY.to_string(), "telemetry.temp.samples[2].t".to_string()),
            (error_code::TELEMETRY.to_string(), "telemetry.temp.samples[3].t".to_string()),
        ]
    );

    // t may start later than 0.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.5, "v": 1.0}, {"t": 1.5, "v": 2.0}]}});
    let scene = parse(&doc);
    assert!(scene.validate().is_empty());

    // Non-finite t (NaN, +inf, -inf) -> E014 at samples[i].t.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut scene = parse(&doc);
        scene.telemetry.get_mut("temp").unwrap().samples[1].t = bad;
        assert_eq!(
            pairs(&scene),
            vec![(
                error_code::TELEMETRY.to_string(),
                "telemetry.temp.samples[1].t".to_string()
            )],
            "t = {bad}"
        );
    }
}

#[test]
fn channel_values_must_be_finite() {
    let doc = {
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0, "v": 1.0}, {"t": 1.0, "v": 2.0}]}});
        doc
    };
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for index in [0usize, 1] {
            let mut scene = parse(&doc);
            scene.telemetry.get_mut("temp").unwrap().samples[index].v = bad;
            assert_eq!(
                pairs(&scene),
                vec![(
                    error_code::TELEMETRY.to_string(),
                    format!("telemetry.temp.samples[{index}].v")
                )],
                "v = {bad} at {index}"
            );
        }
    }
}

#[test]
fn binding_channel_and_material_must_exist() {
    // Unknown channel -> E014 at bindings.<id>.channel (not an animation error).
    let mut doc = binding_only_doc(binding_json(
        "missing_channel",
        "material.base_color",
        "sensor_cyan",
        [0.0, 1.0],
        &[0.5; 4],
        &[0.2; 4],
    ));
    doc["telemetry"] = json!({"other": channel_json(&[(0.0, 0.0)], None, None)});
    let errors = validation_errors(&doc);
    assert_eq!(errors, vec![(error_code::TELEMETRY.to_string(), "bindings.b.channel".to_string())]);
    let scene = parse_unvalidated(&doc);
    let full = scene.validate();
    assert!(full[0].message.contains("missing_channel"), "{full:?}");
    assert!(full[0].hint.as_deref().unwrap_or("").contains("telemetry.missing_channel"));

    // Unknown material -> E014 at bindings.<id>.material.
    let doc = binding_only_doc(binding_json(
        "temp",
        "material.base_color",
        "missing_material",
        [0.0, 1.0],
        &[0.5; 4],
        &[0.2; 4],
    ));
    let errors = validation_errors(&doc);
    assert_eq!(errors, vec![(error_code::TELEMETRY.to_string(), "bindings.b.material".to_string())]);
    let scene = parse_unvalidated(&doc);
    let full = scene.validate();
    assert!(full[0].message.contains("missing_material"), "{full:?}");
    assert!(full[0].hint.as_deref().unwrap_or("").contains("materials.missing_material"));
}

#[test]
fn binding_input_must_be_finite_with_min_strictly_less_than_max() {
    let make = |input: Value| {
        let mut doc = binding_only_doc(binding_json(
            "temp",
            "material.metallic",
            "sensor_cyan",
            [0.0, 1.0],
            &[0.1],
            &[0.9],
        ));
        doc["bindings"]["b"]["input"] = input;
        doc
    };
    for bad in [json!([1.0, 1.0]), json!([2.0, 1.0]), json!([0.0, 0.0]), json!([-1.0, -1.0])] {
        let errors = validation_errors(&make(bad.clone()));
        assert_eq!(
            errors,
            vec![(error_code::TELEMETRY.to_string(), "bindings.b.input".to_string())],
            "input = {bad}"
        );
    }
    // Ordinary valid ranges (including negative min) pass.
    for good in [json!([0.0, 1.0]), json!([-10.0, 10.0]), json!([40.0, 90.0])] {
        let scene = parse(&make(good.clone()));
        assert!(scene.validate().is_empty(), "{good}: {:?}", scene.validate());
    }
    // Non-finite min/max (constructed without validation) -> E014 at .input.
    for (min, max) in [
        (f32::NAN, 1.0),
        (0.0, f32::NAN),
        (f32::NEG_INFINITY, 1.0),
        (0.0, f32::INFINITY),
    ] {
        let mut scene = parse(&make(json!([0.0, 1.0])));
        let binding = scene.bindings.get_mut("b").unwrap();
        binding.input = [min, max];
        assert_eq!(
            pairs(&scene),
            vec![(error_code::TELEMETRY.to_string(), "bindings.b.input".to_string())],
            "{min}, {max}"
        );
    }
}

fn metallic_binding(from: &[f32], to: &[f32]) -> Value {
    binding_only_doc(binding_json(
        "temp",
        "material.metallic",
        "sensor_cyan",
        [0.0, 1.0],
        from,
        to,
    ))
}

fn binding_with(target: &str, from: &[f32], to: &[f32]) -> Value {
    binding_only_doc(binding_json(
        "temp",
        target,
        "sensor_cyan",
        [0.0, 1.0],
        from,
        to,
    ))
}

#[test]
fn binding_from_and_to_length_must_equal_target_arity() {
    let cases: [(&str, usize); 4] = [
        ("material.base_color", 4),
        ("material.emissive", 3),
        ("material.metallic", 1),
        ("material.roughness", 1),
    ];
    for (target, arity) in cases {
        // Correct length (zeros are valid for every target except roughness,
        // whose lower bound is exclusive; use 0.5 for roughness).
        let ok_value = if target == "material.roughness" { 0.5 } else { 0.0 };
        let ok_from = vec![ok_value; arity];
        let ok_to = vec![0.5; arity];
        let scene = parse(&binding_with(target, &ok_from, &ok_to));
        assert!(scene.validate().is_empty(), "{target}: {:?}", scene.validate());

        // Wrong `from` length -> one E014 at bindings.<id>.from.
        let short_from = vec![ok_value; arity.saturating_sub(1)];
        let errors = validation_errors(&binding_with(target, &short_from, &ok_to));
        assert_eq!(
            errors,
            vec![(error_code::TELEMETRY.to_string(), "bindings.b.from".to_string())],
            "{target} short from"
        );

        // Wrong `to` length -> one E014 at bindings.<id>.to.
        let long_to = vec![0.5; arity + 1];
        let errors = validation_errors(&binding_with(target, &ok_from, &long_to));
        assert_eq!(
            errors,
            vec![(error_code::TELEMETRY.to_string(), "bindings.b.to".to_string())],
            "{target} long to"
        );

        // Empty from for non-empty arity.
        if arity > 0 {
            let errors = validation_errors(&binding_with(target, &[], &ok_to));
            assert_eq!(errors, vec![(error_code::TELEMETRY.to_string(), "bindings.b.from".to_string())]);
        }
    }
    // Metallic with empty from/to: both fields wrong -> both paths.
    let errors = validation_errors(&metallic_binding(&[], &[]));
    assert_eq!(
        errors,
        vec![
            (error_code::TELEMETRY.to_string(), "bindings.b.from".to_string()),
            (error_code::TELEMETRY.to_string(), "bindings.b.to".to_string()),
        ]
    );
}

#[test]
fn binding_from_and_to_ranges_match_the_authored_material_fields() {
    // base_color: each component finite and in [0, 1].
    for bad in [-0.001, 1.001, f32::NAN, f32::INFINITY] {
        let mut from = vec![0.5; 4];
        from[2] = bad;
        if bad.is_finite() && (0.0..=1.0).contains(&bad) {
            continue;
        }
        let mut scene = parse(&binding_with("material.base_color", &[0.5; 4], &[0.5; 4]));
        scene.bindings.get_mut("b").unwrap().from = from;
        assert_eq!(
            pairs(&scene),
            vec![(error_code::TELEMETRY.to_string(), "bindings.b.from".to_string())],
            "base_color from = {bad}"
        );
    }
    // Boundaries 0 and 1 are valid for base_color / metallic.
    let scene = parse(&binding_with("material.base_color", &[0.0, 1.0, 0.0, 1.0], &[1.0, 0.0, 1.0, 0.0]));
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());

    // emissive: components finite and >= 0 (no upper bound).
    let scene = parse(&binding_with("material.emissive", &[0.0, 0.0, 0.0], &[2.5, 10.0, 0.0]));
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());
    let mut scene = parse(&binding_with("material.emissive", &[0.0, 0.0, 0.0], &[1.0, 2.0, 3.0]));
    scene.bindings.get_mut("b").unwrap().to[1] = -0.001;
    assert_eq!(
        pairs(&scene),
        vec![(error_code::TELEMETRY.to_string(), "bindings.b.to".to_string())]
    );
    let errors = validation_errors(&binding_with("material.emissive", &[-0.1, 0.0, 0.0], &[1.0, 1.0, 1.0]));
    assert_eq!(errors, vec![(error_code::TELEMETRY.to_string(), "bindings.b.from".to_string())]);

    // metallic: finite and in [0, 1].
    for (from, to, valid) in [
        (0.0, 1.0, true),
        (-0.01, 0.5, false),
        (0.5, 1.01, false),
        (1.0, 0.999, true),
    ] {
        let result = Scene::from_json_str(&metallic_binding(&[from], &[to]).to_string());
        if valid {
            assert!(result.is_ok(), "metallic {from}->{to}: {result:?}");
        } else {
            let errors = result.unwrap_err().0;
            assert_eq!(errors[0].code, error_code::TELEMETRY);
            let expected_path = if from < 0.0 || from > 1.0 { "bindings.b.from" } else { "bindings.b.to" };
            assert_eq!(errors[0].path.as_deref(), Some(expected_path), "{from}->{to}");
        }
    }

    // roughness: finite and in (0, 1] — zero is invalid, 1 is valid.
    for (from, to, expected_path) in [
        (0.0, 1.0, Some("bindings.b.from")),
        (-0.1, 0.5, Some("bindings.b.from")),
        (0.04, 1.0, None),
        (0.5, 1.0001, Some("bindings.b.to")),
        (f32::MIN_POSITIVE, 1.0, None),
    ] {
        let doc = binding_with("material.roughness", &[from], &[to]);
        match expected_path {
            None => {
                let scene = parse(&doc);
                assert!(scene.validate().is_empty(), "{from}->{to}: {:?}", scene.validate());
            }
            Some(path) => {
                let errors = validation_errors(&doc);
                assert_eq!(
                    errors,
                    vec![(error_code::TELEMETRY.to_string(), path.to_string())],
                    "roughness {from}->{to}"
                );
            }
        }
    }

    // Non-finite from/to are rejected with the whole-array paths.
    for (field, target) in [("from", "material.metallic"), ("to", "material.metallic")] {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut scene = parse(&binding_with(target, &[0.2], &[0.8]));
            let binding = scene.bindings.get_mut("b").unwrap();
            if field == "from" {
                binding.from = vec![bad];
            } else {
                binding.to = vec![bad];
            }
            assert_eq!(
                pairs(&scene),
                vec![(error_code::TELEMETRY.to_string(), format!("bindings.b.{field}"))],
                "{field} = {bad}"
            );
        }
    }
    // base_color non-finite components report at `.from` / `.to` as well.
    for field in ["from", "to"] {
        let mut scene = parse(&binding_with("material.base_color", &[0.5; 4], &[0.5; 4]));
        let binding = scene.bindings.get_mut("b").unwrap();
        if field == "from" {
            binding.from[3] = f32::NAN;
        } else {
            binding.to[1] = f32::INFINITY;
        }
        assert_eq!(
            pairs(&scene),
            vec![(error_code::TELEMETRY.to_string(), format!("bindings.b.{field}"))]
        );
    }
}

#[test]
fn validation_reports_every_telemetry_error_in_deterministic_order() {
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "bad_channel": {"unit": "x".repeat(33), "samples": [{"t": 1.0, "v": 0.0}, {"t": 1.0, "v": 0.0}]},
        "empty": {"samples": []}
    });
    doc["bindings"] = json!({
        "a_bad": binding_json("nope", "material.base_color", "missing_mat", [1.0, 1.0], &[0.5; 5], &[0.5; 3]),
        "z_bad": binding_json("empty", "material.roughness", "sensor_cyan", [0.0, 2.0], &[0.0], &[1.0])
    });
    let errors = validation_errors(&doc);
    let codes: Vec<&str> = errors.iter().map(|(code, _)| code.as_str()).collect();
    assert!(codes.iter().all(|code| *code == "E014"), "{errors:?}");
    let paths: Vec<&str> = errors.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            // telemetry map (channel id order): bad_channel then empty
            "telemetry.bad_channel.unit",
            "telemetry.bad_channel.samples[1].t",
            "telemetry.empty.samples",
            // bindings map (binding id order): a_bad then z_bad
            "bindings.a_bad.channel",
            "bindings.a_bad.material",
            "bindings.a_bad.input",
            "bindings.a_bad.from",
            "bindings.a_bad.to",
            "bindings.z_bad.from",
        ],
        "{errors:?}"
    );
}

// ---------------------------------------------------------------------------
// Sampling: linear / step / clamping
// ---------------------------------------------------------------------------

#[test]
fn value_at_linear_interpolates_clamps_and_handles_non_finite_time() {
    let linear = channel(&TEMP_SAMPLES, TelemetryInterpolation::Linear);
    // Before first -> first; after last -> last.
    assert_eq!(linear.value_at(-5.0), Some(40.0));
    assert_eq!(linear.value_at(0.0), Some(40.0));
    assert_eq!(linear.value_at(2.0), Some(40.0));
    assert_eq!(linear.value_at(100.0), Some(40.0));
    // Inside segments (including exact sample times).
    assert_close(linear.value_at(0.45).unwrap(), 63.0);
    assert_close(linear.value_at(0.9).unwrap(), 86.0);
    assert_close(linear.value_at(0.95).unwrap(), 90.0);
    assert_close(linear.value_at(1.0).unwrap(), 94.0);
    assert_close(linear.value_at(1.5).unwrap(), 67.0);
    // Non-finite time -> first value (per RFC-0012), including +inf.
    for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(linear.value_at(t), Some(40.0), "t = {t}");
    }

    // A single sample is constant everywhere.
    let single = channel(&[(3.0, 7.0)], TelemetryInterpolation::Linear);
    for t in [-1.0, 0.0, 3.0, 4.0, f32::NAN] {
        assert_eq!(single.value_at(t), Some(7.0), "t = {t}");
    }

    // Samples may start later than 0: t = 0 clamps to the first sample.
    let late = channel(&[(1.0, 10.0), (2.0, 20.0)], TelemetryInterpolation::Linear);
    assert_eq!(late.value_at(0.0), Some(10.0));
    assert_eq!(late.value_at(0.5), Some(10.0));
    assert_eq!(late.value_at(1.0), Some(10.0));
    assert_close(late.value_at(1.5).unwrap(), 15.0);
    assert_eq!(late.value_at(2.0), Some(20.0));
    assert_eq!(late.value_at(3.0), Some(20.0));
}

#[test]
fn value_at_step_holds_the_previous_sample_until_the_next_sample_time() {
    let step = channel(&VALVE_SAMPLES, TelemetryInterpolation::Step);
    // Before first -> first.
    assert_eq!(step.value_at(-1.0), Some(0.0));
    assert_eq!(step.value_at(0.0), Some(0.0));
    // Holds 0 until 0.85; at exactly 0.85 the new sample's value is visible.
    assert_eq!(step.value_at(0.84), Some(0.0));
    assert_eq!(step.value_at(0.8499), Some(0.0));
    assert_eq!(step.value_at(0.85), Some(1.0));
    assert_eq!(step.value_at(1.0), Some(1.0));
    assert_eq!(step.value_at(1.5499), Some(1.0));
    // At exactly 1.55 -> new sample's value; after last -> last.
    assert_eq!(step.value_at(1.55), Some(0.0));
    assert_eq!(step.value_at(2.0), Some(0.0));
    assert_eq!(step.value_at(100.0), Some(0.0));
    // Non-finite time -> first value.
    assert_eq!(step.value_at(f32::NAN), Some(0.0));
    assert_eq!(step.value_at(f32::INFINITY), Some(0.0));

    // Step samples starting later than 0 clamp at t = 0.
    let late_step = channel(&[(1.0, 10.0), (2.0, 20.0)], TelemetryInterpolation::Step);
    assert_eq!(late_step.value_at(0.0), Some(10.0));
    assert_eq!(late_step.value_at(1.99), Some(10.0));
    assert_eq!(late_step.value_at(2.0), Some(20.0));
}

#[test]
fn empty_channel_returns_none_from_value_at() {
    let empty = channel(&[], TelemetryInterpolation::Linear);
    assert_eq!(empty.value_at(0.0), None);
    assert_eq!(empty.value_at(f32::NAN), None);
    // An empty channel is invalid (E014 at .samples), not a panic.
    let mut scene = parse(&telemetry_doc());
    scene.telemetry.get_mut("bearing_temp").unwrap().samples.clear();
    assert!(pairs(&scene)
        .contains(&(error_code::TELEMETRY.to_string(), "telemetry.bearing_temp.samples".to_string())));
}

// ---------------------------------------------------------------------------
// Material updates
// ---------------------------------------------------------------------------

fn updates_at(scene: &Scene, t: f32) -> Vec<(String, TelemetryTarget, Vec<f32>)> {
    scene.telemetry_material_updates_at(t)
}

#[test]
fn material_updates_follow_the_rfc_mapping_in_binding_id_order() {
    let scene = parse(&telemetry_doc());
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());

    // t = 0: every binding uses its `from` value (matches authored colours
    // for valve_alert / bearing_sensor because `from` == authored material).
    let at0 = updates_at(&scene, 0.0);
    assert_eq!(
        at0.iter().map(|(material, target, _)| (material.as_str(), *target)).collect::<Vec<_>>(),
        vec![
            ("sensor_cyan", TelemetryTarget::MaterialBaseColor),     // bearing_sensor
            ("telemetry_board", TelemetryTarget::MaterialEmissive),  // board_alert
            ("sensor_amber", TelemetryTarget::MaterialBaseColor),    // valve_alert
        ]
    );
    assert_values_close(&at0[0].2, &[0.08, 0.86, 0.84, 1.0]);
    assert_values_close(&at0[1].2, &[1.0, 1.0, 1.0]);
    assert_values_close(&at0[2].2, &[1.0, 0.6, 0.05, 1.0]);

    // t = 0.9: bearing_temp = 86 -> k = (86 - 40) / 50 = 0.92 for both temp
    // bindings; valve_state step at 0.9 = 1 -> valve_alert at `to`.
    let at09 = updates_at(&scene, 0.9);
    assert_values_close(&at09[0].2, &[0.08 + 0.92 * 0.92, 0.86 - 0.92 * 0.68, 0.84 - 0.92 * 0.78, 1.0]);
    assert_values_close(&at09[1].2, &[1.0, 1.0 - 0.92 * 0.85, 1.0 - 0.92 * 0.92]);
    assert_values_close(&at09[2].2, &[1.0, 0.1, 0.05, 1.0]);

    // t = 0.8499: valve_state is still 0 -> valve_alert stays at `from`.
    assert_values_close(&updates_at(&scene, 0.8499)[2].2, &[1.0, 0.6, 0.05, 1.0]);
    // t = 0.85: exact sample time -> step switches to the new value.
    assert_values_close(&updates_at(&scene, 0.85)[2].2, &[1.0, 0.1, 0.05, 1.0]);

    // t = 1.5: bearing_temp = 94 + (40 - 94) * 0.5 = 67 (linear in the 1..2
    // segment); valve_state step = 1; check interpolation mid-ramp.
    let at15 = updates_at(&scene, 1.5);
    let k = (67.0 - 40.0) / 50.0;
    assert_values_close(
        &at15[0].2,
        &[0.08 + k * 0.92, 0.86 + k * (0.18 - 0.86), 0.84 + k * (0.06 - 0.84), 1.0],
    );
    assert_values_close(&at15[1].2, &[1.0, 1.0 + k * (0.15 - 1.0), 1.0 + k * (0.08 - 1.0)]);
    assert_values_close(&at15[2].2, &[1.0, 0.1, 0.05, 1.0]);

    // After the last sample both channels clamp: bearing_temp -> 40 (from),
    // valve_state -> 0 (from).
    let at100 = updates_at(&scene, 100.0);
    assert_values_close(&at100[0].2, &[0.08, 0.86, 0.84, 1.0]);
    assert_values_close(&at100[1].2, &[1.0, 1.0, 1.0]);
    assert_values_close(&at100[2].2, &[1.0, 0.6, 0.05, 1.0]);

    // Non-finite time: channels clamp to first samples -> same as t = 0.
    assert_eq!(updates_at(&scene, f32::NAN), at0);
    assert_eq!(updates_at(&scene, f32::INFINITY), at0);

    // Input clamping: below min -> from; above max -> to.
    let mut clamped = base_doc();
    clamped["telemetry"] = json!({"temp": channel_json(&[(0.0, 0.0), (1.0, 100.0)], None, None)});
    clamped["bindings"] = json!({
        "b": binding_json("temp", "material.metallic", "sensor_cyan", [25.0, 75.0], &[0.1], &[0.9])
    });
    let clamped = parse(&clamped);
    assert_values_close(&updates_at(&clamped, 0.0)[0].2, &[0.1]);
    assert_close(updates_at(&clamped, 0.5)[0].2[0], 0.5);
    assert_values_close(&updates_at(&clamped, 1.0)[0].2, &[0.9]);
}

#[test]
fn telemetry_updates_cover_all_four_targets_and_later_bindings_win() {
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "ramp": channel_json(&[(0.0, 0.0), (1.0, 1.0)], None, None),
        "switch": channel_json(&[(0.0, 0.0), (0.5, 1.0)], Some("step"), None)
    });
    // Insertion order in JSON is reverse of binding-id order on purpose.
    doc["bindings"] = json!({
        "z_base": binding_json("ramp", "material.base_color", "sensor_cyan", [0.0, 1.0], &[0.0, 0.0, 0.0, 1.0], &[1.0, 1.0, 1.0, 1.0]),
        "y_emissive": binding_json("ramp", "material.emissive", "sensor_cyan", [0.0, 1.0], &[0.0, 0.0, 0.0], &[1.0, 0.5, 0.25]),
        "x_metallic": binding_json("ramp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.0], &[1.0]),
        "w_roughness": binding_json("ramp", "material.roughness", "sensor_cyan", [0.0, 1.0], &[0.25], &[0.75]),
        "v_override": binding_json("ramp", "material.base_color", "sensor_cyan", [0.0, 1.0], &[0.2, 0.2, 0.2, 1.0], &[0.4, 0.4, 0.4, 1.0]),
        "u_switch": binding_json("switch", "material.metallic", "sensor_amber", [0.0, 1.0], &[0.3], &[0.7])
    });
    let scene = parse(&doc);
    assert!(scene.validate().is_empty(), "{:?}", scene.validate());

    let updates = updates_at(&scene, 0.5);
    let ids: Vec<(&str, TelemetryTarget)> = updates
        .iter()
        .map(|(material, target, _)| (material.as_str(), *target))
        .collect();
    assert_eq!(
        ids,
        vec![
            ("sensor_amber", TelemetryTarget::MaterialMetallic), // u_switch
            ("sensor_cyan", TelemetryTarget::MaterialBaseColor), // v_override
            ("sensor_cyan", TelemetryTarget::MaterialRoughness), // w_roughness
            ("sensor_cyan", TelemetryTarget::MaterialMetallic),  // x_metallic
            ("sensor_cyan", TelemetryTarget::MaterialEmissive),  // y_emissive
            ("sensor_cyan", TelemetryTarget::MaterialBaseColor), // z_base
        ],
        "updates must be emitted in binding-id (BTreeMap) order"
    );
    // All four target arities are present and computed with the same k.
    assert_values_close(&updates[0].2, &[0.7]); // u_switch: step switched at 0.5
    assert_values_close(&updates[1].2, &[0.3, 0.3, 0.3, 1.0]); // v_override: from + (to-from)*0.5
    assert_values_close(&updates[2].2, &[0.5]);
    assert_values_close(&updates[3].2, &[0.5]);
    assert_values_close(&updates[4].2, &[0.5, 0.25, 0.125]);
    assert_values_close(&updates[5].2, &[0.5, 0.5, 0.5, 1.0]);

    // "Later bindings for the same material+property win": applying in order
    // leaves the last entry (z_base) for sensor_cyan/base_color.
    let winning = updates
        .iter()
        .rev()
        .find(|(material, target, _)| {
            material == "sensor_cyan" && *target == TelemetryTarget::MaterialBaseColor
        })
        .expect("a base_color update for sensor_cyan");
    assert_values_close(&winning.2, &[0.5, 0.5, 0.5, 1.0]);

    // A different time still preserves order (values change, order does not).
    let early = updates_at(&scene, 0.0);
    let early_ids: Vec<(&str, TelemetryTarget)> = early
        .iter()
        .map(|(material, target, _)| (material.as_str(), *target))
        .collect();
    assert_eq!(early_ids, ids);
    assert_values_close(&early[0].2, &[0.3]);
    assert_values_close(&early[2].2, &[0.25]);
    assert_values_close(&early[5].2, &[0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn material_updates_skip_missing_or_invalid_references_without_panicking() {
    let base = parse(&telemetry_doc());
    assert_eq!(updates_at(&base, 0.0).len(), 3);

    // Missing material: only that binding is skipped.
    let mut missing_material = base.clone();
    missing_material.materials.remove("sensor_cyan");
    let updates = updates_at(&missing_material, 0.0);
    assert_eq!(updates.len(), 2);
    assert!(updates.iter().all(|(material, _, _)| material != "sensor_cyan"));

    // Missing channel: bindings on it are skipped.
    let mut missing_channel = base.clone();
    missing_channel.telemetry.remove("bearing_temp");
    let updates = updates_at(&missing_channel, 0.0);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, "sensor_amber");

    // Empty channel -> value_at None -> skipped.
    let mut empty_channel = base.clone();
    empty_channel.telemetry.get_mut("bearing_temp").unwrap().samples.clear();
    assert_eq!(updates_at(&empty_channel, 0.0).len(), 1);

    // Wrong from/to arity -> skipped defensively.
    let mut wrong_arity = base.clone();
    wrong_arity.bindings.get_mut("bearing_sensor").unwrap().from = vec![0.5; 2];
    assert_eq!(updates_at(&wrong_arity, 0.0).len(), 2);

    // Invalid input range -> skipped defensively.
    let mut bad_input = base.clone();
    bad_input.bindings.get_mut("bearing_sensor").unwrap().input = [90.0, 40.0];
    assert_eq!(updates_at(&bad_input, 0.0).len(), 2);

    // No bindings -> empty.
    let mut none = base.clone();
    none.bindings.clear();
    assert!(updates_at(&none, 0.0).is_empty());
}

// ---------------------------------------------------------------------------
// Runtime preview + diff
// ---------------------------------------------------------------------------

#[test]
fn telemetry_alone_enables_runtime_preview_and_uses_default_sample_times() {
    // Channels only (no runtime, motion, animator, bindings).
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": channel_json(&TEMP_SAMPLES, None, None)});
    let scene = parse(&doc);
    assert!(scene.has_telemetry());
    assert!(!scene.has_motion());
    assert!(!scene.has_animation());
    assert!(scene.supports_runtime_preview());
    let runtime = scene.runtime_settings();
    assert_eq!(runtime.fps, 8);
    assert_eq!(runtime.duration_s, 2.0);
    let times = scene.preview_times();
    assert_eq!(times.len(), 16);
    assert_eq!(times[0], 0.0);
    assert!(times.iter().all(|t| *t >= 0.0 && *t <= 2.0));

    // Binding-only (unvalidated) also counts as telemetry data for availability.
    let mut only_bindings = parse(&base_doc());
    only_bindings.bindings.insert(
        "b".to_string(),
        TelemetryBinding {
            channel: "missing".to_string(),
            target: TelemetryTarget::MaterialMetallic,
            material: "sensor_cyan".to_string(),
            input: [0.0, 1.0],
            from: vec![0.0],
            to: vec![1.0],
        },
    );
    assert!(only_bindings.has_telemetry());
    assert!(only_bindings.supports_runtime_preview());
    assert!(!only_bindings.validate().is_empty());

    // With an explicit runtime the block's sample times are used unchanged.
    let mut with_runtime = base_doc();
    with_runtime["runtime"] = json!({"fps": 4, "duration_s": 2.0, "loop": false});
    with_runtime["telemetry"] = json!({"temp": channel_json(&TEMP_SAMPLES, None, None)});
    let scene = parse(&with_runtime);
    let times = scene.preview_times();
    assert_eq!(times, vec![0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75]);

    // An empty telemetry/bindings pair does not enable runtime preview.
    let mut empty = base_doc();
    empty["telemetry"] = json!({});
    empty["bindings"] = json!({});
    let scene = parse(&empty);
    assert!(!scene.has_telemetry());
    assert!(!scene.supports_runtime_preview());
}

#[test]
fn diff_reports_telemetry_and_bindings_changes_and_omits_false_flags() {
    let base = parse(&base_doc());
    let full = parse(&telemetry_doc());

    let diff = base.diff(&full);
    assert!(diff.telemetry_changed);
    assert!(diff.bindings_changed);
    let value = serde_json::to_value(&diff).unwrap();
    assert_eq!(value["telemetry_changed"], true);
    assert_eq!(value["bindings_changed"], true);

    // Reverse direction flags both too.
    let reverse = full.diff(&base);
    assert!(reverse.telemetry_changed);
    assert!(reverse.bindings_changed);

    // No change: flags false and omitted from JSON.
    let same = full.diff(&full.clone());
    assert!(!same.telemetry_changed);
    assert!(!same.bindings_changed);
    let value = serde_json::to_value(&same).unwrap();
    assert!(value.get("telemetry_changed").is_none());
    assert!(value.get("bindings_changed").is_none());

    // Telemetry-only change does not flag bindings; binding-only change does not
    // flag telemetry.
    let mut telemetry_only = full.clone();
    telemetry_only.telemetry.get_mut("bearing_temp").unwrap().samples[0].v = 41.0;
    let diff = full.diff(&telemetry_only);
    assert!(diff.telemetry_changed);
    assert!(!diff.bindings_changed);
    let mut binding_only = full.clone();
    binding_only.bindings.get_mut("bearing_sensor").unwrap().input = [30.0, 90.0];
    let diff = full.diff(&binding_only);
    assert!(!diff.telemetry_changed);
    assert!(diff.bindings_changed);

    // Unrelated scene types still do not leak into the new flags.
    let diff = SceneDiff::default();
    assert!(!diff.telemetry_changed);
    assert!(!diff.bindings_changed);
    assert_eq!(base.diff(&base).telemetry_changed, false);
}

// ---------------------------------------------------------------------------
// Strict JSON
// ---------------------------------------------------------------------------

#[test]
fn strict_json_rejects_arrays_at_telemetry_map_and_struct_positions() {
    // `telemetry: []` -> E000 at `telemetry`.
    let mut doc = base_doc();
    doc["telemetry"] = json!([]);
    let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(errors.0.len(), 1, "{errors}");
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("telemetry"));
    assert!(errors.0[0].message.contains("array"), "{errors}");

    // Channel given as positional array -> E000 at `telemetry.temp`.
    for channel_value in [json!([]), json!(["C", "linear", []]), json!([1, 2])] {
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": channel_value});
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0[0].code, error_code::PARSE, "{errors}");
        assert_eq!(errors.0[0].path.as_deref(), Some("telemetry.temp"), "{errors}");
        assert!(errors.0[0].message.contains("array"), "{errors}");
    }

    // Sample given as positional array -> E000 at samples[i].
    for sample in [json!([]), json!([0.0, 1.0])] {
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0, "v": 0.0}, sample]}});
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0[0].code, error_code::PARSE, "{errors}");
        assert_eq!(errors.0[0].path.as_deref(), Some("telemetry.temp.samples[1]"), "{errors}");
        assert!(errors.0[0].message.contains("array"), "{errors}");
    }

    // `bindings: []` -> E000 at `bindings`.
    let mut doc = base_doc();
    doc["bindings"] = json!([]);
    let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("bindings"));
    assert!(errors.0[0].message.contains("array"), "{errors}");

    // Binding given as a positional array (would otherwise fill the struct
    // positionally) -> E000 at `bindings.b`.
    for binding in [
        json!([]),
        json!(["temp", "material.metallic", "sensor_cyan", [0.0, 1.0], [0.1], [0.9]]),
    ] {
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0, "v": 0.0}]}});
        doc["bindings"] = json!({"b": binding});
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0[0].code, error_code::PARSE, "{errors}");
        assert_eq!(errors.0[0].path.as_deref(), Some("bindings.b"), "{errors}");
        assert!(errors.0[0].message.contains("array"), "{errors}");
    }

    // The custom Deserialize used by `serde_json::from_str` / `set` performs
    // the same positional-array rejection (no `validate()` involved).
    let mut doc = base_doc();
    doc["bindings"] = json!({
        "b": ["temp", "material.metallic", "sensor_cyan", [0.0, 1.0], [0.1], [0.9]]
    });
    doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0, "v": 0.0}]}});
    let error = serde_json::from_str::<Scene>(&doc.to_string()).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("array") && message.contains("bindings.b"), "{message}");
}

#[test]
fn strict_json_rejects_unknown_fields_wrong_types_and_missing_required_fields() {
    let expect_parse_error = |doc: Value, label: &str| {
        let errors = Scene::from_json_str(&doc.to_string())
            .expect_err(&format!("{label}: scene should not parse"));
        assert_eq!(errors.0[0].code, error_code::PARSE, "{label}: {errors}");
    };

    // Unknown fields on channel / sample / binding.
    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "temp": {"samples": [{"t": 0.0, "v": 0.0}], "label": "x"}
    });
    expect_parse_error(doc, "unknown channel field");

    let mut doc = base_doc();
    doc["telemetry"] = json!({
        "temp": {"samples": [{"t": 0.0, "v": 0.0, "note": "x"}]}
    });
    expect_parse_error(doc, "unknown sample field");

    let mut doc = binding_only_doc(binding_json(
        "temp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9],
    ));
    doc["bindings"]["b"]["enabled"] = json!(true);
    expect_parse_error(doc, "unknown binding field");

    // Wrong scalar/array types.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"unit": 5, "samples": [{"t": 0.0, "v": 0.0}]}});
    expect_parse_error(doc, "unit number");
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": "nope"}});
    expect_parse_error(doc, "samples string");
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": "0", "v": 0.0}]}});
    expect_parse_error(doc, "t string");
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0, "v": null}]}});
    expect_parse_error(doc, "v null");
    let mut doc = binding_only_doc(binding_json(
        "temp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9],
    ));
    doc["bindings"]["b"]["input"] = json!([0.0, 1.0, 2.0]);
    expect_parse_error(doc, "input wrong length");
    let mut doc = binding_only_doc(binding_json(
        "temp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9],
    ));
    doc["bindings"]["b"]["from"] = json!("0.1");
    expect_parse_error(doc, "from string");
    let mut doc = binding_only_doc(binding_json(
        "temp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9],
    ));
    doc["bindings"]["b"]["channel"] = json!(7);
    expect_parse_error(doc, "channel number");

    // Missing required fields.
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {}});
    expect_parse_error(doc, "channel missing samples");
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"t": 0.0}]}});
    expect_parse_error(doc, "sample missing v");
    let mut doc = base_doc();
    doc["telemetry"] = json!({"temp": {"samples": [{"v": 0.0}]}});
    expect_parse_error(doc, "sample missing t");
    for field in ["channel", "target", "material", "input", "from", "to"] {
        let mut binding = binding_json(
            "temp", "material.metallic", "sensor_cyan", [0.0, 1.0], &[0.1], &[0.9],
        );
        binding.as_object_mut().unwrap().remove(field);
        expect_parse_error(binding_only_doc(binding), &format!("binding missing {field}"));
    }

    // Telemetry map / bindings map values must be objects (not strings/numbers/null).
    for bad in [json!("x"), json!(5), json!(null), json!(true)] {
        let mut doc = base_doc();
        doc["telemetry"] = bad.clone();
        expect_parse_error(doc, &format!("telemetry = {bad}"));
        let mut doc = base_doc();
        doc["bindings"] = bad.clone();
        expect_parse_error(doc, &format!("bindings = {bad}"));
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": bad.clone()});
        expect_parse_error(doc, &format!("channel = {bad}"));
        let mut doc = base_doc();
        doc["telemetry"] = json!({"temp": {"samples": [bad.clone()]}});
        expect_parse_error(doc, &format!("sample = {bad}"));
    }
}

#[test]
fn strict_json_duplicate_keys_are_e000_with_their_path() {
    // Duplicate channel id.
    let raw = r#"{
        "telemetry": {
            "temp": {"samples": [{"t": 0.0, "v": 1.0}]},
            "temp": {"samples": [{"t": 0.0, "v": 2.0}]}
        }
    }"#;
    let errors = Scene::from_json_str(raw).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE, "{errors}");
    assert_eq!(errors.0[0].path.as_deref(), Some("telemetry.temp"), "{errors}");
    assert!(errors.0[0].message.contains("duplicate"), "{errors}");

    // Duplicate sample key.
    let raw = r#"{
        "telemetry": {
            "temp": {"samples": [{"t": 0.0, "t": 1.0, "v": 1.0}]}
        }
    }"#;
    let errors = Scene::from_json_str(raw).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("telemetry.temp.samples[0].t"), "{errors}");
    assert!(errors.0[0].message.contains("duplicate"), "{errors}");

    // Duplicate binding id.
    let raw = r#"{
        "telemetry": {"temp": {"samples": [{"t": 0.0, "v": 1.0}]}},
        "bindings": {
            "b": {"channel": "temp", "target": "material.metallic", "material": "m", "input": [0, 1], "from": [0], "to": [1]},
            "b": {"channel": "temp", "target": "material.metallic", "material": "m", "input": [0, 1], "from": [0], "to": [1]}
        }
    }"#;
    let errors = Scene::from_json_str(raw).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
    assert_eq!(errors.0[0].path.as_deref(), Some("bindings.b"), "{errors}");
    assert!(errors.0[0].message.contains("duplicate"), "{errors}");
}
