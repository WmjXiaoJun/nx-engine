# RFC-0006: Baked runtime preview (Play / Pause / Step)

- Status: accepted for P2-1 (first runtime increment)
- Date: 2026-12-17
- Relates to: [DESIGN_V4](../design/DESIGN_V4.md) §3.1 (runtime loop), §3.2 (rendering), [RFC-0004](0004-studio-operable-api.md) (Studio API)
- Scope owner: engine runtime preview (Lead: nx_scene model/math), `nx_bevy_render`, `nx_studio_server`, `apps/studio`

## 1. Problem & honest scope

DESIGN_V4 P2-1 asks for a runtime loop: Play/Pause/Step over a scene. The engine today has no
continuous game loop, no fixed-step simulation, no physics/scripting/animation system, and Studio
is a request/response HTTP server whose renders are headless screenshots (~2.7 s per apply,
including process start and light warm-up). A real-time 60 fps viewport is **not** achievable with
that path.

This RFC freezes the **first, deliberately narrow** runtime increment: **baked motion preview**.

- Time-varying scene data is expressed declaratively with an optional `runtime` block and optional
  per-entity `motion` (spin and/or circular orbit).
- `nx_bevy_render` bakes a finite sequence of frames (one Bevy app, one screenshot per sample).
- Studio plays those frames with **Play / Pause / Step / Reset** and can edit `motion` / `runtime`.

It is **not** a fixed-step game simulation, not real-time rendering, not a physics/animation
system, and not input/gameplay. UI and docs must label it "RUNTIME PREVIEW · baked frames" rather
than implying a live 60 fps loop.

## 2. Scene data model (additive, optional)

`Scene` gains:

```json
"runtime": { "fps": 8, "duration_s": 2.0, "loop": true }
```

| field | type | default | constraint |
|---|---|---|---|
| `fps` | integer | `8` | `1..=12` |
| `duration_s` | number | `2.0` | finite, `1.0..=4.0` |
| `loop` | bool | `true` | — |

`frame_count = max(2, ceil(duration_s * fps))` (so at most 48 frames); sample times are
`t_k = k / fps` for `k = 0..frame_count`. `frame_count = 2` only occurs for `fps = 1,
duration_s = 1.0` (samples 0 s and 1 s). Defaults apply when the scene has no `runtime` block;
`support_runtime_preview` is true when a `runtime` block exists or any entity has `motion`.

`Entity` gains optional `motion`:

```json
"motion": {
  "spin_deg_per_s": [0.0, 90.0, 0.0],
  "orbit": { "center": [0.0, 0.0, 0.0], "speed_deg_per_s": 90.0 }
}
```

Both members are optional. `spin_deg_per_s` adds `spin * t` to the authored
`transform.rotation_euler_deg` (same YXZ convention as the renderer). `orbit` rotates the
entity's authored XZ position around `orbit.center` by `orbit.speed_deg_per_s * t` degrees
(`speed` default 30°/s); Y is unchanged; the radius is implicit from the authored position.

**Invariant:** at `t = 0` both terms are zero, so every entity is exactly at its authored
transform. Static renders (`nx_render_scene`, Studio before/after, warm-light diffs) therefore do
not change when motion is added. `entity_transform_at(id, 0.0) == entity.transform`.

Pure helpers live in `nx_scene`:
`Scene::runtime_settings()`, `Scene::preview_times()`, `Scene::has_motion()`,
`Scene::supports_runtime_preview()`, `Scene::entity_transform_at(id, time_s)`,
`Motion::transform_at(base, time_s)`, `RuntimeSettings::frame_count()/sample_times()`.

Validation (existing error code `E005`, exact paths):

- `runtime.fps must be in 1..=12`
- `runtime.duration_s must be finite and in 1..=4`
- `motion.spin_deg_per_s[i]`: finite, `abs <= 3600`
- `motion.orbit.center[i]`: finite
- `motion.orbit.speed_deg_per_s`: finite, `abs <= 3600`

Unknown fields remain rejected (`E000`); optional fields are skipped when absent so existing
scene JSON round-trips byte-for-byte. `Scene.version` stays `1` (additive optional fields).
`SceneDiff.runtime_changed` is emitted only when true.

Editing: schema-aware `set` supports `runtime` (object/null) and its fields, and
`entities.<id>.motion` (object/null), `spin_deg_per_s` (+ element paths), `orbit` (object/null),
`orbit.center` (+ element paths), `orbit.speed_deg_per_s`; missing containers are materialised
from defaults. `revision`/`version` stay non-writable. Invalid values fail final validation and
roll back as usual.

## 3. Rendering: `nx_bevy_render`

```rust
pub fn render_scene_sequence(
    scene: &nx_scene::Scene,
    out_dir: impl AsRef<Path>,
) -> Result<Vec<std::path::PathBuf>, String>;
```

- One `App`/`SubApps` instance for the whole sequence (never one app per frame).
- Validates the scene and requires an active camera, like `render_scene_to_png`.
- After the usual warm-up, for each sample `t` it sets every named entity's `Transform` to
  `scene.entity_transform_at(id, t)` (cameras, lights and meshes all included), waits for the
  render, then captures through `Screenshot::image` + `save_to_disk`.
- Files: `out_dir/frame-000.png`, `frame-001.png`, … (3-digit index), dimensions =
  `scene.settings.width × height`. `frame-000.png` equals the static render of the authored scene
  (same app/settings; minor float noise is acceptable and tested).
