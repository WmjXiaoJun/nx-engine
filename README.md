# NX — an AI-native rendering engine for digital twins & games

> **The LLM is the editor.** Scenes are plain JSON. Changes go through a reviewable, transactional tool loop: `apply → validate → render → image diff → undo`. A thin four-pane **Studio** lets you prompt, inspect, and directly edit the scene — and see the result.
>
> **Direction (2026-12-19): digital-twin-first, game-capable.** NX is an AI-native rendering engine for digital twins — equipment, production lines, buildings and sites — and reuses the same core for games. See [DIGITAL_TWIN.md](docs/design/DIGITAL_TWIN.md) for the capability map and roadmap.
>
> **Talos study + agent/editor slice (P2-3 → P2-7, 2026-12-20):** [TALOS_ANALYSIS_AND_PLAN.md](docs/design/TALOS_ANALYSIS_AND_PLAN.md) compares Talos Engine 0.8.3's agent-first editor/MCP/asset/material workflows with NX and sets the next phases. Landed so far: **`nx-mcp`** (stdio MCP bridge to Studio: read → apply with revision/generation CAS → verify/screenshot → undo/checkpoint/restore), the **indoor pump-hall flagship**, opt-in **HDR/Bloom**, a **cinematic stack** (SSR/SSAO/IBL/volumetric fog/DOF/lens), telemetry-driven **live HUD text**, **alpha blending**, and the **Studio asset browser**. See [P2_3 report](docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md) and [P2_4 report](docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md).

Built on a fork of **Bevy 0.20.1 / wgpu 30** (Rust 1.97.1), with every engine capability added as our own `nx_*` crates. No Bevy crate has been modified.

<p align="center">
  <img src="docs/nx/screenshots/studio-v2-deepseek.png" alt="NX Studio v2 connected to DeepSeek" width="100%">
</p>

**Online demos (no install):** https://wmjxiaojun.github.io/nx-engine/  ·  [local demo gallery](demos/index.html)  ·  **Repo:** https://github.com/WmjXiaoJun/nx-engine

> Current phase: **P2-8** — P2-1/P2-2 remain in: resumable project state, diagnostics, public demo gallery, baked runtime preview (Play/Pause/Step/scrub over motion + keyframed transform animation clips), glTF/GLB model assets, glTF + scene-material image textures, telemetry channels/material bindings, and strict scene JSON. P2-3 added the **indoor pump-hall flagship**, opt-in **HDR + Bloom** and **`nx-mcp`**. P2-4 added the **cinematic photo stack** (`settings.cinematic`: deferred SSR, SSAO, procedural IBL, volumetric fog/light shafts, FXAA, DOF, chromatic aberration, vignette), **telemetry-driven live HUD text** (`scene.overlays`), **alpha-blended scene materials** (`Material.alpha_mode` + holo veils), and the **Studio asset browser**. P2-5 adds a **fixed-step 60 Hz simulation clock** (`POST /api/runtime/control`, `GET /api/runtime/query`, `GET /api/runtime/measure`), a Studio **FIXED-STEP SIM** bar, and Talos-style MCP play tools (`nx_play_control`, `nx_play_tick`, `nx_play_query`, `nx_play_measure`; 19 tools total) — **simulation/query only; rendering is still the baked preview, not a real-time 60 fps viewport**. P2-6 adds the **editor viewport interaction slice** (Talos 0.8 editor guide: Selection/Outliner, Transform gizmos, Undo semantics): CPU click-to-select through the rendered image (`POST /api/pick`), world-axis **Move gizmo** with 0.1 m snapping / Ctrl off / Esc cancel / one-apply-one-undo, outliner eye visibility toggle (`entities.<id>.hidden`), and MCP `nx_pick` (20 tools). **Move only, single selection, AABB picking, PNG viewport — not the full Talos editor.** P2-7 restyles Studio after the **Talos 0.8.3 editor guide** (*The interface / The shell / The theme*): Talos reference palette (`#1A1A1A` window, `#242424` panels, `#1C1C1C` header, `#383838` border, `#2C7FE8` blue accent, orange selection, 12.5px body, 3px radii), menubar `文件/编辑/视图/窗口/帮助`, one-row toolbar with centred transport, full-height right **OUTLINER · DETAILS** column, bottom **drawer** (提示/审核/状态, resizable/collapsible, auto-switch to Review on pending) spanning the viewport only, full-width statusbar, viewport scene/selected-id overlay and Getting-started card. **Web approximation of the native Talos shell** — viewport is still a PNG, no follow-panel re-render/live streaming. P2-8 completes the transform tools after Move: **Rotate** (3 axis rings + dashed view ring, 10° snap, world/local quaternion composition) and **Scale** (axis square handles, always local axes, 0.25× snap factor), a viewport **gizmo toolstrip** (选择 Q / 移动 W / 旋转 E / 缩放 R / 世界·局部 X / 吸附 ON-OFF / `0.1 m · 10° · 0.25×`), Ctrl-invert snapping, ghost preview, Esc cancel, one-apply-one-undo. Still **single selection, entity-origin pivot**, no plane/centre handles or uniform scale. Real-time frame streaming, viewport camera navigation, multi-select/group/pivot gizmos, sequencer, workspace/projects, skeletal animation, audio and UI remain next; local LLM is interface-only and not claimed as working. This is an early, honest foundation — not a full game engine. See [DESIGN_V4.md](docs/design/DESIGN_V4.md), [DIGITAL_TWIN.md](docs/design/DIGITAL_TWIN.md) and [TALOS_ANALYSIS_AND_PLAN.md](docs/design/TALOS_ANALYSIS_AND_PLAN.md).

---

## Demos

