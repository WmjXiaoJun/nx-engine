# nx_demo — minimal LLM tool loop

`nx_llm_loop_demo` closes the P0 loop with the smallest possible end-to-end
path:

```text
scene.json
  └─> system prompt (full scene + op list + rules) + `apply` tool
        └─> provider (real DeepSeek, or the offline MockProvider)
              └─> nx_llm_api::collect_chat
                    └─> CommandBatch::parse -> SceneStore::apply   (CAS + validation + undo)
                          ├─ parse / validation / apply error ──> structured tool error ──> retry (max 3)
                          └─ commit: revision + 1
                                ├─> out/demo/scene_after.json
                                ├─> out/demo/before.png  (original scene, child process)
                                ├─> out/demo/after.png   (scene_after.json, child process)
                                ├─> out/demo/diff.png    + nx_image_diff metrics
                                ├─> JSON summary on stdout
                                └─> SceneStore::undo() -> restored revision on stdout
```

It is the integration counterpart to the RFC-0002 (scene/commands) and
RFC-0003 (LLM provider layer) crates: it does not re-implement any of them.

## Run (offline mock path)

From `engine/`:

```powershell
cargo run -q -p nx_demo --bin nx_llm_loop_demo
```

With `DEEPSEEK_API_KEY` unset (or empty), the demo uses the in-crate
`MockProvider`. It implements the same `nx_llm_api::ProviderAdapter` trait as
the real adapter, and streams a single tool call to `apply` whose arguments are
the command batch in `examples/nx/warm_light_batch.json` (compiled in with
`include_str!`, so the mock path is offline and independent of the working
directory). The reported provider/model are `mock` / `mock-deepseek-chat`.

The default run commits revision `0 -> 1` (sun light, ground material, hero
cube rename), renders both scenes, and then undoes back to revision `0`.

## Run (real DeepSeek path)

```powershell
$env:DEEPSEEK_API_KEY = "sk-..."
$env:NX_DEEPSEEK_MODEL = "deepseek-flash"  # optional; default is deepseek-flash
cargo run -q -p nx_demo --bin nx_llm_loop_demo
```

This uses `OpenAiCompatProvider::deepseek(key)` from `nx_llm_provider_openai`
and sends the system prompt + `apply` tool via the OpenAI-compatible
chat-completions endpoint. The real path is wired but was **not live-tested**
in the original P0 environment (no key available). On 2026-12-15 the real path
was verified with the DSH `DEEPSEEK_API_KEY` against the official API: current
model ids returned by `GET /models` were `deepseek-flash` and `deepseek-v4-pro`;
the default was updated to `deepseek-flash` (use `NX_DEEPSEEK_MODEL` to pick
another). The model may choose any valid batch for the request; the loop
validates and applies whatever it returns.

## CLI

```text
nx_llm_loop_demo [--scene <scene.json>] [--request <text>] [--out-dir <dir>]
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--scene <path>` | `examples/nx/minimal_scene.json` | input scene (validated with `nx_scene`) |
| `--request <text>` | warm-light request | user instruction sent to the model |
| `--out-dir <dir>` | `out/demo` | output directory for `scene_after.json`, PNGs |
| `--help` / `-h` | — | usage |

Paths are resolved against the current working directory; run from `engine/`.

Hidden child mode (used internally for rendering, not shown in `--help`):

```powershell
nx_llm_loop_demo --render-only <scene.json> <out.png>
```

It validates the scene and calls `nx_bevy_render::render_scene_to_png`, then
exits (codes mirror `nx_render_scene`: 2 IO/usage, 3 invalid scene, 4 render
failure). The parent re-executes `std::env::current_exe()` for the before and
after renders because creating two Bevy `App`s in one process is unsafe
(global renderer state); the parent process itself never starts Bevy.

## Outputs

`out/demo/` after a successful run:

| File | Content |
| --- | --- |
| `before.png` | render of the original input scene |
| `after.png` | render of the committed scene (`scene_after.json`) |
| `diff.png` | `nx_image_diff` highlight image (unchanged pixels dimmed, changed pixels warm red) |
| `scene_after.json` | canonical pretty JSON of the committed scene (`revision == 1` for the default scene) |

stdout carries **only JSON**, in two documents:

1. the summary: `ok`, `provider`, `model`, `request`, `scene`, `out_dir`,
   `attempts`, `tool_call_id`, `assistant_text`, `applied_revision`, `changed`
   (`nx_scene::SceneDiff`), `image_diff` (`nx_image_diff::ImageDiff`, including
   `changed_pixels`, `changed_ratio`, `mean_abs_error`, `max_abs_error`,
   `bbox`, `threshold`), `visual_change`, `artifacts`;
2. the undo result: `{"undo": {"revision_before_undo", "restored_revision",
   "restored_original_scene", "undo_depth", "changed"}}`.

Progress, child-render output and warnings go to stderr. The undo step also
verifies that the restored scene equals the original scene exactly; a
mismatch (or a missing undo entry) fails the run.

