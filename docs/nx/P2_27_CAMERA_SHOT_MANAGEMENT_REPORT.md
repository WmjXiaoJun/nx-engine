# P2-27 Report — Camera shot management: inline rename, update from current view, duplicate, reorder ↑/↓

> **Follow-up:** P2-28 adds camera shots to the scene schema (`shots`) with
> explicit 写入场景 / 从场景载入 sync and project-JSON persistence; all 25 E2Es
> pass. See `P2_28_CAMERA_SHOTS_IN_SCENE_SCHEMA_REPORT.md` and RFC 0040.
>
> **P2-51 follow-up:** the local shot-library management operations introduced
> here (rename, update view, duplicate, reorder — plus record/delete/duration/
> fade/load-from-scene) now have local undo/redo: `#shot-undo` / `#shot-redo`
> with a per-scene in-memory stack (max 50, labels, redo cleared by a new local
> mutation; scene revision/undo untouched). See
> `P2_51_SHOT_LIBRARY_UNDO_REDO_REPORT.md` and RFC 0063.

- Date: 2026-12-20
- Baseline: P2-26 code `a61bd03` / docs `c3bd203` (Rust 573 / 5 ignored; server
  147; MCP 10; 23 Studio E2Es 372 checks; mock 332; CI run `50625401247` 5/5)
- User request: “好请你继续修改然后推送到github”. This continuation adds shot
  library management: rename (inline, validated), 更新视角 from the live camera,
  duplicate after source, ↑/↓ reorder (which changes playback order) — all
  localStorage-only, no scene revision/undo. Still no project/schema storage.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Camera shot management: 广角 / 广角 副本 / 近景 rows with 更新视角/重命名/复制/↑↓/时长/删除](screenshots/studio-shot-management-done.png)

- Per-row `.shot-actions`:
  - **更新视角** `.shot-update`: copies active camera `cameraId/translation/
    rotation` into the shot (name/id/duration kept), saves localStorage, logs
    `已用当前视角更新镜头「…」…（仅本机镜头库）`; CURRENT follows.
  - **重命名** `.shot-rename`: inline `#shot-rename-form` (prefilled
    `#shot-rename-input`, `#shot-rename-save`, `#shot-rename-cancel`); trim 32,
    empty → `镜头名不能为空（1–32 字符）。` in `#shot-error` and form stays;
    success logs `已重命名镜头「old」→「new」`, list/strip/localStorage update.
  - **复制** `.shot-duplicate`: new id, name `源名 副本`, same pose/duration,
    inserted right after source (cap 24); log; duplicate shares pose so
    multiple CURRENT chips are expected.
  - **↑ / ↓** `.shot-move[data-direction]`: swaps adjacent array entries; first
    ↑ / last ↓ disabled; logs `已上移/下移：第 i → j 位`; list, strip and
    ▶ playback order follow; localStorage only.
- Guards: all management actions reject while a sequence is playing; rename form
  closes if playback starts or shot disappears; no scene revision changes.
- New E2E `browser-camera-shot-management-e2e.mjs`: **12/12** — rename `镜头 1`
  → `广角` (list/strip/storage, log), empty rename rejected + cancel, update
  pose from current `近景` view (name/duration kept, CURRENT, log, rev same),
  duplicate → `[广角, 广角 副本, 近景]`, move `近景` up → `[广角, 近景, 广角
  副本]` (DOM/data/strip/log), end buttons disabled, reload keeps order/names/
  poses, no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome camera shot management E2E | **12/12** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / trash purge / shell | 11 / 10 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **24 Studio real-Chrome E2Es total** | **384 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50645120496` (commit `5ad8618`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/camera-shot-management-e2e/` (result JSON +
`shot-management-done.png`). This E2E uses **4170 / CDP 9360**.

## 3. Files changed

- `apps/studio/app.js`: state `shotRenameId`; `beginCameraShotRename`,
  `renameCameraShot`, `updateCameraShotFromCurrent`, `duplicateCameraShot`,
  `moveCameraShot`; render section: rename auto-close, inline `#shot-rename-form`,
  per-row `.shot-actions` buttons (update/rename/duplicate/up/down) with playing/
  end-state disabled flags.
- `apps/studio/style.css`: `.shot-item` flex-wrap, `.shot-actions`,
  `.shot-rename-form`, `#shot-rename-input`.
- New E2E `crates/nx_studio_server/scripts/browser-camera-shot-management-e2e.mjs`.
- Docs/screenshot: RFC 0039, this report, README/USER_GUIDE/plan/demos README,
  P2_26 follow-up; `studio-shot-management-done.png`.

## 4. Still NOT implemented (honest)

- **localStorage only** (not written into scene/project JSON, not synced/
  exported); management has **no undo/redo**; no multi-select/drag reorder/sort/
  search/filter/batch ops/thumbnails; no fov/near/far/aspect capture; duplicates
  share pose (multiple CURRENT); rename doesn't sync localStorage migration
  beyond existing scene-key behavior.
- Playback remains apply+render+wait loop (no crossfade/easing/frame-accurate
  cuts/loop/pause/seek; durations exclude render latency).
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera shots in schema, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  autosave/recovery, persistent Jobs queue/log export; P2-2 legacy browser E2Es
  not re-run.
