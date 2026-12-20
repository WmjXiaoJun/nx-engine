# P2-11 Report — Shift+drag box selection, Move XY/XZ/YZ plane handles, uniform scale centre handle

> **Follow-up:** P2-12 adds per-type GRID/ANGLE/SCALE snap chips (Shift+click
> cycles values), handle hover highlight, right-click drag cancel and session
> entity locks. Regressions still pass. See
> `P2_12_EDITOR_ERGONOMICS_REPORT.md` and RFC 0024.

- Date: 2026-12-20
- Baseline: P2-10 code `88cdfcc` / docs `2a941da` (Rust 568 / 5 ignored;
  server 142; MCP 10; multi-select E2E 17/17; shell 25/25;
  editor 13/13; transforms 15/15; assets 18/18; legacy 58/58; scene picker
  11/11; mock 332; CI run `50591025355` 5/5)
- User direction: “好下一步开始 请你全部都完成了再和我汇报”. This iteration
  implements the next slice: **box selection + Move plane handles + uniform scale
  centre handle**, continuing the Talos *Transform gizmos → Handles* parity work.
  Remaining gaps are still listed honestly (not all roadmap items are done).
- Server + Studio changes.

## 1. Result

![Shift+drag box selection](screenshots/studio-editor-box-select.png)

### A. Shift+drag box selection (additive)

- Hold **Shift** and drag on the rendered image → orange dashed marquee
  `#gizmo-box`; on release it calls new **`POST /api/pick-box`** and adds the
  hit entities to the ordered selection (existing selection kept; primary = last
  hit). Shift+click without moving still behaves as additive pick. Esc/pointercancel
  hides the box with no request.
- Server `pick_box_scene`: active-camera projection of each drawn entity's
  world-space AABB (primitive bounds or glTF/GLB asset bounds × entity transform).
  Match = projected **AABB centre inside the rectangle** AND projected AABB area
  **≤ 55%** of the view. The area guard prevents the huge 14×14 ground plane from
  being caught by every marquee. Hidden/camera/light entities skipped; hits
  sorted by id. Strict body `{x0,y0,x1,y1,time_s?}` (0..=1).
- In the E2E marquee over hero+ice: hits `hero_cube` + `ice_cube` (ground excluded);
  camera was selected before → selection becomes `[camera, hero_cube, ice_cube]`,
  overlay `3 selected · pivot ice_cube`.
- Honest: bounds-centre heuristic (occluded entities whose centre is inside are
  included), not per-pixel/ID-buffer; Shift+drag instead of Talos Ctrl+Alt
  because NX has no camera drag; no lasso / replace marquee.

### B. Move XY/XZ/YZ plane handles

![Move plane handles](screenshots/studio-editor-move-planes.png)

- Move tool now draws three small plane squares offset 30% along each axis pair:
  `#gizmo-plane-xy` (yellow), `#gizmo-plane-xz` (violet), `#gizmo-plane-yz`
  (cyan). Hit test by square (≤9 px); handles still usable.
- Drag: intersect pointer ray with the plane through the pivot (`normal = cross(a,b)`,
  world or primary-local axes); Δu/Δv on the two axes; world snap → pivot's two
  coordinates land on the 0.1 m grid; local snap → whole 0.1 m steps; Ctrl inverts.
  All selected members move by the same `u·Δu + v·Δv`; one multi-op apply / undo.
- E2E: XY drag changes X & Y (both 0.1 m-grid aligned), Z unchanged, undo restores
  exact translation.

### C. Uniform scale centre handle

![Uniform scale centre handle](screenshots/studio-editor-uniform-scale.png)

- Scale tool now draws `#gizmo-scale-uniform` at the pivot (12×12 box). The hit
  test checks the uniform handle **first** so it is not shadowed by the three
  scale axes meeting at the origin.
- Drag: screen-space projection along the up-right diagonal; `factor = 1 +
  Δproj/90`; 0.25× steps (min 0.25; 0.01 unsnapped); Ctrl inverts. Every target's
  **three** scale components × factor and positions spread radially from the
  pivot (`pivot + (t0 − pivot)·factor`); pivot fixed; one apply / undo.
- E2E: all three axes share the same 0.25×-stepped ratio, translation unchanged,
  undo restores exact scale.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome box/handles E2E (`browser-box-handles-e2e.mjs`) | **11/11** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **570 passed / 0 failed / 5 ignored** (+2 new server tests) |
| `nx_studio_server --lib` | **144/144** |
| `nx_mcp` | 10/10 |
| GitHub Actions `nx-ci` | run `50592892070` (commit `b62561a`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Box/handles E2E: pick-box API hero+ice (ground excluded); Shift+drag draws
orange box; release additively selects hero+ice keeping camera; box hides;
Move shows XY/XZ/YZ handles; XY drag changes X & Y grid-aligned, Z unchanged,
undo exact; Scale shows uniform handle; drag changes all three axes by same
0.25× factor, translation unchanged, undo exact; no JS/console errors.
Artifacts: `out/studio/verify/box-handles-e2e/` (result JSON + 3 screenshots).

## 3. Files changed

- Server: `crates/nx_studio_server/src/pick.rs` (`pick_box_scene` + test),
  `body.rs` (`PickBoxRequest`/`parse_pick_box_body` + test), `server.rs`
  (`/api/pick-box` route + handler).
- Studio: `apps/studio/{index.html,app.js,style.css}`:
  - `#gizmo-box` marquee + `boxDrag` state, `startBoxDrag/updateBoxDrag/
    finishBoxDrag/viewportPickBox`, Shift pointer path and Escape cancel;
  - plane square drawing/hit + `move-plane` drag kind (group-aware), uniform
    centre box drawing/hit + `scale-uniform` drag kind (group-aware), hint and
    commit message branches, `gizmoHandleAt` uniform priority / plane hit;
  - plane/uniform handle drawing and drags integrated with existing multi-select
    `targets[]` (all selected entities).
- New E2E: `crates/nx_studio_server/scripts/browser-box-handles-e2e.mjs`.
- Docs/screenshots: RFC 0023, this report, README/USER_GUIDE/plan/demos README,
  P2_10 follow-up; `studio-editor-box-select.png`, `studio-editor-move-planes.png`,
  `studio-editor-uniform-scale.png`.

## 4. Still NOT implemented (honest — “all” is not done)

- No viewport camera orbit/pan/zoom; box selection Shift+drag (Talos Ctrl+Alt);
  no lasso/replace marquee; box selection is AABB-centre + area heuristic.
- No Move centre/screen ring; Rotate view-ring exists but only Y-ring is E2E
  tested; no hover highlight or far-half ring occlusion; no right-button cancel.
- No surface / vertex snapping, no per-type snap toggles or value menus
  (still one master toggle + fixed 0.1 m / 10° / 0.25×).
- No locks, prefabs, Alt+drag duplicate, centre-of-bounds pivot, hierarchy/
  parent-child, box delete/duplicate, selection persistence.
- No Sequencer/camera shots, Workspace/projects, Editor Preferences/keymap,
  Jobs/Output Log, open-by-path/save-as, or live 60 fps viewport/frame streaming.
- The gallery/Studio viewport remains PNG/baked frames; 60 Hz is the simulation
  clock only.
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run this
  iteration; the main Studio suites above are green.
