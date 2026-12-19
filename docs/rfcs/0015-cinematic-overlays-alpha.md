# RFC 0015 — Cinematic render stack, telemetry text overlays and alpha-blended scene materials

- Status: implemented in this iteration (P2-4)
- Date: 2026-12-20
- Related: RFC 0013 (bloom + pump hall), `docs/nx/P2_4_PHOTO_CINEMATIC_AND_ASSET_BROWSER_REPORT.md`,
  `docs/design/TALOS_ANALYSIS_AND_PLAN.md`

## 1. Motivation

P2-3 gave the pump hall an indoor look with HDR/Bloom, procedural PBR textures
and emissive HUD art, but it was still a forward/Linear renderer with no
reflections, IBL, ambient occlusion, fog or lens treatment; its HUD values were
painted numbers; and it had no transparent materials. This RFC records the
first **cinematic/photo push**:

1. `settings.cinematic` — an opt-in, bundled render quality path.
2. `scene.overlays` — telemetry-driven text drawn into rendered frames, so HUD
   numbers change per preview frame.
3. `Material.alpha_mode` — real forward-pass alpha blending for scene materials.

Everything is opt-in; old scenes remain on the exact forward/Linear path.

## 2. `settings.cinematic: bool` (default false, omitted when false)

`nx_commands` accepts `"cinematic" => Scalar | OptionalScalar` alongside the
existing `bloom`. `settings.cinematic = true` implies HDR + TonyMcMapface +
Bloom and switches the camera/opaque path to a deferred cinematic stack:

| Feature | Implementation / values |
|---|---|
| Deferred opaque path | `DefaultOpaqueRendererMethod::deferred()` inserted before PbrPlugin init; camera `Msaa::Off` (required for deferred) |
| HDR + Bloom | `Hdr`, `Bloom { intensity: 0.32, low_frequency_boost: 0.72, ..NATURAL }`, `Tonemapping::TonyMcMapface` |
| Image-based lighting | `EnvironmentMapLight::hemispherical_gradient(cool top, blue horizon, dark floor)` generated in-engine, `intensity = 1800.0` (no external HDRI) |
| Screen-space reflections | `ScreenSpaceReflections { linear_steps: 64, bisection_steps: 8, thickness: 0.55, linear_march_exponent: 1.5, max_perceptual_roughness: 0.3..0.42, ..default }` (wet puddles) |
| Ambient occlusion | `ScreenSpaceAmbientOcclusion { radius: 0.62, constant_object_thickness: 0.36, ..default }` |
| Volumetric fog | camera `VolumetricFog { ambient_color cool blue, ambient_intensity: 0.22, step_count: 48, jitter: 0.5 }`; directional lights get `VolumetricLight`; a hall-sized `FogVolume` (`density_factor: 0.012`, scattering 0.34, absorption 0.24, asymmetry 0.62, cool `light_tint`, size 24.5×8×23) is spawned by the renderer |
| Anti-aliasing | `Fxaa::default()` (TAA was tried but blurred the small HUD text, so it is not in the stack) |
| Lens treatment | `DepthOfField { Bokeh, focal_distance 12.5, aperture f/11, max CoC 12.0 }`, `ChromaticAberration { intensity: 0.0007, max_samples: 6 }`, `Vignette { intensity: 0.32, radius: 0.62, smoothness: 6.0 }` |

The camera's `Hdr`/Bloom insertion is now keyed by
`bloom || cinematic`; the plain `bloom: true` path is unchanged.

### Limits of this stack (honest)

- Not path tracing / ray tracing, not global illumination. SSR only reflects
  what is on screen, and without TAA its rough-surface sampling is visibly
  noisy on wet puddles (we kept the slightly sparkling wet look rather than
  blur the HUD with TAA; see metrics below).
- IBL is a procedural hemispherical gradient, not an authored HDRI; it adds
  blue fill/specular but is not a substitute for a full sky/light-probe pipeline.
- Volumetric fog is Bevy's screen-space froxel pass over one homogeneous hall
  volume; no local density textures, shadows from point lights or clouds.
- DOF/chromatic aberration/vignette are fixed per-cinematic values, not scene
  tunables.
- No motion blur, no true transparency of glTF materials, no colour-grading
  UI, no exposure control; 60 fps real-time playback is still **not** done.

## 3. Telemetry text overlays (`scene.overlays`)

A new optional top-level map (empty by default, omitted):

```json
"overlays": {
  "bearing_hud_a": {
    "channel": "bearing_temp",
    "format": "{value:.0} C",
    "position": [-4.87, 4.55, 0.79],
    "rotation_euler_deg": [0, 53.9, 0],
    "world_height": 0.074,
    "erase": [0.34, 0.13],
    "background": [0.0275, 0.106, 0.157],
    "color": [0.88, 0.96, 1.0],
    "alert_color": [1.0, 0.46, 0.32],
    "alert_above": 80.0
  }
}
```

