# P2-9 Report — Digital Twin visible in the public gallery, in-Studio scene picker, flagship display polish

> **Follow-up:** P2-10 adds multi-selection + group Move/Rotate/Scale around the
> primary pivot (Shift/Ctrl click, Ctrl+A, one undo); regressions still pass.
> See `P2_10_MULTISELECT_AND_GROUP_TRANSFORMS_REPORT.md` and RFC 0022.

- Date: 2026-12-20
- Baseline: P2-8 code `fe577be` / docs `d3cba81` (566 Rust passed / 5 ignored;
  transforms E2E 15/15; editor 13/13; shell 25/25; assets+SIM 18/18; legacy
  58/58; mock 332; CI run `50581406405` 5/5)
- User direction: “尚未实现的请你全部都实现了 然后还有那个数字孪生的场景要能显示出来
  还要继续优化”. This iteration makes the digital twin **visible and reachable**
  (public gallery + Studio scene picker) and fixes flagship display issues.
  It does **not** claim all remaining Talos-parity gaps are implemented (honest
  list at the end).

## 1. What was wrong

1. Public `demos/index.html` had **no digital twin section**; hero still showed
   only the early minimal scenes and the honesty note still said “no textures /
   IBL / post-processing / glTF / animation”. The pump hall existed only in
   docs/README.
2. Studio could only use the `--scene` passed at server start; no in-app scene
   switch to the pump hall or old digital-twin showcase.
3. On the 25-entity pump hall, default selection picked the alphabetically first
   entity = **camera** → gizmo off-model, inspector showed camera.
4. The Getting-started card covered the Digital Twin Station HUD card.

## 2. Result

### A. Digital twin in the public gallery

![Digital Twin gallery section](screenshots/gallery-digital-twin-section.png)

- Hero main image is now **Digital Twin Pump Hall**; primary CTA **走进数字孪生泵房**;
  nav adds **Digital Twin**; ledger shows 08 / 数字孪生旗舰 / 592-node GLB · 20 帧.
- New `#digital-twin` chapter:
  - **2 s 1280×720 mp4** generated from the 20 baked 1440×810 frames @10 fps
    (218 KB) with poster = telemetry peak; `preload=none`, controls/muted/loop;
    copy explicitly says **烘焙帧，不是实时渲染**.
  - Stats: 25 entities / 13 materials / 592 GLB nodes / 22 PNG / 20 frames /
    60 Hz clock / 2 channels · 3 bindings / cinematic SSR·SSAO·IBL·fog.
  - Launch command (`start-studio.ps1 ...`) + in-Studio **场景…** instructions.
  - Lightbox plates: pump-hall static, telemetry peak (frame 10, HUD 40→94 °C
    red), old Digital Twin Showcase 960×540, real Studio screenshot with
    pump_hall selected; contact-sheet link; scene-picker screenshot.
  - Studio/editor copy with links to P2-3 / P2-5 / P2-7 / P2-8 reports and the
    honest PNG-viewport boundary.
- Updated “Data & honesty” notes (old no-textures/no-glTF claim replaced) and
  archive links (mp4, png, Studio screenshot).
- Assets under `demos/digital-twin/` (pump hall static/peak/contact sheet,
  showcase, Studio screenshots, scene picker, preview mp4). No external
  scripts/fonts/CDN.

### B. In-Studio built-in scene picker

![Scene picker modal](screenshots/studio-scene-picker-modal.png)

- **Toolbar `场景…`**, **File → 打开场景…**, **Ctrl+O** → modal with 8 built-in
  scenes from new **`GET /api/scenes`**: Digital Twin Pump Hall (FLAGSHIP) first,
  Digital Twin Showcase, Orbit, Animation, Daylight, Neon, Amber, Pattern; each
  card shows badge/title/description/entities/materials/bytes and current marker.
- **`POST /api/open-scene`** strict `{"path":"demos/scenes/<name>.json"}`:
  syntax/safe-stem validation, canonical containment under `demos/scenes/`,
  scene parse/validation, fresh `StudioState` + `bootstrap()` initial
  before/after/diff render (real subprocess), reset revision/history/checkpoint/
  usage, persistence update, replace old state only on success. Bad/missing
  paths or failed render leave old state untouched. Opening is a new session and
  reloads the browser.
- Real timing: opening the 1440×810 pump hall **10.95 s**; before.png 1,743,611 B;
  title Digital Twin Pump Hall; 25 entities; rev0/gen0. Old showcase: 14
  entities, 960×540.

