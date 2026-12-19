# nx engine (Bevy fork) — working notes

This repository is a fork of **Bevy v0.20.1** (`upstream` remote) with our engine crates added under `crates/nx_*`. Design documents live in the parent workspace (`../../DESIGN_V3.md`, `MODEL_LAYER.md`, `DECISIONS.md`).

## Requirements

- Rust **1.97.1** (Bevy 0.20.1 MSRV). `rustup override` is set locally for this directory; CI installs 1.97.1 explicitly.
- For wasm: `rustup target add --toolchain 1.97.1 wasm32-unknown-unknown`.

## Quick start (P0)

```bash
# Core library tests (no Bevy, no network, no API key)
cargo test -p nx_llm_api -p nx_llm_provider_openai -p nx_scene -p nx_commands

# CLI
cargo run -p nx_cli -- validate examples/nx/minimal_scene.json --json
cargo run -p nx_cli -- apply examples/nx/minimal_scene.json --batch examples/nx/warm_light_batch.json --dry-run --json
cargo run -p nx_cli -- apply examples/nx/minimal_scene.json --batch examples/nx/warm_light_batch.json --json --write   # mutates the file; revision 0 -> 1
cargo run -p nx_cli -- diff examples/nx/minimal_scene.json /path/to/modified.json --json

# Headless Bevy render of a scene (P0 spike)
cargo run -p nx_bevy_render --bin nx_render_scene -- examples/nx/minimal_scene.json out/minimal.png

# Visual feedback: diff two PNGs (metrics + optional highlight image)
cargo run -p nx_image_diff -- out/before.png out/after.png --out out/diff.png --json

# Shared RenderDevice compute spike (chunked GEMV + async readback, verified vs CPU)
cargo run -p nx_llm_compute --bin nx_compute_spike

# LLM tool loop demo (mock provider when DEEPSEEK_API_KEY is unset; renders + diffs + undoes)
cargo run -p nx_demo --bin nx_llm_loop_demo

# Studio web prototype + mock API (Node.js, no npm deps)
cd apps/studio && PORT=4174 node server.mjs   # 4173 may be used by other local services
node smoke-test.mjs                            # 234 assertions against the mock API

# Studio with the REAL engine backend (SceneStore + DeepSeek or offline mock + render + image diff)
cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
# then open http://127.0.0.1:4180/ ; set DEEPSEEK_API_KEY in the server environment for real DeepSeek
# (never put the key in project files); contract smoke: crates/nx_studio_server/scripts/smoke.ps1

# Easiest: one-command launcher (builds if needed, starts server, opens browser; -NoKey = offline mock)
.\start-studio.ps1            # loads DSH's DEEPSEEK_API_KEY into the server env if present (never printed/stored)
.\start-studio.ps1 -NoKey     # force offline mock mode
.\start-studio.ps1 -Stop      # stop the launcher-started server
```

## Crates (P0)

- `nx_scene` — JSON scene model, validation (stable codes + paths + hints), deterministic diff.
- `nx_commands` — atomic command batches, revision CAS, dry-run, rollback, undo/redo, restore.
- `nx_llm_api` — unified LLM vocabulary + `ProviderAdapter` trait (streaming, tools, reasoning, usage, errors, capabilities).
- `nx_llm_provider_openai` — OpenAI-compatible adapter with **DeepSeek profile** (launch Tier-1 provider) + mock-server conformance tests.
- `nx_cli` — `nx validate|apply|diff` (text/JSON output).
- `nx_bevy_render` — headless scene → PNG via Bevy `Screenshot` (no window, no winit).
- `nx_image_diff` — PNG diff metrics (changed pixels/ratio, mean/max error, bbox) + highlight image.
- `nx_llm_compute` — P0 spike: WGSL GEMV on Bevy's `RenderDevice`, chunked per frame, async readback.
- `nx_demo` — end-to-end tool loop (mock or DeepSeek → `apply` → render → diff → undo).
- `apps/studio` — thin four-pane Studio web prototype with a mock API.
- `nx_studio_server` — real HTTP backend for Studio (same four endpoints; `nx-studio-server`).
- `nx_gguf` — zero-dependency GGUF v2/v3 reader: metadata, tensor directory, on-demand dequantization (F32/F16/Q4_0/Q8_0) and architecture/tokenizer metadata helpers.
- `nx_llm_local` — **interface-only** local LLM provider placeholder (`LocalProvider` + planned model catalogue; `chat_stream` returns structured `UnsupportedCapability`; no runtime/tests in this phase).

