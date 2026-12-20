# P2-24 Report — Project trash/restore + new blank project (camera/sun/ground template, rev 0)

> **Follow-up:** P2-25 adds camera shot durations + ▶ sequence playback / ⏹ stop
> (localStorage-only); all 22 E2Es pass. See
> `P2_25_CAMERA_SHOT_TIMELINE_DURATIONS_PLAYBACK_REPORT.md` and RFC 0037.
>
> **Follow-up 2:** P2-26 adds 彻底删除 + 清空回收站 (two-step irreversible) via
> RFC 0038 / `P2_26_TRASH_PURGE_AND_EMPTY_REPORT.md`; the "no purge" gap above is
> closed (trash quota/expiry/undo remain absent).

- Date: 2026-12-20
- Baseline: P2-23 code `3495cce` / docs `fb1398e` (Rust 573 / 5 ignored; server
  147; MCP 10; 20 Studio E2Es 340 checks; mock 332; CI run `50620030964` 5/5)
- This round closes two explicit workspace gaps: **delete → recoverable trash**
  (`projects/.trash/`) with a project-modal **回收站 + 恢复**, and **new blank
  project** from a camera/sun/ground template (rev 0, opens as a new session).
  No permanent purge yet; one trash slot per name; gaps listed.
- Server (`state.rs`, `server.rs`, `examples/nx/blank_scene.json`) + Studio
  (`apps/studio/**`).

## 1. Result

![Project modal: new blank button, trash section with a deleted project + 恢复](screenshots/studio-trash-with-project.png)

- **Delete → trash**: non-current `projects/<name>.json` moves to
  `projects/.trash/<name>.json` (create dir; same-name old trash replaced);
  current project still 400 `不能删除当前打开的项目`; response has `trashPath`.
  Status `已删除项目 A · 已移入回收站 projects/.trash/A.json（可恢复）`.
- **Trash list**: `GET /api/trash-projects` (name/title/counts/bytes/
  deleted_unix; invalid skipped; newest first); project modal `#trash-list`
  with `.project-trash-item[data-trash-name]` + `.trash-restore` 恢复 button,
  empty `#trash-empty`; not listed by `/api/projects`.
- **Restore**: `POST /api/restore-project {name}` moves back; refuses if
  `projects/<name>.json` exists (`目标项目已存在`, never overwrites) or if no
  trash entry; logs `project.restore`; UI status `已从回收站恢复 A · projects/A.json`.
- **New blank project**: `examples/nx/blank_scene.json` = camera (active, fov
  50) + directional `sun` + `ground` plane/material `ground`, revision 0
  (3 entities/1 material; not in built-in scene list). `POST /api/new-project
  {name}` validates name, refuses existing target (`项目已存在`), writes pretty
  JSON to `projects/<name>.json`, log `project.new`. Project modal
  `#project-new-btn`（＋ 新建空白项目）uses `#project-name-input`, POSTs then
  `openSavedProject` → reload → rev-0 session (3 Outliner rows, undo disabled).
- New E2E `browser-trash-new-project-e2e.mjs`: **11/11** — Save As A/B; new N
  opens rev 0 with exactly camera/ground/sun; existing-name new → error/no
  reload; delete A two-step → trash file/list; restore A → card+file back,
  trash empty; delete A (old 7-entity orbit) + new blank A → restore A refused
  (`目标项目已存在`), old trash snapshot kept, current new A untouched; no JS/
  console errors; cleanup removes test/trash files.

![Blank project opened: 3 entities, rev 0, undo disabled](screenshots/studio-blank-project-opened.png)

![Restore collision refused; old trashed snapshot remains](screenshots/studio-trash-restore-collision.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome trash + new blank project E2E | **11/11** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / shell | 13 / 12 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **21 Studio real-Chrome E2Es total** | **351 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50621842770` (commit `2ab7e0e`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/trash-new-project-e2e/` (result JSON + trash/
blank/collision screenshots). `project-management-e2e.mjs` cleanup now removes
`.trash/<name>.json` test entries and the `.trash` dir when it created it.

## 3. Files changed

- Server:
  - `state.rs`: `delete_project_file` → move to `projects/.trash/` (replace
    same-name trash; `project.trash` log); new `restore_project_file` (no
    overwrite; `project.restore`); new `new_project_file` (template validate +
    write; `project.new`);
  - `server.rs`: `/api/trash-projects` (GET), `/api/restore-project`,
    `/api/new-project` (POST) routes + handlers;
  - `examples/nx/blank_scene.json`: new blank template.
- Studio:
  - `index.html`: `#project-new-btn`; `.project-trash-head` + `#trash-list`;
  - `app.js`: els `projectNewBtn`/`trashList`; state `trashCache`;
    `refreshProjectList` fetches projects+trash; `renderTrashList`,
    `restoreTrashedProject`, `createBlankProject`; modal trash placeholder;
    delete success messages mention trash; `projectNewBtn` listener;
  - `style.css`: trash head/list/item/info styles.
- E2E: new `browser-trash-new-project-e2e.mjs`; `project-management-e2e.mjs`
  cleanup for `.trash` test entries.
- Docs/screenshots: RFC 0036, this report, README/USER_GUIDE/plan/demos README,
  P2_19 & P2_23 follow-ups; `studio-trash-with-project.png`,
  `studio-blank-project-opened.png`, `studio-trash-restore-collision.png`.

## 4. Still NOT implemented (honest)

- **No permanent purge / empty-trash** endpoint or UI; one trash slot per name
  (same-name older trash overwritten); no trash expiry/size, no undo for
  delete/restore; restore won't overwrite an existing live project.
- New blank project is one fixed template (camera+sun+ground); no presets/
  wizard/rename before opening; no project assets/bundles/thumbnails, no
  autosave/recovery beyond P2-19's manual Ctrl+S + native beforeunload.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera-shot durations/cuts/timed playback/in-project storage,
  clip/track management, F-curves, autokey, live 60 fps viewport/frame
  streaming, persistent Jobs queue/log export; P2-2 legacy browser E2Es not
  re-run.
