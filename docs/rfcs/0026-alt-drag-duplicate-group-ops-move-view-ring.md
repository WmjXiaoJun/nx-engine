# RFC 0026 — Alt+drag duplicate, Ctrl+D group duplicate, two-step Delete group delete, Move view-plane ring

- Status: implemented (P2-14, editor operations + Move handle completion)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Transform gizmos (Alt-drag duplicate,
  Move screen-facing ring), selection/multi-edit and undo
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0022 (multi-select), RFC 0023
  (plane/uniform handles), RFC 0024 (locks), P2_14 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Copy helper and IDs

`uniqueEntityId(base, reserved = null)` now also treats an optional `reserved`
Set as taken, so multi-copy loops never collide before the spawn is applied.
`makeEntityCopy(id, reserved)` deep-clones the entity, applies the existing
single-duplicate rules (remove `hero` tag, add `copy` tag, append ` Copy` to the
name, force copied cameras `active:false`) and returns `{id, entity}`.
`duplicateEntity(id)` (Details 复制 button) now uses this helper.

## 2. Alt + handle drag → duplicate and drag the copies

- `beginGizmoDrag` records `altDuplicate = event.altKey`. For every selected
  **unlocked** target (ordered, primary last) it creates a copy with
  `makeEntityCopy(id, reservedIds)`, stores `{id: copyId, sourceId, dupEntity,
  originT/R/S}` in `targets`; the primary copy remains last. `drag.entityId`
  stays the source primary for messages, `drag.sourcePrimaryId` records it.
- All normal Move / Rotate / Scale / plane / uniform / view-ring math runs on the
  copy targets' ghost transforms; the pivot is the source primary origin.
  Secondary markers match `target.sourceId` so they follow the copies.
- On release, if any ghost differs from the origin, `finishGizmoDrag` commits
  **spawn ops only** (`{op:'spawn', id: copyId, entity: copy with
  translation/rotation_euler_deg/scale = ghost}`) in **one apply**; originals
  are never written. With no movement there is no duplicate. One undo removes
  all spawned copies. Copies become the selection (`selectEntityIds`), primary =
  last copy.
- Works for single and multi-selection, for Move axis/plane/view-ring, Rotate and
  Scale; locked members are skipped (same filter as RFC 0024). Message:
  `已 Alt 拖拽复制 N 个实体（源 <primary>）· spawn + 位移 · apply 可 undo`.

## 3. Ctrl+D group duplicate / two-step Delete group delete

- **Ctrl/Cmd+D** (when not typing) and Edit → 复制选中实体 now call
  `duplicateSelectedEntities()`: every selected entity (including locked /
  hidden / camera entities, as with Ctrl+A) is copied with a unique reserved id;
  all spawn ops go in one apply; all copies become the ordered selection
  (primary last copy); undo removes them all. The Details 复制 button stays
  single-target (`duplicateEntity`).
- **Delete** (when not typing) and Edit → 删除选中实体 call
  `triggerDeleteSelection()`; one selected entity uses the existing two-step
  Details/Delete confirm. For 2+ selected entities, `requestDeleteSelectedEntities`
  first arms `state.sceneConfirmGroupDelete = ids.join('|')` for 4 s, shows a
  warning (`删除 N 个选中实体？4 秒内再次执行…`) and writes nothing; the second
  Delete / menu action runs `deleteSelectedEntities()`: locked members are
  skipped, all others get `{op:'delete', id}` in one apply; if the active camera
  is deleted the next remaining camera is activated (excluding the deleted set);
  after apply selection falls back to hero_cube/first remaining. One undo
  restores all deleted entities. Single-target Details delete is unchanged.

## 4. Move view-plane ring (screen-facing Move handle)

- Move tool draws `#gizmo-move-view-ring` — a dashed r=60 px screen-space circle
  at the pivot (hover / drag = `#ffe066`, class `.gizmo-move-view-ring`); handle
  `{kind:'move-ring', axis:'view', x, y, radius, normal: cameraForward,
  axisVecs:[cameraRight, cameraUp]}`. `gizmoHoverKey` → `move-ring`.
- `gizmoHandleAt` checks the ring annulus (|distance−60| ≤ 8) **before** axes, so
  the ring wins where axis lines cross it (axis drags at 60–62% of the 78 px
  arrows — inner radius 52 px — remain axis drags; plane squares at ~33 px are
  well inside).
- Press: plane through the pivot with normal = camera forward; `startU/V`
  projections on camera right/up. Drag: Δu/Δv are **free (no snap)**; all targets
  get the same `right·Δu + up·Δv` translation; ghost marker/secondaries move;
  hint `移动 视图平面 · ΔX/ΔY/ΔZ … · 自由移动（不吸附） · Esc 取消`. Commit:
  `set translation` per target in one apply / undo; message includes `视图平面`
  and `自由移动（不吸附）`. Esc / pointercancel / right-click cancel unchanged.
- Not a billboard disc: only the ring edge is a handle; area inside still picks
  axes/planes/entities. No centre disc, no snapping for this handle.

## 5. Verification

- New real-Chrome `browser-alt-duplicate-group-e2e.mjs`: **13/13**:
  - Alt + X drag: hero_cube_copy exists at ghost (x moved, y/z same, rot/scale
    copied, `copy` tag, no `hero`), original unchanged, selection = copy, undo
    removes copy & leaves original;
  - Shift hero+steel → Ctrl+D: both copies in one apply; originals unchanged;
    selection = 2 copies primary steel_sphere_copy; undo removes both;
  - Shift ice+lantern → Delete: first press revision 0 + warning text; second
    press removes both in one apply, others remain; undo restores both;
  - Move view ring: hover stroke `#ffe066`; drag rightmost point +38/−26 px moves
    hero freely in camera plane (non-axis, >0.08 displacement); undo exact;
  - no JS exceptions/console errors.
- Regressions: editor 13/13, transforms 15/15, multi-select 17/17, box/handles
  11/11, ergonomics 15/15, camera 14/14, shell 25/25, assets+SIM 18/18, legacy
  58/58, scene picker 11/11, mock 332/332. Rust unchanged: 570 passed / 5 ignored;
  server 144; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-alt-duplicate.png`,
  `studio-editor-group-duplicate.png`, `studio-editor-move-view-ring.png`.

## 6. Honest gaps

- Alt-drag duplicates only via a gizmo handle drag (not Alt+click or panel
  buttons); no drag-copy of non-transform tools; copies have no hierarchy;
  no "linked duplicate"; copies of cameras are inactive; locked entities can be
  duplicated but not deleted.
- Group duplicate copies all selected entities (including lights/cameras/hidden);
  no option to duplicate only roots/visible; no prefab/instance semantics.
- Group delete uses a 4 s two-step keyboard/menu confirmation (no modal), skips
  locked; no batch delete from Details; if selection contains nested data no
  special handling (flat scene).
- Move view ring is an edge-only, free (unsnapped) camera-plane move; no centre
  disc, no wheel/axis constraint; not depth-aware (no far-half fade); cursor
  pivot still absent.
- Still missing: far-half ring occlusion, surface/vertex snapping, hierarchy/
  parent-child, Sequencer/camera shots, Workspace/projects, preferences/keymap,
  Jobs/Output Log, open-by-path/save-as, skeletal animation/audio/UI and a live
  60 fps viewport/frame streaming.
