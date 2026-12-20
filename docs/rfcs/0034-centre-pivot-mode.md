# RFC 0034 — Centre pivot mode: multi-selection origin-average pivot + toolbar toggle

- Status: implemented (P2-22, centre-pivot slice; **origin average, not AABB centre**)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — pivot modes for multi-selection transforms
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: P2-10 multi-select/group transforms,
  P2-11 plane/uniform handles, P2-12 locks, P2_22 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Mode + UI

- `state.gizmoPivotMode`: `'selection'` (default, unchanged behaviour: primary /
  last-selected entity origin) or `'center'`.
- New gizmo-toolbar button **`#gizmo-pivot-btn`** between 世界 and 吸附:
  `枢轴: 选择` / `枢轴: 中心`; `.is-on`, `aria-pressed`, `data-pivot-mode`;
  tooltip explains the mode. `toggleGizmoPivotMode()` ignores toggles while a
  drag is active, calls `syncGizmoToolbar`, `renderEditorChrome` (overlay label)
  and `updateViewportInteraction`, logs `枢轴模式：选择中心（多选时使用未锁定选中
  实体原点平均；单选用实体原点）` or `枢轴模式：选择（主选实体原点）`.
  Toggling does not change the scene/revision; mode is in-memory (reset to
  selection on reload). Not part of preferences/keymap yet.
- Viewport overlay label in centre mode becomes
  `N selected · pivot 中心 (primary <id>)`; selection mode keeps
  `N selected · pivot <id>` (existing tests unchanged).

## 2. Pivot maths

- `selectionCentrePivot(scene, primaryId)`:
  - `selectedEntityIds()` minus locked entities (`!isEntityLocked`), then the
    primary is appended if missing (same list as group drag);
  - fewer than 2 usable entities → `null` (single selection always uses its
    own origin);
  - averages the `transform.translation` of the usable entities (4-decimal
    rounding). **This is the average of entity origins — not an AABB centre
    and not a median**, so objects with very different bounds can look
    off-centre.
- Rendering (`updateViewportInteraction`): when mode = center and the centre
  exists, `originWorld = centre` before projection, so the marker, axes, move
  rings/planes, rotate rings and scale handles are all drawn around the centre.
  During drag, move follows `drag.ghost` (the moving centre); rotate/scale keep
  the centre anchor.
- Drag (`beginGizmoDrag`): `centrePivot` computed on the drag-start selection
  (before Alt copies); `origin = centrePivot ?? primary.originT`; `base.origin`
  and `base.pivot` both use that origin. Consequences:
  - rotate: every target's orientation applies `qDelta` and its position is
    rotated about the centre (`pivot + qDelta·(originT − pivot)`);
  - uniform scale: positions scale about the centre, sizes multiply;
  - axis scale: positions spread about the centre along the local axis;
  - move: drag plane/ring/snap anchored at the centre but all targets still
    translate by the same applied delta.
  Alt-duplicate handle drag copies first, then pivots around the pre-drag
  selection centre; locked entities are excluded from the centre as before.

## 3. Verification

- New real-Chrome `browser-centre-pivot-e2e.mjs` (fresh `orbit-showcase`,
  selection `[ice_cube, steel_sphere]`, primary `steel_sphere`): **13/13**:
  - default `枢轴: 选择`, axes start at the primary marker; toggle → `枢轴: 中心`,
    marker+axes move to centre and axis start == marker, revision unchanged;
    overlay `2 selected · pivot 中心 (primary steel_sphere)`; transcript;
  - rotate via world-Y ring: both entities get the same snapped ~10° Y delta
    (X/Z rotations unchanged), the selection average stays fixed (<0.03)
    while the primary moves (>0.05) and the pair distance is preserved;
  - one undo restores both positions/rotations exactly;
  - toggle back → marker/axes return to primary; transcript `枢轴模式：选择`;
  - no JS/console errors.
- Regressions: 19 Studio real-Chrome E2Es (**328 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-centre-pivot-enabled.png`,
  `studio-centre-pivot-rotated.png`.

## 4. Honest gaps

- Pivot is the **average of entity origins**, not AABB/bounds centre, volume
  centroid, median point or per-entity origins; no “3D cursor”/custom pivot,
  no snap-pivot-to-vertex/surface.
- Mode is not persisted (not in prefs/localStorage), no keyboard shortcut, no
  per-tool pivot (same centre for Move/Rotate/Scale), no explicit centre-ring
  widget beyond the existing handles now anchored at centre; gizmo doesn't
  follow centroid changes during axis scaling.
- Still no hierarchy/parent-child (children's world transforms), vertex/edge
  snapping, true ring occlusion, camera-shot durations/cuts/timed playback,
  clip/track management, F-curves, autokey, live 60 fps viewport/frame
  streaming, autosave/recovery, persistent Jobs queue/log export; P2-2 legacy
  browser E2Es not re-run.
