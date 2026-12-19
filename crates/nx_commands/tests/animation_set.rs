//! Schema-aware `set` coverage for property animation clips (`Scene.animations`)
//! and per-entity animators (RFC-0008):
//!
//! * `set animations = {...}` replaces/adds/clears the whole clip map; `{}`
//!   clears it and the key is omitted from the wire format when empty;
//! * existing clips are editable as a whole object and through every documented
//!   child path (`duration_s`, `loop`, `tracks`, `tracks.N`,
//!   `tracks.N.target` / `.property` / `.keys`, `tracks.N.keys.M`,
//!   `.keys.M.at` / `.value` / `.value.K` / `.easing`);
//! * `set animations.<new>` still fails `C_PATH_NOT_FOUND` (map entries are not
//!   created by `set`);
//! * `set entities.<id>.animator` whole object / `null` / sub-paths; sub-paths
//!   materialize `Animator::default()` first, whose empty `clip` fails `E012`
//!   until a valid clip is assigned, and `animator = []` is `C_DESERIALIZE`;
//! * invalid clip ids, durations, key ordering/ranges, non-finite values,
//!   duplicate tracks and animator clips/speeds roll back atomically and are
//!   attributed to the op that introduced the `E012` state;
//! * type/shape errors are `C_DESERIALIZE`, unknown fields are rejected and
//!   unknown paths are `C_PATH_NOT_FOUND`;
//! * `SceneDiff::animations_changed` vs `changed_entities`, wire format and
//!   JSON round-trip.

use nx_commands::*;
use nx_scene::*;
use serde_json::{json, Value};

/// Base scene: revision 3, no `animations` map, no entity `animator`.
const BASE: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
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
      "description": "the red metal cube",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0] }
    }
  }
}"#;

/// Same content as [`BASE`], plus two clips (`wave`, `slide`) and a `hero`
/// animator bound to `wave` (the "existing blocks" editing case).
const WITH_ANIMATION: &str = r#"{
  "version": 1,
  "revision": 3,
  "settings": { "width": 640, "height": 360, "clear_color": [0.02, 0.02, 0.03], "active_camera": "camera" },
  "animations": {
    "wave": {
      "duration_s": 2.0,
      "loop": true,
      "tracks": [
        {
          "target": "hero",
          "property": "transform.rotation_euler_deg",
          "keys": [
            { "at": 0.0, "value": [0.0, 0.0, 0.0] },
            { "at": 1.0, "value": [0.0, 90.0, 0.0], "easing": "smooth" },
            { "at": 2.0, "value": [0.0, 0.0, 0.0] }
          ]
        }
      ]
    },
    "slide": {
      "duration_s": 1.0,
      "loop": false,
      "tracks": [
        {
          "target": "hero",
          "property": "transform.translation",
          "keys": [
            { "at": 0.0, "value": [0.0, 0.5, 0.0], "easing": "step" },
            { "at": 1.0, "value": [2.0, 0.5, 0.0] }
          ]
        }
      ]
    }
  },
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
      "description": "the red metal cube",
      "tags": ["player"],
      "mesh": { "primitive": "cube", "material": "steel", "cast_shadow": true },
      "transform": { "translation": [0.0, 0.5, 0.0] },
      "animator": { "clip": "wave", "speed": 1.5, "loop": false }
    }
  }
}"#;

fn scene_store() -> SceneStore {
    SceneStore::from_json_str(BASE).unwrap()
}

fn original() -> Scene {
    Scene::from_json_str(BASE).unwrap()
}

fn animated_store() -> SceneStore {
    SceneStore::from_json_str(WITH_ANIMATION).unwrap()
}

fn animated_original() -> Scene {
    Scene::from_json_str(WITH_ANIMATION).unwrap()
}

fn batch(value: Value) -> CommandBatch {
    serde_json::from_value(value).expect("valid command batch literal")
}

fn details_errors(error: &CommandError) -> Vec<SceneError> {
    let details = error
        .details
        .clone()
        .expect("validation error should carry scene error details");
    serde_json::from_value(details).expect("details should deserialize as SceneError list")
}

fn key(at: f32, value: [f32; 3], easing: AnimEasing) -> AnimKey {
    AnimKey { at, value, easing }
}

fn track(target: &str, property: AnimProperty, keys: Vec<AnimKey>) -> AnimationTrack {
    AnimationTrack {
        target: target.to_string(),
        property,
        keys,
    }
}

fn clip(duration_s: f32, looping: bool, tracks: Vec<AnimationTrack>) -> AnimationClip {
    AnimationClip {
        duration_s,
        looping,
        tracks,
    }
}

fn animator(clip: &str, speed: f32, looping: bool) -> Animator {
    Animator {
        clip: clip.to_string(),
        speed,
        looping,
    }
}

fn wave_clip() -> AnimationClip {
    clip(
        2.0,
        true,
        vec![track(
            "hero",
            AnimProperty::RotationEulerDeg,
            vec![
                key(0.0, [0.0, 0.0, 0.0], AnimEasing::Linear),
                key(1.0, [0.0, 90.0, 0.0], AnimEasing::Smooth),
                key(2.0, [0.0, 0.0, 0.0], AnimEasing::Linear),
            ],
        )],
    )
}

fn slide_clip() -> AnimationClip {
    clip(
        1.0,
        false,
        vec![track(
            "hero",
            AnimProperty::Translation,
            vec![
                key(0.0, [0.0, 0.5, 0.0], AnimEasing::Step),
                key(1.0, [2.0, 0.5, 0.0], AnimEasing::Linear),
            ],
        )],
    )
}

fn wave_json() -> Value {
    json!({
        "duration_s": 2.0,
        "loop": true,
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
    })
}

fn slide_json() -> Value {
    json!({
        "duration_s": 1.0,
        "loop": false,
        "tracks": [
            {
                "target": "hero",
                "property": "transform.translation",
                "keys": [
                    {"at": 0.0, "value": [0.0, 0.5, 0.0], "easing": "step"},
                    {"at": 1.0, "value": [2.0, 0.5, 0.0]}
                ]
            }
        ]
    })
}

fn animations_json() -> Value {
    json!({"wave": wave_json(), "slide": slide_json()})
}

fn assert_no_entity_material_changes(diff: &SceneDiff) {
    assert!(diff.added_entities.is_empty(), "added_entities: {:?}", diff.added_entities);
    assert!(diff.removed_entities.is_empty(), "removed_entities: {:?}", diff.removed_entities);
    assert!(diff.changed_entities.is_empty(), "changed_entities: {:?}", diff.changed_entities);
    assert!(diff.added_materials.is_empty(), "added_materials: {:?}", diff.added_materials);
    assert!(diff.removed_materials.is_empty(), "removed_materials: {:?}", diff.removed_materials);
    assert!(diff.changed_materials.is_empty(), "changed_materials: {:?}", diff.changed_materials);
}

/// A single `set` op wrapped in a batch.
fn set_batch(path: &str, value: Value) -> CommandBatch {
    batch(json!({"ops": [{"op": "set", "path": path, "value": value}]}))
}

// ---------------------------------------------------------------------------
// animations = whole clip map
// ---------------------------------------------------------------------------

