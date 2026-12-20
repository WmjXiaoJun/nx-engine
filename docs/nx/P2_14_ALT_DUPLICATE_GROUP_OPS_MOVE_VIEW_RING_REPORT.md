# P2-14 Report — Alt+drag duplicate, Ctrl+D group duplicate, two-step Delete group delete, Move view-plane ring

> **Follow-up:** P2-15 adds SURFACE snapping (`/api/pick` exclude + world point)
> and rotate-ring far-half dimming; all regressions pass. See
> `P2_15_SURFACE_SNAPPING_RING_FADE_REPORT.md` and RFC 0027.

- Date: 2026-12-20
- Baseline: P2-13 code `90f239b` / docs `5231df0` (Rust 570 / 5 ignored; server
  144; MCP 10; camera E2E 14/14; ergonomics 15/15; box/handles 11/11;
  multi-select 17/17; shell 25/25; editor 13/13; transforms 15/15; assets 18/18;
  legacy 58/58; scene picker 11/11; mock 332; CI run `50595832221` 5/5)
- User direction / goal: continue NX editor parity (P2-14 slice). This iteration
  closes **Alt+drag duplicate**, **group duplicate/delete** and the **Move
  screen-facing ring**, with the same honesty about remaining gaps.
- Studio-only (`apps/studio/**`) + docs/tests.

## 1. Result

![Alt+drag duplicate: original stays, Hero Cube Copy selected at the drop](screenshots/studio-editor-alt-duplicate.png)

### A. Alt + handle drag → duplicate and drag the copies

- Hold **Alt** while starting any gizmo drag (Move axis / plane / view ring,
  Rotate, Scale; single or multi-selection). Copies of the selected **unlocked**
  entities are dragged as ghosts; **originals stay put**.
- On release the copies are spawned in **one apply** at their ghost transforms
  (`spawn` ops; translation + rotation + scale), selection becomes the copies
  (primary = last copy), and message is
  `已 Alt 拖拽复制 N 个实体（源 <primary>）· spawn + 位移 · apply 可 undo`.
  No movement → no duplicate. One undo removes all copies.
- Copies use the existing duplicate semantics: deep clone; remove `hero` tag,
  add `copy`; name + ` Copy`; copied cameras `active:false`. IDs are unique via
  `uniqueEntityId(base, reservedSet)`; `makeEntityCopy()` is shared with the
  Details 复制 button.
- E2E: Alt + X-axis drag on hero → `hero_cube_copy` at ghost (x +1.7, y/z same,
  rotation/scale copied, tags copy/no hero), original unchanged, selection copy,
  undo removes copy.

### B. Ctrl+D group duplicate

- **Ctrl/Cmd+D** (not while typing) and Edit → 复制选中实体 call
  `duplicateSelectedEntities()`: every selected entity is copied with a unique
  reserved id; all `spawn` ops are in **one apply**; all copies become the ordered
  selection (primary = last copy). Details 复制 remains single-target.
- E2E: Shift hero+steel → Ctrl+D → `hero_cube_copy` + `steel_sphere_copy` in one
  revision, originals unchanged, both copies selected primary
  `steel_sphere_copy`; one undo removes both.

![Group duplicate: two copies selected](screenshots/studio-editor-group-duplicate.png)

### C. Two-step Delete group delete

- **Delete** (not while typing) / Edit → 删除选中实体:
  - single selection → existing two-step Details/Delete confirm;
  - 2+ selected → first press **arms** (4 s) and writes nothing, warning
    `删除 N 个选中实体？4 秒内再次执行…`; second press deletes all **unlocked**
    selected entities with `{op:'delete'}` in **one apply**. Locked entities are
    skipped. If the active camera is among them, the next remaining camera is
    activated (excluding the deleted set). Selection falls back to hero_cube /
    first remaining. One undo restores all deleted entities.
- E2E: Shift ice+lantern → first Delete revision stays 0 + warning; second Delete
  removes both in one apply, hero/steel/ground remain; undo restores both.

