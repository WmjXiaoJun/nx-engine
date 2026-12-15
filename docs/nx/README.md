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
node smoke-test.mjs                            # 56 assertions against the mock API

# Studio with the REAL engine backend (SceneStore + DeepSeek or offline mock + render + image diff)
cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
# then open http://127.0.0.1:4180/ ; set DEEPSEEK_API_KEY in the server environment for real DeepSeek
# (never put the key in project files); contract smoke: crates/nx_studio_server/scripts/smoke.ps1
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

See `docs/nx/KNOWN_ISSUES.md` for the P0 triage list and `docs/nx/P0_REPORT.md` for the phase report.

## Fork discipline

- Do not modify Bevy crates unless a plugin crate cannot express it; each change is its own commit with rationale and preferably an upstream PR.
- `nx_*` crates must stay free of OS/clock/filesystem dependencies unless the crate is explicitly a host adapter (`nx_cli`, `nx_bevy_render`, future `nx_gateway`).
- Sync with upstream at every Bevy release; keep `base_bevy` recorded in engine releases.

## Next (P0 → P1)

- `nx_llm_compute`: LLM compute kernels on Bevy's RenderDevice (shared device), chunked scheduling + async readback (spike first).
- `nx_llm_agent` + `nx_proto`: tool registry (`spec/read/edit/run/tx`), GBNF-constrained tool calls, BRP/MCP surface.
- `apps/studio`: tiny four-pane Studio (viewport, prompt, change review, status) as a web app.
- Image diff tool (`nx diff` for frames), model catalog/roles/router, Gateway, wasm build + browser check.
