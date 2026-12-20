# RFC 0030 — Sequencer-lite: animation clip/track timeline, playhead, keyframe editing

- Status: implemented (P2-18, Sequencer slice; **not** a camera-shot sequencer)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Sequencer / timeline / playback
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: scene `animations` schema
  (`nx_scene::AnimationClip/Track/Key`), runtime preview (P2-1), `apply` schema
  animation paths (nx_commands docs lines 125–133), P2_18 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. UI entry and layout

- Bottom drawer gains a **`Sequencer`** tab (`data-drawer-tab="sequencer"`,
  drawer-bar tab + statusbar "时间线" button + Window → Sequencer · 时间线).
  `setDrawerTab` allows `sequencer`; selecting it marks the tab/panel and calls
  `renderSequencer()`; `.drawer[data-tab="sequencer"]:not(.is-collapsed)` gets
  flex-basis `max(--shell-drawer-h, 340px)` so the editor is visible by default
  (the existing resizer still sets inline height/flex afterwards).
- Panel: `#sequencer-body` + `#sequencer-meta`. For a scene without
  `animations` a hint points at the Animation Showcase scene. With clips:
  - toolbar: clip select `#sequencer-clip` (`id · duration`), `▶ 播放`
    (`#sequencer-play`), `⏸ 暂停` (`#sequencer-pause`), `+1 帧`
    (`#sequencer-step`), `⏮ 首帧` (`#sequencer-first`), readout
    `#sequencer-time-readout` (`播放头 x.xx s · 帧 n/m`);
  - ruler row with ticks at 0/25/50/75/100% of clip duration;
  - one lane per track: label `target` + property short name + key count, and
    `.sequencer-lane-track[data-track-index]` with `.sequencer-key` diamonds at
    `at/duration * 100%` (`data-track-index`, `data-key-index`, title with at +
    value) and a `.sequencer-playhead[data-sequencer-playhead]`; the selected
    track is highlighted;
  - a keyframe editor card (below) or an "add at playhead" card for a selected
    track with no key selected.

## 2. Playback / scrub / playhead

- `sequencerFps()` = finite `state.runtime.fps` or `scene.runtime.fps` clamped
  1..30 (default 12). `sequencerTime()` = `state.runtimeFrame / fps`. The
  readout shows frame `n / frames-1`.
- Existing runtime preview is reused, not reimplemented: 播放 calls
  `onRuntimePlayClick()` (bakes `/api/runtime/preview` if dirty then plays),
  暂停 calls `pauseRuntimePlayback()`, +1 calls `onRuntimeStepClick()`, 首帧
  calls `seekSequencerTo(0)`.
- Clicking the ruler or a lane background computes the horizontal ratio and
  calls `seekSequencerTo(ratio * duration)`: if `runtimeUsable()` it sets
  `state.runtimeFrame` directly (usable cached frames) and renders; otherwise it
  calls `requestRuntimePreview('scrub', round(time·fps))` to bake, then shows
  the clamped frame paused. Track clicks also set `trackIndex` and clear
  `keyIndex`.
- `syncSequencerPlayhead()` updates every `[data-sequencer-playhead]` left % and
  the readout; called by `renderSequencer`, seek, `runtimeTick`, runtime step
  and scrub handlers. `renderAll` calls `renderSequencer()`; runtime ticks only
  sync the playhead (do not rebuild inputs).
- After a keyframe apply the scene revision changes and the runtime preview is
  dirty: the panel shows "运行时预览尚未烘焙…" and 播放 / timeline clicks bake
  again. Bake time is the existing server cost (seconds).

## 3. Keyframe editing (CAS apply + undo)

- Clicking a diamond sets `state.sequencer = {clipId, trackIndex, keyIndex}` and
  renders the form (`#sequencer-key-form`): `#sequencer-key-at`, X/Y/Z
  (`#sequencer-key-x|y|z`), easing select `linear|step|smooth`
  (`#sequencer-key-easing`), Apply `#sequencer-key-apply`, Delete
  `#sequencer-key-delete`, Add `#sequencer-add-key`.
- **Apply**: client validates finite at in `0..duration`, strict ordering
  (`prev + 1e-6 < at < next - 1e-6`), finite X/Y/Z; errors go to
  `#sequencer-error` (modal-less). It clones the whole `scene.animations` map,
  replaces `tracks[t].keys` (deleting `easing` for `linear`), and sends one
  op `{op:'set', path:'animations', value: animations}` through
  `applySceneOps` — server schema validates clips/tracks/keys; one revision,
  one undo. Message:
  `已更新 <target> · <property> 关键帧 #N：at … · […] · easing · apply 可 undo`.
  Selection stays on the same track/key; form shows the applied values.
- **Delete**: refuses when only 1 key remains (`至少保留 1 个关键帧`); otherwise
  splices the key, selects `min(index, len-1)`, applies one `set animations`.
- **Add at playhead** (`#sequencer-add-key`): time = current `sequencerTime()`
  rounded to 0.01 s clamped to duration; refuses if an existing key is within
  0.005 s (strict ordering); value = current **authored** transform property of
  the target entity (`sequencerAuthoredValue`; translation /
  rotation_euler_deg / scale); inserts + sorts by `at`, applies, selects the
  new key. This is not an auto-key/record mode and does not sample the baked
  frame.
- The clip select switches clips; `sequencerContext()` keeps state valid when
  scenes/clips/tracks change. Apply/undo errors fall back to the previous key
  index.

## 4. Verification

- New real-Chrome `browser-sequencer-e2e.mjs` (fresh server, scene
  `animation-showcase.json`): **15/15**:
  - base clip `bounce` 5 keys at 0.5 / y 1.95; click diamond → form prefilled
    0.5 / 0 / 1.95 / −0.1 / smooth;
  - edit at→0.6, y→2.2, easing→step → Apply: rev ≥1, server keys updated,
    form/selection retained, transcript message with apply undo hint; undo →
    exact 5 original keys;
  - Delete key #2: 5→4 keys in order (0.5 gone); undo exact;
  - click track at ~30%: playhead >0.2 s after runtime preview bake/scrape;
    Add key → 6 keys strictly sorted within 0..2.0, added at ~0.58 s with finite
    authored value; undo exact 5 originals;
  - no JS exceptions / console errors.
- Regressions: 15 Studio real-Chrome E2Es (269 checks) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15, shell 25,
  assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **572 passed / 0 failed / 5 ignored**; server 146; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-sequencer-initial.png`,
  `studio-sequencer-key-edited.png`, `studio-sequencer-scrubbed.png`.

## 5. Honest gaps (not a full Talos Sequencer)

- **No camera shots / shot list / cuts / sequence bin**, no multi-clip
  sequence playback, no camera markers; only a single clip's tracks.
- No clip creation/duplication/rename, duration edit, loop edit, track
  add/remove/reorder, key copy/paste/duplicate, multi-select, marquee, drag
  diamonds or snap-to-frame; at is typed numerically only.
- No curve/Bezier/F-curve editor, no tangent handles, no onion skin, no
  timeline zoom/pan, no time-unit switching, no per-clip fps.
- Add key uses the authored entity property, not the interpolated value at the
  playhead; no record/autokey; easing options are the schema's
  linear/step/smooth only.
- Playback is the existing baked-frame runtime preview (max 30 fps, must
  re-bake after every edit); no live animation evaluation in the viewport.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, Jobs/Output Log, live 60 fps viewport/frame streaming,
  project delete/rename/autosave; P2-2 legacy browser E2Es not re-run.
