# RFC 0027 — SURFACE snapping (world hit point) and rotate-ring far-half fade

- Status: implemented (P2-15, snapping + ring visual depth slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Transform gizmos (surface snapping,
  far-half ring fade/occlusion) and Snapping
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0020 (snap values), RFC 0023
  (picking boxes), RFC 0026 (view ring), P2_15 report.
- Server (`pick.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. `/api/pick` additions (backwards compatible)

- Strict body now accepts optional **`exclude`**: array of entity id strings
  (≤256, 1..128 chars, duplicates removed, empty/non-string rejected). Old
  `{x,y,time_s?}` requests are unchanged. `parse_pick_body` returns
  `PickRequest {x,y,time_s,exclude}`; `PickRequest` no longer derives `Copy`
  (owns a Vec).
- `pick_scene` keeps its signature and delegates to
  `pick_scene_excluding(scene,x,y,time_s,root,&[])`; the new function skips
  `exclude` ids and is used by `handle_pick`.
- Successful `/api/pick` now also returns **`point`**: the world-space hit point
  `camera_position + direction * distance` rounded to 4 decimals, alongside
  `hit/name/kind/distance/tested/time_s/x/y`. Miss responses unchanged.
- Tests: new `pick_excluding_skips_ids_and_reports_world_hit_point` (front hero
  point z≈0.5; excluding hero hits back_cube at z≈−1.5; excluding both misses,
  tested 0); pick parser test covers exclude dedupe and bad shapes. Server
  145 / full Rust 571 (+1).

## 2. SURFACE chip and async snapping

- Toolstrip adds **`#gizmo-snap-surface`** (`SURFACE`), separate from the three
  `data-snap-type` chips so existing per-type selectors/tests are unchanged.
  State `gizmoSnapModes.surface = false` by default; plain click toggles; master
  `吸附 ON/OFF` gates it (OFF all off, ON restores); Ctrl during a drag inverts
  it (`gizmoSnapActive(event,'surface')`). No value/menu; no vertex mode.
- Only Move-like drags (`move`, `move-plane`, `move-view`) use it. In
  `updateGizmoDrag`, when surface snapping is active, the normal axis/plane/grid
  math is skipped: `scheduleSurfacePick(drag,event)` normalizes the pointer to
  the rendered image and POSTs `/api/pick` with `exclude = selectedEntityIds()`
  (so the dragged selection does not snap onto itself). Requests are sequenced
  (`state.viewportGizmo.surfaceSeq`); only the response matching the current drag
  and latest sequence is applied.
- Response with a hit point: `drag.surfaceHit = {id, point, distance}`; the
  pivot is moved to the world point: `delta = point − drag.origin`,
  `ghost = origin + delta` and every target `ghostT = originT + delta`. The
  ghost, secondary markers and hint update. With Alt+drag duplicate the same
  ghost logic applies to the copies (spawned at the surface point).
- Hint: `表面吸附 · <hit id> (x, y, z) · 枢轴贴到命中点 · Esc 取消`, or
  `表面吸附 · 正在拾取光标下的表面…` while waiting. A miss leaves the last ghost
  (no new point) and `surfaceHit` = null.
- Commit: the normal finish path builds one `set translation` per changed target
  and uses `已表面吸附 … → <hit id> (x, y, z) · 自由表面移动（覆盖轴/网格约束） · apply 可 undo`;
  one undo restores exact translation. Esc / pointercancel / right-click cancel
  unchanged.
- Verified in real Chrome: SURFACE off→on, master OFF/ON preservation, drag the
  Move view ring from hero to a ground point with SURFACE on → hint names
  `ground` + point, hero pivot equals that point within 0.005, y≈0.01, message
  `已表面吸附`, one undo restores exact translation.
- Honest: the hit point comes from the existing **AABB raycast**, not a triangle
  mesh surface; the pivot lands on the hit point (object bounds may intersect
  the surface below it; no normal alignment); async picks mean the last ghost
  can be a few ms behind a fast release; no vertex snapping; no raycast against
  hidden entities; selected entities are excluded wholesale.

## 3. Rotate-ring far-half fade

- During axis-ring construction, each sampled point records its view-space depth
  (`qRotate(qConj(cam.rotation), world − cam.position)[2]`); `pivotDepth` is the
  pivot's view depth.
- The existing full ring path (`#gizmo-ring-<axis>`, kept for hit testing and
  legacy E2E selectors) is drawn at **`stroke-opacity: 0.24`**. For every
  segment whose midpoint is at or nearer than the pivot depth, an opaque front
  overlay path `#gizmo-ring-<axis>-front` (class `gizmo-ring-front`) is appended;
  hover/drag colour `#ffe066` applies to both. The Y/X/Z rings each get a front
  overlay; the screen-facing view ring is unchanged.
- Verified: base opacity 0.24, computed front opacity 1, 3 front paths, front
  segment count between 10 and full count; screenshot shows bright near arcs and
  dim far arcs.
- Honest: this is a **depth-relative far-half fade**, not true occlusion by
  other geometry; the whole ring remains hoverable/draggable including the dim
  half; no soft gradient/AA fade; view ring not faded.

## 4. Verification

- New real-Chrome `browser-surface-snap-ring-fade-e2e.mjs`: **12/12** (ring
  fade, chip states, ground snap hint/point equality, message, undo, no JS
  errors).
- Regressions: editor 13/13, transforms 15/15, multi-select 17/17, box/handles
  11/11, ergonomics 15/15, camera 14/14, alt/group/view-ring 13/13, shell 25/25,
  assets+SIM 18/18, legacy 58/58, scene picker 11/11, mock 332/332.
- Rust: **571 passed / 0 failed / 5 ignored**; server **145**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-ring-fade.png`,
  `studio-editor-surface-snap-drag.png`, `studio-editor-surface-snap-after.png`.

## 5. Remaining gaps (not claimed complete)

- No vertex snapping, edge snapping or normal alignment; surface snap is
  AABB-raycast based and only affects Move; object pivot is placed on the hit
  point (no offset so the object's bounds rest on the surface).
- Ring far half is depth-faded but not occluded by scene geometry; view ring
  has no depth fade; no per-handle hover tooltip.
- Still missing: hierarchy/parent-child, centre pivot, centre disc on the view
  ring, Sequencer/camera shots, Workspace/projects, preferences/keymap,
  Jobs/Output Log, open-by-path/save-as, skeletal animation/audio/UI and live
  60 fps viewport/frame streaming (PNG viewport remains; camera navigation is
  commit-on-release).
