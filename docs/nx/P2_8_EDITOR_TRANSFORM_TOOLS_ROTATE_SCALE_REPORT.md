# P2-8 Report — Editor transform tools: Move + Rotate + Scale, World/Local, snapping, W/E/R/Q

> **Follow-up:** P2-9 adds the Digital Twin gallery chapter, Studio built-in
> scene picker (`/api/scenes`, `/api/open-scene`), pump_hall default selection
> and dense-scene Getting-started rule. Transform E2E still passes 15/15.
> See `P2_9_DIGITAL_TWIN_GALLERY_AND_SCENE_PICKER_REPORT.md` and RFC 0021.

- Date: 2026-12-20
- Baseline: P2-7 code `581bc0c` / docs `1cca877` (566 Rust passed / 5 ignored;
  shell E2E 25/25; editor E2E 13/13; assets+SIM 18/18; legacy 58/58; mock 332;
  CI run `50559066704` 5/5)
- Talos reference re-read (2026-12-20): guide section **Transform gizmos** —
  W/E/R tools, Q removes gizmo, axis/ring/box handles, world/local space, scale
  always local, grid 0.1 m / angle 10° / scale 0.25 defaults, Ctrl inverts
  snapping, one drag = one undo, Esc cancels. Full mapping in RFC 0020.
- This iteration is the natural next editor step after Move-only P2-6/P2-7:
  **Rotate + Scale + world/local + snapping + tool shortcuts + gizmo toolbar**.
  Studio-only (`apps/studio/**`); no server/API/Rust change.

## 1. Result

![Rotate gizmo: 3 axis rings + dashed view ring + toolstrip](screenshots/studio-editor-rotate-gizmo.png)

A new **gizmo toolstrip** in the viewport controls row:

```
选择 Q | 移动 W | 旋转 E | 缩放 R | 世界/局部 | 吸附 ON | 0.1 m · 10° · 0.25×
```

- **W / E / R / Q** shortcuts + buttons; shortcuts ignored while typing in an
  input/textarea/select/contenteditable. **X** toggles World/Local.
- Default tool remains **Move** for continuity with P2-6. **Q** = Select: marker
  remains, handles disappear, image picking still works.
- **Move** (P2-6 enhanced): arrows; world/local axes; 0.1 m grid snap; Ctrl
  temporarily inverts the snap toggle.
- **Rotate** (new): three rings (48-point projected circles, X red / Y green /
  Z blue) + a dashed screen **view ring**. Ring hit test by nearest polyline
  segment. Drag computes plane-angle delta; snapped to **10°**. World rotation
  `qDelta⊗q0`, local `q0⊗qDelta`, view ring about camera forward. Euler YXZ is
  converted back to `rotation_euler_deg`; ghost preview and live `Δ +30°` hint.
- **Scale** (new): axis lines with square handles; **always the entity's local
  axes**. Drag along the axis → factor relative to the projected 78 px gizmo
  length; snapped to **×0.25 steps** (min 0.25 snapped, 0.01 unsnapped);
  ghost preview and `×1.50 → 1.88` hint. Y/Z untouched on X-axis drag.
- **Snapping**: master **吸附 ON/OFF** toggle + readout; Ctrl inverts while
  dragging; fixed values 0.1 m / 10° / 0.25×.
- Every drop = **one ordinary apply** of `translation`, `rotation_euler_deg` or
  `scale` → normal Before/After/Diff, CAS, undo. Esc / pointercancel cancels
  without a write. Apply still seconds (full render), not live 60 fps.

![Scale gizmo: axis lines with square handles](screenshots/studio-editor-scale-gizmo.png)

![Move tool with the transform toolstrip](screenshots/studio-editor-transform-toolbar.png)

## 2. What changed

- `apps/studio/index.html`: toolstrip (`#gizmo-toolbar`) with Select/Move/
  Rotate/Scale buttons (keys shown), World/Local, snap toggle + readout.
- `apps/studio/app.js`:
  - state `gizmoTool` (`select|move|rotate|scale`), `gizmoSpace` (`world|local`),
    `gizmoSnap` (bool);
  - `qFromAxisAngle`, `eulerYXZFromQuat`, `normalizeDeg`, `ringBasis`,
    `gizmoSnapActive`; `syncGizmoToolbar`, `setGizmoTool`, `toggleGizmoSpace`,
    `toggleGizmoSnap`, `bindGizmoToolbar`;
  - rewrote `updateViewportInteraction`, `gizmoHandleAt`, `beginGizmoDrag`,
    `updateGizmoDrag`, `finishGizmoDrag` to draw/hit/drag Move arrows, Rotate
    rings+view ring, Scale square handles and commit the right transform field;
  - `renderEditorChrome` now syncs the toolstrip.
- `apps/studio/style.css`: P2-8 toolstrip / active / snap-on / kbd / readout styles.
- New E2E: `crates/nx_studio_server/scripts/browser-transforms-e2e.mjs`
  (**15 checks**).
- Screenshots: `studio-editor-transform-toolbar.png`,
  `studio-editor-rotate-gizmo.png`, `studio-editor-scale-gizmo.png`.
- No Rust, schema, API or MCP change.

## 3. Verification

| Check | Result |
|---|---|
| New real-Chrome transforms E2E | **15/15** (see below) |
| Editor picking / Move / eye E2E regression | **13/13** |
| Talos shell E2E regression | **25/25** |
| Assets + SIM E2E | **18/18** |
| Legacy Studio E2E | **58/58** |
| Node mock smoke | **332/332** |
| Rust 12-package suite | unchanged 566 passed / 5 ignored; server 140; MCP 10 |
| GitHub Actions `nx-ci` | run `50581406405` (commit `fe577be`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Transforms E2E covers: toolstrip button order + World + snap readout; World→Local
redraws X axis along entity rotation; X key toggles back; E activates Rotate and
draws 3 rings + view ring; R key ignored while a textarea is the event target; Q
hides axes/rings but keeps marker; Y-ring drag applies Y rotation via CAS with
10° snap and X/Z unchanged; UI undo restores exact Euler; R activates Scale;
local X handle drag applies 0.25× step factor, Y/Z unchanged; UI undo restores
exact scale; snap toggle switches to `吸附 OFF`/aria false and back; Move tool
restored; no JS exceptions / console errors.
Artifacts: `out/studio/verify/transforms-e2e/` (result JSON + 3 screenshots);
regressions under `out/studio/verify/{transforms-move-regress,transforms-shell,transforms-assets,transforms-legacy}/`.

## 4. Honest gaps

- **Single selection** still; no group transforms, pivot editing, bounds-centre
  pivot, uniform-scale centre handle, Move plane squares or Move screen ring.
- Rotate issues: no hover highlight, no far-half ring fade/occlusion, no
  right-button cancel (Esc/pointercancel only); sign follows ring basis/tangent.
- Scale is axis-only; no uniform centre box; no negative/flip scale.
- Snapping: one master toggle; fixed 0.1 m / 10° / 0.25× values; no per-type
  toggles/step menus, no surface/vertex snapping; Ctrl inverts at pointer time.
- No Alt+drag duplicate; no locks/prefabs; no multi-entity undo labels.
- Still SVG over a PNG viewport; apply is still a full re-render (seconds);
  no live 60 fps viewport and no follow-panel re-render.
- Shortcuts are fixed (not remappable), no shortcut overlay in Help.
- Earlier gaps remain: no viewport camera navigation, sequencer, workspace/
  projects, live frame streaming, full Talos menu/preferences/log surface.
