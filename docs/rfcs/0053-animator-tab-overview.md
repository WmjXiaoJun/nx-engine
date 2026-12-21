# RFC 0053 — 动画 / Animator tab: clip overview, keyframe lanes, playhead, Sequencer bridge

- Status: implemented (P2-41, reference-aligned Animator tab; overview/seek only —
  keyframe edits remain in Sequencer; still baked runtime preview, not live
  60 fps)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator).
  Related: RFC 0035? (Sequencer-lite P2-18), P2-41 report.
- Studio-only (`apps/studio/**`); no server/schema change. Reuses
  `scene.animations`, `sequencerContext()`, `sequencerFps()`, `sequencerTime()`,
  `seekSequencerTo()`, `onRuntimePlayClick()`, `pauseRuntimePlayback()` and the
  shared `state.sequencer` selection.

## 1. Tab / data

- New drawer tab `data-drawer-tab="animator"` label **动画 / Animator**, statusbar
  `动画`, panel `zone-animator` (`#animator-title`, `#animator-meta`,
  `#animator-body`), index 12; Profiler renumbered 13. After Library / before
  Profiler. `setDrawerTab` accepts `animator`; `renderAll` re-renders while
  active.
- No new persistent state: uses `sceneData().animations`, existing
  `state.sequencer` (`clipId`, `trackIndex`, `keyIndex`), `state.runtimeFrame`,
  `sequencerTime()`/`sequencerFps()`.
- `syncAnimatorPlayhead()` updates every `[data-animator-playhead]` `left` %
  from `sequencerTime()/duration`, and `#animator-time-readout` (`播放头 X.XX s ·
  帧 N/M`). It is called from `syncSequencerPlayhead()` (so playback/seek from
  either tab updates Animator) and at the end of `renderAnimator()`.
- `seekAnimatorTo(time)` awaits `seekSequencerTo(time)` (runtime scrub/bake when
  needed) and re-syncs the Animator playhead.

## 2. Contents

- Empty scene (no animations): `#animator-empty` honest hint + button to open
  Content Library scenes. (`animation-showcase` has 5 clips: bounce, orbit,
  pulse, wobble, float.)
- Stats `[data-animator-stat]`: `clips`, `tracks` (selected clip), `keys`
  (selected clip), `duration` (s), `fps`, `runtime_frames`;
  `#animator-meta` = `N 片段 · 当前 <clip> · X.XX s · T 轨道 · K 关键帧`.
  Honest note: overview only; click keys to inspect/seek; edits in Sequencer;
  play/scrub bakes runtime preview frames, not realtime 60 fps.
- Clip cards `#animator-clips` `.animator-clip[data-clip-id]` (`role=tab`,
  `aria-selected`, `.is-selected`): id + `duration s · T 轨道 · K 关键帧`;
  clicking sets `state.sequencer = {clipId, trackIndex:0, keyIndex:null}` and
  re-renders.
- Toolbar: `#animator-play` `▶ 播放` → `onRuntimePlayClick()`; `#animator-pause`
  `⏸ 暂停` → `pauseRuntimePlayback()` + sync; `#animator-first` `⏮ 首帧` →
  `seekAnimatorTo(0)`; `#animator-time-readout`; `#animator-open-sequencer`
  `在 Sequencer 编辑 →` → `setDrawerTab('sequencer')`. If no runtime preview:
  `#animator-runtime-note`.
- Timeline: `#animator-ruler` `.animator-ruler` with 5 ticks
  (0/25/50/75/100% → seconds) + playhead; real click computes ratio →
  `seekAnimatorTo(ratio*duration)`. Each track row `.animator-lane
  [data-animator-track-row]` with `.animator-lane-label` (target + property
  without `transform.`) and `.animator-track[data-track-index]` with
  `.animator-key[data-track-index][data-key-index]` diamonds at
  `left: at/duration%`; selected `.is-selected`; click stops propagation, sets
  `state.sequencer.trackIndex/keyIndex`, re-renders, then `seekAnimatorTo(at)`.
  Clicking empty lane sets track index, clears key selection, seeks ratio.
- Key detail `#animator-key-detail` / `#animator-key-detail-text`: when a key is
  selected `已选：<clip> · <target> · <property> · 关键帧 #N @ X.XX s · [x, y, z] ·
  easing`, plus `#animator-edit-key` `在 Sequencer 编辑 →`; otherwise hint to
  click a key. `renderAnimator` never applies scene ops (revision unchanged).
- CSS `.animator-*` in `style.css`.

## 3. Verification

- New real-Chrome `browser-animator-tab-e2e.mjs` on `animation-showcase`
  (**4155 / CDP 9375**): **14/14**:
  - opens: 5 clip cards in scene order, bounce selected; stats 5/2/10/2.00/fps
    > 0; meta; bounce lanes hero_cube translation + rotation_euler_deg with 5
    keys each; 5 ruler ticks + ≥3 playheads; honest note; initial detail hint;
  - pulse card: selected, 2 lanes (capsule translation + scale) / 10 keys, meta
    当前 pulse;
  - click pulse track0 key index 2: selected diamond, detail `pulse · capsule ·
    translation · 关键帧 #3 @ 1.00 s · [...]`, edit/Sequencer buttons exist;
  - key click seeks: time > 0.9 s after runtime bake, ruler playhead ≈50%;
  - 在 Sequencer 编辑 → drawer tab sequencer, `#sequencer-key-form` present,
    clip pulse, at ≈1.00, title capsule, exactly 1 selected key;
  - back to Animator: selected key/detail retained, revision 0 (no edits);
  - real mouse ruler click at 25% → ~0.50 s and playhead ≈25%; ⏮ 首帧 → 0.00 s
    / 0%;
  - orbit clip → 1 lane / 9 keys + cleared detail; bounce again → 2/10; play/
    pause buttons exist; no JS/console errors.
- Regressions: **38 Studio real-Chrome E2Es (560 checks)** all green — 37 prior
  suites (546 checks) + animator 14; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshots: `docs/nx/screenshots/studio-animator-pulse-key.png`,
  `studio-animator-bounce-overview.png`.

## 4. Honest gaps

- Animator is an **overview/seek** tab, not an editor: no add/delete/move
  keyframes, no value/easing inputs here (buttons open Sequencer where those
  live); no drag keyframes, no easing curve graph/F-curves, no onion skinning,
  no per-track mute/solo/lock, no blending between clips, no autokey.
- Playback is the existing baked runtime preview (on-demand `/api/runtime/preview`
  frames; e.g. 24 frames), **not live 60 fps**; no frame-accurate loop controls
  beyond play/pause/first + scrub; playhead uses `state.runtimeFrame` and
  `sequencerFps()` (runtime fps or 12 fallback).
- No clip creation/deletion/rename; clip list order = scene order; empty-scene
  state only links to Content Library; no per-clip speed/loop/blend/weight; no
  audio tracks or events; no multi-clip timeline arrangement.
- 14 drawer tabs now wrap to two rows at 1440×900 when the drawer is expanded
  (Animator/Library/Content/Activity add to the density); no tab overflow
  menu/scroll handling was added.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  clip/track management beyond Sequencer-lite, F-curves, autokey, live
  animation evaluation, live 60 fps viewport/frame streaming, project
  thumbnails, keymap expansion; Profiler is client api() timings only; Jobs is a
  client localStorage journal; no per-step undo labels/jump/Diff; checkpoints
  session-scoped; Activity is in-memory/client-derived; P2-2 legacy browser
  E2Es not re-run.
