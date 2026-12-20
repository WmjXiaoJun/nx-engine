# RFC 0040 — Camera shots in the scene schema (`shots`) + write/load sync + open-at-rev-0 fix

- Status: implemented (P2-28, camera shots in scene/project JSON slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — camera shots / project persistence
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0032/0037/0039 (localStorage shots),
  RFC 0028 (projects), P2_28 report.
- Server (`nx_scene`, `nx_commands`, `nx_studio_server`) + Studio
  (`apps/studio/**`).

## 1. Scene schema (`nx_scene`)

- `Scene.shots: Vec<CameraShot>` — `#[serde(default, skip_serializing_if =
  "Vec::is_empty")]`, default `[]`; added to `SceneMirror` + `Default` +
  `From<SceneMirror>` (strict parser still rejects unknown fields).
- `CameraShot` (`#[serde(deny_unknown_fields)]`):
  ```json
  {"id":"shot-…","name":"广角","camera_id":"camera",
   "translation":[3.2,1.65,4.6],"rotation_euler_deg":[-4.0,34.8,0.0],"duration_s":0.2}
  ```
  Defaults: strings empty, vectors zero, `duration_s=1.5`.
- `Scene::validate` adds: non-empty unique `id`, non-empty `name`, finite
  `translation`/`rotation_euler_deg` components, `duration_s` finite in
  0.2..=20. `camera_id` is **not** required to reference an existing camera
  (snapshots may outlive a deleted camera; Studio reports missing cameras).
- `SceneDiff.shots_changed` (`skip_serializing_if = false`) tracks shot-list
  changes; renderer/runtime/pick ignore `shots` (metadata only).
- `nx_commands` apply schema:
  - `SchemaNode::Shots` (`Vec<CameraShot>`) and `CameraShot`; Root field
    `"shots" => Defaulted(default_shots = [])` — `set shots = [...]` creates/
    replaces the whole list; child paths (`shots.N`, `.name`, `.translation`,
    `.duration_s`, …) work through the normal descend/assign machinery;
  - root-fields error hint now includes `shots`.
- `open_scene_in_dir` (all scene/project opens) now resets
  `scene.revision = 0` before `SceneStore::new` — previously a project saved at
  revision N reopened with revision N even though the log/UI promised a new
  rev-0 session. This is a **bug fix**; existing tests passed because they only
  reopened rev-0 files. (The save file still stores its original revision, but
  a new session starts at 0.)

## 2. Studio: 写入场景 / 从场景载入 (explicit sync, not auto)

- Scene row under the shot toolbar: `#shot-scene-count` (`场景 shots：N 个 ·
  本机镜头库：M 个 …`), `#shot-write-scene` (写入场景; disabled if local shots
  empty / playing), `#shot-load-scene` (从场景载入; disabled if `scene.shots`
  empty / playing).
- `writeShotsToScene()`: maps local shots → `{id,name,camera_id,translation,
  rotation_euler_deg,duration_s}` and sends **one** `set shots = [...]` through
  `applySceneOps` (source edit; one revision, undoable; static render runs).
  Logs `已写入 N 个镜头到场景 shots（随保存项目 / Ctrl+S 落盘；apply 可
  undo）`; save-project / Ctrl+S then writes `shots` into `projects/<name>.json`.
- `loadShotsFromScene()`: maps `scene.shots` back to the local shape and
  overwrites the local library via `saveSceneShots` (localStorage only, **no
  scene revision**); log `已从场景 shots 载入 N 个镜头到本机镜头库…`.
- `sceneStoredShots()` maps `scene.shots` → `{id,name,cameraId,translation,
  rotation,duration_s}` and filters with `isValidCameraShot`.
- This is **explicit sync**: recording/renaming/updating/deleting/reordering
  locally still changes only localStorage until 写入场景 is clicked again;
  opening a project in a fresh browser keeps `scene.shots` in the file and the
  user clicks 从场景载入 to repopulate the local library.

## 3. Verification

- New real-Chrome `browser-scene-shots-persist-e2e.mjs` (fresh orbit,
  4169 / CDP 9361): **11/11**:
  - two local shots (`广角` 0.2 s, `近景` 0.3 s) → 写入场景: rev +1, `scene.shots`
    2 entries with schema fields, matches local (id/name/camera/pose/duration);
    log + `场景 shots：2 个` + load enabled;
  - delete shot 2 locally (scene still 2) → 从场景载入 restores both (0.2/0.3),
    rev unchanged, log;
  - Save As project P writes `shots` (2, names/durations) into
    `projects/P.json`;
  - clear `localStorage['nx.studio.shots.v1']`, open P → reload rev **0**,
    local 0 / scene 2 (`从场景载入` enabled, `写入场景` disabled) → load 2 →
    poses match scene, jump shot 1 changes camera (rev 1); no JS/console errors.
- Regressions: 25 Studio real-Chrome E2Es (**395 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, shell 25, assets 18, legacy 58, scene picker 11;
  mock 332.
- Rust full suite: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-shots-written-to-scene.png`,
  `studio-shots-scene-saved.png`.

## 4. Honest gaps

- **Explicit sync only**: local edits after 写入场景 leave scene.shots stale
  until written again; there is no dirty indicator for shots, no auto-sync on
  record/rename/update/delete/reorder, no conflict/merge UI; local library and
  scene library are separate copies.
- `camera_id` isn't validated to exist; no fov/near/far/aspect capture; shot
  management still has no undo (except 写入场景 apply itself can be undone);
  duplicates share pose → multiple CURRENT; no multi-select/drag reorder/
  thumbnails.
- Playback still sequential apply+render + waits (no crossfade/easing/
  frame-accurate cuts/loop/pause/seek; durations exclude render latency).
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, autosave/recovery, project
  assets/thumbnails, persistent Jobs queue/log export; P2-2 legacy browser
  E2Es not re-run. `open_scene_in_dir` now resets revision but does not rewrite
  the saved file until the next save.
