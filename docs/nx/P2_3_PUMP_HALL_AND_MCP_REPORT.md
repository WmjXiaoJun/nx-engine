# P2-3 Report — Indoor Pump-Hall flagship, optional HDR/Bloom, and the `nx-mcp` agent bridge

> **Superseded in part by P2-4:** the hall scene now enables `settings.cinematic`
> (SSR/SSAO/IBL/volumetric fog/DOF/lens), has **25 entities / 13 materials /
> 2 overlays**, shows telemetry-driven live HUD text, and its static vs frame 0
> is no longer byte-identical because SSR sampling is stochastic (1.94% px at
> threshold 8). The 21-entity/12-material counts and metrics below are the P2-3
> baseline. See `P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md` and RFC 0015.

- Date: 2026-12-20
- Scope: Talos Engine study + plan; Opt-in `settings.bloom`; new indoor pump-hall
  demo (22 textures, 592-node GLB, 21 entities); new `nx-mcp` MCP server (14
  tools, real-backend smoke)
- Previous baseline: `500bca2` (535 Rust passed / 5 ignored; GPU 4/4; browser
  E2E 58/18/23/13/9; mock smoke 332)

## 1. Talos study and plan

`docs/design/TALOS_ANALYSIS_AND_PLAN.md` analyses the public Talos Engine 0.8.3
documentation (docs index, editor and managed sessions, asset library,
materials, AI editor, rendering, sequencer, digital twinning) and compares it
with NX. Main finding: Talos's most transferable advantage is **agent-first
operation** (MCP tools, workspace/session, read → edit → verify → revert with
diff/revert) plus an operable editor shell, asset library and material file
workflow. NX should not chase Talos's full game-engine breadth; it should make
"verifiable AI editing" the core, keep digital-twin vertical priority, and
build outward from the existing SceneStore/diff/Studio base.

Roadmap in the plan: P0 (`nx-mcp`, pump-hall demo, asset browser, Studio
polish), P1 (Outliner/Inspector v2, viewport picking/gizmo, sequencer/camera
shots, workspace/projects, jobs/evidence), P2 (real data sources, fixed-step
runtime/play/query, profiler, overlays, offline 2D plan workflow), P3 (material
library, shared asset cache, IBL/shadows/alpha, etc.), P4 (gameplay/export).
P0-C asset browser is the next slice and is **not** implemented in this
iteration; it is specified in the plan.

## 2. Optional HDR + Bloom

- `RenderSettings.bloom: bool` default `false`, omitted from serialized JSON
  when false; strict decode rejects non-booleans and still rejects unknown keys.
- `nx_commands` Settings schema adds `"bloom" => Scalar | OptionalScalar`.
- Renderer: bloom on → `Tonemapping::TonyMcMapface` + `Hdr` +
  `Bloom { intensity: 0.32, low_frequency_boost: 0.72, ..Bloom::NATURAL }`;
  bloom off → the exact old LDR/Linear path. Old demo/scene pixels unaffected.
- Studio v2 settings form has a `HDR + Bloom` checkbox (`settings.bloom`); it
  submits only when changed and carries the value when replacing the whole
  settings object.
- Tests: `crates/nx_scene/tests/bloom_setting.rs` — 4 tests; plus manual old
  demo with `bloom:true` confirmed HDR path works, then reverted the temp file.
- Not included: exposure/radius controls, SSR, IBL, volumetrics, alpha blend.

## 3. Indoor pump-hall flagship

New, independent of the old `digital-twin-showcase.json` (old demo, old GLB,
old textures and hard-coded E2E counts untouched).

### Assets

| Deliverable | Data |
|---|---|
| `assets/textures/nx/facility/` | 22 generated PNGs, 7,234,593 bytes; 1024×768 floor albedo/normal/MR/AO, 1280×640 back wall, 1024×512 left wall, 640×900 station HUD, three 512×288 unit HUDs, gauge dial, labels, 256² paint/steel/roof detail maps, hazard stripe |
| `assets/models/nx/facility/north_booster_hall.glb` | 454,168 bytes; 592 nodes / 37 meshes / 27 materials / 9 images (4 external floor maps, 2 wall URIs reused ×2, 3 embedded detail maps) |
| `assets/models/nx/facility/unit_ui_quad.glb` | 1,136 bytes; one top-left-UV quad used with scene-material override for HUD/labels/gauges |
| `demos/scenes/digital-twin-pump-hall.json` | 17,081 bytes; 1440×810, 21 entities, 12 scene materials, 2 telemetry channels, 3 bindings, runtime 10 fps × 2 s = 20 frames, `settings.bloom: true` |
| `tools/generate-facility-textures.mjs` + `tools/raster-lib.mjs` | Zero-npm deterministic texture generator (22 PNGs, two-run SHA-256 identical per its README) |
| `tools/generate-facility-demo.mjs` | Zero-npm deterministic GLB + scene generator; also emits `unit_ui_quad.glb` |