#[test]
fn animations_whole_map_replaces_adds_and_clears() {
    let mut store = scene_store();
    assert!(store.scene().animations.is_empty());
    assert!(serde_json::to_value(store.scene()).unwrap().get("animations").is_none());
    assert!(!store.scene().has_animation());

    // Whole-map set works on a scene that had no `animations` key and adds a clip.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{"wave": wave_json()}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(outcome.applied_ops, 1);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(!outcome.changed.runtime_changed);
    assert!(!outcome.changed.settings_changed);
    assert_eq!(store.scene().animations.len(), 1);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert!(store.scene().validate().is_empty());

    // Wire format: `loop`, always-serialized `at`, omitted linear easing.
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(value["animations"]["wave"]["duration_s"], 2.0);
    assert_eq!(value["animations"]["wave"]["loop"], true);
    assert_eq!(value["animations"]["wave"]["tracks"][0]["target"], "hero");
    assert_eq!(
        value["animations"]["wave"]["tracks"][0]["property"],
        "transform.rotation_euler_deg"
    );
    assert_eq!(value["animations"]["wave"]["tracks"][0]["keys"][0]["at"], 0.0);
    assert!(value["animations"]["wave"]["tracks"][0]["keys"][0]
        .get("easing")
        .is_none());
    assert_eq!(value["animations"]["wave"]["tracks"][0]["keys"][1]["easing"], "smooth");

    // Replacing the whole map drops clips not present in the new map and adds
    // the new ones.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{"slide": slide_json()}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(store.scene().animations.contains_key("slide"));
    assert!(!store.scene().animations.contains_key("wave"));
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert!(store.scene().validate().is_empty());

    // Adding a clip to a non-empty map is done by sending the complete map.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value": animations_json()}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert!(outcome.changed.animations_changed);
    assert_eq!(store.scene().animations.len(), 2);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert!(store.scene().validate().is_empty());

    // Writing the identical map is a no-op content commit: revision advances,
    // animations_changed stays false.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value": animations_json()}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert!(!outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert!(serde_json::to_value(&outcome.changed)
        .unwrap()
        .get("animations_changed")
        .is_none());

    // `{}` clears the map; the key disappears from the wire format and the
    // scene still validates (no entity animator references a clip in BASE).
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"animations","value":{}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 8);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(store.scene().animations.is_empty());
    assert!(serde_json::to_value(store.scene()).unwrap().get("animations").is_none());
    assert!(store.scene().validate().is_empty());
    assert!(!store.scene().has_animation());

    // Clearing an already-empty map is an idempotent no-op content commit.
    let outcome = store
        .apply(&batch(json!({"ops": [{"op":"set","path":"animations","value":{}}]})))
        .unwrap();
    assert_eq!(outcome.revision, 9);
    assert!(!outcome.changed.animations_changed);
    assert!(!store.scene().has_animation());

    // After clearing, a whole-map set rebuilds the clips.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{"wave": wave_json()}}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert_eq!(store.scene().animations.len(), 1);

    // The final scene round-trips through canonical JSON unchanged.
    let text = store.scene().to_json_string_pretty();
    let reparsed = Scene::from_json_str(&text).unwrap();
    assert_eq!(reparsed, *store.scene());
    assert_eq!(
        serde_json::to_value(&reparsed).unwrap(),
        serde_json::to_value(store.scene()).unwrap()
    );
}

#[test]
fn animations_whole_map_replaces_existing_clips_and_reports_diff() {
    let mut store = animated_store();
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert_eq!(store.scene().animations["slide"], slide_clip());

    // Replace the map with a single new clip; the old ones (including the
    // clip bound by hero's animator) are removed. The dangling animator is
    // cleared in the same batch so the final state validates.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{
                "float": {
                    "duration_s": 3.0,
                    "tracks": [
                        {"target":"camera","property":"transform.translation",
                         "keys":[
                            {"at":0.0,"value":[0.0,1.0,5.0]},
                            {"at":3.0,"value":[0.0,2.0,5.0]}
                         ]}
                    ]
                }
            }},
            {"op":"set","path":"entities.hero.animator","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().animations.len(), 1);
    let float = clip(
        3.0,
        true,
        vec![track(
            "camera",
            AnimProperty::Translation,
            vec![
                key(0.0, [0.0, 1.0, 5.0], AnimEasing::Linear),
                key(3.0, [0.0, 2.0, 5.0], AnimEasing::Linear),
            ],
        )],
    );
    assert_eq!(store.scene().animations["float"], float);
    assert_eq!(store.scene().entities["hero"].animator, None);
    assert!(store.scene().validate().is_empty());
    assert_eq!(
        Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap(),
        *store.scene()
    );
}

// ---------------------------------------------------------------------------
// existing clip: whole object + all child paths
// ---------------------------------------------------------------------------

#[test]
fn existing_clip_whole_object_and_all_subpaths_are_editable() {
    let mut store = animated_store();
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert_eq!(store.scene().animations["slide"], slide_clip());

    // Whole clip object: omitted `loop`/`tracks` take the serde defaults
    // (loop=true, tracks=[]) and the clip is replaced completely.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide","value":{"duration_s": 3.0}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert_eq!(store.scene().animations["slide"], clip(3.0, true, vec![]));
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert!(store.scene().validate().is_empty());

    // Whole clip object with explicit tracks but no `loop`: loop defaults true.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide","value":{
                "duration_s": 1.0,
                "loop": false,
                "tracks": slide_json()["tracks"].clone()
            }}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    assert_eq!(store.scene().animations["slide"], slide_clip());

    // duration_s and loop through sub-paths.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":2.5},
            {"op":"set","path":"animations.wave.loop","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert_eq!(outcome.applied_ops, 2);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    let mut expected_wave = wave_clip();
    expected_wave.duration_s = 2.5;
    expected_wave.looping = false;
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert_eq!(store.scene().animations["slide"], slide_clip());

    // `tracks` whole-array replacement.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks","value":[
                {"target":"hero","property":"transform.translation","keys":[
                    {"at":0.0,"value":[0.0,0.5,0.0]},
                    {"at":2.5,"value":[1.0,0.5,0.0]}
                ]}
            ]}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks = vec![track(
        "hero",
        AnimProperty::Translation,
        vec![
            key(0.0, [0.0, 0.5, 0.0], AnimEasing::Linear),
            key(2.5, [1.0, 0.5, 0.0], AnimEasing::Linear),
        ],
    )];
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(store.scene().validate().is_empty());

    // `tracks.N` whole-object replacement.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.0","value":{
                "target":"camera","property":"transform.translation","keys":[
                    {"at":0.0,"value":[0.0,1.0,5.0]},
                    {"at":2.5,"value":[1.0,1.0,5.0]}
                ]
            }}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks = vec![track(
        "camera",
        AnimProperty::Translation,
        vec![
            key(0.0, [0.0, 1.0, 5.0], AnimEasing::Linear),
            key(2.5, [1.0, 1.0, 5.0], AnimEasing::Linear),
        ],
    )];
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(store.scene().validate().is_empty());

    // Array child paths only address existing elements (`tracks.1` on a
    // 1-track clip is C_PATH_NOT_FOUND); adding a second track replaces the
    // whole `tracks` array with two tracks.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks","value":[
                {"target":"camera","property":"transform.translation","keys":[
                    {"at":0.0,"value":[0.0,1.0,5.0]},
                    {"at":2.5,"value":[1.0,1.0,5.0]}
                ]},
                {"target":"camera","property":"transform.scale","keys":[
                    {"at":0.0,"value":[1.0,1.0,1.0]},
                    {"at":2.5,"value":[2.0,2.0,2.0]}
                ]}
            ]}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks.push(track(
        "camera",
        AnimProperty::Scale,
        vec![
            key(0.0, [1.0, 1.0, 1.0], AnimEasing::Linear),
            key(2.5, [2.0, 2.0, 2.0], AnimEasing::Linear),
        ],
    ));
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(store.scene().validate().is_empty());

    // `tracks.N.target` and `tracks.N.property`.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.0.target","value":"sun"},
            {"op":"set","path":"animations.wave.tracks.0.property","value":"transform.rotation_euler_deg"}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[0].target = "sun".to_string();
    expected_wave.tracks[0].property = AnimProperty::RotationEulerDeg;
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(store.scene().validate().is_empty());

    // `tracks.N.keys` whole-array replacement.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.1.keys","value":[
                {"at":0.0,"value":[1.0,2.0,3.0]},
                {"at":2.5,"value":[4.0,5.0,6.0],"easing":"smooth"}
            ]}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[1].keys = vec![
        key(0.0, [1.0, 2.0, 3.0], AnimEasing::Linear),
        key(2.5, [4.0, 5.0, 6.0], AnimEasing::Smooth),
    ];
    assert_eq!(store.scene().animations["wave"], expected_wave);

    // `tracks.N.keys.M` whole-object replacement (explicit easing).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.1.keys.0","value":{
                "at":0.0,"value":[1.0,2.0,3.0],"easing":"step"
            }}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[1].keys[0] = key(0.0, [1.0, 2.0, 3.0], AnimEasing::Step);
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["animations"]["wave"]["tracks"][1]["keys"][0]
            ["easing"],
        "step"
    );

    // `keys.M.at`, `keys.M.value`, `keys.M.value.K`, `keys.M.easing`, plus the
    // same fields on another track in one batch.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.1.keys.1.at","value":2.0},
            {"op":"set","path":"animations.wave.tracks.1.keys.1.value","value":[4.0,5.0,7.0]},
            {"op":"set","path":"animations.wave.tracks.1.keys.1.value.2","value":8.0},
            {"op":"set","path":"animations.wave.tracks.1.keys.1.easing","value":"linear"},
            {"op":"set","path":"animations.wave.tracks.1.keys.0.easing","value":"smooth"},
            {"op":"set","path":"animations.wave.tracks.0.keys.1.at","value":2.0},
            {"op":"set","path":"animations.wave.tracks.0.keys.1.value.1","value":180.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.applied_ops, 7);
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[0].keys[1].at = 2.0;
    expected_wave.tracks[0].keys[1].value[1] = 180.0;
    expected_wave.tracks[1].keys[0].easing = AnimEasing::Smooth;
    expected_wave.tracks[1].keys[1].at = 2.0;
    expected_wave.tracks[1].keys[1].value = [4.0, 5.0, 8.0];
    expected_wave.tracks[1].keys[1].easing = AnimEasing::Linear;
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(store.scene().validate().is_empty());

    // Wire format: `easing` is omitted again once it is linear; smooth/step
    // are preserved; `at` is always serialized (even at 0.0).
    let value = serde_json::to_value(store.scene()).unwrap();
    let wave = &value["animations"]["wave"];
    assert_eq!(wave["duration_s"], 2.5);
    assert_eq!(wave["loop"], false);
    assert_eq!(wave["tracks"][0]["keys"][0]["at"], 0.0);
    assert!(wave["tracks"][0]["keys"][1].get("easing").is_none());
    assert_eq!(wave["tracks"][0]["keys"][1]["value"], json!([1.0, 180.0, 5.0]));
    assert_eq!(wave["tracks"][1]["keys"][0]["easing"], "smooth");
    assert!(wave["tracks"][1]["keys"][1].get("easing").is_none());
    assert_eq!(wave["tracks"][1]["keys"][1]["value"], json!([4.0, 5.0, 8.0]));
    assert_eq!(wave["tracks"][1]["keys"][1]["at"], 2.0);

    // Easing sub-path on the last key: step, then back to linear (omitted on
    // the wire, so the next `easing` write must create the optional field).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.1.keys.1.easing","value":"step"}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[1].keys[1].easing = AnimEasing::Step;
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["animations"]["wave"]["tracks"][1]["keys"][1]
            ["easing"],
        "step"
    );

    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.1.keys.1.easing","value":"linear"}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[1].keys[1].easing = AnimEasing::Linear;
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(serde_json::to_value(store.scene()).unwrap()["animations"]["wave"]["tracks"][1]
        ["keys"][1]
        .get("easing")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // A whole key object without `easing` takes the linear default, which is
    // omitted again from the wire format.
    let outcome = store
        .apply(&set_batch(
            "animations.wave.tracks.1.keys.1",
            json!({"at": 2.5, "value": [4.0, 5.0, 8.0]}),
        ))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    expected_wave.tracks[1].keys[1] = key(2.5, [4.0, 5.0, 8.0], AnimEasing::Linear);
    assert_eq!(store.scene().animations["wave"], expected_wave);
    assert!(serde_json::to_value(store.scene()).unwrap()["animations"]["wave"]["tracks"][1]
        ["keys"][1]
        .get("easing")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // The edited scene round-trips; the untouched clip and animator stay as-is.
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 1.5, false))
    );
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(reparsed, *store.scene());
}

