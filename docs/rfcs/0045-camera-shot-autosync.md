# RFC 0045 — Camera shot auto-sync + sync-status indicator

- Status: implemented (P2-33, opt-in camera-shot auto-sync; default off)
- Date: 2026-12-21
- Reference: continuation of RFC 0040/0044-era Talos parity work — closes the
  `explicit sync only` gap from P2-28. Related: RFC 0039 (shot management),
  RFC 0040 (`shots` schema + 写入/载入), P2_33 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Toggle + sync status

- `#shot-autosync-toggle` checkbox in the shot scene row (label 自动同步):
  localStorage `nx.studio.shots.autosync.v1` = `'1'`/`'0'`, **default off**;
  loaded by `loadShotAutoSyncPref()` in `init()`; `setShotAutoSync(enabled)`
  stores the pref, logs `已开启镜头自动同步…` / `已关闭镜头自动同步…`, and when
  enabled calls `scheduleShotAutoSync()` (writing any pending local mismatch).
- `#shot-sync-note` (`.is-synced` / `.is-dirty`): `✓ 与场景 shots 一致` when
  `localShotsPayload(loadSceneShots())` equals `localShotsPayload(
  sceneStoredShots())`; otherwise `● 本地与场景不一致（N 处差异）` where N =
  length difference + per-index mismatches (order matters).
- The shot section helper text no longer claims “不写入场景/项目”; it says shots
  live in localStorage first, then 写入场景 / 自动同步 + project save.

## 2. Auto-sync behaviour

- `localShotsPayload(shots)` maps local shots → the exact schema payload
  (`id,name,camera_id,translation,rotation_euler_deg,duration_s`).
- Hooks `scheduleShotAutoSync()` run after local library mutations:
  `recordCameraShot`, `deleteCameraShot`, `updateCameraShotDuration`,
  `renameCameraShot`, `updateCameraShotFromCurrent`, `duplicateCameraShot`,
  `moveCameraShot`. `loadShotsFromScene`, playback and jumps do **not** trigger
  it.
- `scheduleShotAutoSync` (only when enabled and not playing) sets a 150 ms
  debounce timer → `autoSyncShotsNow()`: if busy/pending retries after 250 ms;
  returns when local already matches scene; otherwise calls
  `writeShotsToScene({auto:true})`.
- `writeShotsToScene(options)`: manual (default) still rejects an empty local
  library; **auto** allows an empty payload → `set shots = []` clears the scene
  list when the user deletes every shot. Each write is one `applySceneOps`
  `set shots` batch (one revision, undoable, rendering) with success message
  `已自动同步 N 个镜头到场景 shots（自动同步开启；apply 可 undo）`; empty also
  logs `已自动同步：本地镜头库为空，清空场景 shots（apply 可 undo）`. Manual
  path messages/logs unchanged.
- Failure: `shotError('自动同步镜头失败（本地镜头库保留…）')`, local library is
  kept, note stays dirty; retry happens on the next local mutation/toggle (no
  background retry loop). If local differs after an auto apply (changed during
  the request), it schedules again.
- Turn the toggle on with a pending local mismatch → syncs automatically; turn
  it off → later edits stay local-only/dirty until re-enabled or manual 写入.
  Undo/redo of a shots apply does not rewrite the local library; the note then
  reports a mismatch (next local edit with auto-sync on, or re-toggle, syncing
  it again).

## 3. Verification

- New real-Chrome `browser-shot-autosync-e2e.mjs` (fresh orbit,
  **4164 / CDP 9366**): **13/13**:
  - default unchecked/no pref, note `与场景 shots 一致`, rev 0;
  - off: record → local 1, scene 0, rev 0, note `本地与场景不一致（1 处差异）`;
  - turn on → pref 1, pending shot written (rev 1, scene == local, log
    `已自动同步 1 个镜头到场景 shots`, note synced, checked);
  - record 2nd shot → one apply (rev+1, scene 2 = local, log 已自动同步 2 个);
  - rename → scene name 广角; reorder → scene/DOM `[近景, 广角]`; delete →
    scene 1 广角; all auto-applied, note synced;
  - reload → toggle stays on, local 1 广角, scene still matches;
  - turn off → record stays local (2 local / scene 1 / rev unchanged / note
    1 处差异); re-enable → pending mismatch auto-synced (scene 2, log);
  - delete the last shots with auto-sync on → scene.shots cleared to 0,
    local empty, note synced, log `已自动同步 0 个镜头到场景 shots`;
  - no JS/console errors.
- Regressions: 30 Studio real-Chrome E2Es (**451 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, profiler 11, shot-autosync 13, shell 25, assets 18, legacy 58,
  scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-shot-autosync-synced.png`.

## 4. Honest gaps

- Opt-in and **one-way** (local mutations → scene); no conflict detection/
  merge if the scene's shots changed elsewhere; undo/redo of a shots apply does
  not update the local library (mismatch shown; no automatic reconcile); no
  auto-sync on opening a scene or after a load from scene (by design); no
  background retry after a failed auto apply; `shotDirtyCount` is a positional
  difference count, not a semantic diff; multiple mutations may still produce
  multiple applies if they overlap an in-flight request; every auto sync adds a
  revision/history entry; toggle pref is per-browser localStorage, not in the
  project; still no shot-management undo, fov/near/far capture, thumbnails,
  multi-select/drag reorder.
- Still missing: separate Undo History / Activity / Content / Library / Animator
  tabs from the reference UI; Profiler is client `api()` timings only (not 60
  fps GPU); Jobs remains viewer-only; hierarchy/parent-child, AABB pivot,
  vertex/edge snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, project assets/thumbnails,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
