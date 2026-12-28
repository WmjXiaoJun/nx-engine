# RFC 0059 — Camera shot sequence crossfade: old-frame snapshot overlay over the new after.png

- Status: implemented (P2-47; Studio only)
- Date: 2026-12-28
- Related: P2-20 camera shot bookmarks, P2-27 shot timeline/sequence play, P2-37
  large viewport, P2-46 after.png snapshots; P2-47 report.
- Changes: `apps/studio/app.js`, `apps/studio/style.css`, new real-Chrome E2E.
  No server, scene or project schema change; no Rust change.
- **Follow-up (P2-48, RFC 0060):** each shot may carry an optional
  `shots[].fade_s` (0..2 s; 0 = hard cut; absent = this RFC's global
  `#shot-fade`) that overrides the transition duration when the sequence
  enters that shot. The "no per-shot transition override" note below is
  superseded for duration; easing/type and frame accuracy remain unimplemented.

## 1. Problem and constraint

"播放镜头序列" (`playCameraShotSequence`) walks the local shot list: for each
shot it applies the camera transform (`POST /api/apply`, one CAS revision) and
waits for the new `after.png`, then waits the shot duration. Every transition
was a hard cut. A Talos-like preview is expected to crossfade between shots,
but the engine still renders one still per apply (no frame-accurate blending
and no per-frame streaming). P2-47 therefore adds a **client-side snapshot
crossfade**: keep the previous viewport frame on top while the next shot is
applied and rendered, then fade it out over the loaded new image.

## 2. Preference and controls

- `state.shotCrossfade` defaults to **0.35 s**; storage key
  `nx.studio.shots.crossfade.v1` (localStorage, per browser). Loader treats a
  missing/blank/invalid value or out-of-range value as the 0.35 default;
  values are accepted in 0..2 s. (Initial implementation used
  `Number(getItem(...))`; `Number(null) === 0` silently turned the absent key
  into a 0 s hard cut. The E2E default check caught this; the loader now checks
  for null/blank before converting, and 0.35 is the fallback.)
- `#shot-fade` `<select>` in the 相机镜头 toolbar: options `0` 跨淡: 关,
  `0.2`, `0.35`, `0.8`, `1.2` (labels `跨淡 0.2s` …). Changing it clamps 0..2,
  writes localStorage and appends a system note (`跨淡：0.80 s（仅播放序列；每镜头
  仍 1 次 apply/渲染）` or `跨淡：关（硬切）`). The value is re-read from
  `state.shotCrossfade` on every drawer re-render. The preference is not part
  of project save and has no reset in the prefs modal.

## 3. Playback flow (per shot)

`playCameraShotSequence` still owns the token (`state.shotPlayToken`). For each
shot index:

1. `fadeMs = min(2000, max(0, Number(state.shotCrossfade) || 0) * 1000)`.
2. If `index > 0 && fadeMs >= 30`:
   - `captureShotFadeSnapshot()` draws the current `#viewport-image` into a
     canvas at its natural size (640×360 for static renders) and returns a PNG
     data URL (null if the image is not loaded/decodable);
   - `oldSrc` records the current `currentSrc`/`src`;
   - `showShotFadeOverlay(dataUrl)` appends
     `<div id="shot-fade-overlay" class="shot-fade-overlay"><img src="data:…"></div>`
     to `#viewport-stage`;
3. `jumpCameraShot(shot.id, { fromPlayback: true })` — the existing one-shot
   apply+render (camera translation/rotation + active camera, CAS, undoable).
   On failure or token mismatch the overlay is removed and the sequence stops.
4. If an overlay exists: `waitForShotImageSwap(oldSrc, token, 20000)` polls
   until `#viewport-image` has a different `currentSrc`/`src`, is complete and
   has `naturalWidth > 0` (or the token changed, or 20 s timeout). The old
   snapshot stays at opacity 1 over the viewport mean while. If the token
   changed the overlay is removed and the loop breaks.
5. `fadeShotOverlay(overlay, fadeMs)`: WAAPI
   `overlay.animate([{opacity:1},{opacity:0}], {duration: fadeMs, easing:
   'linear', fill: 'forwards'})`, awaited via `Promise.race(animation.finished,
   setTimeout(ms + 200))`, then the overlay is removed. Web Animations comes
   from Chrome; the fallback is a plain `setTimeout(ms)`.
6. Non-final shots then wait `shotDuration(shot)` (existing behavior). Because
   the swap wait + fade happen before that wait, a crossfade extends the
   sequence wall-clock time beyond the sum of shot durations.
7. `finally` (token still current): clear any overlay, append
   `镜头序列播放完成` / `镜头序列播放中止`, re-render.

Notes:
- The first shot never fades (there is no previous sequence frame); single
  list jumps, strip marker jumps, prev/next steps and undo/redo never fade,
  even with a non-zero preference.
