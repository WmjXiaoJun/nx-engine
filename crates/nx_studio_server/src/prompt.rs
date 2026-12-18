//! System prompt, `apply` tool JSON Schema and human-readable op descriptions.
//!
//! The prompt/tool schema is adapted from `nx_demo` (`prompt.rs`) so the model
//! sees the same command-batch contract; the only Studio-specific change is
//! that the host returns the batch to a human reviewer before it is committed.
//! The description helpers mirror `apps/studio/server.mjs` so ops/log lines read
//! the same in the UI.

use nx_commands::Command;
use nx_llm_api::ToolSpec;
use nx_scene::{Scene, SceneDiff};
use serde_json::{json, Value};

/// Name of the single tool exposed to the model.
pub const APPLY_TOOL_NAME: &str = "apply";

const SYSTEM_PROMPT_TEMPLATE: &str = r##"You are the scene-editing agent inside the nx engine's NX Studio. You change a JSON scene ONLY by calling the `apply` tool with a transactional command batch. The host returns your batch to a human reviewer in the Studio; after the human accepts it, the host executes the batch atomically (compare-and-swap against `revision`, schema + scene validation, undo history), renders before/after images and measures their visual difference.

## Hard rules
1. Every change must go through the `apply` tool. Do not answer with a scene JSON, and do not edit the scene or its revision yourself.
2. `revision`, `generation` and `version` are managed by the transaction system. Never try to set them (`set` rejects those paths). Pass `expected_revision` equal to the current revision and `expected_generation` equal to the current generation shown below; the host advances both by 1 on commit (undo, redo and checkpoint restore also advance the generation, which never moves backwards).
3. Put all operations for the request into a single `apply` call. `ops` must be a non-empty array of op objects. The batch is atomic: if any op fails or the resulting scene is invalid, nothing is committed and the revision does not change.
4. Use only the ops listed below. Unknown ops and unknown fields are rejected.
5. Omit `dry_run` (or set `dry_run` to `false`). Studio's review flow rejects `dry_run: true`; the human review replaces the dry-run preview. Never claim the change is already applied: the human must accept the batch first.
6. If the tool result has `"ok": false`, read `error.code`, `error.message`, `error.path`, `error.hint`, `error.op_index`, `current_revision` and `current_generation`, then call `apply` again with a corrected batch. Do not repeat the same failing batch.
7. Keep the scene valid: mesh materials must exist in `materials`; ids match `[A-Za-z_][A-Za-z0-9_-]{0,63}`; light and clear colors are non-negative; `base_color` channels are in [0, 1]; `metallic` in [0, 1]; `roughness` in (0, 1]; `scale` components are non-zero.
8. Make the smallest edit that satisfies the request; prefer `set_light`, `set_material`, `set_transform` and `rename` over rewriting entities.

## Current scene
- current revision: @@REVISION@@
- current generation: @@GENERATION@@
- entity ids: @@ENTITY_IDS@@
- material ids: @@MATERIAL_IDS@@

```json
@@SCENE_JSON@@
```

## Available ops (each op object needs `"op"`)
- `spawn` — create a new entity (fails if the id already exists):
  `{"op":"spawn","id":"<new_entity_id>","entity":{"name":"...","description":"...","tags":["..."],"transform":{"translation":[x,y,z],"rotation_euler_deg":[x,y,z],"scale":[x,y,z]},"mesh":{"primitive":"cube|sphere|plane|cylinder|cone|torus|capsule","material":"<existing material id>","cast_shadow":true},"light":{"type":"directional|point","color":[r,g,b],"intensity":10000.0},"camera":{"fov_deg":50.0,"near":0.1,"far":200.0,"active":true}}}`
- `delete` — remove an existing entity: `{"op":"delete","id":"<entity_id>"}`
- `set` — replace an existing JSON value at a dot path (the path must already exist; array indices are numbers):
  `{"op":"set","path":"entities.hero_cube.transform.translation.1","value":1.25}`
