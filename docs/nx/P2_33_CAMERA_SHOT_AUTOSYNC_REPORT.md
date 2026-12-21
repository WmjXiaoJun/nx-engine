# P2-33 Report — Camera shot auto-sync + sync-status indicator

> **Follow-up:** P2-34 adds the 作业历史 / Jobs tab (localStorage client
> operation journal); all 31 E2Es pass. See `P2_34_JOBS_HISTORY_REPORT.md` and
> RFC 0046.

- Date: 2026-12-21
- Baseline: P2-32 code `94695a2` / docs `07d6d87` (Rust 573 / 5 ignored; server
  147; MCP 10; 29 Studio E2Es 438 checks; mock 332; CI run `50749434021` 5/5)
- Goal round 13/16. Closes the P2-28 `explicit sync only` gap: an opt-in
  **自动同步** toggle + `#shot-sync-note` status. When on, local shot mutations
  (record/rename/update-from-current/duplicate/reorder/delete/duration) debounce
  150 ms and send one `set shots` apply; pending mismatches sync when enabling.
  Default off; per-browser pref. Still one-way local→scene; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Shot scene row with ✓ 与场景 shots 一致 and checked 自动同步 toggle after auto-synced record](screenshots/studio-shot-autosync-synced.png)

- `#shot-autosync-toggle` 自动同步 in the shot scene row; pref
  `localStorage['nx.studio.shots.autosync.v1']` (`'1'`/`'0'`), default off;
  loaded in `init` (`loadShotAutoSyncPref`); `setShotAutoSync` stores pref/logs
  (`已开启镜头自动同步…` / `已关闭镜头自动同步…`) and syncs a pending mismatch
  when enabled.
- `#shot-sync-note` (`.is-synced`/`.is-dirty`): `✓ 与场景 shots 一致` or
  `● 本地与场景不一致（N 处差异）`; compares canonical `localShotsPayload`
  (id/name/camera_id/translation/rotation_euler_deg/duration_s), order matters.
- `scheduleShotAutoSync()` hooks after record/delete/duration/rename/
  updateFromCurrent/duplicate/move: 150 ms debounce → `autoSyncShotsNow()`
  (busy/pending → retry 250 ms; already matched → return) →
  `writeShotsToScene({auto:true})` = one `set shots` apply (one rev, undoable,
  rendered) with log `已自动同步 N 个镜头到场景 shots（自动同步开启；apply 可
  undo）`. Auto allows an empty payload: deleting all shots clears
  `scene.shots` (`已自动同步 0 个镜头…` + `清空场景 shots` log). Manual
  `writeShotsToScene()` still rejects an empty library and keeps its messages.
- Failure keeps the local library, shows `自动同步镜头失败…`, note stays dirty;
  retried on the next local mutation/toggle. No hook for jumps, playback, or
  从场景载入. Updated the shot header/empty hint text that previously claimed
  “不写入场景/项目”.
- New E2E `browser-shot-autosync-e2e.mjs` (4164 / CDP 9366): **13/13** —
  default off/synced; off record local-only + dirty 1 处差异; enable writes
  pending shot (rev 1, log 1 个, synced); record 2 → rev+1/log 2 个; rename,
  reorder, delete auto-applied to scene; reload keeps toggle on/1 local/广角 &
  synced; off → record stays local/dirty/rev unchanged; re-enable syncs pending
  (log 2 个); delete last shots → scene.shots cleared 0, local empty, note
  synced, log 0 个; no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome shot auto-sync E2E | **13/13** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **30 Studio real-Chrome E2Es total** | **451 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50752700411` (commit `1e478b1`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/shot-autosync-e2e/` (result JSON +
`shot-autosync-synced.png`).

## 3. Files changed

- `apps/studio/app.js`: state `shotAutoSync`/`shotAutoSyncTimer`;
  `SHOT_AUTOSYNC_STORAGE_KEY`; `loadShotAutoSyncPref` in `init`;
  `localShotsPayload`, `shotsMatchScene`, `shotDirtyCount`, `setShotAutoSync`,
  `scheduleShotAutoSync`, `autoSyncShotsNow`; `writeShotsToScene({auto})`
  supports empty auto payload and auto messages; hooks after seven shot
  mutations; `#shot-autosync-toggle` + `#shot-sync-note` in the scene row;
  updated header/empty helper text.
- `apps/studio/style.css`: `.shot-sync-note` (`.is-synced`/`.is-dirty`),
  `.shot-autosync-label`.
- New E2E `crates/nx_studio_server/scripts/browser-shot-autosync-e2e.mjs`.
- Docs/screenshot: RFC 0045, this report, README/USER_GUIDE/plan/demos README,
  P2_28 follow-up; `studio-shot-autosync-synced.png`.

## 4. Still NOT implemented (honest)

- Auto-sync is opt-in, **one-way** (local → scene), with no conflict detection/
  merge if scene.shots changed elsewhere; undo/redo of a shots apply does not
  rewrite the local library (mismatch shown, no auto reconcile until next local
  mutation/re-toggle); no auto-sync on opening a scene or after 从场景载入; no
  background retry after a failed auto apply; `shotDirtyCount` is positional
  (order matters), not semantic; overlapping mutations can still produce
  multiple applies; every auto sync adds revision/history; toggle pref is
  per-browser, not in the project; no management undo, fov/near/far capture,
  thumbnails, multi-select/drag reorder.
- Still missing: separate Undo History / Activity / Content / Library / Animator
  tabs from the reference UI; Profiler is client `api()` timings only (not 60
  fps GPU); Jobs remains viewer-only; hierarchy/parent-child, AABB pivot,
  vertex/edge snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, project assets/thumbnails,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
