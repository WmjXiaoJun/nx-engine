# RFC 0017 — Fixed-step 60 Hz runtime clock, play/query/measure APIs and SIM bar

- Status: implemented in this iteration (P2-5)
- Date: 2026-12-20
- Related: RFC 0006 (baked runtime preview), RFC 0012 (telemetry bindings),
  RFC 0014 (MCP bridge), RFC 0016 (asset browser),
  `docs/design/TALOS_ANALYSIS_AND_PLAN.md` §5 P2, P2_5 report

## 1. What this is (and is not)

P2-4 still had only a **baked frame sequence**: 20 PNGs rendered in one batch,
played in the browser. There was no simulation clock, no play/query/measure API
and no way for an agent to step the world. P2-5 adds a **deterministic
fixed-step 60 Hz simulation clock** plus query/measurement endpoints and a
Studio "FIXED-STEP SIM · 60 HZ" bar.

This is **not** a real-time 60 fps renderer. Rendering remains the baked
`POST /api/runtime/preview` sequence (or static images). The simulation clock is
independent of rasterisation: it advances 1/60 s logical ticks, samples the same
deterministic transform/telemetry functions used by the preview, and reports
them. No new frame is rendered per tick.

## 2. Server endpoints

### `POST /api/runtime/control`

Strict JSON object, one of:

```json
{"action": "play"}
{"action": "pause"}
{"action": "reset"}
{"action": "step", "ticks": 1}        // ticks 1..=600, default 1
{"action": "seek", "time_s": 1.0}     // finite 0..=86400
```

Unknown fields/actions/values → 400 `E_BAD_REQUEST`.
Response = the same shape as `/api/runtime/query` **plus `"ok": true`**.
It never edits scene/revision/generation/undo/preview/persistence.

Semantics:

- `tick` is a monotonic counter since reset; `sim_time_s = tick / 60`.
- `time_s = sim_time_s mod duration_s` for looping scenes, or clamped
  `0..duration_s` for non-looping ones (non-loop stops playing at the end).
- While `playing`, wall-clock time decides how many **whole** 60 Hz ticks have
  elapsed (fractional time is carried on the next query/tick); no partial ticks.
- `step` first settles elapsed playback time, pauses, then advances exactly
  `ticks` whole ticks.
- `seek` sets `tick = round(time_s * 60)` and resets the wall-clock anchor.
- `reset` → `playing=false, tick=0, sim_time_s=0, time_s=0`.
- Every committed scene change (`apply`/undo/redo/restore), preview
  invalidation/bake, or restart resets the clock. **Not persisted.**

### `GET /api/runtime/query`

```json
{
  "available": true,
  "playing": false,
  "tick": 60,
  "tick_rate_hz": 60,
  "sim_time_s": 1.0,
  "time_s": 1.0,
  "duration_s": 2.0,
  "loop": true,
  "fps": 10,
  "frame": 10,
  "frame_count": 20,
  "preview_rendered": true,
  "frame_url": "/files/preview/frame-010.png",
  "channels": {
    "bearing_temp": {"value": 94.0, "unit": "C"},
    "valve_state": {"value": 1.0, "unit": "bool"}
  },
  "animated_entities": {
    "scanner_ring": {"translation": [..], "rotation_euler_deg": [..], "scale": [..]}
  },
  "entity_count": 14,
  "note": "fixed-step 60 Hz simulation clock; preview rasterisation is separate ..."
}
```

- `frame` = `floor(time_s * fps)` wrapped/clamped to `0..frame_count-1`;
  `frame_url` is present only while the current baked preview is valid
  (`preview_rendered=true`); otherwise null.
- `channels` samples every telemetry channel at `time_s` (same `value_at` used by
  renderer/material bindings).
- `animated_entities` includes every entity with `motion` or `animator`, with
  the transform evaluated at `time_s` (`entity_transform_at`).
- Querying while playing first advances the clock; querying does not render.

### `GET /api/runtime/measure`

