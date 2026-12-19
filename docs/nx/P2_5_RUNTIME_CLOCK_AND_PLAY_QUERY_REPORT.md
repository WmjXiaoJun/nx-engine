# P2-5 Report — Fixed-step 60 Hz runtime clock, play/query/measure, SIM bar and MCP play tools

> **Follow-up:** P2-6 adds editor viewport picking (`POST /api/pick`), a
> world-axis Move gizmo with snapping, outliner visibility toggle and
> `nx_pick` (20 tools); see `P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md`
> and RFC 0018. Rendering is still the baked preview.

- Date: 2026-12-20
- Previous baseline: code `e4b8fe7` / docs `ae72073` (P2-4; 558 Rust passed / 5 ignored;
  5/5 CI run `50524911158`; asset E2E 14/14; legacy E2E 58/58; mock 332)
- This iteration takes the next step named in the P2-4 reply: **fixed-step
  simulation clock + play/tick/query/measure** (Talos-style play tools), while
  keeping rendering honest — the preview is still a baked frame sequence, not a
  real-time 60 fps viewport.

## 1. What landed

### Server runtime clock (`nx_studio_server`)

- `RuntimeClock` in `state.rs`: deterministic 60 Hz, never persisted; reset on
  every scene change/preview invalidation/restart.
  - `tick` monotonic; `sim_time_s = tick/60`; `time_s` wrapped for looping or
    clamped for non-looping scenes.
  - Playing advances whole ticks from wall-clock time (fractional remainder
    carried to next query); `step` settles, pauses, then advances exactly N
    ticks; `seek` sets `tick=round(time_s*60)`; `reset` zeroes.
- New endpoints (strict bodies/validation in `body.rs`):
  - `POST /api/runtime/control` — `action: play|pause|step|reset|seek`;
    `step` ticks 1..=600 (default 1); `seek` time_s 0..=86400. Returns query
    shape plus `ok: true`. No scene/revision/generation/preview/persistence
    changes.
  - `GET /api/runtime/query` — clock (`playing`, `tick`, `tick_rate_hz`,
    `sim_time_s`, `time_s`, `duration_s`, `loop`), preview mapping
    (`fps`, `frame`, `frame_count`, `preview_rendered`, `frame_url` only when
    valid), all telemetry channel `value_at(time_s)` values/units, and
    `entity_transform_at(time_s)` transforms for every motion/animator entity.
  - `GET /api/runtime/measure` — `tick_budget_ms` 16.667, render descriptor
    (`preview_ms`, `avg_ms_per_preview_frame`, width/height/fps/frame_count,
    rendered/dirty/rendered revision+generation), recent apply/render/undo/redo/
    restore timings. Explicit note that preview_ms is a **bake**, not live 60 fps.
- 3 new server tests (2 state clock tests, 1 body parser test) → `nx_studio_server`
  **136** unit tests. Live check on digital-twin-showcase: query tick 0 / temp
  40 / valve 0 / scanner_ring; `step 60` → tick 60 / 1.0 s / frame 10 / temp
  **94** / valve **1**; `play` + 350 ms → tick 82 (t 1.366667); pause leaves tick
  stable; measure tick_budget 16.667, preview frames 20; reset → 0.

### Studio SIM bar

![Studio fixed-step sim bar](screenshots/studio-runtime-sim-bar.png)

- Under the existing baked-preview bar, a separate amber **`FIXED-STEP SIM · 60 HZ`**
  bar: live text (`PAUSE · tick 0 · t 0.00s · 60 Hz · bearing_temp 40 C · valve_state 0`)
  and buttons **SIM 播放 / SIM 暂停 / +1 tick / SIM 重置**.
- Polls `/api/runtime/query` every 500 ms while visible (skips hidden tabs);
  hidden on Node mock and non-runtime scenes. Does not replace or alter the
  existing **RUNTIME PREVIEW（烘焙帧）** Play/Pause/Step/scrub bar — the two are
  intentionally distinct.
