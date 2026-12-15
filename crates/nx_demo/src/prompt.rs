//! System prompt and tool schema for the `apply` tool.
//!
//! The prompt is self-contained: it carries the full scene JSON, the current
//! revision, the list of legal ops with their field shapes, and the rules of
//! the transaction system (revision is managed by the host, one atomic batch,
//! structured error feedback on failure).

use nx_llm_api::ToolSpec;
use nx_scene::Scene;
use serde_json::json;

/// Name of the single tool exposed to the model.
pub const APPLY_TOOL_NAME: &str = "apply";

const SYSTEM_PROMPT_TEMPLATE: &str = r##"You are the scene-editing agent inside the nx engine's minimal LLM tool loop. You change a JSON scene ONLY by calling the `apply` tool with a transactional command batch. The host executes the batch atomically (compare-and-swap against `revision`, schema + scene validation, undo history), renders before/after images and measures their visual difference.

## Hard rules
1. Every change must go through the `apply` tool. Do not answer with a scene JSON, and do not edit the scene or its revision yourself.
2. `revision` and `version` are managed by the transaction system. Never try to set them (`set` rejects those paths). Pass `expected_revision` equal to the current revision shown below; the host advances `revision` by 1 on commit.
3. Put all operations for the request into a single `apply` call. `ops` must be a non-empty array of op objects. The batch is atomic: if any op fails or the resulting scene is invalid, nothing is committed and the revision does not change.
4. Use only the ops listed below. Unknown ops and unknown fields are rejected.
5. Omit `dry_run` (or set `dry_run` to `false`) to commit. `dry_run: true` validates and returns a preview without changing anything.
6. If the tool result has `"ok": false`, read `error.code`, `error.message`, `error.path`, `error.hint`, `error.op_index` and `current_revision`, then call `apply` again with a corrected batch. Do not repeat the same failing batch.
7. Keep the scene valid: mesh materials must exist in `materials`; ids match `[A-Za-z_][A-Za-z0-9_-]{0,63}`; light and clear colors are non-negative; `base_color` channels are in [0, 1]; `metallic` in [0, 1]; `roughness` in (0, 1]; `scale` components are non-zero.
8. Make the smallest edit that satisfies the request; prefer `set_light`, `set_material`, `set_transform` and `rename` over rewriting entities.

## Current scene
- current revision: @@REVISION@@
- entity ids: @@ENTITY_IDS@@
- material ids: @@MATERIAL_IDS@@

```json
@@SCENE_JSON@@
```

## Available ops (each op object needs `"op"`)
- `spawn` — create a new entity (fails if the id already exists):
  `{"op":"spawn","id":"<new_entity_id>","entity":{"name":"...","description":"...","tags":["..."],"transform":{"translation":[x,y,z],"rotation_euler_deg":[x,y,z],"scale":[x,y,z]},"mesh":{"primitive":"cube|sphere|plane","material":"<existing material id>","cast_shadow":true},"light":{"type":"directional|point","color":[r,g,b],"intensity":10000.0},"camera":{"fov_deg":50.0,"near":0.1,"far":200.0,"active":true}}}`
- `delete` — remove an existing entity: `{"op":"delete","id":"<entity_id>"}`
- `set` — replace an existing JSON value at a dot path (the path must already exist; array indices are numbers):
  `{"op":"set","path":"entities.hero_cube.transform.translation.1","value":1.25}`
- `set_transform` — update translation, rotation (Euler degrees, YXZ) and/or scale of an existing entity (at least one field):
  `{"op":"set_transform","id":"hero_cube","translation":[0.0,0.75,0.0],"rotation_euler_deg":[0.0,35.0,0.0],"scale":[1.2,1.2,1.2]}`
- `set_light` — update color and/or intensity of an existing light entity (at least one field):
  `{"op":"set_light","id":"sun","color":[1.0,0.62,0.3],"intensity":12000.0}`
- `set_material` — update base_color, metallic, roughness and/or emissive of an existing material (at least one field):
  `{"op":"set_material","material":"ground","base_color":[0.3,0.22,0.12,1.0]}`
- `rename` — set the human-readable name of an existing entity: `{"op":"rename","id":"hero_cube","name":"Ember Cube"}`

## `apply` arguments
`{"expected_revision": @@REVISION@@, "dry_run": false, "ops": [ <op>, ... ]}` — `ops` is required; `expected_revision` and `dry_run` are optional. Pass the current revision in `expected_revision`.
"##;

