use nx_scene::{Material, Pattern, PatternKind, Primitive, Scene, error_code};
use serde_json::json;

fn base_doc() -> serde_json::Value {
    json!({
        "settings": {"width": 320, "height": 180},
        "entities": {"cam": {"camera": {}}, "hero": {"mesh": {"primitive": "cube", "material": "m"}}},
        "materials": {"m": {}}
    })
}

#[test]
fn new_primitives_are_accepted_and_roundtrip() {
    for (name, expected) in [
        ("cylinder", Primitive::Cylinder),
        ("cone", Primitive::Cone),
        ("torus", Primitive::Torus),
        ("capsule", Primitive::Capsule),
        ("cube", Primitive::Cube),
    ] {
        let doc = json!({
            "settings": {"width": 320, "height": 180},
            "entities": {
                "cam": {"camera": {}},
                "hero": {"mesh": {"primitive": name, "material": "m"}}
            },
            "materials": {"m": {}}
        });
        let scene = Scene::from_json_str(&doc.to_string()).unwrap();
        assert_eq!(scene.entities["hero"].mesh.as_ref().unwrap().primitive, expected);
        let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
        assert_eq!(scene, again);
    }
    let mut doc = base_doc();
    doc["entities"]["hero"]["mesh"]["primitive"] = json!("pyramid");
    let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(errors.0[0].code, error_code::PARSE);
}

#[test]
fn pattern_and_unlit_are_optional_and_roundtrip() {
    // Old material JSON does not gain new keys.
    let plain = Scene::from_json_str(&base_doc().to_string()).unwrap();
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value["materials"]["m"].get("pattern").is_none());
    assert!(value["materials"]["m"].get("unlit").is_none());
    assert_eq!(plain.materials["m"].pattern, None);
    assert!(!plain.materials["m"].unlit);

    let mut doc = base_doc();
    doc["materials"]["m"] = json!({
        "base_color": [1.0, 1.0, 1.0, 1.0],
        "pattern": {
            "kind": "checker",
            "color_a": [0.9, 0.7, 0.2, 1.0],
            "color_b": [0.1, 0.4, 0.6, 1.0],
            "scale": 6
        },
        "unlit": true
    });
    doc["entities"]["hero"]["mesh"]["primitive"] = json!("torus");
    let scene = Scene::from_json_str(&doc.to_string()).unwrap();
    let material = &scene.materials["m"];
    let pattern = material.pattern.as_ref().unwrap();
    assert_eq!(pattern.kind, PatternKind::Checker);
    assert_eq!(pattern.color_a, [0.9, 0.7, 0.2, 1.0]);
    assert_eq!(pattern.scale, 6);
    assert!(material.unlit);
    let again = Scene::from_json_str(&scene.to_json_string_pretty()).unwrap();
    assert_eq!(scene, again);

    // Minimal pattern: kind is required, colours/scale have defaults.
    let mut doc = base_doc();
    doc["materials"]["m"] = json!({"pattern": {"kind": "stripes"}});
    let scene = Scene::from_json_str(&doc.to_string()).unwrap();
    let pattern = scene.materials["m"].pattern.as_ref().unwrap();
    assert_eq!(pattern.kind, PatternKind::Stripes);
    assert_eq!(pattern.scale, 8);
    assert_eq!(pattern.color_a, [0.92, 0.9, 0.82, 1.0]);
    assert_eq!(pattern.color_b, [0.08, 0.09, 0.12, 1.0]);
    assert!(scene.validate().is_empty());

    for kind in ["grid", "dots"] {
        let mut doc = base_doc();
        doc["materials"]["m"] = json!({"pattern": {"kind": kind}});
        let scene = Scene::from_json_str(&doc.to_string()).unwrap();
        assert!(scene.materials["m"].pattern.is_some());
    }
    // Unknown kinds / typo fields are parse errors.
    for bad in [
        json!({"pattern": {"kind": "plaid"}}),
        json!({"pattern": {"kind": "checker", "typo": 1}}),
        json!({"pattern": {"scale": 8}}),
    ] {
        let mut doc = base_doc();
        doc["materials"]["m"] = bad;
        let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
        assert_eq!(errors.0[0].code, error_code::PARSE);
    }
}

#[test]
fn pattern_and_material_validation_paths() {
    let mut doc = base_doc();
    doc["materials"]["m"] = json!({
        "pattern": {
            "kind": "checker",
            "color_a": [2.0, 0.5, 0.5, 1.0],
            "color_b": [0.5, -0.1, 0.5, 1.5],
            "scale": 1
        }
    });
    let scene = Scene::from_json_str(&doc.to_string()).unwrap_err();
    let paths: Vec<String> = scene.0.iter().filter_map(|e| e.path.clone()).collect();
    for expected in [
        "materials.m.pattern.color_a[0]",
        "materials.m.pattern.color_b[1]",
        "materials.m.pattern.color_b[3]",
        "materials.m.pattern.scale",
    ] {
        assert!(paths.contains(&expected.to_string()), "missing {expected} in {paths:?}");
    }
    assert!(scene.0.iter().all(|e| e.code == error_code::MATERIAL));

    let mut doc = base_doc();
    doc["materials"]["m"] = json!({"pattern": {"kind": "dots", "scale": 65}});
    let errors = Scene::from_json_str(&doc.to_string()).unwrap_err();
    assert_eq!(errors.0[0].path.as_deref(), Some("materials.m.pattern.scale"));

    // Rust-constructed NaN must be reported at the material pattern path.
    let mut scene = Scene::from_json_str(&base_doc().to_string()).unwrap();
    let mut material = Material::default();
    material.pattern = Some(Pattern {
        kind: PatternKind::Grid,
        color_a: [f32::NAN, 0.0, 0.0, 1.0],
        color_b: [0.0, 0.0, 0.0, 1.0],
        scale: 8,
    });
    scene.materials.insert("m".into(), material);
    let errors = scene.validate();
    assert!(errors
        .iter()
        .any(|e| e.path.as_deref() == Some("materials.m.pattern.color_a[0]")));
}

#[test]
fn material_pattern_default_is_checker_and_diff_sees_changes() {
    let before = Scene::from_json_str(&base_doc().to_string()).unwrap();
    let mut doc = base_doc();
    doc["materials"]["m"] = json!({"unlit": true, "pattern": {"kind": "dots", "scale": 12}});
    let after = Scene::from_json_str(&doc.to_string()).unwrap();
    assert_eq!(Pattern::default().kind, PatternKind::Checker);
    assert_eq!(Pattern::default().scale, 8);
    let diff = before.diff(&after);
    assert_eq!(diff.changed_materials, vec!["m".to_string()]);
}
