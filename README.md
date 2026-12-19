# NX — an AI-native rendering engine for digital twins & games

> **The LLM is the editor.** Scenes are plain JSON. Changes go through a reviewable, transactional tool loop: `apply → validate → render → image diff → undo`. A thin four-pane **Studio** lets you prompt, inspect, and directly edit the scene — and see the result.
>
> **Direction (2026-12-19): digital-twin-first, game-capable.** NX is an AI-native rendering engine for digital twins — equipment, production lines, buildings and sites — and reuses the same core for games. See [DIGITAL_TWIN.md](docs/design/DIGITAL_TWIN.md) for the capability map and roadmap.
>
> **Talos study + first agent slice (2026-12-20):** [TALOS_ANALYSIS_AND_PLAN.md](docs/design/TALOS_ANALYSIS_AND_PLAN.md) compares Talos Engine 0.8.3's agent-first editor/MCP/asset/material workflows with NX and sets the next phases. The first slice is **`nx-mcp`** (stdio MCP bridge to Studio: read → apply with revision/generation CAS → verify/screenshot → undo/checkpoint/restore) plus the **indoor pump-hall flagship** and opt-in **HDR/Bloom**. See [P2_3 report](docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md).

Built on a fork of **Bevy 0.20.1 / wgpu 30** (Rust 1.97.1), with every engine capability added as our own `nx_*` crates. No Bevy crate has been modified.

<p align="center">
  <img src="docs/nx/screenshots/studio-v2-deepseek.png" alt="NX Studio v2 connected to DeepSeek" width="100%">
</p>

**Online demos (no install):** https://wmjxiaojun.github.io/nx-engine/  ·  [local demo gallery](demos/index.html)  ·  **Repo:** https://github.com/WmjXiaoJun/nx-engine

> Current phase: **P2-3** — P2-1/P2-2 remain in: resumable project state, diagnostics, public demo gallery, baked runtime preview (Play/Pause/Step/scrub over motion + keyframed transform animation clips), glTF/GLB model assets, glTF + scene-material image textures, telemetry channels/material bindings, and strict scene JSON. P2-3 adds an **indoor pump-hall flagship** (592-node/27-material GLB, 22 original textures, HUD cards + station panel, holographic rings, 20-frame telemetry alerts), opt-in **HDR + Bloom** (`settings.bloom`), and **`nx-mcp`** so external assistants drive Studio through MCP. Live fixed-step 60 fps runtime, viewport picking/gizmos, sequencer, asset browser, skeletal animation, audio and UI remain next; local LLM is interface-only and not claimed as working. This is an early, honest foundation — not a full game engine. See [DESIGN_V4.md](docs/design/DESIGN_V4.md), [DIGITAL_TWIN.md](docs/design/DIGITAL_TWIN.md) and [TALOS_ANALYSIS_AND_PLAN.md](docs/design/TALOS_ANALYSIS_AND_PLAN.md).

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
| **08 · Digital Twin Pump Hall** | Flagship indoor scene: 3 blue pump trains, 592-node GLB, 22 procedural textures, wet floor, floating HUD cards + Digital Twin Station panel, holographic floor/hub rings, HDR/Bloom and 20-frame telemetry alert; 1440×810 |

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
- **`nx-mcp` agent bridge (P2-3)** — new `nx_mcp` crate: stdio MCP (JSON-RPC 2.0) → local Studio HTTP. 14 tools cover scene/state reads, `nx_apply` with the same revision/generation CAS (optional auto-snapshot; stale CAS is a tool error), undo/redo, checkpoint/restore, runtime preview, MCP image-content screenshots, model list/select and diagnostics/usage. Deliberately no file/exec/arbitrary-URL tools. 9 unit tests + 33-check real-backend smoke (apply→verify→undo, checkpoint→restore, image, 16 preview frames). See [RFC-0014](docs/rfcs/0014-mcp-agent-bridge.md) and [crates/nx_mcp/README.md](crates/nx_mcp/README.md).
- **LLM tool-loop demo** — `nx_llm_loop_demo`: prompt → `apply` tool → validate → render before/after → image diff → undo.
- **GGUF foundation** — zero-dependency GGUF v2/v3 reader (`nx_gguf`): metadata, tensor directory, on-demand dequantization F32/F16/Q4_0/Q8_0, architecture/tokenizer helpers, real-model smoke; **Q4_K/Q5_0/Q6_K dequantization, tokenizer, KV cache, sampler and kernels are not implemented**.
- **Local LLM interface (interface-only)** — `nx_llm_local` reserves the `ProviderAdapter` surface and model catalogue (`local/*` is marked `interface_only` and cannot be selected). No local inference is claimed or tested this phase. See [RFC-0005](docs/rfcs/0005-local-llm-interface.md).