Returns `tick_rate_hz`, `tick_budget_ms` (16.667 for 60 Hz), current
tick/time/playing, `render` object (`width`, `height`, `preview_fps`,
`preview_frame_count`, `preview_ms`, `avg_ms_per_preview_frame`,
`preview_rendered`, `dirty`, rendered revision/generation/at) and recent
transaction timings (`last_apply_ms`, `last_render_ms`, undo/redo/restore).
`preview_ms` is the wall-clock duration of the last **bake of all preview
frames** (or null before a bake) — explicitly *not* a live 60 fps frame cost.
The note field says so.

## 3. Studio UI

A second compact bar under the runtime bar, visible only on real backends for
runtime-capable scenes:

```
FIXED-STEP SIM · 60 HZ   PAUSE · tick 60 · t 1.00s · 60 Hz · bearing_temp 94 C · valve_state 1 · preview frame 10
                         [SIM 播放] [SIM 暂停] [+1 tick] [SIM 重置]
```

- Polls `/api/runtime/query` every 500 ms (paused tabs don't poll); buttons POST
  `/api/runtime/control`; hidden on Node mock / scenes without runtime.
- The existing `RUNTIME PREVIEW（烘焙帧）` bar and Play/Pause/Step/scrub remain
  unchanged for the baked sequence. The two are deliberately labelled
  separately.
- `.sim-bar` styling is amber-tinted vs cyan baked preview so they are not
  confused.

## 4. MCP (Talos-style play tools)

`nx-mcp` adds 4 tools (total **19**):

- `nx_play_control` — `{action, ticks?, time_s?}` → POST `/api/runtime/control`
- `nx_play_tick` — shortcut `{ticks?}` → POST control `{action:"step"}`
- `nx_play_query` — GET `/api/runtime/query`
- `nx_play_measure` — GET `/api/runtime/measure`

`crates/nx_mcp/README.md` and RFC 0014 list them. Read-only/control tools;
they do not mutate the scene. `nx_apply` still owns all scene writes.

## 5. Validation

- Unit tests: `nx_studio_server` **136** tests (previous 133; +2 state clock
  tests, +1 body parser test). They cover: initial query; `step 60` →
  tick 60 / 1.0 s / temp 94 / valve 1 / frame 10 / scanner_ring transform;
  loop wrap 3.0 s → 1.0 s; seek 0.5 s → tick 30 / frame 5; reset; measure
  fields (`tick_budget_ms` 16.667); wall-time play advances ≥1 tick, pause
  freezes tick, scene-change invalidation resets clock; strict parser rejections.
- `nx_mcp`: **10** tests (previous 9; +1 play-tools proxy test); catalogue now
  lists 19 tools.
- Real backend check (port 4199, digital-twin-showcase):
  `query` → tick 0, temp 40, valve 0, scanner_ring present;
  `step 60` → tick 60, time 1.0, frame 10, temp **94**, valve **1**;
  `play` + 350 ms → tick **82**, playing true, t 1.366667; `pause` → playing
  false and tick stable after 120 ms (82); `measure` → tick_budget 16.667,
  preview frames 20; `reset` → tick 0/time 0/playing false.
- Real Chrome E2E (`browser-assets-e2e.mjs`, extended): **18/18** — the SIM bar
  appears, `+1 tick` → tick 1, SIM play advances ticks then pauses, reset → 0;
  plus the original 14 asset-browser checks.
- Legacy Studio E2E (minimal scene, runtime unavailable): **58/58** after the
  SIM bar addition; Node mock smoke **332/332**.
- Full Rust suite: **562 passed / 0 failed / 5 ignored** (previous 558; +4
  tests).

## 6. Limits / next

- Still **no real-time 60 fps visual loop / PIE**: no per-tick render, no
  streaming frames, no browser canvas/WebGPU viewport; rendering remains baked
  frames. The simulation clock updates state/telemetry, not the viewport frame.
- No input/action map, physics, scripting, or gameplay loop; only deterministic
  scene transform/telemetry sampling.
- The clock advances lazily when queried (wall-clock catch-up); there is no
  background tick thread and no persistence across restart/apply.
- `preview_ms` measures a bake, not a live frame; `nx_play_measure` reports
  transaction timings only, no GPU timers.
- Next: actual live frame streaming / persistent renderer, then viewport picking,
  camera-shot sequencer, workspace/projects (P1/P2 in the plan).
