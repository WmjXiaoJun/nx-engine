# P2-25 Report — Camera shot timeline: per-shot durations + ▶ sequence playback / ⏹ stop

> **Follow-up:** P2-26 adds trash permanent delete / empty trash (two-step,
> irreversible); all 23 E2Es pass. See `P2_26_TRASH_PURGE_AND_EMPTY_REPORT.md`
> and RFC 0038.

- Date: 2026-12-20
- Baseline: P2-24 code `2ab7e0e` / docs `ba4a215` (Rust 573 / 5 ignored; server
  147; MCP 10; 21 Studio E2Es 351 checks; mock 332; CI run `50621842770` 5/5)
- This round extends camera shot bookmarks into a **timed shot timeline**:
  per-shot `duration_s` (default 1.5 s, editable 0.2–20, clamped), **▶ 播放镜头
  序列** (ordered camera jumps, waits each shot's duration after its apply/
  render, disables editing, status/PLAYING), **⏹ 停止** (no next jump). Still
  localStorage-only and **not real-time/frame-accurate cuts**; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Camera shot sequence playing: 播放中：镜头 1/2, PLAYING markers, duration inputs, controls disabled](screenshots/studio-shot-sequence-playing.png)

- **Duration**: new/old shots default `duration_s=1.5` (`shotDuration` clamps
  0.2..20, 0.1 steps); `.shot-duration` input in each `.shot-item`; `change` →
  `updateCameraShotDuration` persists localStorage, logs `镜头「…」时长 → 0.2 s`,
  re-renders; `.shot-strip-duration` shows `1.5 s`; marker title includes it.
- **Play** (`#shot-play`): `playCameraShotSequence()` logs
  `开始播放镜头序列：N 个镜头 · 计划等待 X s（每镜头一次 apply + 渲染，非线性
  实时）`, loops shots in order calling `jumpCameraShot(id, {fromPlayback:true})`
  (one apply each, undoable), waits `duration_s*1000` ms after each non-last
  apply, then logs `镜头序列播放完成` and clears state.
- **Playing UI**: `#shot-play-state` `● 播放中：镜头 i/N 「name」 · 下一个镜头前
  等待 X s…`; `.shot-marker/.shot-item.is-playing` + `PLAYING` chip; record/
  name/prev/next/markers/jumps/duration/delete disabled; `#shot-play` disabled,
  `#shot-stop` enabled; after finish/stop all reset and CURRENT follows camera.
- **Stop** (`#shot-stop`): token increment + state clear + log `已停止镜头序列
  播放`; the in-flight apply isn't cancelled, but the loop sees token mismatch
  and never starts the next jump.
- New E2E `browser-camera-shot-timeline-e2e.mjs`: **11/11** — default 1.5 s;
  edit both 0.2 s; play 2 shots → camera shot 2→1→2, rev +2, 播放中/PLAYING/
  disabled controls, `计划等待 0.4 s`, completion + CURRENT shot 2; durations
  2.0 → play, after first jump stop → `已停止`, no second jump during remaining
  wait; 999 clamps to 20.0; no JS/console errors.

![Sequence complete: CURRENT = 近景, play enabled, stop disabled](screenshots/studio-shot-sequence-complete.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome camera shot timeline E2E | **11/11** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **22 Studio real-Chrome E2Es total** | **362 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50623627617` (commit `f70b26b`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/camera-shot-timeline-e2e/` (result JSON + playing/
complete screenshots). Note: port `4173` was occupied on this machine, so this
E2E uses **4172 / CDP 9358**; all other suites unchanged.

## 3. Files changed

- `apps/studio/app.js`: constants `CAMERA_SHOT_DEFAULT_DURATION=1.5`,
  `CAMERA_SHOT_MIN_DURATION=0.2`, `CAMERA_SHOT_MAX_DURATION=20`; state
  `shotPlayback`/`shotPlayToken`; `shotDuration`; record adds duration;
  delete/step/record guards; `jumpCameraShot(id,{fromPlayback})`;
  `updateCameraShotDuration`, `stopCameraShotPlayback`,
  `playCameraShotSequence`; shot section playing UI, play/stop buttons,
  duration inputs, strip duration, PLAYING chips, disabled controls.
- `apps/studio/style.css`: `.shot-strip-duration`, `.shot-duration-wrap`,
  `.shot-duration`, `.shot-play-state`, `.is-playing` states.
- New E2E `crates/nx_studio_server/scripts/browser-camera-shot-timeline-e2e.mjs`.
- Docs/screenshots: RFC 0037, this report, README/USER_GUIDE/plan/demos README,
  P2_24 follow-up; `studio-shot-sequence-{playing,complete}.png`.

## 4. Still NOT implemented (honest)

- Shots still **localStorage only** (not in project JSON, not synced/exported);
  no fov/near/far/aspect capture, rename/reorder/duplicate/update-in-place,
  thumbnails; no duration-proportional timeline strip.
- Playback is a sequential apply+render loop with waits: no crossfade/
  transition/easing/interpolation, frame-accurate cuts, loop, pause/resume,
  seek/speed/progress; durations exclude render latency; stop cannot abort an
  in-flight apply; no keyboard control.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera shots in scene schema, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, no-purge trash, persistent Jobs queue/log export; P2-2 legacy
  browser E2Es not re-run.