// ---------------------------------------------------------------------------
// animations.<new> is still C_PATH_NOT_FOUND
// ---------------------------------------------------------------------------

#[test]
fn new_clip_paths_are_path_not_found() {
    let original = original();
    let cases: &[(&str, Value)] = &[
        ("animations.wave", wave_json()),
        ("animations.wave.duration_s", json!(2.0)),
        ("animations.wave.loop", json!(false)),
        ("animations.wave.tracks", json!([])),
        ("animations.wave.tracks.0.target", json!("hero")),
        ("animations.wave.tracks.0.keys.0.at", json!(0.0)),
    ];
    for (path, value) in cases {
        let mut store = scene_store();
        let err = store.apply(&set_batch(path, value.clone())).unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert!(
            err.message.contains("does not exist in the scene"),
            "path {path}: {}",
            err.message
        );
        let hint = err.hint.as_deref().expect("missing clip should carry a hint");
        assert!(
            hint.contains("animation clip 'wave' does not exist"),
            "path {path}: hint {hint:?}"
        );
        assert!(
            hint.contains("replacing the whole `animations` object"),
            "path {path}: hint {hint:?}"
        );
        assert!(
            hint.contains("set path `animations` to the complete clip map"),
            "path {path}: hint {hint:?}"
        );
        // Atomic rollback: the materialized empty map must not be committed.
        assert_eq!(store.scene(), &original, "path {path}");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
        assert!(
            serde_json::to_value(store.scene()).unwrap().get("animations").is_none(),
            "path {path}"
        );
    }

    // An explicitly empty map behaves the same way: a new clip is never
    // created by a child `set` path.
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [{"op":"set","path":"animations","value":{}}]})))
        .unwrap();
    let after_clear = store.scene().clone();
    let err = store
        .apply(&set_batch("animations.wave", wave_json()))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert_eq!(err.path.as_deref(), Some("animations.wave"));
    assert!(err.hint.as_deref().unwrap().contains("animation clip 'wave' does not exist"));
    assert_eq!(store.scene(), &after_clear);
    assert_eq!(store.revision(), 4);
    assert!(serde_json::to_value(store.scene()).unwrap().get("animations").is_none());

    // Existing clip map: a genuinely new clip id (not a missing field) fails
    // the same way, at every depth, without touching the existing clips.
    let with_original = animated_original();
    for (path, value) in [
        ("animations.extra", wave_json()),
        ("animations.extra.duration_s", json!(2.0)),
        ("animations.extra.tracks.0.keys.0.value.0", json!(1.0)),
    ] {
        let mut store = animated_store();
        let err = store.apply(&set_batch(path, value)).unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        let hint = err.hint.as_deref().expect("missing clip should carry a hint");
        assert!(
            hint.contains("animation clip 'extra' does not exist"),
            "path {path}: hint {hint:?}"
        );
        assert_eq!(store.scene(), &with_original, "path {path}");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
    }
}

// ---------------------------------------------------------------------------
// entities.<id>.animator
// ---------------------------------------------------------------------------

