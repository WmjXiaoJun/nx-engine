# RFC 0063 — Local shot-library undo/redo: in-memory per-scene history

- Status: implemented (P2-51; Studio only)
- Date: 2026-12-29
- Related: P2-20 camera shot bookmarks, P2-25 sequence timeline, P2-27
  management, P2-28 scene schema, P2-33 auto-sync, P2-47/P2-48 crossfade and
  fade override; P2-51 report.
- Changes: `apps/studio/app.js`, new real-Chrome E2E. No server, scene or
  project schema change; no Rust change.

## 1. Why

Shot management operations are localStorage-only: rename, update view,
duplicate, reorder, duration, fade override, delete, record and load-from-scene
never touch the scene revision, so the server `SceneStore` undo stack cannot
undo them. A mistyped rename or a mis-clicked delete/reorder was permanent.
P2-51 adds a small **local shot-library undo/redo** history (the “镜头管理 undo”
gap).

## 2. Model

- In-memory state: `state.shotUndo` / `state.shotRedo` (arrays of
  `{shots: <deep-cloned shot list>, label: string}`), `state.shotHistoryKey`,
  max **50** entries (`SHOT_HISTORY_LIMIT`). Not persisted; reload clears it.
- `ensureShotHistoryKey()` compares `sceneShotKey()` with `state.shotHistoryKey`
  and clears both stacks when the scene/project key changes. It runs in
  `renderCameraShotsSection`, `recordShotHistory`, `undoShotLibrary` and
  `redoShotLibrary`, so opening another scene/project (or renaming the current
  project, after which `refreshStateQuiet` + `renderAll` re-renders the shot
  section) starts with empty history.
- Every **local library mutation** captures `previous = deepClone(loadSceneShots())`
  before changing anything and calls `recordShotHistory(previous, label)` only
  after `saveSceneShots` succeeds (a failed localStorage write records nothing).
  Recorded labels:

  | operation | label |
  |---|---|
  | `recordCameraShot` | 记录镜头 |
  | `deleteCameraShot` | 删除镜头 |
  | `renameCameraShot` | 重命名镜头 |
  | `updateCameraShotFromCurrent` | 更新视角 |
  | `duplicateCameraShot` | 复制镜头 |
  | `moveCameraShot` | 移动镜头 |
  | `updateCameraShotDuration` | 修改时长 |
  | `updateCameraShotFade` | 修改跨淡覆盖 |
  | `loadShotsFromScene` | 从场景载入 (only when the list actually changes) |

  Pushing clears the redo stack. `loadShotsFromScene` records the previous
  local library so undo can restore it (even though it is a replacement, not a
  diff).
- Undo (`#shot-undo`): pops the undo entry, pushes the current library onto
  redo with the same label, writes the restored list, clears `shotRenameId`,
  logs `已撤销镜头库操作「<label>」：恢复 N 个镜头（仅本机；可重做）`, re-renders
  and schedules auto-sync. Redo (`#shot-redo`) is symmetric and logs
  `已重做镜头库操作「<label>」：N 个镜头`. If the localStorage write fails the
  stacks are rolled back (`undo` re-pushes the entry / pops redo; `redo`
  re-pushes the entry / pops undo) and `shot-error` is shown.
- Both functions refuse while the sequence is playing (`镜头序列播放中；请先
  停止再撤销/重做镜头库。`); the buttons are also disabled while playing and when
  their stack is empty, with titles showing the remaining step count
  (`当前可撤销 N 步` / `当前可重做 N 步`, 仅本机镜头库 / 最多 50 步).
- Buttons live in the `.shot-scene-row` next to 写入场景 / 从场景载入.
- **Not** on the local stack: scene applies (写入场景, auto-sync, 跳转镜头/单步,
  F/frame-selected camera move) — those use the server undo stack; the local
  stack never changes the scene revision, camera or entities.

## 3. Interactions and semantics

- Auto-sync (when enabled) still fires after undo/redo through
  `scheduleShotAutoSync()`: the restored local library is written to the scene
  as an apply (revision +1) after the 150 ms debounce. The local stack and the
  server stack are separate; undoing the server apply does not rewind the local
  stack, and a later local undo may push again.
