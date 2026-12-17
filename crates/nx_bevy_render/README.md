# nx_bevy_render

Headless Bevy renderer for `nx` scenes (Bevy 0.20.1 / wgpu 30, Rust 1.97.1). It drives the app
manually through `SubApps` — **no window, no winit event loop** — so it can run inside CLI tools and
subprocesses.

Two entry points:

| API | Purpose |
|---|---|
| `render_scene_to_png(&Scene, out_path) -> Result<u32, String>` | Static render of the **authored** scene (the P0 render/verify slice; unchanged). |
| `render_scene_sequence(&Scene, out_dir) -> Result<Vec<PathBuf>, String>` | **Baked runtime preview**: one `frame-NNN.png` per `Scene::preview_times()` sample, rendered with the transforms from `Scene::entity_transform_at(id, t)`, all inside a **single** headless Bevy app. |

## CLI

```text
cargo run -q -p nx_bevy_render --bin nx_render_scene    -- <scene.json> <out.png>
cargo run -q -p nx_bevy_render --bin nx_render_sequence -- <scene.json> <out_dir>
```

`nx_render_scene` is unchanged (stdout: `rendered 640x360 scene in 27 frames -> out/.../static.png`).

`nx_render_sequence` loads + validates the scene, calls `render_scene_sequence`, and prints
**exactly one JSON line on stdout**:

```json
{"duration_s":2.0,"fps":8,"frames":16,"loop":true,"out_dir":"out/runtime_preview_check"}
```

The five keys are `frames`, `fps`, `duration_s`, `loop`, `out_dir` (the `out_dir` argument as
given). Bevy's own INFO/WARN logs go to **stderr**, so capture stdout separately when parsing.
Exit codes: `2` usage / unreadable file, `3` scene validation failed, `4` render failed (message on
stderr, including the failing frame index and sample time).

## Frame naming and sample contract

- Files: `out_dir/frame-000.png`, `frame-001.png`, … — index is `usize` zero-padded to **three**
  digits (`format!("frame-{index:03}.png")`).
- Count: `frames.len() == scene.preview_times().len()` — `t_k = k / fps` for
  `k = 0..max(2, ceil(duration_s * fps))` (16 by default; at most 48 for fps 12 / 4 s).
- Size: every frame is exactly `scene.settings.width × scene.settings.height` (the offscreen
  `Rgba8UnormSrgb` target), same camera/projection/material/lighting setup as the static render.
- For each sample `t`, every rendered entity's Bevy `Transform` is set to
  `scene.entity_transform_at(id, t)` — matched by the entity id stored in its Bevy `Name` — so
  **cameras, lights and meshes all move**. `t = 0` evaluates the authored transform unchanged;
  `frame-000.png` is therefore pixel-identical to `render_scene_to_png` of the same scene (measured
  below). Hidden entities are not spawned and not animated.
- A scene without a `runtime` block or any `motion` still produces the default 16 samples; all
  frames then show the authored scene.
- `runtime.fps` is a **sampling rate**, not a playback performance claim.

### Output directory handling

- `out_dir` is created if missing.
- Before rendering, **only** files directly inside `out_dir` whose name is exactly `frame-NNN.png`
  (three ASCII digits) are deleted; unrelated files and subdirectories are left alone. This removes
  leftover frames from an earlier, possibly longer run.
- Each target path is also removed immediately before its own capture, so a stale file can never be
  mistaken for a new frame.
- On success the returned `Vec<PathBuf>` is in sample order. On error, frames already written by
  this call (plus the in-progress path) are removed, so a failed bake does not look like a valid
  sequence.
- Do not run two bakes into the same `out_dir` concurrently — they share frame names.

### Failure handling

- Invalid scene → `Err("scene is invalid:\n…")`; no active camera → `Err("scene has no active
  camera; …")` (same messages as the static path).
- Per-frame timeout: 60 s (`SEQUENCE_FRAME_TIMEOUT`); the error names the frame index, `t`, path
  and timeout.
- Each frame uses a fresh `Screenshot::image` observer. Its completion flag is only set after
  `save_to_disk` returns; the wait loop requires that flag, then validates that the file exists, is
  non-empty and starts with the PNG signature. A screenshot entity removed before capture fails
  fast instead of waiting for the timeout.
- No two captures are in flight at once: the next sample only starts after the previous frame is
  written and validated, so frames cannot contain the previous sample's image.

## How one sequence is rendered (single app)

1. Validate scene + resolve active camera; compute `preview_times()`; create `out_dir`; delete old
   `frame-NNN.png`.
2. Build the windowless Bevy app **once** (`WindowPlugin { primary_window: None, … }`,
   `RenderPlugin { synchronous_pipeline_compilation: true, … }`, offscreen image target). Pump
   `WARMUP_FRAMES = 24` frames for asset upload, pipeline compilation and lighting/shadows.
