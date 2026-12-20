# P2-29 Report — Project autosave toggle: debounced write after apply/undo/redo, persisted preference

> **Follow-up:** P2-30 adds local draft/crash recovery (`nx.studio.draft.v1`,
> 恢复草稿/丢弃草稿 banner); all 27 E2Es pass. See
> `P2_30_DRAFT_CRASH_RECOVERY_REPORT.md` and RFC 0042.

- Date: 2026-12-21
- Baseline: P2-28 code `9cbfe80` / docs `5d828ba` (Rust 573 / 5 ignored; server
  147; MCP 10; 25 Studio E2Es 395 checks; mock 332; CI run `50647742768` 5/5)
- Goal round 10/12. Adds an opt-in **自动保存当前项目** toggle in the project
  modal: after apply / undo / redo (revision differs from saved), a 300 ms
  debounced `save-project` writes `projects/<name>.json`, clears the
  `项目未保存` marker and logs `自动保存当前项目 …`. Default off; per-browser
  pref; built-in scenes are not autosaved. This is debounced project saving,
  **not crash/draft recovery**; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Project modal: 自动保存当前项目 checked; status 已开启自动保存](screenshots/studio-autosave-modal.png)

- `#project-autosave-toggle` (checkbox in `.project-autosave-toggle`):
  default off/unchecked; `localStorage['nx.studio.autosave.v1']` = `'1'`/`'0'`
  persists; `loadAutoSavePref()` in `init`; `syncAutoSaveToggle()` on modal
  open; `setAutoSaveProject` updates checkbox/pref/status (`已开启自动保存…` /
  `已关闭自动保存：仍可用 Ctrl+S 手动保存当前项目`).
- `maybeScheduleAutoSave()` at end of `renderAll()`: requires enabled, not busy,
  not sceneOpening, current project, `isProjectDirty()`, no pending timer/save →
  one 300 ms timer → `runAutoSave()`.
- `runAutoSave()`: re-checks, POST `/api/save-project {name}`, sets
  `projectSavedRevision` to current revision, appends `自动保存当前项目
  projects/<name>.json · revision N · B B · 已清除未保存标记（自动保存开启）`,
  `renderEditorChrome()` clears the dirty label. Failures log
  `自动保存失败：…` and stay dirty; `finally` reschedules while still dirty.
  Save does not change revision/history; undo/redo back to another revision also
  autosaves. Ctrl+S / File→保存当前项目 still works either way.
- New E2E `browser-project-autosave-e2e.mjs` (4168 / CDP 9362): **10/10** —
  toggle default off/no pref; toggle on → pref + checked + status; X drag → rev
  1, file written, dirty clears without Ctrl+S, log; undo → rev 0 and file pose
  restored, another log; reload → toggle still on; toggle off → edit stays
  `项目未保存`, file not written, no autosave log; Ctrl+S still saves & clears
  dirty; no JS/console errors.

![After apply with autosave on: status 已保存 and transcript 自动保存当前项目 … revision 1 … 已清除未保存标记](screenshots/studio-autosave-after-edit.png)

![Autosave off: edit stays 项目未保存 and is not written automatically](screenshots/studio-autosave-off-dirty.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome project autosave E2E | **10/10** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / shell | 11 / 10 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **26 Studio real-Chrome E2Es total** | **405 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50649850903` (commit `d870692`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/project-autosave-e2e/` (result JSON + modal/
after-edit/off-dirty screenshots).

## 3. Files changed

- `apps/studio/index.html`: `.project-autosave-toggle` / `#project-autosave-toggle`
  in the project modal.
- `apps/studio/app.js`: els `projectAutosaveToggle`; state `autoSaveProject`,
  `autoSaveTimer`, `autoSaveInFlight`; `AUTOSAVE_STORAGE_KEY`; `loadAutoSavePref`,
  `syncAutoSaveToggle`, `setAutoSaveProject`, `maybeScheduleAutoSave`,
  `runAutoSave`; `init` load; modal sync/bind; `renderAll` scheduling call.
- `apps/studio/style.css`: `.project-autosave-toggle`.
- New E2E `crates/nx_studio_server/scripts/browser-project-autosave-e2e.mjs`.
- Docs/screenshots: RFC 0041, this report, README/USER_GUIDE/plan/demos README,
  P2_28 follow-up; `studio-autosave-{modal,after-edit,off-dirty}.png`.

## 4. Still NOT implemented (honest)

- **Not crash recovery**: debounce is a page JS timer; closing/crashing within
  300 ms or while busy can lose the latest edit; no draft/recovery file, no
  periodic idle autosave, retry/backoff/offline queue, recovery prompt; logs are
  in-memory transcript.
- Current project only; built-in/demo scenes require Save As; pref per browser
  localStorage; no interval/save-mode settings; overwrite-only (no autosave
  versions/history); no autosave indicator in the toolbar beyond status/log.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, persistent Jobs queue/log export, keymap
  expansion; P2-2 legacy browser E2Es not re-run.
