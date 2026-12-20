# RFC 0020 — Transform tools: Rotate, Scale, World/Local, snapping and W/E/R/Q

- Status: implemented (P2-8, editor transform-tool depth)
- Date: 2026-12-20
- Reference read directly: Talos Engine 0.8.3 editor guide,
  <https://docs.talosengine.ai/0.8/guides/editor.md> → **Transform gizmos**
  (local copy `out/talos-ref/editor.md`). Related: RFC 0018 (picking + Move),
  RFC 0019 (Talos shell), P2_8 report.

## 1. What the Talos guide specifies, and what NX adopts

| Talos reference | NX P2-8 |
|---|---|
| **W, E, R** (or toolbar) put a gizmo on the selection; **Q** takes it away. Move has axes; Rotate has three rings + screen ring; Scale has axis lines with boxes (plus uniform centre). X red, Y green, Z blue; hovered/dragged handle yellow. | Viewport toolstrip: **选择 Q · 移动 W · 旋转 E · 缩放 R**; W/E/R/Q handled at window keydown, ignored while an input/textarea/select/contenteditable is focused. Q keeps the selection marker but removes all handles; clicking the image still picks. Move = 3 arrow axes; Rotate = 3 ring paths + dashed screen ring; Scale = 3 axis lines with square handles. Axis colours red/green/blue; dragged handle turns yellow. Default tool stays **Move** (existing P2-6 behaviour), not Talos' Select default. |
| **Space/pivot**: Move and Rotate use world axes or the pivot entity's own; Scale always uses the entity's own axes. | Toolbar **世界 / 局部** button and **X** shortcut toggle world/local for Move/Rotate. Gizmo redraws X/Y/Z along the entity's Euler-YXZ rotation when local. Scale always uses local axes regardless of the toggle (label says so). Pivot = selected entity origin only; no multi-entity pivot/centre. |
| **Snapping**: defaults grid on 0.1 m, angle on 10°, scale on 0.25 (factor steps), **Ctrl inverts the toggle** while dragging; whole steps; scale never below ×0.01. | One **吸附 ON/OFF** master toggle + readout `0.1 m · 10° · 0.25×`; Ctrl inverts per pointer event. Move: world axes snap the absolute coordinate to the 0.1 m grid, local axes snap the move delta to whole 0.1 m steps. Rotate: delta angle rounded to 10°. Scale: factor rounded to multiples of 0.25 (min 0.25 when snapped, min 0.01 unsnapped). No per-type toggles / value menus yet. |
| Handles are yellow under pointer; rings' far half faint; one drag = one undo; Esc/right button cancels. | Dragged handle yellow; hover highlight not implemented; ring far half not faded. One drag = one normal `apply` for the edited field (`translation` / `rotation_euler_deg` / `scale`), so Before/After/Diff, CAS and undo are the standard paths. Esc / pointercancel / lost capture cancels without write. Right-button cancel not implemented. |
| **Several entities**: one gizmo at pivot moves/rotates/scales all selected roots; Alt+drag duplicates; surface/vertex snapping; locks; prefab overrides. | Not in this slice: single selection, entity origin pivot; no multi-select, Alt-duplicate, surface/vertex snapping, locks or prefabs. |

## 2. Transform math (Studio JS)

- Existing camera projection/marker and ray helpers are reused.
- **Space directions**: `axisVec = qRotate(qFromEulerYXZ(currentRotation), unit)` when
  local or when tool = scale; otherwise world unit vector.
- **Move**: drag plane through entity origin containing `axisVec` and facing the
  camera (`normal = normalize(cross(axisVec, cameraForward))`); pointer ray → plane →
  project onto axis → Δ. Ghost translation; snapping as above; commit `set
  entities.<id>.transform.translation`.
