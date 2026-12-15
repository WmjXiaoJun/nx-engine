use nx_scene::*;
use serde_json::json;

const SAMPLE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03] },
  "materials": {
    "steel": { "base_color": [0.6, 0.65, 0.7, 1.0], "metallic": 0.9, "roughness": 0.25 }
  },
  "entities": {
    "sun": {
      "light": { "type": "directional", "color": [1.0, 0.95, 0.9], "intensity": 3.0 },
      "transform": { "rotation_euler_deg": [-45.0, 30.0, 0.0] }
    },
    "camera": {
      "camera": { "fov_deg": 60.0, "near": 0.1, "far": 1000.0 },
      "transform": { "translation": [0.0, 1.0, 5.0] }
    },
    "hero": {
      "name": "Hero Cube",
      "description": "the red metal cube the player controls",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0], "scale": [1.0, 1.0, 1.0] }
    }
  }
}"#;

fn parse(input: &str) -> Result<Scene, SceneErrors> {
    Scene::from_json_str(input)
}

fn codes(errors: &SceneErrors) -> Vec<String> {
    errors.iter().map(|error| error.code.clone()).collect()
}

#[test]
fn sample_scene_parses_and_validates() {
    let scene = parse(SAMPLE).unwrap();
    assert_eq!(scene.version, 1);
    assert_eq!(scene.revision, 3);
    assert_eq!(scene.entities.len(), 3);
    assert_eq!(scene.materials.len(), 1);
    let hero = scene.entities.get("hero").unwrap();
    assert_eq!(hero.mesh.as_ref().unwrap().material, "steel");
    assert_eq!(hero.tags, vec!["player".to_string()]);
    assert_eq!(
        scene.active_camera().map(|(id, _)| id),
        Some("camera")
    );
    // Round-trip canonical JSON.
    let json = scene.to_json_string_pretty();
    let reparsed: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(scene, reparsed);
}

#[test]
fn defaults_are_filled_for_omitted_fields() {
    let scene = parse(r#"{"entities":{"camera":{"camera":{}}},"materials":{}}"#).unwrap();
    assert_eq!(scene.version, 1);
    assert_eq!(scene.revision, 0);
    assert_eq!(scene.settings.width, 1280);
    assert_eq!(scene.settings.height, 720);
    let camera = scene.entities["camera"].camera.as_ref().unwrap();
    assert_eq!(camera.fov_deg, 60.0);
    assert_eq!(camera.near, 0.1);
    assert_eq!(camera.far, 1000.0);
    assert!(camera.active);
    assert_eq!(scene.entities["camera"].transform.scale, [1.0, 1.0, 1.0]);
}

#[test]
fn unknown_fields_are_parse_errors() {
    let errors = parse(r#"{"entities":{},"mystery":true}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE]);
    let errors = parse(r#"{"entities":{"hero":{"mesh":{"primitive":"cube","material":"m","typo":1}}},"materials":{"m":{}}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::PARSE]);
}

#[test]
fn unknown_material_reference_is_reported_with_hint() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["entities"]["hero"]["mesh"]["material"] = json!("missing");
    let errors = parse(&value.to_string()).unwrap_err();
    let error = errors.first().unwrap();
    assert_eq!(error.code, error_code::MATERIAL_REF);
    assert_eq!(error.path.as_deref(), Some("entities.hero.mesh.material"));
    assert!(error.hint.as_deref().unwrap().contains("missing"));
}

#[test]
fn invalid_camera_and_light_values_are_reported() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["entities"]["camera"]["camera"]["fov_deg"] = json!(200.0);
    value["entities"]["camera"]["camera"]["far"] = json!(0.05);
    value["entities"]["sun"]["light"]["intensity"] = json!(-1.0);
    let errors = parse(&value.to_string()).unwrap_err();
    let list = codes(&errors);
    assert!(list.contains(&error_code::CAMERA.to_string()));
    assert!(list.contains(&error_code::LIGHT.to_string()));
    assert!(errors
        .iter()
        .any(|error| error.path.as_deref() == Some("entities.camera.camera.fov_deg")));
}

#[test]
fn material_values_are_range_checked() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["materials"]["steel"]["metallic"] = json!(1.5);
    value["materials"]["steel"]["base_color"][0] = json!(-0.1);
    value["materials"]["steel"]["roughness"] = json!(0.0);
    let errors = parse(&value.to_string()).unwrap_err();
    assert!(codes(&errors).iter().all(|code| code == error_code::MATERIAL));
    let paths: Vec<_> = errors.iter().filter_map(|error| error.path.clone()).collect();
    assert!(paths.contains(&"materials.steel.metallic".to_string()));
    assert!(paths.contains(&"materials.steel.base_color[0]".to_string()));
    assert!(paths.contains(&"materials.steel.roughness".to_string()));
}

