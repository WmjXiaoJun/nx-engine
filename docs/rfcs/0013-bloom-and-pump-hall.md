# RFC 0013 — Optional HDR + Bloom and the indoor pump-hall flagship demo

- Status: implemented in this iteration
- Date: 2026-12-20
- Related: RFC 0009–0012 (model/GLB assets, glTF textures, scene-material textures,
  telemetry bindings), `docs/design/TALOS_ANALYSIS_AND_PLAN.md`

## 1. Motivation

The indoor reference ask (dark steel pump hall, electric-blue pump trains, wet
floor, floating cyan HUDs, holographic scan rings, window bloom) is dominated
by **glow and contrast**. NX's renderer had emissive materials but rendered to
an LDR camera with no overflow, so bright HUD lines, windows and rings could
never bloom. At the same time the old outdoor `digital-twin-showcase.json` is a
regression fixture hard-coded by several E2E/Rust tests; it must keep its
current pixels and counts.

Therefore this change is strictly **opt-in**, scene-level, and the flagship
demo is a new scene/model rather than an edit of the old demo.

## 2. Contract: `settings.bloom`

```json
"settings": {
  "width": 1440,
  "height": 810,
  "clear_color": [0.004, 0.006, 0.01],
  "active_camera": "camera",
  "bloom": true
}
```

- Type `bool`, default **false**. `false` is omitted from serialized JSON.
- Strict decoder: non-boolean values are rejected; unknown settings keys (e.g.
  `bloom_radius`) are still rejected with precise path; no free-form tuning knob.
- `nx_commands` Settings schema accepts `bloom` as `Scalar | OptionalScalar`
  (`set settings.bloom true/false`).
- Studio v2 settings form exposes a checkbox `HDR + Bloom（自发光泛光）`; it sends
  `set settings.bloom` only when changed. When the form replaces the whole
  settings object (active camera missing branch), it carries the desired bloom.
- Mock Studio needs no change: `settings.bloom` is preserved as an ordinary
  scene field; old mock smoke remains green.

## 3. Renderer implementation

In `crates/nx_bevy_render/src/lib.rs`:

- `tonemapping = if scene.settings.bloom { Tonemapping::TonyMcMapface } else { Tonemapping::Linear };`
- if bloom is on, the camera entity also gets `Hdr` and
  `Bloom { intensity: 0.32, low_frequency_boost: 0.72, ..Bloom::NATURAL }`
  (`bevy::post_process::bloom::Bloom`).
- bloom off keeps the exact old camera path (LDR, linear tonemapping).
- No new postprocess controls, no SSR, no volumetric lighting, no transparent
  blending, no IBL; the halo is a stylised HDR bloom, not a physically based
  atmosphere.

## 4. Flagship assets

Generated deterministically by `tools/generate-facility-textures.mjs` and
`tools/generate-facility-demo.mjs` (zero npm; Node builtins only):

- `assets/textures/nx/facility/` — 22 original PNGs: wet-concrete floor
  (albedo/normal/MR/AO, 1024×768, channels documented in that directory's
  `README.md`), back/left wall (high windows, steel frame, signage), holographic
  `hud_station.png` (640×900), `hud_unit_{a,b,c}.png` (512×288), gauge dial,
  labels, embedded paint/steel/roof detail maps and hazard stripe.
- `assets/models/nx/facility/north_booster_hall.glb` — 454 KB, **592 nodes /
  37 meshes / 27 materials / 9 images** (floor/wall external PBR maps +
  embedded detail maps). Three large pump trains (motor with cooling ribs and
  fan cowl, orange coupling guard, teal volute, flanges, bolts, suction/discharge
  pipework, gate valve + red handwheel, gauge stub, holo hub rings and floor
  rings/ticks), steel columns/trusses/mezzanine railings/hanging cool + warm
  luminaires, overhead pipe headers, two filter vessels, electrical cabinets,
  bollards and junction boxes.
