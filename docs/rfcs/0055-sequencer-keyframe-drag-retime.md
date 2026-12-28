# RFC 0055 — Sequencer drag-to-retime keyframes (`at`) with clamping + CAS undo

- Status: implemented (P2-43, closes the long-listed “拖拽关键帧” gap for time;
  value/easing editing stays in the form; Animator overview remains read-only)
- Date: 2026-12-28
- Related: P2-18 Sequencer-lite, RFC 0053 Animator, P2-43 report.
- Studio-only (`apps/studio/**`); no server/schema change. Reuses
  `sequencerCommitKeys` (`animations` whole-clip CAS apply) and existing undo.

## 1. Interaction

- `.sequencer-key` diamonds now support **horizontal pointer drag** on the
  Sequencer timeline:
  - `pointerdown` (left button, not busy) records startX + lane rect.
  - Movement under 4px is a normal click. Once ≥4px, the key gets
    `.is-dragging`, a floating `.sequencer-drag-tip` (`拖动 at X.XX s`) follows
    it, and `left` updates live (no scene apply during move).
  - Target `at` = round(clientX ratio × clip duration × 100) / 100, clamped to
    `[prevAt + 0.01, nextAt − 0.01]` (or `[0, duration]` at ends). Rounding
    is 2 decimals (0.01 s).
  - `pointerup`/`pointercancel` cleans up; if moved and the new at differs by
    ≥0.005 s from the original, `sequencerDragKey(tIdx, kIdx, at)` commits:
    deep-clones the track keys, sets `keys[kIdx].at = at` (value/easing kept),
    selects `trackIndex/keyIndex`, and calls
    `sequencerCommitKeys(newKeys, kIdx, "已拖动 <target> · <property> 关键帧 #N：
    at old → new s（保持递增；apply 可 undo）")` → existing whole-clip CAS
    `apply`/revision/undo pipeline.
  - A moved key sets `keyDragMoved` so the following `click` is swallowed;
    plain clicks still select the key and open the existing at/value/easing form.
  - If `at` clamps to the current value (e.g. first key dragged left below 0),
    it is a no-op: DOM is re-rendered, no apply/revision. Invalid/equal/
    non-finite targets are rejected defensively.
  - Double safety: `sequencerDragKey` independently re-validates
    `0 ≤ at ≤ duration && prevAt < at < nextAt` before commit.
- `#sequencer-drag-note` hint added: “左右拖动菱形可改关键帧时间 at（自动夹在相邻
  关键帧与时长内，严格递增；apply 可 undo）；点击菱形选择并编辑值/easing；点击
  轨道空白定位播放头。”
- CSS: `.sequencer-key { cursor: ew-resize; touch-action: none }`,
  `.is-dragging` highlight, `.sequencer-drag-tip` (absolute above the diamond).
- Undo restores the exact original keys (single apply = single undo); the form
  follows the selected key's new at after the drag/undo.
- Animator continues to show key positions from the same `scene.animations`
  data (so retimed keys move there on next render); Animator itself does not
  edit (by design).

## 2. Verification

- New real-Chrome `browser-sequencer-key-drag-e2e.mjs` (`animation-showcase`,
  bounce track 0 = hero_cube translation, 5 keys 0/0.5/1/1.5/2 s; **4153 / CDP
  9377**): **12/12**:
  - drag hint note + fixture 5 keys/10 diamonds;
  - plain click selects key #2, form at 0.50, revision 0;
  - real mouse drag to ~35% of the lane → key at ≈0.70 s: revision 1, strictly
    between neighbours, other 4 keys + value unchanged; form at = new value,
    Y stays 1.95, key selected; transcript has `已拖动 hero_cube` +
    `apply 可 undo`;
  - one undo restores all 5 original keys exactly (rev 0), form back at 0.50;
  - drag far past next key → clamps to 0.99 s (next 1.00 untouched, strictly
    increasing), transcript `0.50 → 0.99`; undo restores;
  - dragging first key left below 0 → clamp 0, no-op, no revision;
  - plain click on key #4 still selects (at 1.50) with revision 0;
  - no JS/console errors.
- Regressions: **40 Studio real-Chrome E2Es (596 checks)** all green — 39 prior
  suites (584 checks) + key-drag 12; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshot: `docs/nx/screenshots/studio-sequencer-key-dragged.png`.

## 3. Honest gaps

- Only **at (time)** is changed by dragging; value/easing editing remains the
  form; no vertical drag to change value, no F-curve graph/Bezier handles, no
  multi-key drag/box-select, no drag in Animator overview, no snapping to other
  keys/grid (only 0.01 s rounding + neighbour clamp), no ripple/scale-all,
  no drag between tracks.
- Dragging only works where the Sequencer tab is open and the key is visible;
  lane is 26px high; drag tip is tiny; keyboard-only retime requires the form.
- Clamp uses 0.01 s margin — keys at 0.01 spacing cannot move; no warning toast
  when clamped (value updates in tip only during drag); cancelled pointer
  leaves the DOM key at last visual position until re-render (cleanup removes
  only tip/class; pointercancel is rare).
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  F-curve graph/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
