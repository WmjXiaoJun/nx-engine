# RFC 0023 — Shift+drag box selection, Move XY/XZ/YZ plane handles, uniform scale centre handle

- Status: implemented (P2-11, editor selection/handle completion slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide, **Transform gizmos → Handles / Snapping /
  Undo**, plus its note “Ctrl+Alt is always box select”
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0020 (handle tools), RFC 0022
  (multi-select/group transforms), P2_11 report.
- Server (`pick.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Box selection

Talos uses Ctrl+Alt+drag for box select. NX has no camera drag on plain left
drag (no viewport camera navigation yet), so this slice uses **Shift+drag on the
rendered image** for an additive marquee; **Shift+click without movement** falls
back to the existing additive pick. (Ctrl/Cmd-click additive pick is unchanged.)

### Server `POST /api/pick-box`

Strict body (`parse_pick_box_body`): `{x0, y0, x1, y1, time_s?}` — four finite
`0..=1` normalized image coordinates, optional `time_s` 0..=86400; no extra
keys. Response: `{hits: [ids...], tested, x0, y0, x1, y1, time_s}`.

`pick.rs::pick_box_scene` reuses the active-camera math (FOV/aspect, Euler YXZ,
time_s) and each drawn entity's **world-space AABB** (primitive bounds, or glTF
asset bounds × entity transform). For each entity it projects all 8 corners
(entities with any corner behind the camera are skipped) to normalized screen
coordinates and computes the projected AABB. Matching rule:

- the projected **AABB centre** must lie inside the marquee, and
- the projected AABB must not cover more than **55%** of the view.

The area guard keeps the large ground plane (14×14, projection covers the whole
view) from being caught by every rectangle. Entities whose origin/bounds centre
is inside the rectangle are included even if occluded by another object (bounds
based, like `pick_scene`); hidden entities and non-drawn camera/light entities
are skipped. Hits are sorted by id. Unit test covers hero+back cube, empty box,
hidden entity excluded.

### Studio

- State `viewportGizmo.boxDrag`; `startBoxDrag`, `updateBoxDrag`,
  `finishBoxDrag`, `viewportPickBox`, `#gizmo-box` rectangle inside
  `.viewport-interact` (orange dashed border, translucent fill).
- pointerdown: handle → drag; else if `shiftKey` → box drag (captures pointer);
  else normal pick. pointermove: updates rectangle once movement ≥5 px; pointerup:
  if not moved → additive pick, else POST `/api/pick-box` with the normalized
  rectangle. Esc/pointercancel/lostpointercapture hides the box without a write.
- Hits are **added** to the current ordered selection (Shift semantics); primary
  = last hit (sorted id), so the last hit becomes the pivot. Normal row click
  collapses to single. Message: `框选：命中 N 个实体（tested M）· 枢轴 = …`.
- Box rect coordinates are clamped to the image rect; a <0.002 normalized drag
  is ignored.

Known deviations: Shift+drag instead of Talos' Ctrl+Alt (no camera drag to
conflict with); occlusion-agnostic AABB centre rule, not per-pixel/ID-buffer.

## 2. Move plane handles

`updateViewportInteraction` now draws three small **plane squares** offset 30%
of the projected axis length along each pair, when tool = Move:
`#gizmo-plane-xy` (yellow), `#gizmo-plane-xz` (violet), `#gizmo-plane-yz` (cyan).
Handles store `{kind:'plane', plane, axes:[a,b], axisVecs, normal, x, y}` and
screen `data-hit-x/y`. Hit test: square within 9 px (centre-max metric), nearest
wins; axes (12 px) and rings still work.

- Press: plane through entity origin with `normal = cross(axisA, axisB)` (world
  or primary-local axes); intersect pointer ray → `startU/startV` by projecting
  onto the two axis vectors.
- Drag: new hit → Δu/Δv; snapping: world → pivot's two coordinates land on the
  0.1 m grid; local → Δu/Δv rounded to whole 0.1 m steps; Ctrl inverts.
- All selected targets get the same `u*Δu + v*Δv` translation (group-aware via
  `targets[]`); ghost markers follow; hint `移动 XY 平面 · ΔX … / ΔY …`.
- Commit = `set translation` per changed target in **one** ops batch / undo;
  Esc/pointercancel cancels. E2E: XY drag changes X & Y (both grid-aligned), Z
  unchanged, undo restores exact translation.

## 3. Uniform scale centre handle

Scale mode additionally draws `#gizmo-scale-uniform` — a 12×12 centre box at the
pivot. Because it overlaps the three scale axes at the origin, `gizmoHandleAt`
checks the uniform handle first (within 9 px) and returns it before axes.

- Press: records projected pivot centre and the screen up-right direction
  `(1/√2, −1/√2)`; `startProj = dot(pointer − centre, dir)`.
- Drag: `factor = 1 + (curProj − startProj)/90`; snapped to 0.25× steps (min
  0.25) or 0.01 unsnapped; Ctrl inverts.
- All selected targets: every scale component × factor; positions spread
  radially from pivot `t = pivot + (t0 − pivot)·factor`; rotations unchanged;
  pivot fixed. Ghost scale + markers update; hint `等比缩放 · ×… → …`.
- Commit = changed translations + scales in one ops batch / undo; E2E verifies
  all three axes share the same 0.25×-stepped ratio, translation unchanged, undo
  restores exact scale.

## 4. Verification

- New real-Chrome `browser-box-handles-e2e.mjs`: **11/11**:
  - `pick-box` API for hero+ice marquee returns hero_cube + ice_cube, ground
    excluded by area guard;
  - Shift+drag draws orange `#gizmo-box`; release additively selects hero+ice
    while camera remains selected → `3 selected`; box hides;
  - Move mode draws XY/XZ/YZ handles; XY drag changes X and Y on 0.1 m grid, Z
    unchanged; one undo restores exact translation;
  - Scale mode draws `#gizmo-scale-uniform`; drag changes all three axes by the
    same 0.25×-stepped factor, translation unchanged; undo restores exact scale;
  - no JS exceptions/console errors.
- Regressions: editor 13/13, transforms 15/15, multi-select 17/17, shell 25/25,
  assets+SIM 18/18, legacy 58/58, scene picker 11/11, mock 332/332.
- Rust: **570 passed / 0 failed / 5 ignored** (568 + 2: pick_box unit test,
  pick-box body parser); server **144**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-box-select.png`,
  `studio-editor-move-planes.png`, `studio-editor-uniform-scale.png`.

## 5. Honest gaps

- No camera orbit/pan/zoom, so Shift+drag is used for box select (Talos: Ctrl+Alt).
- Box select is bounds-centre + 55% area heuristic; not a per-pixel ID-buffer
  marquee; occluded entities may be selected if their AABB centre is inside;
  large ground planes are excluded by the area guard; **no lasso**, no replace
  marquee (Shift always adds), no box-select during a drag.
- Still no **Move centre/screen ring**, no **Rotate screen-ring drag test**
  (view ring is drawn; only Y-axis ring is E2E-tested), no hover highlight, no
  ring far-half occlusion, no right-button cancel.
- No surface/vertex snapping, no per-type snap toggles/value menus, no locks,
  prefabs, Alt+drag duplicate, centre-of-bounds pivot, hierarchy/parent-child.
- No viewport camera navigation, Sequencer, Workspace/projects, preferences/
  keymap, Jobs/Output Log, live 60 fps viewport/frame streaming.
- Group scale multiplies the same **named** local scale component on every target
  and spreads positions along the pivot's local axis (not each target's own axis).
