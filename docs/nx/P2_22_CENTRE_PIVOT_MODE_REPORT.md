# P2-22 Report — Centre pivot mode: toolbar toggle + multi-selection origin-average pivot for move/rotate/scale

> **Follow-up:** P2-23 adds Alt+click duplicate (in-place independent copy of the
> clicked entity, locked/empty guards, Alt+drag preserved); all 20 E2Es pass. See
> `P2_23_ALT_CLICK_DUPLICATE_REPORT.md` and RFC 0035.

- Date: 2026-12-20
- Baseline: P2-21 code `7c14b7d` / docs `2972638` (Rust 573 / 5 ignored; server
  147; MCP 10; 18 Studio E2Es 315 checks; mock 332; CI run `50616503861` 5/5)
- User direction: “请你继续实现”. This iteration adds **centre pivot mode**:
  a toolbar `枢轴: 选择 / 枢轴: 中心` toggle; in centre mode a multi-selection
  pivots around the **average of selected (unlocked) entity origins** and the
  gizmo/marker is drawn there. Single-selection and default selection mode are
  unchanged. Not an AABB centre; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Centre pivot mode: [ice_cube, steel_sphere] rotated about the selection centre](screenshots/studio-centre-pivot-rotated.png)

- Toolbar: `#gizmo-pivot-btn` between 世界 and 吸附; texts `枢轴: 选择` /
  `枢轴: 中心`, `.is-on`, `aria-pressed`, `data-pivot-mode`; tooltip.
  `toggleGizmoPivotMode()` ignores drags, syncs toolbar, overlay and gizmo, logs
  `枢轴模式：选择中心（多选时使用未锁定选中实体原点平均；单选用实体原点）` /
  `枢轴模式：选择（主选实体原点）`; no scene revision change; in-memory only.
- `selectionCentrePivot(scene, primaryId)`: unlocked selected ids (primary
  appended if missing), requires ≥2 usable entities, averages their
  `transform.translation` (4-decimal). Single selection → its own origin, and
  `'selection'` mode keeps existing primary-origin behaviour.
- Gizmo render: with mode=center + centre, `originWorld = centre` → marker,
  axes, move rings/planes, rotate rings, scale handles all drawn at centre.
  Overlay in centre mode: `N selected · pivot 中心 (primary <id>)`.
- Drag (`beginGizmoDrag`): start-of-drag centre becomes `origin`/`pivot`.
  Rotate → positions rotate about centre, orientations get qDelta; uniform
  scale → sizes multiply, positions scale about centre; axis scale → positions
  spread about centre; move → handles anchored at centre, all targets translate
  by the same delta; Alt-duplicate copies use the pre-drag centre; locked
  entities excluded from centre.
- New E2E `browser-centre-pivot-e2e.mjs` (orbit, selection [ice_cube,
  steel_sphere], primary steel_sphere): **13/13**:
  default pivot button/marker/axes; toggle → marker+axes move to centre
  (axis start == marker), overlay/log, rev unchanged; world-Y ring drag →
  both rotations same snapped ~10° delta, X/Z unchanged; selection average
  invariant (<0.03), primary moves (>0.05), pair distance preserved; one undo
  restores both positions/rotations exactly; toggle back → primary origin
  again + log; no JS/console errors.

![Centre pivot enabled — marker and gizmo axes at the selection average](screenshots/studio-centre-pivot-enabled.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome centre pivot E2E | **13/13** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **19 Studio real-Chrome E2Es total** | **328 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50618255315` (commit `8513c8d`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/centre-pivot-e2e/` (result JSON + enabled/rotated
screenshots).

## 3. Files changed

- `apps/studio/index.html`: `#gizmo-pivot-btn` toolbar button.
- `apps/studio/app.js`: els `gizmoPivotBtn`; state `gizmoPivotMode: 'selection'`;
  `syncGizmoToolbar` pivot text/mode/aria/title; `toggleGizmoPivotMode` +
  listener; `selectionCentrePivot`; render origin override in
  `updateViewportInteraction`; `beginGizmoDrag` `origin = centrePivot ??
  primary.originT` (and pivot); overlay label suffix in centre mode.
- New E2E `crates/nx_studio_server/scripts/browser-centre-pivot-e2e.mjs`.
- Docs/screenshots: RFC 0034, this report, README/USER_GUIDE/plan/demos README,
  P2_21 follow-up; `studio-centre-pivot-{enabled,rotated}.png`.

## 4. Still NOT implemented (honest)

- Centre = **average of entity origins**, not AABB/bounds centre, volume
  centroid, median or per-entity origin; no custom/3D-cursor pivot, no pivot
  snapping.
- Mode is in-memory only (not in prefs/localStorage, no keyboard shortcut);
  same pivot mode for all tools; gizmo doesn't follow centroid during axis
  scaling; no separate centre-ring widget beyond handles anchored at centre.
- Still no hierarchy/parent-child, vertex/edge snapping, true ring occlusion,
  camera-shot durations/cuts/timed playback/in-project storage, clip/track
  management, F-curves, autokey, live 60 fps viewport/frame streaming,
  autosave/recovery, persistent Jobs queue/log export; P2-2 legacy browser
  E2Es not re-run.
