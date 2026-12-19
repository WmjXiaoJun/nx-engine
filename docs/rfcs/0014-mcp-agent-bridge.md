# RFC 0014 — `nx-mcp`: MCP bridge for the NX Studio editor

- Status: implemented in this iteration
- Date: 2026-12-20
- Related: `docs/design/TALOS_ANALYSIS_AND_PLAN.md`, RFC 0002 (command
  transactions), RFC 0004 (Studio v2 API), `crates/nx_mcp/README.md`

## 1. Context

The Talos study (`docs/design/TALOS_ANALYSIS_AND_PLAN.md`) identified
**agent-first operation** as the most important thing to learn: an AI assistant
connects through an MCP server, reads the world, applies changes through the
same validated/diffed transaction layer as the human editor, observes the
result (state + rendered image), and can undo/revert. NX already had the
transaction layer (revision + generation CAS, validate → render → diff → commit,
undo/redo, checkpoints, strict scene schema) and the HTTP Studio API, but an
external assistant had to hand-write `curl` requests. There was no MCP surface.

This RFC records the first slice: a small stdio MCP server that proxies the
existing Studio HTTP API. Studio remains the single source of truth; the bridge
adds no alternate scene format and no second transaction engine.

## 2. Architecture

```
MCP client (Claude Code / Codex / Cursor)
        │  newline-delimited JSON-RPC 2.0 over stdio
        ▼
nx-mcp  (crates/nx_mcp, binary `nx-mcp`)
        │  minimal blocking HTTP/1.1 client (std only, no TLS)
        ▼
nx-studio-server  http://127.0.0.1:4180
        │  SceneStore CAS · nx_bevy_render · nx_image_diff · persistence
        ▼
scene JSON / PNG files / preview frames
```

- New crate `nx_mcp` (`src/lib.rs` + `src/main.rs`); dependencies:
  `serde_json` only.
- CLI: `nx-mcp [--url http://127.0.0.1:4180]`; env `NX_STUDIO_URL`; `--help`,
  `--version`. Only `http://` URLs are accepted; it is intended for a local
  Studio. Logs go to stderr; stdout carries only JSON-RPC replies.
- Protocol: MCP `2025-06-18` (echoes the client's requested version in
  `initialize`); handles `notifications/*` silently, `ping`, `tools/list`,
  `tools/call`, `resources/list`, `resources/templates/list`, `prompts/list`.
  Unknown method → `-32601`; unknown tool → `-32602`; malformed JSON → `-32700`.
- Tool success: `{content:[{type:"text",text:...}], structuredContent?: JSON}`.
  Studio 4xx is **not** a transport failure: `nx_apply` returns `isError:true`
  with the Studio error body (e.g. `C_REVISION`/409) so the agent can re-read
  and re-plan. Screenshots return an MCP `image` content item (base64 PNG) plus
  the Studio path.

## 3. Tools (v1)

