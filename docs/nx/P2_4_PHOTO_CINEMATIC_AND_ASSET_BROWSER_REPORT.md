# P2-4 Report — Cinematic render stack, live HUD text, alpha blending, and the Studio asset browser

> **Follow-up:** P2-5 adds a fixed-step 60 Hz simulation clock + play/query/measure
> (+ SIM bar; 4 MCP play tools) and extends the asset E2E from 14 to 18 checks.
> Rendering is still the baked preview — no real-time 60 fps renderer yet. See
> `P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md` and RFC 0017.

- Date: 2026-12-20
- Previous baseline: `2862c56` (P2-3 docs; code `440727c`; 548 Rust passed / 5 ignored;
  GPU 4/4; mock smoke 332; `nx-mcp` 33-check smoke; legacy browser E2E 58/58 on
  `50515321621` before P2-3 UI changes)
- This iteration follows `docs/design/TALOS_ANALYSIS_AND_PLAN.md`: first make the
  pump-hall demo substantially more photographic, then start the next planned
  slice (P0-C asset browser).

## 1. What "photo-level / missing features" became in code

The request listed specific missing pieces; this is what actually landed
(and what did **not**):

| Requested gap | This iteration | Honest status |
|---|---|---|
| Photo-level look | `settings.cinematic`: deferred SSR, SSAO, procedural IBL, volumetric fog + directional light shafts, HDR/Bloom, FXAA, DOF, chromatic aberration, vignette | Big step toward cinematic; **not** a claim of path-traced/photorealistic equality |
| SSR | Bevy `ScreenSpaceReflections` (64 linear steps / 8 bisection) on wet-puddle roughness 0.3–0.42 | Real SSR; rough-surface noise remains (no TAA, see below) |
| IBL | Procedural `EnvironmentMapLight::hemispherical_gradient`, intensity 1800 | Real image-based lighting, but a synthetic gradient not an authored HDRI |
| Volumetric light | `VolumetricFog` + `VolumetricLight` + hall `FogVolume` | Real Bevy froxel fog over a homogeneous volume; no density textures/local volumes |
| Alpha blending | `Material.alpha_mode: "blend"`; `holo_veil` material + 4 translucent sheets | Real forward transparent pass for scene materials; glTF `alphaMode` still not imported |
| Static HUD numbers | `scene.overlays`: telemetry-driven pixel-font text; HUD A + station show 40→94 C and red at peak | Real dynamic values on those two cells; other HUD values remain art; not a general 3D text/UI system |
| Real-time 60 fps | **Not implemented** | Runtime is still the baked 20-frame preview; tick loop/play-query remains P2 of the roadmap |
| Asset browser (next step) | `GET /api/assets`, `GET /api/asset-file`, Studio `资产` tab, MCP `nx_list_assets` | Read-only listing + apply model/texture via existing apply/CAS; uploads/shared library not included |

No attempt was made to disguise the remaining gaps as done.

## 2. Cinematic render stack (RFC 0015)

`settings.cinematic: bool` (default false, omitted when false; Studio checkbox
next to HDR + Bloom) bundles:

- `DefaultOpaqueRendererMethod::deferred` (inserted before PbrPlugin init) +
  camera `Msaa::Off`; HDR + TonyMcMapface + `Bloom::NATURAL` (intensity 0.32).
- Camera `ScreenSpaceAmbientOcclusion { radius: 0.62, thickness 0.36 }`,
  `ScreenSpaceReflections { linear_steps: 64, bisection_steps: 8, thickness: 0.55,
  march_exponent: 1.5, max_roughness: 0.3..0.42 }`.
- Procedural `EnvironmentMapLight` (cool top, blue horizon, dark floor,
  intensity 1800) — no external HDRI.
- `VolumetricFog` (step_count 48, jitter 0.5, ambient 0.22) +
  `VolumetricLight` on directional lights + a spawned hall `FogVolume`
  (24.5×8×23, density 0.012, scattering 0.34, absorption 0.24, asymmetry 0.62).
