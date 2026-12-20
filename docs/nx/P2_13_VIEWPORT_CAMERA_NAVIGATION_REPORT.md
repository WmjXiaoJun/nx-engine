# P2-13 Report — Viewport camera navigation (middle-drag orbit, Shift+middle pan, drag/wheel dolly) and Frame Selected (F)

> **Follow-up:** P2-14 adds Alt+drag duplicate, Ctrl+D group duplicate, two-step
> Delete group delete and the Move view-plane ring. Camera navigation is
> unchanged and regressions still pass. See
> `P2_14_ALT_DUPLICATE_GROUP_OPS_MOVE_VIEW_RING_REPORT.md` and RFC 0026.

- Date: 2026-12-20
- Baseline: P2-12 code `491bbfc` / docs `397975c` (Rust 570 / 5 ignored; server
  144; MCP 10; ergonomics E2E 15/15; box/handles 11/11; multi-select 17/17;
  shell 25/25; editor 13/13; transforms 15/15; assets 18/18; legacy 58/58;
  scene picker 11/11; mock 332; CI run `50594157844` 5/5)
- User direction: “好下一步开始 请你全部都完成了再和我汇报”. This iteration
  implements the next big editor gap from the remaining list: **viewport camera
  navigation + Frame Selected**. The PNG viewport cannot show a live preview, so
  navigation is explicitly **commit-on-release / re-render**, never claimed as
  real-time. Remaining gaps are listed honestly.
- Studio-only (`apps/studio/**`) + docs/tests.

## 1. Result

![Camera orbit result (After re-render)](screenshots/studio-camera-orbit.png)

| Input | Action |
|---|---|
| middle-drag on rendered image | **orbit** around selected primary entity's origin (else world origin) |
| Shift + middle-drag | **pan** in the view plane |
| Ctrl/Alt + middle-drag | **dolly** toward/away from pivot |
| mouse wheel over image | **dolly** (one apply per wheel event) |
| **F** / View → 聚焦选中实体 | **Frame Selected** using the active camera |
| right-click / Esc / pointercancel during nav | cancel, no write |

- Drag hints show live deltas and `松手后重渲染（PNG 视口，非实时）`. During a
  drag no request is sent; on release one `applySceneOps` writes camera
  translation (and rotation when changed), server re-renders, After image updates
  (~2.6–3.3 s orbit scene). Wheel applies per event and is ignored while busy.
- Camera is the scene's active camera entity; changes are ordinary CAS scene ops
  with Before/After/Diff and undo/redo. Undo restores exact camera T/R.
- Math: orbit `qΔ = qPitch(right)·qYaw(world Y)` → `T = pivot + qΔ(T−pivot)`,
  `R = euler(qΔ⊗R0)`, distance preserved; pan uses world-per-pixel from pivot
  distance + FOV; dolly scales `(T−pivot)` by `exp(dy·0.008)` (drag) or
  `exp(deltaY·0.0015)` (wheel), clamped 0.2–5; rotation unchanged for pan/dolly.
- **Frame Selected (F)**: keeps the current view direction, `distance =
  max(1.5, radius·4.0)`, positions the active camera at `pivot + dir·distance`,
  computes look-at Euler (`pitch=asin(fwd.y)`, `yaw=atan2(-fwd.x,-fwd.z)`), and
  applies translation + rotation. Hero_cube → 4.33 m. Factor 4.0 (not 2.6) is a
  deliberate workaround: the headless software render helper timed out (20 s) at
  a 2.81 m close-up; 4.33 m renders in ~2.6 s. Radius uses primitive half
  extents (plane/torus/capsule/cube/sphere/cylinder/cone matching `pick.rs`);
  models use conservative `[4,3,4]`.

![Frame Selected (F) on hero_cube](screenshots/studio-camera-frame-selected.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome camera E2E (`browser-camera-navigation-e2e.mjs`) | **14/14** |
| Editor ergonomics (snap/hover/right-click/locks) E2E | 15/15 |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **570 passed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 144 / 10 |
| GitHub Actions `nx-ci` | run `50595832221` (commit `90f239b`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Camera E2E covers: orbit changes T/R and preserves pivot distance (<0.02), drag
hint says 环绕相机 + non-live note, undo exact; Shift+middle pan changes T with
rotation exactly unchanged, undo; wheel up moves closer (<85% distance), rotation
unchanged, undo; right-click mid-orbit → revision 0 and camera unchanged;
F distance = heroRadius·4.0 = 4.3301 ±0.03 and look-at dot > 0.999, undo restores
exact T/R; no JS exceptions/console errors. Artifacts:
`out/studio/verify/camera-navigation-e2e/` (result JSON + orbit/pan/frame PNGs).

## 3. Files changed

- `apps/studio/app.js`:
  - `cameraNavPivot`, `cameraNavContext`, `startCameraDrag`, `updateCameraDrag`,
    `finishCameraDrag`, `cameraDollyAt`, `entityFrameRadius`,
    `frameSelectedEntity`;
  - `state.viewportGizmo.cameraDrag`;
  - pointerdown middle-button modes + guards, pointermove/up/cancel/lost capture,
    right-click/Esc/contextmenu cancel, wheel listener;
  - hint override during camera drag + `#gizmo-hint` navigation wording;
  - F key in `bindGizmoToolbar` keydown; View menu item 聚焦选中实体 +
    `runMenuAction` case.
- `apps/studio/style.css`: `.viewport-interact.is-camera-nav { cursor: grabbing }`.
- New E2E `crates/nx_studio_server/scripts/browser-camera-navigation-e2e.mjs`.
- Docs/screenshots: RFC 0025, this report, README/USER_GUIDE/plan/demos README,
  P2_12 follow-up; `studio-camera-orbit.png`,
  `studio-camera-frame-selected.png`.

## 4. Still NOT implemented (honest)

- **Viewport is still PNG — not a live 60 fps renderer**. Orbit/pan/dolly have no
  visual preview until release (one server apply + re-render, ~2.6–3.3 s);
  wheel applies per event. No frame streaming.
- Orbit pivots around the selected entity origin, not the cursor/screen centre;
  no zoom-to-cursor, pivot marker, collision/clipping, pitch clamp, orthographic
  views, trackpad/touch gestures or camera bookmarks.
- Camera changes are scene writes to the active camera (history/undo); no
  separate viewport camera or orbit overlay.
- Frame Selected uses an approximate radius (models `[4,3,4]`), factor 4.0 due
  to the close-up render timeout; no frame-all.
- Still missing: Alt+drag duplicate, Move centre/screen ring, far-half ring
  occlusion, surface/vertex snapping, hierarchy/parent-child, Sequencer/camera
  shots, Workspace/projects, preferences/keymap, Jobs/Output Log,
  open-by-path/save-as, skeletal animation/audio/UI; P2-2 legacy browser E2Es
  not re-run this iteration.
