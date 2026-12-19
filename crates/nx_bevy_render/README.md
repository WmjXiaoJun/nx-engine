# nx_bevy_render

Headless Bevy renderer for `nx` scenes (Bevy 0.20.1 / wgpu 30, Rust 1.97.1). It drives the app
manually through `SubApps` — **no window, no winit event loop** — so it can run inside CLI tools and
subprocesses.

Two entry points:

| API | Purpose |
|---|---|
| `render_scene_to_png(&Scene, out_path) -> Result<u32, String>` | Static render of the **authored** scene (the P0 render/verify slice; unchanged). |
| `render_scene_sequence(&Scene, out_dir) -> Result<Vec<PathBuf>, String>` | **Baked runtime preview**: one `frame-NNN.png` per `Scene::preview_times()` sample, rendered with the transforms from `Scene::entity_transform_at(id, t)`, all inside a **single** headless Bevy app. |

Additional public helpers for the P2-2 presentation layer (CPU-testable, no GPU needed):

| API | Purpose |
|---|---|
| `pattern_rgba(&Pattern, resolution: u32) -> Vec<u8>` | Pure RGBA8 generator for a procedural pattern (`resolution² × 4` bytes). |
| `PATTERN_TEXTURE_RESOLUTION: u32` | Side length (`256`) of the pattern textures generated for materials. |