#[test]
fn animator_whole_object_null_and_subpaths_are_supported() {
    let mut store = scene_store();
    assert!(store.scene().entities["hero"].animator.is_none());
    assert!(!store.scene().has_animation());
    assert!(!store.scene().supports_runtime_preview());

    // Add the clip map and a whole animator object in one batch; omitted
    // speed/loop take the Animator defaults (1.0, true).
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value": animations_json()},
            {"op":"set","path":"entities.hero.animator","value":{"clip":"wave"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 1.0, true))
    );
    assert!(store.scene().has_animation());
    assert!(store.scene().supports_runtime_preview());
    assert!(store.scene().validate().is_empty());
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        value["entities"]["hero"]["animator"],
        json!({"clip": "wave", "speed": 1.0, "loop": true})
    );

    // Whole animator object with every field.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator","value":{"clip":"slide","speed":2.5,"loop":false}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 2.5, false))
    );
    assert!(store.scene().validate().is_empty());

    // Sub-paths edit an existing animator without disturbing its other fields.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.speed","value":0.5},
            {"op":"set","path":"entities.hero.animator.loop","value":true}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 0.5, true))
    );
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.clip","value":"wave"}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 0.5, true))
    );
    assert!(store.scene().validate().is_empty());

    // A whole animator object replaces every field: omitted speed/loop reset
    // to their defaults (1.0 / true) instead of keeping the old values.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator","value":{"clip":"slide"}}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 1.0, true))
    );
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]["animator"],
        json!({"clip": "slide", "speed": 1.0, "loop": true})
    );
    assert!(store.scene().validate().is_empty());

    // null clears the animator but keeps the clip map; the key disappears.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(store.scene().entities["hero"].animator, None);
    assert_eq!(store.scene().animations.len(), 2);
    assert!(!store.scene().has_animation());
    assert!(serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]
        .get("animator")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // null on an absent animator is an idempotent no-op content commit.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator","value":null}
        ]})))
        .unwrap();
    assert!(!outcome.changed.animations_changed);
    assert!(outcome.changed.changed_entities.is_empty());
    assert_eq!(store.scene().entities["hero"].animator, None);

    // Sub-path `clip` on the missing animator materializes Animator::default()
    // first and then writes clip: default speed/loop stay 1.0/true.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.clip","value":"slide"}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 1.0, true))
    );
    assert!(store.scene().validate().is_empty());
    assert_eq!(
        serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]["animator"],
        json!({"clip": "slide", "speed": 1.0, "loop": true})
    );

    // Round-trip with the animator in the wire format.
    let reparsed = Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap();
    assert_eq!(reparsed, *store.scene());
}

#[test]
fn animator_subpaths_on_missing_block_materialize_default_then_fail_e012() {
    let mut store = scene_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value": animations_json()}
        ]})))
        .unwrap();
    let before = store.scene().clone();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
    assert!(store.scene().entities["hero"].animator.is_none());

    // `animator.speed` alone materializes Animator::default() whose clip is ""
    // and therefore fails final validation (E012 at animator.clip). Nothing is
    // committed and no animator appears on the wire.
    let err = store
        .apply(&set_batch("entities.hero.animator.speed", json!(2.0)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::ANIMATION);
    assert_eq!(details[0].path.as_deref(), Some("entities.hero.animator.clip"));
    assert!(
        details[0].message.contains("unknown animation clip ''"),
        "{}",
        details[0].message
    );
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);
    assert!(!store.can_undo() || store.undo_depth() == 1);
    assert!(serde_json::to_value(store.scene()).unwrap()["entities"]["hero"]
        .get("animator")
        .is_none());

    // Same for `animator.loop` alone.
    let err = store
        .apply(&set_batch("entities.hero.animator.loop", json!(false)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::ANIMATION);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);

    // A batch that writes clip first (then speed/loop) materializes the
    // default animator once and ends in a valid state.
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.clip","value":"wave"},
            {"op":"set","path":"entities.hero.animator.speed","value":2.0},
            {"op":"set","path":"entities.hero.animator.loop","value":false}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert_eq!(outcome.applied_ops, 3);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 2.0, false))
    );
    assert!(store.scene().validate().is_empty());
}

// ---------------------------------------------------------------------------
// invalid animation values: rollback + E012 + op attribution
// ---------------------------------------------------------------------------

#[test]
fn invalid_animation_values_roll_back_with_e012_attribution() {
    let original = animated_original();

    // (command path, value, expected first SceneError path, message fragment)
    let cases: &[(&str, Value, &str, &str)] = &[
        // Invalid clip id through a whole-map write (keep `wave` so hero's
        // animator stays valid and the clip-id error is the first error).
        (
            "animations",
            json!({"wave": wave_json(), "bad id": wave_json()}),
            "animations.bad id",
            "invalid animation id",
        ),
        // Whole clip object replacement: bad duration / bad track are validated
        // the same way and attributed to the replacement op.
        (
            "animations.wave",
            json!({"duration_s": 0.0}),
            "animations.wave.duration_s",
            "0.1..=600",
        ),
        (
            "animations.wave",
            json!({"duration_s": 2.0, "tracks": [
                {"target":"ghost","property":"transform.translation",
                 "keys":[{"at":0.0,"value":[0.0,0.0,0.0]}]}
            ]}),
            "animations.wave.tracks[0].target",
            "unknown entity 'ghost'",
        ),
        // Duration: below/above bounds and non-finite (1e39 overflows f32).
        (
            "animations.wave.duration_s",
            json!(0.0),
            "animations.wave.duration_s",
            "0.1..=600",
        ),
        (
            "animations.wave.duration_s",
            json!(0.05),
            "animations.wave.duration_s",
            "0.1..=600",
        ),
        (
            "animations.wave.duration_s",
            json!(600.1),
            "animations.wave.duration_s",
            "0.1..=600",
        ),
        (
            "animations.wave.duration_s",
            json!(1.0e39_f64),
            "animations.wave.duration_s",
            "finite",
        ),
        // Unknown track target.
        (
            "animations.wave.tracks.0.target",
            json!("ghost"),
            "animations.wave.tracks[0].target",
            "unknown entity 'ghost'",
        ),
        // Empty keys.
        (
            "animations.wave.tracks.0.keys",
            json!([]),
            "animations.wave.tracks[0].keys",
            "at least one key",
        ),
        // Key range: negative, beyond duration_s, non-finite.
        (
            "animations.wave.tracks.0.keys.0.at",
            json!(-0.1),
            "animations.wave.tracks[0].keys[0].at",
            "0..=duration_s",
        ),
        (
            "animations.wave.tracks.0.keys.0.at",
            json!(2.5),
            "animations.wave.tracks[0].keys[0].at",
            "0..=duration_s",
        ),
        (
            "animations.wave.tracks.0.keys.0.at",
            json!(1.0e39_f64),
            "animations.wave.tracks[0].keys[0].at",
            "finite",
        ),
        // Key ordering: equal and decreasing `at` (reported on the later key).
        (
            "animations.wave.tracks.0.keys.1.at",
            json!(0.0),
            "animations.wave.tracks[0].keys[1].at",
            "strictly increasing",
        ),
        (
            "animations.wave.tracks.0.keys.2.at",
            json!(0.5),
            "animations.wave.tracks[0].keys[2].at",
            "strictly increasing",
        ),
        // Non-finite key values (1e39 overflows f32 both ways).
        (
            "animations.wave.tracks.0.keys.0.value.0",
            json!(1.0e39_f64),
            "animations.wave.tracks[0].keys[0].value[0]",
            "finite",
        ),
        (
            "animations.wave.tracks.0.keys.1.value.2",
            json!(-1.0e39_f64),
            "animations.wave.tracks[0].keys[1].value[2]",
            "finite",
        ),
        // Animator references an unknown clip.
        (
            "entities.hero.animator.clip",
            json!("missing"),
            "entities.hero.animator.clip",
            "unknown animation clip 'missing'",
        ),
        // Whole animator object replacement with an unknown clip / bad speed.
        (
            "entities.hero.animator",
            json!({"clip": "missing"}),
            "entities.hero.animator.clip",
            "unknown animation clip 'missing'",
        ),
        (
            "entities.hero.animator",
            json!({"clip": "wave", "speed": 0.0}),
            "entities.hero.animator.speed",
            "0.01..=20",
        ),
        // Whole-map replacement that drops a clip referenced by an animator.
        (
            "animations",
            json!({"slide": slide_json()}),
            "entities.hero.animator.clip",
            "unknown animation clip 'wave'",
        ),
        // Animator speed: out of range and non-finite.
        (
            "entities.hero.animator.speed",
            json!(0.0),
            "entities.hero.animator.speed",
            "0.01..=20",
        ),
        (
            "entities.hero.animator.speed",
            json!(0.009),
            "entities.hero.animator.speed",
            "0.01..=20",
        ),
        (
            "entities.hero.animator.speed",
            json!(20.1),
            "entities.hero.animator.speed",
            "0.01..=20",
        ),
        (
            "entities.hero.animator.speed",
            json!(-1.0),
            "entities.hero.animator.speed",
            "0.01..=20",
        ),
        (
            "entities.hero.animator.speed",
            json!(1.0e39_f64),
            "entities.hero.animator.speed",
            "finite",
        ),
    ];

    for (path, value, expected_path, message_part) in cases {
        let mut store = animated_store();
        let err = store
            .apply(&set_batch(path, value.clone()))
            .unwrap_err();
        assert_eq!(err.code, code::VALIDATION, "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*expected_path), "path {path} value {value}");
        let details = details_errors(&err);
        assert!(!details.is_empty(), "path {path}");
        assert_eq!(details[0].code, error_code::ANIMATION, "path {path}");
        assert_eq!(
            details[0].path.as_deref(),
            Some(*expected_path),
            "path {path}: {details:?}"
        );
        assert!(
            details.iter().all(|detail| detail.code == error_code::ANIMATION),
            "path {path}: {details:?}"
        );
        assert!(
            details[0].message.contains(message_part),
            "path {path}: {}",
            details[0].message
        );
        // Atomic rollback: nothing was committed, including the valid parts.
        assert_eq!(store.scene(), &original, "path {path} value {value}");
        assert_eq!(store.revision(), 3, "path {path} value {value}");
        assert_eq!(store.generation(), 0, "path {path} value {value}");
        assert!(!store.can_undo(), "path {path} value {value}");
    }

    // Duplicate (target, property) track in one clip: reported on the later
    // track. First add a distinct second track, then rewrite `tracks.1` into a
    // duplicate of `tracks.0`; the failed batch rolls back to the setup state.
    let mut store = animated_store();
    store
        .apply(&set_batch(
            "animations.wave.tracks",
            json!([
                {"target":"hero","property":"transform.rotation_euler_deg",
                 "keys":[{"at":0.0,"value":[0.0,0.0,0.0]}]},
                {"target":"hero","property":"transform.scale",
                 "keys":[{"at":0.0,"value":[1.0,1.0,1.0]}]}
            ]),
        ))
        .unwrap();
    let before = store.scene().clone();
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    let err = store
        .apply(&set_batch(
            "animations.wave.tracks.1",
            json!({
                "target":"hero",
                "property":"transform.rotation_euler_deg",
                "keys":[{"at":0.0,"value":[0.0,0.0,0.0]}]
            }),
        ))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("animations.wave.tracks[1]"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::ANIMATION);
    assert_eq!(details[0].path.as_deref(), Some("animations.wave.tracks[1]"));
    assert!(details[0].message.contains("duplicate track"), "{}", details[0].message);
    assert_eq!(store.scene(), &before);
    assert_eq!(store.revision(), 4);
    assert_eq!(store.generation(), 1);
    assert_eq!(store.undo_depth(), 1);

    // A whole-array `tracks` write with a duplicate is rejected as well.
    let mut store = animated_store();
    let duplicate = json!([
        {"target":"hero","property":"transform.rotation_euler_deg",
         "keys":[{"at":0.0,"value":[0.0,0.0,0.0]}]},
        {"target":"hero","property":"transform.rotation_euler_deg",
         "keys":[{"at":0.0,"value":[0.0,0.0,0.0]}]}
    ]);
    let err = store
        .apply(&set_batch("animations.wave.tracks", duplicate))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("animations.wave.tracks[1]"));
    assert_eq!(details_errors(&err)[0].code, error_code::ANIMATION);
    assert_eq!(store.scene(), &original);
}

