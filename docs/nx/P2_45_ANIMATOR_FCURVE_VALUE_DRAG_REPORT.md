# P2-45 Report — Editable F-curve component handles: vertical drag changes key values

> **Follow-up:** P2-46 adds project thumbnails (server after.png snapshot,
> `/api/project-thumb`, modal/Content Library cards, rename/trash/restore/purge
> lifecycle); all 43 E2Es pass. See `P2_46_PROJECT_THUMBNAILS_REPORT.md` and RFC
> 0058.

- Date: 2026-12-28
- Baseline: P2-44 code `b3bc0e6` / docs `258c600` (Rust 573 / 5 ignored; server
  147; MCP 10; 41 Studio E2Es 610 checks; mock 332; CI run `52316799677` 5/5)
- Goal round 22/28. Turns the P2-44 read-only F-curve view into a **value
  editor**: 3 transparent handles per key (X/Y/Z), vertical drag changes one
  component via the chart's auto-range mapping, 编辑分量 selector resolves
  overlapping constant-component handles, commit through existing
  `sequencerCommitKeys` → one CAS apply + undo. No Bezier/tangent or time edit
  in curves (time drag remains Sequencer P2-43).
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Animator 曲线拖拽改值：hero_cube translation Y 曲线提升到 2.16（图例 Y 0.80..2.16）、选中关键帧 #2 @ 0.50 s、编辑分量选择器](screenshots/studio-animator-curve-y-dragged.png)

- `buildAnimatorCurves`: 3 `circle.animator-curve-handle[data-track-index]
  [data-key-index][data-component]` per key (r=9, transparent, pointer-events
  all, `cursor: ns-resize`) after the key bands; visible dots follow live.
  Component selector row `编辑分量：全部 X Y Z`
  (`#animator-curve-component-all|x|y|z`, `[data-animator-curve-component]`,
  state `animatorCurveComponent` default `all`); specific component renders
  only its 10 handles (bounce: 30 all / 10 each) to make overlapping constant
  X/Z handles independently draggable; hint `曲线重叠时先选具体分量再拖圆点`.
- `attachAnimatorCurveHandleDrag`: 3px threshold; `.is-dragging` +
  `.animator-curve-drag-tip` (`Y 1.95 → 2.16`); mapping uses wrap height,
  140-unit view box, 124-unit plot, old component auto-range
  `[min−12%span, max+12%span]` (or ±1 constant); 2-decimal rounding; release
  calls `sequencerCurveValue`; no-move click selects key + `seekAnimatorTo(at)`.
- `sequencerCurveValue`: replaces only the dragged component (finite/unchanged
  guards), deep-clones track keys, sets selection, calls
  `sequencerCommitKeys(..., "已拖动曲线 <target> · <property> 关键帧 #N
  <X|Y|Z>: old → new（apply 可 undo）")` → one CAS `animations` apply; chart
  auto-ranges/dots/detail/selection re-render; one undo restores exact values.
- Summary note updated truthfully: timeline rule “此页不直接修改关键帧” still
  stated; curves view can drag component dots (CAS apply/undo); at/easing/
  add-delete stay in Sequencer. Curves detail hint mentions drag & overlap.
- New E2E `browser-animator-curve-drag-e2e.mjs` (animation-showcase, 4151 / CDP
  9379): **12/12** — 30 handles/note/hint; Y handle key #2 range 0.80..1.95
  drag up 18px → Y ≈2.16 rev1 (X/Z/at/others unchanged), detail/chart max/
  transcript; undo exact base + Y max 1.95; selector X → 10 X handles;
  constant X key #3 dragged down 12px → −0.19 rev1 (Y/Z/at unchanged), chart
  X range −0.19..0, transcript; undo; selector Y → 10 handles; plain click
  handle selects key #4 @1.50 with rev0; no JS/console errors.
- 42 Studio E2Es **622 checks** green (41 prior/610 + 12); mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Animator F-curve value drag E2E | **12/12** |
| Prior 41 Studio E2Es | 610 checks green (unchanged) |
| **42 Studio real-Chrome E2Es total** | **622 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `52321421212` (commit `8fd3cf5`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/animator-curve-drag-e2e/` (result JSON,
`animator-curve-y-dragged.png`).

## 3. Files changed

- `apps/studio/app.js`: state `animatorCurveComponent`; component selector row
  in `buildAnimatorCurves`; handle loop (respects selector);
  `attachAnimatorCurveHandleDrag`, `sequencerCurveValue`; expanded curves
  detail hint / summary note.
- `apps/studio/style.css`: `.animator-curve-handle` cursor/hover/drag,
  `.animator-curve-drag-tip`, `.animator-curve-component-row`.
- New E2E `crates/nx_studio_server/scripts/browser-animator-curve-drag-e2e.mjs`.
- Docs/screenshot: RFC 0057, this report, README/USER_GUIDE/plan/demos README,
  P2_44 follow-up; `studio-animator-curve-y-dragged.png`.

## 4. Still NOT implemented (honest)

- Only **vertical drag of one component value** on a handle: no horizontal
  drag/time retime in curves (Sequencer P2-43 only), no multi-key/multi-select
  drag, no Bezier tangents/auto-clamp/easing-curve editing, no add/delete key
  or click-to-add in chart, no snapping/grid/value constraints, no chart
  numeric input. Drag maps through the **old** auto-range (chart rescales after
  apply; pixel delta ≠ final visual delta); constant components use ±1 range
  (arbitrary sensitivity); 2-decimal round; no clamp/warning for huge values;
  overlapping handles need component selector (default 全部 still overlaps).
- Component selector affects handles only; all curves remain visible; no
  per-component visibility/legend toggles, zoom/pan, numeric y ticks, ghost
  curves, track filter; all tracks stacked; no drag in Animator timeline view.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  Bezier F-curve editing/autokey/onion/clip blending, live animation
  evaluation, live 60 fps viewport/frame streaming, project thumbnails;
  Profiler is client `api()` timings only; Jobs is a client localStorage
  journal; no per-step undo labels/jump/Diff; checkpoints session-scoped;
  Activity in-memory/client-derived; P2-2 legacy browser E2Es not re-run.