- CLI: `nx_render_sequence <scene.json> <out_dir>` → stdout JSON
  `{ "frames": N, "fps": F, "duration_s": D, "loop": B, "out_dir": "..." }`; `nx_render_scene`
  remains unchanged.

Limitations: this is a bake, not a live loop. Cost scales with `frame_count` (each frame is a
headless screenshot). No physics/animation/skinning/input; only deterministic transform motion.
The renderer never edits the scene JSON; transforms are evaluated per sample.

## 4. Studio backend (`nx_studio_server`, API v2 additive)

### 4.1 `GET /api/runtime`

```json
{
  "available": true,
  "reason": null,
  "scene_revision": 0,
  "scene_generation": 0,
  "fps": 8,
  "duration_s": 2.0,
  "loop": true,
  "frame_count": 16,
  "frames": ["/files/preview/frame-000.png", "…"],
  "rendered": true,
  "dirty": false,
  "rendered_revision": 0,
  "rendered_generation": 0,
  "rendered_at": "2026-12-17T…Z",
  "preview_ms": 1234.5
}
```

- `available = scene.supports_runtime_preview()`; when false, `available=false`,
  `reason` explains (e.g. "scene has no runtime or motion"), `frames=[]`, `dirty=false`.
- `fps`/`duration_s`/`loop`/`frame_count` always reflect the current scene's runtime settings
  (defaults 8 / 2.0 / true / 16).
- `frames` are URLs only when a preview matches the current scene `(revision, generation)` and
  is not dirty; otherwise `frames=[]` and `rendered=false`.
- Any scene mutation (apply / undo / redo / restore / resume / fresh / scene reload) invalidates
  the preview: `dirty=true`, `frames=[]`, `rendered=false`. `checkpoint` alone does not change the
  scene and does not invalidate.

### 4.2 `POST /api/runtime/preview`

- Empty body or `{}`; renders the current scene sequence synchronously (same state lock as
  apply; other mutating requests wait).
- 200 → runtime descriptor (same shape as GET) with current frames.
- `422 E_NO_RUNTIME` when the scene has neither `runtime` nor any `motion`.
- `500 E_RUNTIME_RENDER` when validation/rendering fails, with a bounded error summary.
- Does **not** change scene, revision, generation, undo/redo stack, checkpoints, or model. It may
  append a `runtime.preview` audit hint. Preview frames are not persisted; restart requires a new
  preview.
- Implementation renders via a hidden self-subprocess mode
  `--render-sequence-only <scene.json> <out_dir>` (same key-scrubbing / timeout / log-trimming
  rules as the existing `--render-only` single-image path), calling
  `nx_bevy_render::render_scene_sequence`. Output goes under the server out-dir `preview/`; old
  frame files are removed first so stale frames never leak.

### 4.3 Frame serving

- `GET /files/preview/frame-NNN.png` (exactly 3 digits, GET only) → current preview frames;
  missing/unknown names → existing JSON 404. No directory listing or path traversal.
- Per the frozen GET-only contract, `HEAD` on a frame also returns 405 with `Allow: GET`
  (the existing `/files/*.png` routes behave the same way).
- Existing `/files/before.png`, `after.png`, `diff.png` routes are unchanged.

## 5. Studio frontend semantics

Viewport controls (same four-pane layout):

- **Play** — if runtime available and preview is missing/dirty, POST `/api/runtime/preview`
  (busy: "渲染运行预览…", buttons disabled), then play frames at `runtime.fps`; respect `loop`
  (stop at last frame when false). During playback the stage shows the frame image and badge
  "RUNTIME PREVIEW · 已烘焙帧"; frame counter `frame k / N · t s · fps · loop`.
- **Pause / Play toggle** — stops/starts at the current frame.
- **Step** — pauses and advances one frame (generates the preview first if needed; frame 0 → 1…).
- **Reset** — stops, displays frame 0; no scene mutation.
- Scene changed while preview was loaded (apply/undo/redo/restore): stop playback, show a
  "preview needs regeneration" hint; next Play/Step re-POSTs preview. Do not mutate scene/revision
  from preview controls.
- If `available=false`: Step disabled; Play keeps the existing before/after still comparison
  (regression-free). No baked runtime is claimed for motion-less scenes.
- Preload frame URLs; handle 422/500 / load failures with a visible error; guard stale responses
  after newer scene changes.

Editing: entity inspector adds Motion (spin ×3, orbit on/off + center ×3 + speed) and Settings
adds Runtime (fps 1–12, duration_s 1–4, loop, enable/remove). Both submit via standard ops
(`set entities.<id>.motion` / `set runtime` whole object, or null), go through the existing
expected_revision + expected_generation CAS, and trigger the normal apply/render/diff flow.

## 6. Demo & verification

- `demos/scenes/orbit-showcase.json`: 7 entities, `runtime {fps:8, duration_s:2, loop:true}`,
  orbiting camera + spinning cube + orbiting sphere/ice cube/lantern light; 16 frames at
  640×360. Open with `.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json` and press Play.
- Acceptance: sequence count/size correct; frame 0 ≈ static render; frames differ; Studio
  Play/Pause/Step/Reset; preview does not change revision/generation/undo; invalid/no-runtime
  errors; motion/runtime edits persist through save/resume; all existing tests stay green.
- Explicitly untested here: real-time performance, physics, audio, input, animation clips,
  skeletal animation, wasm playback. They remain P2-1+/P2-2.