Several runnable / viewable demos live in [`demos/`](demos/README.md) and are hosted on GitHub Pages:

| Demo | What it shows |
|---|---|
| **01 · Warm Edit** | Real DeepSeek `deepseek-flash` tool call warms lights/materials and renames the hero cube — 32.23% pixels changed (74,263 / 230,400), MAE 7.87; attempts 1 |
| **02 · Cool Makeover** | Real `deepseek-v4-pro` restyles the same scene cold — 33.63% pixels changed, MAE 7.75; compare two model outcomes |
| **03 · Tidal Shift** | A hand-written 7-op batch (no LLM): spawns orb/lantern/glacier, edits transforms and materials — 36.66% pixels changed |
| **04 · Scene Gallery** | Three original 960×540 scenes rendered by the nx headless renderer (Amber Atelier / Neon Tidal / Daylight Study) + Daylight→Dusk lighting pass |
| **05 · History Story** | Studio real-backend screenshots: prompt → review → accept → checkpoint → restore; mock planner + real backend, not a real-LLM screenshot |
| **06 · Animation Showcase** | 24-frame baked property animation: bouncing cube, orbiting orb, pulsing capsule, wobbling torus, floating sign — Studio scrub + animator editor |
| **07 · Digital Twin Showcase** | Imported multi-part GLB pump station (26 nodes / 22 primitives), PBR-factor materials, telemetry markers + scanner ring, live Studio MODEL editor and 20-frame runtime preview |
| **08 · Digital Twin Pump Hall** | Flagship indoor scene: 3 blue pump trains, 592-node GLB, 22 procedural textures, wet floor, floating HUD cards + Digital Twin Station panel, holographic rings, cinematic SSR/SSAO/IBL/fog/DOF stack, live HUD values (40→94 C), alpha holo veils and 20-frame red-alert peak; 1440×810 |

Start the live, interactive version locally with one command:

```powershell
# from the repository root (Windows; Rust 1.97.1 toolchain is selected by rustup override)
.\start-studio.ps1
# -> builds + starts http://127.0.0.1:4180/ ; if DSH's DEEPSEEK_API_KEY is present locally it is
#    loaded into the server process environment only (never printed or written).
#    -NoKey forces the offline mock; -Stop stops; -Port 4181 picks another port.
#    By default the last saved project resumes after a restart; -Fresh resets it,
#    -Scene demos\scenes\neon-tidal.json opens a demo scene, -NoPersist disables saving.
#
# Runtime preview demo (Play / Pause / Step with a baked 16-frame orbit animation):
.\start-studio.ps1 -Scene demos\scenes\orbit-showcase.json
#
# Property-animation demo (keyframed clips + animators + time-line scrub):
.\start-studio.ps1 -Scene demos\scenes\animation-showcase.json
#
# Digital-twin demo (imported GLB pump station, telemetry markers, runtime scan ring):
.\start-studio.ps1 -Scene demos\scenes\digital-twin-showcase.json
#
# Flagship indoor pump hall (HDR/Bloom + holographic HUD + telemetry alert; 1440×810):
.\start-studio.ps1 -Scene demos\scenes\digital-twin-pump-hall.json
#
# Pattern / new-primitive visual demo (checker floor, torus, cone, capsule, unlit neon cube):
.\start-studio.ps1 -Scene demos\scenes\pattern-gallery.json
```

Walkthrough: [docs/nx/USER_GUIDE.md](docs/nx/USER_GUIDE.md).

External AI assistants can drive the running Studio through MCP:

```powershell
cargo build -p nx_mcp
.\target\debug\nx-mcp.exe --url http://127.0.0.1:4180   # stdio MCP; see crates/nx_mcp/README.md
```

> ⚠️ DSH key auto-load is a convenience for this workstation. On other machines set `DEEPSEEK_API_KEY` in the environment before `.\start-studio.ps1`; otherwise the offline mock planner is used. The server binds `127.0.0.1` only and has no auth — do not expose it publicly.

---

## What works today

