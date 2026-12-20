# RFC 0022 — Multi-selection, group Move/Rotate/Scale around a pivot, Shift/Ctrl click, Ctrl+A

- Status: implemented (P2-10, Studio editor selection/transform depth)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide, **Transform gizmos → “Several entities” /
  “Space and pivot” / “Undo, cancel, locks”**
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0018 (picking/Move), RFC 0020
  (Rotate/Scale/space/snap), P2_10 report.
- Studio-only change (`apps/studio/**`); no Rust/API/schema change.

## 1. What the Talos guide says

> “One gizmo, at the pivot, moves every selected root by the same change … Rotate
> turns positions about the pivot as well as orientations; Scale spreads
> positions from the pivot along the gizmo's axes and multiplies each entity's
> own local scale … The pivot entity is the one selected last … A drag is one
> undo step … Esc or the right button during a drag takes the whole drag back.”

NX now implements this for flat scenes (no parent/child hierarchy):

- **Ordered multi-selection**; the **last selected entity is the primary / pivot**
  (and the one shown in Details).
- One gizmo at the pivot; **group Move, Rotate and Scale** move/rotate/spread all
  selected entities; one drop = **one `apply` batch = one undo**; Esc cancels.
- **Shift-click or Ctrl/Cmd-click** in the Outliner or viewport adds/toggles
  entities; **Ctrl+A** selects all entities; a normal click collapses to single.
- **X** world/local, **W/E/R/Q**, snap 0.1 m / 10° / 0.25×, Ctrl invert, ring/
  axis/square handles all apply to the group exactly as to one entity.

## 2. Selection state

- `state.selectedEntityIds`: ordered ids; `state.sceneSelection.entityId` remains
  the primary and is always last.
- Helpers: `selectedEntityIds()` (valid existing ids, primary last),
  `setEntitySelection(ids)`, `ensureSceneSelection()` normalises after load/
  apply/undo; `selectEntity(id, {additive})`:
  - default → `[id]`;
  - additive: if already selected and more than one remain, remove it (primary
    becomes last remaining); otherwise append and make it primary.
- Outliner rows: all selected rows get `.is-selected`; primary gets
  `.is-primary` (orange left bar). Click passes `shiftKey || ctrlKey || metaKey`.
  Details strip shows `N selected · primary`.
- Viewport pick: `viewportPickAt(..., sourceEvent)` passes the modifiers; clicking
  an unselected entity with Shift/Ctrl adds it; clicking a selected one with
  Shift/Ctrl toggles it out. Clicking a gizmo handle still wins (handle hit test
  precedes pick), so Ctrl on a handle is a drag.
- Overlay: primary marker + gizmo as before; secondary selected entities get
  small orange rings/labels (`g.multi-selection-marker[data-entity-id]`), at
  their ghost positions during a group drag. Overlay text becomes
  `N selected · pivot <primary>`.
- Ctrl+A (`selectAllEntities`): all scene entities (including lights/camera;
  orbit 7); normal row click collapses to one.
- After group apply: `applySceneOps` accepts `selectEntityIds` and restores the
  ordered group (not just primary); undo keeps a still-valid group.

## 3. Group transform math (`begin/update/finishGizmoDrag`)

Drag object: `targets = [{id, originT, originR, originS, ghostT, ghostR, ghostS}]`
(primary last), `pivot = primary.originT`, plus the existing primary fields
(`origin`, `originRotation`, `originScale`, `ghost` = primary ghost) so the HUD,
markers and ring drawing still work.

- **Move**: pointer/axis math as RFC 0018/0020 yields one `appliedDelta` (world:
  pivot lands on the 0.1 m grid; local: whole 0.1 m steps). Every target:
  `ghostT[axis] = originT[axis] + appliedDelta`, other components unchanged.
- **Rotate** (axis ring or view ring): `qDelta` is about the pivot axis (primary
  local axis in local space, world axis otherwise, camera forward for view ring).
  For every target: `ghostR = eulerYXZFromQuat(qDelta ⊗ q0)` (normalised degrees);
  positions orbit the pivot `ghostT = pivot + qDelta·(originT − pivot)`; the
  pivot entity keeps its translation; every orientation turns by the same
  snapped delta (10°, Ctrl invert).