- 写入场景 / auto-sync snapshot the local list into the scene; undoing a local
  edit afterwards leaves the scene ahead (the sync note shows 不一致) until
  another write / 从场景载入.
- Undo/redo of 更新视角 restores the shot's recorded pose, not the live
  camera; it never moves the camera.
- A new local mutation after undo clears the redo stack (tested).
- Current-project rename does not reload the page: the shot key migrates
  (`migrateSceneShots`) and `renderCameraShotsSection` resets the local history
  for the new key. Reloading always clears the in-memory stacks while the local
  shots themselves persist.

## 4. Verification

- New real-Chrome `browser-shot-library-undo-e2e.mjs` (fresh orbit, **4145 /
  CDP 9385**): **17/17**:
  - fresh: `#shot-undo`/`#shot-redo` exist, disabled, titles mention
    `仅本机镜头库` + `最多 50 步`; 0 shots;
  - record shot 1 → undo enabled/redo disabled/rev 0; F moves camera (rev 1);
    record 近景 → 2 shots, rev stays 1;
  - undo record → 1 shot (镜头 1), redo enabled, localStorage 1, camera/rev
    unchanged, transcript `已撤销镜头库操作「记录镜头」：恢复 1 个镜头`;
    redo → 2 shots, redo disabled, transcript `已重做…「记录镜头」：2 个镜头`;
  - rename 近景→特写 undo/redo (UI + localStorage);
  - duration 1.5→1.2 undo/redo (localStorage + input value);
  - fade override 0.8 → undo removes `fade_s` (select 跟随全局) → redo 0.8;
  - 更新视角 shot 1 cam0→cam1 undo/redo (poses in localStorage), rev stays 1;
  - duplicate 3→2→3 with copy id restored on redo;
  - move shot 2 down: [id1,id2,copy]→[id1,copy,id2]→undo original→redo moved,
    list names follow;
  - delete copy 3→2→3→2, order preserved, copy restored then removed;
  - local undo/redo never touch the scene: revision still 1, camera cam1,
    entities identical to the post-F scene, sync note still 不一致;
  - reload (new-page marker): 2 local shots persist (镜头 1 with cam1 pose,
    特写 1.2 s / fade 0.8), history cleared (buttons disabled), rev 1;
  - after reload: record → 3, undo → 2 (undo disabled, redo enabled), record
    again → 3 (redo cleared, undo enabled, 3 in localStorage, rev 1);
  - no uncaught JS exceptions / console errors.
- Regressions: all 47 prior Studio real-Chrome E2Es (699 checks) green; total
  **48 E2Es / 716 checks**. Rust unchanged (Studio-only): **583 passed / 5
  ignored**; server 150; MCP 10. Node mock **332/332**.
- Screenshots: `docs/nx/screenshots/studio-shot-library-undo.png`,
  `studio-shot-library-redo.png`, `studio-shot-library-final.png`.

## 5. Limits / not implemented

- History is in-memory only: reload, reopening a project/scene or a key change
  clears it; it is not saved in localStorage/projects and not synced.
- Only local shot-library edits are undoable (9 operations above). 写入场景 /
  auto-sync / sequence jumps / camera moves are server applies (use the top
  undo/redo); lock/selection/rename-sheet UI state is not part of the history.
- No history panel, per-step jump, coalescing of rapid edits, or keyboard
  shortcut for shot-library undo/redo; every duration/fade change (including
  each `change` event) is its own step; max 50 steps (oldest dropped); each
  entry stores a full shot-list snapshot (≤24 shots, small), and undo/redo of
  `loadShotsFromScene` restores the previous local list.
- With auto-sync on, undo/redo immediately triggers an auto-sync apply
  (revision +1); the scene then matches the undone state, but the local and
  server stacks remain independent. After a manual 写入场景, a later local undo
  leaves the scene ahead until re-synced.
- Undo of 更新视角 only changes the shot pose; the live camera stays where it
  is. Undo of a deleted shot does not re-select it or restore a rename form.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
