# P2-43 Report — Sequencer drag-to-retime keyframes (`at`) with clamping + CAS undo

> **Follow-up:** P2-44 adds the Animator F-curve view (read-only X/Y/Z
> curves); all 41 E2Es pass. See `P2_44_ANIMATOR_FCURVE_VIEW_REPORT.md` and RFC
> 0056.

- Date: 2026-12-28
- Baseline: P2-42 code `51261a7` / docs `f6bd1b4` (Rust 573 / 5 ignored; server
  147; MCP 10; 39 Studio E2Es 584 checks; mock 332; CI run `50791703022` 5/5)
- Goal round 21 (goal extended to 28 on the user's “继续开始”). Closes the
  “拖拽关键帧” gap for time: drag a Sequencer diamond horizontally to change its
  `at`, clamped strictly between neighbours and within duration, via one CAS
  apply and undo. Value/easing editing stays in the form; Animator overview is
  still read-only. Studio-only; no server/schema change.

## 1. Result

![Sequencer 拖动关键帧：hero_cube translation 关键帧 #2 被拖到 0.70 s（橙色选中菱形），表单 at 0.70 s，提示与拖动 clip](screenshots/studio-sequencer-key-dragged.png)

- `.sequencer-key` pointer drag:
  - threshold 4px; live `.sequencer-drag-tip` (`拖动 at X.XX s`) + `.is-dragging`;
  - `at` = 2-decimal round of clientX ratio × duration, clamped to
    `[prev+0.01, next−0.01]` / `[0, duration]`;
  - on release, `sequencerDragKey(tIdx,kIdx,at)` deep-clones keys, sets only
    `at`, selects the key, calls existing `sequencerCommitKeys` → one CAS
    `animations` apply, transcript `已拖动 <target> · <prop> 关键帧 #N：at old →
    new s（保持递增；apply 可 undo）`;
  - moved drag swallows the following click (`keyDragMoved`); plain click still
    selects/opens the form; clamped no-op (first key left of 0) re-renders
    without apply/revision; defensive re-validation before commit.
- `#sequencer-drag-note` hint text; CSS cursor `ew-resize`, touch-action none,
  drag highlight/tip.
- New E2E `browser-sequencer-key-drag-e2e.mjs` (animation-showcase, 4153 / CDP
  9377): **12/12** — hint/fixture; plain click; real drag 0.50→~0.70 s rev1
  (strict order, others/values unchanged, form follows, transcript); undo
  restores exact 5 keys; max-clamp 0.99 s; no-op below 0; plain click after
  drags; no JS/console errors.
- 40 Studio E2Es **596 checks** green (39 prior/584 + 12); mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Sequencer keyframe drag E2E | **12/12** |
| Prior 39 Studio E2Es | 584 checks green (unchanged) |
| **40 Studio real-Chrome E2Es total** | **596 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `52312280160` (commit `9df330d`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/sequencer-key-drag-e2e/` (result JSON,
`sequencer-key-dragged.png`).

## 3. Files changed

- `apps/studio/app.js`: pointerdown/move/up key-drag handlers in
  `renderSequencer`; click suppression flag; `sequencerDragKey` before
  `sequencerApplyEdit`; `#sequencer-drag-note` hint.
- `apps/studio/style.css`: `.sequencer-key` cursor/touch-action/`.is-dragging`,
  `.sequencer-drag-tip`.
- New E2E `crates/nx_studio_server/scripts/browser-sequencer-key-drag-e2e.mjs`.
- Docs/screenshot: RFC 0055, this report, README/USER_GUIDE/plan/demos README,
  P2_42 follow-up; `studio-sequencer-key-dragged.png`.

## 4. Still NOT implemented (honest)

- Drag changes only `at`; value/easing stay in the form; no vertical drag for
  value, no F-curve graph/Bezier handles, no multi-key/box selection, no drag
  between tracks, no snapping to other keys/grid (0.01 s round + neighbour
  clamp only), no ripple/scale-all; no drag in Animator overview; keyboard retime
  only via the form.
- Works only with the Sequencer tab open and the diamond visible (26px lane);
  no warning when clamped (tip only during drag); pointercancel cleanup does not
  reset the visual left until re-render; 0.01 s margin means keys spaced at
  0.01 s cannot move.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  F-curve graph/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