`image_diff` uses a per-channel delta threshold of `8` (`DIFF_THRESHOLD` in
`src/runner.rs`): pixels whose max channel delta exceeds 8 count as changed, so
sub-perceptual GPU rounding noise is ignored while any visible edit is counted.
If the committed edit is non-visual (e.g. only a `rename`), `visual_change` is
`false` and a warning is printed; the run still exits 0 because the commit and
diff are both valid.

## Tool loop and retry semantics

The only tool is `apply`; its JSON Schema requires `ops` (array of op objects)
and accepts optional `expected_revision` (integer) and `dry_run` (boolean).
The system prompt embeds the full scene JSON, the current revision, the seven
supported ops (`spawn`, `delete`, `set`, `set_transform`, `set_light`,
`set_material`, `rename`) with their field shapes, and the rules (only modify
through `apply`; never hand-edit `revision`; one atomic batch; no `dry_run` for
a commit).

Each attempt:

1. `provider.chat_stream(request)` + `collect_chat` (streamed tool-call
   fragments are reassembled by `nx_llm_api`);
2. pick the first tool call named `apply`;
3. `CommandBatch::parse(arguments)` -> `SceneStore::apply(&batch)`.

On any failure the assistant turn (with its tool calls) is appended to the
history, followed by a structured JSON result, and the model is asked again
(max `MAX_ATTEMPTS = 3`):

- parse error -> tool message `{"ok": false, "tool": "apply", "error":
  {code: "C_PARSE", ...}, "current_revision": n, "hint": ...}`;
- apply/validation error -> same shape with the `nx_commands::CommandError`
  (`code`, `message`, `path`, `hint`, `op_index`, `details`), e.g. `C_REVISION`;
- missing `apply` tool call -> a user turn with `error.code ==
  "NO_APPLY_TOOL_CALL"` (unexpected non-`apply` tool calls get an
  `UNKNOWN_TOOL` tool result first so the history stays provider-valid);
- `dry_run: true` -> `{"ok": true, "dry_run": true, "revision": n,
  "changed": ...}` as the tool result, and the loop retries for a real commit.

Provider/transport errors are surfaced immediately and are **not** retried, so
the demo never silently repeats a paid model request. If all attempts are
rejected the process exits 1 with a structured `max_attempts_exceeded` JSON
error and the store is untouched.

The default mock is adaptive in one narrow way: if its batch was rejected with
`C_REVISION`, it repairs `expected_revision` from the tool result's
`current_revision` and retries (the same repair the prompt asks a real model
to make). This means the mock also works on scenes whose revision is not 0
(the default `minimal_scene.json` is at revision 0 and commits on attempt 1
with the example batch unchanged). The mock's ops still target `sun`, `ground`
and `hero_cube`, so it is tied to minimal-scene-like scenes; use the real
provider for arbitrary edits.

## Tests

```powershell
cargo test -p nx_demo
```

Covers (no network, no Bevy App):

- mock streaming: fragmented tool-call deltas reassemble into the example
  batch, unknown requests without the `apply` tool are rejected, adaptive
  `C_REVISION` repair;
- prompt/tool schema: required/optional fields, embedded scene + revision +
  all seven ops + rules;
- loop: first-try commit + undo restoring the exact original scene; retry after
  malformed JSON, `C_REVISION`, missing tool call and `dry_run`; max-attempts
  exhaustion leaves the store untouched; provider errors abort without retry;
  provider selection (`DEEPSEEK_API_KEY` present/absent/blank);
- CLI: defaults, overrides, help/errors, structured error JSON.

The rendered before/after images are verified by the binary itself (and by the
acceptance run), not by unit tests: rendering needs a GPU/Bevy child process.

## Files

| File | Role |
| --- | --- |
| `Cargo.toml` | crate `nx_demo`, binary `nx_llm_loop_demo` |
| `src/lib.rs` | module wiring and re-exports |
| `src/mock.rs` | `MockProvider` + `MockBehavior` (offline `ProviderAdapter`) |
| `src/prompt.rs` | system prompt + `apply` JSON Schema |
| `src/runner.rs` | provider selection + `execute_tool_loop` retry loop |
| `src/main.rs` | CLI, `--render-only` child mode, render/diff/summary/undo orchestration |

## Known limitations

- The real DeepSeek path is code-complete but not live-tested here (no API
  key). It relies on DeepSeek's OpenAI-compatible function calling; if the
  model does not emit an `apply` call within 3 attempts the run exits 1 with
  the last structured tool result on stdout.
- The mock ignores `--request` (it always plans the warm-light batch) and is
  scoped to minimal-scene-like entity/material ids.
- Before/after renders must run in child processes; `--render-only` is a
  hidden mode, not a public API. Each render spins up a full Bevy app, so the
  demo takes a few seconds and needs a working wgpu adapter (as
  `nx_render_scene` does).
- `nx_llm_loop_demo` links Bevy into the same binary that runs the loop, but
  only the `--render-only` child ever constructs a Bevy `App`.
- Adding this crate makes Cargo add an `nx_demo` entry to `engine/Cargo.lock`
  on the next build; that file is git-ignored in this repository.
