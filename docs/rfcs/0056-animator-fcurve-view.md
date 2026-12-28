# RFC 0056 — Animator F-curve view: SVG X/Y/Z value curves with easing-faithful sampling

- Status: implemented (P2-44, read-only F-curve visualisation + selection bridge;
  no curve/Bezier editing yet)
- Date: 2026-12-28
- Related: RFC 0053 Animator, RFC 0055 keyframe drag, P2-44 report.
- Studio-only (`apps/studio/**`); no server/schema change. Reuses
  `scene.animations` keys and matches server easing semantics in
  `nx_scene` (`AnimEasing`: linear; step holds start; smooth = smoothstep
  `3u² − 2u³`).

## 1. View toggle

- `state.animatorView` (`'timeline'` default | `'curves'`).
- Animator gets a small row `视图：时间线 | 曲线 F-Curve`
  (`#animator-view-timeline` / `#animator-view-curves`, `data-animator-view`,
  `aria-selected`, `.content-tab.is-on`). Clicking re-renders Animator. Default
  stays timeline, so all prior Animator/timeline E2E behavior is unchanged.
- Summary note now says “轨道/关键帧时间线或曲线（F-Curve）视图” and keeps
  Sequencer-editing / not-60fps / no-keyframe-edit-here wording.
- In curves view the timeline ruler/lanes are replaced by `#animator-curves`
  (read-only; revision unchanged). Clip cards, toolbar (play/pause/first/time/
  Sequencer link), stats and key detail remain.

## 2. Chart rendering (per track, all tracks of selected clip)

- `buildAnimatorCurves(ctx, duration)` → `.animator-curve-chart
  [data-track-index][data-curve-target]` for each track:
  - header: `.animator-curve-title` `target · property` (without `transform.`)
    + legend per component `X min..max`, `Y min..max`, `Z min..max` with
    `GIZMO_COLORS` swatches (`#ff6f6f/#86e894/#72aeff`).
  - `<svg class="animator-curve-svg" viewBox="0 0 1000 140"
    preserveAspectRatio="none">`; padding 8; grid lines at 0/25/50/75/100% x
    and 0/50/100% y; `vector-effect: non-scaling-stroke`.
  - `animatorCurveValue(keys, component, time)`: before first/after last clamp;
    in segment uses starting key's easing: `step` → 0, `smooth` →
    `3u²−2u³`, otherwise linear (`linear` also when missing). Matches
    `nx_scene::sample_animations` semantics.
  - 3 `path.animator-curve-line[data-track-index][data-component][data-min]
    [data-max][data-samples="65"]` — 64 sample intervals across
    `0..duration`; y scaled independently per component over
    `[min−pad, max+pad]` where `pad = 12% span` (or ±1 when constant).
    `d` starts `M x y` then 64 `L x y` (65 points).
  - per key 3 `circle.animator-curve-point[data-track-index][data-key-index]
    [data-component]` at each component's value; selected key dots get
    `.is-selected` and larger radius.
  - selected key: vertical dashed `line.animator-curve-keyline` (orange).
  - per key `rect.animator-curve-keyband[data-track-index][data-key-index]`
    (32 user units wide, full height, transparent, pointer events) appended on
    top; click sets `state.sequencer.trackIndex/keyIndex`, re-renders and
    `seekAnimatorTo(at)` (baked runtime preview if needed) — same shared
    selection as timeline/Sequencer.
  - `.animator-curve-wrap` wraps SVG + HTML `.animator-curve-playhead
    [data-animator-playhead]`; existing `syncAnimatorPlayhead()` updates its
    `left` % along with timeline playheads.
  - axis row `0.00s / half / duration`.
- Empty tracks: `#animator-curve-empty` hint.
- Detail hint in curves mode: `点击曲线上的关键帧标记查看值并定位选择；在
  Sequencer 中可添加/删除/修改关键帧。`; selected key detail/edit button are
  unchanged and work in curves view.
- CSS `.animator-view-row`, `.animator-curve-*` in `style.css`.

## 3. Verification

- New real-Chrome `browser-animator-curves-e2e.mjs` (animation-showcase, **4152 /
  CDP 9378**): **14/14**:
  - default timeline (`#animator-ruler`, toggle buttons, no charts); click
    曲线 F-Curve → 2 bounce charts, 6 paths, 65 samples each, 3 legend ranges
    (X 0.00..0.00 / Y 0.80..1.95 / Z −0.10..−0.10), 15 points + 5 bands +
    playhead per chart, ruler gone, note updated, revision 0;
  - **easing faithfulness**: bounce translation Y sample at t=0.125 s in SVG
    y-coordinates matches smoothstep (`≈0.980`) and is >4px away from linear
    (`1.0875`), using the actual path `d` (65 points);
  - click curve key band track0/index2 → 1 selected band, 3 selected dots, key
    line, detail `关键帧 #3 @ 1.00 s`, hero_cube translation;
  - toggle 时间线 keeps key #3 selected; toggle back 曲线 keeps band/dots/detail;
  - pulse clip: 2 charts capsule translation + scale, 5 bands each, Y ranges
    1.05..1.28 / 1.35..1.70, detail hint, selection cleared; click scale key
    #1 (track1 index0) → detail capsule scale 关键帧 #1 @ 0.00 s, 3 dots,
    band `1:0`;
  - 在 Sequencer 编辑 from curve selection opens Sequencer with pulse,
    capsule scale key #1 form at 0.00, exactly one selected key;
  - no JS/console errors.
- Regressions: **41 Studio real-Chrome E2Es (610 checks)** all green — 40 prior
  suites (596 checks) + curves 14; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshots: `docs/nx/screenshots/studio-animator-curves-bounce.png`
  (smooth Y wave, flat X/Z, selected key at 1.00 s),
  `studio-animator-curves-pulse.png`.

## 4. Honest gaps

- **Read-only curves**: no dragging points vertically/horizontally (time drag
  lives in Sequencer), no Bezier tangent handles, no tangent/auto-clamp modes,
  no add/delete key from the chart, no F-curve editor panel; value/easing
  changes still go through Sequencer's form (or open Sequencer from a key).
- All three components share independent auto-ranges; no per-component
  visibility toggle, y-axis numeric tick labels (only legend min..max), zoom/
  pan, or normalized/fit modes; SVG uses `preserveAspectRatio=none` so curves
  stretch to container width (stroke kept 1.8px via vector-effect); no
  playhead drag in chart (use timeline/ruler/keys); no compare/ghost curves.
- Shows all tracks of the selected clip stacked; no per-track accordion or
  filtering; track selection only via key click; empty/no-track clips show hint.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  editable F-curves/autokey/onion/clip blending, live animation evaluation,
  live 60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
