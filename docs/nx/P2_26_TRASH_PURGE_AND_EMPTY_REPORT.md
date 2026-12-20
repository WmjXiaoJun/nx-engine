# P2-26 Report — Trash permanent delete + empty trash (two-step, irreversible)

> **Follow-up:** P2-27 adds camera shot management (rename / update from current
> view / duplicate / reorder ↑↓, localStorage-only); all 24 E2Es pass. See
> `P2_27_CAMERA_SHOT_MANAGEMENT_REPORT.md` and RFC 0039.

- Date: 2026-12-20
- Baseline: P2-25 code `f70b26b` / docs `3be3455` (Rust 573 / 5 ignored; server
  147; MCP 10; 22 Studio E2Es 362 checks; mock 332; CI run `50623627617` 5/5)
- Final goal round (8/8). Closes the trash loop: **彻底删除** one trashed
  project and **清空回收站**, both two-step + irreversible (`不可恢复`),
  preserving restore and current-project protections. Still not full Talos
  parity; final gaps listed.
- Server (`state.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Result

![Trash after single purge: A gone, B/C remain, status 已彻底删除…不可恢复, 清空回收站 enabled](screenshots/studio-trash-single-purged.png)

- Server:
  - `POST /api/purge-project {name}` → removes `projects/.trash/<name>.json`;
    missing → 400 `回收站没有项目：<name>`; log `project.purge`, persist,
    `{ok,name,trashPath,purged:true}`.
  - `POST /api/empty-trash` (no body) → removes every `.trash/*.json`, returns
    `{ok,removed:[sorted names],count}`, logs `project.trash.empty`, persists.
- Studio:
  - `#trash-empty-btn`（清空回收站）in the 回收站 header: disabled when empty;
    first click → `确认清空回收站` + status warning (4 s arm), second →
    `/api/empty-trash`, status `已清空回收站（N 个项目：…；不可恢复）`, log,
    refresh; returns to disabled `清空回收站` when empty.
  - each trash row gets `.trash-purge`（彻底删除）: first click → `确认彻底删除`,
    second → `/api/purge-project`, status `已彻底删除回收站项目 A（…，不可恢复）`,
    log `已彻底删除回收站项目 A（不可恢复；不影响当前会话）`, refresh.
  - `trashPurgeArmed`/`trashEmptyArmed` state + 4 s timeouts; arming one clears
    the other; reset in `openProjectModal`; errors in `#project-modal-error`.
  - Restore (`恢复`) unchanged and verified still working after purge/empty.
- New E2E `browser-trash-purge-e2e.mjs`: **10/10** — Save As A/B/C → delete all
  → trash 3; purge A two-step (first only arms/file remains, second removes
  file/item/API + 不可恢复 status/log); missing purge → 400; empty trash
  two-step (first arms B/C remain, second removes both + empty hint + button
  disabled + `（2 个项目…不可恢复）`); restore A still works; no JS/console errors.

![Trash emptied: empty hint, 清空回收站 disabled, status 已清空回收站（2 个项目…不可恢复）](screenshots/studio-trash-emptied.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome trash purge/empty E2E | **10/10** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Camera shot timeline / shell / assets | 11 / 25 / 18 |
| Legacy / scene picker | 58 / 11 |
| **23 Studio real-Chrome E2Es total** | **372 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50625401247` (commit `a61bd03`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/trash-purge-e2e/` (result JSON + single-purged /
emptied screenshots).

## 3. Files changed

- Server:
  - `state.rs`: `purge_project_file` (missing 400; remove trash file; log
    `project.purge`; persist); `empty_project_trash` (remove all `.trash/*.json`,
    remove empty dir, sorted names, log `project.trash.empty`; persist);
  - `server.rs`: `/api/purge-project`, `/api/empty-trash` routes/handlers.
- Studio:
  - `index.html`: `#trash-empty-btn` in trash head;
  - `app.js`: els `trashEmptyBtn`; state `trashPurgeArmed`/`trashEmptyArmed`;
    `renderTrashList` buttons/empty state; `requestPurgeTrashedProject`,
    `purgeTrashedProject`, `requestEmptyTrash`, `emptyTrashNow`; reset on modal
    open; empty button listener;
  - `style.css`: `.trash-empty-btn`, `.trash-purge`.
- New E2E `crates/nx_studio_server/scripts/browser-trash-purge-e2e.mjs`.
- Docs/screenshots: RFC 0038, this report, README/USER_GUIDE/plan/demos README,
  P2_24 follow-up; `studio-trash-single-purged.png`, `studio-trash-emptied.png`.

## 4. Still NOT implemented (honest — final gap list)

- **Not full Talos parity**: hierarchy/parent-child, AABB/bounds pivot (only
  origin-average centre), vertex/edge snapping + normal alignment, real
  geometry ring occlusion (depth fade only), lasso/replace marquee, centre
  move ring, camera fov capture, camera shots in scene schema/project files,
  clip/track management, diamond drag/F-curves/autokey/live animation
  evaluation, **live 60 fps viewport/frame streaming** (PNG viewport + baked
  frames), autosave/crash recovery, project assets/thumbnails/bundles, preset
  blank scenes, persistent Jobs queue/log export, fixed-Ctrl keymap expansion.
- Trash: purge/empty irreversible (two-step only, no typed confirm), no expiry/
  quota/size, one slot per name, no per-item log on empty (single summary),
  no undo.
- Camera shots: localStorage-only, sequential apply+render playback with waits
  (no crossfade/easing/frame-accurate cuts/loop/pause/seek; durations exclude
  render latency), no rename/reorder/duplicate/update-in-place/thumbnails.
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run in
  these rounds.