#[test]
fn animation_boundary_values_are_accepted() {
    // Duration upper bound (600) and a key exactly at duration_s.
    let mut store = animated_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":600.0}
        ]})))
        .unwrap();
    assert_eq!(store.scene().animations["wave"].duration_s, 600.0);
    assert!(store.scene().validate().is_empty());

    // Raising duration_s above the current last key, then moving the last key
    // onto the exact duration in the same batch (intermediate states are not
    // validated; only the final state is).
    let mut store = animated_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":2.5},
            {"op":"set","path":"animations.wave.tracks.0.keys.2.at","value":2.5}
        ]})))
        .unwrap();
    assert_eq!(store.scene().animations["wave"].tracks[0].keys[2].at, 2.5);
    assert!(store.scene().validate().is_empty());

    // Duration lower bound 0.1 with keys at 0.0 and 0.1 in a whole clip.
    let mut store = animated_store();
    store
        .apply(&set_batch(
            "animations.wave",
            json!({
                "duration_s": 0.1,
                "loop": false,
                "tracks": [{
                    "target":"hero","property":"transform.translation",
                    "keys":[
                        {"at":0.0,"value":[0.5,0.5,0.5]},
                        {"at":0.1,"value":[0.75,0.5,0.5]}
                    ]
                }]
            }),
        ))
        .unwrap();
    assert_eq!(store.scene().animations["wave"].duration_s, 0.1);
    assert_eq!(store.scene().animations["wave"].tracks[0].keys[1].at, 0.1);
    assert!(store.scene().validate().is_empty());

    // Missing optional key fields take their defaults: `at` = 0.0 (still
    // serialized), `easing` = linear (omitted on the wire).
    let mut store = animated_store();
    store
        .apply(&set_batch(
            "animations.wave",
            json!({
                "duration_s": 1.0,
                "tracks": [{
                    "target": "hero",
                    "property": "transform.scale",
                    "keys": [{"value": [1.0, 1.0, 1.0]}]
                }]
            }),
        ))
        .unwrap();
    let wave = &store.scene().animations["wave"];
    assert_eq!(wave.tracks[0].keys[0].at, 0.0);
    assert_eq!(wave.tracks[0].keys[0].easing, AnimEasing::Linear);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 1.5, false))
    );
    let wire = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(wire["animations"]["wave"]["loop"], true);
    assert_eq!(wire["animations"]["wave"]["tracks"][0]["keys"][0]["at"], 0.0);
    assert!(wire["animations"]["wave"]["tracks"][0]["keys"][0]
        .get("easing")
        .is_none());
    assert!(store.scene().validate().is_empty());

    // Animator speed bounds 0.01 and 20.0 are inclusive.
    let mut store = animated_store();
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.speed","value":0.01}
        ]})))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].animator.as_ref().unwrap().speed, 0.01);
    store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.speed","value":20.0}
        ]})))
        .unwrap();
    assert_eq!(store.scene().entities["hero"].animator.as_ref().unwrap().speed, 20.0);
    assert!(store.scene().validate().is_empty());
}

