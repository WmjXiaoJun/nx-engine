# RFC 0031 — Project rename/delete, explicit Save (Ctrl+S), dirty indicator and beforeunload guard

- Status: implemented (P2-19, workspace/project management completion slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — projects/workspace, save, unsaved changes
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0028 (Save As/list/open), RFC 0029
  (keymap; Ctrl+S fixed), P2_19 report.
- Server (`state.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Server: rename/delete projects

- `parse_project_rename_body`: strict `{name, newName}` only; both pass the
  same `validate_project_name` rules as P2-16 (1..=48 chars, spaces/CJK OK, no
  path separators / reserved chars / control / leading-trailing dot / `..`);
  same name rejected (`新旧项目名相同`).
- `POST /api/rename-project {name,newName}` → `{ok,name,newName,path,title,current}`:
  - source `projects/<name>.json` must exist, destination `projects/<newName>.json`
    must NOT exist (never overwrites; 400 with hint);
  - `std::fs::rename`; if the source is the currently open project
    (`config.scene_label == projects/<name>.json`) the config label is updated
    to the new path (so summary id/title follow), **revision/history unchanged**;
  - `project.rename` log, `persist_now("project.rename")`.
- `POST /api/delete-project {name}` → `{ok,name,path}`:
  - current project → 400 `不能删除当前打开的项目` (hint: open another first);
  - missing → 400; otherwise removes file, `project.delete` log, persist.
- Test: `project_rename_body_validates_both_names_and_difference`; server lib
  **147**; full Rust **573 / 5 ignored**.

## 2. Studio: project card actions + rename form

- Project cards are now wrapped in `.project-item` with the existing
  `.project-card[data-project-name]` button plus a `.project-actions` row:
  - **重命名** (`[data-project-action="rename"][data-project-name]`) → reveals
    `#project-rename-form` (prefilled `#project-rename-input`, `← from` label),
    submit `#project-rename-confirm`, cancel `#project-rename-cancel`;
  - **删除** (`[data-project-action="delete"]`) — two-step: first click sets
    `state.projectDeleteArmed = name` (button becomes `确认删除`, 4 s timeout,
    re-renders list), second click POSTs delete; disabled for the CURRENT
    project with a title explaining why.
- Rename (`submitProjectRename`) → POST `/api/rename-project`; clears rename
  form/armed state; if `payload.current`, `refreshStateQuiet()` + `renderAll()`
  so the top toolbar/viewport scene title and list CURRENT mark update; status
  `已重命名 A → B · projects/B.json [· 当前项目标题/路径已更新（revision/历史不变）]`,
  system log, list refresh. Errors (e.g., destination exists) in
  `#project-modal-error`; no file changed.
- Delete error (should only be current/stale) shown in `#project-modal-error`,
  list refreshed. Closing/reopening the modal clears rename/armed state.

## 3. Dirty tracking, Ctrl+S save and unsaved guard

- `currentProjectName()` parses `state.server.scene_summary.id` for
  `projects/<name>.json`; a built-in/demo scene has no current project.
- `state.projectSavedRevision`: set in `loadInitial()` (after `/api/state`) to
  `state.server.revision` for a project session, `null` otherwise. After
  `saveCurrentProjectFile`/Save-As to the current name, set to the current
  scene revision. `isProjectDirty()` = current project exists, saved revision
  known, and current scene revision differs from it.
- `renderEditorChrome` prefixes the toolbar and statusbar autosave label with
  `● 项目未保存 · …` while dirty (e.g. after any apply/undo not yet saved).
- **Ctrl/Cmd+S** (not while typing) and **File → 保存当前项目** call
  `saveCurrentProjectFile()`:
  - if no current project → opens the projects modal and explains to Save As
    first;
  - otherwise POSTs `/api/save-project {name}` (overwrites that project with the
    current scene; server validation as P2-16), updates
    `projectSavedRevision`, logs `已保存当前项目 projects/<name>.json … revision N
    已落盘（不改变历史）`, `renderAll()` clears the dirty marker; revision is
    unchanged, one scene state stays live.
- `beforeunload` listener prompts the browser's native leave confirmation only
  when `isProjectDirty()` (reload/close/tab); no custom modal.
- Save As to the currently open project name (in the modal) also marks it saved;
  Save As to another name leaves the current project/dirty state unchanged.

## 4. Verification

- New real-Chrome `browser-project-management-e2e.mjs`: **13/13**:
  - Save As A+B; rename B→C (file+list; A stays); two-step Delete C (first arms
    file remains; second removes file+card);
  - open A → reload rev 0, scene title from A, undo disabled; A CURRENT and its
    delete button disabled;
  - X drag → rev 1 + `● 项目未保存` in toolbar/statusbar; file A still old hero;
    Ctrl+S → transcript 已保存当前项目, dirty cleared, A file has moved hero,
    revision stays 1;
  - rename current A→D → file A gone/D exists, scene title D,
    `/api/state.scene_summary.id = projects/D.json`, rev stays 1 and clean,
    status says 当前项目标题/路径已更新;
  - DELETE current D via UI disabled + direct API 400 `不能删除当前打开的项目`,
    file remains; no JS/console errors.
- Regressions: 16 Studio real-Chrome E2Es (**282 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 13, shell 25, assets 18, legacy 58, scene picker 11;
  mock 332.
- Rust **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-projects-renamed.png`,
  `studio-projects-dirty-unsaved.png`, `studio-projects-current-renamed.png`.

## 5. Honest gaps

- No true **autosave/autorecovery**: Ctrl+S is manual; the only unsaved guard is
  the browser-native `beforeunload` prompt (not testable in headless E2E); dirty
  state is in-session only (reload loses unsaved edits after the prompt is
  accepted).
- No **new blank scene**, project folders/thumbnails/bundled assets, recent list
  beyond the sorted project list, multi-project tabs; rename/delete are not
  undoable; no trash/recover (delete is immediate after the two-step arm).
- Project overwrite by Save As/Ctrl+S silently replaces the file (no version
  history/branching outside the in-memory undo + scene state); no remote sync.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, camera shots/cuts in Sequencer, clip/track management,
  Jobs/Output Log, live 60 fps viewport/frame streaming; P2-2 legacy browser
  E2Es not re-run.
