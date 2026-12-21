# P2-41 Report — 动画 / Animator tab: clip overview, keyframe lanes, playhead, Sequencer bridge

> **Follow-up:** P2-42 expands remappable shortcuts 6→11 and fixes the drawer
> tab strip: the actual count is **12** tabs (this report's “14” was wrong), now
> one horizontally scrollable row with the active tab scrolled into view. All
> 39 E2Es pass. See `P2_42_SHORTCUT_EXPANSION_REPORT.md` and RFC 0054.

- Date: 2026-12-21
- Baseline: P2-40 code `0ee2df2` / docs `8588824` (Rust 573 / 5 ignored; server
  147; MCP 10; 37 Studio E2Es 546 checks; mock 332; CI run `50783921830` 5/5)
- Completes the reference screenshot's bottom tab set: adds the final missing
  **动画 / Animator** drawer tab. On `animation-showcase` it shows 5 clip cards
  (bounce/orbit/pulse/wobble/float), per-track keyframe lanes, a real playhead,
  click-key value detail, clip switching, and a bridge to Sequencer's existing
  keyframe editor (shared selection). Scrubbing/playing uses the existing
  on-demand baked runtime preview — not live 60 fps; Animator itself never
  mutates the scene.
- Studio-only (`apps/studio/**`); no server/schema change.
- Goal round 19/20.

## 1. Result

![动画 / Animator: pulse 片段选中, capsule translation/scale 轨道, 关键帧 #3 选中 @ 1.00 s, 播放头 1.00 s, 5 片段卡片](screenshots/studio-animator-pulse-key.png)

- New drawer tab **动画 / Animator** + statusbar `动画`; panel `zone-animator`
  (`#animator-body`, `#animator-meta`), index 12; Profiler renumbered 13; after
  Library / before Profiler.
- `renderAnimator()`: empty state `#animator-empty` + link to content scenes;
  stats `[data-animator-stat]` clips/tracks/keys/duration/fps/runtime_frames;
  meta; honest note; `#animator-clips` `.animator-clip[data-clip-id]`; toolbar
  `#animator-play` / `#animator-pause` / `#animator-first` /
  `#animator-time-readout` / `#animator-open-sequencer`; ruler
  `#animator-ruler` with 5 ticks + click seek; per-track
  `.animator-lane[data-animator-track-row]`/`.animator-track`/`.animator-key
  [data-track-index][data-key-index]`; selected key detail
  `#animator-key-detail-text` + `#animator-edit-key`.
- Shared `state.sequencer` selection; `syncAnimatorPlayhead()` called from
  `syncSequencerPlayhead()` so existing playback/seek updates Animator too;
  `seekAnimatorTo()` wraps `seekSequencerTo()`.
- E2E `browser-animator-tab-e2e.mjs` (animation-showcase, 4155 / CDP 9375):
  **14/14** — 5 clip cards/stats/lanes; pulse switch; key #3 detail; key seek to
  ~1.00 s after runtime bake; 在 Sequencer 编辑 selected key form; back with
  retained selection; ruler 25% → 0.50 s/25%; 首帧 → 0.00 s/0%; orbit 1 lane/9
  keys; bounce restored; no JS/console errors.
- 38 Studio E2Es **560 checks** green (37 prior/546 + 14); mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Animator tab E2E | **14/14** |
| Prior 37 Studio E2Es | 546 checks green (unchanged) |
| **38 Studio real-Chrome E2Es total** | **560 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50787433189` (commit `3141fdd`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/animator-tab-e2e/` (result JSON,
`animator-pulse-key.png`, `animator-bounce-overview.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="animator"` 动画 / Animator tab +
  statusbar `动画`; `zone-animator` panel; Profiler index 13.
- `apps/studio/app.js`: els `animatorBody`/`animatorMeta`; `syncAnimatorPlayhead`,
  `seekAnimatorTo`, `renderAnimator`; `syncSequencerPlayhead` calls
  `syncAnimatorPlayhead`; `setDrawerTab`/`renderAll` hooks.
- `apps/studio/style.css`: `.animator-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-animator-tab-e2e.mjs`.
- Docs/screenshots: RFC 0053, this report, README/USER_GUIDE/plan/demos README,
  P2_40 follow-up; `studio-animator-pulse-key.png`,
  `studio-animator-bounce-overview.png`.

## 4. Still NOT implemented (honest)

- Overview/seek only, not an editor: no key add/delete/move/value/easing input
  here (Sequencer has them); no drag-keyframes, F-curves/easing graph, onion
  skin, per-track mute/solo/lock, clip blending, autokey, clip create/delete/
  rename, per-clip speed/loop/weight, audio/events or multi-clip arrangement.
- Playback is existing baked runtime preview (`/api/runtime/preview`, e.g. 24
  frames) — **not live 60 fps**; playhead = `runtimeFrame`/`sequencerFps()`.
- 12 drawer tabs wrapped to two rows at 1440×900 when expanded (this report's
  “14” was wrong); **fixed by P2-42** to a single scrollable row with the
  active tab scrolled into view.
- Full Talos parity still missing: hierarchy/parent-child, vertex/edge snapping,
  true ring occlusion, crossfade/frame-accurate shot playback, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project thumbnails, keymap expansion; Profiler is client `api()` timings
  only; Jobs is a client localStorage journal; no per-step undo labels/jump/
  Diff; checkpoints session-scoped; Activity in-memory/client-derived; P2-2
  legacy browser E2Es not re-run.