- `fadeMs < 30` (including 0) is a hard cut: no snapshot, no overlay, no
  extra wait; the transition is exactly the previous apply+render path.
- `stopCameraShotPlayback()` increments the token, clears
  `state.shotPlayback`, immediately removes any overlay and appends
  `已停止镜头序列播放`. The in-flight apply is not cancelled (existing
  behavior); the sequence's token checks remove the overlay/break without
  appending a completion message.

## 4. Overlay and CSS

- `clearShotFadeOverlay()` removes every `#shot-fade-overlay`; it is called
  before creating a new overlay, on stop, on jump failure/token mismatch and
  in the sequence `finally`.
- CSS: `.shot-fade-overlay` is `position:absolute; inset:0; z-index:3;
  pointer-events:none; background:#0b0f14; overflow:hidden`; its `img` is
  `width/height:100%; object-fit:contain; display:block`. `#viewport-stage` is
  already `position:relative; isolation:isolate; overflow:hidden`, so the
  overlay is clipped to the stage and does not block viewport interaction
  (gizmo drag, wheel, picking) while fading.
- The snapshot is taken from the `<img>` pixels only. The overlay covers the
  rendered picture and lower stage chrome, but editor gizmos / selection rings
  with higher z-index and the drawer/controls stay above it; the snapshot does
  not include DOM gizmos, HUD, runtime preview frames or any editor chrome.
- Snapshot failure (image not ready, canvas error) silently falls back to a
  hard cut; no error is shown.

## 5. Verification

- New real-Chrome E2E `browser-camera-shot-crossfade-e2e.mjs` (fresh orbit,
  **4149 / CDP 9381**): **16/16**:
  - `#shot-fade` options/values/labels; default 0.35 with no stored key
    (regression check for the `Number(null) === 0` bug);
  - choosing 0.8 → localStorage + transcript note; survives reload;
  - list jumps with 0.8 set → no overlay (`MutationObserver` count 0);
  - sequence play at 0.8 s: overlay exists with a 640×360 data:image/png
    snapshot; snapshot pixel hash equals the pre-play viewport hash; overlay
    holds ≥0.98 opacity, passes through ≥2 intermediate opacities and drops
    below 0.35 before removal; the new viewport frame's hash differs from the
    snapshot before the fade ends; after completion overlay is removed, camera
    = shot 2, revision +2, image loaded with a different hash/src, `#shot-fade`
    still 0.8; transcript start + `镜头序列播放完成`;
  - 0 s → hard cut: observer count 0, no overlay node, camera = shot 2,
    revision +2, select still 0 after re-render, transcript `关（硬切）`;
  - 停止 while a crossfade is pending: overlay disappears, play re-enabled,
    transcript has `已停止镜头序列播放` with no later completion message;
  - no uncaught JS exceptions / console errors.
- Regressions: all 43 prior Studio real-Chrome E2Es (635 checks) unchanged and
  green; total **44 E2Es / 651 checks**. Node mock **332/332**. Rust unchanged
  this slice (no server change): **573 passed / 5 ignored**; server 147; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-shot-crossfade-toolbar.png`,
  `studio-shot-crossfade-mid.png` (blended frame at mid fade),
  `studio-shot-crossfade-done.png` (shot B after completion).

## 6. Limits / not implemented

- **Not frame-accurate**: the "old" frame is one static PNG snapshot taken
  immediately before the next apply, not a blend of per-frame renders; the
  fade runs after the new `after.png` has loaded (or the 20 s wait/stop), so
  the fade duration is not synchronized to render frames and a slow render
  leaves the old snapshot frozen at full opacity.
- **Sequence play only**: transitions into shots after the first; no fade for
  the first shot, single jumps/steps, undo/redo, or standalone apply; no
  per-shot transition override, no cut/fade/dissolve type or easing choice
  (linear only); duration is one global preference (UI presets 0–1.2 s, storage
  accepts 0–2 s, hard clamp 2 s; threshold 30 ms); no per-shot easing/timeline.
- **Snapshot scope**: only `#viewport-image` pixels; excludes editor gizmos,
  HUD, runtime preview frames, DOM/canvas overlays; full-size PNG data URL
  (memory cost, no compression scaling); no cross-browser verification beyond
  Chrome WAAPI; fallback is a hard cut.
- Preference is per-browser localStorage, not per project/scene/profile; no
  UI reset; not exported in projects.
- Stop clears the overlay immediately but does not cancel the in-flight apply
  (which can still add a revision and a `已跳转镜头` message); overlay removal
  is not an undoable edit; each shot remains one separate apply/undo step.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate shot crossfade/clip editing,
  Bezier F-curve editing/autokey/onion/clip blending, live animation
  evaluation, live 60 fps viewport/frame streaming; Profiler is client `api()`
  timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
