# P2-15 Report — SURFACE snapping to picked world hit points + rotate-ring far-half fade

> **Follow-up:** P2-16 adds workspace projects (Save As → projects/*.json,
> project list/current mark, open project into a fresh rev-0 session); all
> regressions pass. See `P2_16_WORKSPACE_PROJECTS_SAVE_OPEN_REPORT.md` and RFC
> 0028.

- Date: 2026-12-20
- Baseline: P2-14 code `5addf56` / docs `3f33fef` (Rust 570 / 5 ignored; server
  144; MCP 10; alt/group E2E 13/13; camera 14/14; ergonomics 15/15; box/handles
  11/11; multi-select 17/17; shell 25/25; editor 13/13; transforms 15/15; assets
  18/18; legacy 58/58; scene picker 11/11; mock 332; CI run `50597266149` 5/5)
- Goal round 2: continue NX editor parity. This slice closes **SURFACE snapping**
  (world hit point from `/api/pick`, selected ids excluded) and the **rotate-ring
  far-half fade**. Remaining gaps are listed honestly.
- Server (`pick.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Result

### A. SURFACE snapping chip + world hit point

- Toolstrip chip **`#gizmo-snap-surface`** (`SURFACE`, default off). Master 吸附
  gates it; Ctrl during a drag inverts it. It is deliberately not one of the
  `data-snap-type` chips, so the existing GRID/ANGLE/SCALE selectors and E2E
  assertions stay unchanged.
- `/api/pick` strict body accepts optional **`exclude`** (array of ids; ≤256,
  deduped, 1..128 chars) and success responses now include world **`point`**
  `[x,y,z]` (4 decimals) alongside `hit/name/kind/distance`. `pick_scene` keeps
  its signature; `pick_scene_excluding` skips excluded ids and powers the route.
- While any Move drag (axis / plane / view ring) runs with SURFACE on:
  `scheduleSurfacePick` POSTs the pointer's normalized image position with
  `exclude = selected ids`; responses are sequenced (stale ignored). The pivot
  ghost and all group targets jump by `hitPoint − pivot`; hint shows
  `表面吸附 · ground (x, y, z) · 枢轴贴到命中点 · Esc 取消`. Grid/axis/plane
  constraints are overridden for this free surface move. Release commits one
  `apply` with `set translation` per target; message `已表面吸附 … → ground (…) ·
  自由表面移动（覆盖轴/网格约束） · apply 可 undo`; one undo restores exact
  translation. Alt+drag duplicate copies follow the same hit point.
- E2E: chip off→on, master OFF/ON preserves SURFACE; view-ring drag to ground
  (excluding hero) → hint names ground + point, hero pivot equals the shown hit
  point (<0.005), y≈0.01, commit message, undo exact.
- Honest: hit point is from the existing **AABB raycast**, not triangle geometry;
  the pivot lands on the hit point (no resting offset / normal alignment); async
  pick can lag a very fast release; no vertex snapping.

![SURFACE drag: hint names ground + hit point](screenshots/studio-editor-surface-snap-drag.png)

![Surface snap applied: hero pivot moved onto ground point](screenshots/studio-editor-surface-snap-after.png)

### B. Rotate-ring far-half fade

![Rotate rings: near arcs bright, far arcs dim](screenshots/studio-editor-ring-fade.png)

- Ring points now store view-space depth; segments nearer than the pivot depth
  are redrawn as opaque **`#gizmo-ring-<axis>-front`** overlay paths
  (`.gizmo-ring-front`); the original full ring `#gizmo-ring-<axis>` (hit testing
  + legacy selectors) is dimmed to `stroke-opacity: 0.24`. Hover/drag yellow
  applies to both. Three front overlays (X/Y/Z); the view ring is unchanged.
- E2E: base opacity 0.24, front computed opacity 1, 3 overlays, front segment
  count 10..full; screenshot shows faded far arcs.
- Honest: depth-relative fade only — the whole ring (incl. dim half) remains
  hoverable/draggable; not occluded by other scene geometry; no gradient.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome surface/ring-fade E2E (`browser-surface-snap-ring-fade-e2e.mjs`) | **12/12** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Editor ergonomics E2E | 15/15 |
| Camera navigation E2E | 14/14 |
| Alt duplicate / group / view-ring E2E | 13/13 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **571 passed / 0 failed / 5 ignored** (+1 pick test) |
| `nx_studio_server --lib` / `nx_mcp` | **145** / 10 |
| GitHub Actions `nx-ci` | run `50598941282` (commit `0ad7959`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Surface E2E artifacts `out/studio/verify/surface-snap-ring-fade-e2e/` (result JSON
+ ring-fade, surface drag/after screenshots; no JS/console errors).

## 3. Files changed

- Server: `crates/nx_studio_server/src/pick.rs` (`pick_scene_excluding` + world
  `point`; old `pick_scene` wrapper; new unit test), `body.rs`
  (`PickRequest.exclude` + strict parsing/dedupe + test updates), `server.rs`
  (route passes `pick.exclude`).
- Studio: `apps/studio/index.html` (SURFACE chip), `apps/studio/app.js`
  (state `gizmoSnapModes.surface`, chip sync/toggle, `surfaceSeq`,
  `scheduleSurfacePick`, surface branch in `updateGizmoDrag`, hint override,
  surface commit message, ring depth/front overlay drawing); no new CSS needed
  (chip reuses `.gizmo-snap-chip`).
- New E2E: `crates/nx_studio_server/scripts/browser-surface-snap-ring-fade-e2e.mjs`.
- Docs/screenshots: RFC 0027, this report, README/USER_GUIDE/plan/demos README,
  P2_14 follow-up; `studio-editor-ring-fade.png`,
  `studio-editor-surface-snap-drag.png`, `studio-editor-surface-snap-after.png`.

## 4. Still NOT implemented (honest)

- No vertex / edge snapping; no normal alignment; surface snap is AABB-raycast
  based, Move-only, excludes the selected ids wholesale, can lag a fast release,
  and places the pivot at the hit point without a resting offset.
- Ring far half is only depth-faded, not occluded by geometry; view ring has no
  fade; dim half remains draggable.
- Still missing: hierarchy/parent-child, centre pivot, view-ring centre disc,
  Sequencer/camera shots, Workspace/projects, preferences/keymap, Jobs/Output
  Log, open-by-path/save-as, skeletal animation/audio/UI and a live 60 fps
  viewport/frame streaming (PNG viewport; camera navigation commit-on-release).
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