- The screenshot shows the state after asset texture→undo and model→undo, with
  the sim bar at reset (`tick 0`).

### MCP play tools (Talos parity)

`nx-mcp` now exposes **19 tools** (was 15):

| Tool | Endpoint |
|---|---|
| `nx_play_control` | POST `/api/runtime/control` (`action` + `ticks`/`time_s`) |
| `nx_play_tick` | POST control `{action:"step", ticks}` (default 1) |
| `nx_play_query` | GET `/api/runtime/query` |
| `nx_play_measure` | GET `/api/runtime/measure` |

`nx_mcp` tests **10** (was 9; +1 play proxy test). No scene writes added; all
asset/scene changes still go through `nx_apply`.

## 2. Verification

| Check | Result |
|---|---|
| Rust relevant suite (12 packages) | **562 passed / 0 failed / 5 ignored** (previous 558; +4: 2 clock state, 1 control parser, 1 MCP play proxy) |
| `nx_studio_server --lib` | **136/136** |
| `nx_mcp` | **10/10** |
| Node mock smoke | **332/332** |
| Real Chrome assets + SIM E2E | **18/18** (previous 14 asset checks + SIM bar visible / +1 tick=1 / play advances & pause stops / reset=0) |
| Legacy Studio E2E (minimal scene) | **58/58** |
| Real backend runtime check | see §1: tick60 → temp 94 / valve 1; play tick 82; pause stable; measure 16.667; reset 0 |
| GPU tests | unchanged renderer since P2-4; 4/4 at P2-4; not re-run this iteration |
| GitHub Actions `nx-ci` | run `50526687740` (commit `0826210`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/assets-e2e/` (result JSON + `sim-bar.png`),
`out/studio/verify/runtime-clock/` (server logs), `out/studio/verify/legacy-p2-5/`.
Docs/screenshots: `docs/nx/screenshots/studio-runtime-sim-bar.png`.

## 3. Honest remaining gaps

- **Real-time 60 fps visual loop / PIE / frame streaming is still not
  implemented.** The clock advances at 60 Hz, but rendering is still the baked
  20/16-frame preview; no new frame is rendered per tick. The SIM bar and baked
  preview bar are separate and labelled. Do not claim "real-time 60fps".
- No input actions, physics, scripts, gameplay loop, or audio; only deterministic
  scene transform + telemetry sampling.
- Clock advances lazily on query (no background thread); not persisted and reset
  on scene changes/restart.
- `preview_ms`/`avg_ms_per_preview_frame` measure the last bake of the whole
  frame set, not live per-frame GPU timing; no GPU timestamp profiler yet.
- Viewport picking/transform gizmos, Sequencer/camera shots, Workspace/projects,
  job/evidence UI remain P1.

## 4. Files changed / added

- `crates/nx_studio_server/src/state.rs`: `RuntimeClock`, reset wiring,
  `runtime_control`/`runtime_query`/`runtime_measure`, tests.
- `crates/nx_studio_server/src/body.rs`: `RuntimeControlAction`,
  `parse_runtime_control_body`, tests.
- `crates/nx_studio_server/src/server.rs`: 3 routes + control handler.
- `crates/nx_mcp/src/lib.rs`: 4 play tools + test. README/RFC updated.
- `apps/studio/{index.html,app.js,style.css}`: SIM bar, polling, buttons.
- `crates/nx_studio_server/scripts/browser-assets-e2e.mjs`: 4 SIM checks
  (14 → 18).
- Docs: `docs/rfcs/0017-runtime-clock-play-query.md`, this report, README,
  USER_GUIDE, plan status, demo README, MCP README/RFC 0014.
- Screenshot: `docs/nx/screenshots/studio-runtime-sim-bar.png`.

## 5. Next

- Real-time interactive viewport: persistent renderer + live frame streaming /
  WebGPU canvas, or at minimum an adaptive-resolution live preview; this is the
  next big engineering step toward true 60 fps.
- Then viewport picking + transform gizmo, camera-shot Sequencer, workspace/
  projects, jobs/evidence (plan P1).
