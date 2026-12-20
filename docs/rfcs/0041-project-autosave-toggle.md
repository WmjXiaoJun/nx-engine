# RFC 0041 — Project autosave toggle: debounced save after apply / undo / redo

- Status: implemented (P2-29, project autosave slice; default off, current project only)
- Date: 2026-12-21
- Reference: Talos 0.8.3 editor guide — workspace autosave
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0031 (Ctrl+S/dirty/beforeunload),
  P2_29 report.
- Studio-only (`apps/studio/**`); no server/schema change (reuses
  `POST /api/save-project`).

## 1. Toggle + persistence

- Project modal (`#project-modal`) gets `.project-autosave-toggle` →
  `#project-autosave-toggle` checkbox: **自动保存当前项目**, note: default off;
  after apply/undo/redo ~300 ms debounce writes `projects/<name>.json`, clears
  `项目未保存`; built-in scenes not auto-saved; Ctrl+S still works; pref stored in
  localStorage.
- Pref `localStorage['nx.studio.autosave.v1']` = `'1'`/`'0'`; default (absent) is
  off. `loadAutoSavePref()` in `init()` sets `state.autoSaveProject` and calls
  `syncAutoSaveToggle()`; `openProjectModal` also re-syncs. `setAutoSaveProject`
  stores pref, updates checkbox, and status `已开启自动保存：…` / `已关闭自动保存：
  仍可用 Ctrl+S 手动保存当前项目`; enabling with a dirty current project
  schedules immediately.

## 2. Scheduling / save loop

- State: `autoSaveProject:false`, `autoSaveTimer:null`, `autoSaveInFlight:false`.
- `maybeScheduleAutoSave()` is called at the end of `renderAll()` (which follows
  apply/undo/redo/restore and other state refreshes). It returns unless:
  `autoSaveProject`, not `state.busy`, not `state.sceneOpening`, a current
  project (`currentProjectName()` → `projects/<name>.json`), `isProjectDirty()`
  (revision ≠ `projectSavedRevision`), and no timer/in-flight save. It sets one
  300 ms `setTimeout` → `runAutoSave()`.
- `runAutoSave()` re-checks the same conditions, then POSTs
  `/api/save-project {name}` (existing overwrite endpoint, validation as P2-16),
  sets `projectSavedRevision` to the current revision, logs
  `自动保存当前项目 projects/<name>.json · revision N · B B · 已清除未保存标记
  （自动保存开启）`, and calls `renderEditorChrome()` (dirty marker clears without
  Ctrl+S). Failure logs `自动保存失败：…` and keeps dirty state; `finally` clears
  in-flight and reschedules if still dirty + enabled. No revision/history change
  (save doesn't touch the live scene); redo/undo back to a saved revision also
  triggers autosave because the revision differs from `projectSavedRevision`.
- Built-in/demo scenes have no current project → never auto-saved (they still
  need Save As / Ctrl+S). Turning autosave off cancels nothing retroactively but
  no further timer is scheduled; `maybeScheduleAutoSave` re-checks
  `autoSaveProject`.
- Manual `Ctrl+S` / File → 保存当前项目 still works with autosave on or off; both
  paths update `projectSavedRevision` and clear the dirty marker.

## 3. Verification

- New real-Chrome `browser-project-autosave-e2e.mjs` (fresh orbit,
  **4168 / CDP 9362**): **10/10**:
  - Save As A → open A (reload); modal toggle exists, unchecked, no pref;
  - toggle on → `nx.studio.autosave.v1='1'`, checked, status 已开启自动保存;
  - X drag → rev 1, file hero matches moved pose, `项目未保存` clears without
    Ctrl+S, transcript 自动保存当前项目 … revision 1;
  - undo → rev 0, file hero restored, dirty clears, another autosave log;
  - reload → toggle still checked / pref `1`;
  - toggle off → edit stays `项目未保存`, project file not written (no autosave
    log), then Ctrl+S still manually saves and clears dirty;
  - no JS/console errors.
- Regressions: 26 Studio real-Chrome E2Es (**405 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, shell 25, assets 18, legacy 58,
  scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-autosave-modal.png`,
  `studio-autosave-after-edit.png`, `studio-autosave-off-dirty.png`.

## 4. Honest gaps

- This is **debounced save of the current project**, not crash recovery/draft
  recovery: the debounce lives in the page's JS timer; closing/crashing within
  300 ms (or while `state.busy`) can lose the latest edit; no periodic timer
  while idle, no recovery prompt/draft file, no retry/backoff/offline queue.
- Only the **current project** (`projects/<name>.json`) is autosaved; built-in
  scenes and unsaved snapshots are not; toggle is per-browser localStorage, not
  in project files; no interval/save-mode options; no autosave history/versions
  beyond the overwritten save file; logs are in-memory transcript.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, persistent Jobs queue/log export,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
