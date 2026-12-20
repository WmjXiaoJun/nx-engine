# RFC 0037 — Camera shot durations + ordered sequence playback (▶ / ⏹, localStorage)

- Status: implemented (P2-25, camera shot timeline slice; sequential apply+render, **not real-time cuts**)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — camera shots / sequence playback
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0032 (camera shot bookmarks),
  P2_25 report.
- Studio-only (`apps/studio/**`); no server/schema change. Shots remain in
  `localStorage['nx.studio.shots.v1']` (not in the project file).

## 1. Per-shot duration

- Shot item gains optional `duration_s` (seconds, clamped 0.2..20, rounded to
  0.1); `shotDuration(shot)` returns `CAMERA_SHOT_DEFAULT_DURATION = 1.5` for
  old/missing/invalid values. `recordCameraShot` writes `duration_s: 1.5`.
- Shot list row `.shot-item` gets `.shot-duration-wrap` → `input.shot-duration`
  (`data-shot-id`, min 0.2, max 20, step 0.1, `aria-label="镜头 N 时长（秒）"`).
  `change` → `updateCameraShotDuration(id, value)`: clamp, save localStorage,
  log `镜头「…」时长 → 0.2 s（仅本机镜头库）`, re-render. Shot strip shows
  `.shot-strip-duration` (`1.5 s`), marker title includes duration.

## 2. Sequence playback

- State `shotPlayback: {token, index, total, currentId} | null`,
  `shotPlayToken`. `playCameraShotSequence()`:
  1. requires shots; sums `shotDuration`; logs `开始播放镜头序列：N 个镜头 ·
     计划等待 X s（每镜头一次 apply + 渲染，非线性实时）`;
  2. for each shot index: sets `shotPlayback.currentId`, renders; awaits
     `jumpCameraShot(id, {fromPlayback:true})` (the existing one apply camera
     jump + re-render + undo); if not last, waits `duration_s*1000` ms;
  3. finally (same token): clears `shotPlayback`, logs `镜头序列播放完成` (or
     `镜头序列播放中止` on failed jump), re-renders.
  - Duration is the **wait after the shot's apply/render completes** before the
    next jump; the last shot is not followed by a trailing wait. Real cadence is
    therefore duration + render latency (not real-time, not 60 fps).
  - `stopCameraShotPlayback()`: increments token, clears state, logs
    `已停止镜头序列播放`, re-renders. The currently in-flight apply is not
    cancelled; after it returns the loop sees the token mismatch and does not
    jump again.
  - Guards while playing: `jumpCameraShot` rejects manual calls
    (`fromPlayback` bypass only for the loop), `stepCameraShot`/`record`/
    `delete` reject; UI disables name input, 记录, 上一/下一, markers, jumps,
    duration inputs, delete; `#shot-play` disabled, `#shot-stop` enabled.
  - Playing UI: `#shot-play-state` (`● 播放中：镜头 i/N 「name」 · 下一个镜头前
    等待 X s（每镜头 apply+渲染，非线性实时）`), `.shot-marker.is-playing` +
    `.shot-item.is-playing` + `PLAYING` chip; completion/stop clears them and
    resets buttons; CURRENT follows the camera as usual.

## 3. Verification

- New real-Chrome `browser-camera-shot-timeline-e2e.mjs` (fresh `orbit`):
  **11/11**:
  - two recorded shots default `duration_s=1.5` in localStorage/input/strip;
  - edit both to 0.2 → localStorage/input/strip, log 时长 → 0.2 s;
  - play: `播放中：镜头 1/2`, PLAYING markers, controls disabled/stop enabled;
    camera jumps shot 2 → shot 1 → shot 2 automatically, rev +2, finishes with
    `镜头序列播放完成` + `计划等待 0.4 s`; play enabled/stop disabled;
  - durations 2.0, play, after first jump click stop → `已停止…`, buttons
    reset, rev/camera unchanged after the remaining 2.6 s wait (no second jump);
  - duration 999 clamps to 20.0 in localStorage/input; no JS/console errors.
- Regressions: 22 Studio real-Chrome E2Es (**362 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new-project 11, camera-shot-timeline 11, shell 25,
  assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-shot-sequence-playing.png`,
  `studio-shot-sequence-complete.png`.

## 4. Honest gaps

- Still **localStorage only** (per browser profile; not in the project file,
  not synced/exported with projects); no camera fov/near/far/aspect capture,
  no rename/reorder/duplicate/update-in-place, no thumbnails, no share/export.
- Playback is a sequential loop of full apply+render camera jumps with waits —
  no crossfade/transition, no easing/interpolation, no true frame-accurate
  timeline, no loop mode, pause/resume, seek, playback speed, or progress bar;
  the strip stays index-even (not duration-proportional); stop does not cancel
  an in-flight apply; durations exclude render time.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, camera shots in the scene schema, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, no-purge trash, persistent Jobs queue/log export; P2-2 legacy
  browser E2Es not re-run.