**Not yet implemented** (design in [DESIGN_V4.md](docs/design/DESIGN_V4.md) and the [Talos plan](docs/design/TALOS_ANALYSIS_AND_PLAN.md)): a live fixed-step runtime loop / real-time 60 fps viewport (Play/Pause/Step today plays **baked** motion/animation frames; motion-less scenes still use the before/after still comparison), audio/font assets, asset browser/thumbnails/upload, viewport picking/transform gizmos, sequencer/camera shots, workspace/projects, glTF sampler/alphaMode, glTF skins/morphs/animation, skeletal/morph animation or blending/state machines/IK, physics, audio, runtime UI, networking, scripting VM, replay beyond the minimal diagnostics endpoint, build tooling, Bevy wasm build + browser verification, Gateway/multi-user, full undo-history persistence / project files. Bloom/HDR is the only post-processing path; no IBL, SSR, volumetrics, alpha blending, 2D, particles, terrain or custom shaders yet.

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
| `nx_studio_server` | Real HTTP backend for Studio v2 (SceneStore, provider tool loop, render/diff, redo/checkpoint/restore, models, usage) |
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
**548 Rust tests passed / 5 ignored** across the previous 11 packages plus `nx_mcp` — exit 0 (previous 535/5; +4 bloom scene tests in `nx_scene`, +9 `nx_mcp` protocol tests);
`nx_mcp` real-backend smoke **33/33** (stale CAS rejected, apply → verify → undo, checkpoint → restore, MCP image screenshot, 16 preview frames); pump-hall static 1440×810 and **20-frame** sequence baked (frame 0 byte-identical to static; peak vs frame 0: **203,913 px / 17.48%**, MAE 3.20 at threshold 8); Node mock smoke **332/332**; GPU tests **4/4** (orbit sequence, pattern gallery, old digital-twin static, telemetry); old telemetry GPU: frame 0 vs static **0 px**, and at t=1.0 s with vs without bindings **5,962 px / 1.15%** changed, MAE 0.21; old digital-twin 14 entities / 7 materials + 2 channels / 3 bindings.
The browser E2E set (model 18, material 23, telemetry 9, animation 13, legacy 58) was last green on `50515321621` (commit `8a31efd`) and was **not re-run** after the P2-3 settings checkbox/settings-schema changes; the Node mock smoke covers the changed form. Previous baseline evidence also includes real server `smoke.ps1` **247/247**, real-GPU runtime preview `runtime-smoke.ps1` **62/62**, two teammate-run UI walkthroughs 26/26 and 35/35, demo gallery acceptance **42/42**, and an earlier real DeepSeek Studio live script **38/38** (DSH key; evidence under `out/studio/verify/`, not committed).
Animation demo: `animation-showcase.json` → 24 baked 640×360 frames (`out/animation_preview_check/`), contact sheet + Studio scrub/editor screenshots in `docs/nx/screenshots/`.
New visual regression: old scenes (amber-atelier / daylight-study / minimal) changed=0/MAE=0 vs pre-P2-2 binaries; orbit sequence 16/16 frame SHA-256 unchanged; pattern-gallery 960×540 `out/visual_check/pattern-gallery.png` (257,697 B).
GitHub Actions `nx-ci` on the P2-3 push (run `50520359731`, commit `440727c`) passed all 5 jobs: core tests on Ubuntu + Windows (including new `nx_mcp`), Bevy integration crates, wasm32 check, and Studio mock smoke (332 assertions). The previous P2-2 telemetry push (run `50515321621`, commit `8a31efd`) also passed 5/5; earlier runs `50511298537` and `50238610610` passed all 5 too.
Two real DeepSeek demo runs (Lead-run: `deepseek-flash` warm, `deepseek-v4-pro` cool; one paid request each) are in `demos/live-warm` and `demos/live-cool`.
**GitHub Actions is now real:** `.github/workflows/nx.yml` runs on GitHub and passes all 5 jobs — Studio mock smoke (158 assertions), nx core tests (Ubuntu + Windows), nx Bevy integration tests (no GPU; includes `nx_studio_server --lib` and `nx_bevy_render` CPU tests), and wasm32 check of the core/model crates — latest runtime run `50076930882` (run `50054228554` was the first success). Upstream Bevy CI workflows were moved to `.github/bevy-workflows/` (inactive) so only NX CI runs. Bevy-engine wasm build + browser verification is still **not verified**.

---

## Documentation

