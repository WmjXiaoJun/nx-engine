# P2-20 Report — Camera shot bookmarks: record current camera, shot strip/list, jump (apply+undo), prev/next step, delete, localStorage persistence

> **Follow-up:** P2-21 adds the 输出 / 作业 drawer (audit log + run counters);
> all 18 E2Es pass. See `P2_21_OUTPUT_LOG_JOBS_PANEL_REPORT.md` and RFC 0033.

- Date: 2026-12-20
- Baseline: P2-19 code `4a5f717` / docs `3eddd74` (Rust 573 / 5 ignored; server
  147; MCP 10; 16 Studio E2Es 282 checks; mock 332; CI run `50608787026` 5/5)
- User direction: “请你继续实现”. This iteration begins the **camera shots**
  work: Sequencer now has a **相机镜头** section usable on any scene (including
  orbit, which has no animations) to record the active camera view, view a shot
  strip/list, jump to a shot with one apply + undo, step prev/next and delete.
  Shots are stored per scene in browser localStorage. **No durations/cuts/timed
  playback and not saved in the project file** — gaps listed honestly below.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Camera shots: two recorded views (镜头 1, 近景) with strip, list, CURRENT and 0 片段 · 2 镜头](screenshots/studio-camera-shots-two.png)

- **Sequencer works without animations now**: orbit scene shows the animations
  hint plus 相机镜头; meta `0 片段 · N 镜头`. Animation scenes append the shot
  section below the keyframe editor.
- **Record** (`#shot-record`): captures active camera (`camera.active === true`,
  else first camera) `cameraId`, `translation`, `rotation_euler_deg` into
  localStorage `nx.studio.shots.v1.scenes[<scene_summary.id>]`; optional name
  `#shot-name-input` (default `镜头 N`); max 24 shots; no scene change/no
  revision. Logs `已记录镜头「…」… 本机镜头库（不写场景、不增加 revision）`.
- **Shot strip / list**: `.shot-strip` markers numbered 1..N (CURRENT amber) +
  names; `.shot-item` rows with `target · property`-style camera id, pos/rot,
  CURRENT chip and delete. CURRENT is derived by comparing live active-camera
  transform (1e-3) with each shot, so it follows undo/reload.
- **Jump** (click list row or strip marker): one `applySceneOps` setting
  `entities.<camera>.transform.translation` + `rotation_euler_deg`; if that
  camera is not the single active camera, also toggles every camera entity's
  `camera.active`; one revision/undo; toast/log `已跳转镜头「…」… apply 可 undo`.
- **Prev/next** (`#shot-prev` / `#shot-next`): step to adjacent shot (wraps;
  single-shot error), based on the shot matching the live camera.
- **Delete** (`.shot-delete`): removes from localStorage/list only (no scene
  change, camera stays); deleting last shows empty hint and removes scene entry.
- **Persistence**: per browser profile, per scene key; reload keeps shots and
  jump still works; renaming the current project migrates the shot list to the
  new `projects/<name>.json` scene key (`migrateSceneShots`).

![After jumping to shot 1: CURRENT = 镜头 1](screenshots/studio-camera-shots-jumped.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome camera shots E2E (`browser-camera-shots-e2e.mjs`, fresh orbit) | **18/18** |
| Sequencer-lite / project management (re-run incl. shot-key migration) | 15 / 14 |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / shell | 15 / 17 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **17 Studio real-Chrome E2Es total** | **301 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50614997698` (commit `eddf658`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Camera shots E2E: empty state/meta; record default (localStorage + CURRENT, rev
unchanged); F frame-selected clears CURRENT; record `近景`; list jump → rev↑,
camera == shot 1, CURRENT, transcript; undo → shot 2 camera + CURRENT; strip
marker jump; `#shot-next`; delete shot 2 (localStorage 1, camera unchanged);
reload persistence + jump; delete last → empty/entry removed; no JS/console
errors. Artifacts: `out/studio/verify/camera-shots-e2e/` (result JSON +
empty/recorded/two/jumped screenshots).

## 3. Files changed

- `apps/studio/app.js`:
  - constants `SHOTS_STORAGE_KEY`, `CAMERA_SHOT_LIMIT`;
  - shot block before `renderSequencer`: `sceneShotKey`, `loadShotsStore`,
    `saveShotsStore`, `isValidCameraShot`, `loadSceneShots`, `saveSceneShots`,
    `migrateSceneShots`, `activeCameraEntity`, `cameraTransformOf`,
    `cameraShotMatchesCurrent`, `shotError`, `recordCameraShot`,
    `deleteCameraShot`, `jumpCameraShot`, `stepCameraShot`,
    `renderCameraShotsSection`;
  - `renderSequencer`: no-scene/no-animation branches build `.sequencer-root`
    and append the shot section; animation path appends it after the editor;
  - `submitProjectRename`: capture old scene key, migrate shots after
    refreshing the current project key.
- `apps/studio/style.css`: `.shot-section/.shot-head/.shot-toolbar/
  #shot-name-input/.shot-strip/.shot-strip-cell/.shot-marker/.shot-strip-name/
  .shot-list/.shot-item/.shot-jump` + CURRENT states.
- New E2E `crates/nx_studio_server/scripts/browser-camera-shots-e2e.mjs`.
- Docs/screenshots: RFC 0032, this report, README/USER_GUIDE/plan/demos README,
  P2_19 follow-up; `studio-camera-shots-{empty,two,jumped}.png`.

## 4. Still NOT implemented (honest)

- **Not a full camera track/cut sequencer**: shots have no duration/in/out,
  transitions, ordering UI, cut markers or timed playback; strip is index-based
  and “播放” is only manual prev/next (each jump is a full apply/render).
- Shots are **localStorage only**, not in the scene/project file; another
  browser/profile/export won't see them; moving project files outside Studio
  orphans them; record/delete are not undoable; no rename/reorder/duplicate/
  update-in-place; no thumbnails.
- Jump stores only translation/rotation; fov/near/far/aspect and other camera
  settings are not captured; deleted camera entity → error.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, Jobs/Output Log, live 60 fps viewport/frame streaming,
  autosave/recovery, clip/track management, F-curves, autokey, live animation
  evaluation; P2-2 legacy browser E2Es not re-run.
