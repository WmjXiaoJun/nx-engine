# RFC 0018 — Viewport picking, world-axis move gizmo, snapping, visibility toggle

- Status: implemented (P2-6, editor interaction first slice)
- Date: 2026-12-20
- Talos reference: <https://docs.talosengine.ai/0.8/guides/editor.md>
  — “Selection, Outliner and view state”, “Transform gizmos”, “Undo History”
  (0.8.3 guide fetched 2026-12-20). Related: RFC 0017 runtime clock,
  RFC 0016 asset browser, RFC 0014 MCP, `TALOS_ANALYSIS_AND_PLAN.md`

## 1. What Talos does, and what this slice adopts

The Talos editor guide describes a real scene editor: a viewport where clicking
selects what is drawn; an outliner with search, visibility, folders and locks;
transform gizmos for Move / Rotate / Scale on world/local axes and planes, with
grid snapping, multi-selection around a pivot, a drag being **one undo step**,
Esc cancelling, and locks preventing edits. Picking is screen-accurate through
an ID/surface query (vertices + boxes), not by guessing object centres.

NX's viewport is still a rendered PNG (no WebGL canvas / live renderer), so this
first editor slice takes the Talos *behaviour* that can be delivered honestly on
top of that image:

1. **Click-to-select through the rendered image** — a CPU raycast through the
   active scene camera (`POST /api/pick`), using the exact image-space pixel that
   was clicked, including letterboxing.
2. **World-axis Move gizmo** drawn as SVG over the rendered image at the
   selected entity's origin; X/Y/Z arrows.
3. **Grid snapping** (0.1 m) with **Ctrl** to temporarily disable it; drag
   ghost preview with a live Δ readout; **Esc** cancels without a write.
4. **One drag = one undoable apply** through the normal CAS
   (`POST /api/apply` → before/after/diff → history), not a hidden shortcut.
5. **Outliner visibility toggle** (eye button) writing `entities.<id>.hidden`;
   the renderer and the picker both ignore hidden entities. It is undoable.
6. **MCP `nx_pick`** so an agent can ask what is under a normalized viewport
   point (total 20 tools).
7. Selected-entity **screen marker** + label; marker/gizmo follow the drag
   ghost, hide for hidden entities and while playing/runtime-previewing.

Not claimed: multi-select, box selection, local-space gizmo, Rotate/Scale
gizmos, axis planes, pivot editing, folders/locks, prefab editing, viewport
camera navigation, live renderer, per-submesh picking.

## 2. Server: `POST /api/pick`

Strict body (body.rs `parse_pick_body`):

```json
{ "x": 0.4817, "y": 0.5875, "time_s": 0.0 }
```

- `x` right, `y` down, normalized `0..=1` **within the rendered image** (not
  browser pixels; the client removes object-fit letterboxing).
- `time_s` optional 0..=86400; camera/entity motion is evaluated at that time.
- Unknown fields / out-of-range / non-numeric → 400 `E_BAD_REQUEST`.
- Response: `{hit, name, kind, distance, tested, time_s, x, y}`; `hit:null` when
  nothing is picked (or no camera, with `reason`).

What is raycast (`crates/nx_studio_server/src/pick.rs`):

- Active camera = `settings.active_camera` (fallback: first camera entity with
  `active != false`); camera transform translation + rotation Euler YXZ and
  `fov_deg`/`aspect` are used to build the world-space ray. This matches the
  renderer camera convention.
- Drawn entities only (`mesh` or `model`; camera/light-only entities are not
  pickable, mirroring an ID-buffer click). `hidden` entities are skipped.
- Built-in primitives use local AABBs (cube/sphere ±0.5, plane thin Y, cylinder/
  cone ±0.5, torus ±0.5×±0.15, capsule ±0.25×±0.5), transformed by inverse
  translation/rotation/scale (non-uniform/negative scale supported).
- Model assets: world AABB computed from glTF/GLB scenes: POSITION accessor
  `min`/`max` (8 corners per primitive) × node world matrices (`matrix` or TRS
  via `gltf::Node::transform().matrix()`), cached per path in a `OnceLock<Mutex<…>>`.
  `pump_hall` picks as **one entity** (whole hall); HUD quads pick individually.
- Nearest positive `t` wins. Bounds-based, **not triangle-exact / no per-submesh**
  picking and no ID-buffer/depth readback. A hall click returns `pump_hall`
  (not an individual pump mesh).

Live checks: orbit hero point → `hero_cube` (mesh, 5.12 m, 5 tested); pump hall
center → `pump_hall` (`model`, `North Booster Pump Hall`, tested 19).

## 3. Studio: overlay + gizmo

![Gizmo over selected hero cube](screenshots/studio-editor-gizmo.png)