Contents: three large horizontal pump trains on concrete plinths/steel skids
(motor with cooling ribs, fan cowl & grille, terminal box, orange coupling
guard, teal volute, flanges/bolts, suction & discharge pipework, gate valve and
red handwheel, gauge stubs, holographic hub rings, floor rings + ticks), dark
steel columns/roof trusses/mezzanine railings/stair, cool LED bars + warm wall
lights, overhead blue/orange/steel pipe headers, two filter vessels F-201/F-202,
electrical cabinets, bollards and junction boxes, wet-concrete floor with
baked puddle/sheen markings and A1–A3 bays. Floating HUD cards, a right-side
`DIGITAL TWIN STATION` panel, gauges and labels are bindable scene-model
entities.

### Telemetry

- `bearing_temp` 40 → 94 °C at t=1.0 s → 40: HUD A + station panel emissive
  cyan-white → red.
- `valve_state` step 0 → 1 → 0: HUD C emissive cyan-white → amber.
- At frame 0 every `from` equals the authored emissive, so frame 0 is
  byte-identical to the static image. Peak frame 10 visibly alerts A1/station
  red and A3 amber.

### Screenshots / evidence

- `docs/nx/screenshots/digital-twin-pump-hall.png` — static 1440×810.
- `docs/nx/screenshots/digital-twin-pump-hall-peak.png` — frame 10.
- `docs/nx/screenshots/digital-twin-pump-hall-contact-sheet.png` — frames
  0/4/8/10/14/19.
- Static SHA-256 `42ccb653…`; frame 0 SHA-256 identical.
- `nx_image_diff frame-000 frame-010 --threshold 8`: **203,913 / 1,166,400
  pixels changed (17.48%)**, MAE **3.2012**, max abs error 92, bbox 1076×479
  @ (364,167). (Includes HUD tint and bloom halos; some antialias noise
  thresholded at 8.)
- Static render took ~3.7 s for 27 warm-up/final frames; 20-frame sequence
  baked successfully (1440×810).
- Real Studio backend (`nx-studio-server --fresh --scene
  demos/scenes/digital-twin-pump-hall.json`, port 4198) loaded the scene
  (`rev=0 gen=0`), reported `/api/runtime` available with 20 frames, and
  `POST /api/runtime/preview` baked all 20 frames (`rendered=true`, `dirty=false`).
  Studio frame 10 vs the CLI sequence frame 10 differed in only 448 px at
  threshold 0 (MAE 0.00032) — a tiny render-path nondeterminism, not a content
  difference. Server was stopped after the test.
- Human review: upright HUD/labels, blue pump trains, cyan rings, wet floor,
  windows, station panel all visible; honest limits: stylised approximation, no
  alpha/SSR/volumetric/IBL; HUD glyph values are authored (TEMP 41 °C) while
  telemetry only tints the material.

### Reproduce

```powershell
node tools/generate-facility-textures.mjs
node tools/generate-facility-demo.mjs
cargo run -q -p nx_bevy_render --bin nx_render_scene -- `
  demos/scenes/digital-twin-pump-hall.json docs/nx/screenshots/digital-twin-pump-hall.png
cargo run -q -p nx_bevy_render --bin nx_render_sequence -- `
  demos/scenes/digital-twin-pump-hall.json out/pump_hall_preview
```

Design/limits: [RFC 0013](../rfcs/0013-bloom-and-pump-hall.md),
texture channel details in `assets/textures/nx/facility/README.md`.

## 4. `nx-mcp` — agent bridge

