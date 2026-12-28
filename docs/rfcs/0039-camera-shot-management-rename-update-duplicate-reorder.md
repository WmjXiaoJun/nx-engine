# RFC 0039 — Camera shot management: inline rename, update from current view, duplicate, reorder

- Status: implemented (P2-27, camera shot management slice; still localStorage-only)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — camera shots/shots list management
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0032 (bookmarks), RFC 0037
  (durations/playback), P2_27 report.
- Studio-only (`apps/studio/**`); no server/schema change. Management operations
  edit the localStorage shot library only — **no scene revision / undo**.
- **Follow-up (P2-51, RFC 0063):** management operations (plus record/delete/
  duration/fade/load-from-scene) now have a **local** undo/redo
  (`#shot-undo`/`#shot-redo`, per-scene in-memory stack, max 50, redo cleared by
  a new local mutation); they still never change the scene revision or the
  server undo stack — the two histories are independent.

## 1. Actions (`.shot-actions` per `.shot-item`)

- **更新视角** (`.shot-update[data-shot-id]`): `updateCameraShotFromCurrent(id)`:
  reads active camera entity + `cameraTransformOf`; overwrites the shot's
  `cameraId`, `translation`, `rotation` (name/id/duration kept), saves
  localStorage, logs `已用当前视角更新镜头「…」：cam · pos […]（仅本机镜头库）`,
  re-renders; CURRENT updates because it compares the live camera. Errors if no
  active camera / write fails; guarded during playback.
- **重命名** (`.shot-rename[data-shot-id]`): `beginCameraShotRename(id)` → sets
  `state.shotRenameId`, clears error, renders and focuses/selects
  `#shot-rename-input` (prefilled). Inline `#shot-rename-form` (below the strip):
  `#shot-rename-input` (maxlength 32), `#shot-rename-save` (submit),
  `#shot-rename-cancel`. `renameCameraShot(id, value)` trims to 32; empty →
  `镜头名不能为空（1–32 字符）。` in `#shot-error`, form stays, storage
  unchanged; success saves, clears rename state, logs `已重命名镜头「old」→「new」
  （仅本机镜头库）`. Form auto-closes if the shot disappears or playback starts.
- **复制** (`.shot-duplicate[data-shot-id]`): `duplicateCameraShot(id)` clones
  pose/cameraId/duration/tags into a new id (`shot-…`, collision-checked), name
  `源名 副本` (sliced 32), inserts **immediately after** the source; cap 24;
  logs `已复制镜头「src」→「copy」（紧跟其后；仅本机镜头库）`. Duplicate shares
  the same pose so multiple rows can show CURRENT (CURRENT is pose-based).
- **↑ / ↓** (`.shot-move[data-shot-id][data-direction=up|down]`):
  `moveCameraShot(id, ±1)` swaps adjacent entries in the localStorage array;
  first ↑ / last ↓ disabled; logs `镜头「name」已上移/下移：第 i → j 位（仅本机
  镜头库；播放序列顺序随之改变）`; list, strip and **▶ playback order** follow
  the new array; reorder only local storage (no scene revision).
- All actions are disabled while a sequence is playing (`.is-playing`/playback
  guards in each function). Error messages go to `#shot-error`; manager buttons
  stay in `.shot-actions` with `.shot-duration`/删除 as siblings (row wraps).

## 2. Verification

- New real-Chrome `browser-camera-shot-management-e2e.mjs` (fresh orbit,
  4170 / CDP 9360): **12/12**:
  - record `镜头 1` + F frame + record `近景`; rev baseline 1;
  - rename shot 1 → `广角` (prefilled form, list/strip/localStorage, pose &
    duration unchanged, log); empty rename rejected (`镜头名不能为空`, form
    stays, name unchanged), cancel closes;
  - 更新视角 on shot 1 while camera is at `近景`: shot 1 pose == current camera,
    name 广角/duration kept, island CURRENT, log, rev unchanged;
  - 复制 shot 1 → `[广角, 广角 副本, 近景]`, new id, same pose/duration, log;
  - ↑ on 近景 → `[广角, 近景, 广角 副本]` in localStorage/list/strip, log
    `上移：第 3 → 2 位`; first ↑ / last ↓ disabled; rev unchanged;
  - reload: order/names/poses persist; no JS/console errors.
- Regressions: 24 Studio real-Chrome E2Es (**384 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, trash-purge 10,
  shot-management 12, shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-shot-management-done.png`.

## 3. Honest gaps

- Still **localStorage only**: shots/management are not written to the scene or
  project file, not synced/exported; no undo/redo for rename/update/duplicate/
  reorder/delete; no multi-select shots, sort-by-name, drag reorder, batch
  operations, search/filter, or thumbnails; duplicates share pose → multiple
  CURRENT chips; no fov/near/far/aspect capture.
- Playback remains sequential apply+render + waits (no crossfade/easing/
  frame-accurate cuts/loop/pause/seek; durations exclude render latency).
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera shots in schema, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  autosave/recovery, persistent Jobs queue/log export; P2-2 legacy browser E2Es
  not re-run.
