# RFC-0012: Telemetry channels and material bindings

- Status: accepted, implemented (2026-12-20)
- Relates to: [RFC-0006](0006-runtime-preview.md), [RFC-0008](0008-property-animation.md),
  [DIGITAL_TWIN](../design/DIGITAL_TWIN.md)

## 1. Goal

Make the baked runtime preview **data-driven**, so digital-twin scenes can carry time-series
telemetry and map it to material state (alert colours, glowing indicators, dials made from emissive
shapes) without hand-writing animation keys. This is the first telemetry increment: channels,
bindings, deterministic sampling, renderer application, prompt/mock/Studio visibility and a
digital-twin demo. Live external feeds / streaming / historical playback UI stay future work.

## 2. Data (additive, optional, top-level maps)

```json
"telemetry": {
  "bearing_temp": {
    "unit": "C",
    "interpolation": "linear",
    "samples": [
      {"t": 0.0, "v": 40.0},
      {"t": 0.9, "v": 86.0},
      {"t": 1.0, "v": 94.0},
      {"t": 2.0, "v": 40.0}
    ]
  },
  "valve_state": {
    "unit": "bool",
    "interpolation": "step",
    "samples": [{"t": 0.0, "v": 0.0}, {"t": 0.85, "v": 1.0}, {"t": 1.55, "v": 0.0}]
  }
},
"bindings": {
  "bearing_sensor": {
    "channel": "bearing_temp",
    "target": "material.base_color",
    "material": "sensor_cyan",
    "input": [40.0, 90.0],
    "from": [0.08, 0.86, 0.84, 1.0],
    "to": [1.0, 0.18, 0.06, 1.0]
  },
  "board_alert": {
    "channel": "bearing_temp",
    "target": "material.emissive",
    "material": "telemetry_board",
    "input": [40.0, 90.0],
    "from": [1.0, 1.0, 1.0],
    "to": [1.0, 0.15, 0.08]
  }
}
```

- Both maps default empty and are omitted when empty; old scenes unchanged. Keys are channel id
  (e.g. `bearing_temp`) and binding id (e.g. `bearing_sensor`).
- `TelemetryChannel`: optional `unit` string (≤32 bytes), `samples` non-empty (1..=4096), optional
  `interpolation` = `linear` (default) | `step`. Samples: `{t: f32, v: f32}` with finite `t >= 0`,
  strictly increasing `t`, finite `v`. `t` may start later than 0; values clamp to the first/last
  sample outside the sample span. `step` holds the previous sample's value until the next sample.
- `TelemetryBinding`: `channel` (must exist), `target` ∈ `material.base_color` | `material.emissive`
  | `material.metallic` | `material.roughness`, `material` (must exist in `scene.materials`),
  `input` = `[min, max]` finite with `min < max`, `from` and `to` float arrays whose length equals
  target arity (baseColor 4, emissive 3, metallic 1, roughness 1). `from`/`to` values are finite and
  must satisfy the same ranges as authored Material fields: baseColor components 0..=1, emissive
  components >= 0, metallic 0..=1, roughness (0, 1].
- Mapping: `k = clamp((v - input[0]) / (input[1] - input[0]), 0, 1)`;
  `value = from + (to - from) * k` component-wise. No binding evaluates at authored values unless
  `from` equals them.
- Validation error code: **`E014`** (`error_code::TELEMETRY`), with precise paths:
  `telemetry.<id>.samples[<i>].t`, `telemetry.<id>.samples`, `bindings.<id>.channel`,
  `bindings.<id>.material`, `bindings.<id>.target`, `bindings.<id>.input`, `bindings.<id>.from`,
  `bindings.<id>.to`. Unknown fields/types are rejected by strict JSON as usual.
- `supports_runtime_preview()` becomes `runtime.is_some() || has_motion() || has_animation() ||
  has_telemetry()`, where `has_telemetry = !telemetry.is_empty() || !bindings.is_empty()`; sample times
  still come from `runtime_settings()` (default 8 fps / 2 s if no `runtime`).
- Static renders always use authored materials; runtime/preview frames apply bindings at each sample
  time. At `t = 0`, bindings with matching `from` values leave the authored look unchanged.

## 3. Commands / set