- `set_transform` — update translation, rotation (Euler degrees, YXZ) and/or scale of an existing entity (at least one field):
  `{"op":"set_transform","id":"hero_cube","translation":[0.0,0.75,0.0],"rotation_euler_deg":[0.0,35.0,0.0],"scale":[1.2,1.2,1.2]}`
- `set_light` — update color and/or intensity of an existing light entity (at least one field):
  `{"op":"set_light","id":"sun","color":[1.0,0.62,0.3],"intensity":12000.0}`
- `set_material` — update base_color, metallic, roughness, emissive, `pattern` and/or `unlit` of an existing material (at least one field). `pattern` is `{kind: checker|stripes|grid|dots, color_a:[r,g,b,a], color_b:[r,g,b,a], scale: 2..64}`; `unlit` is a boolean; use `set` with `materials.<id>.pattern` = null to remove a pattern:
  `{"op":"set_material","material":"ground","base_color":[0.3,0.22,0.12,1.0],"pattern":{"kind":"checker","color_a":[0.9,0.8,0.6,1.0],"color_b":[0.1,0.1,0.12,1.0],"scale":8}}`
- `rename` — set the human-readable name of an existing entity: `{"op":"rename","id":"hero_cube","name":"Ember Cube"}`

## `apply` arguments
`{"expected_revision": @@REVISION@@, "expected_generation": @@GENERATION@@, "dry_run": false, "ops": [ <op>, ... ]}` — `ops` is required; `expected_revision`, `expected_generation` and `dry_run` are optional. Pass the current revision in `expected_revision` and the current generation in `expected_generation`; a stale generation is rejected with `C_GENERATION`.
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
            `expected_revision` (compare-and-swap) and `expected_generation` (strict monotonic \
            compare-and-swap), runs every op on a copy, validates the whole scene and only then \
            commits (revision + 1, generation + 1, one undo entry). In NX Studio the batch is \
            first shown to a human reviewer and committed only after acceptance. Returns structured \
            JSON: {\"ok\": true, ...} on commit, or {\"ok\": false, \"error\": {...}, \
            \"current_revision\": n, \"current_generation\": g, ...} on failure; nothing changes on \
            failure. Put all ops for the request in one call."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "expected_revision": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Optional compare-and-swap guard: the scene revision the batch was planned against. If the current revision differs, the batch is rejected with error code C_REVISION and nothing changes."
                },
                "expected_generation": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Optional strict compare-and-swap guard: the store generation the batch was planned against. The generation never moves backwards (apply/restore/undo/redo advance it), so a stale generation is rejected with error code C_GENERATION even when the numeric revision happens to match again."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Optional. Studio's review flow rejects dry_run=true; omit it or pass false so the batch can be reviewed and committed."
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

/// Builds the system prompt for a scene snapshot at a store generation.
pub fn build_system_prompt(scene: &Scene, generation: u64) -> String {
    let entity_ids = scene.entities.keys().cloned().collect::<Vec<_>>().join(", ");
    let material_ids = scene.materials.keys().cloned().collect::<Vec<_>>().join(", ");
    SYSTEM_PROMPT_TEMPLATE
        .replace("@@REVISION@@", &scene.revision.to_string())
        .replace("@@GENERATION@@", &generation.to_string())
        .replace("@@ENTITY_IDS@@", &entity_ids)
        .replace("@@MATERIAL_IDS@@", &material_ids)
        .replace("@@SCENE_JSON@@", &scene.to_json_string_pretty())
}

// ── human-readable descriptions (mirror apps/studio/server.mjs) ──────────────

/// Truncates to at most `max` characters, ending with `…` when cut.
pub fn truncate_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

fn format_vec(values: &[f32]) -> String {
    let rendered = values.iter().map(|value| value.to_string()).collect::<Vec<_>>();
    format!("[{}]", rendered.join(", "))
}

fn compact_json(value: &Value, max: usize) -> String {
    truncate_chars(&value.to_string(), max)
}