### C. Flagship display optimization

![Studio opening Digital Twin Pump Hall](screenshots/studio-digital-twin-pump-hall.png)

- Default selection preference: `hero_cube` → `pump_hall` → `pump_station` →
  first non-camera mesh/model → first id. Pump hall opens with **pump_hall**
  selected (gizmo on the model, model inspector); old twin with pump_station.
- Getting-started card auto-hidden on dense scenes (≥20 entities) so the HUD is
  unobstructed; **Window → 快速上手** still reopens it.
- These are additive UI/server changes on top of the P2-7 Talos shell and P2-8
  transform tools; all existing Studio E2Es pass unchanged.

## 3. Verification

| Check | Result |
|---|---|
| Rust 12-package suite | **568 passed / 0 failed / 5 ignored** (+2 server tests) |
| `nx_studio_server --lib` | **142/142** |
| `nx_mcp` | 10/10 (unchanged) |
| New real-Chrome scene picker E2E | **11/11** |
| Gallery acceptance (`demos/verify/check.mjs`) | **42/42**, 0 console/network problems, desktop 1440 + mobile 390 + file:// |
| Studio regressions | shell **25/25**, editor **13/13**, transforms **15/15**, assets+SIM **18/18**, legacy **58/58**, mock **332/332** |
| Live open check | minimal → pump hall: 25 entities, rev0, before.png 1,743,611 B, 10.95 s |
| GitHub Actions `nx-ci` | run `50588036713` (commit `4e7d856`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Scene picker E2E covers: 8 cards / pump hall first + FLAGSHIP; Escape closes;
opening pump hall (~11 s) displays 1440×810 before.png, title, 25 entities, rev0,
default pump_hall, orange `selected · pump_hall`, Getting-started hidden and
Window-menu reopen; then switching to old showcase (14 entities, 960×540,
pump_station); no JS exceptions/console errors.
Gallery check changes: `.mp4` MIME; Amber lightbox anchored to its own trigger
(twin section adds earlier lightbox triggers); full-page evidence at 0.75×
because the 1440×10903 page exceeds the headless compositor budget at 1:1;
chapter screenshots include `digital-twin`. Updated `demos/verify/*` evidence.
Artifacts: `out/studio/verify/scene-picker-e2e/` (result JSON + screenshots),
`demos/verify/desktop-1440-digital-twin.png`, `mobile-390-digital-twin.png`.

## 4. Files changed

- Server: `crates/nx_studio_server/src/{state.rs,body.rs,server.rs}` —
  `open_scene_file`, `parse_open_scene_body`, `/api/scenes`, `/api/open-scene`,
  2 tests; `scene_title` pub(crate).
- Studio: `apps/studio/{index.html,app.js,style.css}` — scene modal + toolbar
  button + Ctrl+O, `BUILTIN_SCENE_META`, default selection, dense-scene card.
- New E2E: `crates/nx_studio_server/scripts/browser-scene-picker-e2e.mjs`.
- Gallery: `demos/index.html`, `demos/style.css`, `demos/digital-twin/*`,
  `demos/verify/check.mjs` + regenerated verification evidence.
- Docs/screenshots: RFC 0021, this report, README/USER_GUIDE/plan/demos README;
  `docs/nx/screenshots/gallery-digital-twin-{section,mobile}.png`,
  `studio-digital-twin-pump-hall.png`, `studio-scene-picker-modal.png`.

## 5. What is still NOT implemented (honest)

- **Not “all” Talos-parity**: multi-select / box-select / group transforms,
  pivot / bounds-centre, Move plane squares/centre ring, uniform Scale handle,
  surface/vertex snapping, Alt-drag duplicate, locks/prefabs, hover/far-ring
  fade, right-button cancel, per-type snap toggles/value menus.
- No viewport camera navigation (orbit/pan/zoom); no Sequencer/camera shots;
  no Workspace/project browser, preferences, keymap, Jobs/Output Log.
- No real-time viewport / frame streaming: PNG images + 20 baked frames
  (10 fps video) remain; 60 Hz is only the simulation clock.
- Scene picker opens curated `demos/scenes/*.json` only; no open-by-path/save-as;
  opening resets history/usage (new session) with no unsaved guard; no scene
  thumbnails; default selection preference is id-based, not persisted.
- Gallery video is an ffmpeg transcode of baked frames, not live rendering.
- P2-2 browser E2Es (model/material/telemetry/animation legacy suites) were still
  not rerun this iteration; the main Studio suites above are green.