#[test]
fn animation_validation_attribution_across_ops() {
    let original = animated_original();

    // (a) Invalid clip duration first, then an unrelated valid edit: the
    // animation error is attributed to op 0.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":0.0},
            {"op":"set","path":"animations.slide.loop","value":true}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("animations.wave.duration_s"));
    assert_eq!(details_errors(&err)[0].code, error_code::ANIMATION);
    assert_eq!(store.scene(), &original);

    // (b) Valid edit first, then an invalid key target: attributed to op 1.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide.loop","value":true},
            {"op":"set","path":"animations.wave.tracks.0.target","value":"ghost"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("animations.wave.tracks[0].target"));
    assert!(details_errors(&err).iter().all(|d| d.code == error_code::ANIMATION));
    assert_eq!(store.scene(), &original);

    // (c) Two invalid ops in different clips: clips are validated in BTreeMap
    // order (`slide` before `wave`), so the surfaced error is `slide`'s
    // duration error, attributed to op 0; details keeps both clips' errors.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide.duration_s","value":0.0},
            {"op":"set","path":"animations.wave.duration_s","value":0.0}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(0));
    assert_eq!(err.path.as_deref(), Some("animations.slide.duration_s"));
    let details = details_errors(&err);
    let paths: Vec<&str> = details.iter().filter_map(|d| d.path.as_deref()).collect();
    assert!(paths.contains(&"animations.slide.duration_s"), "{paths:?}");
    assert!(paths.contains(&"animations.wave.duration_s"), "{paths:?}");
    assert!(details.len() >= 2, "{details:?}");
    assert!(details.iter().all(|d| d.code == error_code::ANIMATION));
    assert_eq!(store.scene(), &original);

    // (d) Invalid value rewritten by another invalid value: attributed to the
    // most recent op (the duration message changes with the value).
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":0.0},
            {"op":"set","path":"animations.wave.duration_s","value":0.05}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("animations.wave.duration_s"));
    assert!(details_errors(&err)[0].message.contains("got 0.05"));
    assert_eq!(store.scene(), &original);

    // Rewritten animator clip: attributed to the later op.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.clip","value":"missing_a"},
            {"op":"set","path":"entities.hero.animator.clip","value":"missing_b"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    assert!(details_errors(&err)[0].message.contains("missing_b"));
    assert_eq!(store.scene(), &original);

    // Rewritten key ordering error: attributed to the later op.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.tracks.0.keys.2.at","value":1.0},
            {"op":"set","path":"animations.wave.tracks.0.keys.2.at","value":0.5}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("animations.wave.tracks[0].keys[2].at"));
    assert!(details_errors(&err)[0].message.contains("strictly increasing"));
    assert_eq!(store.scene(), &original);

    // (e) An invalid intermediate state fixed by a later op is allowed: only
    // the final state is validated.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":0.0},
            {"op":"set","path":"animations.wave.duration_s","value":2.0}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.applied_ops, 2);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert!(store.scene().validate().is_empty());

    // Clearing the whole map (which temporarily dangles hero's animator) and
    // restoring it in the same batch is valid: intermediate states are not
    // validated.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{}},
            {"op":"set","path":"animations","value": animations_json()}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(store.scene().animations["wave"], wave_clip());
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert!(store.scene().validate().is_empty());

    // (f) Valid edit then invalid edit: attributed to op 1.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide.loop","value":true},
            {"op":"set","path":"animations.wave.tracks.0.keys.0.value.0","value":1.0e39_f64}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(
        err.path.as_deref(),
        Some("animations.wave.tracks[0].keys[0].value[0]")
    );
    assert_eq!(store.scene(), &original);

    // Removing the clip referenced by an animator: attributed to the op that
    // cleared the map (clearing the animator in the same batch makes it valid).
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.slide.loop","value":true},
            {"op":"set","path":"animations","value":{}}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::ANIMATION);
    assert!(details[0].message.contains("unknown animation clip 'wave'"));
    assert_eq!(store.scene(), &original);

    // Clearing the map and clearing the animator in one batch is valid.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{}},
            {"op":"set","path":"entities.hero.animator","value":null}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(store.scene().animations.is_empty());
    assert_eq!(store.scene().entities["hero"].animator, None);
    assert!(store.scene().validate().is_empty());

    // Setting animator sub-paths in a batch where the clip name is only set
    // later: invalid intermediate state is fine, final state is valid.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.speed","value":3.0},
            {"op":"set","path":"entities.hero.animator.clip","value":"slide"}
        ]})))
        .unwrap();
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 3.0, false))
    );
    assert!(store.scene().validate().is_empty());

    // Animator op before the clip map exists in the same batch: only the final
    // state is validated, so the forward reference is allowed.
    let mut store = scene_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator","value":{"clip":"wave"}},
            {"op":"set","path":"animations","value":{"wave": wave_json()}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("wave", 1.0, true))
    );
    assert!(store.scene().validate().is_empty());

    // Replacing the clip map under a new id and repointing the animator in the
    // same batch is valid (the intermediate dangling reference is ignored).
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{"slide": slide_json()}},
            {"op":"set","path":"entities.hero.animator.clip","value":"slide"}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().animations.len(), 1);
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 1.5, false))
    );
    assert!(store.scene().validate().is_empty());

    // Repointing the animator first and dropping the old clip afterwards also
    // validates only the final state.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"entities.hero.animator.clip","value":"slide"},
            {"op":"set","path":"animations","value":{"slide": slide_json()}}
        ]})))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert_eq!(store.scene().animations.len(), 1);
    assert_eq!(store.scene().animations["slide"], slide_clip());
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 1.5, false))
    );
    assert!(store.scene().validate().is_empty());
}

#[test]
fn preexisting_animation_errors_are_not_attributed_to_a_batch() {
    // Build an invalid scene through the unchecked constructor: hero's
    // animator references a clip that does not exist.
    let mut scene = animated_original();
    scene.entities.get_mut("hero").unwrap().animator.as_mut().unwrap().clip = "missing".to_string();
    assert!(scene.validate().iter().all(|e| e.code == error_code::ANIMATION));
    let invalid = scene.clone();
    let mut store = SceneStore::new(scene);

    // A valid op that does not touch the failing reference leaves the
    // pre-existing error present: op_index is None (attribution never guesses).
    let err = store
        .apply(&set_batch("animations.slide.loop", json!(true)))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    let details = details_errors(&err);
    assert_eq!(details.len(), 1, "{details:?}");
    assert_eq!(details[0].code, error_code::ANIMATION);
    assert_eq!(store.scene(), &invalid);
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());

    // Even rewriting the clip map while the referenced clip is still missing
    // does not attribute the pre-existing error (the failure existed before).
    let err = store
        .apply(&set_batch("animations", animations_json()))
        .unwrap_err();
    assert_eq!(err.code, code::VALIDATION);
    assert_eq!(err.op_index, None);
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.clip"));
    assert_eq!(store.scene(), &invalid);

    // Fixing the reference commits: a whole-map write that creates the missing
    // clip resolves the pre-existing error.
    let outcome = store
        .apply(&set_batch(
            "animations",
            json!({
                "missing": {
                    "duration_s": 2.0,
                    "tracks": [{
                        "target": "hero",
                        "property": "transform.translation",
                        "keys": [{"at": 0.0, "value": [0.5, 0.5, 0.5]}]
                    }]
                }
            }),
        ))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert!(outcome.changed.animations_changed);
    assert!(store.scene().validate().is_empty());
    assert_eq!(
        store.scene().entities["hero"].animator.as_ref().unwrap().clip,
        "missing"
    );
}

// ---------------------------------------------------------------------------
// Type errors / unknown fields / unknown paths
// ---------------------------------------------------------------------------

