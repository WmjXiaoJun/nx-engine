# nx-mcp — NX Studio MCP bridge

`nx-mcp` lets an external AI assistant (Claude Code, Codex, Cursor, or any MCP
client) operate a running NX Studio through the **same** transactions the
editor uses. It is a thin stdio JSON-RPC 2.0 / MCP server that calls
`nx-studio-server` over loopback HTTP; Studio remains the source of truth for
validation, rendering/image-diff, atomicity and history.

This follows the Talos lesson in `docs/design/TALOS_ANALYSIS_AND_PLAN.md`:
agent-first operations are **read → edit → verify → revert**, with visible
diffs and revision guards, not an opaque file write.

## Build & run

```powershell
# once
cargo build -p nx_mcp

# terminal A: a real Studio backend (GPU required for previews/screenshots)
.\target\debug\nx-studio-server.exe --port 4180 --fresh `
  --scene demos/scenes/orbit-showcase.json `
  --out-dir out/studio/mcp/out --state-file out/studio/mcp/state.json

# terminal B: speak MCP on stdin/stdout (logs only go to stderr)
.\target\debug\nx-mcp.exe --url http://127.0.0.1:4180
```

`--url` defaults to `http://127.0.0.1:4180`; `NX_STUDIO_URL` overrides it.
`--help` / `--version` are available. The bridge accepts **only** `http://`
URLs (use it against a local Studio; it does not read or forward credentials).

## MCP client configuration

Claude Code / generic MCP JSON:

```json
{
  "mcpServers": {
    "nx-studio": {
      "command": "D:/BaiduSyncdisk/wmj_work/XJ/Wgpu/engine/target/debug/nx-mcp.exe",
      "args": ["--url", "http://127.0.0.1:4180"]
    }
  }
}
```

Codex (`~/.codex/config.toml`):

```toml
[mcp_servers.nx-studio]
command = "D:\\BaiduSyncdisk\\wmj_work\\XJ\\Wgpu\\engine\\target\\debug\\nx-mcp.exe"
args = ["--url", "http://127.0.0.1:4180"]
```