#[test]
fn ids_reject_dots_and_whitespace() {
    assert!(is_valid_id("hero_cube-01"));
    assert!(!is_valid_id(""));
    assert!(!is_valid_id("1hero"));
    assert!(!is_valid_id("hero.cube"));
    assert!(!is_valid_id("hero cube"));
    let errors = parse(r#"{"entities":{"bad.id":{}}}"#).unwrap_err();
    assert_eq!(codes(&errors), vec![error_code::ID]);
}

#[test]
fn schema_version_and_active_camera_are_checked() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["version"] = json!(99);
    value["settings"]["active_camera"] = json!("nobody");
    let errors = parse(&value.to_string()).unwrap_err();
    let list = codes(&errors);
    assert!(list.contains(&error_code::SCHEMA_VERSION.to_string()));
    assert!(list.contains(&error_code::CAMERA.to_string()));
}

#[test]
fn active_camera_prefers_explicit_then_first_active() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["entities"]["camera2"] = json!({"camera": {"active": false}});
    let scene = parse(&value.to_string()).unwrap();
    assert_eq!(scene.active_camera().unwrap().0, "camera");

    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    value["settings"]["active_camera"] = json!("camera");
    let scene = parse(&value.to_string()).unwrap();
    assert_eq!(scene.active_camera().unwrap().0, "camera");
}

#[test]
fn diff_reports_semantic_changes() {
    let before = parse(SAMPLE).unwrap();
    let mut after = before.clone();
    after.revision = 4;
    after
        .entities
        .get_mut("hero")
        .unwrap()
        .transform
        .translation[1] = 1.5;
    after.materials.get_mut("steel").unwrap().roughness = 0.4;
    after
        .entities
        .insert("floor".to_string(), Entity::default());
    let diff = before.diff(&after);
    assert_eq!(diff.revision_before, 3);
    assert_eq!(diff.revision_after, 4);
    assert!(diff.settings_changed == false);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);
    assert_eq!(diff.added_entities, vec!["floor".to_string()]);
    assert_eq!(diff.changed_materials, vec!["steel".to_string()]);
    assert!(diff.removed_entities.is_empty());
    // Diff is symmetric for additions/removals.
    let reverse = after.diff(&before);
    assert_eq!(reverse.removed_entities, vec!["floor".to_string()]);
    assert!(reverse.added_entities.is_empty());
}

#[test]
fn finite_checks_reject_nan_and_zero_scale() {
    let mut value: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    // JSON cannot encode NaN; zero scale and non-finite must still be caught
    // by validation (non-finite can enter via typed APIs).
    value["entities"]["hero"]["transform"]["scale"] = json!([0.0, 1.0, 1.0]);
    let errors = parse(&value.to_string()).unwrap_err();
    assert!(codes(&errors).contains(&error_code::VALUE.to_string()));
    let mut scene = parse(SAMPLE).unwrap();
    scene.entities.get_mut("hero").unwrap().transform.translation[0] = f32::NAN;
    let errors = scene.validate();
    assert!(errors.iter().any(|error| error.code == error_code::VALUE));
}
