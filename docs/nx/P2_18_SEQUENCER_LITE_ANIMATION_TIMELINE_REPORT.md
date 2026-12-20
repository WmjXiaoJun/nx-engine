# P2-18 Report — Sequencer-lite: animation clip/track timeline, playhead, keyframe editing (apply + undo)

> **Follow-up:** P2-19 completes project management (rename/two-step delete,
> Ctrl+S save, dirty marker, beforeunload guard); all regressions pass. See
> `P2_19_PROJECT_RENAME_DELETE_SAVE_DIRTY_GUARD_REPORT.md` and RFC 0031.

- Date: 2026-12-20
- Baseline: P2-17 code `0973354` / docs `cdcb445` (Rust 572 / 5 ignored; server
  146; MCP 10; preferences E2E 17/17; projects 15/15; surface 12/12; alt/group
  13/13; camera 14/14; ergonomics 15/15; box/handles 11/11; multi-select 17/17;
  shell 25/25; editor 13/13; transforms 15/15; assets 18/18; legacy 58/58;
  scene picker 11/11; mock 332; CI run `50602212789` 5/5)
- User direction: “没实现的全部都做了 开始吧”. This iteration takes the biggest
  remaining editor gap — **Sequencer** — and delivers a real, verified
  **Sequencer-lite**: animation clip selector, track lanes, keyframe diamonds,
  playhead synced to the baked runtime preview, keyframe at/value/easing edit,
  delete, add-at-playhead, all through CAS apply + undo. **Camera shots/cuts are
  still not implemented** (listed below); no claim of full Talos Sequencer.
- Studio-only (`apps/studio/**`); no server/schema change (uses existing
  `animations` schema + apply support).

## 1. Result

![Sequencer-lite: bounce clip, hero_cube translation/rotation tracks, key #2 edited to 0.6 s / y 2.2 / step](screenshots/studio-sequencer-key-edited.png)

- Bottom drawer gets a **Sequencer** tab (drawer bar + statusbar 时间线 + Window
  menu); `.drawer[data-tab="sequencer"]` auto-grows to ≥340 px (resizer still
  works). Empty scenes show a hint to open Animation Showcase.
- `#sequencer-body` renders:
  - clip select `#sequencer-clip` (`bounce · 2.00 s`, `float`, `orbit`, `pulse`);
    `#sequencer-meta` = clip · duration · fps · track count;
  - playback buttons `▶ 播放` / `⏸ 暂停` / `+1 帧` / `⏮ 首帧` plus readout
    `播放头 0.00 s · 帧 0/24`; these reuse the existing runtime preview/playback
    (`onRuntimePlayClick`, `pauseRuntimePlayback`, `onRuntimeStepClick`).
  - ruler ticks 0/25/50/75/100%, one lane per track: `target`, property short
    (`translation`, `rotation_euler_deg`, `scale`), key count, diamond buttons
    positioned by `at/duration`, blue playhead in ruler + every lane;
  - keyframe editor: `at`, X/Y/Z, easing (`linear/step/smooth`), 应用关键帧,
    删除关键帧, ＋ 当前时间添加关键帧.
- **Timeline scrub**: click ruler/lane background → ratio×duration; cached
  runtime frames seek immediately, otherwise `/api/runtime/preview` bakes and
  shows the clamped frame; playhead/readout sync in `runtimeTick`, runtime step,
  scrub handlers and seek. After key edits the preview is dirty (note shown;
  play/scrub re-bakes).
- **Keyframe edit**: select diamond → form prefilled; change at→0.6, Y→2.2,
  easing→step → Apply. Client validates finite/range/strict order; one
  `{op:'set', path:'animations', value:…}` apply; server schema validates; one
  revision/undo; message `已更新 hero_cube · translation 关键帧 #2：at 0.60 s ·
  [0.00, 2.20, -0.10] · step · apply 可 undo`; selection/form retained.
- **Delete** key #2 (5→4 keys, 0.5 gone) / **Add at playhead**: track click at
  ~30% bakes preview → frame 7 → time 0.58 s → add uses current authored hero
  translation, inserts sorted (6 keys), selects it; one undo restores exact 5
  original keys. Minimum one key enforced; duplicate at rejected.

![Sequencer initial state](screenshots/studio-sequencer-initial.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Sequencer E2E (`browser-sequencer-e2e.mjs`, animation-showcase) | **15/15** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Editor ergonomics E2E | 15/15 |
| Camera navigation E2E | 14/14 |
| Alt duplicate / group / view-ring E2E | 13/13 |
| SURFACE snap + ring fade E2E | 12/12 |
| Workspace projects E2E | 15/15 |
| Editor preferences E2E | 17/17 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **572 passed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 146 / 10 |
| GitHub Actions `nx-ci` | run `50607172662` (commit `76077fb`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Sequencer E2E: base clip/key values; timeline lanes/diamonds/playheads; form
prefill; apply at/value/easing + revision + form/selection + transcript; undo
exact; delete key + undo; track scrub bakes preview and moves playhead (>0.2 s);
add key at ~0.58 s sorted + authored value; undo exact; no JS/console errors.
Artifacts: `out/studio/verify/sequencer-e2e/` (result JSON + initial/edited/
scrubbed screenshots).

## 3. Files changed

- `apps/studio/index.html`: Sequencer drawer tab + `zone-sequencer` panel
  (`#sequencer-body`, `#sequencer-meta`), statusbar 时间线 button.
- `apps/studio/app.js`:
  - els `sequencerBody`, `sequencerMeta`; state `sequencer`;
    `setDrawerTab` allows `sequencer`; renderAll calls `renderSequencer`;
    Window menu item;
  - sequencer block: `sequencerFps`, `sequencerTime`, `sequencerContext`,
    `sequencerError`, `syncSequencerPlayhead`, `sequencerAuthoredValue`,
    `sequencerCommitKeys`, `seekSequencerTo`, `renderSequencer`,
    `sequencerApplyEdit`, `sequencerDeleteKey`, `sequencerAddKey`;
  - runtime playhead hooks in `runtimeTick`, runtime step/scrub handlers.
- `apps/studio/style.css`: drawer auto-height, sequencer toolbar/ruler/lanes/
  diamonds/playhead/editor styles.
- New E2E `crates/nx_studio_server/scripts/browser-sequencer-e2e.mjs`.
- Docs/screenshots: RFC 0030, this report, README/USER_GUIDE/plan/demos README,
  P2_17 follow-up; `studio-sequencer-initial.png`,
  `studio-sequencer-key-edited.png`, `studio-sequencer-scrubbed.png`.

## 4. Still NOT implemented (honest)

- **No camera shots / shot list / cuts / sequence bin / multi-clip sequence**;
  no camera markers. This is an animation keyframe timeline, not a full
  editor sequencer.
- No clip create/duplicate/rename, duration/loop edit, track add/remove/reorder,
  key copy/paste/duplicate, multi-select/marquee, diamond dragging or
  snap-to-frame; at is numeric input only.
- No curve/F-curve editor, tangents, onion skin, zoom/pan, per-clip fps.
- Add key uses authored entity property, not sampled playhead value; no
  record/autokey.
- Playback is the existing baked-frame preview (max 30 fps; rebake after edits);
  no live animation evaluation in the viewport.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  true ring occlusion, Jobs/Output Log, live 60 fps viewport/frame streaming,
  project delete/rename/autosave/unsaved guard; P2-2 legacy browser E2Es not
  re-run.
