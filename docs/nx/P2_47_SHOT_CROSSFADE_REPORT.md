# P2-47 Report — Camera shot sequence crossfade: old-frame snapshot overlay over the new after.png

> **Follow-up:** P2-48 adds a per-shot crossfade override (`shots[].fade_s`,
> 0..2 s; 0 = hard cut; absent = follow the global `#shot-fade` preference) with
> scene schema validation, a per-row 跨淡 select and write/load/auto-sync
> round-trip; all 45 E2Es / 666 checks pass. See
> `P2_48_SHOT_FADE_OVERRIDE_REPORT.md` and RFC 0060.

- Date: 2026-12-28
- Baseline: P2-46 code `e616f65` / docs `b70aee6` (Rust 573 / 5 ignored; server
  147; MCP 10; 43 Studio E2Es 635 checks; mock 332; CI run `52326330333` 5/5)
- Goal round 24/28. Closes the “camera shot sequence crossfade” gap (partially:
  client-side old-frame snapshot overlay): sequence playback now overlays the
  previous viewport frame on `#viewport-stage`, applies the next shot, waits
  for the new `after.png`, fades the old frame out over the configured duration
  (default 0.35 s; 0 = hard cut), and the preference persists in localStorage.
  Single jumps/steps and undo/redo stay instant cuts.
- Studio only (`apps/studio/**` + new E2E); no server, scene or project schema
  change; no Rust change.

## 1. Result

![镜头序列跨淡中：旧帧快照以约半透明覆盖在新 after.png 上（播放中 镜头 2/2「跨淡 B」，工具栏 跨淡 0.8s）](screenshots/studio-shot-crossfade-mid.png)

![跨淡完成：遮罩移除，视口为镜头 B，rev 4，CURRENT = 跨淡 B，工具栏仍为 跨淡 0.8s](screenshots/studio-shot-crossfade-done.png)

