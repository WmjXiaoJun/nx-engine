# RFC 0035 — Alt+click duplicate: duplicate just the clicked entity in place

- Status: implemented (P2-23, Alt+click duplicate slice; independent copy, **not an instance/prefab**)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Alt+click duplicate at cursor
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: P2-14 Alt+handle-drag duplicate, Ctrl+D
  group duplicate, `makeEntityCopy`, P2_23 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Pointer routing

`#viewport-interact` pointerdown order (unchanged before this slice):
right button cancel → middle camera → left:
1. `gizmoHandleAt` → `beginGizmoDrag` (so **Alt+drag on a handle** still takes
   the P2-14 copy-and-drag path);
2. `Shift` → box drag/additive pick;
3. **new** `Alt+click` (`event.altKey && !event.ctrlKey && !event.metaKey`) →
   `preventDefault()` + `altClickDuplicateAt(clientX, clientY)`; return;
4. plain click → `viewportPickAt`.
Alt+Shift still goes to the marquee (Shift wins); Ctrl/Meta+Alt falls through to
normal additive pick. Clicks on the marker/axis geometry are handles first, so an
Alt+click exactly on a handle is Alt+drag duplicate (not a click copy).

## 2. `altClickDuplicateAt`

- Guards `state.busy`, `state.pending`, `!sceneReady()`,
  `state.viewportGizmo.busy`; normalizes `(clientX,clientY)` inside the rendered
  image rect; sets `viewportGizmo.busy`.
- `POST /api/pick {x,y}`; records `lastPick`/dataset; **no hit** →
  `Alt+点击：未命中实体，未复制…` log, nothing spawned;
- `isEntityLocked(hit)` → `Alt+点击：<id> 已锁定，未复制` log, nothing spawned;
- otherwise `selectEntity(hit)` then `makeEntityCopy(hit)` (same helper as
  Ctrl+D: id `<id>_copy`, name `<Name> Copy`, tags drop `hero` + add `copy`,
  camera copies are `active:false`, transforms identical), then **one spawn**:
  `applySceneOps([{op:'spawn', id: copy.id, entity: copy.entity}], {selectEntityId:
  copy.id, outcomeKind:'edited', ...})`, message
  `Alt+点击复制实体：<hit> → <copy>（spawn，仅复制被点击的实体）· apply 可 undo`.
  Copy appears in place, original untouched, copy becomes the sole selection;
  one revision/one undo.
- Error path logs `Alt+点击复制失败：…`; `finally` clears busy and updates the
  viewport interaction.
- Multi-selection: Alt+click duplicates **only the clicked entity** (ignores the
  rest of the selection). Ctrl+A / Shift+click are not modified.

## 3. Verification

- New real-Chrome `browser-alt-click-duplicate-e2e.mjs` (fresh `orbit-showcase`):
  **12/12**:
  - hero marker point resolves to `hero_cube` via `/api/pick`;
  - camera (far/off-screen) selected so hero has no gizmo handles; lock
    `hero_cube` via Outliner → Alt+click hero: no copy, 7 entities, revision
    unchanged, log `hero_cube 已锁定，未复制`;
  - unlock + reselect camera → Alt+click hero: rev 1, `hero_cube_copy` added
    (8 entities), name `Hero Cube Copy`, tags `copy` (not `hero`), transform
    equal original, original unchanged; copy sole selection + sole marker;
    transcript `Alt+点击复制实体：hero_cube → hero_cube_copy` + `apply 可 undo`;
  - pre-verified no-hit sky point → Alt+click: 8 entities/revision unchanged,
    log `未命中实体，未复制`;
  - undo → 7 entities/no copy; multi-select `[ice_cube, camera]` (camera
    primary/off-screen) + Alt+click hero → still only ONE copy, no ice/camera
    copies, copy sole selection; undo;
  - Alt+drag X handle still spawns+drags a copy (8 entities) instead of taking
    the Alt+click path; undo;
  - no JS/console errors.
- Regressions: 20 Studio real-Chrome E2Es (**340 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-alt-click-copied.png`.

## 4. Honest gaps

- The copy is a **full independent entity clone** in place (same transforms,
  `<id>_copy` / `Copy` naming, tags `copy`), not a linked instance/prefab and
  not a hierarchy copy; materials/models are shared by path as with existing
  duplication, no unique asset remap.
- No drag-at-cursor placement (Alt+click places at the original transform; use
  the move gizmo); Alt+click on a spot covered by a gizmo handle becomes
  Alt+drag duplicate; no shift/additive/“keep original selection” option; no
  keyboard modifier remap.
- Still no hierarchy/parent-child, AABB pivot, vertex/edge snapping, true ring
  occlusion, camera-shot durations/cuts/timed playback/in-project storage,
  clip/track management, F-curves, autokey, live 60 fps viewport/frame
  streaming, autosave/recovery, persistent Jobs queue/log export; P2-2 legacy
  browser E2Es not re-run.
