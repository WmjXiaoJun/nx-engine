# RFC 0025 — Viewport camera navigation (orbit / pan / dolly) and Frame Selected (F)

- Status: implemented (P2-13; PNG viewport — commits and re-renders on release,
  no live preview)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — navigation, Frame Selected and camera
  movement (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0024 (P2-12), P2_13 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Controls

| Input | Action |
|---|---|
| **Middle-drag** on the rendered image | Orbit camera around the selected primary entity's origin (else world origin) |
| **Shift + middle-drag** | Pan camera in the view plane |
| **Ctrl/Alt + middle-drag** | Dolly toward/away from the pivot (screen-space vertical drag) |
| **Mouse wheel** over the image | Dolly toward/away from pivot (per wheel event) |
| **F** (when focus is not in an input/textarea/select) | Frame Selected: move the active camera to look at the selected entity |
| **View → 聚焦选中实体** | Same as F |
| Right-click / Esc / pointercancel / lostpointercapture while navigating | Cancel the navigation with no write |

The status hint shows the live delta during a drag and explicitly says
**“松手后重渲染（PNG 视口，非实时）”**. Nothing is sent to the server while
dragging; on release the accumulated camera translation/rotation is committed
through `applySceneOps` (one op for pan/dolly, one or two for orbit, two for F).
The server re-renders, so the After image updates after the request (about
2.6–3.3 s for the orbit showcase in local E2E). Wheel events commit one apply per
event (ignored while busy).

The camera is the scene's active camera entity; edits are ordinary scene ops
(scene CAS revision/generation, Before/After/Diff, undo/redo). Undo restores
the exact camera translation and Euler angles.

## 2. Math

State: `state.viewportGizmo.cameraDrag` holds `{mode, cameraId, originT,
originR, pivot, fovDeg, rect, startX, startY, newT, newR, hint}`. Helpers:
`cameraNavContext()` reads the active camera via `viewportCamera(scene)`;
`cameraNavPivot()` = selected primary origin (unless it is the camera, then
`[0,0,0]`). All quaternions use the existing YXZ Euler helpers (`qFromEulerYXZ`,
`qMul`, `qRotate`, `eulerYXZFromQuat`).

- **Orbit** (`dx,dy` screen px):
  `yaw = -dx·0.008 rad`, `pitch = -dy·0.006 rad`; `qYaw` about world Y;
  `qPitch` about `q0·[1,0,0]`; `qΔ = qPitch ⊗ qYaw`;
  `newT = pivot + qΔ·(T − pivot)`; `newR = euler(qΔ ⊗ q0)`.
  Distance to pivot is preserved; translation and rotation both change.
- **Pan**: `right = q0·[1,0,0]`, `up = q0·[0,1,0]`; world units per pixel
  `= 2·distance·tan(fov/2)/viewportHeight` with `distance = |T − pivot|`;
  `newT = T + right·(-dx·k) + up·(dy·k)`; rotation unchanged.
- **Dolly (drag)**: `factor = clamp(exp(dy·0.008), 0.2, 5)`;
  `newT = pivot + (T − pivot)·factor`; rotation unchanged.
- **Wheel**: `factor = clamp(exp(deltaY·0.0015), 0.2, 5)`; same formula. Wheel up
  (`deltaY < 0`) moves the camera closer to the pivot. Per-event apply.
- **Frame Selected (F)**: keep the current view direction
  `dir = normalize(T − pivot)`; `radius = || (halfExtent · |scale|) ||` with
  primitive half extents matching `pick.rs` (plane 0.5/0.01/0.5, torus
  0.5/0.15/0.5, capsule 0.25/0.5/0.25, cube/sphere/cylinder/cone 0.5; models use
  a conservative `[4,3,4]`); `distance = max(1.5, radius·4.0)`;
  `newT = pivot + dir·distance`; look-at Euler:
  `forward = normalize(pivot − newT)`, `pitch = asin(forward.y)`,
  `yaw = atan2(−forward.x, −forward.z)`, `roll = 0`; two ops (translation +
  rotation). For hero_cube (scale 1.25, cube) this gives 4.33 m.
  The factor is 4.0 rather than 2.6 because the headless software render helper
  hit its 20 s screenshot timeout at a 2.81 m close-up of the lit hero cube;
  4.33 m renders in ~2.6 s. This is documented as a renderer limitation, not
  hidden.
- **Commit**: `finishCameraDrag` builds `set translation` and (if changed)
  `set rotation_euler_deg` ops for `entities.<cameraId>.transform.*` and calls
  `applySceneOps` with a message `相机… · 松手后重渲染（PNG 视口，非实时）· apply 可 undo`.
  No selection change; `applySceneOps` keeps the current selection group.
- **Cancel**: right-button pointerdown, window capture `contextmenu`, Esc,
  pointercancel/lostpointercapture call `finishCameraDrag(true)` and write
  nothing. Middle drag takes pointer capture and ignores left-gizmo pointerdown
  while active; box/gizmo drags are not started during camera drag.

## 3. Verification

New real-Chrome `browser-camera-navigation-e2e.mjs`: **14/14**:

- middle-drag orbit changes T+R, distance to hero pivot preserved (<0.02), drag
  hint says 环绕相机 + non-live note; one undo restores exact T/R;
- Shift+middle pan changes T, rotation exactly unchanged; undo;
- wheel up (deltaY −240) moves closer (<85% of base distance), rotation unchanged;
  undo;
- right-click during orbit → revision 0, camera snapshot unchanged, no busy;
- F → camera distance = heroRadius·4.0 = 4.3301 ±0.03, forward·desired > 0.999,
  two-op apply; undo restores exact T/R;
- no JS exceptions / console errors.
- Assets: `out/studio/verify/camera-navigation-e2e/` (result JSON + orbit/pan/
  frame screenshots).

Regressions: ergonomics 15/15, editor 13/13, transforms 15/15, multi-select
17/17, box/handles 11/11, shell 25/25, assets+SIM 18/18, legacy 58/58, scene
picker 11/11, mock 332/332. Rust unchanged: 570 passed / 5 ignored; server 144;
MCP 10.

Screenshots: `docs/nx/screenshots/studio-camera-orbit.png`,
`studio-camera-frame-selected.png`.

## 4. Honest gaps

- **Not live**: the viewport stays a PNG; orbit/pan/dolly show only the hint
  until pointer release, then re-render (one server apply, ~2.6–3.3 s here);
  wheel applies per event. This is not Talos' real-time camera.
- Orbit uses the selected entity's origin, not the mouse cursor / screen centre;
  no zoom-to-cursor; no pivot marker; no camera collision/clipping; pitch is not
  clamped (gimbal edges possible); dolly can pass through geometry.
- Edits are scene writes to the active camera (visible in history/undo,
  persisted in scene state); no separate viewport camera vs scene camera, no
  orbit-camera overlay.
- Frame Selected uses an approximate radius (primitive half extents; models
  `[4,3,4]`) and factor 4.0 due to the close-up render timeout; no frame-all
  (Home) or focus-selected-and-children; F is ignored while typing in inputs.
- No trackpad/touch gestures, no orthographic views, no camera bookmarks or
  camera shots/Sequencer.
- Still missing: Alt+drag duplicate, Move centre/screen ring, far-half ring
  occlusion, surface/vertex snapping, hierarchy/parent-child, Sequencer,
  Workspace/projects, preferences/keymap, Jobs/Output Log, open-by-path/save-as,
  and a live 60 fps viewport/frame streaming.