- **Scale** (always pivot local axes): `factor` from pointer along axis relative
  to the 78 px visual length, snapped to 0.25× steps (min 0.25; 0.01 unsnapped).
  For every target: `ghostS[axisIndex] = originS[axisIndex] × factor`;
  `ghostT = originT + axisVec · dot(originT − pivot, axisVec) · (factor − 1)` —
  positions spread from the pivot along the gizmo axis; pivot translation fixed;
  other scale components unchanged.
- **Commit**: `finishGizmoDrag` builds a flat ops array:
  - move → `set translation` per changed target (1 op each);
  - rotate → `set translation` (if orbiting) + `set rotation_euler_deg` per target;
  - scale → `set translation` (if spread) + `set scale` per target.
  One `applySceneOps(ops, {selectEntityIds, successMessage})` → one revision,
  one undo entry, normal Before/After/Diff. Messages: “已移动 N 个实体（枢轴 id）
  …”, “已旋转 N 个实体（绕枢轴 id）…”, “已缩放 N 个实体（枢轴 id）…”.
- **Cancel**: Esc / pointercancel / lostpointercapture → no ops, no write.
- **Undo**: existing UI undo restores all moved/rotated/scaled translations,
  orientations and scales (E2E asserts exact JSON equality for both members).

## 4. Verification

- New real-Chrome `browser-multiselect-e2e.mjs`: **17/17** (fresh orbit scene):
  - single selection / primary / overlay; Shift-click adds ice+steel → 3 rows,
    primary steel, 2 secondary orange markers;
  - Ctrl+click on the visible hero point toggles hero out → `[ice, steel]`,
    primary steel (ice origin is occluded by hero; the picker correctly returns
    the nearest hero — the test documents this);
  - **group Move**: both selected translations get the same X delta (≥0.09),
    pivot snapped to 0.1 m, Y/Z and unselected hero unchanged; one undo restores;
  - **group Rotate** around pivot steel (Y ring): both Y orientations turn by the
    same 10°-snapped delta, ice position orbits pivot (distance preserved, Y
    same, moved >0.05), pivot translation fixed; one undo restores both;
  - **group Scale** (local X): both scale X multiply by the same 0.25×-stepped
    factor >1, ice spreads from pivot so `(dx_after)/(dx_before) = factor`,
    pivot fixed, Y/Z untouched; one undo restores;
  - **Ctrl+A** → 7 selected, overlay `7 selected · pivot …`; normal click → one;
  - no JS exceptions/console errors.
- Regressions: shell **25/25**, editor **13/13**, transforms **15/15**, assets+SIM
  **18/18**, legacy **58/58**, scene picker **11/11**, mock smoke **332/332**.
- Rust unchanged (no Rust files touched): 568 passed / 5 ignored; server 142;
  MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-multiselect.png`,
  `studio-editor-group-scale.png`.

## 5. Honest gaps

- **No box/lasso selection**; no marquee. Ctrl+A selects lighting/camera entities
  as well as meshes (all entities); no “select visible drawn only” mode.
- No parent/child hierarchy, so no “child whose parent is selected isn’t moved
  twice”; flat scenes only. No group delete/duplicate/Alt-drag; duplicate acts on
  the primary only.
- Pivot = last-selected entity origin only; no Centre-of-bounds pivot, pivot
  override, or explicit pivot picker; primary doubles as Details target.
- Still no Move plane squares / centre ring / uniform-scale centre; no rotation
  ring hover/far-half fade; right-button cancel not implemented (Esc/pointercancel).
- Surface snapping, vertex snapping, locks, prefabs/overrides, per-type snap
  toggles/value menus, viewport camera navigation, Sequencer, Workspace,
  preferences/keymap and live 60 fps viewport/frame streaming remain unimplemented.
- Multi-selection order is insertion order; after apply/undo only existing ids
  are retained; no persisted selection.
- `Ctrl` is overloaded: modifier-click on an entity picks/toggles; Ctrl on a
  gizmo handle inverts snapping and starts a drag (same as Talos' note).