`TextOverlay` fields: `channel` (existing telemetry id), `format` (`{value}` or
`{value:.N}` placeholder; other text literal), `position` (world metres, label
centre), `rotation_euler_deg` (YXZ like transforms), `world_height` (metres,
default 0.1), optional `erase: [w,h]` + `background: [r,g,b]`, `color`,
`alert_color` + `alert_above`. Validation (E014 family) checks channel
existence, placeholder presence, finite/ranged fields, erase size and IDs.

`nx_bevy_render` has a small self-contained post-pass (`hud_overlay.rs`): after
the screenshot, it projects the plane with the scene camera (supports camera
motion), erases the painted cell if requested, and draws a **built-in 5×7
pixel font** (`0-9 A-Z . / : - + %`) into the PNG. Values are sampled from the
telemetry channel at the same `t` used for the frame; the alert colour is used
when `value >= alert_above`. Static rendering evaluates overlays at `t=0`, so
static image and sequence frame 0 show the same value (40 C) and the overlay
does not depend on an external font/UI stack. This is a renderer-level HUD
data path, not a generic 3D text/UI system:

- only a 5×7 uppercase pixel font (no lower case/Unicode/kerning);
- overlay pixels are not 3D-lit, bloomed or DOF-blurred; they are intentionally
  crisp and read like emissive LED digits;
- authored into JSON (not yet exposed in Studio forms / `set` schema / mock
  validation);
- only the pump hall's two temperature values use it; other painted HUD values
  remain authored art for now.

In the hall, `bearing_hud_a` replaces `41 C` on HUD A with the live value and
`bearing_station` replaces the `41` station KPI. At the 1.0 s peak both show
**94 C** and switch to alert red; HUD C still uses the step valve binding.

## 4. Scene-material alpha blending (`Material.alpha_mode`)

`Material.alpha_mode: Option<AlphaModeSetting>` (`"opaque"` or `"blend"`,
omitted when None). `nx_commands` accepts the field; the renderer maps `blend`
to Bevy `AlphaMode::Blend`. `base_color[3]` (and base-colour texture alpha, if
any) is then coverage; transparent surfaces render in Bevy's forward transparent
pass after opaque geometry; deferred SSR/SSAO opaque pass is unaffected.

The pump hall adds a `holo_veil` scene material (`base_color` RGB cyan with
alpha 0.13, low emissive, roughness 0.22) and four slightly-larger translucent
sheets behind the three HUD cards and the station panel (25 entities / 13
materials now). They read as faint holographic backing planes around the
crisp panels.

Scope: scene materials only; glTF embedded material `alphaMode` is still not
imported; no screen-door/mask mode; no per-object sort controls; alpha-blended
objects are not included in SSR (SSR is opaque/deferred).

## 5. Validation

- `cargo test -q -p nx_scene --test cinematic_setting --test overlays --test alpha_mode`
  — 3 + 3 + 2 = **8 new tests** (defaults omitted, true roundtrip/combine,
  non-bool rejected, overlay channel/format/range validation, alpha enum
  roundtrip/reject).
- Pump-hall static 1440×810 render succeeded; 20-frame sequence baked.
- Cinematic off vs on (same scene, same overlays, threshold 8): **896,574 /
  1,166,400 px changed (76.87%)**, MAE **9.86** — the stack visibly lifts IBL,
  reflections, fog and lens treatment across the frame.
- Static vs sequence frame 0 (threshold 8): **22,682 px changed (1.94%)**, MAE
  **0.24** — not byte-identical any more because SSR sampling is stochastic and
  static/sequence are separate Bevy app runs; visually the two are the same
  frame (both show 40 C). This supersedes RFC 0013's byte-identical claim for
  the non-cinematic P2-3 baseline.
- Frame 0 vs frame 10 peak (threshold 8): **223,257 px / 19.14%**, MAE 2.66,
  max 238; both overlays visibly read 94 C and alert red; HUD C amber.
- Real Studio backend loaded the scene (`entities=25`, `overlays=2`,
  `cinematic=true`), reported runtime 20 frames and baked all 20 (`rendered=true`,
  `dirty=false`).
- Old demo/scene regression: `bloom`/`cinematic` default false; full Rust and
  GPU suites rerun (see report). No TAA / UI font features added.

## 6. Files

- `crates/nx_scene/src/lib.rs`: `RenderSettings.cinematic`, `Scene.overlays`,
  `TextOverlay`, `AlphaModeSetting`, `Material.alpha_mode`, validation.
- `crates/nx_commands/src/lib.rs`: settings/material schema fields.
- `crates/nx_bevy_render/src/lib.rs`: deferred resource, camera/lights/fog
  components, alpha mapping; `src/hud_overlay.rs`: projection + pixel-font
  post-pass.
- `crates/nx_scene/tests/{cinematic_setting,overlays,alpha_mode}.rs`.
- `tools/generate-facility-demo.mjs`: hall `cinematic: true`, 2 overlays,
  `holo_veil` material + 4 veils.
- `apps/studio/app.js`: `Cinematic` checkbox in Settings.
- Screenshots regenerated (see P2_4 report).

## 7. Next

- Real-time tick loop/play/query/profiler (not started); TAA/exposure tuning;
  authored HDRI/light-probe IBL; volumetric density; proper 3D text/UI system;
  glTF alphaMode; broader material/preset library.
