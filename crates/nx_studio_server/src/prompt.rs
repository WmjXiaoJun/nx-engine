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
7. Keep the scene valid: mesh and model materials must exist in `materials`; ids match `[A-Za-z_][A-Za-z0-9_-]{0,63}`; light and clear colors are non-negative; `base_color` channels are in [0, 1]; `metallic` in [0, 1]; `roughness` in (0, 1]; `scale` components are non-zero; `animations` and `animator` must satisfy the property-animation rules below (invalid animation data is rejected with `E012`); `model.path` and `Material` image-texture paths must satisfy the asset-path rules below (invalid paths are rejected with `E013`); `pattern` together with `base_color_texture` is rejected with `E008`; `telemetry` channels and `bindings` must satisfy the telemetry-binding rules below (invalid data is rejected with `E014`).
8. Make the smallest edit that satisfies the request; prefer `set_light`, `set_material`, `set_transform` and `rename` over rewriting entities. Property animations, animators, model assets, material image textures, telemetry channels and bindings are edited with `set` (see "Property animation", "Model assets", "Material image textures" and "Telemetry channels and material bindings" below).

## Current scene
- current revision: @@REVISION@@
- current generation: @@GENERATION@@
- entity ids: @@ENTITY_IDS@@
- material ids: @@MATERIAL_IDS@@
- animation clip ids: @@ANIMATION_IDS@@
- telemetry channel ids: @@TELEMETRY_IDS@@
- binding ids: @@BINDING_IDS@@

```json
@@SCENE_JSON@@
```

## Available ops (each op object needs `"op"`)
- `spawn` — create a new entity (fails if the id already exists):
  `{"op":"spawn","id":"<new_entity_id>","entity":{"name":"...","description":"...","tags":["..."],"transform":{"translation":[x,y,z],"rotation_euler_deg":[x,y,z],"scale":[x,y,z]},"mesh":{"primitive":"cube|sphere|plane|cylinder|cone|torus|capsule","material":"<existing material id>","cast_shadow":true},"model":{"path":"assets/models/nx/pump_station.glb","material":"<existing material id>","cast_shadow":true},"light":{"type":"directional|point","color":[r,g,b],"intensity":10000.0},"camera":{"fov_deg":50.0,"near":0.1,"far":200.0,"active":true}}}` (all entity fields except the id are optional; `model` is optional and validated as described below)
- `delete` — remove an existing entity: `{"op":"delete","id":"<entity_id>"}`
- `set` — replace an existing JSON value at a dot path (the path must already exist, except optional leaf fields noted below; array indices are numbers). Also the only way to edit `animations`, `entities.<id>.animator`, `entities.<id>.model`, `Material` image-texture fields, `telemetry` and `bindings` (see "Property animation", "Model assets", "Material image textures" and "Telemetry channels and material bindings" below):
  `{"op":"set","path":"entities.hero_cube.transform.translation.1","value":1.25}`
  `{"op":"set","path":"entities.<id>.model","value":{"path":"assets/models/nx/pump_station.glb","material":"steel","cast_shadow":true}}`
  `{"op":"set","path":"telemetry","value":{"bearing_temp":{"unit":"C","interpolation":"linear","samples":[{"t":0.0,"v":40.0},{"t":2.0,"v":40.0}]}}}`
- `set_transform` — update translation, rotation (Euler degrees, YXZ) and/or scale of an existing entity (at least one field):
  `{"op":"set_transform","id":"hero_cube","translation":[0.0,0.75,0.0],"rotation_euler_deg":[0.0,35.0,0.0],"scale":[1.2,1.2,1.2]}`
- `set_light` — update color and/or intensity of an existing light entity (at least one field):
  `{"op":"set_light","id":"sun","color":[1.0,0.62,0.3],"intensity":12000.0}`
- `set_material` — update base_color, metallic, roughness, emissive, `pattern` and/or `unlit` of an existing material (at least one field). `pattern` is `{kind: checker|stripes|grid|dots, color_a:[r,g,b,a], color_b:[r,g,b,a], scale: 2..64}`; `unlit` is a boolean; use `set` with `materials.<id>.pattern` = null to remove a pattern. `set_material` does not take the five image-texture fields; use `set` for those (see "Material image textures" below):
  `{"op":"set_material","material":"ground","base_color":[0.3,0.22,0.12,1.0],"pattern":{"kind":"checker","color_a":[0.9,0.8,0.6,1.0],"color_b":[0.1,0.1,0.12,1.0],"scale":8}}`
- `rename` — set the human-readable name of an existing entity: `{"op":"rename","id":"hero_cube","name":"Ember Cube"}`

## Property animation (`Scene.animations` and `Entity.animator`)
Scenes may carry optional keyframed transform clips. The runtime preview samples them at the scene's runtime frame times (`runtime` defaults: 8 fps, 2.0 s, loop true); an `animator` alone makes the scene previewable even without a `runtime` block or `motion`.

- `Scene.animations` is a map `clip_id -> AnimationClip` (optional, default `{}`; omitted when empty). Clip ids match `[A-Za-z_][A-Za-z0-9_-]{0,63}`.
  - `AnimationClip`: `{"duration_s": <finite 0.1..=600.0, required>, "loop": <bool, default true>, "tracks": [<AnimationTrack>, ...] (default [])}`.
  - `AnimationTrack`: `{"target":"<existing entity id>","property":"transform.translation|transform.rotation_euler_deg|transform.scale","keys":[<AnimKey>, ...]}`. `keys` must be non-empty; a clip may have at most one track per `(target, property)` pair.
  - `AnimKey`: `{"at": <finite 0.0..=duration_s, default 0.0>, "value":[x,y,z], "easing":"linear|step|smooth"}`. `at` is seconds from clip start and keys must be strictly increasing; `value` is the absolute channel value in `Transform` units (translation world units, YXZ Euler degrees, scale multiplier), not a delta; `easing` defaults to `linear` and belongs to the segment that starts at that key (irrelevant on the last key): `linear` = lerp, `step` = hold this key's value until the next key, `smooth` = smoothstep `3u² − 2u³`.
  - Before the first key the first value is held; after the last key the last value is held; a single-key track is constant. Euler rotation interpolates component-wise in degrees. With an `animator`, only channels that have tracks are replaced by clip values (after `motion`); untouched channels keep the authored/motion value.
