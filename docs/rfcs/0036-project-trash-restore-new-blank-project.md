# RFC 0036 — Project trash/restore + new blank project (template camera/sun/ground)

- Status: implemented (P2-24, workspace safety slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — workspace projects, new scene, delete/recover
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0028 (Save As/list/open), RFC 0031
  (rename/delete/Ctrl+S/dirty), P2_24 report.
- Server (`state.rs`, `server.rs`, `examples/nx/blank_scene.json`) + Studio
  (`apps/studio/**`).

## 1. Trash instead of immediate delete

- `POST /api/delete-project {name}` (existing): the current project is still
  protected (400 `不能删除当前打开的项目`); missing → 400. A non-current
  `projects/<name>.json` is now **moved** to `projects/.trash/<name>.json`
  (`create_dir_all`, replace a same-name old trash entry, `fs::rename`). Log
  `project.trash`, persist. Response adds `trashPath`, `trashed: true`
  (`path` remains the live relative path).
- `GET /api/trash-projects` → `{directory:"projects/.trash", projects:[{name,
  file, path:"projects/.trash/<name>.json", title, entities, materials, bytes,
  deleted_unix}]}`; invalid JSON skipped; newest `deleted_unix` first. Trashed
  files are not listed by `GET /api/projects`.
- `POST /api/restore-project {name}` (`parse_project_name_body`):
  - `projects/<name>.json` existing → 400 `目标项目已存在：<name>` (never
    overwrite; hint to rename/delete live project first);
  - missing trash entry → 400 `回收站没有项目：<name>`;
  - `fs::rename` back, log `project.restore`, persist, returns `{ok,name,path,
    title}`. It does not switch the live session.
- Limits: one trash slot per name (a newer delete of the same name replaces the
  older trash file); no permanent-purge endpoint/UI, no automatic expiry, no
  undo for trash/restore, trash is filesystem-only under `projects/.trash/`.

## 2. New blank project

- Template **`examples/nx/blank_scene.json`** (not added to `demos/scenes`, so
  the built-in scene picker is unchanged): revision 0, camera (active,
  fov 50), `sun` directional light, `ground` plane with material `ground`;
  **3 entities / 1 material**, no hero cube.
- `POST /api/new-project {name}` (`parse_project_name_body`):
  - target exists → 400 `项目已存在：<name>` (hint: another name or open/delete
    first); does not touch a same-name trash entry;
  - reads/validates the template (`Scene::from_json_str`), writes pretty scene
    JSON + newline to `projects/<name>.json` (creating `projects/`), log
    `project.new`, persist, returns `{ok,name,path,title,entities,materials}`.
    The caller then opens it like any project (new session, rev 0).
- Studio project modal:
  - **`#project-new-btn`** (`＋ 新建空白项目`) next to 另存为项目 uses the shared
    `#project-name-input`; `createBlankProject()` POSTs new-project then calls
    `openSavedProject(name)` (POST open-project + page reload → rev 0 session);
    empty name focuses the input, API errors show `#project-modal-error`;
  - `refreshProjectList()` fetches `/api/projects` + `/api/trash-projects`
    (trash fetch degrades to empty), renders both; modal placeholders
    `正在读取回收站…`;
  - **`#trash-list`**: empty hint `#trash-empty`; each `.project-trash-item`
    (`data-trash-name`) shows name, counts/bytes/title and a
    `.trash-restore[data-project-action="restore"]` 恢复 button; restore calls
    `/api/restore-project`, sets status `已从回收站恢复 <name> · projects/...`,
    logs, refreshes both lists; errors in `#project-modal-error` and lists
    refreshed;
  - delete success status now `已删除项目 <name> · 已移入回收站
    projects/.trash/<name>.json（可恢复）` and log `已删除项目 <name> → 回收站…`;
  - the trash head note explains `.trash/` and same-name replacement.

## 3. Verification

- New real-Chrome `browser-trash-new-project-e2e.mjs` (fresh orbit): **11/11**:
  - Save As A/B, trash empty; new blank N via `#project-new-btn` → reload,
    rev 0, exactly camera/ground/sun + material ground, 3 Outliner rows, undo
    disabled, summary id `projects/N.json`, file exists;
  - new blank with existing name B → `项目已存在`, no reload, modal stays;
  - two-step delete A → A gone from projects/list, `.trash/A.json` exists with
    7-entity orbit snapshot, trash list shows A + 恢复, status `已移入回收站`;
  - restore A → card + top file back, trash empty, status `已从回收站恢复`;
  - delete A again (old 7-entity snapshot in trash) → new blank A reloads as
    3-entity rev0; restore A → `目标项目已存在`, trash keeps old 7-entity
    snapshot, current new A untouched;
  - no JS/console errors; cleanup removes test files + trash entries.
- Regressions: 21 Studio real-Chrome E2Es (**351 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new-project 11, shell 25, assets 18, legacy 58, scene
  picker 11; mock 332. (`project-management-e2e.mjs` cleanup updated to remove
  `.trash/<name>.json` test entries.)
- Rust full suite: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-trash-with-project.png`,
  `studio-blank-project-opened.png`, `studio-trash-restore-collision.png`.

## 4. Honest gaps

- **No permanent delete / empty-trash** (purge) endpoint or UI; one trash slot
  per name (older same-name trash item overwritten); no trash expiry, no trash
  size display, no undo/redo for delete/restore; restore is not available from
  a project that is open (current project guard remains).
- New blank project is a fixed template (camera+sun+ground), no scene presets,
  no wizard, no cancel/rename before opening; project assets/bundles,
  thumbnails, autosave/recovery and P2-19's native beforeunload still apply as
  before; no blank project creation from File menu outside the project modal.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera-shot durations/cuts/timed playback/in-project storage,
  clip/track management, F-curves, autokey, live 60 fps viewport/frame
  streaming, persistent Jobs queue/log export; P2-2 legacy browser E2Es not
  re-run.