- `Fxaa`, Bokeh `DepthOfField` (focal 12.5, f/11, max CoC 12), subtle
  `ChromaticAberration` (0.0007) and `Vignette` (0.32, radius 0.62).

TAA was tested: it cleaned SSR noise but visibly blurred HUD/text; it was
removed. SSR noise on puddles is therefore visible (static vs frame0 differs
1.94% px at threshold 8, MAE 0.24 — separate app runs see different stochastic
SSR samples). The wet-floor look reads as sparkling puddles rather than clean
mirrors.

### Visual evidence (same scene, same overlays; threshold 8)

| Comparison | Result |
|---|---|
| Cinematic off vs on (`out/visual_check/hall-cinematic-off.png` vs final static) | **896,574 / 1,166,400 px changed (76.87%)**, MAE **9.86**, max 113, full-frame |
| Last P2-3 bright render vs cinematic final | visually: brighter blue pump enamel, readable wet floors, glow halos, fog shafts, lens falloff |
| Static vs sequence frame 0 (SSR stochasticity) | 22,682 px / **1.94%**, MAE 0.24 |
| Frame 0 vs frame 10 peak (telemetry + live text) | 223,257 px / **19.14%**, MAE 2.66, max 238, bbox 1440×808 |

Screenshots (overwritten in `docs/nx/screenshots/`):
- `digital-twin-pump-hall.png` — 1440×810 cinematic static (40 C at t=0)
- `digital-twin-pump-hall-peak.png` — frame 10, **94 C** and red HUD A / station
- `digital-twin-pump-hall-contact-sheet.png` — frames 0/4/8/10/14/19 with captions
- `studio-assets-browser.png` — real Studio `资产` tab (see §4)

The hall scene now has **25 entities / 13 scene materials / 2 overlays**, still
the same GLB (592 nodes / 37 meshes / 27 materials / 9 images) and 22 generated
textures; 20-frame runtime unchanged. `settings.cinematic: true` and
`settings.bloom: true`; `bearing_temp` + `valve_state`; 3 material bindings.

## 3. Telemetry overlays + alpha blending (RFC 0015)

- Top-level `scene.overlays` (2 entries in hall): `bearing_hud_a` and
  `bearing_station`. They use world-space anchors aligned with the HUD texture
  cells, `erase` patches with sampled navy background, `{value:.0}` formatting,
  and alert colour above 80 C. The renderer's `hud_overlay.rs` post-pass projects
  them with the active camera, samples the channel at the frame time and draws
  a built-in 5×7 LED-style pixel font. Static renders evaluate at t=0 (40 C);
  sequence frame 10 shows **94 C** on both HUD A and the station in alert red.
- `Material.alpha_mode: "blend"` + `holo_veil` (alpha 0.13, emissive, roughness
  0.22) and four slightly larger sheets behind HUD A/B/C + station. They are
  rendered in the forward transparent pass; faint holographic backing rectangles
  are visible around the panels.
- New tests: 3 cinematic settings, 3 overlay schema/validation, 2 alpha mode =
  **8 new** `nx_scene` tests (`cargo test -q -p nx_scene --test cinematic_setting --test overlays --test alpha_mode`).

## 4. Asset browser (RFC 0016, P0-C first slice)

- Server: `GET /api/assets` (300 assets = 31 models / 269 textures; 30 NX
  assets; models first), metadata includes bytes, texture width/height and GLB
  nodes/meshes/materials; `GET /api/asset-file?path=assets/...` serves bytes
  read-only with canonical-path containment and extension allow-list.
- Studio: new `资产` tab (4th Scene tab) with search, kind filter, NX-only
  default, refresh, lazy thumbnails, card metadata; **设为 `<entity>` 的模型**
  and **应用到 `<material>.<slot>`** go through `applySceneOps` / `POST
  /api/apply` with revision+generation CAS and are undoable; copy path.