#[test]
fn animation_type_errors_are_deserialize_errors() {
    // Root `animations` type/shape errors on a scene without clips: arrays are
    // never accepted in struct positions, and all wrong types fail to parse.
    let root_bad: &[(&str, Value)] = &[
        ("animations", json!("x")),
        ("animations", json!(5)),
        ("animations", json!([])),
        ("animations", json!(null)),
        ("animations", json!({"wave": "x"})),
        ("animations", json!({"wave": []})),
        ("animations", json!({"wave": null})),
        ("animations", json!({"wave": {"duration_s": 2.0, "tracks": "x"}})),
        ("animations", json!({"wave": {"duration_s": 2.0, "tracks": [null]}})),
        ("animations", json!({"wave": {"duration_s": 2.0, "tracks": [[]]}})),
        ("animations", json!({"wave": {"duration_s": "2.0"}})),
        ("animations", json!({"wave": {"duration_s": 2.0, "loop": "yes"}})),
        ("animations", json!({"wave": {"duration_s": 2.0, "looping": true}})),
        ("animations", json!({"wave": {"duration_s": 2.0, "typo": 1}})),
        ("animations", json!({"wave": {}})),
    ];
    for (path, value) in root_bad {
        let mut store = scene_store();
        let err = store.apply(&set_batch(path, value.clone())).unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "path {path}: {}",
            err.message
        );
        assert!(
            err.hint.as_deref().unwrap().contains("JSON type/shape"),
            "path {path}: hint {:?}",
            err.hint
        );
        assert_eq!(store.scene(), &original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
    }

    // Child path / whole-object shape errors against the populated fixture.
    let bad: &[(&str, Value)] = &[
        // Whole clip / clip fields.
        ("animations.wave", json!("x")),
        ("animations.wave", json!([1, 2])),
        ("animations.wave", json!(5)),
        ("animations.wave", json!(null)),
        ("animations.wave", json!({"duration_s": 2.0, "typo": 1})),
        ("animations.wave", json!({"duration_s": 2.0, "looping": true})),
        ("animations.wave", json!({})),
        ("animations.wave.duration_s", json!("2.0")),
        ("animations.wave.duration_s", json!(true)),
        ("animations.wave.duration_s", json!(null)),
        ("animations.wave.duration_s", json!([])),
        ("animations.wave.loop", json!("yes")),
        ("animations.wave.loop", json!(1)),
        ("animations.wave.loop", json!(null)),
        ("animations.wave.tracks", json!("x")),
        ("animations.wave.tracks", json!({})),
        ("animations.wave.tracks", json!(null)),
        ("animations.wave.tracks", json!([[]])),
        ("animations.wave.tracks", json!([null])),
        // Whole track / track fields.
        ("animations.wave.tracks.0", json!("x")),
        ("animations.wave.tracks.0", json!([])),
        ("animations.wave.tracks.0", json!(null)),
        (
            "animations.wave.tracks.0",
            json!({"target": "hero", "property": "transform.translation"}),
        ),
        (
            "animations.wave.tracks.0",
            json!({"target": "hero", "property": "transform.translation", "keys": [], "typo": 1}),
        ),
        ("animations.wave.tracks.0.target", json!(1)),
        ("animations.wave.tracks.0.target", json!(null)),
        ("animations.wave.tracks.0.property", json!(1)),
        ("animations.wave.tracks.0.property", json!(null)),
        ("animations.wave.tracks.0.property", json!("transform.bogus")),
        ("animations.wave.tracks.0.keys", json!("x")),
        ("animations.wave.tracks.0.keys", json!({})),
        ("animations.wave.tracks.0.keys", json!(null)),
        ("animations.wave.tracks.0.keys", json!([[]])),
        ("animations.wave.tracks.0.keys", json!([null])),
        // Whole key / key fields.
        ("animations.wave.tracks.0.keys.0", json!("x")),
        ("animations.wave.tracks.0.keys.0", json!([])),
        ("animations.wave.tracks.0.keys.0", json!(null)),
        ("animations.wave.tracks.0.keys.0", json!({"at": 0.0})),
        (
            "animations.wave.tracks.0.keys.0",
            json!({"at": 0.0, "value": [0.0, 0.0, 0.0], "typo": 1}),
        ),
        ("animations.wave.tracks.0.keys.0.at", json!("0")),
        ("animations.wave.tracks.0.keys.0.at", json!(null)),
        ("animations.wave.tracks.0.keys.0.at", json!([])),
        ("animations.wave.tracks.0.keys.0.value", json!("x")),
        ("animations.wave.tracks.0.keys.0.value", json!(null)),
        ("animations.wave.tracks.0.keys.0.value", json!({})),
        ("animations.wave.tracks.0.keys.0.value", json!([0.0, 0.0])),
        ("animations.wave.tracks.0.keys.0.value", json!([0.0, 0.0, 0.0, 0.0])),
        ("animations.wave.tracks.0.keys.0.value", json!([0.0, 0.0, "0.0"])),
        ("animations.wave.tracks.0.keys.0.value.0", json!("0")),
        ("animations.wave.tracks.0.keys.0.value.0", json!(null)),
        ("animations.wave.tracks.0.keys.0.value.0", json!([])),
        ("animations.wave.tracks.0.keys.0.easing", json!(1)),
        ("animations.wave.tracks.0.keys.0.easing", json!(null)),
        ("animations.wave.tracks.0.keys.0.easing", json!("bounce")),
        ("animations.wave.tracks.0.keys.0.easing", json!("ease-in")),
        // Whole animator / animator fields.
        ("entities.hero.animator", json!([])),
        ("entities.hero.animator", json!("wave")),
        ("entities.hero.animator", json!(5)),
        ("entities.hero.animator", json!({})),
        ("entities.hero.animator", json!({"speed": 1.0})),
        ("entities.hero.animator", json!({"clip": "wave", "typo": 1})),
        ("entities.hero.animator", json!({"clip": "wave", "looping": true})),
        ("entities.hero.animator.clip", json!(1)),
        ("entities.hero.animator.clip", json!(null)),
        ("entities.hero.animator.speed", json!("fast")),
        ("entities.hero.animator.speed", json!(null)),
        ("entities.hero.animator.loop", json!(1)),
        ("entities.hero.animator.loop", json!("yes")),
        ("entities.hero.animator.loop", json!(null)),
    ];
    for (path, value) in bad {
        let mut store = animated_store();
        let err = store.apply(&set_batch(path, value.clone())).unwrap_err();
        assert_eq!(err.code, code::DESERIALIZE, "path {path} value {value}");
        assert_eq!(err.path.as_deref(), Some(*path), "path {path} value {value}");
        assert_eq!(err.op_index, Some(0), "path {path} value {value}");
        assert!(
            err.message.contains("does not fit the scene schema"),
            "path {path}: {}",
            err.message
        );
        assert!(
            err.hint.as_deref().unwrap().contains("JSON type/shape"),
            "path {path}: hint {:?}",
            err.hint
        );
        assert_eq!(store.scene(), &animated_original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
        assert!(!store.can_undo());
    }

    // A type error after a valid op in the same batch is attributed to the
    // failing op and rolls the whole batch back.
    let mut store = animated_store();
    let err = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations.wave.duration_s","value":2.5},
            {"op":"set","path":"entities.hero.animator.speed","value":"fast"}
        ]})))
        .unwrap_err();
    assert_eq!(err.code, code::DESERIALIZE);
    assert_eq!(err.op_index, Some(1));
    assert_eq!(err.path.as_deref(), Some("entities.hero.animator.speed"));
    assert_eq!(store.scene(), &animated_original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
}

#[test]
fn animation_unknown_paths_are_path_not_found() {
    let bad_paths = [
        // Unknown fields on each animation node.
        "animations.wave.typo",
        "animations.wave.tracks.typo",
        "animations.wave.tracks.0.typo",
        "animations.wave.tracks.0.keys.typo",
        "animations.wave.tracks.0.keys.0.typo",
        "entities.hero.animator.typo",
        // Scalars / fields that cannot be descended into.
        "animations.wave.duration_s.0",
        "animations.wave.loop.x",
        "animations.wave.tracks.0.target.x",
        "animations.wave.tracks.0.property.0",
        "animations.wave.tracks.0.keys.0.at.0",
        "animations.wave.tracks.0.keys.0.easing.0",
        "animations.wave.tracks.0.keys.0.value.0.x",
        "entities.hero.animator.clip.x",
        "entities.hero.animator.speed.0",
        "entities.hero.animator.loop.x",
        // Array bounds and invalid indices. `tracks`/`keys` arrays do not grow
        // through child paths (adding elements replaces the whole array), so
        // index 1 of the 1-track `wave` clip is also out of bounds.
        "animations.wave.tracks.1",
        "animations.wave.tracks.1.target",
        "animations.wave.tracks.4",
        "animations.wave.tracks.4.target",
        "animations.wave.tracks.x",
        "animations.wave.tracks.-1.target",
        "animations.wave.tracks.0.keys.3",
        "animations.wave.tracks.0.keys.3.at",
        "animations.wave.tracks.0.keys.x",
        "animations.wave.tracks.0.keys.-1.value",
        "animations.wave.tracks.0.keys.0.value.3",
        "animations.wave.tracks.0.keys.0.value.x",
        "animations.wave.tracks.0.keys.0.value.-1",
        // Missing entities (child paths) and missing clips.
        "entities.missing.animator",
        "entities.missing.animator.clip",
        "entities.missing.animator.speed",
        "animations.missing.duration_s",
        "animations.missing.tracks.0.keys.0.at",
    ];
    for path in bad_paths {
        let mut store = animated_store();
        let err = store.apply(&set_batch(path, json!(1.0))).unwrap_err();
        assert_eq!(err.code, code::PATH_NOT_FOUND, "path {path}");
        assert_eq!(err.path.as_deref(), Some(path), "path {path}");
        assert_eq!(err.op_index, Some(0), "path {path}");
        assert_eq!(store.scene(), &animated_original(), "path {path} must not mutate");
        assert_eq!(store.revision(), 3, "path {path}");
        assert_eq!(store.generation(), 0, "path {path}");
        assert!(!store.can_undo(), "path {path}");
    }

    // Missing clip vs missing array index: the missing clip hint points at
    // replacing the whole map; a bad index uses the generic set hint.
    let mut store = animated_store();
    let err = store
        .apply(&set_batch("animations.missing.duration_s", json!(2.0)))
        .unwrap_err();
    assert!(err.hint.as_deref().unwrap().contains("animation clip 'missing' does not exist"));
    let err = store
        .apply(&set_batch("animations.wave.tracks.9.target", json!("hero")))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert!(!err.hint.as_deref().unwrap().contains("animation clip"));

    // Missing entity under `entities` keeps the spawn hint.
    let err = store
        .apply(&set_batch("entities.missing.animator.clip", json!("wave")))
        .unwrap_err();
    assert_eq!(err.code, code::PATH_NOT_FOUND);
    assert!(err.hint.as_deref().unwrap().contains("spawn"));
}