- `Entity.animator` (optional, at most one per entity): `{"clip":"<existing clip id>","speed":<finite 0.01..=20.0, default 1.0>,"loop":<bool, default true>}`. Effective looping is `clip.loop && animator.loop`; clip-local time is `t * speed`, wrapped by `duration_s` when looping and clamped to `duration_s` otherwise. Tracks are absolute and target-specific, so two entities need two tracks.
- Editing with `set` (there is no typed animation op):
  - `{"op":"set","path":"animations","value":{...}}` replaces the whole clip map and is the way to add new clips (also works when the scene had no `animations` yet); `value:{}` clears it. `set animations.<new_clip>` fails with `C_PATH_NOT_FOUND` — `set` never creates map entries.
  - An existing clip can be edited whole or by sub-path: `animations.<existing_clip>` (whole clip object), `animations.<existing_clip>.duration_s`, `.loop`, `.tracks` (whole array), `.tracks.N` (whole track object), `.tracks.N.target`, `.tracks.N.property`, `.tracks.N.keys` (whole array), `.tracks.N.keys.M` (whole key object), `.tracks.N.keys.M.at`, `.value`, `.value.K`, `.easing` — e.g. `set animations.<existing_clip>.tracks.N.keys.M.easing` = `"smooth"` or `set animations.<existing_clip>.tracks.N.keys.M.value.1` = `2.0`.
  - `{"op":"set","path":"entities.<id>.animator","value":{...}}` sets the whole animator and `value:null` removes it; sub-paths `entities.<id>.animator.clip`, `.speed`, `.loop` materialise a default animator (`clip: ""`) that stays invalid (`E012`) until a valid `clip` is set. `animator = []` is rejected with `C_DESERIALIZE`.
- Invalid animation data is rejected with error code `E012` (the batch rolls back atomically): invalid clip id; `animations.<id>.duration_s` non-finite or outside 0.1..=600; track `target` unknown entity; empty `keys`; key `at` non-finite, `< 0`, `> duration_s` or not strictly increasing; non-finite key `value` component; duplicate `(target, property)` track; `entities.<id>.animator.clip` unknown clip; `entities.<id>.animator.speed` non-finite or outside 0.01..=20. Types are strict: `animations`, clips, tracks, keys and the animator must be JSON objects (arrays are rejected), and unknown fields or unknown `property`/`easing` strings are errors (`E000` on import, `C_DESERIALIZE` for `set` values).

## Model assets (`Entity.model`)
An entity may render a glTF 2.0 asset (`.glb` or `.gltf`; its default scene mesh hierarchy, with glTF PBR factors unless overridden) in addition to, or instead of, a primitive `mesh`.

- `Entity.model` (optional): `{"path":"assets/models/nx/pump_station.glb","material":"<existing material id>","cast_shadow":true}`.
  - `path` (required): project-relative asset path — non-empty, max 240 bytes, forward slashes only; no backslash, colon, leading slash or drive letter; starts with `assets/`; no empty, `.` or `..` segments; ends with `.glb` or `.gltf` (case-insensitive). Example: `assets/models/nx/pump_station.glb`.
  - `material` (optional): references an existing `materials.<id>` and overrides the material of all model primitives (including its pattern/unlit); omit it to use the glTF PBR factors. A missing material is `E004`.
  - `cast_shadow` (default `true`): same convention as `mesh.cast_shadow`; omitted from JSON when true.
  - `Entity.transform` is the parent transform of the imported scene (glTF metres map 1:1 to scene units); `hidden` hides the model too. An entity may have both `mesh` and `model` (both render).
- Validation: invalid `model.path` → `E013` at `entities.<id>.model.path`; unknown `model.material` → `E004` at `entities.<id>.model.material`; wrong types or unknown fields (e.g. `model: []`) → `E000` on import / `C_DESERIALIZE` via `set`. File existence/parse is checked by the renderer, not by scene validation: a missing or invalid file fails the render with an error naming the entity and path (e.g. `entity <id> failed to load model asset <path>: ...`) and produces no frames, so reference only real project assets.
- Editing with `set`:
  - `{"op":"set","path":"entities.<id>.model","value":{"path":"assets/models/nx/pump_station.glb","material":"steel","cast_shadow":true}}` replaces/creates the whole model object; `value:null` removes it.
  - Sub-paths `entities.<id>.model.path`, `.material` (value, or `null` to clear it), `.cast_shadow`; if `model` is absent, a sub-path materialises `{path:"", cast_shadow:true}` first and stays invalid (`E013` at `.path`) until a valid `path` is set.
  - `spawn` accepts an optional `model` object in `entity`; there is no separate model op.

## Material image textures (`Material`)
`Material` has five optional image-map path fields, all `Option<String>` (omitted from JSON when unset; default: none). They reference standalone project image files directly — no glTF wrapper — using the same asset-path rules as `model.path`:

- `base_color_texture` — sRGB; multiplied by `base_color`.
- `metallic_roughness_texture` — linear; `G` = roughness, `B` = metallic (for two-channel images, `R` = roughness and `G` = metallic, Bevy convention).
- `normal_texture` — linear tangent-space normal map; needs mesh tangents (built-in primitives get best-effort generated tangents).
- `occlusion_texture` — linear; `R` = ambient occlusion.
- `emissive_texture` — sRGB; multiplied by `emissive` (an `emissive` factor of `[0, 0, 0]` emits no light).

