# P2-35 Report — AABB-centre pivot: `GET /api/bounds` + 枢轴: AABB mode

> **Follow-up:** P2-36 adds the 历史 / Undo History tab (in-tab undo/redo,
> checkpoints, Jobs timeline); all 33 E2Es pass. See
> `P2_36_HISTORY_TAB_REPORT.md` and RFC 0048.

- Date: 2026-12-21
- Baseline: P2-34 code `1e8e8cf` / docs `8a2e387` (Rust 573 / 5 ignored; server
  147; MCP 10; 31 Studio E2Es 463 checks; mock 332; CI run `50755743127` 5/5)
- Goal round 15/16. Closes the “origin-average only” gap in centre pivots:
  server exposes world AABB per drawable via `GET /api/bounds`; Studio adds an
  independent **枢轴: AABB** mode (single = entity box centre; multi = union
  AABB centre of unlocked selected entities) alongside 选择 / 中心, with
  bounds auto-refresh on scene revision changes. Gaps listed.
- Server (`nx_studio_server`) + Studio (`apps/studio/**`).

## 1. Result

![2 selected · pivot AABB 中心 [-0.81, 0.79, -0.21] (primary hero_cube); 枢轴: AABB active](screenshots/studio-aabb-pivot-enabled.png)

- Server: `GET /api/bounds` → `{bounds:[{id,kind,min,max,center}],count,time_s}`,
  computed from the same primitive/model bounds as picking, 8 local corners
  transformed by `translation + rotation * (scale * corner)`; read-only; orbit
  has 5 drawables (lights/camera excluded).
- Studio:
  - `#gizmo-aabb-pivot-btn` (`AABB 枢轴` / active `枢轴: AABB`,
    `data-pivot-mode`, `aria-pressed`, `data-pivot-world`, tooltip coords);
    distinct from `#gizmo-pivot-btn` (selection ↔ center); toggling AABB ↔
    selection; logs `枢轴模式：AABB 中心…` / `枢轴模式：选择…`.
  - `loadBoundsQuiet` GETs `/api/bounds` (forced on entering aabb; skipped if
    current revision already loaded); `maybeRefreshAabbBounds()` at the end of
    `renderAll` refetches when the revision changes; `state.aabbBounds` map;
    marker/overlay/drag origin use `gizmoCustomPivot` → `selectionAabbPivot`
    (union of unlocked selected AABB min/max; single = its box centre; fallback
    primary origin if no bounds); overlay `N selected · pivot AABB 中心 [x, y,
    z] (primary id)`; selection mode overlay text unchanged.
  - Toggling does not change the scene/revision. Bounds are only fetched when
    AABB mode is entered/active.
- New E2E `browser-aabb-pivot-e2e.mjs` (4162 / CDP 9368): **13/13** — bounds
  payload/union != origin average; single box centre; existing 中心 intact;
  AABB button active with pivot coords == union centre; overlay; marker+axes
  moved from centre-mode marker; Y-ring rotation of both entities matches a
  rotation about the displayed AABB centre (<0.06 error; origin-average would
  fail); undo restores; toggle back to selection (overlay old format);
  no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome AABB pivot E2E | **13/13** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Jobs history / AABB pivot / shell | 12 / 13 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **32 Studio real-Chrome E2Es total** | **476 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50759575980` (commit `9381314`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/aabb-pivot-e2e/` (result JSON + enabled/rotated
screenshots).

## 3. Files changed

- `crates/nx_studio_server/src/pick.rs`: `scene_bounds_json` (world AABB per
  drawable; `kind`, `min`, `max`, `center`, `count`, `time_s`).
- `crates/nx_studio_server/src/server.rs`: `GET /api/bounds` route +
  `handle_bounds`.
- `apps/studio/index.html`: `#gizmo-aabb-pivot-btn` next to the pivot button.
- `apps/studio/app.js`: els `gizmoAabbPivotBtn`; state `aabbBounds`,
  `aabbBoundsRevision/Loading/Error`; syncGizmoToolbar AABB button/dataset;
  `toggleGizmoAabbPivotMode` + bind; `gizmoCustomPivot`, `selectionAabbPivot`,
  `loadBoundsQuiet`, `maybeRefreshAabbBounds`; marker & drag pivot via
  `gizmoCustomPivot`; overlay text for aabb (selection text preserved);
  `renderAll` bounds refresh hook.
- New E2E `crates/nx_studio_server/scripts/browser-aabb-pivot-e2e.mjs`.
- Docs/screenshots: RFC 0047, this report, README/USER_GUIDE/plan/demos README,
  P2_34 follow-up; `studio-aabb-pivot-enabled.png`, `studio-aabb-pivot-rotated.png`.

## 4. Still NOT implemented (honest)

- AABB only for mesh/model drawables (lights/cameras skipped); conservative
  8-corner-transformed AABB (not tight for rotated primitives/spheres; no
  per-submesh); hidden drawables included; bounds computed at `time_s=0` (no
  animated transform evaluation); f32-rounded centres; no AABB outline/handles,
  no snapping to box corners/faces; no keyboard shortcut/help-card entry;
  extra `GET /api/bounds` on each revision while aabb mode active; rotating a
  union selection may change its union AABB (displayed coords move after apply).
- Still missing: Activity / Content / Library / Undo History / Animator tabs;
  Profiler is client `api()` timings only (not 60 fps GPU); Jobs is a client
  localStorage journal (not a server queue); hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  clip/track management, F-curves, autokey, live animation evaluation, live
  60 fps viewport/frame streaming, project assets/thumbnails, keymap expansion;
  P2-2 legacy browser E2Es not re-run.