// ---------------------------------------------------------------------------
// diff, wire format and round-trip
// ---------------------------------------------------------------------------

#[test]
fn animations_diff_serialization_and_roundtrip() {
    let mut store = animated_store();

    // Wire format of the fixture: animator always serializes clip/speed/loop;
    // clip `loop` is the JSON name; linear easing is omitted.
    let value = serde_json::to_value(store.scene()).unwrap();
    assert_eq!(
        value["entities"]["hero"]["animator"],
        json!({"clip": "wave", "speed": 1.5, "loop": false})
    );
    assert_eq!(value["animations"]["slide"]["loop"], false);
    assert_eq!(value["animations"]["slide"]["duration_s"], 1.0);
    assert!(value["animations"]["wave"]["tracks"][0]["keys"][0]
        .get("easing")
        .is_none());
    assert_eq!(value["animations"]["wave"]["tracks"][0]["keys"][1]["easing"], "smooth");
    assert_eq!(value["animations"]["slide"]["tracks"][0]["keys"][0]["easing"], "step");
    assert!(value["animations"]["slide"]["tracks"][0]["keys"][1]
        .get("easing")
        .is_none());
    assert_eq!(value["animations"]["slide"]["tracks"][0]["keys"][1]["at"], 1.0);

    // A clip edit reports animations_changed only (no entity/material change).
    let outcome = store
        .apply(&set_batch("animations.wave.duration_s", json!(2.5)))
        .unwrap();
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert!(outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(!outcome.changed.runtime_changed);
    assert!(!outcome.changed.settings_changed);
    assert!(!outcome.changed.version_changed);
    assert_eq!(outcome.changed.revision_before, 3);
    assert_eq!(outcome.changed.revision_after, 4);
    assert_eq!(
        serde_json::to_value(&outcome.changed).unwrap()["animations_changed"],
        true
    );

    // Writing the identical clip value is a no-op content commit: revision
    // advances, animations_changed is false and omitted from serialized diffs.
    let outcome = store
        .apply(&set_batch("animations.wave.duration_s", json!(2.5)))
        .unwrap();
    assert_eq!(outcome.revision, 5);
    assert!(!outcome.changed.animations_changed);
    assert_no_entity_material_changes(&outcome.changed);
    assert!(serde_json::to_value(&outcome.changed)
        .unwrap()
        .get("animations_changed")
        .is_none());

    // An animator edit reports changed_entities only, not animations_changed.
    let outcome = store
        .apply(&set_batch("entities.hero.animator.speed", json!(2.0)))
        .unwrap();
    assert_eq!(outcome.revision, 6);
    assert!(!outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(outcome.changed.added_entities.is_empty());
    assert!(outcome.changed.removed_entities.is_empty());
    assert!(outcome.changed.changed_materials.is_empty());
    assert!(serde_json::to_value(&outcome.changed)
        .unwrap()
        .get("animations_changed")
        .is_none());

    // Identical animator write: no-op content commit.
    let outcome = store
        .apply(&set_batch("entities.hero.animator.speed", json!(2.0)))
        .unwrap();
    assert_eq!(outcome.revision, 7);
    assert!(!outcome.changed.animations_changed);
    assert!(outcome.changed.changed_entities.is_empty());

    // Changing other animator fields shows up in changed_entities.
    for (path, value) in [
        ("entities.hero.animator.loop", json!(true)),
        ("entities.hero.animator.clip", json!("slide")),
    ] {
        let outcome = store.apply(&set_batch(path, value)).unwrap();
        assert!(!outcome.changed.animations_changed, "path {path}");
        assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()], "path {path}");
    }
    assert_eq!(
        store.scene().entities["hero"].animator,
        Some(animator("slide", 2.0, true))
    );
    assert!(store.scene().validate().is_empty());

    // The current scene round-trips through canonical JSON unchanged.
    let text = store.scene().to_json_string_pretty();
    let reparsed = Scene::from_json_str(&text).unwrap();
    assert_eq!(reparsed, *store.scene());
    let again = serde_json::from_str::<Scene>(&text).unwrap();
    assert_eq!(again, *store.scene());
    assert_eq!(
        serde_json::to_value(&reparsed).unwrap(),
        serde_json::to_value(store.scene()).unwrap()
    );
    assert_eq!(reparsed.animations["wave"].duration_s, 2.5);
    assert_eq!(reparsed.entities["hero"].animator, Some(animator("slide", 2.0, true)));

    // A dry run validates and reports the would-be animation change without
    // mutating the store or its history.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"dry_run": true, "ops": [
            {"op":"set","path":"animations.wave.duration_s","value":2.25}
        ]})))
        .unwrap();
    assert!(outcome.dry_run);
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.revision, 4);
    assert_eq!(outcome.generation, 1);
    assert_eq!(
        outcome.preview.as_ref().unwrap().animations["wave"].duration_s,
        2.25
    );
    assert_eq!(store.scene(), &animated_original());
    assert_eq!(store.revision(), 3);
    assert_eq!(store.generation(), 0);
    assert!(!store.can_undo());
    assert!(store.scene().validate().is_empty());

    // Undo/redo of a clip edit reports animations_changed in both directions.
    let mut store = animated_store();
    let clip_before = store.scene().clone();
    store
        .apply(&set_batch("animations.wave.loop", json!(false)))
        .unwrap();
    let edited = store.scene().clone();
    assert_ne!(clip_before.animations, edited.animations);
    let diff = store.undo().unwrap();
    assert!(diff.animations_changed);
    assert!(diff.changed_entities.is_empty());
    assert_eq!(*store.scene(), clip_before);
    let diff = store.redo().unwrap();
    assert!(diff.animations_changed);
    assert!(diff.changed_entities.is_empty());
    assert_eq!(*store.scene(), edited);

    // Undo/redo of an animator edit reports changed_entities, not clips.
    let mut store = animated_store();
    store
        .apply(&set_batch("entities.hero.animator.loop", json!(true)))
        .unwrap();
    let diff = store.undo().unwrap();
    assert!(!diff.animations_changed);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);
    let diff = store.redo().unwrap();
    assert!(!diff.animations_changed);
    assert_eq!(diff.changed_entities, vec!["hero".to_string()]);

    // Clearing the whole map and its animator: animations_changed and
    // changed_entities both report, and the cleared scene round-trips without
    // either key.
    let mut store = animated_store();
    let outcome = store
        .apply(&batch(json!({"ops": [
            {"op":"set","path":"animations","value":{}},
            {"op":"set","path":"entities.hero.animator","value":null}
        ]})))
        .unwrap();
    assert!(outcome.changed.animations_changed);
    assert_eq!(outcome.changed.changed_entities, vec!["hero".to_string()]);
    assert!(store.scene().animations.is_empty());
    assert_eq!(store.scene().entities["hero"].animator, None);
    let value = serde_json::to_value(store.scene()).unwrap();
    assert!(value.get("animations").is_none());
    assert!(value["entities"]["hero"].get("animator").is_none());
    assert!(store.scene().validate().is_empty());
    assert_eq!(
        Scene::from_json_str(&store.scene().to_json_string_pretty()).unwrap(),
        *store.scene()
    );
}