See `docs/nx/KNOWN_ISSUES.md` for the known-issues list, `docs/nx/P0_REPORT.md` / `P1_REPORT.md` / `P2_REPORT.md` / `P2_1_REPORT.md` / `P2_1_RUNTIME_REPORT.md` / `P2_2_REPORT.md` / `P2_2_ANIMATION_REPORT.md` / `P2_2_MODEL_ASSETS_REPORT.md` / `P2_2_TEXTURES_REPORT.md` / `P2_2_MATERIAL_TEXTURES_REPORT.md` / `P2_2_TELEMETRY_REPORT.md` for phase reports, and **`docs/nx/USER_GUIDE.md`** for the hands-on Studio v2 walkthrough. Online demo gallery: <https://wmjxiaojun.github.io/nx-engine/> (source: `demos/`, documented in `demos/README.md`). The current full design baseline is **`docs/design/DESIGN_V4.md`** (a copy of the workspace-root `DESIGN_V4.md`; with RFC-0004 Studio API, RFC-0005 local-LLM interface, RFC-0006 runtime preview, RFC-0007 materials/primitives, RFC-0008 property animation, RFC-0009 model assets, RFC-0010 glTF textures, RFC-0011 scene-material textures and RFC-0012 telemetry bindings). The product direction is **`docs/design/DIGITAL_TWIN.md`** (digital-twin-first, game-capable).

## Fork discipline

- Do not modify Bevy crates unless a plugin crate cannot express it; each change is its own commit with rationale and preferably an upstream PR.
- `nx_*` crates must stay free of OS/clock/filesystem dependencies unless the crate is explicitly a host adapter (`nx_cli`, `nx_bevy_render`, future `nx_gateway`).
- Sync with upstream at every Bevy release; keep `base_bevy` recorded in engine releases.

## Next (P2 → P3, see DESIGN_V4.md)

- P2-1 (partly done): baked runtime preview Play/Pause/Step + motion/runtime editing + persistence/diagnostics are in; remaining: a live fixed-step/real-time loop, camera/render improvements, live playback progress/cancel.
- P2-2 (first increments): **new primitives + procedural material patterns + unlit + Studio editors** (RFC-0007 / P2_2_REPORT), **property animation clip + animator + scrub** (RFC-0008 / P2_2_ANIMATION_REPORT), **glTF/GLB model assets** (RFC-0009 / P2_2_MODEL_ASSETS_REPORT), **glTF material textures** (RFC-0010 / P2_2_TEXTURES_REPORT), **scene-material image textures** (RFC-0011 / P2_2_MATERIAL_TEXTURES_REPORT), and **telemetry channels + material bindings** (RFC-0012 / P2_2_TELEMETRY_REPORT) are in; remaining: external/live data sources, dashboards/history UI, asset browser/manifest/upload, audio, runtime UI, 2D/VFX, skeletal/state-machine animation, real-time loop.
- P2-3: scripting VM, physics, navigation/classic AI, native build, replay; model catalog/roles/router/Gateway/cost ledger.
- P3: wasm build + browser verification, CI on GitHub, record/replay + agent evals.
- Local LLM (optional, per user: interface only this phase): see RFC-0005 — Q8_0 Qwen2.5-0.5B on the shared RenderDevice first, then Q4_K etc.