- MCP: `nx_list_assets` added → 15 tools.
- Real Chrome CDP E2E (`browser-assets-e2e.mjs`) **14/14**: asset tab, 30 NX
  cards, 592-node metadata, thumbnail, search, texture apply (After + undo),
  model apply (After + undo), no JS exceptions/console errors. Evidence:
  `out/studio/verify/assets-e2e/`.
- Legacy browser E2E updated for the fourth tab and rerun **58/58**.

## 5. Verification

| Check | Result |
|---|---|
| Rust relevant suite (11 packages + `nx_mcp`) | **558 passed / 0 failed / 5 ignored** (previous 548; +10, including 8 new P2-4 scene tests) |
| `nx_studio_server --lib` | 133/133 |
| `nx_mcp` unit tests | 9/9 (15-tool catalogue incl. `nx_list_assets`) |
| GPU `sequence_gpu --ignored` | **4/4** (old demos unchanged; cinematic opt-in) |
| Node mock smoke | **332/332** |
| Real Studio load of hall | 25 entities / 2 overlays / cinematic true; runtime 20 frames; preview `rendered=true dirty=false` |
| Asset browser E2E (real Chrome) | **14/14** |
| Legacy Studio E2E (real Chrome) | **58/58** |
| Asset server live checks | 300 assets/31 models/269 textures/30 NX; PNG 200 + 225,378 bytes; traversal rejected |
| GitHub Actions `nx-ci` | run `50524911158` (commit `e4b8fe7`): **5/5 jobs success** — core Ubuntu + Windows (incl. `nx_mcp`), Bevy integration crates, wasm32 check, Studio mock smoke 332 |

## 6. What is still not implemented (be explicit)

- **Real-time 60 fps runtime/play loop, input, physics, script, play/query API**:
  still baked frames. This is the largest remaining gap vs Talos.
- True photorealistic rendering: no ray tracing/GI, authored HDRI/light probes,
  high-quality temporal denoise for SSR, volumetric density/shadow volumes,
  exposure/colour grading controls, glTF alphaMode, decals, motion blur, etc.
- Full dynamic HUD: only two temp cells use overlays; no general world-space
  text/UI system; HUD textures still contain static labels/values.
- Editor P1: viewport picking/transform gizmos, sequencer/camera shots,
  workspace/projects, prefabs, jobs/evidence, uploads/shared asset library.
- Node mock has no `/api/assets` (asset tab shows an unavailable state there).
- The cinematics are fixed built-in values (no per-scene tuning UI yet), and
  `cinematic` is one bundle rather than individually toggleable features.

## 7. Files changed / added

- New: `crates/nx_bevy_render/src/hud_overlay.rs`,
  `crates/nx_scene/tests/{cinematic_setting,overlays,alpha_mode}.rs`,
  `crates/nx_studio_server/scripts/browser-assets-e2e.mjs`,
  `docs/rfcs/0015-cinematic-overlays-alpha.md`,
  `docs/rfcs/0016-asset-browser.md`, this report,
  `docs/nx/screenshots/studio-assets-browser.png`
- Modified: `crates/nx_scene/src/lib.rs`, `crates/nx_commands/src/lib.rs`,
  `crates/nx_bevy_render/src/lib.rs`, `crates/nx_studio_server/{Cargo.toml,src/server.rs}`,
  `apps/studio/{index.html,app.js,style.css}`,
  `crates/nx_studio_server/scripts/browser-e2e.mjs`, `tools/generate-facility-demo.mjs`,
  `demos/scenes/digital-twin-pump-hall.json`, plan/demo/user docs, README.
- Regenerated screenshots: `digital-twin-pump-hall{,-peak,-contact-sheet}.png`.

## 8. Next

Continue the Talos-derived plan: real-time tick-loop/play/query/profiler first
(or a visual "live" preview over streaming frames), then viewport picking and
camera-shot sequencer, workspace/projects, material library and authored
HDRI/lighting. The asset browser has its read-only foundation; uploads/shared
cache are explicitly future work.