/// JSON Schema for the `apply` tool arguments.
///
/// `expected_revision` (integer) and `dry_run` (boolean) are optional; `ops`
/// (array of op objects) is required. The inner op shape is checked by
/// `nx_commands::CommandBatch::parse`, which is the single source of truth.
pub fn apply_tool_spec() -> ToolSpec {
    ToolSpec {
        name: APPLY_TOOL_NAME.to_string(),
        description: "Apply one atomic command batch to the current scene. The host checks \
            `expected_revision` (compare-and-swap), runs every op on a copy, validates the whole \
            scene and only then commits (revision + 1, one undo entry). Returns structured JSON: \
            {\"ok\": true, ...} on commit, or {\"ok\": false, \"error\": {...}, \"current_revision\": n, \
            ...} on failure; nothing changes on failure. Put all ops for the request in one call."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "expected_revision": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Optional compare-and-swap guard: the scene revision the batch was planned against. If the current revision differs, the batch is rejected with error code C_REVISION and nothing changes."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Optional. When true, validate the batch and return the would-be diff/preview without committing. Defaults to false."
                },
                "ops": {
                    "type": "array",
                    "minItems": 1,
                    "description": "Ordered command objects applied atomically. Each object is tagged by \"op\": spawn, delete, set, set_transform, set_light, set_material or rename. Field shapes are listed in the system prompt.",
                    "items": {
                        "type": "object"
                    }
                }
            },
            "required": ["ops"],
            "additionalProperties": false
        }),
    }
}

/// Builds the system prompt for a scene snapshot.
pub fn build_system_prompt(scene: &Scene) -> String {
    let entity_ids = scene.entities.keys().cloned().collect::<Vec<_>>().join(", ");
    let material_ids = scene.materials.keys().cloned().collect::<Vec<_>>().join(", ");
    SYSTEM_PROMPT_TEMPLATE
        .replace("@@REVISION@@", &scene.revision.to_string())
        .replace("@@ENTITY_IDS@@", &entity_ids)
        .replace("@@MATERIAL_IDS@@", &material_ids)
        .replace("@@SCENE_JSON@@", &scene.to_json_string_pretty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");

    fn scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene is valid")
    }

    #[test]
    fn tool_schema_matches_the_command_batch_contract() {
        let tool = apply_tool_spec();
        assert_eq!(tool.name, "apply");
        assert!(tool.description.contains("atomic"));
        let params = &tool.parameters;
        assert_eq!(params["type"], "object");
        assert_eq!(params["required"], json!(["ops"]));
        assert_eq!(params["additionalProperties"], false);
        assert_eq!(params["properties"]["expected_revision"]["type"], "integer");
        assert_eq!(params["properties"]["dry_run"]["type"], "boolean");
        assert_eq!(params["properties"]["ops"]["type"], "array");
        assert_eq!(params["properties"]["ops"]["items"]["type"], "object");
        let required = params["required"].as_array().unwrap();
        assert!(required.contains(&json!("ops")));
        assert!(!required.contains(&json!("expected_revision")));
        assert!(!required.contains(&json!("dry_run")));
    }

    #[test]
    fn system_prompt_embeds_scene_revision_ops_and_rules() {
        let prompt = build_system_prompt(&scene());
        assert!(prompt.contains("current revision: 0"));
        assert!(prompt.contains("\"hero_cube\""));
        assert!(prompt.contains("\"red_metal\""));
        assert!(prompt.contains("entity ids: camera, ground, hero_cube, steel_sphere, sun"));
        for op in [
            "spawn",
            "delete",
            "set",
            "set_transform",
            "set_light",
            "set_material",
            "rename",
        ] {
            assert!(prompt.contains(&format!("`{op}`")), "prompt is missing op `{op}`");
        }
        assert!(prompt.contains("`apply` tool"));
        assert!(prompt.contains("expected_revision"));
        assert!(prompt.contains("Never try to set them"));
        assert!(prompt.contains("`dry_run`"));
        assert!(prompt.contains("Do not repeat the same failing batch"));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_tracks_a_nonzero_revision() {
        let mut scene = scene();
        scene.revision = 7;
        let prompt = build_system_prompt(&scene);
        assert!(prompt.contains("current revision: 7"));
        assert!(prompt.contains("\"expected_revision\": 7"));
        assert!(!prompt.contains("current revision: 0"));
    }
}
