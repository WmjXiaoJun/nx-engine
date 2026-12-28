# P2-44 Report — Animator F-curve view: SVG X/Y/Z curves with easing-faithful sampling

> **Follow-up:** P2-45 makes the curve view value-editable via per-component
> drag handles + 编辑分量 selector; all 42 E2Es pass. See
> `P2_45_ANIMATOR_FCURVE_VALUE_DRAG_REPORT.md` and RFC 0057.

- Date: 2026-12-28
- Baseline: P2-43 code `9df330d` / docs `4ecf234` (Rust 573 / 5 ignored; server
  147; MCP 10; 40 Studio E2Es 596 checks; mock 332; CI run `52312280160` 5/5)
- Goal round 21/28. Adds a **曲线 F-Curve** view inside Animator: per-track SVG
  charts of X/Y/Z value curves sampled with the same easing semantics as
  `nx_scene` (linear, step holds start, smooth = smoothstep `3u²−2u³`), key dots
  + clickable key bands with shared selection, selected-key line/detail,
  playhead overlay. Read-only curve visualisation; value/time editing stays in
  Sequencer (time drag from P2-43). Studio-only; no server/schema change.

## 1. Result

![Animator 曲线 F-Curve：hero_cube translation 的 X/Y/Z 曲线（Y 为平滑曲线，X/Z 平线），关键帧 #3 @ 1.00 s 选中，播放头与图例 min..max](screenshots/studio-animator-curves-bounce.png)

![pulse：capsule translation + scale 两条轨道的 F 曲线，选择 scale 关键帧 #1 @ 0.00 s](screenshots/studio-animator-curves-pulse.png)

- `state.animatorView` timeline (default) / curves; toolbar row `视图：时间线 | 曲线 F-Curve`
  (`#animator-view-timeline`, `#animator-view-curves`).
- `buildAnimatorCurves(ctx, duration)` in `renderAnimator()` replaces ruler/lanes
  when curves selected: one `.animator-curve-chart[data-track-index]` per track
  with header + X/Y/Z legend ranges, SVG 1000×140, grid, 3 paths × 65 samples
  (`data-min/max/samples`), 3 dots per key, selected key dashed line, 32-unit
  pointer key bands, playhead overlay, axis labels. Summary note and detail hint
  updated for curves.
- `animatorCurveValue` matches server easing: step→0, smooth→`3u²−2u³`, linear
  otherwise; samples 64 intervals across duration; per-component auto-range
  (12% pad; ±1 when constant).
- Band click sets shared `state.sequencer.trackIndex/keyIndex`, re-renders and
  `seekAnimatorTo(at)`; detail + 在 Sequencer 编辑 work; selection survives
  timeline↔curves toggles; clip switching resets selection.
- New E2E `browser-animator-curves-e2e.mjs` (animation-showcase, 4152 / CDP
  9378): **14/14** — default timeline + toggle; bounce 2 charts/6 paths/65
  samples/legends/15 points/5 bands/playhead/revision 0; smoothstep vs linear
  geometry check at t=0.125 s (SVG y matches smooth ≈0.980, >4px from linear
  1.0875); click band key #3 → selected band/dots/line + detail; toggle
  timeline↔curves keeps key #3; pulse charts/ranges/selection cleared; click
  pulse scale key #1; 在 Sequencer 编辑 → pulse capsule scale key #1 form at
  0.00; no JS/console errors.
- 41 Studio E2Es **610 checks** green (40 prior/596 + 14); mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Animator F-curve view E2E | **14/14** |
| Prior 40 Studio E2Es | 596 checks green (unchanged) |
| **41 Studio real-Chrome E2Es total** | **610 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `52316799677` (commit `b3bc0e6`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/animator-curves-e2e/` (result JSON,
`animator-curves-bounce.png`, `animator-curves-pulse.png`).

## 3. Files changed

- `apps/studio/app.js`: `animatorCurveValue`, `buildAnimatorCurves`; state
  `animatorView`; Animator view toggle row; curves branch in `renderAnimator`;
  curves note/detail hint.
- `apps/studio/style.css`: `.animator-view-row`, `.animator-curve-*` (charts,
  svg, legend, dots, bands, keyline, playhead, axis).
- New E2E `crates/nx_studio_server/scripts/browser-animator-curves-e2e.mjs`.
- Docs/screenshots: RFC 0056, this report, README/USER_GUIDE/plan/demos README,
  P2_43 follow-up; `studio-animator-curves-bounce.png`,
  `studio-animator-curves-pulse.png`.

## 4. Still NOT implemented (honest)

- **Read-only curves**: no vertical/horizontal point drag in the chart, no
  Bezier tangent handles / auto-clamp tangents, no add/delete key from chart,
  no F-curve editing panel; values/easing still via Sequencer form (time drag
  only in Sequencer timeline from P2-43). No per-component visibility toggle,
  numeric y ticks (only legend min..max swatches), zoom/pan, normalized/fit
  modes, ghost/compare curves, or chart playhead drag; SVG stretches to width
  (`preserveAspectRatio=none`, non-scaling strokes); all tracks stacked with no
  filtering; track selection only via key click.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  editable F-curves/autokey/onion/clip blending, live animation evaluation,
  live 60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