- **Scene & transactional commands** — JSON scene model with validation, stable error codes/paths/hints; command batches (`spawn / delete / set / set_transform / set_light / set_material / rename`), revision + monotonic-generation CAS, dry-run, atomic rollback, undo/redo/restore, schema-aware `set`.
- **Strict scene JSON / robust parsing** — `Scene::from_json_str` and `set` reject array-positional struct filling (`[]`, `settings: []`, `entities.hero: []`, …) and duplicate object keys instead of silently defaulting / last-wins. (`CommandBatch::parse` and `nx_llm_api` configs still follow serde's lax behaviour; see KNOWN_ISSUES.) The mock HTTP server in provider tests was also made deterministic (blocking accept) after a Windows-only flake hunt.
- **LLM layer** — unified streaming/tool/usage/error API; OpenAI-compatible adapter with a DeepSeek profile (`reasoning_content` separation, tool-call deltas, `/models`, timeouts); strict API types. **Real DeepSeek verified** with `deepseek-flash` and `deepseek-v4-pro`.
- **Render feedback** — headless Bevy renderer for JSON scenes → PNG: `cube/sphere/plane/cylinder/cone/torus/capsule`, **glTF 2.0 / GLB model assets** via `Entity.model` (node hierarchy + PBR factors + PBR textures), **scene-material image textures**, standard PBR-ish material with optional **procedural patterns** (`checker/stripes/grid/dots` via in-engine 256² textures) and `unlit`, directional + point lights, perspective camera; plus an image diff. See [RFC-0007](docs/rfcs/0007-materials-and-primitives.md), [RFC-0009](docs/rfcs/0009-model-assets.md) and [P2_2_REPORT](docs/nx/P2_2_REPORT.md).
- **Studio v2 (operable console)** — four panes: Viewport + Scene panel, Prompt/Console, Review & History, Status. Direct entity/material/light/camera/resolution edits, LLM prompts with human review, undo/redo, checkpoints, model picker, usage counters, conflict handling; real backend `nx-studio-server` (SceneStore + DeepSeek/mock + render + diff).
- **Project persistence & diagnostics (P2-1 start)** — Studio auto-saves the current scene, checkpoints, recent audit log, usage counters and selected model to `out/studio/project_state.json` and resumes them on restart; `GET /api/persistence` and `GET /api/diagnostics` expose state, timings and error counters. **Not restored:** undo/redo stacks and `generation` (they reset; the UI shows a resume notice). `--fresh` / `-Fresh`, `--no-persist` / `-NoPersist`, `--state-file` are available. See [P2_1_REPORT](docs/nx/P2_1_REPORT.md).
- **Runtime preview (P2-1, baked frames)** — optional `runtime {fps, duration_s, loop}` + per-entity `motion {spin_deg_per_s, orbit}`; deterministic transform math; `nx_bevy_render` bakes a frame sequence in one Bevy app (`nx_render_sequence`); Studio adds **Play / Pause / Step / Reset / scrub** over `/api/runtime` + `/api/runtime/preview` (16 frames ≈ 4.3–4.7 s for the 640×360 orbit demo) and Motion/Runtime editors (`set entities.<id>.motion`, `set runtime`). It is a **baked preview, not a real-time 60 fps loop**: no physics/input yet. See [RFC-0006](docs/rfcs/0006-runtime-preview.md) and [P2_1_RUNTIME_REPORT](docs/nx/P2_1_RUNTIME_REPORT.md).
- **Property animation (P2-2, first increment)** — `animations.<clip>` with transform `translation / rotation_euler_deg / scale` tracks, per-key `linear / step / smooth` easing, clip/animator loop + speed, per-entity `animator`; schema validation `E012`, schema-aware `set` for the whole map / clip sub-paths / animator paths, deterministic sampling in `entity_transform_at`, runtime prompt + Studio **ANIMATION** editor and **scrub** slider. `nx_render_sequence` bakes all 24 frames of the showcase demo; design/limits in [RFC-0008](docs/rfcs/0008-property-animation.md) and [P2_2_ANIMATION_REPORT](docs/nx/P2_2_ANIMATION_REPORT.md).
- **Model assets (P2-2, first asset increment)** — `entities.<id>.model = {path, material?, cast_shadow?}` references a glTF 2.0 `.gltf` / `.glb` under `assets/`; `E013` path validation, optional scene-material override, renderer imports the default scene + flattens node transforms into entity children, PBR factors (`baseColorFactor`, metallic, roughness, emissive, unlit, double-sided). Schema-aware `set` (whole/null/sub-paths), Studio **MODEL** editor, LLM prompt, mock validation, digital-twin demo. Design/limits in [RFC-0009](docs/rfcs/0009-model-assets.md) and [P2_2_MODEL_ASSETS_REPORT](docs/nx/P2_2_MODEL_ASSETS_REPORT.md).
- **glTF material textures (P2-2, textures follow-up)** — decoded glTF images now map to `StandardMaterial` baseColor / metallicRoughness / normal / occlusion / emissive textures (sRGB vs linear, UV0/UV1, TANGENT import + generated tangents, decoded-image cache); GLB-embedded and `.gltf` external images work, and the generated twin GLB embeds a procedural telemetry-screen baseColor+emissive texture. See [RFC-0010](docs/rfcs/0010-gltf-textures.md) and [P2_2_TEXTURES_REPORT](docs/nx/P2_2_TEXTURES_REPORT.md).
- **Scene material image textures (P2-2)** — `Material` gains optional `base_color_texture`, `metallic_roughness_texture`, `normal_texture`, `occlusion_texture`, `emissive_texture` (`assets/...` PNG/JPEG, `E013`, pattern conflict `E008`, `set`/null, 240-byte path rules); renderer preflights/loads them into `StandardMaterial` with sRGB/linear formats and primitive tangent generation; Studio material editor has five texture inputs; prompt + mock + 23-assert real-browser E2E. The digital-twin demo now has 14 entities / 7 materials: the plinth uses four generated deck maps and a new `telemetry_board` uses an external baseColor+emissive screen PNG. See [RFC-0011](docs/rfcs/0011-material-textures.md) and [P2_2_MATERIAL_TEXTURES_REPORT](docs/nx/P2_2_MATERIAL_TEXTURES_REPORT.md).
- **Telemetry channels + material bindings (P2-2)** — `Scene.telemetry` time-series channels (`samples`, `linear`/`step`, unit) and `Scene.bindings` mapping channel values via `input` → `from`/`to` to `material.base_color|emissive|metallic|roughness`; `E014` validation, schema-aware set/subpaths, diff flags, prompt/mock; renderer samples bindings per baked preview frame while static renders stay authored. Digital-twin demo adds 2 channels + 3 bindings (bearing temperature → cyan sensor + board → red, step valve state → amber sensor), 20-frame re-bake and a new telemetry browser E2E **9/9**. See [RFC-0012](docs/rfcs/0012-telemetry-bindings.md) and [P2_2_TELEMETRY_REPORT](docs/nx/P2_2_TELEMETRY_REPORT.md).
- **Indoor pump hall flagship + opt-in HDR/Bloom (P2-3)** — new independent `demos/scenes/digital-twin-pump-hall.json` (21 entities / 12 scene materials / 2 channels / 3 bindings / 20 frames, 1440×810) over `north_booster_hall.glb` (592 nodes / 37 meshes / 27 materials / 9 images) and 22 generated PNGs under `assets/textures/nx/facility/`. `settings.bloom` defaults false and is the only post-processing path (HDR + `Bloom::NATURAL` + TonyMcMapface); Studio has an HDR+Bloom checkbox. HUD A + station tint red and HUD C amber at the 1.0 s telemetry peak; frame 0 is byte-identical to the static image. See [RFC-0013](docs/rfcs/0013-bloom-and-pump-hall.md) and the [P2_3 report](docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md).
- **Cinematic photo stack + live HUD + alpha (P2-4)** — `settings.cinematic` (default false) enables deferred `ScreenSpaceReflections` + `ScreenSpaceAmbientOcclusion`, procedural `EnvironmentMapLight` IBL, `VolumetricFog` + `VolumetricLight` + hall `FogVolume`, HDR/Bloom, FXAA, Bokeh `DepthOfField`, chromatic aberration and vignette. `scene.overlays` draws telemetry-bound text with a built-in 5×7 pixel font after the 3D pass (HUD A + station show live 40→94 C and turn red at the peak); `Material.alpha_mode: "blend"` enables forward-pass transparency (`holo_veil` + 4 sheets). Cinematic on vs off changes 76.87% of pixels; frame 0 vs peak 19.14% (SSR is stochastic so static vs frame0 differs 1.94% / MAE 0.24). Hall is now 25 entities / 13 materials / 2 overlays. See [RFC-0015](docs/rfcs/0015-cinematic-overlays-alpha.md) and [P2_4 report](docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md).
- **Asset browser (P2-4, P0-C first slice)** — server `GET /api/assets` (300 assets: 31 models / 269 textures; 30 NX-first; dimensions/GLB counts) + `GET /api/asset-file?path=assets/...` (read-only thumbnail bytes; canonical path containment + extension allow-list). Studio fourth Scene tab `资产`: search, kind filter, NX-only default, lazy thumbnails, **设为实体模型** / **应用到材质贴图槽** via the normal apply CAS (undoable), copy path. MCP adds `nx_list_assets`. Real-Chrome asset E2E **14/14**; legacy E2E **58/58**. See [RFC-0016](docs/rfcs/0016-asset-browser.md).
- **Fixed-step 60 Hz runtime clock + play/query/measure (P2-5)** — `RuntimeClock` in Studio server: monotonic `tick`, `sim_time_s = tick/60`, loop-wrapped/clamped `time_s`; `play` advances whole ticks from wall time, `step` pauses and advances exactly N ticks, `seek`, `reset`; reset on any scene change/preview invalidation/restart (never persisted). `GET /api/runtime/query` returns clock + preview frame mapping + all telemetry channel values + transforms of motion/animator entities; `GET /api/runtime/measure` returns 16.667 ms tick budget, last preview bake ms/avg per frame and recent transaction timings (not live GPU timing); `POST /api/runtime/control` accepts the five strict actions. Studio adds an amber **FIXED-STEP SIM · 60 HZ** bar (poll 500 ms; SIM 播放/暂停/`+1 tick`/重置) clearly separate from the baked-preview bar. MCP adds `nx_play_control`, `nx_play_tick`, `nx_play_query`, `nx_play_measure` (19 tools). No per-tick rendering yet — true real-time 60 fps viewport is still the main gap. See [RFC-0017](docs/rfcs/0017-runtime-clock-play-query.md) and [P2_5 report](docs/nx/P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md).
- **Editor viewport picking + Move gizmo + visibility (P2-6)** — Talos 0.8 editor-guide-informed first interaction slice: `POST /api/pick` CPU raycast through the active camera at normalized rendered-image coords (primitive AABBs; glTF/GLB scene bounds from POSITION min/max × node transforms, cached; hidden/camera/light skipped; entity-level, pump hall = one `pump_hall` hit). Studio overlay is aligned to the letterboxed image: selection ring/label, world-axis **X/Y/Z Move gizmo**, drag plane math with ghost preview, **0.1 m grid snapping** (Ctrl off, Esc cancel), **one apply per drag** (`set entities.<id>.transform.translation`, normal CAS/After/Diff/undo). Outliner **eye toggle** writes `entities.<id>.hidden` (undoable; renderer + picker honour it). MCP adds `nx_pick` (**20 tools**). Deliberately **not** the full Talos editor: Move only, single selection, AABB picking, no viewport camera navigation/rotate/scale/multi-select/box select. See [RFC-0018](docs/rfcs/0018-viewport-picking-and-move-gizmo.md) and [P2_6 report](docs/nx/P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md).
- **Talos-referenced editor shell + theme (P2-7)** — read of Talos 0.8.3 editor guide (*The interface / The shell / The theme*; see [RFC-0019](docs/rfcs/0019-talos-editor-shell-and-theme.md)): Studio rebuilt into menubar (`文件/编辑/视图/窗口/帮助` with real popover actions) → one-row toolbar (`撤销/重做`, 资产/导入, centred Play/Step/Reset + mode, project/settings) → full-height right **OUTLINER · DETAILS** column (336 px; entity list over inspector; 4 tabs) → **drawer** (提示/审核/状态; 320→ default 292 px; resizable + collapsible; auto-switch to Review on pending, Reject→Prompt) spanning only the viewport → full-width statusbar (drawer buttons, play line, rev/gen, service, saved, links). Reference palette: `#1A1A1A` window / `#242424` panel / `#1C1C1C` header / `#383838` border / `#1E1E1E` field / `#3C3C3C` control, text `#DCDCDC` / `#9E9E9E` / `#6B6B6B`, accent blue `#2C7FE8`, selection orange `#F0A030`, 12.5 px body, 3 px radii. Viewport top-left overlay scene title + orange selected id; dismissible GETTING STARTED card. **Studio remains a web approximation of Talos' native egui shell; PNG viewport unchanged.** See [P2_7 report](docs/nx/P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md).
- **Editor transform tools: Move + Rotate + Scale + space/snap (P2-8)** — viewport **gizmo toolstrip** per Talos *Transform gizmos*: 选择 Q / 移动 W / 旋转 E / 缩放 R, 世界/局部 (X), 吸附 ON/OFF + readout `0.1 m · 10° · 0.25×`; W/E/R/Q shortcuts ignored while typing; Q keeps selection marker and hides handles. Move arrows (world/local, 0.1 m grid; world absolute/local delta snap); **Rotate** 3 projected axis rings + dashed screen view ring, 10° angle snap, world `qΔ⊗q0` / local `q0⊗qΔ` → Euler YXZ; **Scale** local-only axis lines + square handles, 0.25× step factor, min 0.25 snapped / 0.01 unsnapped; ghost preview, Ctrl inverts snap, Esc/pointercancel cancels, one drag = one standard apply/undo of translation / rotation_euler_deg / scale. **Still single-select/entity-origin pivot; no plane squares, uniform centre, multi-select/group transforms, surface/vertex snap, locks, Alt-duplicate.** See [RFC-0020](docs/rfcs/0020-transform-tools-rotate-scale-space-snap.md) and [P2_8 report](docs/nx/P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md).
- **`nx-mcp` agent bridge (P2-3/P2-4/P2-5/P2-6)** — new `nx_mcp` crate: stdio MCP (JSON-RPC 2.0) → local Studio HTTP. 20 tools cover scene/state reads, `nx_apply` with the same revision/generation CAS (optional auto-snapshot; stale CAS is a tool error), undo/redo, checkpoint/restore, baked runtime preview, play/tick/query/measure, viewport `nx_pick`, MCP image-content screenshots, model list/select, diagnostics/usage, asset listing. Deliberately no file/exec/arbitrary-URL tools. 10 unit tests + 33-check real-backend smoke (P2-3; apply→verify→undo, checkpoint→restore, image, 16 preview frames). See [RFC-0014](docs/rfcs/0014-mcp-agent-bridge.md) and [crates/nx_mcp/README.md](crates/nx_mcp/README.md).
- **LLM tool-loop demo** — `nx_llm_loop_demo`: prompt → `apply` tool → validate → render before/after → image diff → undo.
- **GGUF foundation** — zero-dependency GGUF v2/v3 reader (`nx_gguf`): metadata, tensor directory, on-demand dequantization F32/F16/Q4_0/Q8_0, architecture/tokenizer helpers, real-model smoke; **Q4_K/Q5_0/Q6_K dequantization, tokenizer, KV cache, sampler and kernels are not implemented**.
- **Local LLM interface (interface-only)** — `nx_llm_local` reserves the `ProviderAdapter` surface and model catalogue (`local/*` is marked `interface_only` and cannot be selected). No local inference is claimed or tested this phase. See [RFC-0005](docs/rfcs/0005-local-llm-interface.md).

**Not yet implemented** (design in [DESIGN_V4.md](docs/design/DESIGN_V4.md) and the [Talos plan](docs/design/TALOS_ANALYSIS_AND_PLAN.md)): a **live rendered** fixed-step runtime loop / real-time 60 fps viewport (P2-5 adds a 60 Hz simulation clock + play/query/measure APIs, but Play/Pause/Step still plays **baked** motion/animation frames; no frame is rendered per tick; motion-less scenes still use the before/after still comparison), live frame streaming, audio/font assets, asset uploads/shared library/GLB thumbnails, viewport camera navigation, multi-select/box-select/group transforms, move plane/screen handles, uniform scale, pivot editing, surface/vertex snapping, submesh picking, sequencer/camera shots, workspace/projects, glTF sampler/alphaMode, glTF skins/morphs/animation, skeletal/morph animation or blending/state machines/IK, physics, runtime UI, networking, scripting VM, replay beyond the minimal diagnostics/query endpoints, build tooling, Bevy wasm build + browser verification, Gateway/multi-user, full undo-history persistence / project files. Renderer now has opt-in IBL/SSR/SSAO/volumetric fog/DOF/chromatic aberration/vignette and scene-material alpha blend; still no ray tracing/GI, authored HDRI/light-probe IBL, temporal SSR denoise (TAA blurred HUD and was removed), glTF alphaMode, colour grading/exposure UI, 2D, particles, terrain or custom shaders. HUD overlays cover only two temperature cells; there is no general 3D text/UI system yet.

---

## Architecture (crates)

| Crate | Role |
|---|---|
| `nx_scene` | JSON scene model, validation (codes/paths/hints), semantic diff |
| `nx_commands` | Command batches, revision + generation CAS, dry-run, rollback, undo/redo/restore, schema-aware `set` |
| `nx_llm_api` | Unified LLM vocabulary + `ProviderAdapter` (`id / chat_stream / list_models / probe`, streaming events, tools, reasoning, usage, errors) |
| `nx_llm_provider_openai` | OpenAI-compatible adapter with DeepSeek profile; SSE parsing, tool deltas, `/models`, timeouts; mock-server tests |
| `nx_cli` | `nx validate / apply / diff` (text or `--json`) |
| `nx_bevy_render` | Headless scene → PNG via Bevy offscreen `Screenshot` |
| `nx_image_diff` | PNG diff metrics + highlight image |
| `nx_llm_compute` | P0 spike: chunked WGSL GEMV on Bevy's shared `RenderDevice` with async readback |
| `nx_demo` | End-to-end tool loop (mock or DeepSeek → apply → render → diff → undo) |
| `nx_studio_server` | Real HTTP backend for Studio v2 (SceneStore, provider tool loop, render/diff, redo/checkpoint/restore, models, usage, read-only asset inventory/file endpoints) |
| `nx_mcp` | Stdio MCP bridge (`nx-mcp`) to a running Studio: scene/state reads, CAS `nx_apply`, undo/redo, checkpoints, runtime preview, screenshots, models/diagnostics |
| `apps/studio` | Thin four-pane Studio frontend (vanilla HTML/CSS/JS) + Node mock server (offline demo only, no renderer) |
| `nx_gguf` | Zero-dependency GGUF v2/v3 reader + partial dequantization + metadata helpers |
| `nx_llm_local` | **Interface-only** local LLM provider stub (`local-wgpu`); no runtime yet |
| `nx_llm_compute` etc. | See `docs/nx/KNOWN_ISSUES.md` for the current gaps |

Fork discipline: Bevy lives under the original `crates/bevy_*`; our code is `crates/nx_*`, `apps/studio`, and docs. We do not modify Bevy crates; sync to upstream releases as needed.

Active CI is only [`.github/workflows/nx.yml`](.github/workflows/nx.yml). The upstream Bevy CI/automation workflows are preserved for reference under `.github/bevy-workflows/` but are **inactive** (moved out of `.github/workflows/`) so this fork's pushes do not run Bevy's release/docs/example jobs.

---

## Quick verification

```powershell
# core + plugins (no network/key/GPU except the Bevy integration tests)
cargo test -q -p nx_scene -p nx_commands -p nx_llm_api -p nx_llm_provider_openai -p nx_image_diff -p nx_gguf -p nx_demo -p nx_mcp
cargo test -q -p nx_studio_server --lib
cargo check -p nx_llm_local            # interface only, no local inference tests

# end-to-end LLM loop (mock when no key; set DEEPSEEK_API_KEY for real DeepSeek, default deepseek-flash)
cargo run -q -p nx_demo --bin nx_llm_loop_demo

# Studio with real backend (see USER_GUIDE)
.\start-studio.ps1 -NoKey

# Node mock UI only (no renderer)
cd apps\studio; node smoke-test.mjs
```

Latest verification (2026-12-20, Windows 11, Rust 1.97.1, RTX 3080 Ti / Vulkan):
**566 Rust tests passed / 5 ignored** across the previous 11 packages plus `nx_mcp` — exit 0 (previous 562; +4 P2-6: 2 ray-pick tests, 1 GLB-bounds test, 1 pick-body parser test); `nx_studio_server --lib` **140/140**; `nx_mcp` **10/10**; Node mock smoke **332/332**; GPU tests **4/4** (renderer unchanged since P2-4).
P2-8 transform tools (real Chrome, fresh orbit-showcase, `out/studio/verify/transforms-e2e/`): new `browser-transforms-e2e.mjs` **15/15** — toolstrip Select/Move/Rotate/Scale + World + `0.1 m · 10° · 0.25×`; World→Local redraws X along entity rotation, X key toggles back; E shows 3 rings + view ring; R shortcut ignored in a textarea; Q hides handles but keeps marker; Y-ring drag → world-Y rotation via CAS, 10° snap, X/Z unchanged; undo restores exact Euler; R → local X scale drag → 0.25× step factor, Y/Z unchanged; undo restores exact scale; snap toggle OFF/ON; no JS/console errors. Regressions: editor picking/Move E2E **13/13**, shell **25/25**, assets+SIM **18/18**, legacy **58/58**, mock **332/332**; Rust unchanged (566 / 5 ignored; server 140; MCP 10). Screenshots `docs/nx/screenshots/studio-editor-{transform-toolbar,rotate-gizmo,scale-gizmo}.png`. **Still single-select/entity-origin; no group/pivot/plane/uniform handles; PNG viewport, no live renderer.**
P2-7 Talos shell (real Chrome 1440×900, fresh server, orbit-showcase, `out/studio/verify/shell-e2e/`): new `browser-shell-e2e.mjs` **25/25** — menubar 5 items; one-row toolbar with Undo + centred transport + project; right column beside viewport full-height to statusbar; drawer only under viewport; statusbar full width; computed theme `rgb(26,26,26)` / `rgb(36,36,36)` / `rgb(28,28,28)` / `rgb(56,56,56)` / accent `rgb(44,127,232)` / text `rgb(220,220,220)` / 12.5 px; OUTLINER,DETAILS + 4 tabs; viewport orange selected id `rgb(240,160,48)`; drawer tabs/statusbar/Window→状态; Esc closes menus; start card close/reopen; toolbar Settings/Assets; drawer collapse/expand + splitter drag; pending prompt auto-switches to visible Review, Reject back to Prompt; no JS/console errors. Regressions: editor picking/gizmo E2E **13/13**, assets+SIM **18/18**, legacy **58/58**, mock **332/332**; Rust unchanged (566 / 5 ignored; server 140; MCP 10). Screenshots `docs/nx/screenshots/studio-talos-editor-*.png`. **Web approximation of Talos shell; PNG viewport, no live renderer.**
P2-6 editor E2E (`browser-editor-e2e.mjs`, real Chrome, fresh orbit-showcase, `out/studio/verify/editor-e2e/`): **13/13** — selection marker + X/Y/Z handles; outliner selects sphere then real image click selects `hero_cube` via `POST /api/pick`; X drag applies `hero.transform.translation [-0.2,0.8,0] → [1.0,0.8,0]` rev1, snapped to 0.1 m, Y/Z unchanged, After shown; UI undo restores exact; eye toggle writes `hidden=true`, hidden excluded from pick, undo restores visibility + pickability; no JS/console errors. Live hall pick → `pump_hall` (model, tested 19). Regressions: assets+SIM E2E **18/18**, legacy Studio E2E **58/58**. **Still a PNG viewport, Move-only, single-select, AABB-level picking — not the full Talos editor.**
P2-5 fixed-step clock (real backend, digital-twin-showcase): query tick 0 / bearing_temp 40 / valve 0 / `scanner_ring`; **step 60** → tick 60 / 1.0 s / frame 10 / temp **94** / valve **1**; **play** + 350 ms → tick 82 (t 1.366667), **pause** leaves tick stable; **measure** tick_budget **16.667 ms**, preview frames 20; **reset** → 0. Real-Chrome assets+SIM E2E **18/18** (14 asset checks + SIM bar visible, `+1 tick`=1, play/pause, reset=0); legacy Studio E2E **58/58**; Studio SIM bar screenshot `docs/nx/screenshots/studio-runtime-sim-bar.png`. **Rendering is still the baked preview; the clock does not render per tick — no real-time 60 fps claim.**
P2-4 visual baseline (renderer unchanged): cinematic off vs on **76.87%** px, MAE 9.86; static vs frame 0 **1.94%**, MAE 0.24 (stochastic SSR); frame 0 → peak **19.14%** / MAE 2.66, HUD A + station live text **40→94 C** red, HUD C amber; hall 25 entities / 2 overlays / cinematic true; runtime preview 20/20. Other P2-2 browser E2Es (model 18, material 23, telemetry 9, animation 13) were last green on `50515321621` and not re-run.
Previous baseline evidence also includes real server `smoke.ps1` **247/247**, real-GPU runtime preview `runtime-smoke.ps1` **62/62**, two teammate-run UI walkthroughs 26/26 and 35/35, demo gallery acceptance **42/42**, and an earlier real DeepSeek Studio live script **38/38** (DSH key; evidence under `out/studio/verify/`, not committed).
Animation demo: `animation-showcase.json` → 24 baked 640×360 frames (`out/animation_preview_check/`), contact sheet + Studio scrub/editor screenshots in `docs/nx/screenshots/`.
New visual regression: old scenes (amber-atelier / daylight-study / minimal) changed=0/MAE=0 vs pre-P2-2 binaries; orbit sequence 16/16 frame SHA-256 unchanged; pattern-gallery 960×540 `out/visual_check/pattern-gallery.png` (257,697 B).
GitHub Actions `nx-ci` on the P2-8 push (run `50581406405`, commit `fe577be`) passed all 5 jobs: core tests on Ubuntu + Windows, Bevy integration crates, wasm32 check, and Studio mock smoke (332 assertions). The previous P2-7 push (run `50559066704`, commit `581bc0c`), P2-6 push (run `50555671605`, commit `fc37b48`), P2-5 push (run `50526687740`, commit `0826210`), P2-4 push (run `50524911158`, commit `e4b8fe7`), P2-3 push (run `50520359731`, commit `440727c`) and P2-2 telemetry push (run `50515321621`, commit `8a31efd`) also passed 5/5.
Two real DeepSeek demo runs (Lead-run: `deepseek-flash` warm, `deepseek-v4-pro` cool; one paid request each) are in `demos/live-warm` and `demos/live-cool`.
**GitHub Actions is now real:** `.github/workflows/nx.yml` runs on GitHub and passes all 5 jobs — Studio mock smoke (158 assertions), nx core tests (Ubuntu + Windows), nx Bevy integration tests (no GPU; includes `nx_studio_server --lib` and `nx_bevy_render` CPU tests), and wasm32 check of the core/model crates — latest runtime run `50076930882` (run `50054228554` was the first success). Upstream Bevy CI workflows were moved to `.github/bevy-workflows/` (inactive) so only NX CI runs. Bevy-engine wasm build + browser verification is still **not verified**.

---

## Documentation

- [USER_GUIDE](docs/nx/USER_GUIDE.md) — how to run and operate Studio v2
- [DIGITAL_TWIN](docs/design/DIGITAL_TWIN.md) — **digital-twin-first product direction + capability roadmap**
- [TALOS_ANALYSIS_AND_PLAN](docs/design/TALOS_ANALYSIS_AND_PLAN.md) — Talos Engine 0.8.3 study, NX gap analysis and P0–P4 roadmap (MCP bridge → asset browser/editor 3 → runtime/data → quality)
- [P2_3_PUMP_HALL_AND_MCP_REPORT](docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md) — flagship indoor pump hall + optional HDR/Bloom + `nx-mcp` agent bridge
- [P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT](docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md) — cinematic SSR/SSAO/IBL/volumetric/lens stack, live HUD text, alpha blending, asset browser
- [P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT](docs/nx/P2_5_RUNTIME_CLOCK_AND_PLAY_QUERY_REPORT.md) — fixed-step 60 Hz simulation clock, play/query/measure APIs, SIM bar, MCP play tools
- [P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT](docs/nx/P2_6_EDITOR_VIEWPORT_PICKING_AND_GIZMO_REPORT.md) — viewport picking, world-axis Move gizmo, snapping, visibility toggle, `nx_pick`
- [P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT](docs/nx/P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md) — Talos 0.8.3 editor-referenced shell layout, Outliner/Details right column, drawer, toolbar, statusbar and theme
- [P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT](docs/nx/P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md) — Rotate/Scale gizmos, World/Local, 10°/0.25× snap, W/E/R/Q, gizmo toolstrip
- [nx_mcp README](crates/nx_mcp/README.md) — MCP client config, tool table, security/limits, real-backend smoke
- [Asset browser E2E](crates/nx_studio_server/scripts/browser-assets-e2e.mjs) — real Chrome check (asset tab, texture/model apply, undo)
- [Editor E2E](crates/nx_studio_server/scripts/browser-editor-e2e.mjs) — real Chrome check (image pick, Move gizmo drag + snap, apply/undo, eye visibility)
- [Talos shell E2E](crates/nx_studio_server/scripts/browser-shell-e2e.mjs) — real Chrome check (menubar, toolbar, right column/drawer geometry, palette, tabs, collapse/resize, prompt→Review→Reject)
- [Transform tools E2E](crates/nx_studio_server/scripts/browser-transforms-e2e.mjs) — real Chrome check (W/E/R/Q, World/Local, Rotate rings, Scale handles, snapping, apply + undo)
- [P2_2_TELEMETRY_REPORT](docs/nx/P2_2_TELEMETRY_REPORT.md) (telemetry channels + material bindings), [P2_2_MATERIAL_TEXTURES_REPORT](docs/nx/P2_2_MATERIAL_TEXTURES_REPORT.md) (scene material image textures + demo), [P2_2_TEXTURES_REPORT](docs/nx/P2_2_TEXTURES_REPORT.md) (glTF material textures), [P2_2_MODEL_ASSETS_REPORT](docs/nx/P2_2_MODEL_ASSETS_REPORT.md) (glTF/GLB model assets + Studio + digital-twin demo), [P2_2_ANIMATION_REPORT](docs/nx/P2_2_ANIMATION_REPORT.md) (property clips + animator + scrub), [P2_2_REPORT](docs/nx/P2_2_REPORT.md) (strict scene JSON + new primitives / procedural patterns / unlit + Studio editing), [P2_1_RUNTIME_REPORT](docs/nx/P2_1_RUNTIME_REPORT.md) (baked runtime preview + motion/runtime editing), [P2_1_REPORT](docs/nx/P2_1_REPORT.md) (persistence/diagnostics + public demos + GitHub publication), [P2_REPORT](docs/nx/P2_REPORT.md), [P1_REPORT](docs/nx/P1_REPORT.md), [P0_REPORT](docs/nx/P0_REPORT.md) — phase reports
- [KNOWN_ISSUES](docs/nx/KNOWN_ISSUES.md) — open issues and limitations
- [DESIGN_V4](docs/design/DESIGN_V4.md) — **current full design baseline** (capability map for 13 subsystems, local-LLM interface, model layer/Gateway, Studio v2, roadmap)
- Design history: [DESIGN_V3](docs/design/DESIGN_V3.md) (editor-less product), [V2](docs/design/DESIGN_V2.md), [V1](docs/design/DESIGN_V1.md), [MODEL_LAYER](docs/design/MODEL_LAYER.md), [DECISIONS](docs/design/DECISIONS.md) — older docs are historical where V4 corrects them
- RFCs: [0001 architecture](docs/rfcs/0001-engine-architecture.md) · [0002 commands](docs/rfcs/0002-command-transactions.md) · [0003 model layer](docs/rfcs/0003-llm-model-layer.md) · [0004 Studio v2 API](docs/rfcs/0004-studio-operable-api.md) · [0005 local LLM interface](docs/rfcs/0005-local-llm-interface.md) · [0006 runtime preview](docs/rfcs/0006-runtime-preview.md) · [0007 materials & primitives](docs/rfcs/0007-materials-and-primitives.md) · [0008 property animation](docs/rfcs/0008-property-animation.md) · [0009 model assets](docs/rfcs/0009-model-assets.md) · [0010 glTF textures](docs/rfcs/0010-gltf-textures.md) · [0011 scene material textures](docs/rfcs/0011-material-textures.md) · [0012 telemetry bindings](docs/rfcs/0012-telemetry-bindings.md)
- [0013 bloom + pump hall](docs/rfcs/0013-bloom-and-pump-hall.md) · [0014 MCP agent bridge](docs/rfcs/0014-mcp-agent-bridge.md)
- [0015 cinematic + overlays + alpha](docs/rfcs/0015-cinematic-overlays-alpha.md) · [0016 asset browser](docs/rfcs/0016-asset-browser.md)
- [0017 runtime clock + play/query/measure](docs/rfcs/0017-runtime-clock-play-query.md)
- [0018 viewport picking + move gizmo](docs/rfcs/0018-viewport-picking-and-move-gizmo.md)
- [0019 Talos-style editor shell + theme](docs/rfcs/0019-talos-editor-shell-and-theme.md)
- [0020 transform tools: rotate, scale, space, snap](docs/rfcs/0020-transform-tools-rotate-scale-space-snap.md)
- [Studio backend README](crates/nx_studio_server/README.md) · [Studio frontend README](apps/studio/README.md) · [nx_llm_local README](crates/nx_llm_local/README.md) · [nx_gguf README](crates/nx_gguf/README.md)
- [Demo gallery README](demos/README.md) — per-demo data, provenance and reproduction commands

---

## Fork & license

This repository is built on [Bevy](https://github.com/bevyengine/bevy) at **v0.20.1** (upstream commit `a0577b5`), default branch `main`, with the `upstream` remote pointing to `bevyengine/bevy`. Original Bevy code and assets remain under their original licenses (MIT OR Apache-2.0; see `LICENSE-MIT`, `LICENSE-APACHE` and `CREDITS.md`). Our `nx_*` crates are MIT OR Apache-2.0.

**Publication note:** the development checkout was a shallow Bevy clone, which GitHub rejects on push because the boundary commit's parent is absent. For publication the Bevy v0.20.1 tree was imported as a parentless snapshot commit (message: *Import Bevy v0.20.1 base snapshot…*), and the NX commits were replayed on top. The commit hashes cited in phase reports have been updated to this published `main` history; Bevy's own git ancestry before that snapshot is not included in this repository (use `upstream` to fetch it).

API keys are never stored in this repository. Local convenience scripts may read the current machine's DSH credentials into a child process environment only; nothing is logged or committed.