/// Short op label used in plans and audit log lines.
pub fn short_op_label(command: &Command) -> String {
    match command {
        Command::Spawn { id, .. } => format!("spawn {id}"),
        Command::Delete { id } => format!("delete {id}"),
        Command::Set { path, .. } => format!("set {path}"),
        Command::SetTransform { id, .. } => format!("set_transform {id}"),
        Command::SetLight { id, .. } => format!("set_light {id}"),
        Command::SetMaterial { material, .. } => format!("set_material {material}"),
        Command::Rename { id, .. } => format!("rename {id}"),
    }
}

/// The `op` tag of a command, as it appears in the JSON batch.
pub fn op_name(command: &Command) -> &'static str {
    match command {
        Command::Spawn { .. } => "spawn",
        Command::Delete { .. } => "delete",
        Command::Set { .. } => "set",
        Command::SetTransform { .. } => "set_transform",
        Command::SetLight { .. } => "set_light",
        Command::SetMaterial { .. } => "set_material",
        Command::Rename { .. } => "rename",
    }
}

/// One-line human description of an op (shown under `PLAN OPS`).
pub fn describe_op(command: &Command) -> String {
    match command {
        Command::SetLight { id, color, intensity } => {
            let mut parts = Vec::new();
            if let Some(color) = color {
                parts.push(format!("color {}", format_vec(color)));
            }
            if let Some(intensity) = intensity {
                parts.push(format!("intensity {intensity}"));
            }
            format!("{id} · {}", parts.join(" · "))
        }
        Command::SetMaterial {
            material,
            base_color,
            metallic,
            roughness,
            emissive,
            pattern,
            unlit,
        } => {
            let mut parts = Vec::new();
            if let Some(base_color) = base_color {
                parts.push(format!("base_color {}", format_vec(base_color)));
            }
            if let Some(metallic) = metallic {
                parts.push(format!("metallic {metallic}"));
            }
            if let Some(roughness) = roughness {
                parts.push(format!("roughness {roughness}"));
            }
            if let Some(emissive) = emissive {
                parts.push(format!("emissive {}", format_vec(emissive)));
            }
            if let Some(pattern) = pattern {
                parts.push(format!("pattern {:?}", pattern.kind).to_lowercase());
            }
            if let Some(unlit) = unlit {
                parts.push(format!("unlit {unlit}"));
            }
            format!("{material} · {}", parts.join(" · "))
        }
        Command::Rename { id, name } => format!("{id} · name → \"{name}\""),
        Command::SetTransform {
            id,
            translation,
            rotation_euler_deg,
            scale,
        } => {
            let mut parts = Vec::new();
            if let Some(translation) = translation {
                parts.push(format!("translation {}", format_vec(translation)));
            }
            if let Some(rotation) = rotation_euler_deg {
                parts.push(format!("rotation {}", format_vec(rotation)));
            }
            if let Some(scale) = scale {
                parts.push(format!("scale {}", format_vec(scale)));
            }
            format!("{id} · {}", parts.join(" · "))
        }
        Command::Set { path, value } => format!("{path} = {}", compact_json(value, 140)),
        Command::Spawn { id, .. } => format!("new entity '{id}'"),
        Command::Delete { id } => format!("delete '{id}'"),
    }
}

