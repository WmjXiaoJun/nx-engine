# RFC 0038 — Trash permanent delete + empty trash (two-step, irreversible)

- Status: implemented (P2-26, workspace trash completion slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — workspace, delete/recover
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0036 (delete → trash, restore),
  P2_26 report.
- Server (`state.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Server

- `POST /api/purge-project {name}` (`parse_project_name_body`): permanently
  removes `projects/.trash/<name>.json`. Missing trash entry → 400 `回收站没有
  项目：<name>` (hint list trash). Logs `project.purge` (`已彻底删除回收站项目
  projects/.trash/<name>.json（不可恢复；不影响当前会话）`), persists, returns
  `{ok,name,trashPath,purged:true}`. Live `projects/<name>.json` is never
  touched (current-project guard remains in delete; a live project of the same
  name is simply not in trash).
- `POST /api/empty-trash` (no body): iterates `projects/.trash/*.json`,
  `remove_file` each (failure listed by name), ignores non-JSON, tries to remove
  the empty `.trash` dir, sorts removed names, logs `project.trash.empty`
  (`已清空回收站（N 个项目：…；不可恢复）`), persists, returns
  `{ok,removed:[…],count}`. Empty trash → count 0, still 200.
- No body is required for empty-trash; both endpoints are irreversible and
  protected only by the client two-step confirmation + the `不可恢复` copy.

## 2. Studio

- Trash head gains **`#trash-empty-btn`** (`清空回收站`): disabled when the
  trash list is empty; first click arms (`确认清空回收站`, `.btn-danger`,
  `projectSaveStatus` warns `永久删除 N 个项目（4 秒内有效，不可恢复）`), 4 s
  timeout disarms; second click POSTs `/api/empty-trash`, status
  `已清空回收站（N 个项目：…；不可恢复）`, logs, refreshes lists; button resets
  to disabled `清空回收站` when empty.
- Each `.project-trash-item` gains **`.trash-purge`** (`彻底删除`,
  `data-project-action="purge"`, `data-project-name`): first click arms
  (`确认彻底删除`), 4 s timeout, second click `purgeTrashedProject` → POST
  `/api/purge-project`, status `已彻底删除回收站项目 <name>（projects/.trash/
  <name>.json，不可恢复）`, log `已彻底删除回收站项目 <name>（不可恢复；不影响
  当前会话）`, refresh lists. Purging one item clears `trashEmptyArmed`; arming
  empty trash clears `trashPurgeArmed`.
- State `trashPurgeArmed` / `trashEmptyArmed` reset in `openProjectModal`;
  errors go to `#project-modal-error` and lists refresh. Restore
  (`trash-restore`) remains unchanged and still works after purge/empty.

## 3. Verification

- New real-Chrome `browser-trash-purge-e2e.mjs` (fresh orbit): **10/10**:
  - Save As A/B/C → two-step delete all → trash 3 items/3 purge buttons +
    enabled 清空回收站;
  - purge A: first click arms (确认彻底删除; file/item remain), second deletes
    trashed file/item/API; status/log include 已彻底删除…不可恢复; missing purge
    API → 400 `回收站没有项目`;
  - empty trash: first click arms (确认清空回收站; B/C files remain), second
    removes both files/items, `#trash-empty` shown, button disabled, status/log
    `已清空回收站（2 个项目…不可恢复）`;
  - restore still works afterwards (Save As A → delete A → trash → 恢复 → card
    + file back, trash empty);
  - no JS/console errors; cleanup removes test top-level/trash files.
- Regressions: 23 Studio real-Chrome E2Es (**372 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new-project 11, camera-shot-timeline 11, trash-purge 10,
  shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust full suite: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-trash-single-purged.png`,
  `studio-trash-emptied.png`.

## 4. Honest gaps

- Purge/empty are **irreversible** (only two-step confirmation + 4 s arm; no
  typed confirmation); no trash expiry, quota/size, multiple trash slots per
  name, purge log for each removed item on empty-trash (single summary log),
  undo for purge/empty, or trash UI filter/sort.
- New blank project fixed template, no presets; no autosave/recovery; camera
  shots still localStorage-only; no hierarchy, AABB pivot, vertex/edge snapping,
  true ring occlusion, camera shots in schema, track/clip management,
  F-curves/autokey/live animation eval, live 60 fps viewport, persistent Jobs
  queue/log export; P2-2 legacy browser E2Es not re-run.