### D. Move screen-facing view-plane ring

![Move view-plane ring (dashed circle around pivot, hovered yellow)](screenshots/studio-editor-move-view-ring.png)

- Move tool now draws a dashed **r=60 px screen-facing ring**
  `#gizmo-move-view-ring` at the pivot; hover/drag = `#ffe066`. Hit test uses the
  ring annulus (|r−60| ≤ 8) before axes, so the ring wins where axes cross it;
  plane squares (≈33 px) and axis drags (60–62% of 78 px arrows ≈48 px) are
  inside the annulus. Hover key `move-ring`.
- Dragging: ray ∩ plane through pivot with normal = camera forward; Δu/Δv on
  camera right/up; **free move (no grid snap)**; all selected targets translate
  by the same `right·Δu + up·Δv`; ghost markers follow; hint shows ΔX/ΔY/ΔZ;
  commit = `set translation` per target in one apply / undo; Esc / right-click /
  pointercancel cancel. Alt + ring drag duplicates in the view plane.
- E2E: hover stroke `#ffe066`; drag ring rightmost point +38/−26 px → hero free
  move >0.08 with multi-axis components, undo exact.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Alt/group/view-ring E2E (`browser-alt-duplicate-group-e2e.mjs`) | **13/13** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Editor ergonomics E2E | 15/15 |
| Camera navigation E2E | 14/14 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **570 passed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 144 / 10 |
| GitHub Actions `nx-ci` | run `50597266149` (commit `5addf56`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Alt/group E2E: Alt X-drag copy semantics + undo; Ctrl+D two copies selected +
undo; Delete arm/no-write then delete both + undo; view-ring hover, free move,
undo; no JS exceptions/console errors. Artifacts:
`out/studio/verify/alt-duplicate-group-e2e/` (result JSON + 3 screenshots).

## 3. Files changed

- `apps/studio/app.js`:
  - `uniqueEntityId(base, reserved)`; `makeEntityCopy`; `duplicateEntity`
    refactor; `duplicateSelectedEntities`;
  - `beginGizmoDrag`: `altDuplicate`, copy targets, `sourceId`, `sourcePrimaryId`;
  - `finishGizmoDrag`: Alt duplicate spawn branch (one apply / undo, selection
    copies); secondary markers match `sourceId`;
  - `triggerDeleteSelection`, `requestDeleteSelectedEntities`,
    `deleteSelectedEntities`; `runMenuAction` duplicate/delete now group;
    Ctrl+D and Delete keyboard shortcuts in `bindMenus`;
  - Move view ring drawing/hover/hit priority (`gizmoHoverKey`), `move-view`
    begin/update/hint/commit branches, `move-view` origin dragging;
  - state `sceneConfirmGroupDelete`.
- New E2E `crates/nx_studio_server/scripts/browser-alt-duplicate-group-e2e.mjs`.
- Docs/screenshots: RFC 0026, this report, README/USER_GUIDE/plan/demos README,
  P2_13 follow-up; `studio-editor-alt-duplicate.png`,
  `studio-editor-group-duplicate.png`, `studio-editor-move-view-ring.png`.

## 4. Still NOT implemented (honest)

- Alt-drag duplicate only starts from a gizmo handle drag; no Alt+click duplicate;
  no linked instances/prefabs; locked entities can be duplicated, group delete
  skips locked; Ctrl+D copies all selected incl. lights/cameras/hidden.
- Group delete confirmation is a 4 s keyboard/menu two-step, not a modal; no
  undoable "delete then selection restore".
- Move view ring is edge-only and unsnapped (free); no centre disc; no far-half
  ring occlusion; no cursor pivot.
- Still missing: surface/vertex snapping, hierarchy/parent-child,
  Sequencer/camera shots, Workspace/projects, preferences/keymap, Jobs/Output
  Log, open-by-path/save-as, skeletal animation/audio/UI, and a live 60 fps
  viewport/frame streaming (PNG viewport remains; camera navigation is
  commit-on-release).
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