![相机镜头工具栏新增 #shot-fade 跨淡选择（0/0.2/0.35/0.8/1.2 s）](screenshots/studio-shot-crossfade-toolbar.png)

- Preference:
  - `state.shotCrossfade` default 0.35 s; localStorage
    `nx.studio.shots.crossfade.v1`; loader falls back to 0.35 when the key is
    absent/blank/invalid or outside 0..2 s (fixed a `Number(null) === 0` bug
    that made the absent key mean 0 s / hard cut, caught by the first E2E run).
  - `#shot-fade` select in the 相机镜头 toolbar: `0` 跨淡: 关, `0.2`, `0.35`,
    `0.8`, `1.2`; change clamps 0..2, saves, appends transcript note
    (`跨淡：0.80 s（仅播放序列；每镜头仍 1 次 apply/渲染）` / `跨淡：关（硬切）`);
    value re-read from state on every drawer re-render; persisted across reload.
- Sequence playback (`playCameraShotSequence`):
  - For every shot after the first when `fadeMs >= 30`: capture the current
    `#viewport-image` into a canvas → PNG data URL;
    `#shot-fade-overlay.shot-fade-overlay` (with `<img>`) appended to
    `#viewport-stage`; then the existing `jumpCameraShot` (one CAS apply+camera
    render); `waitForShotImageSwap(oldSrc, token, 20000)` holds the snapshot at
    opacity 1 until the new `after.png` has a changed `src`/`currentSrc` and is
    complete; WAAPI fades the overlay `opacity 1 → 0` linearly over `fadeMs`
    then removes it; the shot-duration wait follows.
  - 0 s (or < 30 ms) skips snapshot/overlay/wait entirely → original hard cut;
    first shot never fades; single jumps/steps/undo keep their instant behavior
    even with 0.8 s configured.
  - `fadeMs = min(2000, max(0, Number(state.shotCrossfade) || 0) * 1000)`.
  - Stop: `stopCameraShotPlayback` immediately `clearShotFadeOverlay()`; token
    checks in the loop remove the overlay and break without a completion
    message; the in-flight apply still finishes (existing behavior).
- CSS: `.shot-fade-overlay` absolute inset 0, z-index 3, pointer-events none,
  dark background, overflow hidden; `img` 100% × 100% `object-fit: contain`.
  The stage already has `position: relative; isolation: isolate; overflow:
  hidden`; viewport remains interactive during the fade.
- New E2E `browser-camera-shot-crossfade-e2e.mjs` (fresh orbit, 4149 / CDP
  9381): **16/16** — options/default 0.35; 0.8 persist + reload; list jumps
  create no overlay; overlay 640×360 PNG hash = old viewport hash; overlay full
  opacity → ≥2 intermediate opacities → below 0.35; new frame loaded under the
  fade with a different hash; completion camera = shot 2, revision +2, final
  frame different, fade select still 0.8, transcript start/completion; 0 s hard
  cut with observer count 0; stop mid-crossfade clears overlay/re-enables
  play/no completion after stop; no JS/console errors.
- Regressions: 43 prior Studio real-Chrome E2Es (635 checks) green; total
  **44 E2Es / 651 checks**; mock **332/332**; Rust unchanged (no server change)
  **573 passed / 5 ignored**; server 147; MCP 10.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome camera shot crossfade E2E | **16/16** |
| Prior 43 Studio E2Es | 635 checks green (unchanged) |
| **44 Studio real-Chrome E2Es total** | **651 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** (unchanged; no server edit) |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `52331499723` (commit `2860504`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/camera-shot-crossfade-e2e/` (result JSON,
`shot-crossfade-toolbar.png`, `shot-crossfade-overlay.png`,
`shot-crossfade-mid.png`, `shot-crossfade-done.png`, retained sample timeline).

## 3. Files changed

- `apps/studio/app.js`: `state.shotCrossfade` (0.35) +
  `SHOT_CROSSFADE_STORAGE_KEY`; `loadShotCrossfadePref` (null/blank-safe default)
  + `saveShotCrossfadePref` + init load; `#shot-fade` select + change handler in
  `renderCameraShotsSection`; `captureShotFadeSnapshot`, `showShotFadeOverlay`,
  `clearShotFadeOverlay`, `waitForShotImageSwap`, `fadeShotOverlay`;
  `playCameraShotSequence` snapshot/wait/fade integration;
  `stopCameraShotPlayback` overlay clear.
- `apps/studio/style.css`: `.shot-fade-overlay` + `.shot-fade-overlay img`.
- New E2E `crates/nx_studio_server/scripts/browser-camera-shot-crossfade-e2e.mjs`.
- Docs/screenshots: RFC 0059, this report, README/USER_GUIDE/plan/demos README,
  P2_46 follow-up; `studio-shot-crossfade-{toolbar,mid,done}.png`.

## 4. Still NOT implemented (honest)

- **Not frame-accurate**: the old frame is a single static 640×360 PNG snapshot
  taken immediately before the next apply; the fade starts only after the new
  `after.png` has loaded (or the 20 s wait/stop), so the duration is not tied to
  render frames; a slow render leaves the old snapshot frozen at full opacity.
- Sequence play transitions after the first shot only; no fade for the first
  shot, list/strip jumps, prev/next, undo/redo or standalone apply; no per-shot
  transition override, no cut/dissolve type or easing choice (linear only); one
  global duration preference (UI 0–1.2 s presets, storage 0–2 s, 2 s clamp,
  30 ms threshold); no transition timeline/keyframes.
- Snapshot covers only viewport image pixels, not DOM gizmos/HUD/runtime
  preview frames/editor chrome; gizmos with higher z-index remain above the
  fading picture; full-size PNG data URL (no scaled/compressed snapshot); no
  non-Chrome verification of WAAPI (fallback path is a plain timeout, still
  removing the overlay); snapshot failure silently hard-cuts.
- Preference is per-browser localStorage, not per project/scene, with no UI
  reset and no project export; crossfade is not undoable; each shot remains one
  apply/undo step; sequence wall-clock length grows by render-swap waits and
  fade durations; stop clears the overlay immediately but does not cancel the
  in-flight apply (a `已跳转镜头` message/revision may still arrive).
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