New crate `crates/nx_mcp`: `nx-mcp` stdio MCP server (JSON-RPC 2.0, MCP
2025-06-18) → local `nx-studio-server` HTTP. Tools: `nx_get_scene`,
`nx_get_state`, `nx_apply`, `nx_undo`, `nx_redo`, `nx_checkpoint`,
`nx_restore`, `nx_get_runtime`, `nx_runtime_preview`, `nx_get_screenshot`,
`nx_list_models`, `nx_select_model`, `nx_get_diagnostics`, `nx_get_usage`.
No file/exec/arbitrary-URL tools; all writes use Studio's revision/generation
CAS + validate/render/diff/commit; no automatic retry; screenshots return MCP
image content. Setup/client config/tool table: `crates/nx_mcp/README.md`;
design/security: [RFC 0014](../rfcs/0014-mcp-agent-bridge.md).

### Verification

- `cargo test -q -p nx_mcp` — **9/9** unit tests (protocol, catalogue, scene
  read, apply auto-CAS & explicit CAS, stale-CAS error, undo/checkpoint/restore
  payloads, image content/preview path, unknown tool/method, stdio loop).
- Real backend smoke (`node crates/nx_mcp/scripts/mcp-smoke.mjs --url
  http://127.0.0.1:4199 --full`) returned **33 ok / 0 fail**: initialize and
  tool catalogue; stale revision rejected with `C_REVISION`; rename applied →
  scene verified → undo restored; checkpoint `cp-1` → restore; `/files/after.png`
  returned as `image/png` (base64 131,552 chars); 5 models listed; diagnostics;
  runtime preview produced **16 frames**; preview `frame-000.png` returned as
  MCP image. Artifacts in `out/mcp-smoke/`; server stopped after the run.
- CI now runs `nx_mcp` in the nx-core test job (`.github/workflows/nx.yml`).

## 5. Regression summary (this iteration)

| Check | Result |
|---|---|
| Rust relevant suite (11 previous packages + `nx_mcp`) | **548 passed / 0 failed / 5 ignored** (previous 535/5; +4 bloom scene tests, +9 MCP tests) |
| GPU `sequence_gpu --ignored` | **4/4** (old demos unchanged, renderer default still LDR) |
| Node mock Studio smoke | **332 pass / 0 fail** |
| `nx_mcp` real backend smoke | **33/33 checks** |
| Pump hall static | 1440×810 PNG, byte-identical to sequence frame 0 |
| Pump hall sequence | 20 frames; peak telemetry diff 17.48% / MAE 3.20 @ threshold 8 |
| GitHub Actions `nx-ci` | run `50520359731` (commit `440727c`): **5/5 jobs success** — core Ubuntu + Windows (incl. `nx_mcp`), Bevy integration, wasm32 check, Studio mock smoke 332 |

Old digital-twin demo counts (14 entities / 7 materials / 2 channels / 3
bindings / 20 frames), old GLB and textures are untouched.

## 6. Files changed / added

- `crates/nx_mcp/{Cargo.toml,src/lib.rs,src/main.rs,README.md,scripts/mcp-smoke.mjs}` (new)
- `crates/nx_scene/src/lib.rs` (bloom field), `crates/nx_commands/src/lib.rs`
  (settings schema), `crates/nx_bevy_render/src/lib.rs` (HDR + bloom)
- `crates/nx_scene/tests/bloom_setting.rs` (new)
- `apps/studio/app.js` (HDR + Bloom checkbox and settings form read/write)
- `tools/generate-facility-textures.mjs`, `tools/generate-facility-demo.mjs`,
  `tools/raster-lib.mjs` (new); `assets/textures/nx/facility/` (new 22 PNGs +
  README); `assets/models/nx/facility/*.glb` (new);
  `demos/scenes/digital-twin-pump-hall.json` (new)
- docs: `docs/design/TALOS_ANALYSIS_AND_PLAN.md`,
  `docs/rfcs/0013-bloom-and-pump-hall.md`, `docs/rfcs/0014-mcp-agent-bridge.md`,
  this report, screenshots, README/demo-gallery/user-guide links
- `.github/workflows/nx.yml` (nx_mcp in core tests)

## 7. Next (from the plan)

1. **P0-C asset browser**: `GET /api/assets` + Studio asset tab with thumbnails,
   search, model/texture insertion and reference validation; then
   `nx_list_assets` in MCP.
2. **Editor 3**: outliner/inspector v2, viewport picking + gizmo, camera
   bookmarks/sequencer, workspace/projects, autosave recovery, jobs/evidence.
3. **Runtime**: fixed-step play/query/profiler + live telemetry sources, then
   data-driven HUD text/overlays (not just emissive tint).
4. **Quality**: material library/presets, IBL/shadows/alpha/volumetrics according
   to demo needs; keep bloom opt-in and old-scene regression green.
