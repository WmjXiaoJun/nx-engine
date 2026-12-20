# P2-23 Report — Alt+click duplicate: duplicate just the clicked entity in place (spawn + select + undo)

> **Follow-up:** P2-24 turns project delete into recoverable trash + restore and
> adds new blank project creation; all 21 E2Es pass. See
> `P2_24_TRASH_RESTORE_AND_NEW_BLANK_PROJECT_REPORT.md` and RFC 0036.

- Date: 2026-12-20
- Baseline: P2-22 code `8513c8d` / docs `ffc6262` (Rust 573 / 5 ignored; server
  147; MCP 10; 19 Studio E2Es 328 checks; mock 332; CI run `50618255315` 5/5)
- This continuation adds **Alt+click duplicate** at the viewport: pick the
  clicked entity, spawn an independent in-place copy (`<id>_copy`, `Copy` name,
  tags `copy`), select the copy, one apply/undo. Locked / empty hits are ignored
  with a log. **Alt+drag on a handle** stays the existing copy-drag. Not an
  instance/prefab; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Alt+click duplicate: hero_cube_copy spawned in place and selected](screenshots/studio-alt-click-copied.png)

- Pointerdown order: right/middle → handle (Alt+drag copy-drag preserved) →
  Shift marquee → **Alt+click** (`altKey && !ctrl && !meta`) → normal pick.
  Alt+Shift still marquee; Alt on a gizmo handle is Alt+drag duplicate.
- `altClickDuplicateAt(clientX, clientY)`:
  - guards busy/pending/sceneReady/viewport pick; normalizes into the image
    rect; `/api/pick`;
  - no hit → log `Alt+点击：未命中实体，未复制…`; locked →
    `Alt+点击：<id> 已锁定，未复制`; neither spawns/changes revision;
  - otherwise `selectEntity(hit)` → `makeEntityCopy(hit)` → one spawn
    (`selectEntityId` = copy) via `applySceneOps`, message
    `Alt+点击复制实体：<hit> → <copy>（spawn，仅复制被点击的实体）· apply 可 undo`;
    one revision, one undo; error path logged; busy cleared.
- Multi-selection is ignored by Alt+click — only the clicked entity duplicates;
  the copy becomes the sole selection. Copy has identical transform, name
  `<Name> Copy`, tags drop `hero`/add `copy`; originals untouched.
- New E2E `browser-alt-click-duplicate-e2e.mjs`: **12/12**:
  - hero point pick = `hero_cube`; select far camera → lock hero → Alt+click:
    ignored (7 entities, same revision, `已锁定` log);
  - unlock/reselect camera → Alt+click hero: rev 1, `hero_cube_copy` added
    (8 entities), name/tags/transform checks, original unchanged, sole
    selection + marker, transcript; pre-verified empty sky Alt+click ignored;
    undo → 7 entities;
  - multi-select `[ice_cube, camera]` (camera primary off-screen) + Alt+click
    hero → only hero copy (no ice/camera copies), sole selection; undo;
  - Alt+drag X handle still spawns/drags a copy; undo; no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Alt+click duplicate E2E | **12/12** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / shell / assets | 13 / 25 / 18 |
| Legacy / scene picker | 58 / 11 |
| **20 Studio real-Chrome E2Es total** | **340 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50620030964` (commit `3495cce`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/alt-click-duplicate-e2e/` (result JSON +
`alt-click-copied.png`).

## 3. Files changed

- `apps/studio/app.js`: pointerdown Alt+click branch after Shift; new
  `altClickDuplicateAt` before `requestDeleteEntity` (pick → lock/empty guards →
  select hit → makeEntityCopy → spawn one copy selected → logs/error/busy).
- New E2E `crates/nx_studio_server/scripts/browser-alt-click-duplicate-e2e.mjs`.
- Docs/screenshot: RFC 0035, this report, README/USER_GUIDE/plan/demos README,
  P2_22 follow-up; `studio-alt-click-copied.png`.

## 4. Still NOT implemented (honest)

- Alt+click makes an **independent in-place clone**, not an instance/prefab or
  hierarchy copy; no drag-at-cursor placement; Alt on a gizmo handle remains
  copy-drag; multi-selection Alt+click copies only the clicked entity; no
  modifier remap.
- Still no hierarchy/parent-child, AABB/bounds pivot, vertex/edge snapping,
  true ring occlusion, camera-shot durations/cuts/timed playback/in-project
  storage, clip/track management, F-curves, autokey, live 60 fps viewport/frame
  streaming, autosave/recovery, persistent Jobs queue/log export; P2-2 legacy
  browser E2Es not re-run.