- `assets/models/nx/facility/unit_ui_quad.glb` — one reusable unit quad with
  top-left PNG UVs. HUD/label/gauge scene entities use `model.material` to bind
  a scene material (so telemetry bindings still work) without Bevy's built-in
  cube UV orientation. (The built-in cube's UVs made text render upside down;
  GLB box/wall UVs were also flipped to the top-left convention.)
- `demos/scenes/digital-twin-pump-hall.json` — **21 entities** (camera,
  5 lights, hall model, 4 HUD model entities, 3 gauges, 8 nameplates) and
  **12 scene materials**. `session` has `settings.bloom = true`;
  `runtime` = 10 fps × 2 s = 20 frames; 2 telemetry channels
  (`bearing_temp`, `valve_state`) and 3 bindings:
  - `bearing_temp` 40 → 94 °C at 1.0 s → 40: `hud_a.emissive` and
    `hud_station.emissive` go cyan-white → red;
  - `valve_state` step 0 → 1 → 0: `hud_c.emissive` goes cyan-white → amber.
  At t=0 all `from` values equal the authored material emissive; frame 0 is
  pixel-identical to the static render.

The old `demos/scenes/digital-twin-showcase.json`, `twin_pump_station.glb`, old
textures, and their E2E/Rust expectations are untouched.

## 5. Validation

- `cargo test -q -p nx_scene --test bloom_setting` — 4 tests (default false
  omitted; true roundtrip; non-boolean rejected; unknown keys rejected).
- Static `nx_render_scene` 1440×810 → `docs/nx/screenshots/digital-twin-pump-hall.png`.
- `nx_render_sequence` 20 frames → `out/pump_hall_preview/`; SHA-256 of frame 0
  equals static (byte-identical). Peak frame 10:
  `nx_image_diff frame-000 frame-010 --threshold 8` → changed **203,913 /
  1,166,400 (17.48%)**, MAE 3.20, max 92, bbox 1076×479 — HUD A/station red and
  HUD C amber with bloom halos; frame 0 vs static 0 px.
- Human-eye review: v4 bright render shows the intended blue pump trains,
  glowing floor/holo rings, upright HUD/labels, wet floor, windows and HUD.
- Old demo regression: `cargo test` suites and old `bloom` default false keep
  old scenes unchanged; explicit `settings.bloom` on the old demo was only used
  as a temporary manual test.

## 6. Screenshots

- `docs/nx/screenshots/digital-twin-pump-hall.png` — 1440×810 static
- `docs/nx/screenshots/digital-twin-pump-hall-peak.png` — frame 10 telemetry peak
- `docs/nx/screenshots/digital-twin-pump-hall-contact-sheet.png` — frames
  0/4/8/10/14/19

## 7. Reproduce

```powershell
node tools/generate-facility-textures.mjs
node tools/generate-facility-demo.mjs
cargo run -q -p nx_bevy_render --bin nx_render_scene -- `
  demos/scenes/digital-twin-pump-hall.json docs/nx/screenshots/digital-twin-pump-hall.png
cargo run -q -p nx_bevy_render --bin nx_render_sequence -- `
  demos/scenes/digital-twin-pump-hall.json out/pump_hall_preview
```

## 8. Honest limits

- This is a **stylised real-time approximation** of the reference image, not a
  photorealistic match. NX still lacks alpha blending, SSR/reflection probes,
  IBL, volumetrics, motion blur/DoF, and real-time tick playback; floor
  reflections/light streaks are baked into the generated texture; HUDs are
  opaque emissive panels (no glass); pump/interior detail is procedural
  geometry, not scanned assets.
- The HUD text values are authored art (e.g. station row says TEMP 41 °C); the
  live telemetry only tints the material emissive in this iteration and does not
  rewrite the glyphs. A later step is runtime-generated HUD data.
- 592 nodes is a demo-scale showcase; no LOD/instancing or performance budget.
- Bloom adds a tonemap/HDR path and about one extra render pass; it is opt-in
  per scene.