3. Resolve the id → Bevy `Entity` map from the main-world `Name` components (must cover every
   visible scene entity).
4. Per sample `t`: write all `Transform`s (`bevy_transform_from`, the same YXZ-Euler conversion the
   static spawner uses) → pump **one settle frame** so transform propagation + the camera render
   pick up the new pose → remove the old target file → spawn
   `Screenshot::image(target).observe(observer)` (the observer calls `save_to_disk` and then sets an
   `Arc<AtomicBool>`) → pump and poll until that flag (or timeout) → validate the PNG → next sample.
   Completed screenshot entities are despawned by Bevy on the next frame's `First`; the fresh
   observer is only registered for its own capture.
5. Return the ordered frame paths.

The app, render world, materials, meshes, pipeline caches and render target are reused for all
samples (never one `App` per frame; no window is created).

## Bevy 0.20.1 workaround: light extraction and retained shadow views

This is important when touching the sequence path or upgrading Bevy.

**Symptom (before the fix):** sequence rendering stopped at `frame-002.png` with
`failed to render frame 2 (t=0.25s, …): screenshot was not written within 60s`, although frames 0
and 1 were saved. stderr contained a render-thread panic:

```text
thread 'Render thread' panicked at crates\bevy_pbr\src\render\light.rs:3113:18:
Failed to get point light visible entities: QueryDoesNotMatch(258v0, ArchetypeId(312))
```

**Cause:** `bevy_pbr::extract_lights` is change-filtered. When the camera moves and the single point
light (the `lantern`) is culled out of the camera's view, the visibility system stops touching its
`CubemapVisibleEntities`, so the light is not re-extracted that frame; `extract_lights`' cleanup pass
then removes `RenderShadowMapVisibleEntities` from the light's render entity. The retained point-light
shadow views are still walked by `specialize_shadows`, which calls
`get_shadow_map_visible_entities(...).expect("Failed to get point light visible entities")` — the
render thread panics and dies, so later screenshots never arrive and the next sample times out.
Isolation on `orbit-showcase` variants confirmed it: camera-only and camera+cube motion failed;
camera static with only the lantern orbiting passed; removing the `PointLight` passed; the
one-shot static render (camera never moves) passed.

**Workaround (minimal, sequence app only):** the sequence app registers
`keep_lights_in_extract_query` in `Update`; it calls `set_changed()` on every `PointLight`,
`SpotLight` and `DirectionalLight` each frame. That keeps all lights in the extract query every
frame, so the shadow visible-entity lists are never dropped from under the retained shadow views.
Light **values** are untouched, hence pixels are unchanged (frame-000 vs static diff is 0 changed
pixels, below); the static single-image path does **not** install this system and its behaviour is
unchanged. Previously failing variants (`camera-only`, `no-lantern-motion`) then rendered 16/16
frames with no panics. No Bevy source, `nx_scene`, or other crate was modified for this.

**Upgrade note:** this is a workaround for a Bevy 0.20.1 bug, not a design choice. After upgrading
Bevy, re-run the ignored GPU test on `orbit-showcase` (camera moving + point light + moving camera
away from the lantern) and check whether `extract_lights`' cleanup/retained-shadow-view behaviour
has been fixed upstream; if so, `keep_lights_in_extract_query` can be removed. If a future upgrade
reintroduces a render-thread panic, this is the first place to look.

## Tests

```text
cargo test -q -p nx_bevy_render
cargo test -q -p nx_bevy_render --test sequence_gpu -- --ignored --nocapture
```

