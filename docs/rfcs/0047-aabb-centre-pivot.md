# RFC 0047 — AABB-centre pivot: `GET /api/bounds` + 枢轴: AABB mode

- Status: implemented (P2-35, AABB-centre pivot slice; coexists with 选择 / 中心)
- Date: 2026-12-21
- Reference: Talos 0.8.3 editor guide — pivot / transform around bounds centre
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: P2-22 (origin-average centre pivot),
  P2-6 (CPU AABB pick), P2_35 report.
- Server (`nx_studio_server::pick`, `server`) + Studio (`apps/studio/**`).

## 1. Server: `GET /api/bounds`

- New read-only route `"/api/bounds"` → `handle_bounds(shared)`: clones the
  current scene + engine root, calls `pick::scene_bounds_json(scene, root, 0.0)`.
- `scene_bounds_json`: for each **drawable** entity (mesh primitive or model
  asset, same `primitive_bounds` / `model_bounds` as the picker; lights/camera
  skipped) transforms the 8 local AABB corners by `translation + rotation *
  (scale * corner)` (YXZ euler as in picking) and outputs
  `{bounds:[{id,kind:"mesh"|"model",min:[x,y,z],max:[…],center:[…]}], count,
  time_s:0}`. Values rounded to 4 decimals (f32 precision). AABB is a
  conservative world-space box (not a tight rotated bound); hidden drawables are
  included; `time_s` is 0 (animations not evaluated at playback time here).
- `orbit-showcase` returns 5 drawables (ground, hero_cube, ice_cube, lantern,
  steel_sphere). No revision/history/generation change; `GET` only.

## 2. Studio: AABB pivot mode

- New toolbar button `#gizmo-aabb-pivot-btn`: inactive `AABB 枢轴`, active
  `枢轴: AABB` (`data-pivot-mode="aabb"|"selection"`,
  `aria-pressed`, `data-pivot-world` JSON of the current pivot or '',
  tooltip includes pivot coords). `state.gizmoPivotMode` gains `'aabb'`:
  `toggleGizmoAabbPivotMode()` toggles aabb ↔ selection (existing
  `#gizmo-pivot-btn` still toggles selection ↔ center as before; clicking it
  while aabb goes to center). Logs `枢轴模式：AABB 中心（…）` /
  `枢轴模式：选择（主选实体原点）`.
- Bounds loading: `state.aabbBounds = {id:{min,max,kind}}`,
  `aabbBoundsRevision`, `aabbBoundsLoading`, `aabbBoundsError`;
  `loadBoundsQuiet({force})` GETs `/api/bounds` (skips if same revision unless
  forced/as busy), `renderAll()` after load while mode is aabb;
  `maybeRefreshAabbBounds()` at the end of `renderAll()` refetches whenever the
  scene revision differs from `aabbBoundsRevision` (apply/undo/redo/restore
  while aabb mode active). Entering aabb triggers a forced fetch.
- `selectionAabbPivot(scene, primaryId)`: ids = unlocked selected entities (plus
  primary); union of their bounds min/max → centre `(min+max)/2` rounded 4
  decimals. Single selection uses that entity's AABB centre (not its origin);
  no bounds for any selected id → `null` → falls back to primary origin.
- `gizmoCustomPivot(scene, primaryId)` returns origin-average for `center`,
  AABB centre for `aabb`, null for `selection`; used by the marker/overlay and
  by `beginGizmoDrag`'s `origin`/`pivot`, so move/rotate/scale use the AABB
  pivot. Overlay (`#viewport-selection-label`) for multi-select in aabb mode:
  `N selected · pivot AABB 中心 [x, y, z] (primary id)`; selection mode keeps
  the old `N selected · pivot <id>` text (multiselect E2E compatibility).
- Default mode is still `selection`; AABB bounds are only fetched when the
  AABB mode is used. No scene mutation on toggling (revision unchanged).

## 3. Verification

- New real-Chrome `browser-aabb-pivot-e2e.mjs` (fresh orbit,
  **4162 / CDP 9368**): **13/13**:
  - `/api/bounds` count 5, ice_cube+hero_cube AABB min/max/center finite; union
    AABB centre `(min+max)/2` differs from origin average by > 0.05; ice_cube
    single center == its (min+max)/2;
  - select ice_cube + Shift-click hero_cube (primary hero_cube); existing
    中心 mode still active/overlay/marker; AABB button active `枢轴: AABB`,
    `data-pivot-world` == union AABB centre (±0.002), overlay includes
    `2 selected · pivot AABB 中心 [` and `(primary hero_cube)`; marker+axes at
    the AABB centre and moved from the origin-average centre marker; revision 0;
  - rotate tool Y ring drag → both entities rotate by the same snapped ~10°
    delta; predicted translations for a Y rotation about the displayed AABB
    centre match both entities (< 0.06 error; origin-average pivot would not);
  - undo restores both transforms (rev 0);
  - clicking the AABB button again → selection mode, overlay
    `2 selected · pivot hero_cube`, marker back at primary origin;
  - no JS/console errors.
- Regressions: 32 Studio real-Chrome E2Es (**476 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, profiler 11, shot-autosync 13, jobs-history 12, aabb-pivot 13,
  shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust full suite: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10
  (`/api/bounds` adds no unit tests; covered by E2E).
- Screenshots: `docs/nx/screenshots/studio-aabb-pivot-enabled.png`,
  `studio-aabb-pivot-rotated.png`.

## 4. Honest gaps

- AABB only for drawable mesh/model entities (lights/cameras ignored in the
  union); conservative 8-corner-transformed local AABB (not tight for rotated
  primitives/spheres; no per-submesh); hidden drawables included; bounds are
  computed at `time_s=0` (no animated transform evaluation); centres are f32
  rounded; no AABB outline/handle display, no snapping to box corners/faces;
  no keyboard shortcut/help card entry; bounds are re-fetched on each revision
  while aabb mode is active (extra GET); rotating a union selection may change
  the union AABB, so the displayed pivot coordinates can move after apply.
- Still missing: Activity / Content / Library / Undo History / Animator tabs
  from the reference UI; Profiler is client `api()` timings only (not 60 fps
  GPU); Jobs is a client localStorage journal (not a server queue); hierarchy/
  parent-child, vertex/edge snapping, true ring occlusion, crossfade/
  frame-accurate shot playback, clip/track management, F-curves, autokey, live
  animation evaluation, live 60 fps viewport/frame streaming, project assets/
  thumbnails, keymap expansion; P2-2 legacy browser E2Es not re-run.
