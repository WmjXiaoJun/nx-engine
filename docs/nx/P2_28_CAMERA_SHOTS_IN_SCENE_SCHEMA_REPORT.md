# P2-28 Report — Camera shots in the scene schema: `shots`, 写入场景/从场景载入, project persistence, open-at-rev-0 fix

> **Follow-up:** P2-33 adds an opt-in 自动同步 toggle + sync-status/diff note
> (local → scene `set shots` debounced auto apply); explicit 写入/载入 remain.
> The “explicit sync only” limitation is now opt-in auto-sync (still one-way,
> no merge). See `P2_33_CAMERA_SHOT_AUTOSYNC_REPORT.md` and RFC 0045.

> **Follow-up:** P2-29 adds a project autosave toggle (300 ms debounced save
> after apply/undo/redo, pref persisted); all 26 E2Es pass. See
> `P2_29_PROJECT_AUTOSAVE_REPORT.md` and RFC 0041.

- Date: 2026-12-20
- Baseline: P2-27 code `5ad8618` / docs `46f2e74` (Rust 573 / 5 ignored; server
  147; MCP 10; 24 Studio E2Es 384 checks; mock 332; CI run `50645120496` 5/5)
- Goal round 9/12. Continues from the known gap “camera shots are
  localStorage-only”: adds optional `shots` to the scene schema + apply schema,
  an explicit **写入场景** (`set shots`, one apply/undo) and **从场景载入**
  (localStorage only), so shots can travel inside saved project JSON and be
  restored in a fresh browser. Also fixes a discovered bug: opening a saved
  scene/project didn't reset `scene.revision` to 0.
- Server (`nx_scene`, `nx_commands`, `nx_studio_server`) + Studio.

## 1. Result

![写入场景: `场景 shots：2 个 · 本机镜头库：2 个`, 写入场景 / 从场景载入 row](screenshots/studio-shots-written-to-scene.png)

### Schema + apply

- `Scene.shots: Vec<CameraShot>` (default empty, omitted when empty; strict
  `SceneMirror` + `Default` + `From` updated).
- `CameraShot { id, name, camera_id, translation, rotation_euler_deg,
  duration_s (default 1.5) }`; validation: non-empty unique id, non-empty name,
  finite vectors, duration 0.2..=20; `camera_id` not required to exist.
- `SceneDiff.shots_changed`; renderer/pick/runtime ignore shots.
- `nx_commands`: `SchemaNode::Shots`/`CameraShot`, root `"shots" =>
  Defaulted([])`, child paths (`shots.N.*`) supported; root-fields hint includes
  `shots`. `set shots = [...]` creates/replaces the whole list.

### Studio sync + open fix

- Scene row (`#shot-scene-count`, `#shot-write-scene`, `#shot-load-scene`):
  - **写入场景**: `writeShotsToScene()` maps local shots → schema objects and
    sends one `set shots` apply (one revision, undoable, static render); log
    `已写入 N 个镜头到场景 shots（随保存项目 / Ctrl+S 落盘；apply 可 undo）`.
    Save As / Ctrl+S then writes `shots` into `projects/<name>.json`.
  - **从场景载入**: `loadShotsFromScene()` maps `scene.shots` into the local
    library via localStorage (no revision change); log; fills list/strip.
  - Explicit sync only: local edits after 写入场景 leave scene.shots stale
    until written again (not auto-synced).
- **Bug fix**: `open_scene_in_dir` now sets `scene.revision = 0` before
  `SceneStore::new`, so opening a project saved at revision N starts at rev 0
  as the docs/log already claimed. (Found by this E2E: project saved at rev 2
  reopened at rev 2.)
- New E2E `browser-scene-shots-persist-e2e.mjs`: **11/11**:
  - two local shots (广角 0.2 s, 近景 0.3 s) → 写入场景: rev +1, `scene.shots` 2
    with schema fields, exact local match, log + count + load enabled;
  - delete local shot 2 (scene still 2) → 从场景载入 restores both, rev
    unchanged, log;
  - Save As P writes `shots` (2 entries) into `projects/P.json`;
  - clear `localStorage['nx.studio.shots.v1']` + open P → reload rev 0, local 0 /
    scene 2 (load enabled, write disabled) → load 2 → poses/durations match,
    jump shot 1 changes camera (rev 1); no JS/console errors.

![Project saved with shots (status + project file has `shots`)](screenshots/studio-shots-scene-saved.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome scene shots persistence E2E | **11/11** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / shell / assets | 11 / 25 / 18 |
| Legacy / scene picker | 58 / 11 |
| **25 Studio real-Chrome E2Es total** | **395 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50647742768` (commit `9cbfe80`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/scene-shots-persist-e2e/` (result JSON + written/
saved screenshots). This E2E uses **4169 / CDP 9361**.

## 3. Files changed

- `crates/nx_scene/src/lib.rs`: `Scene.shots`, `CameraShot`,
  `default_shot_duration_s`, strict mirror/default/from, validation,
  `SceneDiff.shots_changed`.
- `crates/nx_commands/src/lib.rs`: `Shots`/`CameraShot` schema nodes,
  `default_shots`, Root field `shots`, descend/assign/array support, root hint.
- `crates/nx_studio_server/src/state.rs`: `open_scene_in_dir` resets
  `scene.revision = 0`.
- `apps/studio/app.js`: `sceneStoredShots`, `writeShotsToScene`,
  `loadShotsFromScene`; scene row (`#shot-scene-count`, `#shot-write-scene`,
  `#shot-load-scene`).
- `apps/studio/style.css`: `.shot-scene-row`.
- New E2E `crates/nx_studio_server/scripts/browser-scene-shots-persist-e2e.mjs`.
- Docs/screenshots: RFC 0040, this report, README/USER_GUIDE/plan/demos README,
  P2_27 follow-up; `studio-shots-written-to-scene.png`,
  `studio-shots-scene-saved.png`.

## 4. Still NOT implemented (honest)

- **Explicit sync only**: no auto-sync/dirty state for shots; local edits after
  写入场景 leave scene.shots stale until written again; no conflict/merge UI;
  local and scene libraries are separate copies; `camera_id` not existence-
  validated; no fov/near/far/aspect capture; management undo absent (except
  写入场景 apply can be undone); duplicates → multiple CURRENT; no multi-select/
  drag reorder/thumbnails.
- Playback still sequential apply+render+wait (no crossfade/easing/
  frame-accurate cuts/loop/pause/seek; durations exclude render latency).
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, autosave/recovery, project
  assets/thumbnails, persistent Jobs queue/log export; P2-2 legacy browser
  E2Es not re-run.
- Opening a scene resets the live revision to 0 but does not rewrite the saved
  file's stored revision until the next save.