- [USER_GUIDE](docs/nx/USER_GUIDE.md) — how to run and operate Studio v2
- [DIGITAL_TWIN](docs/design/DIGITAL_TWIN.md) — **digital-twin-first product direction + capability roadmap**
- [TALOS_ANALYSIS_AND_PLAN](docs/design/TALOS_ANALYSIS_AND_PLAN.md) — Talos Engine 0.8.3 study, NX gap analysis and P0–P4 roadmap (MCP bridge → asset browser/editor 3 → runtime/data → quality)
- [P2_3_PUMP_HALL_AND_MCP_REPORT](docs/nx/P2_3_PUMP_HALL_AND_MCP_REPORT.md) — flagship indoor pump hall + optional HDR/Bloom + `nx-mcp` agent bridge
- [nx_mcp README](crates/nx_mcp/README.md) — MCP client config, tool table, security/limits, real-backend smoke
- [P2_2_TELEMETRY_REPORT](docs/nx/P2_2_TELEMETRY_REPORT.md) (telemetry channels + material bindings), [P2_2_MATERIAL_TEXTURES_REPORT](docs/nx/P2_2_MATERIAL_TEXTURES_REPORT.md) (scene material image textures + demo), [P2_2_TEXTURES_REPORT](docs/nx/P2_2_TEXTURES_REPORT.md) (glTF material textures), [P2_2_MODEL_ASSETS_REPORT](docs/nx/P2_2_MODEL_ASSETS_REPORT.md) (glTF/GLB model assets + Studio + digital-twin demo), [P2_2_ANIMATION_REPORT](docs/nx/P2_2_ANIMATION_REPORT.md) (property clips + animator + scrub), [P2_2_REPORT](docs/nx/P2_2_REPORT.md) (strict scene JSON + new primitives / procedural patterns / unlit + Studio editing), [P2_1_RUNTIME_REPORT](docs/nx/P2_1_RUNTIME_REPORT.md) (baked runtime preview + motion/runtime editing), [P2_1_REPORT](docs/nx/P2_1_REPORT.md) (persistence/diagnostics + public demos + GitHub publication), [P2_REPORT](docs/nx/P2_REPORT.md), [P1_REPORT](docs/nx/P1_REPORT.md), [P0_REPORT](docs/nx/P0_REPORT.md) — phase reports
- [KNOWN_ISSUES](docs/nx/KNOWN_ISSUES.md) — open issues and limitations
- [DESIGN_V4](docs/design/DESIGN_V4.md) — **current full design baseline** (capability map for 13 subsystems, local-LLM interface, model layer/Gateway, Studio v2, roadmap)
- Design history: [DESIGN_V3](docs/design/DESIGN_V3.md) (editor-less product), [V2](docs/design/DESIGN_V2.md), [V1](docs/design/DESIGN_V1.md), [MODEL_LAYER](docs/design/MODEL_LAYER.md), [DECISIONS](docs/design/DECISIONS.md) — older docs are historical where V4 corrects them
- RFCs: [0001 architecture](docs/rfcs/0001-engine-architecture.md) · [0002 commands](docs/rfcs/0002-command-transactions.md) · [0003 model layer](docs/rfcs/0003-llm-model-layer.md) · [0004 Studio v2 API](docs/rfcs/0004-studio-operable-api.md) · [0005 local LLM interface](docs/rfcs/0005-local-llm-interface.md) · [0006 runtime preview](docs/rfcs/0006-runtime-preview.md) · [0007 materials & primitives](docs/rfcs/0007-materials-and-primitives.md) · [0008 property animation](docs/rfcs/0008-property-animation.md) · [0009 model assets](docs/rfcs/0009-model-assets.md) · [0010 glTF textures](docs/rfcs/0010-gltf-textures.md) · [0011 scene material textures](docs/rfcs/0011-material-textures.md) · [0012 telemetry bindings](docs/rfcs/0012-telemetry-bindings.md)
- [0013 bloom + pump hall](docs/rfcs/0013-bloom-and-pump-hall.md) · [0014 MCP agent bridge](docs/rfcs/0014-mcp-agent-bridge.md)
- [Studio backend README](crates/nx_studio_server/README.md) · [Studio frontend README](apps/studio/README.md) · [nx_llm_local README](crates/nx_llm_local/README.md) · [nx_gguf README](crates/nx_gguf/README.md)
- [Demo gallery README](demos/README.md) — per-demo data, provenance and reproduction commands

---

## Fork & license

This repository is built on [Bevy](https://github.com/bevyengine/bevy) at **v0.20.1** (upstream commit `a0577b5`), default branch `main`, with the `upstream` remote pointing to `bevyengine/bevy`. Original Bevy code and assets remain under their original licenses (MIT OR Apache-2.0; see `LICENSE-MIT`, `LICENSE-APACHE` and `CREDITS.md`). Our `nx_*` crates are MIT OR Apache-2.0.

**Publication note:** the development checkout was a shallow Bevy clone, which GitHub rejects on push because the boundary commit's parent is absent. For publication the Bevy v0.20.1 tree was imported as a parentless snapshot commit (message: *Import Bevy v0.20.1 base snapshot…*), and the NX commits were replayed on top. The commit hashes cited in phase reports have been updated to this published `main` history; Bevy's own git ancestry before that snapshot is not included in this repository (use `upstream` to fetch it).

API keys are never stored in this repository. Local convenience scripts may read the current machine's DSH credentials into a child process environment only; nothing is logged or committed.