- Path rules: project-relative, non-empty, max 240 bytes, forward slashes only; no backslash, colon, leading slash or drive letter; starts with `assets/`; no empty, `.` or `..` segments; ends with `.png`, `.jpg` or `.jpeg` (case-insensitive). Example: `assets/textures/nx/twin_telemetry_screen.png`.
- Validation: an invalid texture path is `E013` at `materials.<id>.<field>` (e.g. `materials.telemetry_board.base_color_texture`). `pattern` and `base_color_texture` are mutually exclusive (both occupy the base-colour texture slot): a material with both fails `E008` at `materials.<id>.base_color_texture`, regardless of which field was edited last, and removing either resolves it. A syntactically valid path whose file is missing or corrupt is a renderer preflight error naming the material, field and path (no frames); scene validation stays pure data validation, so reference only real project assets.
- Editing with `set` (there is no dedicated texture op, and `set_material` does not take texture fields):
  - `{"op":"set","path":"materials.<id>.base_color_texture","value":"assets/textures/nx/twin_telemetry_screen.png"}` sets/replaces a texture; `value:null` clears it (the field is omitted from JSON again). Any of the five fields works the same way, e.g. `{"op":"set","path":"materials.<id>.emissive_texture","value":"assets/textures/nx/twin_telemetry_screen.png"}`.
  - Optional scalar fields can be created by `set`: a leaf path such as `materials.<id>.normal_texture` works even when the material did not have that field yet. `{"op":"set","path":"materials","value":{...}}` can also replace the whole material map.
  - Strict JSON typing applies: `value` is a string or `null` only; other types → `C_DESERIALIZE`.

## Telemetry channels and material bindings (`Scene.telemetry` and `Scene.bindings`)
Scenes may carry deterministic time-series channels and bindings that drive material properties during the **runtime preview** only. Static renders (and thumbnails) always use the authored materials. A scene with a non-empty `telemetry` or `bindings` map is runtime-previewable even without `runtime`, `motion`, an `animator` or `animations`; sample times still come from the scene's runtime settings (default 8 fps, 2.0 s, loop true). There are no live/network feeds or external data sources in this increment — the samples stored in the scene are the only telemetry data.