The transport is newline-delimited JSON-RPC over stdio. `initialize`,
`notifications/initialized`, `ping`, `tools/list`, `tools/call`,
`resources/list`, `resources/templates/list` and `prompts/list` are handled.
The server advertises `serverInfo.name = "nx-studio-mcp"` and protocol
version `2025-06-18` (the client's requested version is echoed).

## Tools (first slice)

| Tool | What it does |
|---|---|
| `nx_get_scene` | `GET /api/scene`: scene JSON + **revision**, **generation**, undo/redo availability, checkpoints. Read this first. |
| `nx_get_state` | `GET /api/state`: state/history/model/usage/links summary. |
| `nx_apply` | `POST /api/apply`: apply an `ops` batch through validate → render → diff → commit. Use `expected_revision` + `expected_generation` from `nx_get_scene`; if omitted it snapshots them from `/api/scene` immediately before applying. A 4xx (e.g. `C_REVISION`) comes back as `isError: true` with the Studio error body. |
| `nx_undo` / `nx_redo` | `POST /api/undo` / `/api/redo`. |
| `nx_checkpoint` | `POST /api/checkpoint` with optional `label` (≤ 80 chars). |
| `nx_restore` | `POST /api/restore` with `id` from `nx_get_scene.checkpoints`. Restore is a new revision and undoable. |
| `nx_get_runtime` | `GET /api/runtime`: baked runtime descriptor (available, dirty, frames, URLs). |
| `nx_runtime_preview` | `POST /api/runtime/preview`: bake preview frames (can take seconds). Does not touch revision/history. |
| `nx_get_screenshot` | Reads `/files/after.png`, `/files/before.png`, `/files/diff.png` or `/files/preview/frame-NNN.png` and returns it as an MCP `image` content item (base64 PNG) plus the Studio path. |
| `nx_list_models` | `GET /api/models` (configured models, readiness, selected id). |
| `nx_select_model` | `POST /api/model` `{id}` (ready models only; does not edit the scene). |
| `nx_get_diagnostics` | `GET /api/diagnostics`. |
| `nx_get_usage` | `GET /api/usage`. |
| `nx_list_assets` | `GET /api/assets`: read-only inventory of `assets/**` models/textures (path, kind, bytes, dimensions or GLB node/mesh/material counts; NX assets first). Writing still goes through `nx_apply`. |
| `nx_play_query` | `GET /api/runtime/query`: fixed-step 60 Hz clock (`playing`, `tick`, `sim_time_s`, `time_s`), preview frame mapping, telemetry values and motion/animator transforms at `time_s`. |
| `nx_play_control` | `POST /api/runtime/control`: `{action: play\|pause\|step\|reset\|seek, ticks?, time_s?}`. `step` pauses then advances exact whole ticks (1..=600); returns query shape + `ok`. Does not touch the scene. |
| `nx_play_tick` | Shortcut for `step`: `{ticks?}` (default 1). |
| `nx_play_measure` | `GET /api/runtime/measure`: 16.667 ms tick budget, last preview bake ms / avg per baked frame, render resolution/fps/frame count and transaction timings (not live GPU timing). |
| `nx_pick` | `POST /api/pick`: CPU raycast through the active camera at normalized image `{x,y,time_s?}` → nearest drawn mesh/model entity (`hit`, `name`, `kind`, `distance`, `tested`). AABB/bounds picking; hidden/camera/light skipped; hall = whole `pump_hall`. |

There is deliberately **no** tool to delete files, upload, execute commands, or
call arbitrary URLs. Writes are only scene command batches through Studio.

Recommended agent loop:

1. `nx_get_scene` (and optionally `nx_get_state`/`nx_get_screenshot`).
2. Plan `ops`, call `nx_apply` with the scene's revision/generation.
3. On `C_REVISION` re-read the scene and re-plan; do not blindly retry.
4. Verify by `nx_get_scene` and `nx_get_screenshot` (optionally
   `nx_runtime_preview` + preview frame).
5. Keep a `nx_checkpoint` before risky work; use `nx_undo` / `nx_restore` to recover.

## Tests & real-backend smoke

```powershell
cargo test -q -p nx_mcp
```

The ten unit tests use an in-memory fake Studio: initialize, catalogue,
read/structuredContent, apply CAS snapshotting, stale-CAS error text, undo /
checkpoint / restore payloads, MCP image content and preview paths, JSON-RPC
errors, and the stdio loop with a parse error.

For a live check against `nx-studio-server` (fresh `orbit-showcase.json`), see
`scripts/mcp-smoke.mjs`. It requires the Studio port and the built binary:

```powershell
node crates/nx_mcp/scripts/mcp-smoke.mjs --url http://127.0.0.1:4199 --full
```

It covers stale CAS rejection, rename → verify → undo, checkpoint → restore,
screenshot MCP image content, diagnostics/models, runtime preview and a preview
frame. During this iteration the full smoke passed against the real backend
(16 preview frames; 131 KB screenshot base64).

## Limits / next slice

- Loopback, single Studio session, no auth/TLS (use only on a local machine).
- `nx_play_*` control a **simulation clock only**; rendering stays the baked
  preview (`nx_runtime_preview`) — no real-time 60 fps frame rendering exists.
- `nx_pick` is CPU **bounds** picking (entity-level AABB for `mesh`/`model`;
  glTF/GLB scene bounds cached per path), not triangle/submesh picking. It does
  not change the scene; use `nx_apply` to move/select state after a hit.
- **20 tools total** (P2-6 adds `nx_pick`; `nx_play_*` added in P2-5).
- `nx_list_assets` is read-only; asset uploads/shared library and dedicated
  insert/replace helpers are still next (the Studio `资产` tab does insert via
  `nx_apply`-equivalent set ops).
- No 3D picking or transform gizmo; `ops` are scene commands, not mouse input.
- Runtime is still baked preview frames, not a tick-by-tick play/query loop.
- Studio HTTP has no streaming; long previews are bounded by a 240 s socket
  timeout. Do not run `nx_runtime_preview` in parallel with another apply.
- No automatic retry: CAS-protected writes are intentionally explicit so an
  agent re-reads state after conflicts.