P2-2 adds four primitives (`cylinder`, `cone`, `torus`, `capsule`), procedural
`Material.pattern` textures (`checker` / `stripes` / `grid` / `dots`) and `Material.unlit` —
see [Primitives](#primitives-p2-2), [Procedural patterns](#procedural-patterns-p2-2) and
[Unlit materials](#unlit-materials-p2-2).

P2-2 model assets (RFC-0009) add `Entity.model` — a glTF 2.0 `.gltf` or `.glb` under `assets/`
(`gltf = 1.4`, `KHR_materials_unlit` feature). Before building the app, `validate_model_assets`
preflights every visible model (missing/malformed asset → error naming entity + path). At startup
the renderer flattens glTF node transforms into children of the owning nx entity; primitives use
their glTF PBR factors (baseColor/metallic/roughness/emissive/unlit/double-sided) unless
`model.material` overrides them with a scene material. RFC-0010 adds decoded glTF images:
baseColor / metallicRoughness / normal / occlusion / emissive maps are wired to `StandardMaterial`
(sRGB vs linear, UV0/UV1, TANGENT import and generated tangents for normal maps, image cache).
GLB-embedded and external `.gltf` images work. Sampler parameters, KHR_texture_transform, UV2+,
float image formats and alpha modes remain unsupported; skins, morphs, glTF animations and
non-triangle modes are still out of scope. Roots get standard
transform/visibility companion components so Bevy hierarchy/visibility propagation is consistent
(no B0004 warnings). CPU tests use `.gltf` external buffers, `.glb`, and the generated digital-twin
asset (`assets/models/nx/twin_pump_station.glb`); the GPU test renders
`demos/scenes/digital-twin-showcase.json` and checks removal of the model changes pixels.

RFC-0011 adds the same five PBR map slots to standalone **scene materials** via
`Material.{base_color_texture, metallic_roughness_texture, normal_texture, occlusion_texture,
emissive_texture}` (`assets/...` png/jpeg). `validate_material_textures` preflights them before the app
starts; `nx_material_to_bevy` decodes them with the `image` crate (sRGB for baseColor/emissive, linear
for data maps) and built-in primitives get best-effort generated tangents when any material has a
normal map. The digital-twin demo uses a four-map deck for `plinth` and an external baseColor+emissive
screen for `telemetry_board`; CPU tests cover all five slots and missing-file preflight.

RFC-0012 adds per-frame **telemetry material bindings** for the baked sequence: `spawn_nx_scene`
inserts `NxMaterialHandles`, and `render_scene_sequence` applies
`Scene::telemetry_material_updates_at(t)` to those `Assets<StandardMaterial>` before each frame
(baseColor/emissive/metallic/roughness). Static `render_scene_to_png` stays authored and ignores
bindings; frame 0 of a scene whose binding `from` equals authored values is pixel-identical to the
static render. The digital-twin demo (2 channels / 3 bindings) is the regression fixture; the GPU
test compares t=1.0 with vs without bindings under identical motion (5,962 changed px / 1.15%).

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

## Primitives (P2-2)

`spawn_nx_scene` creates each mesh once in `Assets<Mesh>` (shared by all entities using it) and
matches `nx_scene::Primitive` to it. The four P2-2 primitives are normalized to **about 1 unit**
as documented on `nx_scene::Primitive`; the entity `transform.scale` is the only size control.
All of them carry positions, normals and **UVs**; `cube` / `sphere` / `plane` keep their exact
pre-P2-2 constructors, so old scenes render identically (verified pixel-for-pixel below).

| `Primitive` (JSON) | Bevy 0.20 mesh | Size before entity scale | UV layout |
|---|---|---|---|
| `cube` | `Cuboid::new(1, 1, 1)` (unchanged) | 1 × 1 × 1 | 0..1 per face |
| `sphere` | `Sphere::new(0.5).mesh().uv(32, 18)` (unchanged) | Ø 1 | spherical, 32 × 18 |
| `plane` | `Cuboid::new(1.0, 0.02, 1.0)` (unchanged) | 1 × 0.02 × 1 | planar 0..1 |
| `cylinder` | `Cylinder::new(0.5, 1.0).mesh().resolution(32)` | Ø 1, height 1, upright Y | U wraps the circumference, V runs along the height; caps use planar UVs |
| `cone` | `Cone::new(0.5, 1.0).mesh().resolution(32)` | base Ø 1, height 1, upright Y | Bevy's **polar** UVs (projected from above) → a grid shows concentric rings + radial spokes |
| `torus` | `Torus::new(0.25, 0.5).mesh().minor_resolution(24).major_resolution(48)` | outer Ø 1, tube Ø 0.25, lying in the XZ plane | U goes around the ring (48), V around the tube (24) |
| `capsule` | `Capsule3d::new(0.25, 0.5).mesh().longitudes(32).latitudes(24)` | Ø 0.5, **total** height 1 including caps (`2·0.25 + 0.5`), along Y | U around, V along the height; poles pinch (Bevy capsule UVs) |

Both the static render and the sequence path spawn through this same function, so the mesh set is
identical for `render_scene_to_png` and `render_scene_sequence`.

## Procedural patterns (P2-2)

An optional `materials.<id>.pattern` (`kind`, `color_a`, `color_b`, `scale`) is generated **in
memory** — no image files, no asset loading, no changes to `nx_scene`. For every patterned material
`nx_material_to_bevy(material, &mut Assets<Image>)` adds an `Image` and sets
`StandardMaterial.base_color_texture`; the sampled texture is multiplied by `base_color` as usual
in Bevy PBR (both interpreted as sRGB). Use `base_color: [1, 1, 1, 1]`
for exact pattern colours (as the gallery does); any other `base_color` tints the pattern.

### Texture contract

- **Resolution**: `PATTERN_TEXTURE_RESOLUTION = 256` → 256 × 256 px, 256 KiB raw RGBA8 per
  patterned material (one texture per material; no cross-material dedup).
- **Format**: `TextureFormat::Rgba8UnormSrgb`, `TextureDimension::D2`, single mip level,
  `RenderAssetUsages::default()` (main world + render world).
- **Sampler**: explicit **linear** (`ImageSampler::linear()`, bilinear min/mag) for every kind.
  Grid/dots are anti-aliased in the generated pixels; linear filtering keeps those edges smooth
  when magnified. No mipmaps → strongly minified checkerboards can shimmer at grazing angles.
- **Colours**: each `color_a` / `color_b` component is clamped to `0..=1` and written as
  `round(c * 255)` (8-bit sRGB bytes). Alpha is preserved and blended for anti-aliased patterns;
  the alpha channel is stored in the texture but the material keeps Bevy's default alpha mode
  (`Opaque`), so this is not a transparency/blending feature.
- **`pattern.scale`** (validated `2..=64`) is the number of pattern **cells per UV axis** (not
  pixels). `pattern_rgba(pattern, resolution)` uses the same rule for any resolution.

### `pattern_rgba` pixel rules

`pub fn pattern_rgba(pattern: &Pattern, resolution: u32) -> Vec<u8>` returns
`resolution × resolution × 4` bytes, row-major, first row at the top of the image (`v ≈ 0`),
columns along `u`. Pixel `(x, y)` is evaluated at the UV centre
`((x + 0.5) / resolution, (y + 0.5) / resolution)`:

| `kind` | Rule |
|---|---|
| `checker` | `color_a` if `floor(u·scale) + floor(v·scale)` is even, else `color_b`; the top-left cell `(0,0)` is `color_a`. |
| `stripes` | Vertical bands along U: `color_a` if `floor(u·scale)` is even, else `color_b`; constant along V. |
| `grid` | `color_a` field with thin `color_b` lines on the cell boundaries of **both** axes. Line half-width = max(4 % of a cell, 0.7 px); 1-pixel anti-aliased transition. |
| `dots` | `color_a` field with a `color_b` disc of radius 0.30 cell centred in every cell (≈ 28 % area); 1-pixel anti-aliased edge. |

`resolution == 0` returns an empty vector; `scale` is clamped to at least 1 defensively (validated
scenes are 2..=64). Checker is hard-edged (no AA); stripes are also hard-edged. **UV caveats:**
patterns follow the mesh UVs — on the cone the grid becomes a polar grid; on wrapping surfaces a
checker with an **odd** `scale` has a parity seam (even scale, as in the gallery, wraps cleanly);
capsule poles pinch dots/stripes; torus V wraps around the tube.

## Unlit materials (P2-2)

`materials.<id>.unlit: true` maps directly to `StandardMaterial::unlit = true`: lighting
(directional/point lights, shadows, PBR shading) is skipped and `base_color × pattern` is emitted
as-is. `base_color` / `pattern` still apply. There is no bloom / HDR post-processing, and
`emissive` keeps its existing meaning for lit materials. `neon_sign` in the gallery is an unlit
striped cube (pink/cyan, visibly unshaded next to the lit, shaded objects).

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

- Default run (no GPU needed): **11 lib unit tests + 1 bin test = 12 passed**, 2 ignored.
  The original 5 cover three-digit/ordered frame names vs `preview_times().len()`, the strict
  `frame-NNN.png` filter, old-frame cleanup leaving unrelated files/nested dirs alone, `t = 0`
  equals the authored transform (and the sequence bridge agrees with the spawner's conversion),
  and the CLI JSON shape.
  The 7 new P2-2 CPU tests cover: `pattern_rgba` byte size / RGBA values / alpha preservation;
  checker 2-colour alternation + scale changing cell size; stripes vertical bands + scale;
  grid field + thin anti-aliased lines; dots centred discs + anti-aliased edges + scale period;
  the generated `Image` being 256² `Rgba8UnormSrgb` with an explicit (linear) sampler and
  `nx_material_to_bevy` wiring `pattern` → `base_color_texture` and `unlit` → `unlit` (plain
  materials allocate no texture); and `pattern-gallery.json` covering all four new primitives, all
  four pattern kinds, `unlit`, and every patterned material producing a non-solid-colour texture.
- `tests/sequence_gpu.rs` is `#[ignore]`d because it needs a wgpu adapter; it now has **2** tests:
  - `orbit_showcase_sequence_is_complete_moving_and_matches_static_at_frame_zero` bakes
    `demos/scenes/orbit-showcase.json` into `out/runtime_preview_test/` and checks: 16 frames,
    ordered `frame-000..015.png`, 640×360, stale `frame-099.png` removed while `keep.txt` survives,
    frame 000 == static render (0 changed pixels at threshold 8), sampled frames 0/4/8/15 differ,
    and a second bake reproduces frame 000. It also prints the `nx_image_diff`-style numbers.
  - `pattern_gallery_renders_new_primitives_patterns_and_unlit` renders
    `demos/scenes/pattern-gallery.json` to `out/visual_check/pattern-gallery-gpu-test.png` and
    asserts 960×540, 27 pumped frames, > 200 unique colours, mean brightness > 10, dominant colour
    share in 20–80 % (not solid / not mostly empty), and > 1.5 % saturated ("colourful") pixels
    from the patterned/unlit objects.

## Verification record — P2-1 runtime preview (2026-12-17)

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
| `cargo test -q -p nx_bevy_render` | **5 passed**, 0 failed, 1 ignored at P2-1 (P2-2 adds 7 CPU tests: now 12 passed / 2 ignored) |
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

## Verification record — P2-2 primitives / patterns / unlit (2026-12-18)

Environment: same Windows machine, debug build, Rust 1.97.1, Bevy 0.20.1 / wgpu 30,
`nx_image_diff` threshold 8. Artifacts kept under `engine/out/visual_check/`:
`pattern-gallery.png`, `pattern-gallery-gpu-test.png`, `before-*` / `after-*` old-scene renders,
`before-orbit/`, `after-orbit/` sequences, and close-up crops in `crops/`.

Commands actually run from `engine/`:

```text
cargo test -q -p nx_bevy_render
cargo run -q -p nx_bevy_render --bin nx_render_scene -- demos/scenes/pattern-gallery.json out/visual_check/pattern-gallery.png
cargo check -p nx_studio_server -p nx_demo
cargo test -q -p nx_bevy_render --test sequence_gpu -- --ignored --nocapture
```

| Check | Result |
|---|---|
| `cargo test -q -p nx_bevy_render` | **12 passed** (11 lib + 1 bin), 0 failed, **2 ignored** (GPU tests) |
| ignored GPU tests | **2 passed** in 14.5 s (orbit sequence baked twice + static; pattern-gallery static) |
| `cargo check -p nx_studio_server -p nx_demo` | **exit 0** (both dependent crates compile with the new material fields) |
| pattern-gallery render | `rendered 960x540 scene in 27 frames`, 257,697-byte PNG; sha256 `729086c1…9784d3` reproduced identically on a second run and by the GPU test |
| pattern-gallery pixel stats | 960×540 = 518,400 px; **9,237 unique RGB colours**; mean brightness **45.16 / 255**; dominant colour share **51.7 %** (the dark clear-colour background); saturated (channel spread ≥ 60) share **6.8 %** → not all black, not a solid colour |
| visual inspection | checker floor; coral/cream striped torus; teal polar-grid cone; violet/gold dotted capsule; striped cylinder; pink/cyan **unlit** neon cube; chrome orb; charcoal plinth — all visible, no obvious UV/stretch bugs (`out/visual_check/crops/*.png`) |

Old-scene regression (the **pre-P2-2 binary** rendered `before-*` first, then the new binary rendered
`after-*`; `nx_image_diff` between them):

| Scene | Size | changed_pixels | mean_abs_error | max_abs_error |
|---|---|---:|---:|---:|
| `demos/scenes/amber-atelier.json` | 960×540 | **0** | 0.0 | 0 |
| `demos/scenes/daylight-study.json` | 960×540 | **0** | 0.0 | 0 |
| `examples/nx/minimal_scene.json` | 640×360 | **0** | 0.0 | 0 |

So cube / sphere / plane and the material mapping are pixel-identical to P2-1; the new primitives /
pattern / unlit code paths are additive. Runtime preview still works: `orbit-showcase` re-baked
after the changes gave 16/16 frames whose SHA-256 is byte-identical to the pre-change 16 frames
(same stdout JSON, 0 panics).

The ignored GPU test printed for the gallery:
`pattern-gallery: 960x540, unique_colours=9237 mean_brightness=45.16 dominant_colour_share=0.517 colourful_share=0.068`.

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
- **Pattern textures:** 256² RGBA8 sRGB, generated per material (256 KiB raw each, no dedup), single
  mip level with a linear sampler — no mipmaps, so strongly minified checkerboards can shimmer at
  grazing angles. There is no texture transform / UV offset, no normal/roughness/emissive pattern
  maps, and the texture alpha is stored but the material stays `alpha_mode: Opaque` (no
  transparency). Patterns follow Bevy's mesh UVs: cone = polar projection (grid → rings + spokes),
  torus V wraps the tube, capsule poles pinch, and a checker with odd `scale` has a parity seam on
  wrapping surfaces. `pattern.scale` is cells per UV axis (2..=64), not pixels.
- **New primitives:** fixed tessellation (32-segment cylinder/cone, 48×24 torus, 32×24 capsule), no
  LOD/custom mesh; sizes are normalized to ≈1 unit before `transform.scale` as documented on
  `nx_scene::Primitive` (torus outer Ø 1, capsule total height 1 incl. caps).
- **`MeshRenderer.cast_shadow` is still not mapped** by this renderer (pre-existing behaviour: all
  meshes can cast, lights have shadows enabled). Changing that would alter existing scenes'
  output, so it was left untouched here.