- `Scene.telemetry` is a map `channel_id -> TelemetryChannel` (optional, default `{}`; omitted from JSON when empty). `Scene.bindings` is a map `binding_id -> TelemetryBinding` (same). Keys are ids such as `bearing_temp` and `bearing_sensor`.
  - `TelemetryChannel`: `{"unit":"C","interpolation":"linear|step","samples":[{"t":0.0,"v":40.0},{"t":2.0,"v":40.0}]}`. `unit` is an optional string of at most 32 bytes; `samples` is required and non-empty (1..=4096 entries); `interpolation` defaults to `linear` and is `linear` or `step` (`step` holds the previous sample's value until the next sample). Each sample is `{"t": <finite, >= 0>, "v": <finite>}` and `t` must be strictly increasing; `t` may start later than 0. Values clamp to the first/last sample outside the sample span: before the first sample the first value is held and after the last sample the last value is held, so sampling at `t = 0` clamps to the first sample when the channel starts later.
  - `TelemetryBinding`: `{"channel":"<existing channel id>","target":"material.base_color|material.emissive|material.metallic|material.roughness","material":"<existing material id>","input":[<min>,<max>],"from":[...],"to":[...]}`. `channel` must exist in `telemetry`; `material` must exist in `materials`; `target` is one of the four strings above. `input` is a finite `[min, max]` pair with `min < max`. `from` and `to` are float arrays whose length must equal the target arity — `material.base_color` 4, `material.emissive` 3, `material.metallic` 1, `material.roughness` 1 — with finite components in the same ranges as authored Material fields: base_color components 0..=1, emissive components >= 0, metallic 0..=1, roughness (0, 1].
  - Mapping at sample time `t`: `v = channel.value_at(t)`, `k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)`, `value = from + (to - from) * k` component-wise. No binding evaluates at authored values unless `from` equals them; at `t = 0`, bindings whose `from` matches the authored values leave the authored look unchanged. Later bindings for the same material+property win. Telemetry drives only these material fields — no entity transforms, lights or text — and glTF-owned materials are not bindable.
- Validation: invalid telemetry/binding data is rejected with `E014` (the whole batch rolls back atomically), with precise paths: `telemetry.<id>.samples[<i>].t`, `telemetry.<id>.samples`, `bindings.<id>.channel`, `bindings.<id>.material`, `bindings.<id>.target`, `bindings.<id>.input`, `bindings.<id>.from`, `bindings.<id>.to`. Empty `samples`, non-finite/negative or non-increasing `t`, non-finite `v`, `unit` over 32 bytes, unknown `channel`/`material`/`target`, bad `input`, wrong `from`/`to` arity or out-of-range values all fail with `E014`. Types are strict: both maps, channels, samples and bindings must be JSON objects (arrays are rejected), and unknown fields or unknown `interpolation`/`target` strings are errors (`E000` on import, `C_DESERIALIZE` for `set` values).
- Editing with `set` (there is no telemetry op; `set_material` and `spawn` are unchanged):
  - `{"op":"set","path":"telemetry","value":{...}}` replaces the whole channel map and is the way to add new channels (also works when the scene had no `telemetry` yet; absent top-level maps materialize as empty for whole-map set); `value:{}` or `value:null` clears it. `set bindings` works the same way for the whole binding map.
  - Existing channel: `set telemetry.<existing_channel>` (whole channel object) and sub-paths `.unit`, `.interpolation`, `.samples` (whole array), `.samples[N]` (whole sample object), `.samples[N].t`, `.samples[N].v`. Existing binding: `set bindings.<existing_binding>` (whole binding object) and sub-paths `.channel`, `.target`, `.material`, `.input` (whole array), `.input[0]`, `.input[1]`, `.from` (whole array), `.from[N]`, `.to` (whole array), `.to[N]`.
  - `set telemetry.<new_channel>` or `set bindings.<new_binding>` does **not** create an entry and fails with `C_PATH_NOT_FOUND` — add new channels/bindings by replacing the whole map (`set` never creates map entries).
  - Telemetry and bindings are applied only in runtime preview frames (Play/Step/scrub); static renders keep authored materials. Diff flags `telemetry_changed` / `bindings_changed` report map edits.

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
            failure. Put all ops for the request in one call. Property animation clips \
            (`Scene.animations`) and per-entity animators (`Entity.animator`) are edited with the \
            `set` op; the system prompt documents the fields, value ranges, easing semantics, \
            `set` paths and E012 validation. glTF/GLB model assets (`Entity.model`) are set \
            through the `set` op too (whole object, null to remove, or .path/.material/.cast_shadow \
            sub-paths) and `spawn` accepts a `model` object; the system prompt documents the \
            assets/... path rules, optional scene material override, cast_shadow default true, \
            E013 invalid path and E004 missing material, and renderer load errors for missing files. \
            Scene material image textures (`Material`: base_color_texture, \
            metallic_roughness_texture, normal_texture, occlusion_texture, emissive_texture) \
            are also edited only through `set`: path `materials.<id>.<field>` with value = an \
            assets/... image path string or null to clear (optional scalar fields can be created \
            directly); there is no new op and `set_material` does not take them. The system \
            prompt documents the assets/... path rules (.png/.jpg/.jpeg, max 240 bytes), E013 \
            invalid path, the `pattern` + `base_color_texture` conflict E008 at \
            `materials.<id>.base_color_texture`, sRGB/linear and channel semantics, and that \
            `emissive_texture` is multiplied by `emissive`. Telemetry channels \
            (`Scene.telemetry`) and material bindings (`Scene.bindings`) are also edited only \
            through `set`: path \"telemetry\" / \"bindings\" replaces the whole map (the way to \
            add channels or bindings; {} or null clears it), existing entries can be edited \
            whole or by sub-path (channel .unit/.interpolation/.samples[/N/.t/.v]; binding \
            .channel/.target/.material/.input[/0|1]/.from[/N]/.to[/N]), and setting a new \
            entry id fails with C_PATH_NOT_FOUND. The system prompt documents TelemetryChannel \
            (unit <= 32 bytes, non-empty samples 1..=4096 with finite t >= 0 strictly increasing \
            and finite v, interpolation linear default | step), TelemetryBinding (existing \
            channel and material, target material.base_color arity 4 | material.emissive 3 | \
            material.metallic 1 | material.roughness 1, finite input [min,max] with min < max, \
            from/to arity and Material ranges, clamp/lerp mapping), E014 validation paths, \
            runtime-preview-only application and t=0 first-sample clamping."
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
                    "description": "Ordered command objects applied atomically. Each object is tagged by \"op\": spawn, delete, set, set_transform, set_light, set_material or rename. Property animations and animators use `set` (no dedicated op): path \"animations\" replaces the whole clip map (the way to add clips), \"animations.<existing_clip>[...]\" edits an existing clip/sub-path, and \"entities.<id>.animator\" (object or null) or its .clip/.speed/.loop sub-paths edits an animator; see the system prompt for fields, ranges, easing and E012 rules. Model assets also use `set`: \"entities.<id>.model\" sets the whole object or null to remove it, its .path/.material/.cast_shadow sub-paths edit fields, and `spawn` accepts a model object; see the system prompt for assets/... path rules, material override, cast_shadow and E013/E004 rules. Material image textures also use `set` (no dedicated op; `set_material` does not take them): \"materials.<id>.base_color_texture\" and the other four fields accept an assets/... path string or null to clear it; see the system prompt for .png/.jpg/.jpeg path rules, E013 invalid path, E008 pattern + base_color_texture conflict, color-space/channel semantics and emissive multiplication. Telemetry channels and material bindings also use `set` (no dedicated op): \"telemetry\" and \"bindings\" replace the whole map (the way to add entries; {} or null clears it), existing entries are edited whole or by sub-path (telemetry.<existing_channel> .unit/.interpolation/.samples[/N/.t/.v]; bindings.<existing_binding> .channel/.target/.material/.input[/0|1]/.from[/N]/.to[/N]), and setting a new entry id fails with C_PATH_NOT_FOUND; see the system prompt for sample ordering, interpolation, target arities/ranges, input/from/to mapping, E014 paths and runtime-preview-only application. Field shapes are listed in the system prompt.",
                    "items": {
                        "type": "object",
                        "description": "One command object tagged by \"op\". `set` example for animation: {\"op\":\"set\",\"path\":\"animations.<existing_clip>.tracks.0.keys.0.easing\",\"value\":\"smooth\"}; to add a new clip use {\"op\":\"set\",\"path\":\"animations\",\"value\":{\"<new_clip>\":{...}}} (whole map replacement). `set` example for a model asset: {\"op\":\"set\",\"path\":\"entities.<id>.model\",\"value\":{\"path\":\"assets/models/nx/pump_station.glb\",\"material\":\"steel\",\"cast_shadow\":true}}; value:null removes the model. `set` example for a material texture: {\"op\":\"set\",\"path\":\"materials.<id>.base_color_texture\",\"value\":\"assets/textures/nx/twin_telemetry_screen.png\"}; value:null clears the texture. `set` example for telemetry: {\"op\":\"set\",\"path\":\"telemetry\",\"value\":{\"bearing_temp\":{\"unit\":\"C\",\"interpolation\":\"linear\",\"samples\":[{\"t\":0.0,\"v\":40.0},{\"t\":2.0,\"v\":40.0}]}}}; value:{} or null clears the map; add channels via whole-map replacement, and set bindings the same way with paths bindings.<existing_binding>.input.0 or bindings.<existing_binding>.from.0 for sub-paths."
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
    let animation_ids = scene.animations.keys().cloned().collect::<Vec<_>>().join(", ");
    let animation_ids = if animation_ids.is_empty() { "(none)".to_string() } else { animation_ids };
    let telemetry_ids = scene.telemetry.keys().cloned().collect::<Vec<_>>().join(", ");
    let telemetry_ids = if telemetry_ids.is_empty() { "(none)".to_string() } else { telemetry_ids };
    let binding_ids = scene.bindings.keys().cloned().collect::<Vec<_>>().join(", ");
    let binding_ids = if binding_ids.is_empty() { "(none)".to_string() } else { binding_ids };
    SYSTEM_PROMPT_TEMPLATE
        .replace("@@REVISION@@", &scene.revision.to_string())
        .replace("@@GENERATION@@", &generation.to_string())
        .replace("@@ENTITY_IDS@@", &entity_ids)
        .replace("@@MATERIAL_IDS@@", &material_ids)
        .replace("@@ANIMATION_IDS@@", &animation_ids)
        .replace("@@TELEMETRY_IDS@@", &telemetry_ids)
        .replace("@@BINDING_IDS@@", &binding_ids)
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
    if diff.runtime_changed {
        parts.push("runtime 变化".to_string());
    }
    if diff.animations_changed {
        parts.push("animations 变化".to_string());
    }
    if diff.telemetry_changed {
        parts.push("telemetry 变化".to_string());
    }
    if diff.bindings_changed {
        parts.push("bindings 变化".to_string());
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
    fn system_prompt_documents_property_animations_animators_set_usage_and_e012() {
        let prompt = build_system_prompt(&scene(), 0);
        // The scene has no clips yet, but the LLM still learns the fields and edit rules.
        assert!(prompt.contains("animation clip ids: (none)"));
        for needle in [
            "Scene.animations",
            "Entity.animator",
            "duration_s",
            "0.1..=600",
            "tracks",
            "transform.translation|transform.rotation_euler_deg|transform.scale",
            "strictly increasing",
            "absolute channel value",
            "smoothstep",
            "`linear` = lerp",
            "`step` = hold this key's value until the next key",
            "`smooth` = smoothstep",
            "at most one track per `(target, property)` pair",
            "0.01..=20",
            "clip.loop && animator.loop",
            "replaces the whole clip map",
            "value:{}",
            "C_PATH_NOT_FOUND",
            "`animations.<existing_clip>` (whole clip object)",
            "animations.<existing_clip>.tracks.N.keys.M.easing",
            "`entities.<id>.animator`",
            "value:null",
            "materialise a default animator (`clip: \"\"`)",
            "C_DESERIALIZE",
            "E012",
            "arrays are rejected",
        ] {
            assert!(prompt.contains(needle), "prompt is missing `{needle}`");
        }
    }

    #[test]
    fn system_prompt_embeds_animation_clip_ids_and_animator_bindings_from_scene() {
        let scene = Scene::from_json_str(include_str!("../../../demos/scenes/animation-showcase.json"))
            .expect("embedded animation-showcase scene is valid");
        let prompt = build_system_prompt(&scene, 0);
        assert!(prompt.contains("animation clip ids: bounce, float, orbit, pulse, wobble"));
        assert!(prompt.contains("\"animations\""));
        assert!(prompt.contains("\"animator\""));
        assert!(prompt.contains("\"clip\": \"bounce\""));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_documents_model_assets_path_rules_set_usage_and_errors() {
        let prompt = build_system_prompt(&scene(), 0);
        for needle in [
            "Model assets (`Entity.model`)",
            "glTF 2.0 asset",
            "assets/models/nx/pump_station.glb",
            "max 240 bytes",
            "forward slashes only",
            "no backslash, colon, leading slash or drive letter",
            "starts with `assets/`",
            "no empty, `.` or `..` segments",
            "ends with `.glb` or `.gltf` (case-insensitive)",
            "`material` (optional)",
            "existing `materials.<id>`",
            "glTF PBR factors",
            "`cast_shadow` (default `true`)",
            "omitted from JSON when true",
            "`Entity.transform` is the parent transform",
            "`hidden` hides the model too",
            "both `mesh` and `model`",
            "`E013` at `entities.<id>.model.path`",
            "`E004` at `entities.<id>.model.material`",
            "`E000` on import / `C_DESERIALIZE` via `set`",
            "`model: []`",
            "failed to load model asset",
            "produces no frames",
            "`entities.<id>.model`",
            "`value:null` removes it",
            "`entities.<id>.model.path`",
            "`.material` (value, or `null` to clear it)",
            "`.cast_shadow`",
            "materialises `{path:\"\", cast_shadow:true}`",
            "`spawn` accepts an optional `model` object",
            "no separate model op",
        ] {
            assert!(prompt.contains(needle), "prompt is missing `{needle}`");
        }
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_embeds_model_entities_from_scene() {
        let mut value: Value = serde_json::from_str(MINIMAL_SCENE_JSON).expect("minimal scene JSON");
        value["entities"]["hero_cube"]["model"] = json!({
            "path": "assets/models/nx/pump_station.glb",
            "material": "red_metal"
        });
        let scene = Scene::from_json_str(&value.to_string()).expect("scene with a model entity is valid");
        let prompt = build_system_prompt(&scene, 0);
        assert!(prompt.contains("\"model\""));
        assert!(prompt.contains("\"path\": \"assets/models/nx/pump_station.glb\""));
        let material_line = prompt.lines().find(|line| line.starts_with("- material ids:")).expect("material ids line");
        assert!(material_line.contains("red_metal"), "scene material ids include red_metal: {material_line}");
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
        let mut runtime_and_animations = SceneDiff::default();
        runtime_and_animations.runtime_changed = true;
        runtime_and_animations.animations_changed = true;
        assert_eq!(diff_brief(&runtime_and_animations), "runtime 变化，animations 变化");
        let mut telemetry = SceneDiff::default();
        telemetry.telemetry_changed = true;
        assert_eq!(diff_brief(&telemetry), "telemetry 变化");
        let mut bindings = SceneDiff::default();
        bindings.bindings_changed = true;
        assert_eq!(diff_brief(&bindings), "bindings 变化");
        let mut all = SceneDiff::default();
        all.animations_changed = true;
        all.telemetry_changed = true;
        all.bindings_changed = true;
        assert_eq!(diff_brief(&all), "animations 变化，telemetry 变化，bindings 变化");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("暖光暖光暖光", 3), "暖光…");
    }

    #[test]
    fn apply_tool_schema_documents_animation_set_editing() {
        let tool = apply_tool_spec();
        let ops = &tool.parameters["properties"]["ops"];
        let ops_description = ops["description"].as_str().expect("ops description");
        let item_description = ops["items"]["description"].as_str().expect("ops item description");
        assert!(tool.description.contains("Property animation clips"));
        assert!(tool.description.contains("Entity.animator"));
        assert!(tool.description.contains("`set` op"));
        assert!(tool.description.contains("E012"));
        assert!(ops_description.contains("Property animations and animators use `set`"));
        assert!(ops_description.contains("path \"animations\" replaces the whole clip map"));
        assert!(ops_description.contains("animations.<existing_clip>"));
        assert!(ops_description.contains("entities.<id>.animator"));
        assert!(ops_description.contains("object or null"));
        assert!(ops_description.contains("E012"));
        assert!(item_description.contains("to add a new clip"));
        assert!(item_description.contains("whole map replacement"));
        // The shape contract stays loose per op; the prompt owns the field rules.
        assert_eq!(ops["items"]["type"], "object");
    }

    #[test]
    fn apply_tool_schema_documents_model_asset_set_editing() {
        let tool = apply_tool_spec();
        let ops = &tool.parameters["properties"]["ops"];
        let ops_description = ops["description"].as_str().expect("ops description");
        let item_description = ops["items"]["description"].as_str().expect("ops item description");
        for needle in [
            "glTF/GLB model assets (`Entity.model`)",
            "assets/... path rules",
            "scene material override",
            "cast_shadow default true",
            "E013",
            "E004",
            "renderer load errors for missing files",
            "`spawn` accepts a `model` object",
        ] {
            assert!(tool.description.contains(needle), "tool description is missing `{needle}`");
        }
        assert!(ops_description.contains("Model assets also use `set`"));
        assert!(ops_description.contains("\"entities.<id>.model\" sets the whole object or null"));
        assert!(ops_description.contains(".path/.material/.cast_shadow sub-paths"));
        assert!(ops_description.contains("`spawn` accepts a model object"));
        assert!(ops_description.contains("E013/E004"));
        assert!(item_description.contains("`set` example for a model asset"));
        assert!(item_description.contains("\"path\":\"entities.<id>.model\""));
        assert!(item_description.contains("\"path\":\"assets/models/nx/pump_station.glb\""));
        assert!(item_description.contains("value:null removes the model"));
        assert_eq!(ops["items"]["type"], "object");
    }

    #[test]
    fn system_prompt_documents_material_image_textures_path_rules_semantics_and_errors() {
        let prompt = build_system_prompt(&scene(), 0);
        for needle in [
            "Material image textures (`Material`)",
            "all `Option<String>`",
            "omitted from JSON when unset",
            "`base_color_texture`",
            "`metallic_roughness_texture`",
            "`normal_texture`",
            "`occlusion_texture`",
            "`emissive_texture`",
            "assets/textures/nx/twin_telemetry_screen.png",
            "project-relative, non-empty, max 240 bytes, forward slashes only",
            "no backslash, colon, leading slash or drive letter",
            "starts with `assets/`",
            "no empty, `.` or `..` segments",
            "ends with `.png`, `.jpg` or `.jpeg` (case-insensitive)",
            "`E013` at `materials.<id>.<field>`",
            "`pattern` and `base_color_texture` are mutually exclusive",
            "`E008` at `materials.<id>.base_color_texture`",
            "regardless of which field was edited last",
            "removing either resolves it",
            "renderer preflight error naming the material, field and path",
            "scene validation stays pure data validation",
            "`base_color_texture` — sRGB; multiplied by `base_color`",
            "`metallic_roughness_texture` — linear; `G` = roughness, `B` = metallic",
            "two-channel images, `R` = roughness and `G` = metallic, Bevy convention",
            "`normal_texture` — linear tangent-space normal map; needs mesh tangents",
            "`occlusion_texture` — linear; `R` = ambient occlusion",
            "`emissive_texture` — sRGB; multiplied by `emissive`",
            "an `emissive` factor of `[0, 0, 0]` emits no light",
            "there is no dedicated texture op",
            "`set_material` does not take texture fields",
            "`{\"op\":\"set\",\"path\":\"materials.<id>.base_color_texture\",\"value\":\"assets/textures/nx/twin_telemetry_screen.png\"}` sets/replaces a texture",
            "`value:null` clears it",
            "Optional scalar fields can be created by `set`",
            "works even when the material did not have that field yet",
            "`{\"op\":\"set\",\"path\":\"materials\",\"value\":{...}}` can also replace the whole material map",
            "Strict JSON typing applies: `value` is a string or `null` only; other types → `C_DESERIALIZE`",
        ] {
            assert!(prompt.contains(needle), "prompt is missing `{needle}`");
        }
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn apply_tool_schema_documents_material_texture_set_editing() {
        let tool = apply_tool_spec();
        let ops = &tool.parameters["properties"]["ops"];
        let ops_description = ops["description"].as_str().expect("ops description");
        let item_description = ops["items"]["description"].as_str().expect("ops item description");
        for needle in [
            "Scene material image textures (`Material`",
            "base_color_texture",
            "metallic_roughness_texture",
            "normal_texture",
            "occlusion_texture",
            "emissive_texture",
            "assets/... image path string or null to clear",
            "optional scalar fields can be created directly",
            "there is no new op",
            "`set_material` does not take them",
            "assets/... path rules (.png/.jpg/.jpeg, max 240 bytes)",
            "E013 invalid path",
            "`pattern` + `base_color_texture` conflict E008",
            "`materials.<id>.base_color_texture`",
            "sRGB/linear and channel semantics",
            "`emissive_texture` is multiplied by `emissive`",
        ] {
            assert!(tool.description.contains(needle), "tool description is missing `{needle}`");
        }
        for needle in [
            "Material image textures also use `set`",
            "no dedicated op; `set_material` does not take them",
            "\"materials.<id>.base_color_texture\"",
            "assets/... path string or null to clear it",
            ".png/.jpg/.jpeg path rules",
            "E013 invalid path",
            "E008 pattern + base_color_texture conflict",
            "color-space/channel semantics",
            "emissive multiplication",
        ] {
            assert!(ops_description.contains(needle), "ops description is missing `{needle}`");
        }
        assert!(item_description.contains("`set` example for a material texture"));
        assert!(item_description.contains("\"path\":\"materials.<id>.base_color_texture\""));
        assert!(item_description.contains("\"value\":\"assets/textures/nx/twin_telemetry_screen.png\""));
        assert!(item_description.contains("value:null clears the texture"));
        assert_eq!(ops["items"]["type"], "object");
    }

    #[test]
    fn system_prompt_embeds_material_textures_from_scene() {
        let mut value: Value = serde_json::from_str(MINIMAL_SCENE_JSON).expect("minimal scene JSON");
        value["materials"]["ground"]["base_color_texture"] =
            json!("assets/textures/nx/ground_deck.png");
        value["materials"]["ground"]["emissive_texture"] =
            json!("assets/textures/nx/ground_glow.png");
        let scene =
            Scene::from_json_str(&value.to_string()).expect("scene with material textures is valid");
        let prompt = build_system_prompt(&scene, 0);
        assert!(prompt.contains("\"base_color_texture\": \"assets/textures/nx/ground_deck.png\""));
        assert!(prompt.contains("\"emissive_texture\": \"assets/textures/nx/ground_glow.png\""));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_documents_telemetry_channels_bindings_mapping_and_e014() {
        let prompt = build_system_prompt(&scene(), 0);
        // The scene has no telemetry yet, but the LLM still learns the schema and edit rules.
        assert!(prompt.contains("telemetry channel ids: (none)"));
        assert!(prompt.contains("binding ids: (none)"));
        for needle in [
            "Telemetry channels and material bindings (`Scene.telemetry` and `Scene.bindings`)",
            "deterministic time-series channels",
            "runtime preview** only",
            "Static renders (and thumbnails) always use the authored materials",
            "non-empty `telemetry` or `bindings` map is runtime-previewable",
            "default 8 fps, 2.0 s, loop true",
            "no live/network feeds",
            "`Scene.telemetry` is a map `channel_id -> TelemetryChannel`",
            "`Scene.bindings` is a map `binding_id -> TelemetryBinding`",
            "omitted from JSON when empty",
            "optional string of at most 32 bytes",
            "non-empty (1..=4096 entries)",
            "`interpolation` defaults to `linear` and is `linear` or `step`",
            "`step` holds the previous sample's value until the next sample",
            "`t` must be strictly increasing",
            "`t` may start later than 0",
            "before the first sample the first value is held",
            "sampling at `t = 0` clamps to the first sample",
            "`channel` must exist in `telemetry`",
            "`material` must exist in `materials`",
            "\"target\":\"material.base_color|material.emissive|material.metallic|material.roughness\"",
            "`target` is one of the four strings above",
            "`input` is a finite `[min, max]` pair with `min < max`",
            "`material.base_color` 4, `material.emissive` 3, `material.metallic` 1, `material.roughness` 1",
            "base_color components 0..=1, emissive components >= 0, metallic 0..=1, roughness (0, 1]",
            "`v = channel.value_at(t)`",
            "`k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)`",
            "`value = from + (to - from) * k` component-wise",
            "No binding evaluates at authored values unless `from` equals them",
            "at `t = 0`, bindings whose `from` matches the authored values leave the authored look unchanged",
            "Later bindings for the same material+property win",
            "no entity transforms, lights or text",
            "glTF-owned materials are not bindable",
            "invalid telemetry/binding data is rejected with `E014`",
            "`telemetry.<id>.samples[<i>].t`",
            "`telemetry.<id>.samples`",
            "`bindings.<id>.channel`",
            "`bindings.<id>.material`",
            "`bindings.<id>.target`",
            "`bindings.<id>.input`",
            "`bindings.<id>.from`",
            "`bindings.<id>.to`",
            "Empty `samples`",
            "non-finite/negative or non-increasing `t`",
            "`unit` over 32 bytes",
            "arrays are rejected",
            "`E000` on import, `C_DESERIALIZE` for `set` values",
            "`{\"op\":\"set\",\"path\":\"telemetry\",\"value\":{...}}` replaces the whole channel map",
            "absent top-level maps materialize as empty for whole-map set",
            "`value:{}` or `value:null` clears it",
            "`set bindings` works the same way for the whole binding map",
            "`set telemetry.<existing_channel>` (whole channel object)",
            "`.samples[N].t`, `.samples[N].v`",
            "`set bindings.<existing_binding>` (whole binding object)",
            "`.input[0]`, `.input[1]`",
            "`.from[N]`",
            "`.to[N]`",
            "`set telemetry.<new_channel>` or `set bindings.<new_binding>` does **not** create an entry and fails with `C_PATH_NOT_FOUND`",
            "Telemetry and bindings are applied only in runtime preview frames (Play/Step/scrub)",
            "Diff flags `telemetry_changed` / `bindings_changed` report map edits",
        ] {
            assert!(prompt.contains(needle), "prompt is missing `{needle}`");
        }
        assert!(prompt.contains("`telemetry` channels and `bindings` must satisfy the telemetry-binding rules below"));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn system_prompt_embeds_telemetry_channels_and_bindings_from_scene() {
        let mut value: Value = serde_json::from_str(MINIMAL_SCENE_JSON).expect("minimal scene JSON");
        value["telemetry"] = json!({
            "bearing_temp": {
                "unit": "C",
                "interpolation": "linear",
                "samples": [
                    {"t": 0.0, "v": 40.0},
                    {"t": 0.9, "v": 86.0},
                    {"t": 2.0, "v": 40.0}
                ]
            },
            "valve_state": {
                "unit": "bool",
                "interpolation": "step",
                "samples": [{"t": 0.0, "v": 0.0}, {"t": 1.55, "v": 1.0}]
            }
        });
        value["bindings"] = json!({
            "bearing_sensor": {
                "channel": "bearing_temp",
                "target": "material.base_color",
                "material": "ground",
                "input": [40.0, 90.0],
                "from": [0.22, 0.24, 0.22, 1.0],
                "to": [1.0, 0.18, 0.06, 1.0]
            },
            "board_alert": {
                "channel": "bearing_temp",
                "target": "material.emissive",
                "material": "red_metal",
                "input": [40.0, 90.0],
                "from": [0.0, 0.0, 0.0],
                "to": [1.0, 0.15, 0.08]
            }
        });
        let scene = Scene::from_json_str(&value.to_string())
            .expect("scene with telemetry channels and bindings is valid");
        let prompt = build_system_prompt(&scene, 0);
        assert!(prompt.contains("telemetry channel ids: bearing_temp, valve_state"));
        assert!(prompt.contains("binding ids: bearing_sensor, board_alert"));
        assert!(prompt.contains("\"telemetry\": {"));
        assert!(prompt.contains("\"bindings\": {"));
        assert!(prompt.contains("\"interpolation\": \"step\""));
        assert!(prompt.contains("\"channel\": \"bearing_temp\""));
        assert!(prompt.contains("\"target\": \"material.base_color\""));
        assert!(prompt.contains("\"input\": ["));
        assert!(!prompt.contains("telemetry channel ids: (none)"));
        assert!(!prompt.contains("binding ids: (none)"));
        assert!(!prompt.contains("@@"), "template placeholders must all be substituted");
    }

    #[test]
    fn apply_tool_schema_documents_telemetry_and_bindings_set_editing() {
        let tool = apply_tool_spec();
        let ops = &tool.parameters["properties"]["ops"];
        let ops_description = ops["description"].as_str().expect("ops description");
        let item_description = ops["items"]["description"].as_str().expect("ops item description");
        for needle in [
            "Telemetry channels (`Scene.telemetry`) and material bindings (`Scene.bindings`)",
            "also edited only through `set`",
            "path \"telemetry\" / \"bindings\" replaces the whole map",
            "the way to add channels or bindings; {} or null clears it",
            "C_PATH_NOT_FOUND",
            "TelemetryChannel (unit <= 32 bytes, non-empty samples 1..=4096 with finite t >= 0 strictly increasing and finite v, interpolation linear default | step)",
            "TelemetryBinding (existing channel and material, target material.base_color arity 4 | material.emissive 3 | material.metallic 1 | material.roughness 1",
            "finite input [min,max] with min < max",
            "from/to arity and Material ranges",
            "clamp/lerp mapping",
            "E014 validation paths",
            "runtime-preview-only application and t=0 first-sample clamping",
        ] {
            assert!(tool.description.contains(needle), "tool description is missing `{needle}`");
        }
        for needle in [
            "Telemetry channels and material bindings also use `set` (no dedicated op)",
            "\"telemetry\" and \"bindings\" replace the whole map",
            "the way to add entries; {} or null clears it",
            "setting a new entry id fails with C_PATH_NOT_FOUND",
            "telemetry.<existing_channel> .unit/.interpolation/.samples[/N/.t/.v]",
            "bindings.<existing_binding> .channel/.target/.material/.input[/0|1]/.from[/N]/.to[/N]",
            "sample ordering, interpolation, target arities/ranges, input/from/to mapping, E014 paths and runtime-preview-only application",
        ] {
            assert!(ops_description.contains(needle), "ops description is missing `{needle}`");
        }
        for needle in [
            "`set` example for telemetry",
            "\"path\":\"telemetry\"",
            "\"bearing_temp\"",
            "value:{} or null clears the map",
            "bindings.<existing_binding>.input.0",
            "bindings.<existing_binding>.from.0",
        ] {
            assert!(item_description.contains(needle), "ops item description is missing `{needle}`");
        }
        assert_eq!(ops["items"]["type"], "object");
    }
}