- A `.viewport-interact` layer (z-index over the `<img>`, under the existing
  pointer-events:none chips) is positioned to the **contained image rect**
  computed from `naturalWidth/Height` and the stage rect. It re-lays out on
  image load and every 120 ms, so scroll/layout changes do not break picking.
- SVG `viewBox` = image rect pixels. Selected entity origin is projected with a
  JS mirror of the server camera math: Euler YXZ quaternion, `fov_deg`, aspect,
  `projectWorld`; hidden/behind-camera origins draw nothing.
- Marker: ring + crosshair + entity id. Axes: X red `#ff6f6f`, Y green
  `#86e894`, Z blue `#72aeff`, ~78 px long (perspective-correct length from the
  projected unit axis), arrowhead + letter, thicker amber while dragging.
- Pointer down on an axis handle (≤12 px) starts a drag. Axis motion uses a
  plane through the entity origin containing the axis and most facing the
  camera: `normal = normalize(cross(axis, cameraForward))`; intersect the
  pointer ray, project on the axis → Δ. Ghost transform is drawn in the SVG,
  the hint shows `ΔX +1.20 m · 0.1 m 捕捉（Ctrl 关闭）· Esc 取消`.
  Ctrl disables snapping; otherwise the moved axis snaps to multiples of 0.1 m.
- Pointer up commits **one** `set entities.<id>.transform.translation` via
  `applySceneOps` (normal CAS apply + render + diff + undo). Esc or
  `pointercancel`/lost capture cancels with no write. No movement threshold? a
  no-change drop is a no-op.
- Clicking elsewhere sends `POST /api/pick`; a hit selects the entity
  (outliner switches to the Entity tab + editor for it); a miss leaves the
  current selection unchanged (single-selection model).
- Overlay/gizmo is disabled for Node mock, runtime-frame view, playback and
  while an apply/undo/redo/restore is busy (the baked preview bar is separate).
- **Outliner eye**: each entity row gets a toggle button; it applies
  `entities.<id>.hidden = !hidden` (exactly the field the renderer already
  honors), marks the row struck-through, and hides the marker/gizmo for that
  entity. Undo restores visibility + pickability (verified E2E).

Screenshot above shows selection marker + gizmo on `hero_cube`; the moved
screenshot (`studio-editor-gizmo-moved.png`) shows `+1.20 m` after an X drag
and apply rev1 before undo.

## 4. MCP

`nx_pick` — input `{x, y, time_s?}` → POST `/api/pick`; returns the hit object.
Total tools **20**. Still no scene mutation from `nx_pick`.

## 5. Validation

- `nx_studio_server` **140** unit tests (136 + 4 new: center nearest / edge
  miss, scaled+moved transform, GLB hall bounds, and the strict pick-body
  parser).
- `nx_mcp` 10 tests (catalogue lists 20; play/proxy test now also proxies
  `nx_pick`).
- Rust 12-package suite **566 passed / 0 failed / 5 ignored** (previous 562).
- Real Chrome `browser-editor-e2e.mjs`: **13/13** on fresh orbit-showcase —
  marker + X/Y/Z handles; outliner selects sphere then a real image click at
  the hero's normalized point selects hero via pick; dragging the X handle
  applies a snapped translation (`x -0.2 → +1.0`, Y/Z unchanged), After image
  shown; UI undo restores exact transform; eye toggle writes `hidden=true`,
  hidden entity excluded from picking; undo restores visibility + pickability;
  no JS exceptions/console errors.
- Regressions: assets+SIM E2E **18/18**; legacy Studio E2E **58/58**; Node mock
  smoke **332/332**. Real hall `/api/pick` hits `pump_hall`. (Bevy/GPU tests
  unchanged since P2-4, not re-run.)

## 6. Honest gaps vs Talos editor

- Only **Move**; no Rotate/Scale gizmo, axis planes, pivot, local/world toggle.
- **Single selection** only; no Shift/Ctrl multi-select, box/lasso, group move.
- Pick is **entity-level AABB**; pump hall is one entity, HUD/texture entities
  pick as their quad bounds; no triangle/submesh/surface picking.
- No viewport camera navigation/orbit/pan (camera is edited as an entity in the
  Scene panel); no saved views. Project/Workspace, Sequencer/camera shots,
  prefabs, folders/locks, preferences and a live 60 fps viewport remain P1/P2.
- Snapping is fixed 0.1 m; Ctrl temporarily disables it (no UI setting yet).
- Hidden is scene data (`entities.<id>.hidden`) so hiding is undoable and
  persisted; Talos treats view-state hide separately.
- The drag commit triggers a normal full re-render/before-after bake, which is
  seconds not interactive 60 fps.
