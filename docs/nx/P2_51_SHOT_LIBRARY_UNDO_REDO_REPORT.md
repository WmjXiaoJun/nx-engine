# P2-51 Report — Local shot-library undo/redo (`#shot-undo` / `#shot-redo`)

- Date: 2026-12-29
- Baseline: P2-50 code `90f691a` / docs `94ce6a0` (Rust 583 / 5 ignored; server
  150; MCP 10; 47 Studio E2Es 699 checks; mock 332; CI run `52347774468` 5/5)
- Goal round 28/28 (final scheduled round). Closes the “镜头管理 undo” gap:
  local camera-shot-library operations (record, delete, rename, update view,
  duplicate, move, duration, fade override, load from scene) now push the
  previous library onto an in-memory per-scene undo stack; `#shot-undo` /
  `#shot-redo` in the shot scene row restore/reapply it (max 50 steps, redo
  cleared by a new local mutation). Scene applies (写入场景 / auto-sync /
  跳转镜头 / F camera move) stay on the server `SceneStore` undo stack.
- Studio only (`apps/studio/app.js` + new E2E); no server, scene or project
  schema change; no Rust change.

## 1. Result

![撤销「记录镜头」后：本机镜头库 1（镜头 1），场景 shots 0（不一致 1 处）；场景行出现「↶ 撤销 / ↷ 重做」，重做可用；场景 rev 仍为 1](screenshots/studio-shot-library-undo.png)

![重做「记录镜头」后：本机镜头库 2（镜头 1 + 近景），重做禁用；撤销仍可用](screenshots/studio-shot-library-redo.png)

![全部本机操作 + 撤销/重做后：镜头 1（已更新为 F 后的相机姿态，1.5 s）+ 特写（1.2 s / 跨淡 0.8 s）；上下标尺与行内控件一致](screenshots/studio-shot-library-final.png)

- State/helpers (`app.js`):
  - `state.shotUndo` / `state.shotRedo` (`{shots, label}`), `state.shotHistoryKey`,
    `SHOT_HISTORY_LIMIT = 50`.
  - `ensureShotHistoryKey()` resets both stacks when `sceneShotKey()` changes
    (called from `renderCameraShotsSection`, `recordShotHistory`, undo/redo).
  - `recordShotHistory(previous, label)` pushes the deep-cloned previous list
    after a successful `saveSceneShots`, caps at 50 and clears redo.
  - `undoShotLibrary()` / `redoShotLibrary()`: playback-guarded, snapshot the
    current list onto the opposite stack, roll back the stacks on localStorage
    failure, clear `shotRenameId`, log
    `已撤销镜头库操作「<label>」：恢复 N 个镜头（仅本机；可重做）` /
    `已重做镜头库操作「<label>」：N 个镜头`, re-render and schedule auto-sync.
- Recorded operations (labels): 记录镜头, 删除镜头, 重命名镜头, 更新视角, 复制镜头,
  移动镜头, 修改时长, 修改跨淡覆盖, 从场景载入 (only when the list changes).
  `loadShotsFromScene` stores the previous local list so undo restores it.
- UI: `#shot-undo` (`↶ 撤销`) and `#shot-redo` (`↷ 重做`) in `.shot-scene-row`;
  disabled while playing or when the stack is empty; titles include
  `仅本机镜头库`, `最多 50 步` and the remaining step count (`当前可撤销 N 步` /
  `当前可重做 N 步`).
- Semantics: local undo/redo never changes scene revision/camera/entities;
  undo of 更新视角 restores only the shot's recorded pose; a new local mutation
  after undo clears redo; reload clears the in-memory stacks while local shots
  persist; current-project rename resets history through the key change; with
  auto-sync on, undo/redo triggers the normal debounced sync apply.
- New E2E `browser-shot-library-undo-e2e.mjs` (fresh orbit, 4145 / CDP 9385):
  **17/17** — fresh disabled buttons/titles; record/F/record; undo+redo record
  (1↔2 shots, transcripts, camera/rev unchanged); rename, duration, fade,
  update view, duplicate, move, delete each undo/redo (localStorage + UI +
  transcript); scene revision 1 / camera cam1 / entities identical to post-F
  scene after all local history moves; reload (new-page marker) keeps 2 shots
  (镜头 1 cam1 pose, 特写 1.2 s / fade 0.8) with history cleared; after reload
  record→undo→record shows redo cleared; no JS/console errors.
- Regressions: 47 prior Studio E2Es (699 checks) green; total **48 E2Es / 716
  checks**. Rust unchanged (Studio-only): **583 passed / 0 failed / 5
  ignored**; server 150; MCP 10. Node mock **332/332**.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome shot library undo/redo E2E | **17/17** |
| Prior 47 Studio E2Es | 699 checks green (unchanged baseline) |
| **48 Studio real-Chrome E2Es total** | **716 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **583 passed / 0 failed / 5 ignored** (unchanged; Studio-only) |
| `nx_studio_server --lib` / `nx_mcp` | 150 / 10 |
| GitHub Actions `nx-ci` | run `52352678768` (commit `ceda807`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/shot-library-undo-e2e/` (result JSON,
`shot-library-undo.png`, `shot-library-redo.png`, `shot-library-final.png`).

## 3. Files changed

- `apps/studio/app.js`: `SHOT_HISTORY_LIMIT`; state `shotUndo`/`shotRedo`/
  `shotHistoryKey`; `ensureShotHistoryKey`, `recordShotHistory`,
  `undoShotLibrary`, `redoShotLibrary`; `recordShotHistory` calls in
  record/delete/rename/update-view/duplicate/move/duration/fade/load-from-scene;
  `#shot-undo`/`#shot-redo` buttons in `renderCameraShotsSection`.
- New E2E `crates/nx_studio_server/scripts/browser-shot-library-undo-e2e.mjs`.
- Docs/screenshots: RFC 0063, this report, README/USER_GUIDE/plan/demos README,
  P2-50 follow-up, P2_27 report + RFC 0039 follow-up;
  `studio-shot-library-{undo,redo,final}.png`.

## 4. Still NOT implemented (honest)

- The history is in-memory only: reload / reopening a project or scene / a key
  change clears it; not saved in localStorage/projects and not synced.
- Only the 9 local shot-library edits are undoable; 写入场景 / auto-sync /
  sequence jumps / camera moves are server applies (top undo/redo), and
  lock/selection/rename-form UI state is not history. No history panel,
  per-step jump, coalescing of rapid edits, or keyboard shortcut for shot-library
  undo/redo; every duration/fade `change` is a separate step; max 50 steps
  (oldest dropped); each entry snapshots the whole list (≤24 shots).
- With auto-sync on, undo/redo immediately triggers an auto-sync apply
  (revision +1); local and server stacks remain independent. After a manual
  写入场景, a later local undo leaves the scene ahead (sync note 不一致) until
  re-synced.
- Undo of 更新视角 only changes the shot pose (camera stays); undoing a delete
  does not re-select the shot or restore a rename form.
- First E2E run failed only on two test-side expectations (post-F scene
  entities vs initial; post-reload undo disabled after one undo), both fixed in
  the E2E; no product bug was found in this slice.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