- **Rotate**:
  - Axis rings: 48 projected points of a circle (radius derived so the ring is
    ~64 px) in the plane perpendicular to that axis; view ring is a dashed
    48-point screen circle. Hit test = minimum distance to all polyline segments
    (≤11 px) vs axis handles (≤12 px); nearest wins.
  - On press: build a plane normal to the rotation axis through the origin,
    intersect pointer ray, `startAngle = atan2(dot(v,b2), dot(v,b1))` with an
    orthonormal ring basis. On move: same, `delta = angleNormalize(angle - start)`,
    snap to 10° if active.
  - Quaternion: `qDelta = fromAxisAngle(axisVec, delta)` — **world** `qNew = qDelta ⊗ q0`,
    **local** `qNew = q0 ⊗ qDelta`; view ring always world about camera forward.
    Convert back to Euler YXZ (new `eulerYXZFromQuat`; verified round-trip for
    `(0,0,0)`, `(-4,34.8,0)`, `(0,20,0)`, `(-30,40,20)`, `(10,-70,30)`).
    Ghost = normalized Euler degrees; commit `set entities.<id>.transform.rotation_euler_deg`.
- **Scale**:
  - Always local axes. Plane through origin containing the local axis and facing
    camera; `along = dot(hit - origin, axis)`; `startAlong` at press; `factor =
    1 + (along - startAlong) / worldAxisLength` (the same projected 78 px visual
    length used to draw the handle). Snap factor to 0.25 steps (min 0.25) or
    0.01 floor unsnapped. New component = old × factor (4 decimals); other
    components unchanged. Ghost = scale array; commit `set entities.<id>.transform.scale`.
- **Gizmo drawing**: existing SVG overlay; move arrows as before; scale draws a
  line + 8×8 square at the tip; rotate draws 3 `<path id="gizmo-ring-…">` plus
  `<path id="gizmo-ring-view">`. Rings/axis handles expose data-hit coords for
  deterministic E2E drags. Hints show mode, axis/space, Δ/° /×, snap state, Esc.
- **Toolstrip**: in `.viewport-controls`: `选择 Q | 移动 W | 旋转 E | 缩放 R | 世界/局部 | 吸附 ON/OFF | 0.1 m · 10° · 0.25×`.
  Buttons are real toggles; active blue; sync with keys and state. Snap button
  shows OFF and `aria-pressed=false` when disabled.

## 3. Verification

- New `browser-transforms-e2e.mjs` **15/15** (real Chrome, orbit-showcase):
  toolstrip buttons/space/snap readout; World→Local redraws X along entity
  rotation; X shortcut toggles space; **E** activates Rotate and draws 3 rings +
  view ring; **R** shortcut is ignored inside the textarea; **Q** hides
  gizmo/rings but keeps marker; Y-ring drag applies a rotation via CAS with
  **10° snapping**, X/Z unchanged; UI undo restores exact Euler; **R** scale
  tool; X-handle drag applies **0.25× step** scale, Y/Z unchanged; undo restores
  exact scale; snap toggle OFF/ON; snap toggle turns `吸附 OFF`/aria=false;
  no JS exceptions/console errors.
- Regressions: editor picking/Move E2E **13/13**; shell E2E **25/25**;
  assets+SIM **18/18**; legacy **58/58**; mock smoke **332/332**.
- Rust unchanged (no Rust files touched): 12-package **566 passed / 5 ignored**;
  server 140; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-transform-toolbar.png`,
  `studio-editor-rotate-gizmo.png`, `studio-editor-scale-gizmo.png`.

## 4. Honest gaps

- No multi-selection / group transforms / pivot editing / uniform-scale centre
  handle / move plane squares / move screen ring / centre-of-bounds pivot.
- No hover highlight, ring half-depth occlusion, or right-button cancel.
- Snapping is one master toggle with fixed 0.1 m / 10° / 0.25× values; no per
  type toggles, `[` `]` step menus, surface snapping or vertex snapping.
- Scale is axis-only (no uniform centre box), never negative; factor bases on a
  constant 78 px visual axis.
- No Alt+drag duplicate, locks, prefabs, undo labels with multi-entity counts.
- Still SVG over a PNG viewport; each drop re-renders via normal apply (seconds),
  not live 60 fps. Keyboard shortcuts are not remappable and are not listed in a
  shortcut overlay.
- View ring is screen-space dashed ring; rotation sign depends on ring basis and
  pointer tangent; E2E asserts snapped world-Y change, not a specific sign.
