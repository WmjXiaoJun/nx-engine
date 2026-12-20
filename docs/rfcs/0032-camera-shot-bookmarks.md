# RFC 0032 — Camera shot bookmarks: per-scene record / strip / jump / step / delete (localStorage)

- Status: implemented (P2-20, camera-shot slice; **localStorage bookmarks, not a cut-based camera track**)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — camera bookmarks / sequencer shots
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0030 (animation keyframe Sequencer),
  camera navigation (P2-13), P2_20 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Storage

- `localStorage['nx.studio.shots.v1']`:
  ```json
  {"version":1,"scenes":{"<scene_summary.id>":[{"id":"shot-…","name":"近景",
    "cameraId":"camera","translation":[2.35,1.44,3.44],
    "rotation":[-8.5,36.5,0.0],"createdAt":"…"}]}}
  ```
- Per scene key = `state.server.scene_summary.id` (fallback title, then
  `scene`). Per browser profile; **not written to the scene/project JSON**, does
  not add revision/history. Max 24 shots per scene, name 1..=32 chars (default
  `镜头 N`), validated on read (finite 3-vectors, id/name/cameraId).
- Renaming the currently open project migrates its shot list from the old
  scene key to the new `projects/<name>.json` key (`migrateSceneShots` called
  after `refreshStateQuiet` in `submitProjectRename`). Deleting/moving project
  files outside Studio leaves orphan shot entries (they are local only).

## 2. UI — Sequencer → 相机镜头

- The camera-shot section is rendered **on every scene**, including scenes
  without `animations` (orbit etc.): the no-clip branch still builds
  `.sequencer-root` with an animations hint + `renderCameraShotsSection()`;
  `#sequencer-meta` becomes `0 片段 · N 镜头`. Animation scenes append the
  section below the keyframe editor.
- Section (`section.shot-section[aria-label="相机镜头"]`):
  - hint: records the active camera's translation/rotation; jump is one apply;
    localStorage only;
  - toolbar: `#shot-name-input` (optional name, Enter records), `#shot-record`
    (`＋ 记录当前视角`), `#shot-prev` (`⏮ 上一镜头`), `#shot-next`
    (`下一镜头 ⏭`), error `#shot-error`;
  - empty: `#shot-empty`;
  - **shot strip** `.shot-strip` → `.shot-strip-cell` with
    `.shot-marker[data-shot-id]` (1-based number, CURRENT highlighted) + name;
  - **shot list** `.shot-item[data-shot-id]` (`.is-current`, `.shot-jump`
    button with name + camera id + pos/rot, `CURRENT` chip, `.shot-delete`).
- **Record** (`recordCameraShot`): resolves the active camera entity
  (`activeCameraEntity`: `camera.active === true`, else first camera), takes
  `transform.translation` / `rotation_euler_deg`, pushes a shot, saves
  localStorage, logs `已记录镜头「…」… 本机镜头库（不写场景、不增加 revision）`,
  re-renders. No camera change / no revision.
- **CURRENT** is computed by comparing each shot's cameraId + translation +
  rotation (1e-3) with the current active camera transform, so it also follows
  undo/redo/reload without extra state.
- **Jump** (`jumpCameraShot`): validates shot + camera entity; sends one
  `applySceneOps` with
  `set entities.<camera>.transform.translation` and
  `.rotation_euler_deg`; if the shot's camera is not the single active camera,
  sets every camera entity's `camera.active` accordingly (switch camera). One
  revision, one undo, message
  `已跳转镜头「…」：camera · pos […] · apply 可 undo`; errors in `#shot-error`.
- **Prev/next** (`stepCameraShot`): finds the shot matching the live camera
  (or first/last when none matches), wraps around the list (single shot →
  error), calls jump. This is a **step-through preview**, not timed playback.
- **Delete** (`deleteCameraShot`): removes the shot from localStorage + list
  (no scene change, no undo; camera stays where it is); deleting the last shot
  removes the scene entry and shows the empty hint.

## 3. Verification

- New real-Chrome `browser-camera-shots-e2e.mjs` (fresh `orbit-showcase`,
  **no animations**): **18/18**:
  - Sequencer shows `0 片段 · 0 镜头` + camera-shot empty state;
  - record default → `镜头 1`, localStorage 1 (camera id + authored
    translation/rotation), CURRENT, revision unchanged;
  - `F` frame-selected moves camera → CURRENT clears; record `近景` → 2 shots in
    strip/list + localStorage, shot 2 CURRENT;
  - list jump shot 1 → revision increases, camera == shot 1, CURRENT, transcript
    `已跳转镜头「镜头 1」` + apply undo hint; undo → shot 2 camera, CURRENT shot 2;
  - strip marker jump → shot 1; `#shot-next` → shot 2;
  - delete shot 2 (UI/localStorage 1; camera stays on shot 2 view → no CURRENT);
  - reload → shot 1 persists; marker jump still works; delete last → empty hint
    and scene entry removed; no JS/console errors.
- Regressions: 17 Studio real-Chrome E2Es (**301 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14 (incl. shot-key rename migration), camera-shots 18, shell 25, assets 18, legacy 58,
  scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-camera-shots-empty.png`,
  `studio-camera-shots-two.png`, `studio-camera-shots-jumped.png`.

## 4. Honest gaps

- Not a full camera **track/cut sequencer**: shots have no duration, in/out
  times, transitions, ordering UI, cut markers, or timed playback; strip is
  evenly spaced by index, not time.
- Shots live in browser localStorage, **not in the saved scene/project**:
  another browser/profile/export won't see them; project file moves outside
  Studio orphan them; not synced with undo/redo (record/delete are not scene
  edits); no duplicate/rename/reorder/update-in-place; no thumbnail previews
  (only pos/rot text).
- Jump writes the whole camera transform with one apply and can switch
  `camera.active`, but does not record fov/near/far/aspect or other camera
  settings; if the referenced camera entity is deleted, the shot errors.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, Jobs/Output Log, live 60 fps viewport/frame streaming,
  autosave/recovery, clip/track management, F-curves, autokey, live animation
  evaluation; P2-2 legacy browser E2Es not re-run.