- Default run (no GPU needed): 4 lib unit tests + 1 bin test = **5 passed**, 1 ignored. They cover
  three-digit/ordered frame names vs `preview_times().len()`, the strict `frame-NNN.png` filter,
  old-frame cleanup leaving unrelated files/nested dirs alone, `t = 0` equals the authored transform
  (and the sequence bridge agrees with the spawner's conversion), and the CLI JSON shape.
- `tests/sequence_gpu.rs` is `#[ignore]`d because it needs a wgpu adapter. It bakes
  `demos/scenes/orbit-showcase.json` into `out/runtime_preview_test/` and checks: 16 frames,
  ordered `frame-000..015.png`, 640×360, stale `frame-099.png` removed while `keep.txt` survives,
  frame 000 == static render (0 changed pixels at threshold 8), sampled frames 0/4/8/15 differ,
  and a second bake reproduces frame 000. It also prints the `nx_image_diff`-style numbers.

## Verification record

Environment: Windows, debug build, Rust 1.97.1, Bevy 0.20.1 / wgpu 30, `nx_image_diff` threshold 8.
Date: 2026-12-17. Artifacts kept under `engine/out/runtime_preview_check/` (`frame-000.png` …
`frame-015.png` plus `static.png`).

Commands actually run from `engine/`:

```text
cargo test -q -p nx_bevy_render
cargo run -q -p nx_bevy_render --bin nx_render_scene    -- demos/scenes/orbit-showcase.json out/runtime_preview_check/static.png
cargo run -q -p nx_bevy_render --bin nx_render_sequence -- demos/scenes/orbit-showcase.json out/runtime_preview_check
target/debug/nx_image_diff.exe out/runtime_preview_check/frame-000.png out/runtime_preview_check/static.png --threshold 8 --json
cargo test -q -p nx_bevy_render --test sequence_gpu -- --ignored --nocapture
```

Results (with the Lead-fixed `orbit-showcase` camera `spin_deg_per_s: [0, -90, 0]`, which keeps
the camera aimed at the stage for the whole orbit):

| Check | Result |
|---|---|
| `cargo test -q -p nx_bevy_render` | **5 passed**, 0 failed, 1 ignored (GPU integration test) |
| ignored GPU test | **1 passed** in 14.3 s (bakes the sequence twice + one static render) |
| `nx_render_sequence` | exit 0; stdout `{"duration_s":2.0,"fps":8,"frames":16,"loop":true,"out_dir":"out/runtime_preview_check"}` |
| frames | 16 files `frame-000.png` … `frame-015.png`; every one **640×360** (100–104 KB each) |
| timing, bare `target/debug/nx_render_sequence.exe` | **4.4–4.5 s** end-to-end for 24-frame warmup + 16 samples (≈0.12 s marginal per extra sample; a 2-frame bake takes 2.77 s, i.e. ≈2.5 s fixed startup/warmup). `cargo run` measured 7.6 s including compile/link on the first run. Debug build — not a 60 fps claim. |
| frame-000 vs static (`render_scene_to_png`) | **changed_pixels = 0 / 230400, changed_ratio = 0.0, mean_abs_error = 0.0, max_abs_error = 0** → pixel-identical at t = 0 |
| frame-000 reproducibility | sha256 `c18dd236…4ba1502c` identical across repeated bakes |
| render-thread panics | 0 (stderr only Bevy INFO/WARN logs) |

Frame pair diffs (`nx_image_diff --threshold 8`; total 230,400 pixels):

| Pair | changed_pixels | changed_ratio | mean_abs_error | max_abs_error | bbox |
|---|---:|---:|---:|---:|---|
| frame-000 vs frame-004 | 40,241 | 17.47% | 5.454 | 249 | x0 y158 640×171 |
| frame-000 vs frame-008 | 39,032 | 16.94% | 5.975 | 249 | x152 y158 354×193 |
| frame-000 vs frame-015 | 84,652 | 36.74% | 7.856 | 249 | x0 y158 640×202 |
| frame-004 vs frame-008 | 44,463 | 19.30% | 7.452 | 249 | x0 y158 640×193 |
| frame-008 vs frame-015 | 77,779 | 33.76% | 8.078 | 249 | x0 y158 640×202 |

The same numbers are asserted by the ignored GPU test (frames 0/4/8/15 pairs and frame-000 vs
static). Visual spot-check: frame-004 and frame-008 both show the cube, sphere, ice cube and lantern
(the scene stays in view for the whole orbit after the Lead's camera-spin fix).

## Limitations

- **Baked preview, not real-time.** 16 frames take ~4.5 s on this machine in a debug build (≈3–4
  baked frames per second end-to-end) — there is no 60 fps viewport. Each sample is a synchronous
  headless render + GPU readback + PNG encode; cost scales with `frame_count` (24-frame warmup is
  paid once, then per-sample cost).
- **No game loop.** No physics, animation clips/skinning, audio, input or gameplay; only the
  deterministic `spin` / `orbit` transforms of `nx_scene`, sampled at `k / fps`. Playback
  (Play/Pause/Step/loop) is the Studio frontend's job; this crate only bakes frames.
- **Single active camera only** (same restriction as the static renderer), and only the active
  camera's target is captured.
- **Hidden entities** are not spawned and therefore not moved/captured (they are invisible either
  way). Entities are matched by name == scene entity id; an internal mismatch returns an error.
- **Per-frame memory/sync cost:** `save_to_disk` encodes a PNG synchronously inside the observer on
  the main thread; each frame is validated before the next starts. A stuck capture fails after the
  60 s per-frame timeout and cleans up partial frames.
- **Concurrency:** one `out_dir` per bake; concurrent bakes into the same directory would share
  frame names.
- **Bevy 0.20.1 workaround:** `keep_lights_in_extract_query` is a minimal engine-bug workaround kept
  on the sequence app only; review it when upgrading Bevy (see above).
- The scene JSON is never edited by the renderer; transforms are evaluated per sample in memory.
