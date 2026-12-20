# P2-19 Report — Project rename/delete, Ctrl+S save current project, unsaved dirty indicator + beforeunload guard

> **Follow-up:** P2-20 adds camera shot bookmarks in Sequencer (localStorage,
> per scene; shot list survives current-project rename) and all 17 E2Es pass. See
> `P2_20_CAMERA_SHOT_BOOKMARKS_REPORT.md` and RFC 0032.
>
> **Delete behaviour changed in P2-24:** `POST /api/delete-project` now moves a
> non-current project into `projects/.trash/<name>.json` instead of removing it;
> a 回收站 list + 恢复 restores it (no overwrite). See RFC 0036 and
> `P2_24_TRASH_RESTORE_AND_NEW_BLANK_PROJECT_REPORT.md`; the 14/14 result in
> this report was re-run green after the trash change.

- Date: 2026-12-20
- Baseline: P2-18 code `76077fb` / docs `9e5b446` (Rust 572 / 5 ignored; server
  146; MCP 10; Sequencer E2E 15/15; preferences 17/17; projects 15/15; surface
  12/12; alt/group 13/13; camera 14/14; ergonomics 15/15; box/handles 11/11;
  multi-select 17/17; shell 25/25; editor 13/13; transforms 15/15; assets 18/18;
  legacy 58/58; scene picker 11/11; mock 332; CI run `50607172662` 5/5)
- User direction: “没实现的全部都做了 开始吧”. This iteration continues the
  **Workspace/projects** completion: project **rename**, **two-step delete**,
  **Ctrl+S save current project**, **dirty indicator**, and a native
  **beforeunload** unsaved guard. Still not auto-save/autorecovery; gaps listed.
- Server (`state.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Result

![Project modal: project actions (重命名 / 删除) and current-project status](screenshots/studio-projects-current-renamed.png)

### A. Server — rename/delete projects

- `parse_project_rename_body`: strict `{name,newName}`, both via
  `validate_project_name` (same P2-16 rules); same-name rejected.
- `POST /api/rename-project` → `{ok,name,newName,path,title,current}`:
  source must exist, destination must not exist (never overwrites); `fs::rename`;
  if renaming the currently open project, `config.scene_label` updates to
  `projects/<newName>.json` (summary id/title follow) while **revision/history
  stay unchanged**; logs `project.rename`, persists.
- `POST /api/delete-project {name}`: **current project → 400
  `不能删除当前打开的项目`**; missing → 400; otherwise deletes file, logs
  `project.delete`, persists.
- Tests: new rename parser test; server **147**; full Rust **573 / 5 ignored**.

### B. Studio — card actions + rename form

- `.project-item` wraps the `.project-card[...]` open button and a
  `.project-actions` row:
  - **重命名** (`[data-project-action=rename]`) → reveals `#project-rename-form`
    (prefilled from name; confirm/cancel); submit POSTs rename; if current,
    `refreshStateQuiet()` + `renderAll()` updates title/list CURRENT; status
    `已重命名 A → B · projects/B.json · 当前项目标题/路径已更新（revision/历史不变）`;
  - **删除** (`[data-project-action=delete]`) → **two-step**: first click
    becomes `确认删除` (4 s), second click deletes; disabled on CURRENT project
    with a hint title; server guard remains authoritative.
- Errors (target exists, current, stale) shown in `#project-modal-error`; list
  refreshed; modal open/close resets rename/armed state.

### C. Dirty indicator, Ctrl+S, unsaved guard

- `currentProjectName()` parses `summary.id` (`projects/<name>.json`);
  `state.projectSavedRevision` initialised in `loadInitial` for project
  sessions, updated by save; `isProjectDirty()` = revision ≠ savedRevision.
- Toolbar + statusbar save label prefixed **`● 项目未保存 · …`** when dirty
  (any apply/undo after open/save). **Ctrl/Cmd+S** / File → 保存当前项目 calls
  `saveCurrentProjectFile()`: built-in scene → opens project modal with Save As
  hint; current project → POST `/api/save-project {name}` (overwrite), sets
  savedRevision, logs `已保存当前项目 … revision N 已落盘（不改变历史）`, clears
  dirty marker, revision unchanged. Save As to the current name also clears it.
- `beforeunload` prompts the browser-native leave confirmation only while dirty
  (no custom modal).
- E2E (`browser-project-management-e2e.mjs`) **13/13**:
  Save As A+B → rename B→C (files/list) → two-step Delete C (first arms, file
  remains; second removes) → open A (reload rev 0/title A/undo disabled,
  CURRENT, delete disabled) → X drag rev 1 + `项目未保存`, file A still old →
  Ctrl+S writes moved hero, dirty cleared, rev stays 1 → rename current A→D
  updates file/title/summary id (`projects/D.json`), rev stays 1 clean → direct
  DELETE current → 400 `不能删除当前打开的项目`, file remains → no JS errors.

![Dirty marker after editing an opened project](screenshots/studio-projects-dirty-unsaved.png)

![Renamed non-current project B→C in the list](screenshots/studio-projects-renamed.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome project management E2E | **13/13** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **16 Studio E2Es total** | **282 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** (+1 parser test) |
| `nx_studio_server --lib` / `nx_mcp` | **147** / 10 |
| GitHub Actions `nx-ci` | run `50608787026` (commit `4a5f717`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/project-management-e2e/` (result JSON + renamed/
dirty/current-renamed screenshots).

## 3. Files changed

- Server:
  - `body.rs`: `validate_project_name` helper; `parse_project_rename_body` +
    test;
  - `state.rs`: `rename_project_file`, `delete_project_file`;
  - `server.rs`: `/api/rename-project`, `/api/delete-project` routes/handlers,
    import.
- Studio:
  - `index.html`: `#project-rename-form` (from label, input, confirm, cancel);
  - `app.js`: els/state (`projectSavedRevision`, `projectRenameTarget`,
    `projectDeleteArmed`); project cards wrapped + actions;
    `currentProjectName`, `isProjectDirty`, `saveCurrentProjectFile`,
    `startProjectRename`/`closeProjectRename`/`submitProjectRename`,
    `requestDeleteProject`/`deleteSavedProject`; save-as dirty update; loadInitial
    saved revision; `renderEditorChrome` dirty marker; File → 保存当前项目 +
    Ctrl+S; beforeunload; rename form listeners;
  - `style.css`: `.project-item`, `.project-actions`, `.btn-xs`, hidden rename
    form fix.
- New E2E `crates/nx_studio_server/scripts/browser-project-management-e2e.mjs`.
- Docs/screenshots: RFC 0031, this report, README/USER_GUIDE/plan/demos README,
  P2_18 follow-up; `studio-projects-renamed.png`,
  `studio-projects-dirty-unsaved.png`, `studio-projects-current-renamed.png`.

## 4. Still NOT implemented (honest)

- **No autosave/autorecovery**: Ctrl+S manual; only browser-native
  `beforeunload` guard (headless E2E does not trigger it); dirty state is
  in-session — accepting the prompt loses edits; no periodic save/recovery file.
- No new blank scene, project folders/thumbnails/bundled assets/multi-project
  tabs; rename/delete are not undoable; delete is permanent (two-step, no trash).
- Save As/Ctrl+S silently replace the target file; no project version history
  beyond the live in-memory scene undo/state.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, camera shots/cuts in Sequencer, clip/track management,
  F-curves, Jobs/Output Log, live 60 fps viewport/frame streaming; P2-2 legacy
  browser E2Es not re-run.
