# RFC 0057 — Editable F-curve component handles: vertical drag changes key values

- Status: implemented (P2-45, turns the P2-44 read-only F-curve view into a
  value editor for one component at a time: 3 handles per key + 编辑分量 selector,
  CAS apply + undo; no Bezier/tangent editing)
- Date: 2026-12-28
- Related: RFC 0056 F-curve view, RFC 0055 keyframe drag, P2-45 report.
- Studio-only (`apps/studio/**`); no server/schema change. Reuses
  `sequencerCommitKeys` (`animations` whole-clip CAS apply) + undo.

## 1. Handles & component selector

- In `buildAnimatorCurves`, after key bands, each key gets 3 transparent
  `circle.animator-curve-handle[data-track-index][data-key-index]
  [data-component="x|y|z"]` (r=9, fill transparent, pointer-events all,
  `cursor: ns-resize`), positioned at the component's curve value. Visible
  `.animator-curve-point` dots stay non-interactive and move with the drag.
- **Component selector** inside curves (`#animator-curves`):
  `编辑分量：全部 | X | Y | Z` (`[data-animator-curve-component="all|x|y|z"]`,
  `#animator-curve-component-all|x|y|z`, `aria-selected`, `.is-on`), state
  `animatorCurveComponent` default `'all'`. When a specific component is chosen,
  only that component's handles are rendered (all: 30 handles on bounce =
  2 tracks × 5 keys × 3; one component: 10) — necessary because constant
  components (e.g. bounce translation X=0 and Z=−0.1) map to the same y pixel;
  the selector makes overlapping points independently draggable. Hint text
  `曲线重叠时先选具体分量再拖圆点`.
- Drag mapping (`attachAnimatorCurveHandleDrag`):
  - `pointerdown` left/not busy; stores wrap rect height, startY, old value,
    the component auto-range `[lo, hi]` = `[min−pad, max+pad]` (pad 12% span or
    ±1 when constant) from the latest chart; startY.
  - movement ≥3px enters drag; `.is-dragging`, floating
    `.animator-curve-drag-tip` (`X 1.95 → 2.16`) near the key; dot + handle cy
    move live; no scene apply during move.
  - `dyUnits = dyPx * (140 / wrapHeight)`; `newValue = round((startValue −
    dyUnits * (hi−lo)/124) × 100)/100` (viewBox 1000×140, plot area 124 units).
  - release with change ≥0.005 calls `sequencerCurveValue(trackIndex, keyIndex,
    component, lastValue)`; no movement (after cleanup) selects the key:
    `state.sequencer.trackIndex/keyIndex`, re-render, `seekAnimatorTo(at)`.
- `sequencerCurveValue`: reads current key values, replaces only the dragged
  component (rounded 2 decimals), rejects non-finite/unchanged, deep-clones the
  track keys, sets selection, calls `sequencerCommitKeys(newKeys, keyIndex,
  "已拖动曲线 <target> · <property> 关键帧 #N <X|Y|Z>: old → new（apply 可 undo）")`.
  - one whole-clip CAS apply, one undo restores exact previous values;
  - chart auto-ranges recompute after apply (e.g. Y max follows a raised value;
    constant X 0 → −0.19 makes chart range −0.19..0);
  - key `at`/easing and other components untouched; `renderAll` re-renders the
    curves view; selection/detail stays on the edited key.
- Summary note changed truthfully: timeline rule “此页不直接修改关键帧” still
  stated, plus “曲线视图可上下拖分量圆点改值（一次 CAS apply，可 undo），
  at/easing/增删键仍在 Sequencer”. Curves detail hint mentions dragging
  component dots (and selecting component when curves overlap).

## 2. Verification

- New real-Chrome `browser-animator-curve-drag-e2e.mjs` (animation-showcase,
  bounce translation, **4151 / CDP 9379**): **12/12**:
  - initial 30 handles (3 components × 5 keys × 2 tracks); note/hint updated;
  - Y handle key #2: `ns-resize`, chart range 0.80..1.95, wrap height 140;
    drag up 18px → new Y ≈ 2.16 (+ expected computed from range mapping), rev1,
    X/Z/at/other keys unchanged; key selected (band + 3 dots), detail new Y,
    chart Y max == new value; transcript `已拖动曲线 hero_cube · translation
    关键帧 #2 Y: 1.95 → … apply 可 undo`;
  - undo restores exact 5 base keys (rev0) and Y max 1.95;
  - component selector X → only 10 X handles (all data-component x) → constant
    X key #3 dragged down 12px → X 0 → ≈−0.19, Y 0.8/Z −0.1/at 1.0 unchanged,
    rev1; chart X range min −0.19 / max 0; detail & transcript `X: 0.00 → −0.19`;
    undo restores;
  - component selector Y → 10 Y handles; plain click on Y handle key #4
    selects `关键帧 #4 @ 1.50 s` (band + 3 dots) with revision 0 / base values;
  - no JS/console errors.
- Regressions: **42 Studio real-Chrome E2Es (622 checks)** all green — 41 prior
  suites (610 checks) + curve-drag 12; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshot: `docs/nx/screenshots/studio-animator-curve-y-dragged.png`
  (Y 0.80..2.16 legend, selected key #2 @ 0.50 s, component selector row).

## 3. Honest gaps

- Only **vertical drag of one component value** on a handle; no horizontal
  drag in curves (time retime stays Sequencer P2-43), no multi-select/multi-key
  drag, no Bezier tangent handles/auto-clamp tangents/easing curve editing, no
  add/delete key or key-click-to-add in chart, no snapping/grid or value
  constraints, no numeric input in chart.
- Mapping uses the **old** auto-range for the drag; after release chart rescales
  so the pixel delta ≠ visual delta after apply; constant components ±1 range
  means sensitivity is arbitrary; value rounded 2 decimals; no clamp/warning
  for huge values; overlapping handles require the component selector
  (default 全部 still puts overlapping handles on top of each other).
- Component selector affects only handles; curves for all components remain
  visible; no per-component visibility/legend toggles, zoom/pan, y ticks,
  ghost curves, track filter; all tracks stacked; no drag from timeline/Animator
  timeline (still P2-43 only).
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  Bezier F-curve editing/autokey/onion/clip blending, live animation evaluation,
  live 60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