- `set telemetry = {...}` replaces the whole channel map (adds/removes channels); `{}` clears it.
- Existing channel: `set telemetry.<id>` (whole channel object) and sub-paths: `.unit`,
  `.interpolation`, `.samples` (whole array), `.samples[N]`, `.samples[N].t`, `.samples[N].v`.
  `set telemetry.<new>` does **not** create a new entry (`C_PATH_NOT_FOUND`) — replace the whole
  `telemetry` map (same convention as `animations`).
- `set bindings = {...}` replaces the whole binding map; `{}` clears it. Existing binding:
  `set bindings.<id>` and sub-paths `.channel`, `.target`, `.material`, `.input`, `.input[0]`,
  `.input[1]`, `.from`, `.from[N]`, `.to`, `.to[N]`; new ids via the whole map only.
- Absent top-level fields materialize as empty maps for whole-map set; strict types (`null` for a
  whole map clears it; non-object → `C_DESERIALIZE`); final validation atomically rolls back
  `E014` with op attribution. Whole-map set / undo / redo / diff flags
  `telemetry_changed` / `bindings_changed` mirror `animations_changed`.
- No new typed operation: `set`/`set_material`/`spawn` existing semantics unchanged.

## 4. Renderer / runtime

- `Scene` exposes deterministic sampling helpers (used by renderer/tests):
  - `TelemetryChannel::value_at(t) -> Option<f32>` (before first → first; after last → last;
    linear/step as above; non-finite t → first value);
  - `Scene::telemetry_material_updates_at(t) -> Vec<(material_id, TelemetryTarget, Vec<f32>)>` in
    binding-id (BTreeMap) order; later bindings for the same material+property win.
- `render_scene_sequence` snapshots `NxMaterialHandles` (new resource inserted by `spawn_nx_scene`)
  after warm-up and applies updates to `Assets<StandardMaterial>` before each frame:
  `material.base_color` → `Color::srgba(...)`, `material.emissive` → `LinearRgba::rgb(...)`,
  `material.metallic`, `material.perceptual_roughness` (clamped ≥0.04 as elsewhere).
  Static `render_scene_to_png` does not apply telemetry.
- `supports_runtime_preview` change makes `/api/runtime` available for telemetry-only scenes; Studio
  runtime bar (Play/Pause/Step/scrub) works as before. Additive metadata not required; update the
  unavailable reason to mention telemetry where the string is frozen in server tests.
- Studio settings Runtime note adds read-only counts: telemetry channels / bindings (edited via
  JSON / LLM `set`, no dedicated telemetry editor in this increment).

## 5. Prompt / mock / demo

- LLM system prompt + `apply` tool description: document telemetry/bindings schema, sample ordering,
  interpolation, targets/arity, input/from/to mapping and E014, `set` whole-map/sub-path rules and
  that telemetry is only applied in runtime preview. Add focused prompt tests.
- Node mock: same validation (`E014` paths), whole-map/sub-path set, interpolation sampling helpers
  only if needed for summary, diff flags, and runtime availability including telemetry; smoke tests.
- `demos/scenes/digital-twin-showcase.json`: add `bearing_temp` (linear) and `valve_state` (step)
  channels + three bindings:
  - `bearing_sensor`: sensor_cyan → base_color (cyan → red) with rising bearing temperature;
  - `board_alert`: telemetry_board emissive (white → red) on the same channel;
  - `valve_alert`: sensor_amber base_color (amber → red) driven by the step `valve_state`.
  `from` values match authored material fields so frame 0 equals the static render; peak frames
  visibly change colors. Static screenshot stays visually authored; 20-frame runtime sequence and
  contact sheet are re-baked.
- New GPU test: bake the digital-twin sequence, assert frame 0 vs frame 10 differs, and frame 0
  matches the static render (telemetry `from` == authored); optional early-vs-peak metric in report.

## 6. Limits / future

- No live/network data feeds, polling, push, persistence of telemetry, interpolation curves beyond
  linear/step, unit conversion, thresholds/hysteresis, history chart, or telemetry-driven entity
  transforms/lights/text. No per-channel sample limits beyond 4096; no schema for external data
  source metadata. Only scene-level material bindings; glTF-owned materials are not bindable.
- Still a baked preview, not a real-time loop. Future: real-time telemetry source adapter, time
  range playback UI, entity/transform bindings, overlays/dashboards, alerts.