| Tool | Studio call | Notes |
|---|---|---|
| `nx_get_scene` | `GET /api/scene` | scene JSON, revision, generation, history, checkpoints |
| `nx_get_state` | `GET /api/state` | state/history/model/usage/links |
| `nx_apply` | `GET /api/scene` if needed → `POST /api/apply` | `ops` array; optional `expected_revision`/`expected_generation`; when omitted snapshots current CAS values immediately before apply |
| `nx_undo` / `nx_redo` | `POST /api/undo` / `/api/redo` | no body |
| `nx_checkpoint` | `POST /api/checkpoint` | optional `label` (≤ 80 chars) |
| `nx_restore` | `POST /api/restore` | `id` from scene checkpoints; undoable |
| `nx_get_runtime` | `GET /api/runtime` | baked runtime descriptor, frame URLs |
| `nx_runtime_preview` | `POST /api/runtime/preview` | may take seconds; does not change revision/history |
| `nx_get_screenshot` | `GET /files/{before,after,diff}.png` or `/files/preview/frame-NNN.png` | returns MCP image content (base64) + path |
| `nx_list_models` | `GET /api/models` | readiness + selected id |
| `nx_select_model` | `POST /api/model` | `{id}`; ready models only |
| `nx_get_diagnostics` | `GET /api/diagnostics` | |
| `nx_get_usage` | `GET /api/usage` | |
| `nx_list_assets` | `GET /api/assets` | P2-4 addition: read-only asset inventory (300 assets / 30 NX-first) |
| `nx_play_query` | `GET /api/runtime/query` | P2-5 fixed-step clock/telemetry/transforms |
| `nx_play_control` | `POST /api/runtime/control` | P2-5 play/pause/step/reset/seek (simulation clock only) |
| `nx_play_tick` | `POST /api/runtime/control` | P2-5 shortcut for step `{ticks}` |
| `nx_play_measure` | `GET /api/runtime/measure` | P2-5 tick budget + preview bake timings (not live GPU) |
| `nx_pick` | `POST /api/pick` | P2-6 CPU viewport pick at normalized image `{x,y,time_s?}` (AABB; read-only) |

No arbitrary URL fetch, file upload/delete, shell/command execution, or
credentials. Only scene command batches through Studio can mutate the scene.

## 4. Safety and correctness

- **CAS**: every write is an ordinary Studio `apply` with revision/generation.
  A conflict is a tool error (`C_REVISION`/`C_GENERATION`); no automatic retry
  inside the bridge.
- **No hidden state**: bridge reads nothing from disk; it does not cache the
  scene or write files. Checkpoints/undo history remain Studio's.
- **Loopback/no auth**: same trust model as Studio itself. Do not expose Studio
  or nx-mcp to an untrusted network; there is no TLS/token layer yet.
- **Timeouts**: 240 s read timeout covers runtime previews; a README note says
  not to run preview concurrently with an apply.
- **Checkpoint/restore**: `nx_checkpoint` does not change revision; restore
  creates a new revision and stays undoable.
- **Prompt loop not exposed**: `nx-mcp` does not call `/api/prompt`; agents
  bring their own reasoning and edit via `nx_apply`. The Studios own LLM panel
  remains unchanged.

## 5. Validation

- Unit tests (in `crates/nx_mcp/src/lib.rs`), `cargo test -q -p nx_mcp` — **10
  passed** (P2-5 adds play-proxy coverage): initialize/protocol echo/notification; tool catalogue and schemas;
  scene read + structuredContent; apply auto-CAS snapshot and explicit CAS
  preservation; stale CAS error text; undo/checkpoint/restore/model payloads;
  screenshot base64 image content and preview path; unknown tool/method/ping;
  stdio loop with parse error.
- Real backend smoke: `node crates/nx_mcp/scripts/mcp-smoke.mjs --url
  http://127.0.0.1:4199 --full` against a fresh `nx-studio-server` (GPU):
  **PASSED 33 checks** — stale CAS rejected, rename applied → scene verified →
  undo restored, checkpoint `cp-1` created and restored, `/files/after.png`
  returned as MCP image (base64 131,552 chars), `nx_list_models` 5 entries,
  diagnostics OK, runtime preview 16 frames and preview frame-000 image
  returned. Server/binary logs under `out/mcp-smoke/`.
- CI: `nx_mcp` added to the nx-core test package list in
  `.github/workflows/nx.yml`.

## 6. Limits / next slice

- P2-4 added `nx_list_assets` alongside the asset browser UI; uploads/shared
  library and dedicated insert/replace helpers are still next.
- No viewport picking / gizmo / play-input query tools; runtime is still baked.
- No resource subscriptions or progress notifications; `nx_runtime_preview` is
  a single blocking call.
- HTTP client assumes Content-Length/connection-close and plain HTTP; that is
  what the local Studio server provides. Not a general MCP gateway.
- No multi-session/managed worker lifecycle; one URL per bridge process.
