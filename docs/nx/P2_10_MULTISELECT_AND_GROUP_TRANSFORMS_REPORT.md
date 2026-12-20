# P2-10 Report — Multi-selection, group Move/Rotate/Scale around the primary pivot, Shift/Ctrl click, Ctrl+A

> **Follow-up:** P2-11 adds Shift+drag box selection (`/api/pick-box`), Move
> XY/XZ/YZ plane handles and a uniform scale centre handle, all group-aware.
> Regressions still pass. See `P2_11_BOX_SELECT_MOVE_PLANES_UNIFORM_SCALE_REPORT.md`
> and RFC 0023.

- Date: 2026-12-20
- Baseline: P2-9 code `4e7d856` / docs `c0083cc` (568 Rust passed / 5 ignored;
  server 142; MCP 10; scene-picker E2E 11/11; gallery 42/42; shell 25/25;
  editor 13/13; transforms 15/15; assets 18/18; legacy 58/58; mock 332; CI run
  `50588036713` 5/5)
- User direction: “没实现的请你全部都实现了”. This iteration closes the biggest
  editor gap from the previous list — **multi-select + group transforms around a
  pivot** — following Talos' *Transform gizmos → Several entities / Space and
  pivot / Undo* semantics. It does **not** implement every remaining roadmap item
  (honest gap list below).
- Studio-only (`apps/studio/**`) + docs/tests; no Rust/API/schema change.

## 1. Result

![Multi-selection: 3 selected, pivot steel_sphere, orange secondary rings](screenshots/studio-editor-multiselect.png)

- **Shift-click / Ctrl-click** in the Outliner or on the rendered image adds /
  toggles entities in an ordered selection. Primary = **last selected** = pivot;
  all selected rows blue, primary has an orange left bar; Details shows
  `N selected · primary`; viewport overlay shows `N selected · pivot <id>` and
  draws small orange rings for the other members.
- **Ctrl+A** selects all entities (orbit: 7 including camera/lights); a normal
  click collapses back to one.
- One gizmo at the primary origin; **Move / Rotate / Scale** act on the whole
  group; ghost previews move secondary markers; **Esc/pointercancel** cancels.
- **One drop = one batch apply = one undo**; undo restores translations,
  orientations and scales for every member.
- World/Local (X), W/E/R/Q, snapping 0.1 m / 10° / 0.25×, Ctrl invert all apply
  to the group. `applySceneOps` now accepts `selectEntityIds` and preserves the
  ordered group after apply.

### Group semantics (flat scenes; pivot = primary/last selected)

- **Move**: one snapped Δ (world: pivot lands on 0.1 m grid; local: whole 0.1 m
  steps) added to every selected entity's translation along the gizmo axis.
- **Rotate**: `qDelta` about the pivot axis (primary local in local space /
  world / camera-forward for view ring). Every target orientation:
  `qDelta ⊗ q0` → Euler YXZ; positions orbit the pivot:
  `pivot + qDelta·(t0 − pivot)`; pivot translation fixed; snapped 10° shared.
- **Scale** (always local axes of the pivot): factor snapped 0.25× steps.
  Every target's `scale[axis] *= factor`; positions spread from pivot along the
  gizmo axis: `t = t0 + axis·dot(t0 − pivot, axis)·(factor−1)`; pivot fixed;
  other scale components untouched.
- Commit builds flat ops (`set translation`, `set rotation_euler_deg`,
  `set scale`) for each changed member in one `apply`; undo restores exact JSON
  transforms for all.

![Group scale: 2 selected, scale X ×1.50 on both, ice_cube spread from pivot](screenshots/studio-editor-group-scale.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome multi-select E2E (`browser-multiselect-e2e.mjs`) | **17/17** |
| Shell E2E | 25/25 |
| Editor picking/Move E2E | 13/13 |
| Transforms (Rotate/Scale singles) E2E | 15/15 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite / server / MCP | unchanged 568 / 5 ignored · server 142 · MCP 10 |
| GitHub Actions `nx-ci` | run `50591025355` (commit `88cdfcc`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Multi-select E2E covers: single selection/primary/overlay; Shift-click ice+steel
→ 3 selected, primary steel, 2 secondary markers; Ctrl+click visible hero point
→ toggles hero out → [ice, steel] pivot steel (ice's origin is occluded by hero,
picker correctly hits hero); group Move same X delta on both, pivot grid-snapped,
Y/Z + unselected hero unchanged, one undo restores; group Rotate Y ring around
pivot → both orientations same 10°-snapped delta, ice orbits pivot with distance
preserved and same Y, pivot fixed, undo restores; group Scale local X → both
scale X × same 0.25× factor >1, ice spreads so spacing ratio = factor, pivot
fixed, Y/Z untouched, undo restores; Ctrl+A → 7 selected; normal click → 1; no
JS/console errors. Artifacts: `out/studio/verify/multiselect-e2e/` (result JSON
+ two screenshots).

## 3. Files changed

- `apps/studio/app.js`:
  - `selectedEntityIds` state + `selectedEntityIds()`/`setEntitySelection()`;
  - `ensureSceneSelection` normalisation; `selectEntity(id, {additive})`;
    Outliner modifier click + selected/primary classes + `N selected` strip;
    `selectAllEntities()` + Ctrl+A + Edit menu item;
  - viewport pick with modifiers; overlay `N selected · pivot`; secondary orange
    markers (ghost positions during drag);
  - `begin/update/finishGizmoDrag` rewritten around `targets[]` with group Move,
    Rotate (orbit positions + orientations) and Scale (spread + local scale),
    one multi-op apply, group-preserving `selectEntityIds`, group messages;
  - `applySceneOps` `selectEntityIds` option.
- `apps/studio/style.css`: `.entity-row.is-selected.is-primary` orange bar,
  secondary marker styles.
- New E2E: `crates/nx_studio_server/scripts/browser-multiselect-e2e.mjs`.
- Docs/screenshots: RFC 0022, this report, README/USER_GUIDE/plan/demos README,
  P2_9 follow-up; `studio-editor-multiselect.png`, `studio-editor-group-scale.png`.

## 4. Still NOT implemented (honest)

- No box/lasso/marquee selection; Ctrl+A includes lights/camera; no
  “drawn-only” selection; no hierarchy/parent-child (flat scenes only).
- No group delete / duplicate / Alt-drag duplicate (duplicate still primary only);
  no locks/prefabs.
- Pivot = last-selected origin only; no centre-of-bounds pivot / separate pivot
  picker; primary doubles as Details target.
- No Move plane squares / centre ring / uniform-scale centre; no rotation ring
  hover / far-half fade; right-button cancel not implemented (Esc/pointercancel).
- Surface/vertex snapping, per-type snap toggle/value menus, viewport camera
  orbit/pan/zoom, Sequencer/camera shots, Workspace/projects, preferences/keymap,
  Jobs/Output Log and a live 60 fps viewport/frame streaming remain unimplemented.
- Selection order is insertion order, not persisted; after reload only default
  selection remains.