/// One-line semantic diff summary (`实体 +0/-0/~2，材质 +0/-0/~1`).
pub fn diff_brief(diff: &SceneDiff) -> String {
    let mut parts = Vec::new();
    let entity_count = diff.added_entities.len() + diff.removed_entities.len() + diff.changed_entities.len();
    if entity_count > 0 {
        parts.push(format!(
            "实体 +{}/-{}/~{}",
            diff.added_entities.len(),
            diff.removed_entities.len(),
            diff.changed_entities.len()
        ));
    }
    let material_count =
        diff.added_materials.len() + diff.removed_materials.len() + diff.changed_materials.len();
    if material_count > 0 {
        parts.push(format!(
            "材质 +{}/-{}/~{}",
            diff.added_materials.len(),
            diff.removed_materials.len(),
            diff.changed_materials.len()
        ));
    }
    if diff.settings_changed {
        parts.push("settings 变化".to_string());
    }
    if parts.is_empty() {
        "无字段变化".to_string()
    } else {
        parts.join("，")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_SCENE_JSON: &str = include_str!("../../../examples/nx/minimal_scene.json");
    const WARM_BATCH_JSON: &str = include_str!("../../../examples/nx/warm_light_batch.json");

    fn scene() -> Scene {
        Scene::from_json_str(MINIMAL_SCENE_JSON).expect("embedded minimal scene is valid")
    }

    fn commands() -> Vec<Command> {
        let batch = nx_commands::CommandBatch::parse(WARM_BATCH_JSON).expect("example batch");
        batch.ops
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
        assert_eq!(params["properties"]["expected_generation"]["type"], "integer");
        assert_eq!(params["properties"]["dry_run"]["type"], "boolean");
        assert_eq!(params["properties"]["ops"]["type"], "array");
        assert_eq!(params["properties"]["ops"]["items"]["type"], "object");
    }

    #[test]
    fn system_prompt_embeds_scene_revision_generation_ops_and_rules() {
        let prompt = build_system_prompt(&scene(), 0);
        assert!(prompt.contains("current revision: 0"));
        assert!(prompt.contains("current generation: 0"));
        assert!(prompt.contains("\"expected_generation\": 0"));
        assert!(prompt.contains("C_GENERATION"));
        assert!(prompt.contains("\"hero_cube\""));
        assert!(prompt.contains("\"red_metal\""));
        assert!(prompt.contains("entity ids: camera, ground, hero_cube, steel_sphere, sun"));
        for op in ["spawn", "delete", "set", "set_transform", "set_light", "set_material", "rename"] {
            assert!(prompt.contains(&format!("`{op}`")), "prompt is missing op `{op}`");
        }
        assert!(prompt.contains("human reviewer"));
        assert!(prompt.contains("Never claim the change is already applied"));
        assert!(prompt.contains("`apply` tool"));
        assert!(prompt.contains("expected_revision"));
        assert!(prompt.contains("Do not repeat the same failing batch"));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_tracks_a_nonzero_revision_and_generation() {
        let mut scene = scene();
        scene.revision = 7;
        let prompt = build_system_prompt(&scene, 11);
        assert!(prompt.contains("current revision: 7"));
        assert!(prompt.contains("\"expected_revision\": 7"));
        assert!(prompt.contains("current generation: 11"));
        assert!(prompt.contains("\"expected_generation\": 11"));
        assert!(!prompt.contains("current revision: 0"));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn ops_have_readable_labels_and_descriptions() {
        let ops = commands();
        assert_eq!(
            ops.iter().map(short_op_label).collect::<Vec<_>>(),
            vec!["set_light sun", "set_material ground", "rename hero_cube"]
        );
        assert_eq!(ops.iter().map(op_name).collect::<Vec<_>>(), vec!["set_light", "set_material", "rename"]);
        assert_eq!(describe_op(&ops[0]), "sun · color [1, 0.62, 0.3] · intensity 12000");
        assert_eq!(describe_op(&ops[1]), "ground · base_color [0.3, 0.22, 0.12, 1]");
        assert_eq!(describe_op(&ops[2]), "hero_cube · name → \"Ember Cube\"");
    }

    #[test]
    fn diff_brief_and_truncate_match_ui_wording() {
        let mut diff = SceneDiff::default();
        diff.changed_entities = vec!["hero_cube".into(), "sun".into()];
        diff.changed_materials = vec!["ground".into()];
        assert_eq!(diff_brief(&diff), "实体 +0/-0/~2，材质 +0/-0/~1");
        let empty = SceneDiff::default();
        assert_eq!(diff_brief(&empty), "无字段变化");
        let mut settings = SceneDiff::default();
        settings.settings_changed = true;
        assert_eq!(diff_brief(&settings), "settings 变化");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("暖光暖光暖光", 3), "暖光…");
    }
}
